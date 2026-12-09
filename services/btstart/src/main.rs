//! Bluetooth's first device step (wireless.md "Order" step 4, after the
//! PC's step 2): TI's BRF6150 set up by RetroPane's own driver
//! (`drivers/brf6150`) on a radio Windows Mobile handed over powered:
//! the BTUART, HCI's version, TI's script from the card checked whole and
//! run answer by answer, and the radio's address read.
//!
//! Nothing on the board is switched: the power bits and the reset line
//! are read, and a radio found off is left alone (docs/hw/bluetooth.md:
//! the power-up is Dell's three CPLD bits, run only with the owner
//! watching; this image needs Bluetooth switched on in Windows Mobile).
//!
//! Rule 0 (wireless.md, Bluetooth "The radio's set-up"): Microsoft's
//! transport sends TI's script action by action and finds a bad one only
//! when it reaches it; ours checks the whole file before a byte reaches
//! the radio, names the script from the radio's own version (never a
//! fixed file name), compares every answer byte for byte, and labels each
//! step on the screen with its time (the label-the-screen rule).

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-BTSTART-OK";

/// Where the user's own copies of TI's scripts are on the card (`tools/
/// romdump extract` takes them from their ROM).
pub const SCRIPT_DIR: &str = "RetroPane/bt/";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_brf6150::{Error, Framer, Port, Script, hci, run, script_numbers};
    use rp_drv_cpld::Cpld;
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_pxa_gpio::Gpio;
    use rp_drv_pxa_mmc::PxaMmc;
    use rp_drv_pxa_uart::PxaUart;
    use rp_drv_sdcard::{SdCard, mbr_partitions};
    use rp_fat::AnyVolume;
    use rp_hal_api::{BlockDevice, BlockError};
    use rp_hal_pxa27x::dma::Dma;
    use rp_hal_pxa27x::{Mmio, rt};
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    use super::{MARKER, SCRIPT_DIR};

    rp_image::entry!(main);

    type Sd = SdCard<PxaMmc<Mmio, Dma>>;

    /// The radio's power and reset (bluetooth.md, Dell's `BTuartDMA.dll`):
    /// CPLD `0x16` bit 3 and `0x10` bit 2 its two power stages, `0x18`
    /// bit 0 its reset line (set: running).
    const POWER_BITS: [(usize, u16); 3] = [(0x16, 0x0008), (0x10, 0x0004), (0x18, 0x0001)];
    /// The BTUART's pins and functions (bluetooth.md step 6): RXD, TXD,
    /// CTS, RTS.
    /// The radio's reset line in the CPLD (bit set: running).
    const RESET_REG: usize = 0x18;
    const RESET_BIT: u16 = 0x0001;
    const PINS: [(u8, u8); 4] = [(42, 1), (43, 2), (44, 1), (45, 2)];
    /// HCI's speed before TI's script raises it.
    const BAUD: u32 = 115_200;
    /// Step 3's tries: (baud, asleep, flow control), the reset's state
    /// first; without flow control last (a radio holding CTS keeps every
    /// byte in our FIFO).
    const TRIES: [(u32, bool, bool); 6] = [
        (BAUD, false, true),
        (921_600, false, true),
        (921_600, true, true),
        (BAUD, true, true),
        (BAUD, false, false),
        (921_600, false, false),
    ];
    /// How long a plain command's answer is waited for.
    const ANSWER_MS: u32 = 500;
    /// Room for a script (9,177 B in ROMs A08, L11 and L16).
    const SCRIPT_ROOM: usize = 32 * 1024;
    /// The FAT's working room.
    const FAT_ROOM: usize = 64 * 1024;
    /// Steps shown on the screen.
    const STEPS: u32 = 7;

    struct Fed<'a>(&'a mut Sd);

    impl BlockDevice for Fed<'_> {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            rt::check_in();
            self.0.read_blocks(lba, buf)
        }
        fn write_blocks(&mut self, _lba: u32, _buf: &[u8]) -> Result<(), BlockError> {
            Err(BlockError::ReadOnly)
        }
    }

    /// Microseconds since `t0` (the OS timer's ticks).
    fn us_since(t0: u32) -> u64 {
        u64::from(rt::ticks().wrapping_sub(t0)) * 1_000_000 / u64::from(rt::TICK_HZ)
    }

    /// The BTUART as the driver's [`Port`]: bytes polled, packets framed.
    struct Uart {
        uart: PxaUart<Mmio>,
        framer: Framer<260>,
        /// TI's sleep protocol (HCILL, docs/hw/bluetooth.md): the radio's
        /// sleep bytes answered as they come, a send while it sleeps
        /// woken first.
        link: rp_drv_brf6150::ll::Link,
        /// Sleep bytes seen, for the step's line.
        slept: u32,
        /// Every byte read from the line, for the diagnostics.
        heard: u32,
        /// The last packets handed on (their first 12 bytes and length),
        /// for the diagnostics.
        last: [([u8; 12], usize); 4],
    }

    /// How long a wake is waited for before it is sent again (TI's
    /// transport answers within a few ms; Dell's `WakeUpTimer`).
    const WAKE_MS: u32 = 100;

    impl Uart {
        /// A whole packet framed, sleep bytes answered on the way (never
        /// handed on); `None` when `ms` passed first.
        fn framed(&mut self, out: &mut [u8], ms: u32) -> Result<Option<usize>, Error> {
            let t0 = rt::ticks();
            loop {
                while let Some(b) = self.uart.read_byte() {
                    self.heard += 1;
                    if let Some(n) = self.framer.push(b)? {
                        let p = self.framer.packet();
                        if n == 1 {
                            self.slept += 1;
                            if let Some(a) = self.link.on_byte(p[0]) {
                                self.uart.write_byte(a);
                            }
                            continue;
                        }
                        let n = n.min(out.len()).min(p.len());
                        out[..n].copy_from_slice(&p[..n]);
                        self.last.rotate_left(1);
                        let k = n.min(12);
                        self.last[3] = ([0; 12], n);
                        self.last[3].0[..k].copy_from_slice(&p[..k]);
                        return Ok(Some(n));
                    }
                }
                if us_since(t0) > u64::from(ms) * 1000 {
                    return Ok(None);
                }
                rt::check_in();
            }
        }

        /// The radio awake before a send: woken if it sleeps (packets
        /// that come meanwhile are dropped: none is owed while it sleeps).
        fn awake(&mut self) -> Result<(), Error> {
            for _ in 0..3 {
                match self.link.before_send() {
                    Ok(()) => return Ok(()),
                    Err(Some(b)) => self.uart.write_byte(b),
                    Err(None) => {}
                }
                let mut scratch = [0u8; 8];
                let t0 = rt::ticks();
                while self.link.state() != rp_drv_brf6150::ll::State::Awake
                    && us_since(t0) < u64::from(WAKE_MS) * 1000
                {
                    let _ = self.framed(&mut scratch, 5)?;
                }
                if self.link.state() == rp_drv_brf6150::ll::State::Awake {
                    return Ok(());
                }
                self.link.wake_lost();
            }
            Err(Error::Port)
        }
    }

    impl Port for Uart {
        fn send(&mut self, bytes: &[u8]) -> Result<(), Error> {
            self.awake()?;
            for &b in bytes {
                self.uart.write_byte(b);
            }
            if self.uart.is_alive() {
                Ok(())
            } else {
                Err(Error::Port)
            }
        }

        fn packet(&mut self, out: &mut [u8], ms: u32) -> Result<usize, Error> {
            self.framed(out, ms)?.ok_or(Error::Port)
        }

        fn serial(&mut self, baud: u32, flow: bool) -> Result<(), Error> {
            self.uart.init(baud);
            self.uart.fifo(true);
            self.uart.flow(flow);
            Ok(())
        }

        fn delay(&mut self, ms: u32) {
            rt::delay_us(ms * 1000);
        }
    }

    /// Sends `opcode` with no parameters and waits for its Command
    /// Complete: the answer's return parameters after the status.
    fn ask<'b>(port: &mut Uart, opcode: u16, buf: &'b mut [u8; 260]) -> Result<&'b [u8], Error> {
        let mut c = [0u8; 4];
        rp_drv_brf6150::command(opcode, &[], &mut c).ok_or(Error::Port)?;
        port.send(&c)?;
        for _ in 0..8 {
            let n = port.packet(buf, ANSWER_MS)?;
            // 04 0E len credit opcode(2) status ...
            if n >= 7
                && buf[0] == rp_drv_brf6150::h4::EVENT
                && buf[1] == hci::EV_COMMAND_COMPLETE
                && u16::from_le_bytes([buf[4], buf[5]]) == opcode
            {
                if buf[6] != 0 {
                    return Err(Error::Answer {
                        opcode,
                        event: buf[1],
                        status: buf[6],
                    });
                }
                return Ok(&buf[7..n]);
            }
        }
        Err(Error::Port)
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
        let _ = writeln!(out, "RetroPane Bluetooth start (TI's script)");
        let (Some(gpio_bus), Some((bus, table))) = (rt::take_gpio(), devices::take_cpld()) else {
            let _ = writeln!(out, "GPIO or CPLD unavailable");
            rp_image::fail("GPIO or CPLD unavailable")
        };
        let mut gpio = Gpio::new(gpio_bus);
        let (mut cpld, _) = Cpld::adopt(bus, table);

        // 1. Power as found: nothing is switched here.
        let _ = writeln!(out, "step 1 of {STEPS}: power as found");
        let on = POWER_BITS
            .iter()
            .all(|&(reg, bit)| cpld.shadow(reg) & bit != 0);
        let _ = writeln!(
            out,
            "  power bits and reset {}",
            if on { "all set" } else { "not all set" }
        );
        if !on {
            let _ = writeln!(
                out,
                "  Bluetooth is off: the radio is not touched. Switch Bluetooth on in Windows Mobile before starting the run."
            );
            finish()
        }

        // 2. The port.
        let _ = writeln!(out, "step 2 of {STEPS}: the BTUART");
        let Some(bt) = rt::take_btuart() else {
            let _ = writeln!(out, "  the BTUART is taken");
            finish()
        };
        // as found (the X51v, 2026-12-09: no answer at any speed): the
        // pins' functions and directions, the 32 kHz clock's pin, OSCC
        {
            let _ = write!(out, "  as found:");
            for pin in [10u8, 42, 43, 44, 45] {
                let _ = write!(
                    out,
                    " GPIO{pin} fn {} {} {}",
                    gpio.function(pin),
                    if gpio.is_output(pin) { "out" } else { "in" },
                    u8::from(gpio.read(pin))
                );
            }
            let _ = writeln!(out, ", OSCC 0x{:08X}", rt::oscc());
        }
        for (pin, f) in PINS {
            gpio.set_function(pin, f);
        }
        let mut port = Uart {
            uart: PxaUart::new(bt),
            framer: Framer::default(),
            link: rp_drv_brf6150::ll::Link::new(),
            slept: 0,
            heard: 0,
            last: [([0; 12], 0); 4],
        };
        let _ = port.serial(BAUD, true);
        let _ = writeln!(out, "  {BAUD} baud, 8N1, flow control, FIFO on");

        // 3. The radio's version.
        let _ = writeln!(out, "step 3 of {STEPS}: the radio's version");
        // The radio reset by its own line (CPLD 0x18 bit 0, active low,
        // bluetooth.md: Dell's power-down holds it, its power-up releases
        // it and waits 300 ms), its power left as found: Windows Mobile's
        // radio answered nothing at any speed (the X51v, 2026-12-09), and
        // after a reset a BRF6150 speaks at 115,200, awake.
        cpld.clear(RESET_REG, RESET_BIT);
        rt::delay_us(10_000);
        cpld.set(RESET_REG, RESET_BIT);
        rt::delay_us(300_000);
        let _ = writeln!(
            out,
            "  the radio reset (CPLD 0x18 bit 0 held 10 ms), 300 ms"
        );
        let mut buf = [0u8; 260];
        let t0 = rt::ticks();
        // The radio as Windows Mobile left it: at the reset's 115,200 baud,
        // or at the 921,600 its script set, awake or in HCILL's sleep (the
        // X51v, 2026-12-09: no answer at 115,200 awake with Bluetooth on).
        // HCI Reset is harmless at each; the first answer wins, each try
        // logged.
        let mut answered = None;
        for (baud, asleep, flow) in TRIES {
            let _ = port.serial(baud, true);
            port.link = if asleep {
                rp_drv_brf6150::ll::Link::asleep()
            } else {
                rp_drv_brf6150::ll::Link::new()
            };
            port.uart.flow(flow);
            port.framer = Framer::default();
            while port.uart.read_byte().is_some() {}
            let how = if asleep { "woken first" } else { "as found" };
            let fl = if flow { "flow" } else { "no flow" };
            let msr = port.uart.modem_status();
            let r = ask(&mut port, hci::RESET, &mut buf);
            // what the line did: CTS before, the transmitter after, bytes
            // heard (a sleep byte counts; a packet that isn't the answer
            // shows as a wrong answer)
            let lsr = port.uart.line_status();
            let _ = writeln!(
                out,
                "  HCI Reset at {baud} baud, {fl}, {how}: {}; CTS {}, sent {}, sleep bytes {}",
                match r {
                    Ok(_) => "answered",
                    Err(Error::Port) => "no answer",
                    Err(_) => "a wrong answer",
                },
                u8::from(msr & (1 << 4) != 0),
                if lsr & (1 << 6) != 0 {
                    "all"
                } else {
                    "not all (held)"
                },
                port.slept,
            );
            if r.is_ok() {
                answered = Some(baud);
                break;
            }
        }
        if answered.is_none() {
            let _ = writeln!(out, "  no answer to HCI Reset at any speed");
            finish()
        }
        let v = match ask(&mut port, hci::READ_LOCAL_VERSION, &mut buf) {
            Ok(v) if v.len() >= 8 => [v[0], v[3], v[4], v[5], v[6], v[7]],
            other => {
                let _ = writeln!(out, "  no version: {other:?}");
                finish()
            }
        };
        let maker = u16::from_le_bytes([v[2], v[3]]);
        let sub = u16::from_le_bytes([v[4], v[5]]);
        let (chip, major, minor) = script_numbers(sub);
        let _ = writeln!(
            out,
            "  HCI {}, LMP {}, maker {maker}, subversion 0x{sub:04X}: TIInit_{chip}_{major}_{minor}.bts, in {} us",
            v[0],
            v[1],
            us_since(t0)
        );

        // 4. TI's script from the card, checked whole.
        let _ = writeln!(out, "step 4 of {STEPS}: TI's script from the card");
        let Some(scratch) = devices::take_scratch() else {
            let _ = writeln!(out, "  no scratch memory");
            finish()
        };
        let (file, rest) = scratch.split_at_mut(SCRIPT_ROOM);
        let (fat, _) = rest.split_at_mut(FAT_ROOM);
        let mut path = Path::new();
        let _ = write!(path, "{SCRIPT_DIR}TIInit_{chip}_{major}_{minor}.bts");
        let len = match read_file(path.as_str(), file, fat) {
            Ok(n) => n,
            Err(why) => {
                let _ = writeln!(out, "  {}: {why}", path.as_str());
                finish()
            }
        };
        let script = match Script::parse(&file[..len]) {
            Ok(s) => s,
            Err(e) => {
                let _ = writeln!(
                    out,
                    "  {}: refused whole ({e:?}), nothing sent",
                    path.as_str()
                );
                finish()
            }
        };
        let _ = writeln!(
            out,
            "  {}: {len} bytes, {} actions, checked whole",
            path.as_str(),
            script.actions().count()
        );

        // 5. The script run.
        let _ = writeln!(out, "step 5 of {STEPS}: the script run");
        let t0 = rt::ticks();
        match run(&script, &mut port) {
            Ok(n) => {
                let _ = writeln!(
                    out,
                    "  set up: {n} commands answered as the script waits, in {} us",
                    us_since(t0)
                );
            }
            Err(e) => {
                let _ = writeln!(
                    out,
                    "  stopped: {e:?}, after {} us; CTS {}, {} bytes heard in all",
                    us_since(t0),
                    u8::from(port.uart.modem_status() & (1 << 4) != 0),
                    port.heard
                );
                for (p, n) in port.last {
                    if n != 0 {
                        let _ = write!(out, "  heard {n} bytes:");
                        for b in &p[..n.min(12)] {
                            let _ = write!(out, " {b:02X}");
                        }
                        let _ = writeln!(out);
                    }
                }
                // where the radio is now (the X51v 2026-12-09: no answer
                // to the first command after the script's 921,600): its
                // version asked at the new speed at once, after a pause,
                // then at the old one; harmless at each
                for (baud, pause) in [(921_600u32, 0u32), (921_600, 50), (BAUD, 0)] {
                    let _ = port.serial(baud, true);
                    port.framer = Framer::default();
                    port.delay(pause);
                    while port.uart.read_byte().is_some() {
                        port.heard += 1;
                    }
                    let before = port.heard;
                    let r = ask(&mut port, hci::READ_LOCAL_VERSION, &mut buf);
                    let _ = writeln!(
                        out,
                        "  version at {baud} baud after {pause} ms: {}; CTS {}, {} bytes heard",
                        match r {
                            Ok(_) => "answered",
                            Err(Error::Port) => "no answer",
                            Err(_) => "a wrong answer",
                        },
                        u8::from(port.uart.modem_status() & (1 << 4) != 0),
                        port.heard - before
                    );
                }
                finish()
            }
        }

        // 6. The radio's address.
        let _ = writeln!(out, "step 6 of {STEPS}: the radio's address");
        match ask(&mut port, hci::READ_BD_ADDR, &mut buf) {
            Ok(a) if a.len() >= 6 => {
                let _ = writeln!(
                    out,
                    "  the radio's address {:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                    a[5], a[4], a[3], a[2], a[1], a[0]
                );
            }
            other => {
                let _ = writeln!(out, "  no address: {other:?}");
            }
        }

        // Idle 400 ms, listening: a radio with TI's sleep on goes to sleep
        // (0x30, answered 0x31), so step 7's first command wakes it.
        {
            let mut none = [0u8; 8];
            let _ = port.framed(&mut none, 400);
        }
        let asleep = port.link.state() == rp_drv_brf6150::ll::State::Asleep;
        let _ = writeln!(
            out,
            "  idle 400 ms: {}",
            if asleep {
                "the radio went to sleep (TI's HCILL), answered"
            } else {
                "the radio stayed awake"
            }
        );

        // 7. Devices in range (`rp_bt`): listed as they answer, nearest
        // first, then named.
        let _ = writeln!(out, "step 7 of {STEPS}: devices in range");
        look_around(&mut out, &mut port);
        let _ = writeln!(
            out,
            "  sleep bytes seen: {} (the link {:?} at the end)",
            port.slept,
            port.link.state()
        );
        finish()
    }

    /// Step 7: an inquiry with signal strength and the devices' names, the
    /// list as each answer changes it. Its own frame (the stack rule).
    #[inline(never)]
    fn look_around(out: &mut impl Write, port: &mut Uart) {
        use rp_bt::inquiry::{Do, Inquiry, Named};
        let t0 = rt::ticks();
        let ms = || (us_since(t0) / 1000) as u32;
        let mut q = Inquiry::new();
        let mut cmd = [0u8; 16];
        let mut buf = [0u8; 260];
        let mut d = q.start(&mut cmd);
        let mut first_at = None;
        loop {
            match d {
                Do::Send(n) => {
                    if port.send(&cmd[..n]).is_err() {
                        let _ = writeln!(out, "  the radio is gone");
                        return;
                    }
                }
                Do::Changed => {
                    let n = q.devices().count();
                    if first_at.is_none() {
                        first_at = Some(ms());
                    }
                    let _ = writeln!(out, "  {n} listed at {} ms", ms());
                }
                Do::Done => break,
                Do::Failed(s) => {
                    let _ = writeln!(out, "  the inquiry refused: status {s:#04x}");
                    return;
                }
                Do::Wait => {}
            }
            if ms() > 20_000 {
                let _ = writeln!(out, "  no end in 20 s");
                break;
            }
            d = match port.packet(&mut buf, 50) {
                Ok(n) => q.on_event(&buf[..n], ms(), &mut cmd),
                Err(Error::Port) => q.on_tick(ms(), &mut cmd),
                Err(e) => {
                    let _ = writeln!(out, "  receive: {e:?}");
                    return;
                }
            };
        }
        let _ = writeln!(
            out,
            "  done in {} ms, the first device at {} ms, signal {}",
            ms(),
            first_at.unwrap_or(0),
            if q.with_rssi() {
                "measured"
            } else {
                "not given"
            }
        );
        for dv in q.devices() {
            let a = dv.found.addr;
            let _ = write!(
                out,
                "  {:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X} class {:06X} {} dBm: ",
                a[5],
                a[4],
                a[3],
                a[2],
                a[1],
                a[0],
                dv.found.class,
                dv.found.rssi.map_or(0, i16::from)
            );
            let _ = match (dv.named, dv.name()) {
                (Named::Known, Some(n)) => writeln!(out, "\"{n}\""),
                (Named::NoAnswer, _) => writeln!(out, "no name (no answer)"),
                _ => writeln!(out, "no name"),
            };
        }
    }

    /// A path built on the stack.
    struct Path {
        b: [u8; 64],
        n: usize,
    }

    impl Path {
        const fn new() -> Self {
            Self { b: [0; 64], n: 0 }
        }
        fn as_str(&self) -> &str {
            core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
        }
    }

    impl Write for Path {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let to = self
                .b
                .get_mut(self.n..self.n + s.len())
                .ok_or(core::fmt::Error)?;
            to.copy_from_slice(s.as_bytes());
            self.n += s.len();
            Ok(())
        }
    }

    /// The file at `path` on the SD card into `buf`: its length, or why
    /// not.
    fn read_file(path: &str, buf: &mut [u8], fat: &mut [u8]) -> Result<usize, &'static str> {
        let (mmc, dma) = (
            rt::take_mmc().ok_or("no SD controller")?,
            rt::take_dma(rp_hal_pxa27x::dma_map::SD).ok_or("no DMA channel")?,
        );
        let mut sd =
            SdCard::try_init(PxaMmc::with_dma(mmc, dma).with_clock(rt::ticks, rt::TICK_HZ))
                .map_err(|_| "no SD card")?;
        let block = fat
            .first_chunk_mut::<{ rp_drv_sdcard::BLOCK }>()
            .ok_or("no room for a sector")?;
        sd.read(0, block).map_err(|_| "card read")?;
        let start = mbr_partitions(block)
            .and_then(|p| p[0])
            .map_or(0, |p| p.start);
        let mut vol = AnyVolume::mount(Fed(&mut sd), start).map_err(|_| "not FAT or exFAT")?;
        let mut have = 0usize;
        let mut fits = true;
        vol.read_back(path, fat, &mut |piece| {
            let end = have + piece.len();
            match buf.get_mut(have..end) {
                Some(to) => {
                    to.copy_from_slice(piece);
                    have = end;
                }
                None => fits = false,
            }
        })
        .map_err(|_| "not on the card (tools/romdump extract takes it from your ROM)")?;
        if fits {
            Ok(have)
        } else {
            Err("larger than any TI script: refused")
        }
    }

    fn finish() -> ! {
        let _ = writeln!(devices::RunLog, "{MARKER}");
        if devices::loader_present() {
            rt::delay_us(3_000_000);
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
