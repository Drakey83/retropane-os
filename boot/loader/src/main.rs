//! RetroPane's resident loader (ADR-0012 step U3).
//!
//! Started once by HaRET, it moves itself to its reserved home at
//! `0xA8400000` and waits for an image from the PC, over the USB serial port
//! (the device) or the FFUART (the emulator, and an optional cable). A
//! complete, CRC-checked image goes to `0xA8008000` and starts exactly as if
//! HaRET had started it. So a new build reaches the device in about a second,
//! with nobody copying files or tapping HaRET.
//!
//! A file frame instead replaces a file on the SD card (ADR-0013): the
//! loader itself, HaRET, its script. Copy-then-swap in `rp-fat`, then the
//! contents are read back and checked against the frame's CRC before the
//! loader says OK, so what the PC sent is what the card holds.
//!
//! Meanwhile the SD card is a drive on the PC (ADR-0014): a USB mass
//! storage interface next to the serial port. The two never write the card
//! at once: a file frame is refused while the PC is writing, and after one
//! the PC is told the medium changed, so it re-reads the volume.
//!
//! Protocol: `rp-loadproto`. PC side: `cargo xtask load <image>`,
//! `cargo xtask put <file>`.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed on serial once the loader is waiting (also the READY line).
pub const MARKER: &str = "RPLOAD1 READY";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_cf::CfCard;
    use rp_drv_cpld::{Cpld, handover};
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_mbx_display::crash;
    use rp_drv_pxa_gpio::Gpio;
    use rp_drv_pxa_mmc::PxaMmc;
    use rp_drv_pxa_pwm::Backlight;
    use rp_drv_pxa_uart::PxaUart;
    use rp_drv_pxa_udc::{Bulk, Layout, Udc};
    use rp_drv_sdcard::{SdCard, mbr_partitions};
    use rp_fat::{AnyVolume, Guard, Volume, mkfs};
    use rp_hal_api::{BlockDevice, BlockError};
    use rp_hal_pxa27x::diag;
    use rp_hal_pxa27x::dma::Dma;
    use rp_hal_pxa27x::{Mmio, dma_map, handback, handoff, rt};
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::atags::{self, Bit3};
    use rp_hal_x51v::bootlog::{self, BootLog};
    use rp_hal_x51v::devices::{self, IMAGE_BASE};
    use rp_hal_x51v::{cardlog, cardsink};
    use rp_loadproto::{Frame, Kind, LoadError, READY, Receiver, crc32_update, feed_slice};
    use rp_usb_msc::{BulkPipe, Msc, Storage};

    rp_hal_pxa27x::entry!(main);

    mod mtp;

    /// The CPLD, with the shadow table every program shares.
    type BoardCpld = Cpld<Mmio, handover::Table<'static>>;

    /// GPIO2 (AxDroid's guess for the D+ pull-up: measured, it isn't; the
    /// pull-up is hard-wired) and the cable detect (docs/hw/udc.md).
    const USB_PULLUP: u8 = 2;
    const USB_DETECT: u8 = 14;
    /// OS timer ticks (3.25 MHz) between READY lines and status redraws.
    const TICK_1S: u32 = 3_250_000;
    const STATUS_H: usize = 6 * 16;
    /// Quiet time (no input, no drive commands, nothing to send) before the
    /// loader sleeps between polls: 50 ms.
    const QUIET: u32 = TICK_1S / 20;
    /// The crash screen's height (docs: crash screen), when the previous
    /// program crashed or hung.
    const CRASH_H: usize = 320;
    /// How long a loaded image may run without returning or feeding the
    /// watchdog (the probe, the slowest, takes about 15 s on the device).
    const RUN_LIMIT: u32 = 30 * TICK_1S;
    /// A loader started as an image (a new build tried from RAM, the old
    /// one still on the card) under a run's watchdog stops feeding it if no
    /// PC program opens its port and no frame arrives within this time: a
    /// build whose USB doesn't work resets the Axim back to the card's
    /// loader instead of holding it.
    const LINK_PATIENCE: u32 = 90 * TICK_1S;
    /// A frame whose bytes stop arriving for this long is abandoned.
    const FRAME_PATIENCE: u32 = 2 * TICK_1S;
    /// The end of the image area, kept for searching the FAT for free
    /// clusters and for reading a written file back (the bigger it is, the
    /// fewer card commands each takes).
    const SCRATCH: usize = 64 * 1024;

    /// The SD card.
    type Sd = SdCard<PxaMmc<Mmio, Dma>>;

    /// Staging buffer for the drive's block transfers (in the scratch
    /// area, not the image): two 16 KiB halves, each one card command and
    /// one USB DMA transfer, the card working on one while the USB link
    /// moves the other (item 74). Smaller halves shorten a write's two
    /// ends that can't overlap (the first half's arrival, the last half's
    /// card write before the status); measured against 32 KiB halves.
    const MSC_BUF: usize = 32 * 1024;
    // The drive's largest DMA transfer (the whole buffer, for a unit that
    // doesn't overlap) fits the USB controller's chain.
    const _: () = assert!(MSC_BUF <= dma_map::max_bytes(dma_map::UDC));
    /// The drive's serial number: the USB serial string (16 hex digits).
    const MSC_SERIAL: &[u8] = b"5250323630303031";
    /// How long the PC may try to enumerate a layout without configuring it
    /// before the loader offers the other one (composite <-> serial only).
    const LAYOUT_PATIENCE: u32 = 25 * TICK_1S;

    /// The SD card as the drive's logical unit 0 (absent when no card
    /// answered at startup). Writable by the PC like any drive, except what
    /// boots the device: a [`Guard`] refuses writes that would change the
    /// boot files or the card's layout (docs/security.md). When no guard can
    /// be built (exFAT, a boot file too fragmented) the card is read-only.
    /// `cargo xtask drive ro` makes it read-only anyway.
    struct Lun {
        card: Option<Sd>,
        /// The controller, kept when no card initialised, for a card
        /// inserted later.
        spare: Option<PxaMmc<Mmio, Dma>>,
        writable: bool,
        /// What the PC may not change, built from the card as it is now;
        /// `None` with no card or when it couldn't be built.
        guard: Option<Guard>,
        /// The first partition's start, read with the guard (MTP's card
        /// calls use it without a sector buffer of their own each time).
        part_start: Option<u32>,
        /// Offered to the PC (`drive off` makes it "no medium", like an
        /// empty card reader: the PC stops using it at once).
        offered: bool,
        /// A card is in the slot (GPIO12 low, docs/hw/sd.md).
        inserted: bool,
        /// The card's lock switch is on (GPIO27 high).
        locked: bool,
        /// The slot's last reading, for debouncing: acted on only when two
        /// readings a second apart agree.
        seen: (bool, bool),
        /// The volume's dirty flag as the loader found the card (at start
        /// or when inserted), before the PC touched it: tells a flag left
        /// by Windows Mobile or a reset from one Windows set while mounted.
        dirty_found: Option<bool>,
        /// Why the card in the slot didn't start (the SD driver's error),
        /// reported with "no card" instead of dropped (2026-10-24: a 512 MB
        /// card read as no card with no reason, testing-discipline rule 6).
        init_error: Option<&'static str>,
    }

    /// The power button (GPIO0, docs/hw/README.md).
    const POWER_BUTTON: u8 = 0;
    /// A press must hold this long (OS timer ticks: 30 ms) to count.
    const DEBOUNCE: u32 = 3_250_000 / 1000 * 30;

    /// The power button: a debounced press is a change away from the level
    /// the button rested at when the loader started, so its polarity needn't
    /// be known (unconfirmed on the device). A press turns the screen off,
    /// the next one back on at the level it had, as phones do.
    struct PowerButton {
        rest: bool,
        down: bool,
        since: u32,
        saved_level: Option<u32>,
    }

    impl PowerButton {
        fn new(gpio: &mut Gpio<Mmio>) -> Self {
            gpio.make_input(POWER_BUTTON);
            Self {
                rest: gpio.read(POWER_BUTTON),
                down: false,
                since: rt::ticks(),
                saved_level: None,
            }
        }

        /// Returns `true` once per press (when it has held for [`DEBOUNCE`]).
        fn pressed(&mut self, gpio: &mut Gpio<Mmio>) -> bool {
            let down = gpio.read(POWER_BUTTON) != self.rest;
            if down != self.down {
                self.down = down;
                self.since = rt::ticks();
                return false;
            }
            if down && self.since != 0 && rt::ticks().wrapping_sub(self.since) >= DEBOUNCE {
                self.since = 0; // reported; wait for the release
                return true;
            }
            false
        }

        /// Screen off (remembering the level) or back on.
        fn toggle(&mut self, bl: &mut Backlight<Mmio>) -> bool {
            match self.saved_level.take() {
                Some(level) => {
                    bl.fade_to(level, &mut |us| rt::delay_us(us));
                    true
                }
                None => {
                    self.saved_level = Some(bl.level());
                    bl.fade_to(0, &mut |us| rt::delay_us(us));
                    false
                }
            }
        }
    }

    /// SD slot switches (measured on the X51v, docs/hw/sd.md).
    const SD_DETECT: u8 = 12;
    /// CompactFlash card detect (docs/hw/cf.md): low = a card in the slot,
    /// but only while the slot is powered: unpowered, it sticks at "no card"
    /// after a removal (`rp-cfdetect`, 2026-10-16). The fallback when there's
    /// no CPLD; [`cf_card_in`] reads the CPLD's status bit instead.
    const CF_DETECT: u8 = 13;
    /// CompactFlash slot power / READY (docs/hw/cf.md): high while the
    /// slot is powered (CPLD `0x16` bit 1 + `0x10` bit 12). The card's
    /// RESET is CPLD `0x18` bit 1; AxDroid's GPIO36 isn't CF at all.
    const CF_READY: u8 = 84;
    /// Board reset (docs/hw/README.md "Software reset"): driven high by
    /// Windows Mobile's own reboot, after GPIO15 is driven low.
    const BOARD_RESET: u8 = 99;
    const BOARD_RESET_PREP: u8 = 15;
    const SD_LOCK: u8 = 27;

    impl Lun {
        /// Reads the slot's switches once a second; a change that holds for
        /// two readings is acted on: a card taken out is no longer offered,
        /// a card put in is initialised (hot swap). Returns whether the PC
        /// should be told the medium changed.
        #[inline(never)]
        fn poll_slot(&mut self, gpio: &mut Gpio<Mmio>) -> bool {
            let now = (!gpio.read(SD_DETECT), gpio.read(SD_LOCK));
            let stable = now == self.seen;
            self.seen = now;
            if !stable || (now.0 == self.inserted && now.1 == self.locked) {
                return false;
            }
            let (inserted, locked) = now;
            if inserted && !self.inserted {
                // A (new) card: initialise it on the controller we have.
                let host = match self.card.take() {
                    Some(old) => Some(old.into_inner()),
                    None => self.spare.take(),
                };
                if let Some(host) = host {
                    match SdCard::try_init(host) {
                        Ok(card) => {
                            self.card = Some(card);
                            self.init_error = None;
                        }
                        Err((e, host)) => {
                            self.spare = Some(host);
                            self.init_error = Some(e.name());
                        }
                    }
                }
            }
            if !inserted {
                self.init_error = None;
            }
            self.inserted = inserted;
            self.locked = locked;
            self.refresh_guard();
            self.dirty_found = self.dirty_flag();
            true
        }

        /// The volume's "not cleanly unmounted" flag as it is on the card:
        /// FAT32's boot sector byte 0x41 bit 0 (set by Windows while it
        /// writes; its "problem with this drive" notice when found set),
        /// exFAT's VolumeDirty. `None` with no card or another layout.
        fn dirty_flag(&mut self) -> Option<bool> {
            let sd = self.card.as_mut()?;
            let start = partition_start(sd).ok()?;
            let mut b = [0u8; 512];
            sd.read_blocks(start, &mut b).ok()?;
            if &b[82..90] == b"FAT32   " {
                Some(b[0x41] & 1 != 0)
            } else if &b[3..11] == b"EXFAT   " {
                Some(b[106] & 2 != 0)
            } else {
                None
            }
        }

        /// Rebuilds the guard from the card as it is now (after start-up, a
        /// card change, or anything the loader wrote); `true` when the PC's
        /// view of the protection changed.
        fn refresh_guard(&mut self) -> bool {
            let was = self.read_only();
            self.part_start = self.card.as_mut().and_then(|sd| partition_start(sd).ok());
            let start = self.part_start;
            self.guard = None;
            if let Some((sd, start)) = self.card.as_mut().zip(start)
                && let Ok(mut vol) = AnyVolume::mount(Fed::Sd(sd), start)
            {
                guard_with_icon(&mut vol, &BOOT_FILES, DEVICE_ICON, &mut self.guard);
            }
            was != self.read_only()
        }
    }

    impl BlockDevice for Lun {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            self.card
                .as_mut()
                .ok_or(BlockError::Device)?
                .read_blocks(lba, buf)
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let guard = match &self.guard {
                Some(g) if self.writable && !self.locked && g.allows(lba, buf) => g,
                _ => return Err(BlockError::ReadOnly),
            };
            let card = self.card.as_mut().ok_or(BlockError::Device)?;
            write_unviewed(guard, lba, buf, &mut |at, b| card.write_blocks(at, b))
        }
    }

    /// Writes what the PC sent, with the real attributes of the boot files'
    /// entries put back where it wrote them as it was shown them (hidden +
    /// system + read-only: `Guard::view`, ADR-0014 rule 3): sector by sector
    /// when a protected entry is among them (a directory sector, rarely),
    /// else as sent.
    fn write_unviewed(
        guard: &Guard,
        lba: u32,
        buf: &[u8],
        write: &mut dyn FnMut(u32, &[u8]) -> Result<(), BlockError>,
    ) -> Result<(), BlockError> {
        let n = (buf.len() / rp_drv_sdcard::BLOCK) as u32;
        if !guard.touches(lba, n) {
            return write(lba, buf);
        }
        for (s, i) in buf
            .as_chunks::<{ rp_drv_sdcard::BLOCK }>()
            .0
            .iter()
            .zip(0u32..)
        {
            let mut sector = [0u8; rp_drv_sdcard::BLOCK];
            sector.copy_from_slice(s);
            guard.unview(lba + i, &mut sector);
            write(lba + i, &sector)?;
        }
        Ok(())
    }

    impl Storage for Lun {
        fn blocks(&self) -> u32 {
            self.card.as_ref().map_or(0, SdCard::blocks)
        }
        fn present(&self) -> bool {
            self.offered && self.inserted && self.card.as_ref().is_some_and(|c| c.blocks() > 0)
        }
        fn read_only(&self) -> bool {
            !self.writable || self.locked || self.guard.is_none()
        }
        fn product(&self) -> &[u8; 16] {
            b"SD card         "
        }
        fn view(&self, lba: u32, buf: &mut [u8]) {
            if let Some(g) = &self.guard {
                g.view(lba, buf);
            }
        }
        // Item 58: with DMA reads on, the card's waits send the previous
        // chunk to the PC, so the drive overlaps and reads ahead.
        fn overlaps(&self) -> bool {
            self.card.as_ref().is_some_and(|c| c.host().dma_allowed().0)
        }
        fn read_blocks_while(
            &mut self,
            lba: u32,
            buf: &mut [u8],
            wait: &mut dyn FnMut(),
        ) -> Result<(), BlockError> {
            let card = self.card.as_mut().ok_or(BlockError::Device)?;
            card.read_many_while(lba, buf, wait)
                .map_err(|_| BlockError::Device)
        }
    }

    /// The UDC's mass storage endpoints as the drive's bulk pipe, with the
    /// UDC's DMA channel for whole halves of the drive's buffer (item 74).
    struct Pipe<'a>(&'a mut Udc<Mmio>, Option<&'a mut Dma>);

    impl BulkPipe for Pipe<'_> {
        fn read_packet(&mut self, buf: &mut [u8; 64]) -> Option<usize> {
            self.0.msc_read(buf)
        }
        fn can_write(&mut self) -> bool {
            self.0.msc_can_write()
        }
        fn write_packet(&mut self, data: &[u8]) {
            self.0.msc_write(data);
        }
        fn service(&mut self) {
            self.0.poll();
        }
        fn send_dma(&mut self, data: &[u8]) -> bool {
            use rp_hal_api::DmaEngine;
            let Some(d) = self.1.as_deref_mut() else {
                return false;
            };
            // The channel first: the endpoint asks for data once DME is on.
            let ok = self.0.configured()
                && d.arm_to_device(Udc::<Mmio>::dma_port(Bulk::StorageIn), data);
            if ok {
                self.0.set_dma(Bulk::StorageIn, true);
            }
            ok
        }
        fn receive_dma(&mut self, buf: &mut [u8]) -> bool {
            use rp_hal_api::DmaEngine;
            let Some(d) = self.1.as_deref_mut() else {
                return false;
            };
            let ok = self.0.configured()
                && d.arm_from_device(Udc::<Mmio>::dma_port(Bulk::StorageOut), buf);
            if ok {
                self.0.set_dma(Bulk::StorageOut, true);
            }
            ok
        }
        fn dma_done(&mut self) -> Option<bool> {
            use rp_hal_api::DmaEngine;
            let d = self.1.as_deref_mut()?;
            // A bus reset meanwhile handed the endpoints back: the transfer
            // can't finish (the command is abandoned anyway).
            let r = if self.0.dma_on(Bulk::StorageIn) || self.0.dma_on(Bulk::StorageOut) {
                d.done()?
            } else {
                d.abort();
                false
            };
            if self.0.dma_on(Bulk::StorageIn) {
                self.0.dma_in_end(Bulk::StorageIn, 0);
            }
            self.0.set_dma(Bulk::StorageIn, false);
            self.0.set_dma(Bulk::StorageOut, false);
            Some(r)
        }
        fn dma_abort(&mut self) {
            use rp_hal_api::DmaEngine;
            if let Some(d) = self.1.as_deref_mut() {
                d.abort();
            }
            self.0.set_dma(Bulk::StorageIn, false);
            self.0.set_dma(Bulk::StorageOut, false);
        }
    }

    /// Milliseconds, smooth through the OS timer's 22-minute wrap (the
    /// loader runs for hours: `ticks() / 3250` fell back to 0 every 22
    /// minutes, breaking the host-write guard and the media-change timer).
    #[inline(always)]
    fn now_ms() -> u32 {
        rt::uptime_ms()
    }

    /// A reply line built on the stack.
    /// One reply line. 512 bytes: `cf`'s reply (the card, both timings,
    /// the slot's diagnostics) outgrew 256 and lost its detect count
    /// (2026-10-25).
    struct Line {
        buf: [u8; LINE],
        len: usize,
    }

    const LINE: usize = 512;

    impl Line {
        const fn new() -> Self {
            Self {
                buf: [0; LINE],
                len: 0,
            }
        }
        fn as_str(&self) -> &str {
            core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
        }
    }

    impl Write for Line {
        /// Text past the buffer is cut, but a line's end (`\r\n` or `\n`)
        /// always fits: its last two bytes are kept for it. The PC reads a
        /// reply to its end, so a cut one must still end (a long `cf log`
        /// once lost its `\r\n` and the PC waited for it).
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let (body, end) = match s.strip_suffix("\r\n") {
                Some(b) => (b, "\r\n"),
                None => s.strip_suffix('\n').map_or((s, ""), |b| (b, "\n")),
            };
            let room = (self.buf.len() - 2).saturating_sub(self.len);
            let mut n = body.len().min(room);
            while !body.is_char_boundary(n) {
                n -= 1;
            }
            self.buf[self.len..self.len + n].copy_from_slice(&body.as_bytes()[..n]);
            self.len += n;
            let k = end.len().min(self.buf.len() - self.len);
            self.buf[self.len..self.len + k].copy_from_slice(&end.as_bytes()[..k]);
            self.len += k;
            Ok(())
        }
    }

    /// Powers the card and identifies it.
    #[inline(never)]
    #[allow(clippy::type_complexity)]
    fn open_card() -> (
        Option<Sd>,
        Option<PxaMmc<Mmio, Dma>>,
        [u16; 16],
        Option<(BoardCpld, handover::Source)>,
        Option<&'static str>,
        Option<[u32; handover::WORDS]>,
    ) {
        let Some((mut cpld, table)) = devices::take_cpld() else {
            return (None, None, [0; 16], None, None, None);
        };
        // The shared table as found, before `adopt` rewrites it in
        // RetroPane's format (R193's start-up log: does Windows Mobile 2003
        // keep one here?).
        let raw = Some(*table);
        let (Some(mmc), Some(dma)) = (rt::take_mmc(), rt::take_dma(dma_map::SD)) else {
            let (mut cpld, source) = Cpld::adopt(cpld, table);
            cpld.light_driver(true);
            return (None, None, [0; 16], Some((cpld, source)), None, raw);
        };
        // Diagnostics (CF power hunt): the CPLD's registers as Windows
        // Mobile left them, read before our first write. Reads only; whether
        // they read back at all is one of the questions (docs/hw/cpld.md).
        let found: [u16; 16] =
            core::array::from_fn(|k| rp_hal_api::RegisterBus16::read16(&mut cpld, k * 2));
        // One CPLD for the loader's whole life, its shadow seeded from the
        // table every program shares (Windows Mobile's at HaRET's hand-off):
        // it keeps the backlight's, the SD card's, the CF slot's and the
        // Wi-Fi's bits in shared registers from undoing each other.
        let (mut cpld, source) = Cpld::adopt(cpld, table);
        // a program that crashed in the dark left the light's driver off
        cpld.light_driver(true);
        cpld.set_sd_power(true);
        rt::delay_us(10_000);
        match SdCard::try_init(PxaMmc::with_dma(mmc, dma).with_clock(rt::ticks, rt::TICK_HZ)) {
            Ok(card) => (Some(card), None, found, Some((cpld, source)), None, raw),
            Err((e, host)) => (
                None,
                Some(host),
                found,
                Some((cpld, source)),
                Some(e.name()),
                raw,
            ),
        }
    }

    /// "No card", or why the card in the slot didn't start.
    fn no_card(why: Option<&'static str>, out: &mut Line) {
        let _ = match why {
            Some(e) => write!(out, "RPL ERR card: a card is in but didn't start: {e}\r\n"),
            None => out.write_str("RPL ERR card: no card\r\n"),
        };
    }

    /// Where the card's first partition starts (0: no partition table).
    fn partition_start(sd: &mut Sd) -> Result<u32, &'static str> {
        let mut block = [0u8; rp_drv_sdcard::BLOCK];
        sd.read(0, &mut block).map_err(|_| "card read")?;
        Ok(mbr_partitions(&block)
            .and_then(|p| p[0])
            .map_or(0, |p| p.start))
    }

    /// Mounts the card's first partition afresh: the PC may have written
    /// it (as a drive) since the last time, so nothing cached is trusted.
    fn mount(sd: &mut Sd) -> Result<Volume<Fed<'_>>, &'static str> {
        let start = partition_start(sd)?;
        Volume::mount(Fed::Sd(sd), start).map_err(|_| "not FAT")
    }

    /// Mounts the first partition as FAT32 or exFAT, for storing files.
    fn mount_any(sd: &mut Sd) -> Result<AnyVolume<Fed<'_>>, &'static str> {
        let start = partition_start(sd)?;
        AnyVolume::mount(Fed::Sd(sd), start).map_err(|_| "not FAT or exFAT")
    }

    /// [`mount_any`] for the CF card's first partition (the card log's
    /// half on it, `cf:` paths).
    fn mount_cf(cf: &mut CfLun) -> Result<AnyVolume<Fed<'_>>, &'static str> {
        let card = match &mut cf.slot {
            CfSlot::Card(c) if cf.inserted => c,
            _ => return Err("no CF card"),
        };
        let mut block = [0u8; rp_drv_cf::SECTOR];
        card.read_blocks(0, &mut block)
            .map_err(|_| "CF card read")?;
        let start = mbr_partitions(&block)
            .and_then(|p| p[0])
            .map_or(0, |p| p.start);
        AnyVolume::mount(Fed::Cf(card), start).map_err(|_| "not FAT or exFAT")
    }

    /// The volume a path names: `cf:` first for the CF card's, else the
    /// SD card's; and the path on it.
    fn mount_path<'a>(
        lun: &'a mut Lun,
        cf: &'a mut CfLun,
        path: &'a str,
    ) -> Result<(AnyVolume<Fed<'a>>, &'a str), &'static str> {
        if let Some(rest) = path.strip_prefix("cf:") {
            return Ok((mount_cf(cf)?, rest));
        }
        let sd = lun.card.as_mut().ok_or("no card")?;
        Ok((mount_any(sd)?, path))
    }

    /// The card as the file systems see it: every block read or written
    /// also keeps the watchdog fed (if a run armed it). A long command that
    /// is making progress (checking a 4 GB card reads ~34,000 blocks, about
    /// 40 s) is then never taken for a hang, while a real hang, which reads
    /// nothing, still is. Found on the device: `card check` reset the Axim.
    /// The CF card too (the card log's half, `cf:` paths): one device
    /// type, so the loader carries one copy of the file systems.
    enum Fed<'a> {
        Sd(&'a mut Sd),
        Cf(&'a mut CfCard<Mmio, Mmio, Option<Dma>>),
        /// A card as the PC may change it (MTP, ADR-0037 rule 5): writes
        /// through its guard. One disk type for every file-system user
        /// keeps `rp-fat` built once in the loader.
        PcSd(&'a mut Lun),
        PcCf(&'a mut CfLun),
    }

    impl Fed<'_> {
        /// The SD card's error behind a failure, for the reply.
        fn note(&self) -> Note {
            match self {
                Fed::Sd(sd) => card_note(sd),
                Fed::PcSd(lun) if let Some(sd) = lun.card.as_ref() => card_note(sd),
                Fed::Cf(_) | Fed::PcSd(_) | Fed::PcCf(_) => Note {
                    what: "",
                    failure: None,
                    status: 0,
                },
            }
        }

        /// Read commands the SD card has had.
        fn reads(&self) -> u32 {
            match self {
                Fed::Sd(sd) => sd.reads(),
                Fed::PcSd(lun) => lun.card.as_ref().map_or(0, SdCard::reads),
                Fed::Cf(_) | Fed::PcCf(_) => 0,
            }
        }
    }

    impl BlockDevice for Fed<'_> {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            keep_alive();
            match self {
                Fed::Sd(sd) => sd.read_blocks(lba, buf),
                Fed::Cf(cf) => cf.read_blocks(lba, buf),
                Fed::PcSd(lun) => lun.read_blocks(lba, buf),
                Fed::PcCf(cf) => cf.read_blocks(lba, buf),
            }
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            keep_alive();
            match self {
                Fed::Sd(sd) => sd.write_blocks(lba, buf),
                Fed::Cf(cf) => cf.write_blocks(lba, buf),
                Fed::PcSd(lun) => lun.write_blocks(lba, buf),
                Fed::PcCf(cf) => cf.write_blocks(lba, buf),
            }
        }
    }

    /// Times file-system work passed through [`keep_alive`] (reported by
    /// `drive status`, so tests can see long commands do).
    static KEPT_ALIVE: rt::Global<u32> = rt::Global::new(0);

    /// Built with `RP_LOADER_LOSE_TICK` (the emulator's check of quality
    /// audit C126): the timer's interrupt never reaches this loader, as a
    /// state left behind by an image might have it. Never on a card.
    const LOSE_TICK: bool = option_env!("RP_LOADER_LOSE_TICK").is_some();

    /// A stage of the start-up done (C126): the watchdog an image's run
    /// left armed gets a minute for the next, so slow cards (each wait
    /// capped, by a count) can't add up to a reset. A hang still ends in
    /// one.
    fn stage_done() {
        let mut w = rt::watchdog();
        if w.armed() {
            w.feed(2 * RUN_LIMIT);
        }
    }

    fn keep_alive() {
        KEPT_ALIVE.with(|k| *k = k.wrapping_add(1));
        let mut w = rt::watchdog();
        if w.armed() {
            w.feed(RUN_LIMIT);
        }
    }

    /// Writes a file frame to the card and checks it back; the reply line.
    #[inline(never)]
    /// A name starting `cf:` goes onto the CF card (`cargo xtask install
    /// cf`: its boot files, which the PC itself may not change).
    /// A reply to the PC as the X51v's screen shows it: what happened in
    /// plain words, without the sizes, cluster layout, timings and hashes
    /// the PC's tools check (those stay in the reply and in the PC's log).
    fn screen_words(reply: &str) -> &str {
        let r = reply.trim_ascii_end();
        // a copy's reply: "RPL OK <bytes> bytes in ..." (a digit first;
        // no substring search: it would bring in core's 7 KB searcher)
        if r.starts_with("RPL OK ") && r.as_bytes().get(7).is_some_and(u8::is_ascii_digit) {
            "a file copied to the card and checked"
        } else if let Some(rest) = r.strip_prefix("RPL OK ") {
            rest
        } else if let Some(rest) = r.strip_prefix("RPL ERR ") {
            rest
        } else {
            r
        }
    }

    fn put_file(
        lun: &mut Lun,
        cf: &mut CfLun,
        msc: &mut Msc<'_>,
        mtp_busy: bool,
        seen: &mut mtp::Seen,
        frame: Frame,
        dest: &mut [u8],
        reply: &mut Line,
    ) {
        seen.after_n = 0;
        let (payload, scratch) = dest.split_at_mut(dest.len() - SCRATCH);
        if frame.len > payload.len() {
            let _ = reply.write_str(LoadError::TooBig.reply());
            return;
        }
        let (name, contents) = match frame.file(payload) {
            Ok(x) => x,
            Err(e) => {
                let _ = reply.write_str(e.reply());
                return;
            }
        };
        let (unit, name) = match name.strip_prefix("cf:") {
            Some(rest) => (1, rest),
            None => (0, name),
        };
        // The lock switch is the user's: nothing writes a locked card.
        if unit == 0 && lun.locked {
            let _ = reply.write_str("RPL ERR card is write-protected (lock switch)\r\n");
            return;
        }
        // Never write the card while the PC is writing it (as a drive, or
        // in an MTP operation).
        if msc.host_writing(now_ms()) || mtp_busy {
            let _ = reply.write_str("RPL ERR card busy: the PC is writing\r\n");
            return;
        }
        let mounted = if unit == 1 {
            mount_cf(cf)
        } else if let Some(sd) = lun.card.as_mut() {
            mount_any(sd)
        } else {
            no_card(lun.init_error, reply);
            return;
        };
        let mut vol = match mounted {
            Ok(v) => v,
            Err(why) => {
                let _ = write!(reply, "RPL ERR card: {why}\r\n");
                return;
            }
        };
        // Whatever happens next, the PC must re-read the volume.
        msc.medium_changed(unit);
        // Where the path is before and after, for MTP's events (rule 10).
        seen.unit = unit as u8;
        seen.before_n = mtp::node_path(&mut vol, name, &mut seen.before);
        let t0 = rt::ticks();
        let reads0 = vol.device().reads();
        let written = match vol.put(name, contents, scratch) {
            Ok(w) => w,
            Err(e) => {
                let _ = write!(reply, "RPL ERR {}{}\r\n", e.name(), vol.device().note());
                return;
            }
        };
        let t_write = rt::ticks().wrapping_sub(t0);
        seen.after_n = mtp::node_path(&mut vol, name, &mut seen.after);
        let reads = vol.device().reads().wrapping_sub(reads0);
        // Read back through the FAT code and compare with what was sent;
        // the SHA-256 of what the card now holds goes back to the PC.
        let mut crc = !0u32;
        let mut got = 0usize;
        let mut sha = rp_crypto::Sha256::new();
        let check = vol.read_back(name, scratch, &mut |chunk| {
            crc = crc32_update(crc, chunk);
            sha.update(chunk);
            got += chunk.len();
        });
        let digest = rp_crypto::hex(&sha.finish());
        let want = crc32_update(!0, contents);
        match check {
            Ok(()) if crc == want && got == contents.len() => {
                let _ = write!(
                    reply,
                    "RPL OK {} bytes in {} ms, {} cluster{} {} ({} reads), read back in {} ms, sha256 {}\r\n",
                    contents.len(),
                    t_write / (TICK_1S / 1000),
                    written.clusters,
                    if written.clusters == 1 { "" } else { "s" },
                    if written.contiguous {
                        "contiguous"
                    } else {
                        "scattered"
                    },
                    reads,
                    rt::ticks().wrapping_sub(t0 + t_write) / (TICK_1S / 1000),
                    core::str::from_utf8(&digest).unwrap_or(""),
                );
            }
            Ok(()) => {
                let _ = write!(
                    reply,
                    "RPL ERR verify: {got} bytes read back, crc differs\r\n"
                );
            }
            Err(e) => {
                let _ = write!(
                    reply,
                    "RPL ERR verify: {}{}\r\n",
                    e.name(),
                    vol.device().note()
                );
            }
        }
    }

    /// `card scan <lba> <count>` (at most 4096 blocks): reads the range one
    /// block at a time and reports failures, the first failing block with
    /// the card's error, and the slowest read: finds slow or unreadable
    /// areas without the PC's own retries in the way.
    #[inline(never)]
    /// `feed` keeps the watchdog fed as the scan goes: a scan of a slow
    /// area can outlast the run limit (it did on the card: a reset into
    /// Dell's factory prompt).
    fn card_scan(lun: &mut Lun, args: &[u8], out: &mut Line, feed: &mut dyn FnMut()) {
        card_scan_inner(lun, args, out, feed);
    }

    /// `card repair <lba>`: restores a damaged first-FAT sector from its
    /// mirror in the second FAT, as a disk check would, but only when the
    /// evidence says the first copy is the broken one: the FATs are
    /// mirrored (so the second is current, not stale; `fat_mirror` checks),
    /// every entry in the mirror is valid (free, end of chain, bad, or a
    /// real cluster), and at least 90% of the entries where the copies
    /// differ are invalid in the first FAT: random damage, which can land a
    /// few values in range by chance (the card: one in ~110), where a stale
    /// mirror would differ in valid entries. Written, read back and
    /// compared.
    #[inline(never)]
    fn card_repair(lun: &mut Lun, args: &[u8], out: &mut Line) {
        let lba = parse_number(args);
        let (Some(lba), Some(sd)) = (lba, lun.card.as_mut()) else {
            let _ = out.write_str(LoadError::BadCommand.reply());
            return;
        };
        let (mirror, clusters) = match mount(sd) {
            Ok(vol) => (vol.fat_mirror(lba), vol.clusters()),
            Err(why) => {
                let _ = write!(out, "RPL ERR repair: {why}\r\n");
                return;
            }
        };
        let Some(mirror) = mirror else {
            let _ =
                out.write_str("RPL ERR repair: only first-FAT sectors (they have a mirror)\r\n");
            return;
        };
        let mut damaged = [0u8; rp_drv_sdcard::BLOCK];
        let mut good = [0u8; rp_drv_sdcard::BLOCK];
        let t = rt::ticks();
        if sd.read(lba, &mut damaged).is_err() {
            let _ = write!(
                out,
                "RPL ERR repair: the block didn't read{}\r\n",
                card_note(sd)
            );
            return;
        }
        let before = rt::ticks().wrapping_sub(t) / 3;
        if sd.read(mirror, &mut good).is_err() {
            let _ = write!(out, "RPL ERR repair: mirror {mirror} unreadable\r\n");
            return;
        }
        if damaged == good {
            let _ = write!(
                out,
                "RPL OK repair {lba}: already matches mirror {mirror}; nothing written\r\n"
            );
            return;
        }
        let entry = |s: &[u8; rp_drv_sdcard::BLOCK], i: usize| {
            u32::from_le_bytes([s[4 * i], s[4 * i + 1], s[4 * i + 2], s[4 * i + 3]]) & 0x0FFF_FFFF
        };
        let valid = |v: u32| v == 0 || v >= 0x0FFF_FFF7 || (2..2 + clusters).contains(&v);
        let (mut differing, mut invalid) = (0u32, 0u32);
        for i in 0..rp_drv_sdcard::BLOCK / 4 {
            if !valid(entry(&good, i)) {
                let _ = write!(
                    out,
                    "RPL ERR repair: the mirror's entry {i} is invalid too: not written\r\n"
                );
                return;
            }
            if entry(&damaged, i) != entry(&good, i) {
                differing += 1;
                invalid += u32::from(!valid(entry(&damaged, i)));
            }
        }
        if invalid * 10 < differing * 9 {
            let _ = write!(
                out,
                "RPL ERR repair: only {invalid} of {differing} differing entries are invalid: a stale mirror, not damage? not written\r\n"
            );
            return;
        }
        if sd.write(lba, &good).is_err() {
            let _ = write!(out, "RPL ERR repair: write failed{}\r\n", card_note(sd));
            return;
        }
        let t = rt::ticks();
        let ok = sd.read(lba, &mut damaged).is_ok() && damaged == good;
        let after = rt::ticks().wrapping_sub(t) / 3;
        if ok {
            let _ = write!(
                out,
                "RPL OK repair {lba}: {differing} damaged entries ({invalid} invalid) restored from mirror {mirror}; read {before} us before, {after} us after\r\n"
            );
        } else {
            let _ = write!(
                out,
                "RPL ERR repair: read-back differs (mirror {mirror} still good)\r\n"
            );
        }
    }

    /// How SD DMA is used: reads once the start-up self-test has shown DMA
    /// reads match programmed I/O on this hardware; writes by the FIFO, as
    /// the OS's own (its `SD_WRITES_BY_DMA`, R1272), unless `card dma writes`
    /// asks. They were by DMA from 2026-10-16 (`rp-storfast` wrote and read
    /// back ~430 MB so) to 2026-12-28, when 200 MB copied through the drive
    /// left a spot that no longer read.
    struct DmaPolicy {
        /// The self-test's verdict.
        verdict: &'static str,
    }

    /// DMA self-test: the first blocks read by DMA (into a buffer filled
    /// with a pattern first, so a DMA that writes nothing shows) and one by
    /// one by programmed I/O must match. DMA stays off for the session if
    /// they don't, or if there is no card to test with.
    #[inline(never)]
    fn check_dma(lun: &mut Lun, buf: &mut [u8]) -> DmaPolicy {
        const BLOCKS: usize = 8;
        let Some(sd) = lun.card.as_mut() else {
            if let Some(host) = lun.spare.as_mut() {
                host.set_dma(false, false);
            }
            return DmaPolicy {
                verdict: "off (no card to test with)",
            };
        };
        sd.host_mut().set_dma(true, false);
        let many = &mut buf[..BLOCKS * rp_drv_sdcard::BLOCK];
        many.fill(0xA5);
        let before = sd.host().dma_transfers();
        let mut one = [0u8; rp_drv_sdcard::BLOCK];
        let ok = sd.read_many(0, many).is_ok()
            && sd.host().dma_transfers() != before
            && many
                .chunks_exact(rp_drv_sdcard::BLOCK)
                .enumerate()
                .all(|(lba, want)| sd.read(lba as u32, &mut one).is_ok() && one[..] == *want);
        if ok {
            DmaPolicy {
                verdict: "on (self-test passed)",
            }
        } else {
            sd.host_mut().set_dma(false, false);
            DmaPolicy {
                verdict: "off (self-test: DMA reads differed)",
            }
        }
    }

    /// The path a command names (spaces inside it kept; "" is the root).
    fn arg_path(args: &[u8]) -> Option<&str> {
        core::str::from_utf8(args.trim_ascii()).ok()
    }

    /// `ls [folder]`: one `RPD` line per entry (`d` for a folder, else its
    /// size in bytes, then the name), then the reply. Read-only. `cf:`
    /// first lists the CF card's.
    #[inline(never)]
    fn ls_command(
        lun: &mut Lun,
        cf: &mut CfLun,
        args: &[u8],
        out: &mut dyn FnMut(&[u8]),
        reply: &mut Line,
    ) {
        let Some(path) = arg_path(args) else {
            let _ = reply.write_str("RPL ERR bad name\r\n");
            return;
        };
        let (mut vol, path) = match mount_path(lun, cf, path) {
            Ok(v) => v,
            Err(why) => {
                let _ = write!(reply, "RPL ERR card: {why}\r\n");
                return;
            }
        };
        let mut n = 0u32;
        let r = vol.list(path, &mut |name, dir, size| {
            let mut l = Line::new();
            let _ = l.write_str("RPD ");
            if dir {
                let _ = l.write_str("d ");
            } else {
                let _ = write!(l, "{size} ");
            }
            for &b in name {
                let _ = l.write_char(if b.is_ascii_graphic() || b == b' ' {
                    char::from(b)
                } else {
                    '?'
                });
            }
            let _ = l.write_str("\r\n");
            out(l.as_str().as_bytes());
            n += 1;
        });
        match r {
            Ok(()) => {
                let _ = write!(reply, "RPL OK {n} entries\r\n");
            }
            Err(e) => {
                let _ = write!(reply, "RPL ERR {}\r\n", e.name());
            }
        }
    }

    /// What boots the device from the card (HaRET, its scripts, this
    /// loader): `rm` won't take them, so a slip can't brick the card.
    const BOOT_FILES: [&str; 4] = ["retropane.bin", "haret.exe", "startup.txt", "default.txt"];
    /// The CF card's: the same files in their folder (Windows Mobile starts
    /// haret.exe there, reminder R27), and the folder itself.
    const CF_BOOT_FILES: [&str; 5] = [
        "RetroPane",
        "RetroPane/retropane.bin",
        "RetroPane/haret.exe",
        "RetroPane/startup.txt",
        "RetroPane/default.txt",
    ];
    /// The device's own icon on the PC (ADR-0037 Q5: Icons-Land's PDA,
    /// `assets/device`, R60): Windows draws the Axim with it. Kept like
    /// the boot files; MTP serves the SD card's, else the CF card's.
    const DEVICE_ICON: &str = "device.ico";
    /// The CF card's, in its boot folder.
    const CF_DEVICE_ICON: &str = "RetroPane/device.ico";

    /// The guard for `boot`, the drive's icon (`autorun.inf` and the icon
    /// it names, in the card's root: hidden from the PC and kept like the
    /// boot files, 2026-10-25) and the device's icon (`device_icon`).
    /// `None` when it can't be built. The CF card's first partition's
    /// start (0 with no MBR), `None` if its first sector can't be read.
    /// Its own frame (quality audit C89): the sector it reads isn't on
    /// the stack while the guard is built.
    #[inline(never)]
    fn cf_partition_start<C: BlockDevice>(card: &mut C) -> Option<u32> {
        let mut block = [0u8; rp_drv_cf::SECTOR];
        card.read_blocks(0, &mut block).ok()?;
        Some(
            mbr_partitions(&block)
                .and_then(|p| p[0])
                .map_or(0, |p| p.start),
        )
    }

    // Into the caller's slot (quality audit C89): the guard isn't carried
    // back through this frame and the caller's.
    #[inline(never)]
    fn guard_with_icon(
        vol: &mut AnyVolume<Fed<'_>>,
        boot: &[&str],
        device_icon: &str,
        out: &mut Option<Guard>,
    ) {
        let mut text = [0u8; 256];
        let mut n = 0;
        let mut scratch = [0u8; rp_drv_sdcard::BLOCK];
        let _ = vol.read_range(
            "autorun.inf",
            0,
            text.len() as u64,
            &mut scratch,
            &mut |piece| {
                let k = piece.len().min(text.len() - n);
                text[n..n + k].copy_from_slice(&piece[..k]);
                n += k;
            },
        );
        let mut names = [""; 10];
        names[..boot.len()].copy_from_slice(boot);
        let mut k = boot.len();
        names[k] = "autorun.inf";
        names[k + 1] = device_icon;
        k += 2;
        if let Some(icon) = autorun_icon(&text[..n]) {
            names[k] = icon;
            k += 1;
        }
        vol.guard_into(&names[..k], out);
    }

    /// `rm <path>`: deletes a file or an empty folder (crash-safe), never a
    /// boot file, never on a locked card. `cf:` first removes the CF card's
    /// (its boot folder kept as the SD card's boot files are).
    #[inline(never)]
    fn rm_command(lun: &mut Lun, cf: &mut CfLun, args: &[u8], reply: &mut Line) {
        let Some(path) = arg_path(args).filter(|p| !p.is_empty()) else {
            let _ = reply.write_str("RPL ERR usage: rm <file or empty folder>\r\n");
            return;
        };
        // `cf:` names the CF card's file, as `ls`, `get`, `hash` and `put`
        // take it (R68: `rm` was the one card command left on the SD card).
        let (on_cf, leaf) = match path.strip_prefix("cf:") {
            Some(rest) => (true, rest),
            None => (false, path),
        };
        let leaf = leaf.trim_start_matches(['/', '\\']);
        // Either slash, any case: the name Windows Mobile's FAT would match.
        let same = |b: &str| {
            leaf.len() == b.len()
                && leaf.bytes().zip(b.bytes()).all(|(x, y)| {
                    let x = if x == b'\\' { b'/' } else { x };
                    x.eq_ignore_ascii_case(&y)
                })
        };
        let boots = if on_cf {
            CF_BOOT_FILES.iter().any(|b| same(b))
        } else {
            BOOT_FILES.iter().any(|b| leaf.eq_ignore_ascii_case(b))
        };
        if boots {
            let _ = reply.write_str("RPL ERR rm: that file boots the device\r\n");
            return;
        }
        // The lock switch is the SD card's (a CF card has none).
        if !on_cf && lun.locked {
            let _ = reply.write_str("RPL ERR card is write-protected (lock switch)\r\n");
            return;
        }
        if !on_cf && lun.card.is_none() {
            no_card(lun.init_error, reply);
            return;
        }
        let (mut vol, path) = match mount_path(lun, cf, path) {
            Ok(v) => v,
            Err(why) => {
                let _ = write!(reply, "RPL ERR card: {why}\r\n");
                return;
            }
        };
        match vol.remove(path) {
            Ok(()) => {
                let _ = write!(reply, "RPL OK removed {path}\r\n");
            }
            Err(e) => {
                let _ = write!(reply, "RPL ERR rm: {}\r\n", e.name());
            }
        }
    }

    /// `card layout <sd|cf>`: how the card is laid out (read-only, two
    /// sectors): the partition, the file system and who formatted it, its
    /// clusters, FATs and root, where the data area starts and how it lines
    /// up with erase blocks (ADR-0036: to compare the makers', Windows' and
    /// Windows Mobile's layouts with ours).
    #[inline(never)]
    fn card_layout(lun: &mut Lun, cf: &mut CfLun, args: &[u8], reply: &mut Line) {
        let surveyed = match args.trim_ascii() {
            b"sd" => match lun.card.as_mut() {
                Some(sd) => rp_fat::survey::survey(&mut Fed::Sd(sd)),
                None => {
                    no_card(lun.init_error, reply);
                    return;
                }
            },
            b"cf" => match &mut cf.slot {
                CfSlot::Card(c) if cf.inserted => rp_fat::survey::survey(&mut Fed::Cf(c)),
                _ => {
                    let _ = reply.write_str("RPL ERR no CF card\r\n");
                    return;
                }
            },
            _ => {
                let _ = reply.write_str("RPL ERR usage: card layout <sd|cf>\r\n");
                return;
            }
        };
        let s = match surveyed {
            Ok(s) => s,
            Err(e) => {
                let _ = write!(reply, "RPL ERR layout: {}\r\n", e.name());
                return;
            }
        };
        let text = |b: &[u8]| -> [u8; 11] {
            let mut out = [b'.'; 11];
            for (o, &c) in out.iter_mut().zip(b) {
                if (0x20..0x7F).contains(&c) {
                    *o = c;
                }
            }
            out
        };
        let oem = text(&s.oem);
        let label = text(&s.label);
        let _ = write!(
            reply,
            "RPL OK layout: partition type 0x{:02x} at sector {} ({} sectors); {} by '{}' label '{}', {} B clusters, {} clusters, FAT at +{} ({} x {} sectors), root {} entries, data at +{} (sector {}, aligned to {} KiB)\r\n",
            s.part_type,
            s.part_start,
            s.part_sectors,
            s.fs.map_or("unknown", mkfs::Fs::name),
            core::str::from_utf8(&oem[..8]).unwrap_or("?"),
            core::str::from_utf8(&label).unwrap_or("?"),
            s.cluster_bytes,
            s.clusters,
            s.fat_offset,
            s.fats,
            s.fat_sectors,
            s.root_entries,
            s.data_offset,
            s.part_start.wrapping_add(s.data_offset),
            s.data_alignment() / 2,
        );
    }

    /// Most files a format keeps: the boot files, `autorun.inf` and the
    /// icon it names.
    const KEEP_MAX: usize = 8;

    /// The icon `autorun.inf` names (`icon=card-sd.ico`, an index after a
    /// comma dropped), when it's a plain file name in the root: the file a
    /// format keeps with it. The text is the card's, so only a short name
    /// of plain characters is taken.
    fn autorun_icon(text: &[u8]) -> Option<&str> {
        let line = text.split(|&b| b == b'\n').find_map(|l| {
            let l = l.trim_ascii();
            (l.len() > 5 && l[..5].eq_ignore_ascii_case(b"icon=")).then(|| &l[5..])
        })?;
        let name = line.split(|&b| b == b',').next()?.trim_ascii();
        let plain = |b: &u8| b.is_ascii_alphanumeric() || b"._-".contains(b);
        (1..=32)
            .contains(&name.len())
            .then_some(name)
            .filter(|n| n.iter().all(plain))
            .and_then(|n| core::str::from_utf8(n).ok())
    }

    /// Reads `name` from `vol` into `ram` from `*used` on: where it went,
    /// `None` if the card hasn't it, `Err` if RAM is too small.
    fn keep_file(
        vol: &mut AnyVolume<Fed<'_>>,
        name: &str,
        ram: &mut [u8],
        used: &mut usize,
        scratch: &mut [u8],
    ) -> Result<Option<(usize, usize)>, ()> {
        let start = *used;
        let mut at = start;
        let mut over = false;
        let r = vol.read_back(
            name,
            scratch,
            &mut |chunk| match ram.get_mut(at..at + chunk.len()) {
                Some(dst) => {
                    dst.copy_from_slice(chunk);
                    at += chunk.len();
                }
                None => over = true,
            },
        );
        if over {
            return Err(());
        }
        Ok(r.ok().map(|()| {
            *used = at;
            (start, at - start)
        }))
    }

    /// `format <sd|cf> <auto|fat12|fat16|fat32|exfat> [cluster <KiB>]
    /// [label <name>] [keep-boot|wipe-boot] [plan]` (ADR-0036): formats
    /// the card on the device. The files that boot the device from it, and
    /// the drive's icon, are read into RAM first and put back after, each
    /// read back and compared (`keep-boot`, the default); `wipe-boot`
    /// formats them away. exFAT on a card with boot files is refused unless
    /// `wipe-boot`: Windows Mobile can't read exFAT, so HaRET couldn't start
    /// RetroPane from it. `plan` writes nothing. Never a locked SD card;
    /// the caller refuses while the PC writes. Returns whether the card was
    /// written (the caller then makes the drive go away and rebuilds the
    /// guard).
    #[inline(never)]
    fn format_command(
        lun: &mut Lun,
        cf: &mut CfLun,
        args: &[u8],
        ram: &mut [u8],
        scratch: &mut [u8],
        reply: &mut Line,
    ) -> bool {
        const USAGE: &str = "RPL ERR usage: format <sd|cf> <auto|fat12|fat16|fat32|exfat> [cluster <KiB>] [label <name>] [keep-boot|wipe-boot] [plan]\r\n";
        let Ok(text) = core::str::from_utf8(args) else {
            let _ = reply.write_str(USAGE);
            return false;
        };
        let mut words = text.split_ascii_whitespace();
        let (Some(unit), Some(fs)) = (words.next(), words.next()) else {
            let _ = reply.write_str(USAGE);
            return false;
        };
        let cf_unit = match unit {
            "sd" => false,
            "cf" => true,
            _ => {
                let _ = reply.write_str(USAGE);
                return false;
            }
        };
        let fs = match fs {
            "auto" => None,
            f => match mkfs::Fs::parse(f) {
                Some(f) => Some(f),
                None => {
                    let _ = reply.write_str(USAGE);
                    return false;
                }
            },
        };
        let mut opts = mkfs::Options {
            fs,
            cluster_bytes: None,
            align_sectors: None,
            label: "RETROPANE",
            serial: rt::ticks(),
        };
        let (mut wipe, mut plan_only) = (false, false);
        while let Some(w) = words.next() {
            match w {
                "cluster" => {
                    let kib = words.next().and_then(|n| n.parse::<u32>().ok());
                    match kib.and_then(|k| k.checked_mul(1024)) {
                        Some(b) => opts.cluster_bytes = Some(b),
                        None => {
                            let _ = reply.write_str(USAGE);
                            return false;
                        }
                    }
                }
                "label" => match words.next() {
                    Some(l) => opts.label = l,
                    None => {
                        let _ = reply.write_str(USAGE);
                        return false;
                    }
                },
                "keep-boot" => wipe = false,
                "wipe-boot" => wipe = true,
                "plan" => plan_only = true,
                _ => {
                    let _ = reply.write_str(USAGE);
                    return false;
                }
            }
        }
        // The lock switch is the user's: nothing writes a locked card.
        if !cf_unit && lun.locked && !plan_only {
            let _ = reply.write_str("RPL ERR card is write-protected (lock switch)\r\n");
            return false;
        }
        let total = if cf_unit {
            match &cf.slot {
                CfSlot::Card(c) if cf.inserted => c.sectors(),
                _ => {
                    let _ = reply.write_str("RPL ERR no CF card\r\n");
                    return false;
                }
            }
        } else {
            match lun.card.as_ref() {
                Some(sd) => sd.blocks(),
                None => {
                    no_card(lun.init_error, reply);
                    return false;
                }
            }
        };
        // The SD card's own erase unit (its AU, ACMD13: quality audit C84)
        // where it is a power of two the layout can pad to; otherwise, and
        // for CF, the rule by size (ADR-0036 Q3 A).
        let mut unit = "by size";
        if !cf_unit
            && let Some(sd) = lun.card.as_mut()
            && let Ok(Some(au)) = sd.allocation_unit()
            && au.is_power_of_two()
        {
            let by_card = mkfs::Options {
                align_sectors: Some(au / 512),
                ..opts
            };
            if mkfs::plan(total, &by_card).is_ok() {
                opts = by_card;
                unit = "the card's";
            }
        }
        let layout = match mkfs::plan(total, &opts) {
            Ok(l) => l,
            Err(e) => {
                let _ = write!(reply, "RPL ERR format: {}\r\n", e.name());
                return false;
            }
        };

        // What to keep, read from the card as it is (if it mounts at all).
        let (boot, device_icon): (&[&str], _) = if cf_unit {
            (&CF_BOOT_FILES[1..], CF_DEVICE_ICON)
        } else {
            (&BOOT_FILES, DEVICE_ICON)
        };
        let mut names = [[0u8; 32]; KEEP_MAX];
        let mut kept = [(0usize, 0usize, 0usize); KEEP_MAX]; // name length, start, length
        let (mut n, mut used, mut boot_found) = (0, 0usize, 0);
        if !wipe {
            let mounted = if cf_unit {
                mount_cf(cf)
            } else {
                lun.card.as_mut().ok_or("no card").and_then(mount_any)
            };
            if let Ok(mut vol) = mounted {
                // The boot files, autorun.inf and the device's icon, then
                // the icon autorun.inf names.
                let mut icon = [0u8; 32];
                let mut icon_len = 0;
                for (i, name) in boot
                    .iter()
                    .copied()
                    .chain(["autorun.inf", device_icon])
                    .enumerate()
                {
                    match keep_file(&mut vol, name, ram, &mut used, scratch) {
                        Err(()) => {
                            let _ = reply.write_str(
                                "RPL ERR format: the files to keep don't fit in RAM\r\n",
                            );
                            return false;
                        }
                        Ok(None) => {}
                        Ok(Some((start, len))) => {
                            names[n][..name.len()].copy_from_slice(name.as_bytes());
                            kept[n] = (name.len(), start, len);
                            n += 1;
                            boot_found += usize::from(i < boot.len());
                            if name == "autorun.inf"
                                && let Some(ic) = autorun_icon(&ram[start..start + len])
                            {
                                icon[..ic.len()].copy_from_slice(ic.as_bytes());
                                icon_len = ic.len();
                            }
                        }
                    }
                }
                let ic = core::str::from_utf8(&icon[..icon_len]).unwrap_or("");
                let dup = boot.iter().any(|b| b.eq_ignore_ascii_case(ic));
                if !ic.is_empty() && !dup {
                    match keep_file(&mut vol, ic, ram, &mut used, scratch) {
                        Err(()) => {
                            let _ = reply.write_str(
                                "RPL ERR format: the files to keep don't fit in RAM\r\n",
                            );
                            return false;
                        }
                        Ok(None) => {}
                        Ok(Some((start, len))) => {
                            names[n][..ic.len()].copy_from_slice(ic.as_bytes());
                            kept[n] = (ic.len(), start, len);
                            n += 1;
                        }
                    }
                }
            }
        }
        if layout.fs == mkfs::Fs::ExFat && boot_found > 0 {
            let _ = reply.write_str("RPL ERR format: Windows Mobile can't read exFAT, so HaRET couldn't start RetroPane from this card: add wipe-boot to format its boot files away\r\n");
            return false;
        }
        let what = |reply: &mut Line, verb: &str| {
            let _ = write!(
                reply,
                "{verb} {} with {} KiB clusters, {} clusters, partition at sector {}, data aligned to {} KiB ({unit})",
                layout.fs.name(),
                layout.cluster_bytes() / 1024,
                layout.clusters,
                layout.part_start,
                layout.align / 2
            );
        };
        if plan_only {
            let _ = reply.write_str("RPL OK plan: ");
            what(reply, "would format as");
            let _ = write!(reply, "; {n} files kept ({boot_found} boot)\r\n");
            return false;
        }

        // The format itself, then the kept files put back and read back.
        let t0 = rt::ticks();
        let formatted = if cf_unit {
            match &mut cf.slot {
                CfSlot::Card(c) => mkfs::write(&mut Fed::Cf(c), &layout, scratch),
                _ => Err(rp_fat::Error::NoRoom),
            }
        } else {
            match lun.card.as_mut() {
                Some(sd) => mkfs::write(&mut Fed::Sd(sd), &layout, scratch),
                None => Err(rp_fat::Error::NoRoom),
            }
        };
        if let Err(e) = formatted {
            let _ = write!(
                reply,
                "RPL ERR format: {} (the card is unformatted; its kept files were in RAM only)\r\n",
                e.name()
            );
            return true;
        }
        let t_format = rt::ticks().wrapping_sub(t0) / (TICK_1S / 1000);
        let mounted = if cf_unit {
            mount_cf(cf)
        } else {
            lun.card.as_mut().ok_or("no card").and_then(mount_any)
        };
        let mut vol = match mounted {
            Ok(v) => v,
            Err(why) => {
                let _ = write!(
                    reply,
                    "RPL ERR format: the new volume doesn't mount: {why}\r\n"
                );
                return true;
            }
        };
        // CF boot names are paths (`RetroPane/haret.exe`): put makes the
        // folder again.
        for (k, &(len, start, size)) in kept[..n].iter().enumerate() {
            let path = core::str::from_utf8(&names[k][..len]).unwrap_or("");
            let data = &ram[start..start + size];
            if let Err(e) = vol.put(path, data, scratch) {
                let _ = write!(
                    reply,
                    "RPL ERR format: putting {path} back: {}\r\n",
                    e.name()
                );
                return true;
            }
            let (mut same, mut got) = (true, 0usize);
            let check = vol.read_back(path, scratch, &mut |chunk| {
                same &= data.get(got..got + chunk.len()) == Some(chunk);
                got += chunk.len();
            });
            if check.is_err() || !same || got != size {
                let _ = write!(reply, "RPL ERR format: {path} read back wrong\r\n");
                return true;
            }
        }
        let _ = reply.write_str("RPL OK ");
        what(reply, "formatted as");
        let _ = write!(
            reply,
            " in {t_format} ms; {n} files kept and read back ({boot_found} boot)\r\n"
        );
        true
    }

    /// `card check`: a read-only check of the card's file system (FAT32 or
    /// exFAT): what it found, counted. `seen` holds a bit per cluster.
    #[inline(never)]
    fn card_check(lun: &mut Lun, seen: &mut [u8], scratch: &mut [u8], reply: &mut Line) {
        let Some(sd) = lun.card.as_mut() else {
            no_card(lun.init_error, reply);
            return;
        };
        let mut vol = match mount_any(sd) {
            Ok(v) => v,
            Err(why) => {
                let _ = write!(reply, "RPL ERR card: {why}\r\n");
                return;
            }
        };
        match vol.check(seen, scratch) {
            Ok(h) => {
                let _ = write!(
                    reply,
                    "RPL OK check {}: {} files, {} folders, {} clusters used, {} lost (cross-linked {}, bad chains {}, size mismatches {}, free but used {}, bad sets {}, FAT copies differ {}, unchecked {})\r\n",
                    if h.clean() { "clean" } else { "PROBLEMS" },
                    h.files,
                    h.folders,
                    h.used,
                    h.lost,
                    h.cross_linked,
                    h.bad_chains,
                    h.size_mismatch,
                    h.free_but_used,
                    h.bad_sets,
                    h.fat_copies_differ,
                    h.unchecked
                );
            }
            Err(e) => {
                let _ = write!(reply, "RPL ERR check: {}\r\n", e.name());
            }
        }
    }

    /// `get <file>`: the file as base64 `RPD` lines, then `RPL OK <bytes>
    /// bytes crc <crc32>` so the PC checks what it got. Read-only. `cf:`
    /// first reads the CF card's.
    #[inline(never)]
    fn get_command(
        lun: &mut Lun,
        cf: &mut CfLun,
        args: &[u8],
        scratch: &mut [u8],
        out: &mut dyn FnMut(&[u8]),
        reply: &mut Line,
    ) {
        // `@<start>+<length> <file>`: that range only (a big file comes in
        // chunks, none long enough to meet any time limit: R49).
        let (range, args) = match args.trim_ascii().strip_prefix(b"@") {
            Some(rest) => {
                let mut parts = rest.splitn(2, |&b| b == b' ');
                let spec = parts.next().unwrap_or(b"");
                let mut nums = spec.splitn(2, |&b| b == b'+').map(parse_number);
                match (nums.next().flatten(), nums.next().flatten()) {
                    (Some(a), Some(n)) => (
                        Some((u64::from(a), u64::from(n))),
                        parts.next().unwrap_or(b""),
                    ),
                    _ => {
                        let _ =
                            reply.write_str("RPL ERR usage: get [@<start>+<length>] <file>\r\n");
                        return;
                    }
                }
            }
            None => (None, args),
        };
        let Some(path) = arg_path(args).filter(|p| !p.is_empty()) else {
            let _ = reply.write_str("RPL ERR usage: get [@<start>+<length>] <file>\r\n");
            return;
        };
        let (mut vol, path) = match mount_path(lun, cf, path) {
            Ok(v) => v,
            Err(why) => {
                let _ = write!(reply, "RPL ERR card: {why}\r\n");
                return;
            }
        };
        let mut enc = rp_loadproto::b64::Encoder::new();
        let mut crc = !0u32;
        let mut total = 0u64;
        let mut line = |l: &[u8]| {
            out(b"RPD ");
            out(l);
            out(b"\r\n");
        };
        let (start, len) = range.unwrap_or((0, u64::MAX));
        let r = vol.read_range(path, start, len, scratch, &mut |piece| {
            crc = crc32_update(crc, piece);
            total += piece.len() as u64;
            enc.feed(piece, &mut line);
        });
        enc.finish(&mut line);
        match r {
            // The file's size after the range's CRC: an older PC tool reads
            // the first three words.
            Ok((size, _)) => {
                let _ = write!(reply, "RPL OK {total} bytes crc {:08x} of {size}\r\n", !crc);
            }
            Err(e) => {
                let _ = write!(reply, "RPL ERR {}\r\n", e.name());
            }
        }
    }

    /// The OS build on the SD card (docs/design/os-build.md O2): its image
    /// read into `dest` and checked against its manifest's SHA-256 and size
    /// before anything may run it. `Some((length, CRC-32))` when it
    /// matches; every other case says why on the screen and gives `None`
    /// (no card, no build, a manifest that isn't one, a copy that differs:
    /// a bad copy never runs, the class of the 2026-11-25 stale-engine
    /// runs).
    #[inline(never)]
    fn card_os_read(
        lun: &mut Lun,
        cf: &mut CfLun,
        dest: &mut [u8],
        scratch: &mut [u8],
        log: &mut Line,
    ) -> Option<(usize, u32)> {
        use rp_loadproto::{OS_IMAGE, OS_MANIFEST, OS_MANIFEST_READ, os_entry, whole_lines};
        /// The manifest's start, read into the image area's end before the
        /// image fills its start: the image's line comes first, so a longer
        /// manifest is cut, not refused (the emulator, 2026-12-13: 201
        /// files, 16,465 B, refused whole).
        const MANIFEST_MAX: usize = OS_MANIFEST_READ;
        let room = dest.len().checked_sub(MANIFEST_MAX)?;
        let (image, tail) = dest.split_at_mut(room);
        let (mut vol, _) = mount_path(lun, cf, OS_MANIFEST).ok()?;
        let mut got = 0usize;
        let mut over = false;
        // The part of each piece that fits (a piece is up to the read
        // scratch, 32 KB: a whole long manifest in one, the emulator found
        // 2026-12-13), the rest marked cut.
        let read = vol.read_range(OS_MANIFEST, 0, u64::MAX, scratch, &mut |piece| {
            let n = piece.len().min(tail.len() - got);
            tail[got..got + n].copy_from_slice(&piece[..n]);
            got += n;
            over |= n < piece.len();
        });
        if read.is_err() {
            // No OS build on this card: the loader as always, nothing said.
            return None;
        }
        let Some((want, size)) = os_entry(whole_lines(&tail[..got], over), OS_IMAGE.as_bytes())
        else {
            let _ = writeln!(
                log,
                "OS build on the card: its manifest is unreadable, not started"
            );
            return None;
        };
        let Ok(len) = usize::try_from(size) else {
            return None;
        };
        if len == 0 || len > image.len() {
            let _ = writeln!(
                log,
                "OS build on the card: its image is {size} bytes, room for {}: not started",
                image.len()
            );
            return None;
        }
        let mut crc = !0u32;
        let mut sha = rp_crypto::Sha256::new();
        let mut at = 0usize;
        let t0 = rt::ticks();
        let r = vol.read_range(OS_IMAGE, 0, size, scratch, &mut |piece| {
            if let Some(d) = image.get_mut(at..at + piece.len()) {
                d.copy_from_slice(piece);
                crc = crc32_update(crc, piece);
                sha.update(piece);
            }
            at += piece.len();
        });
        let ms = rt::ticks().wrapping_sub(t0) / (TICK_1S / 1000);
        let digest = rp_crypto::hex(&sha.finish());
        match r {
            Ok((file, _)) if file == size && at == len && digest == want => {
                let _ = writeln!(log, "OS build on the card: {len} bytes, checked in {ms} ms");
                Some((len, !crc))
            }
            Ok(_) => {
                let _ = writeln!(
                    log,
                    "OS build on the card: os.bin differs from its manifest (a stale or broken copy): not started"
                );
                None
            }
            Err(e) => {
                let _ = writeln!(
                    log,
                    "OS build on the card: os.bin unreadable ({})",
                    e.name()
                );
                None
            }
        }
    }

    /// `hash <file>`: the file's size, CRC-32 and SHA-256, read through the
    /// card's own file system; no data moves over USB (a 37 MB file checked
    /// in seconds, R49).
    #[inline(never)]
    fn hash_command(
        lun: &mut Lun,
        cf: &mut CfLun,
        args: &[u8],
        scratch: &mut [u8],
        reply: &mut Line,
    ) {
        let Some(path) = arg_path(args).filter(|p| !p.is_empty()) else {
            let _ = reply.write_str("RPL ERR usage: hash <file>\r\n");
            return;
        };
        let (mut vol, path) = match mount_path(lun, cf, path) {
            Ok(v) => v,
            Err(why) => {
                let _ = write!(reply, "RPL ERR card: {why}\r\n");
                return;
            }
        };
        let mut crc = !0u32;
        let mut sha = rp_crypto::Sha256::new();
        let t0 = rt::ticks();
        match vol.read_range(path, 0, u64::MAX, scratch, &mut |piece| {
            crc = crc32_update(crc, piece);
            sha.update(piece);
        }) {
            Ok((size, _)) => {
                let digest = rp_crypto::hex(&sha.finish());
                let _ = write!(
                    reply,
                    "RPL OK hash {size} bytes crc {:08x} sha256 {} in {} ms\r\n",
                    !crc,
                    core::str::from_utf8(&digest).unwrap_or(""),
                    rt::ticks().wrapping_sub(t0) / (TICK_1S / 1000)
                );
            }
            Err(e) => {
                let _ = write!(reply, "RPL ERR {}\r\n", e.name());
            }
        }
    }

    /// The CompactFlash slot: attached when a card is in (at start-up or
    /// on insertion) or on `cf`; then the card, or why not.
    enum CfSlot {
        Untried,
        Card(CfCard<Mmio, Mmio, Option<Dma>>),
        /// No card in use (taken out, failed to attach, or stopped
        /// answering: the reason): the socket's windows and its DMA
        /// channel, kept so the next insertion or `cf` tries again, from a
        /// hardware reset.
        Idle(Mmio, Mmio, Option<Dma>, &'static str),
        /// The board has no socket windows.
        Unavailable,
    }

    /// The socket's lines on the X51v (docs/hw/cf.md "Slot power and
    /// reset"): RESET is CPLD `0x18` bit 1, READY / slot power GPIO84.
    struct CfSocketLines<'a> {
        gpio: &'a mut Gpio<Mmio>,
        cpld: &'a mut BoardCpld,
    }

    impl rp_drv_cf::CfLines for CfSocketLines<'_> {
        fn set_reset(&mut self, held: bool) {
            self.cpld.set_cf_reset(held);
        }
        fn ready(&mut self) -> bool {
            self.gpio.read(CF_READY)
        }
    }

    /// Delays for the CPLD's power sequences.
    struct BusyWait;

    impl rp_drv_cpld::Delay for BusyWait {
        fn delay_us(&mut self, us: u32) {
            rt::delay_us(us);
        }
    }

    /// Resets the board the way Windows Mobile's own reboot does
    /// (docs/hw/README.md "Software reset"): CPLD `0x08` bit 1, the GPIO
    /// reset enabled, GPIO15 low, then GPIO99 high. Unlike the watchdog's
    /// reset this should bring Windows Mobile back without Dell's factory
    /// prompt (item 64; not yet tried on the device). Returns only if
    /// nothing reset within 1 s, with GPIO99 back low.
    #[inline(never)]
    fn board_reset(gpio: &mut Gpio<Mmio>, cpld: Option<&mut BoardCpld>) {
        if let Some(cpld) = cpld {
            cpld.set(rp_drv_cpld::reg::CTL08, 0x0002);
        }
        let _ = devices::arm_board_reset();
        gpio.make_output(BOARD_RESET_PREP, false);
        gpio.make_output(BOARD_RESET, true);
        rt::delay_us(1_000_000);
        gpio.write(BOARD_RESET, false);
    }

    /// `trace`: the last program's trace ring (item 54) as it lies, one
    /// `RPD` line per four words (the header first), for `cargo xtask
    /// trace` to decode; the reply says how many events it holds.
    #[inline(never)]
    fn trace_command(area: Option<&[u32]>, out: &mut dyn FnMut(&[u8]), reply: &mut Line) {
        let Some(area) = area else {
            let _ = reply.write_str("RPL ERR trace: no trace region\r\n");
            return;
        };
        let Some((total, events)) = rp_kernel_trace::decode_words(area) else {
            let _ = reply.write_str("RPL ERR trace: no trace yet (run a program first)\r\n");
            return;
        };
        let kept = events.count();
        for words in area.as_chunks::<4>().0 {
            let mut l = Line::new();
            let _ = write!(
                l,
                "RPD {:08x} {:08x} {:08x} {:08x}\r\n",
                words[0], words[1], words[2], words[3]
            );
            out(l.as_str().as_bytes());
        }
        let _ = write!(reply, "RPL OK trace {total} events, {kept} kept\r\n");
    }

    /// Powers the CF slot from off, as Windows Mobile's socket driver does
    /// when a card goes in: off, 308 ms, on (two stages), 100 ms. The card
    /// is then reset by `CfCard::init` through the RESET line.
    // inherited: iv-A11, Windows Mobile's CF socket driver (308 ms off, 100 ms on)
    #[inline(never)]
    fn cf_power_cycle(cpld: &mut BoardCpld) {
        cpld.set_cf_power(false, &mut BusyWait);
        rt::delay_us(308_000);
        cpld.set_cf_power(true, &mut BusyWait);
        rt::delay_us(100_000);
    }

    /// The CompactFlash card as the drive's second unit (LUN 1): attached
    /// when inserted (or by `cf`). Writable by the PC like the SD card
    /// (ADR-0014, the ruling A 2026-10-24), except what boots the device
    /// from it: a [`Guard`] keeps [`CF_BOOT_FILES`]. When no guard can be
    /// built (exFAT, FAT16, a boot file too fragmented) the card is
    /// read-only; `cargo xtask drive ro` makes it read-only anyway.
    struct CfLun {
        slot: CfSlot,
        /// GPIO13 says a card is in (debounced over two polls).
        inserted: bool,
        seen: bool,
        writable: bool,
        /// What the PC may not change, built from the card when it attached
        /// and after anything the loader wrote; `None` with no card or when
        /// it couldn't be built.
        guard: Option<Guard>,
        /// The first partition's start, read with the guard (as `Lun`'s).
        part_start: Option<u32>,
        /// Times the detect line settled to a new level (diagnostics: a
        /// line that flaps would look like the card coming and going).
        changes: u32,
        /// Diagnostics (docs/hw/cf.md, the slot losing power): READY's
        /// level as last polled, and the first events with their time.
        ready: bool,
        events: CfEvents,
        /// The loader switched the slot's power on and hasn't switched it
        /// off yet. Power Windows Mobile left on with no card in isn't
        /// switched off: the socket is touched only when a card is in.
        powered: bool,
        /// Automatic retries done for this insertion: a card that failed to
        /// attach or stopped answering is taken again up to
        /// [`CF_RETRY_SECS`]'s count, spaced out (a passing hiccup, or a card
        /// pulled and pushed back faster than the detect debounce sees, R43,
        /// no longer leaves the PC an empty drive until someone re-inserts
        /// it); after that it waits for re-insertion or `cf`, never a retry
        /// loop.
        retries: u8,
        /// When the next retry may go (ticks).
        retry_at: u32,
        /// The first PC reads of this unit (diagnostics, docs/hw/cf.md: the
        /// drive showed empty in Explorer): block, count, result, and the
        /// first four bytes read.
        reads: [(u32, u16, bool, [u8; 4]); 6],
        reads_len: usize,
        /// The attached card's own timing is still to be measured (the
        /// ruling M, reminder R7): done at the main loop's next
        /// once-a-second pass with no drive command in progress (within a
        /// second of the attach), so the attach and start-up stay as fast as
        /// they were; until then the card runs at Windows Mobile's timing.
        tune_pending: bool,
        /// What the measurement did, for `cf`.
        tuned: Option<rp_drv_cf::Tuned>,
        /// The write timing: from `rplog/cfwrite.txt` (`limit` 0) or
        /// measured ([`cf_write_tune`]).
        wtuned: Option<rp_drv_cf::WriteTuned>,
    }

    /// The first CF slot events since start-up, timestamped (ms): READY
    /// rising or falling, the card attached, the card dropped as dead, its
    /// protection changed under the PC (a "medium changed" for it).
    struct CfEvents {
        /// 24: a pull, a re-insert and a quick swap all fit (12 filled up
        /// before the quick swap's, 2026-10-25).
        at: [(u32, u8); 24],
        len: usize,
    }

    impl CfEvents {
        fn push(&mut self, kind: u8) {
            if let Some(e) = self.at.get_mut(self.len) {
                *e = (now_ms(), kind);
                self.len += 1;
            }
        }
        fn write(&self, out: &mut Line) {
            let _ = out.write_str("; events");
            for &(ms, kind) in &self.at[..self.len] {
                let what = match kind {
                    b'0' => "ready 0",
                    b'1' => "ready 1",
                    b'A' => "attached",
                    b'W' => "warm (reset only)",
                    b'T' => "own timing",
                    b'K' => "timing kept",
                    b'O' => "power off",
                    b'G' => "protection changed",
                    _ => "dead",
                };
                let _ = write!(out, " {ms}ms {what},");
            }
        }
    }

    impl CfLun {
        /// Follows READY on every loop pass (one register read), recording
        /// changes.
        fn poll_ready(&mut self, gpio: &mut Gpio<Mmio>) {
            let now = gpio.read(CF_READY);
            if now != self.ready {
                self.ready = now;
                self.events.push(if now { b'1' } else { b'0' });
            }
        }

        /// Follows the card's presence ([`cf_card_in`]), read every
        /// [`CF_DETECT_TICKS`] and acted on when two readings in a row agree;
        /// `true` when the card came or went (the caller attaches a card that
        /// came, and tells the PC).
        fn poll_detect(&mut self, gpio: &mut Gpio<Mmio>, cpld: Option<&mut BoardCpld>) -> bool {
            let now = cf_card_in(gpio, cpld);
            let stable = now == self.seen;
            self.seen = now;
            if !stable || now == self.inserted {
                return false;
            }
            self.inserted = now;
            self.retries = 0;
            self.retry_at = rt::ticks();
            self.changes = self.changes.saturating_add(1);
            if !now {
                self.release("removed");
            }
            true
        }

        /// A card that stopped answering is let go (the PC sees an empty
        /// reader, so it stops retrying); `true` when that happened now.
        /// Re-inserting it or `cf` takes it again, from a hardware reset.
        fn drop_if_dead(&mut self) -> bool {
            matches!(&self.slot, CfSlot::Card(c) if c.is_dead()) && {
                self.events.push(b'D');
                self.release("stopped answering");
                true
            }
        }

        /// The slot is powered only while it holds a card, as Windows Mobile
        /// does: once the card is removed, dropped as dead, or fails to
        /// attach, the power we switched on goes off (CPLD `0x10` bit 12,
        /// 10 ms, `0x16` bit 1). Checked every loop pass, so every way of
        /// letting the card go is covered; `true` when it switched off now.
        fn power_down_if_unused(&mut self, cpld: Option<&mut BoardCpld>) -> bool {
            if !self.powered || matches!(self.slot, CfSlot::Card(_)) {
                return false;
            }
            let Some(cpld) = cpld else {
                return false;
            };
            cpld.set_cf_power(false, &mut BusyWait);
            self.powered = false;
            self.events.push(b'O');
            true
        }

        /// Lets the card go, keeping the socket's windows for the next `cf`.
        fn release(&mut self, why: &'static str) {
            if let CfSlot::Card(_) = self.slot {
                let CfSlot::Card(card) = core::mem::replace(&mut self.slot, CfSlot::Untried) else {
                    return;
                };
                let (attr, common, dma) = card.into_parts();
                self.slot = CfSlot::Idle(attr, common, dma, why);
            }
            self.guard = None;
            self.part_start = None;
        }

        /// Rebuilds the guard from the card as it is now (attached, or after
        /// anything the loader wrote); `true` when the PC's view of the
        /// protection changed.
        fn refresh_guard(&mut self) -> bool {
            let was = self.read_only();
            self.guard = None;
            self.part_start = None;
            if let CfSlot::Card(card) = &mut self.slot
                && self.inserted
            {
                if let Some(start) = cf_partition_start(card) {
                    self.part_start = Some(start);
                    if let Ok(mut v) = AnyVolume::mount(Fed::Cf(card), start) {
                        guard_with_icon(&mut v, &CF_BOOT_FILES, CF_DEVICE_ICON, &mut self.guard);
                    }
                }
            }
            was != self.read_only()
        }
    }

    impl BlockDevice for CfLun {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            match &mut self.slot {
                CfSlot::Card(c) if self.inserted => {
                    let r = c.read_blocks(lba, buf);
                    if let Some(e) = self.reads.get_mut(self.reads_len) {
                        let head = buf.first_chunk().copied().unwrap_or_default();
                        *e = (lba, (buf.len() / 512) as u16, r.is_ok(), head);
                        self.reads_len += 1;
                    }
                    r
                }
                _ => Err(BlockError::Device),
            }
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let guard = match &self.guard {
                Some(g) if self.writable && g.allows(lba, buf) => g,
                _ => return Err(BlockError::ReadOnly),
            };
            match &mut self.slot {
                CfSlot::Card(c) if self.inserted => {
                    write_unviewed(guard, lba, buf, &mut |at, b| c.write_blocks(at, b))
                }
                _ => Err(BlockError::Device),
            }
        }
    }

    impl Storage for CfLun {
        fn blocks(&self) -> u32 {
            match &self.slot {
                CfSlot::Card(c) => c.sectors(),
                _ => 0,
            }
        }
        fn present(&self) -> bool {
            self.inserted && matches!(self.slot, CfSlot::Card(_))
        }
        fn read_only(&self) -> bool {
            !self.writable || self.guard.is_none()
        }
        fn view(&self, lba: u32, buf: &mut [u8]) {
            if let Some(g) = &self.guard {
                g.view(lba, buf);
            }
        }
        fn product(&self) -> &[u8; 16] {
            b"CF card         "
        }
    }

    /// Attaches the card in the slot unless it is attached already: slot
    /// power cycled and the card reset (whatever an earlier owner left is
    /// not trusted), then identified. `soft` skips both (diagnostics). How
    /// the reset went when it ran; a failure leaves the slot `Idle` with
    /// the reason, for `cf` or the next insertion to try again (never a
    /// retry loop: a broken card would be power-cycled forever).
    #[inline(never)]
    fn cf_attach(
        lun: &mut CfLun,
        gpio: &mut Gpio<Mmio>,
        cpld: Option<&mut BoardCpld>,
        soft: bool,
    ) -> Option<rp_drv_cf::ResetSeen> {
        let slot = &mut lun.slot;
        let (attr, common, dma) = match core::mem::replace(slot, CfSlot::Unavailable) {
            CfSlot::Untried => {
                let (attr, common) = devices::take_cf()?;
                (attr, common, rt::take_dma(dma_map::CF))
            }
            CfSlot::Idle(attr, common, dma, _) => (attr, common, dma),
            card @ CfSlot::Card(_) => {
                *slot = card;
                return None;
            }
            CfSlot::Unavailable => return None,
        };
        let mut delay = |us| rt::delay_us(us);
        // Every card is taken at Windows Mobile's timing, whatever the last
        // card was tuned to (a slower card would misread its CIS at it).
        let _ = devices::set_cf_mem_timing(devices::CF_MEM_TIMING_WM);
        lun.tuned = None;
        lun.wtuned = None;
        // Reads by DMA from the data window when it reads IDENTIFY as the
        // 16-bit port does (docs/research/storage-speed.md).
        let phys = Some(devices::cf_common_phys().unwrap_or(0));
        let taken = match cpld {
            Some(cpld) if !soft => {
                // A slot found powered with its card ready (as Windows Mobile
                // hands it over) needs only the reset below, not the 0.4 s
                // power cycle: the CF RESET line is a hard reset by itself
                // (CF specification; the 100 us pulse, docs/hw/cf.md). A slot
                // we switched off, or a card that went in since, gets both.
                if cpld.cf_powered() && gpio.read(CF_READY) {
                    lun.events.push(b'W');
                } else {
                    cf_power_cycle(cpld);
                }
                lun.powered = true;
                let lines = &mut CfSocketLines { gpio, cpld };
                CfCard::init_with(attr, common, dma, phys, lines, &mut delay)
            }
            _ => CfCard::init_with(attr, common, dma, phys, &mut rp_drv_cf::NoLines, &mut delay),
        };
        match taken {
            Ok((card, seen)) => {
                lun.events.push(b'A');
                lun.tune_pending = true;
                *slot = CfSlot::Card(card);
                // Before the PC first asks: it sees the card's protection
                // as it will stay.
                lun.refresh_guard();
                Some(seen)
            }
            Err((e, attr, common, dma)) => {
                *slot = CfSlot::Idle(attr, common, dma, e.name());
                None
            }
        }
    }

    /// What `CfCard::tune` did, in words with its numbers (memory-clock
    /// cycles a read).
    struct TunedText(rp_drv_cf::Tuned);

    impl core::fmt::Display for TunedText {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            use rp_drv_cf::timing::Timing;
            let cycles = |v: u32| Timing::from_mcmem(v).cycle_cycles();
            match self.0 {
                rp_drv_cf::Tuned::Applied {
                    was,
                    now,
                    limit,
                    clamped,
                } => write!(
                    f,
                    "own, {} cycles a read (the card's limit {}, Windows Mobile's {}){}",
                    cycles(now),
                    cycles(limit),
                    cycles(was),
                    if clamped { ", clamped" } else { "" }
                ),
                rp_drv_cf::Tuned::Refused { card_ok, .. } => write!(
                    f,
                    "Windows Mobile's (the card's own failed its check; card reads right {card_ok})"
                ),
                rp_drv_cf::Tuned::Kept(why) => write!(f, "Windows Mobile's ({why})"),
            }
        }
    }

    /// What the write timing is, in words with its numbers.
    struct WriteText(rp_drv_cf::WriteTuned);

    impl core::fmt::Display for WriteText {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            use rp_drv_cf::timing::Timing;
            let cycles = |v: u32| Timing::from_mcmem(v).cycle_cycles();
            match self.0 {
                rp_drv_cf::WriteTuned::Applied { limit: 0, now } => {
                    write!(f, "{} cycles (kept)", cycles(now))
                }
                rp_drv_cf::WriteTuned::Applied { limit, now } => {
                    write!(f, "{} cycles (limit {})", cycles(now), cycles(limit))
                }
                rp_drv_cf::WriteTuned::Refused { tried } => {
                    write!(f, "Windows Mobile's ({} refused)", cycles(tried))
                }
                rp_drv_cf::WriteTuned::Kept(why) => write!(f, "Windows Mobile's ({why})"),
            }
        }
    }

    /// The socket's common-memory timing register, for `CfCard::tune`.
    struct CfSocket;

    impl rp_drv_cf::SocketTiming for CfSocket {
        fn read(&mut self) -> u32 {
            devices::cf_mem_timing().unwrap_or(devices::CF_MEM_TIMING_WM)
        }
        fn write(&mut self, value: u32) {
            let _ = devices::set_cf_mem_timing(value);
        }
    }

    fn set_cf_timing(value: u32) {
        let _ = devices::set_cf_mem_timing(value);
    }

    /// Measures the attached card's own timing (`CfCard::tune`, reads only)
    /// and uses it for reads; writes stay at Windows Mobile's timing, the
    /// one they are proven at (`CfCard::write_at`).
    #[inline(never)]
    fn cf_tune(lun: &mut CfLun) {
        let CfSlot::Card(card) = &mut lun.slot else {
            return;
        };
        let tuned = card.tune(&mut CfSocket);
        if let rp_drv_cf::Tuned::Applied { now, .. } = tuned {
            card.write_at(set_cf_timing, now, devices::CF_MEM_TIMING_WM);
            lun.events.push(b'T');
        } else {
            lun.events.push(b'K');
        }
        lun.tuned = Some(tuned);
    }

    /// How often the CF slot's detect is read: 50 ms, so a card pulled and
    /// pushed back in a fraction of a second is seen within ~100 ms (two
    /// agreeing readings). Once a second missed a 0.12 s swap on the X51v
    /// and the card came back only 17 s later, when a read failed (R43,
    /// 2026-10-25; the option A). One CPLD register read.
    const CF_DETECT_TICKS: u32 = TICK_1S / 20;

    /// The CF drive's command trace (`cf trace`, R43): 16 KiB at the end of
    /// the scratch area, 819 commands.
    const CF_TRACE_BYTES: usize = 16 * 1024;

    /// The waits before each automatic retry of a CF card that is in but
    /// not attached (R43): one second, three, ten; then no more until it is
    /// re-inserted or `cf` asks.
    const CF_RETRY_SECS: [u32; 3] = [1, 3, 10];

    /// The CF cards' write timings, one card a line (`identity data-timing
    /// limit model`), measured once per card (the ruling A, R28).
    const CF_WRITE_FILE: &str = "rplog/cfwrite.txt";
    /// The sectors the write search writes (its own file, kept for a later
    /// search): 32 pieces, a fresh one each step.
    const CF_WRITE_TEST: &str = "rplog/cfwrite.bin";
    /// One step's sectors: 8 (4 KiB).
    const CF_WRITE_BYTES: usize = 8 * 512;
    /// The test file: 256 sectors (128 KiB).
    const CF_WRITE_AREA: u32 = 256;

    /// This card's line in [`CF_WRITE_FILE`] (read into `file`): its write
    /// timing, and the file's length.
    fn cf_known(lun: &mut CfLun, file: &mut [u8], work: &mut [u8]) -> (Option<u32>, usize) {
        let id = match &lun.slot {
            CfSlot::Card(c) => c.identity(),
            _ => return (None, 0),
        };
        let mut len = 0;
        let Ok(mut vol) = mount_cf(lun) else {
            return (None, 0);
        };
        let _ = vol.read_back(CF_WRITE_FILE, work, &mut |c| {
            let k = c.len().min(file.len() - len);
            file[len..len + k].copy_from_slice(&c[..k]);
            len += k;
        });
        let found = file[..len].split(|&b| b == b'\n').find_map(|l| {
            let mut w = l.split(|&b| b == b' ');
            (parse_hex(w.next()?)? == id).then_some(())?;
            parse_hex(w.next()?)
        });
        (found, len)
    }

    /// Right after an attach: a card whose write timing isn't kept yet is
    /// measured now, read and write timing both, before the PC can look at
    /// it (a change after its first look would show it "medium changed",
    /// the drive drawn empty: the attach check in `emu-cf`). A card already
    /// kept writes nothing; its read timing is measured later, as before.
    fn cf_attached(lun: &mut CfLun, scratch: &mut [u8]) {
        if !matches!(lun.slot, CfSlot::Card(_)) {
            return;
        }
        let (file, work) = scratch.split_at_mut(4096);
        if cf_known(lun, file, work).0.is_none() && lun.tune_pending {
            lun.tune_pending = false;
            cf_tune(lun);
            cf_write_tune(lun, scratch);
        }
    }

    /// After [`cf_tune`] applied the card's read timing: its write timing
    /// (rule M for writes, the ruling A 2026-10-25), from
    /// [`CF_WRITE_FILE`] if this card is there, else measured once
    /// ([`rp_drv_cf::CfCard::tune_writes`] on [`CF_WRITE_TEST`]) and added
    /// to it. `true` when the card's files changed (the PC must re-read
    /// it). A card the file system can't open writes at Windows Mobile's
    /// timing.
    #[inline(never)]
    fn cf_write_tune(lun: &mut CfLun, scratch: &mut [u8]) -> bool {
        let Some(rp_drv_cf::Tuned::Applied {
            now: read, limit, ..
        }) = lun.tuned
        else {
            return false;
        };
        let wm = devices::CF_MEM_TIMING_WM;
        let (file, rest) = scratch.split_at_mut(4096);
        let (buf, rest) = rest.split_at_mut(CF_WRITE_BYTES);
        let (back, work) = rest.split_at_mut(CF_WRITE_BYTES);
        let id = match &lun.slot {
            CfSlot::Card(c) => c.identity(),
            _ => return false,
        };
        // The file's lines so far; this card's, if it's there.
        let (found, len) = cf_known(lun, file, work);
        if let Some(data) = found {
            if let CfSlot::Card(c) = &mut lun.slot {
                c.write_data_at(set_cf_timing, read, wm, data);
            }
            lun.wtuned = Some(rp_drv_cf::WriteTuned::Applied {
                limit: 0,
                now: data,
            });
            return false;
        }
        // Measured: on its own sectors, then the line added.
        let lba = {
            let Ok(mut vol) = mount_cf(lun) else {
                return false;
            };
            match vol.reserve(CF_WRITE_TEST, CF_WRITE_AREA as usize * 512, work) {
                Ok(r) => r.lba,
                Err(_) => return false,
            }
        };
        let CfSlot::Card(card) = &mut lun.slot else {
            return true;
        };
        let w = card.tune_writes(
            set_cf_timing,
            read,
            wm,
            limit,
            lba,
            CF_WRITE_AREA,
            buf,
            back,
        );
        lun.wtuned = Some(w);
        let (data, wlimit) = match w {
            rp_drv_cf::WriteTuned::Applied { limit, now } => (now, limit),
            _ => (wm, 0),
        };
        let mut line = Line::new();
        let _ = write!(line, "{id:08x} {data:#010x} {wlimit:#010x} ");
        if let CfSlot::Card(c) = &lun.slot {
            for &b in c.model() {
                let _ = line.write_char(if b == b' ' { '_' } else { char::from(b) });
            }
        }
        let _ = line.write_str("\n");
        let add = line.as_str().as_bytes();
        if len + add.len() <= file.len() {
            file[len..len + add.len()].copy_from_slice(add);
            if let Ok(mut vol) = mount_cf(lun) {
                let _ = vol.put(CF_WRITE_FILE, &file[..len + add.len()], work);
            }
        }
        true
    }

    /// A hexadecimal number, with or without `0x`.
    fn parse_hex(t: &[u8]) -> Option<u32> {
        let t = t.strip_prefix(b"0x").unwrap_or(t);
        if t.is_empty() || t.len() > 8 {
            return None;
        }
        t.iter()
            .try_fold(0u32, |v, &c| Some(v << 4 | char::from(c).to_digit(16)?))
    }

    /// Whether a CompactFlash card is in the slot: CPLD `0x04` bit 1, which
    /// follows the card both ways with the slot powered or not (`rp-cfdetect`
    /// on the device, 2026-10-16), so a card pushed back in after the slot
    /// was switched off is seen; GPIO13 only without a CPLD.
    fn cf_card_in(gpio: &mut Gpio<Mmio>, cpld: Option<&mut BoardCpld>) -> bool {
        match cpld {
            Some(c) => c.cf_present(),
            None => !gpio.read(CF_DETECT),
        }
    }

    /// `cf`: attaches the CompactFlash card (hardware reset first: whatever
    /// an earlier owner left is not trusted) and identifies it, read-only:
    /// model, capacity, whether its write cache is off, and its first
    /// partition. An attached card is only reported. The socket is touched
    /// only when GPIO13 says a card is in it. `soft` (diagnostics, the A/B
    /// for docs/hw/cf.md) skips the hardware reset.
    #[inline(never)]
    fn cf_command(
        lun: &mut CfLun,
        gpio: &mut Gpio<Mmio>,
        mut cpld: Option<&mut BoardCpld>,
        soft: bool,
        out: &mut Line,
    ) {
        if !cf_card_in(gpio, cpld.as_deref_mut()) {
            let _ = write!(out, "RPL ERR cf: no card\r\n");
            return;
        }
        // What the slot looked like before this command (diagnostics).
        let was = match lun.slot {
            CfSlot::Untried => "untried",
            CfSlot::Card(_) => "card",
            CfSlot::Idle(_, _, _, why) => why,
            CfSlot::Unavailable => "unavailable",
        };
        let (was_in, changes) = (lun.inserted, lun.changes);
        let ready_before = gpio.read(CF_READY);
        lun.inserted = true;
        lun.seen = true;
        let reset = cf_attach(lun, gpio, cpld, soft);
        let card = match &mut lun.slot {
            CfSlot::Card(c) => c,
            CfSlot::Idle(_, _, _, why) => {
                let _ = write!(
                    out,
                    "RPL ERR cf: {why} (was {was}; GPIO84 {} before, {} now)\r\n",
                    u8::from(ready_before),
                    u8::from(gpio.read(CF_READY)),
                );
                return;
            }
            CfSlot::Untried | CfSlot::Unavailable => {
                let _ = write!(out, "RPL ERR cf: socket unavailable\r\n");
                return;
            }
        };
        let mut block = [0u8; rp_drv_cf::SECTOR];
        let read = card.read_blocks(0, &mut block);
        let (st, err) = card.registers();
        let first = match read {
            Err(_) => "sector 0 unreadable",
            Ok(()) => match mbr_partitions(&block).and_then(|p| p[0]) {
                Some(p) if p.kind == 0x0C || p.kind == 0x0B => "FAT32 partition",
                Some(p) if p.kind == 0x07 => "exFAT/NTFS partition",
                Some(p) if p.kind == 0x06 || p.kind == 0x04 || p.kind == 0x0E => "FAT16 partition",
                Some(_) => "other partition",
                None => "no partition table",
            },
        };
        let _ = write!(
            out,
            "RPL OK cf: {} MB ({} sectors), write cache {}, reads by {} ({} paths refused), {first}, model ",
            card.sectors() / 2048,
            card.sectors(),
            if card.write_cache_off() { "off" } else { "on" },
            card.read_path().name(),
            card.path_mismatches(),
        );
        for &b in card.model().iter().take(40) {
            let _ = out.write_char(char::from(b));
        }
        let _ = match lun.tuned {
            Some(t) => write!(out, "; timing {}", TunedText(t)),
            None => write!(out, "; timing Windows Mobile's (own not yet measured)"),
        };
        if let Some(w) = lun.wtuned {
            let _ = write!(out, "; writes {}", WriteText(w));
        }
        // Diagnostics for the first device runs: the slot's state before
        // this command, detect changes seen, the task file after the read,
        // and sector 0's first 16 bytes and signature when it read.
        let _ = write!(
            out,
            "; was {was} (in {was_in}, detect changes {changes}); status {st:02x} error {err:02x}"
        );
        // GPIO84 (slot power / READY) before, while RESET was held (low
        // proves CPLD 0x18 bit 1 is the card's reset), and how long the
        // driver waited for it; `soft` (the old way) does none of it.
        match reset {
            Some(seen) if !soft => {
                let _ = write!(
                    out,
                    "; slot power-cycled; GPIO84 {} before, {} in reset, high after {} ms",
                    u8::from(ready_before),
                    if seen.busy_in_reset { "low" } else { "high" },
                    seen.ready_ms,
                );
            }
            Some(_) => {
                let _ = out.write_str("; soft: no power cycle or reset");
            }
            None => {}
        }
        if read.is_ok() {
            let _ = out.write_str("; s0");
            for b in block[..16].iter().chain(&block[510..]) {
                let _ = write!(out, " {b:02x}");
            }
        }
        let _ = out.write_str("\r\n");
    }

    /// `card dma` reports the DMA policy; `card dma writes` lets writes use
    /// DMA for this session (only when reads passed their self-test);
    /// `card dma old`, in an `EARLY_BUILD` alone, in the order every build
    /// used until 2026-12-28.
    #[inline(never)]
    fn card_dma(lun: &mut Lun, policy: &DmaPolicy, args: &[u8], out: &mut Line) {
        let host = match (lun.card.as_mut(), lun.spare.as_mut()) {
            (Some(sd), _) => sd.host_mut(),
            (None, Some(h)) => h,
            (None, None) => {
                let _ = write!(out, "RPL ERR dma: no SD controller\r\n");
                return;
            }
        };
        let (reads, _) = host.dma_allowed();
        let old = rp_drv_pxa_mmc::EARLY_BUILD && args == b" old";
        if args == b" writes" || old {
            if !reads {
                let _ = write!(
                    out,
                    "RPL ERR dma: reads {}, so writes stay off\r\n",
                    policy.verdict
                );
                return;
            }
            host.set_dma(true, true);
            host.set_early(old);
        } else if !args.is_empty() {
            let _ = write!(out, "RPL ERR usage: card dma [writes]\r\n");
            return;
        }
        let (_, writes_now) = host.dma_allowed();
        let _ = write!(
            out,
            "RPL OK dma reads {}, writes {}, {} transfers\r\n",
            if reads { policy.verdict } else { "off" },
            if writes_now { "on" } else { "off" },
            host.dma_transfers()
        );
    }

    /// The card test's file, one run of [`TEST_UNITS`] pieces of 4 MiB.
    const TEST_FILE: &str = "RPSDTEST.BIN";
    const TEST_UNITS: u32 = 96;
    const TEST_UNIT_BLOCKS: u32 = 8192;
    /// No card over 32 GB is ever written by the test. Which card is in is
    /// checked by whoever runs it: each needs the owner's yes.
    const TEST_CARD_BLOCKS: u32 = 65_000_000;

    /// The words block `lba` holds in round `round` of the card test.
    fn test_block(lba: u32, round: u32, out: &mut [u8]) {
        let mut x = lba.wrapping_mul(0x9E37_79B9) ^ round.wrapping_mul(0x85EB_CA6B) ^ 0x5D7E_57A1;
        for w in out.as_chunks_mut::<4>().0 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *w = x.wrapping_add(lba).to_le_bytes();
        }
    }

    /// `card test make`, `card test w <unit> <way> <round>`, `card test r
    /// <unit> <round>` (R1438, a build with `RP_SD_WRITE_TEST` only): one
    /// new file of the test's own, written 16 KiB a command as the drive
    /// writes, by the FIFO or DMA (`way` bit 1) and stopped as ours or as
    /// Dell's (`way` bit 0), then read back and compared. Bit 2: without
    /// ACMD23; bit 3: 64 KiB a command; bit 4: the clock at 9.75 MHz; bit 5:
    /// 30 ms of rest after each command; bit 6: the DMA started before the
    /// command, as every build did until 2026-12-28 (`EARLY_BUILD`); bit 7:
    /// 192 KiB a command, 128 with bit 3 (64 KiB ones over ground laid so are
    /// what a 32 GB card lost, R1344); bit 8: 1 MiB a command, 2 with bit 3.
    /// `card test r <unit> <round> <way>` reads in the way's length, by DMA
    /// as every read here, for the speed; without it in pieces of 4 KiB.
    #[inline(never)]
    fn card_test(
        lun: &mut Lun,
        args: &[u8],
        scratch: &mut [u8],
        out: &mut Line,
        feed: &mut dyn FnMut(),
    ) {
        let locked = lun.locked;
        let Some(sd) = lun.card.as_mut().filter(|_| !locked) else {
            let _ = out.write_str("RPL ERR test: no card to write\r\n");
            return;
        };
        if sd.blocks() == 0 || sd.blocks() >= TEST_CARD_BLOCKS {
            let _ = write!(
                out,
                "RPL ERR test: refused, a card over 32 GB ({} blocks)\r\n",
                sd.blocks()
            );
            return;
        }
        let bytes = TEST_UNITS * TEST_UNIT_BLOCKS * 512;
        let found = {
            let mut vol = match mount_any(sd) {
                Ok(v) => v,
                Err(why) => {
                    let _ = write!(out, "RPL ERR test: {why}\r\n");
                    return;
                }
            };
            feed();
            if args == b"make" && vol.extent(TEST_FILE).is_err() {
                // (linked as it lies: nothing written over the run first)
                let made = vol
                    .stage(TEST_FILE, bytes as usize, scratch)
                    .and_then(|s| vol.commit(TEST_FILE, s, scratch));
                if let Err(e) = made {
                    let _ = write!(out, "RPL ERR test: no file: {e:?}\r\n");
                    return;
                }
            }
            feed();
            vol.extent(TEST_FILE)
        };
        let Ok(file) = found else {
            let _ = out.write_str("RPL ERR test: no test file\r\n");
            return;
        };
        if file.sectors != TEST_UNITS * TEST_UNIT_BLOCKS {
            let _ = out.write_str("RPL ERR test: that file is not the test's\r\n");
            return;
        }
        if args == b"make" {
            let _ = write!(
                out,
                "RPL OK test file at {} +{}\r\n",
                file.lba, file.sectors
            );
            return;
        }
        let mut nums = args
            .get(2..)
            .unwrap_or(&[])
            .split(|&b| b == b' ')
            .map(parse_number);
        let mut num = || nums.next().flatten();
        let write = args.starts_with(b"w ");
        let (unit, way) = (num(), if write { num() } else { Some(0) });
        let (Some(unit), Some(way), Some(round)) = (unit, way, num()) else {
            let _ = out.write_str(LoadError::BadCommand.reply());
            return;
        };
        if unit >= TEST_UNITS
            || way > 511
            || (way & 64 != 0 && !rp_drv_pxa_mmc::EARLY_BUILD)
            || !(write || args.starts_with(b"r "))
        {
            let _ = out.write_str(LoadError::BadCommand.reply());
            return;
        }
        let at = file.lba + unit * TEST_UNIT_BLOCKS;
        // (reads in pieces of 4 KiB: a bad one is read block by block, up to
        // 2.4 s each, and the watchdog is fed only between pieces)
        let long = if write { Some(way) } else { num() };
        let run: u32 = match long.map(|w| w & 0x188) {
            Some(0) => 32,
            Some(8) => 128,
            Some(0x80) => 384,
            Some(0x88) => 256,
            Some(0x100) => 2048,
            Some(0x108) => 4096,
            _ => 8,
        };
        let skip = scratch.as_ptr().align_offset(32);
        let Some(buf) = scratch.get_mut(skip..skip + run as usize * 512) else {
            let _ = out.write_str("RPL ERR test: no room\r\n");
            return;
        };
        let us = |t: u32| rt::ticks().wrapping_sub(t) / 3;
        let (mut errors, mut slowest, mut slow, mut total) = (0u32, 0u32, 0u32, 0u32);
        let (mut bad, mut bits, mut first) = (0u32, 0u32, 0u32);
        let before = sd.host().unprogrammed();
        // (writes the card refused and that went again: silent until 2026-12-28)
        let told = (sd.host().write_runs().refused, sd.told_at_stop());
        let allowed = sd.host().dma_allowed();
        if write {
            sd.host_mut().set_dma(allowed.0, way & 2 != 0);
            sd.host_mut().set_late_stop(way & 1 != 0);
            sd.host_mut().set_early(way & 64 != 0);
            if way & 16 != 0 {
                rp_drv_sdcard::SdHost::set_clock(sd.host_mut(), 9_750_000);
            }
        }
        let announced = write.then(|| sd.set_pre_erase(way & 4 == 0));
        for lba in (at..at + TEST_UNIT_BLOCKS).step_by(run as usize) {
            feed();
            // (the last one of 192 KiB is short: 4 MiB isn't a whole number of them)
            let blocks = run.min(at + TEST_UNIT_BLOCKS - lba);
            let buf = &mut buf[..blocks as usize * 512];
            if write {
                for (b, l) in buf.chunks_mut(512).zip(lba..) {
                    test_block(l, round, b);
                }
            }
            let t = rt::ticks();
            let r = if write {
                sd.write_blocks(lba, buf)
            } else {
                sd.read_blocks(lba, buf)
            };
            let took = us(t);
            if write && way & 32 != 0 {
                // (a rest of 30 ms after each command, for the card's own work)
                let rest = rt::ticks();
                while us(rest) < 30_000 {}
            }
            total = total.wrapping_add(took);
            slowest = slowest.max(took);
            slow += u32::from(took > 200_000);
            if r.is_err() {
                errors += 1;
                if first == 0 {
                    first = lba;
                }
            } else if !write {
                for (b, l) in buf.chunks(512).zip(lba..) {
                    let mut want = [0u8; 512];
                    test_block(l, round, &mut want);
                    let wrong: u32 = b.iter().zip(&want).map(|(a, w)| (a ^ w).count_ones()).sum();
                    if wrong != 0 {
                        bad += 1;
                        bits = bits.wrapping_add(wrong);
                        if first == 0 {
                            first = l;
                        }
                    }
                }
            }
            // (a failed spot reads for half a minute: said, not worn out)
            if errors + if write { 0 } else { slow } >= 3 {
                break;
            }
        }
        let still = sd.host().unprogrammed().wrapping_sub(before);
        let refused = (sd.host().write_runs().refused.wrapping_sub(told.0))
            .wrapping_add(sd.told_at_stop().wrapping_sub(told.1));
        if write {
            sd.host_mut().set_dma(allowed.0, allowed.1);
            sd.host_mut().set_late_stop(false);
            sd.host_mut().set_early(false);
            if way & 16 != 0 {
                rp_drv_sdcard::SdHost::set_clock(sd.host_mut(), rp_drv_sdcard::TRANSFER_HZ);
            }
        }
        if let (Some(before), 0) = (announced, way & 4) {
            // (as the card left it: one that refused it isn't asked again)
            let now = sd.pre_erases();
            sd.set_pre_erase(before && now);
        } else if let Some(before) = announced {
            sd.set_pre_erase(before);
        }
        let _ = write!(
            out,
            "RPL OK test {} unit {unit} at {at} way {way} round {round}: {errors} errors, {bad} blocks wrong, {bits} bits, first {first}, slow {slow}, slowest {slowest} us, all {total} us, still programming {still}, refused {refused}{}\r\n",
            if write { "wrote" } else { "read" },
            card_note(sd)
        );
    }

    /// `card peek <lba> <offset>`: 16 bytes of a block as hex (read-only),
    /// to look at boot sector flags or FAT entries.
    #[inline(never)]
    fn card_peek(lun: &mut Lun, args: &[u8], out: &mut Line) {
        let mut words = args.split(|&b| b == b' ').filter(|w| !w.is_empty());
        let (Some(Some(lba)), Some(Some(off)), Some(sd)) = (
            words.next().map(parse_number),
            words.next().map(parse_number),
            lun.card.as_mut(),
        ) else {
            let _ = out.write_str(LoadError::BadCommand.reply());
            return;
        };
        let off = (off as usize).min(rp_drv_sdcard::BLOCK - 16) & !15;
        let mut b = [0u8; rp_drv_sdcard::BLOCK];
        if sd.read(lba, &mut b).is_err() {
            let _ = write!(out, "RPL ERR peek: didn't read{}\r\n", card_note(sd));
            return;
        }
        let _ = write!(out, "RPL OK peek {lba}+{off}:");
        for x in &b[off..off + 16] {
            let _ = write!(out, " {x:02x}");
        }
        let _ = out.write_str("\r\n");
    }

    /// `backlight` reports the level; `backlight <0-100>` fades to it
    /// (perceptual percent, rp-drv-pxa-pwm).
    #[inline(never)]
    fn backlight_command(bl: Option<&mut Backlight<Mmio>>, args: &[u8], out: &mut Line) {
        let Some(bl) = bl else {
            let _ = out.write_str("RPL ERR backlight: PWM0 unavailable\r\n");
            return;
        };
        if args.iter().any(|b| !b.is_ascii_whitespace()) {
            let Some(level) = parse_number(args).filter(|&l| l <= 100) else {
                let _ = out.write_str(LoadError::BadCommand.reply());
                return;
            };
            bl.fade_to(level, &mut |us| rt::delay_us(us));
        }
        let level = bl.level();
        let (on, counts) = bl.duty();
        let _ = write!(out, "RPL OK backlight {level}% (duty {on}/{counts})\r\n");
    }

    /// CPLD registers as ` offset=value` pairs (`all`: zeros too).
    fn cpld_regs(out: &mut Line, regs: &[u16; rp_drv_cpld::REGS], all: bool) {
        for (k, &v) in regs.iter().enumerate() {
            if all || v != 0 {
                let _ = write!(out, " {:02x}={v:04x}", k * 2);
            }
        }
    }

    /// `handoff`: what `_start` found running at this loader's start, how
    /// long its DMA took to stop, and when the 2700G and the loader were
    /// ready (milliseconds since the start), and when each start-up stage
    /// before the display ended (`stages`: the SD card, its DMA self-test and
    /// file system checks, the CF slot), to find where the boot time goes.
    #[inline(never)]
    fn handoff_command(ready_at: u32, stages: &[u32; 3], out: &mut Line) {
        let ms = |t: u32| t / (TICK_1S / 1000);
        let _ = write!(
            out,
            "RPL OK handoff: card {} ms, dma+fat {} ms, cf {} ms; ",
            ms(stages[0]),
            ms(stages[1]),
            ms(stages[2]),
        );
        match devices::mbx_handoff() {
            Some(h) => {
                let _ = write!(
                    out,
                    "dma running {:08x}, stopped in {} us (stuck {:08x}), 2700G at {} ms, ready at {} ms
",
                    h.found.dma_running,
                    h.stopped.waited * 4 / 13,
                    h.stopped.stuck,
                    ms(h.at),
                    ms(ready_at),
                );
            }
            None => {
                let _ = write!(
                    out,
                    "2700G not taken, ready at {} ms
",
                    ms(ready_at)
                );
            }
        }
    }

    /// A decimal number from a command's argument (spaces ignored).
    fn parse_number(args: &[u8]) -> Option<u32> {
        args.iter()
            .filter(|b| !b.is_ascii_whitespace())
            .try_fold(0u32, |n, &d| {
                d.is_ascii_digit()
                    .then(|| n.checked_mul(10)?.checked_add(u32::from(d - b'0')))
                    .flatten()
            })
    }

    /// `card scrub <lba>`: rewrites a weak block with its own contents, so
    /// the card stores it in a fresh page (a slow block reads fast again).
    /// Only a first-FAT sector, and only when its one read matches its
    /// mirror in the second FAT: the card's own backup, so the data is
    /// verified before and recoverable after. Read back and compared, with
    /// the read time before and after.
    #[inline(never)]
    fn card_scrub(lun: &mut Lun, args: &[u8], out: &mut Line) {
        let lba = args
            .iter()
            .filter(|b| !b.is_ascii_whitespace())
            .try_fold(0u32, |n, &d| {
                d.is_ascii_digit()
                    .then(|| n.checked_mul(10)?.checked_add(u32::from(d - b'0')))
                    .flatten()
            });
        let (Some(lba), Some(sd)) = (lba, lun.card.as_mut()) else {
            let _ = out.write_str(LoadError::BadCommand.reply());
            return;
        };
        let mirror = match mount(sd) {
            Ok(vol) => vol.fat_mirror(lba),
            Err(why) => {
                let _ = write!(out, "RPL ERR scrub: {why}\r\n");
                return;
            }
        };
        let Some(mirror) = mirror else {
            let _ = out.write_str("RPL ERR scrub: only first-FAT sectors (they have a mirror)\r\n");
            return;
        };
        let mut a = [0u8; rp_drv_sdcard::BLOCK];
        let mut b = [0u8; rp_drv_sdcard::BLOCK];
        let t = rt::ticks();
        let first = sd.read(lba, &mut a);
        let before = rt::ticks().wrapping_sub(t) / 3;
        // One read: on the card, reading a weak block again right away is
        // what makes it fail; the mirror is the independent check.
        if first.is_err() {
            let _ = write!(
                out,
                "RPL ERR scrub: the block didn't read{}\r\n",
                card_note(sd)
            );
            return;
        }
        if sd.read(mirror, &mut b).is_err() {
            let _ = write!(
                out,
                "RPL ERR scrub: mirror {mirror} unreadable: not written\r\n"
            );
            return;
        }
        if a != b {
            // How they differ: count, first and last offsets, and the words
            // there (FAT entries are 32-bit), so the cause can be judged.
            let diff: u32 = a.iter().zip(&b).map(|(x, y)| u32::from(x != y)).sum();
            let first = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(0);
            let last = a.iter().zip(&b).rposition(|(x, y)| x != y).unwrap_or(0);
            let w = first & !3;
            let word = |s: &[u8; rp_drv_sdcard::BLOCK]| {
                u32::from_le_bytes([s[w], s[w + 1], s[w + 2], s[w + 3]])
            };
            let _ = write!(
                out,
                "RPL ERR scrub: differs from mirror {mirror} in {diff} bytes ({first}..{last}; at {w}: {:08x} vs {:08x}): not written\r\n",
                word(&a),
                word(&b)
            );
            return;
        }
        if sd.write(lba, &a).is_err() {
            let _ = write!(
                out,
                "RPL ERR scrub: write failed{} (mirror {mirror} still holds the data)\r\n",
                card_note(sd)
            );
            return;
        }
        let t = rt::ticks();
        let ok = sd.read(lba, &mut b).is_ok() && a == b;
        let after = rt::ticks().wrapping_sub(t) / 3;
        if ok {
            let _ = write!(
                out,
                "RPL OK scrub {lba}: rewritten and verified against mirror {mirror}; read {before} us before, {after} us after\r\n"
            );
        } else {
            let _ = write!(
                out,
                "RPL ERR scrub: read-back differs (mirror {mirror} holds the data)\r\n"
            );
        }
    }

    #[inline(never)]
    fn card_scan_inner(lun: &mut Lun, args: &[u8], out: &mut Line, feed: &mut dyn FnMut()) {
        let mut nums = args
            .split(|&b| b == b' ')
            .filter(|w| !w.is_empty())
            .map(|w| {
                w.iter().try_fold(0u32, |n, &d| {
                    d.is_ascii_digit()
                        .then(|| n.checked_mul(10)?.checked_add(u32::from(d - b'0')))
                        .flatten()
                })
            });
        let (Some(Some(lba)), Some(Some(count)), None) = (nums.next(), nums.next(), nums.next())
        else {
            let _ = out.write_str(LoadError::BadCommand.reply());
            return;
        };
        let Some(sd) = lun.card.as_mut() else {
            no_card(lun.init_error, out);
            return;
        };
        let count = count.min(4096);
        let mut block = [0u8; rp_drv_sdcard::BLOCK];
        let (mut failed, mut first, mut slowest, mut slowest_at) = (0u32, None, 0u32, 0u32);
        for b in lba..lba.saturating_add(count) {
            feed();
            let t = rt::ticks();
            let r = sd.read(b, &mut block);
            let us = rt::ticks().wrapping_sub(t) / 3;
            if us > slowest {
                slowest = us;
                slowest_at = b;
            }
            if r.is_err() {
                failed += 1;
                first.get_or_insert(b);
            }
        }
        let _ = write!(
            out,
            "RPL OK scan {lba}+{count}: {failed} failed (first {}), slowest {slowest} us at {slowest_at}{}\r\n",
            first.unwrap_or(0),
            if failed > 0 {
                card_note(sd)
            } else {
                Note {
                    what: "",
                    failure: None,
                    status: 0,
                }
            },
        );
    }

    /// The card's own error behind a device error, for the reply.
    fn card_note(sd: &Sd) -> Note {
        let what = match sd.last_error() {
            Some(rp_drv_sdcard::Error::Host(rp_drv_sdcard::HostError::Timeout)) => "timeout",
            Some(rp_drv_sdcard::Error::Host(rp_drv_sdcard::HostError::Crc)) => "CRC",
            Some(rp_drv_sdcard::Error::Host(rp_drv_sdcard::HostError::Data)) => "data",
            Some(rp_drv_sdcard::Error::CardStatus(v)) => {
                return Note {
                    what: "status",
                    failure: None,
                    status: v,
                };
            }
            Some(_) => "error",
            None => "",
        };
        Note {
            what,
            failure: sd.host().last_failure(),
            status: 0,
        }
    }

    /// `card_note`'s text: the error and, for a timeout, which command and
    /// the status register it left.
    struct Note {
        what: &'static str,
        failure: Option<(u8, u32)>,
        /// The card's status word, for a card status error.
        status: u32,
    }

    impl core::fmt::Display for Note {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            if self.what.is_empty() {
                return Ok(());
            }
            write!(f, " (card: {}", self.what)?;
            if self.status != 0 {
                write!(f, " {:#010x}", self.status)?;
            }
            if let Some((cmd, stat)) = self.failure {
                write!(f, " on CMD{cmd} stat {stat:#x}")?;
            }
            f.write_str(")")
        }
    }

    fn on_fault(kind: rt::Fault, addr: u32) -> ! {
        crash(format_args!("FAULT {} at {addr:#010x}", kind.name()))
    }

    #[inline(never)]
    fn crash(msg: core::fmt::Arguments) -> ! {
        let mut uart = PxaUart::new(rt::emergency_uart());
        let _ = writeln!(uart, "\n{msg}");
        if let Some((regs, vram)) = devices::emergency_mbx() {
            let mut c =
                crash::emergency_console(regs, vram, (0, 576), (480, 64), 2, (0xFFFF, 0xA800));
            let _ = write!(c, "{msg}");
        }
        halt()
    }

    /// What [`board_step`] did, for the serial line and the PC.
    struct BoardReport {
        /// The first start since HaRET: recorded, nothing put back.
        first: bool,
        /// No intact record was found on a return (recorded afresh).
        lost: bool,
        /// The kinds put back.
        put_back: rp_hal_x51v::board::Differs,
        /// The kinds that still differ when read back after.
        still: rp_hal_x51v::board::Differs,
    }

    impl core::fmt::Display for BoardReport {
        fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
            use rp_hal_x51v::board::Differs;
            if self.first {
                return f.write_str("board: recorded as Windows Mobile left it");
            }
            if self.lost {
                return f.write_str("board: no intact record on a return: recorded afresh");
            }
            if self.put_back.none() {
                return f.write_str("board: as recorded, nothing to put back");
            }
            f.write_str("board: put back")?;
            for (k, name) in Differs::NAMES.iter().enumerate() {
                if self.put_back.0 & (1 << k) != 0 {
                    write!(f, " {name};")?;
                }
            }
            if self.still.none() {
                return f.write_str(" read back: as recorded");
            }
            f.write_str(" read back: STILL DIFFERS")?;
            for (k, name) in Differs::NAMES.iter().enumerate() {
                if self.still.0 & (1 << k) != 0 {
                    write!(f, " {name};")?;
                }
            }
            Ok(())
        }
    }

    /// The board state the record keeps, read now (`regs`: the 2700G's
    /// window; the CPLD's values from its shared shadow).
    fn board_now(
        regs: &mut Mmio,
        cpld: Option<&BoardCpld>,
        pwm: Option<&mut Mmio>,
    ) -> rp_hal_x51v::board::Board {
        use rp_drv_mbx_display::{clock::MBXCLK, reg};
        use rp_hal_api::RegisterBus;
        let pwm = pwm.map_or([0; 3], |p| {
            use rp_drv_pxa_pwm::reg as pr;
            [p.read32(pr::CR), p.read32(pr::DCR), p.read32(pr::PCR)]
        });
        rp_hal_x51v::board::Board {
            cpld14: cpld.map_or(0, |c| c.shadow(0x14)),
            cpld1c: cpld.map_or(0, |c| c.shadow(0x1C)),
            pwm,
            gsctrl: regs.read32(reg::GSCTRL),
            gamma: core::array::from_fn(|k| regs.read32(reg::GFXGAM0 + 4 * k)),
            // As the put-back writes it: never the clocks off (C43).
            mbxclk: rp_drv_mbx_display::clock::never_off(regs.read32(MBXCLK)),
            m24clk: regs.read32(rp_drv_mved::M24CLK),
        }
    }

    /// Quality audit C39 (the option B): at the first start since HaRET
    /// the board as Windows Mobile left it is recorded
    /// (`rp_hal_x51v::board`); on every return from an image, crashed or
    /// not, whatever differs is put back.
    #[inline(never)]
    fn board_step(
        regs: &mut Mmio,
        mut cpld: Option<&mut BoardCpld>,
        mut pwm: Option<&mut Mmio>,
    ) -> BoardReport {
        use rp_drv_mbx_display::reg;
        use rp_hal_api::RegisterBus;
        use rp_hal_x51v::board::{CPLD1C_BITS, CPLD14_BITS, Differs, GSCTRL_GAMMA};
        let first = devices::loader_first_start();
        let now = board_now(regs, cpld.as_deref(), pwm.as_deref_mut());
        let record = devices::board_record();
        let want = match record {
            Some(r) if !first => r,
            _ => {
                devices::set_board_record(&now);
                return BoardReport {
                    first,
                    lost: !first,
                    put_back: Differs::default(),
                    still: Differs::default(),
                };
            }
        };
        let d = want.differs(&now);
        if let Some(c) = cpld.as_deref_mut() {
            for (kind, off, bits, was) in [
                (Differs::AMP, 0x14, CPLD14_BITS, want.cpld14),
                (Differs::CPLD1C, 0x1C, CPLD1C_BITS, want.cpld1c),
            ] {
                if d.0 & kind != 0 {
                    c.clear(off, bits & !was);
                    c.set(off, bits & was);
                }
            }
        }
        if d.0 & Differs::PWM != 0
            && let Some(p) = pwm.as_deref_mut()
        {
            use rp_drv_pxa_pwm::reg as pr;
            p.write32(pr::CR, want.pwm[0]);
            p.write32(pr::PCR, want.pwm[2]);
            p.write32(pr::DCR, want.pwm[1]);
        }
        if d.0 & Differs::GAMMA != 0 {
            for (k, &g) in want.gamma.iter().enumerate() {
                regs.write32(reg::GFXGAM0 + 4 * k, g);
            }
            let g = regs.read32(reg::GSCTRL);
            regs.write32(
                reg::GSCTRL,
                (g & !GSCTRL_GAMMA) | (want.gsctrl & GSCTRL_GAMMA),
            );
        }
        if d.0 & Differs::MBXCLK != 0 {
            rp_drv_mbx_display::clock::restore(regs, want.mbxclk);
        }
        if d.0 & Differs::M24CLK != 0 {
            regs.write32(rp_drv_mved::M24CLK, want.m24clk);
        }
        let after = board_now(regs, cpld.as_deref(), pwm.as_deref_mut());
        BoardReport {
            first: false,
            lost: false,
            put_back: d,
            still: want.differs(&after),
        }
    }

    /// Start-up colours (as in rp-light): a hang leaves the last one on
    /// screen. Red: main entered (the relocation worked); yellow: FFUART
    /// set up; green: MMU on; cyan: 2700G answered.
    #[inline(never)]
    fn step(i: usize) {
        const COLOURS: [u16; 4] = [0xF800, 0xFFE0, 0x07E0, 0x07FF];
        devices::beacon(COLOURS[i], COLOURS[i]);
    }

    fn main() -> ! {
        // A program that ran past its soft limit is back: its timer goes off.
        rt::disarm_run_limit();
        step(0);
        let Some(bus) = rt::take_ffuart() else { halt() };
        let mut uart = PxaUart::new(bus);
        uart.init(115_200);
        step(1);
        rt::set_fault_handler(on_fault);
        rt::init_mmu();
        step(2);
        // R193: the board as found, before the loader's first register
        // write (`diag`'s whitelist: reads with no side effects), for the
        // start-up log on the cards.
        let mut found_regs = [0u32; diag::COUNT];
        diag::snapshot(&mut found_regs);
        // R193: the command line HaRET passed (its script's `set cmdline`),
        // read before anything else runs; acted on at the first start only.
        let mut cmd_line = [0u8; atags::LINE];
        let cmd = devices::boot_cmdline(&mut cmd_line);
        // GPIO, the USB detach and the card first: they run during the
        // display's settle time after the hand-off (`devices::take_mbx`)
        // instead of after it (boot time, docs/design-brief.md).
        let Some(gpio_bus) = rt::take_gpio() else {
            halt()
        };
        let mut gpio = Gpio::new(gpio_bus);
        gpio.make_input(USB_DETECT);
        gpio.make_output(USB_PULLUP, false);
        let Some(udc_bus) = rt::take_udc() else {
            halt()
        };
        // The card first: once the pull-up is on, the PC expects answers
        // within its control-transfer timeout, and card set-up (or giving up
        // on an empty slot) must not stall them (seen in the emulator: the
        // host gave up on the first descriptor request).
        gpio.make_input(SD_DETECT);
        gpio.make_input(SD_LOCK);
        let (card, spare, cpld_found, cpld, sd_error, cpld_table) = open_card();
        // When each start-up stage ended (`handoff`: boot time on the device).
        let mut stages = [rt::since_start(), 0, 0];
        let (mut cpld, cpld_source) = match cpld {
            Some((c, s)) => (Some(c), Some(s)),
            None => (None, None),
        };
        // The trace region: started afresh with each program, sent to the
        // PC on `trace` (the last program's, even after a hang and reset).
        let mut trace_area = devices::take_trace_area();
        let Some(scratch) = devices::take_scratch() else {
            halt()
        };
        // The CF drive's command trace at the scratch area's end (R43).
        let (scratch, trace_buf) = scratch.split_at_mut(scratch.len() - CF_TRACE_BYTES);
        // The start-up log's queue (R193): SDRAM, not the loader's zeroed
        // RAM (ADR-0005's budget).
        let (scratch, blog_buf) = scratch.split_at_mut(scratch.len() - bootlog::BUF);
        let (msc_buf, fat_scratch) = scratch.split_at_mut(MSC_BUF);
        // In: the switch says so, or a card answered anyway (so a wrong
        // reading of the switch can't hide a working card).
        let inserted = !gpio.read(SD_DETECT) || card.is_some();
        let locked = gpio.read(SD_LOCK);
        // The two cards' LUNs in static slots, not `main`'s frame (quality
        // audit C89: each holds a ~1.3 KiB guard; `main`'s frame lay under
        // every path, the deepest MTP's at 84% of the stack).
        static LUN: rt::Slot<Lun> = rt::Slot::new();
        static CF_LUN: rt::Slot<CfLun> = rt::Slot::new();
        let Some(lun) = LUN.put_with(|| Lun {
            card,
            spare,
            writable: true,
            guard: None,
            part_start: None,
            offered: true,
            inserted,
            locked,
            seen: (inserted, locked),
            dirty_found: None,
            init_error: if inserted { sd_error } else { None },
        }) else {
            halt()
        };
        let dma = check_dma(&mut *lun, msc_buf);
        lun.refresh_guard();
        lun.dirty_found = lun.dirty_flag();
        stages[1] = rt::since_start();
        stage_done();
        // The CF card too, before the pull-up (the flaky with no size,
        // 2026-10-15): attached later in the loop, it was "no medium" when
        // the PC enumerated, then away for seconds, and the attach stalled
        // the PC's requests meanwhile; Explorer drew the drive empty and
        // its icon only minutes later. Now the PC finds it ready from its
        // first question, as the SD card.
        let cf_in = cf_card_in(&mut gpio, cpld.as_mut());
        let Some(cf) = CF_LUN.put_with(|| CfLun {
            slot: CfSlot::Untried,
            inserted: cf_in,
            seen: cf_in,
            writable: true,
            guard: None,
            part_start: None,
            changes: 0,
            ready: gpio.read(CF_READY),
            events: CfEvents {
                at: [(0, 0); 24],
                len: 0,
            },
            powered: false,
            retries: 0,
            retry_at: 0,
            reads: [(0, 0, false, [0; 4]); 6],
            reads_len: 0,
            tune_pending: false,
            tuned: None,
            wtuned: None,
        }) else {
            halt()
        };
        cf.events.push(if cf.ready { b'1' } else { b'0' });
        if cf_in {
            cf_attach(&mut *cf, &mut gpio, cpld.as_mut(), false);
        }
        stages[2] = rt::since_start();
        // A card new to this loader: its timings now, before the PC looks
        // (after the attach's stage, which `emu-cf` times for a power cycle).
        cf_attached(&mut *cf, &mut fat_scratch[..SCRATCH]);
        stage_done();

        let Some((mut regs, vram)) = devices::take_mbx() else {
            halt()
        };
        step(3);
        // The board as Windows Mobile left it: recorded at the first start,
        // put back after every image (quality audit C39). Before the
        // display and the backlight are taken over, so they start from it.
        let mut pwm0 = rt::take_pwm0();
        let board = board_step(&mut regs, cpld.as_mut(), pwm0.as_mut());
        let _ = writeln!(uart, "{board}");
        let (plane, _) = Display::new(regs).adopt(MBX_VRAM_SIZE as usize);
        let end = plane.offset + plane.stride * usize::from(plane.height);
        let (top, rest) = vram[plane.offset..end].split_at_mut(plane.stride * STATUS_H);
        // The status band at once: an image may have drawn over this
        // picture (the OS's screen 0 covers it since C71's map, R99,
        // 2026-10-29), and the first full status waits for the card log's
        // finish below (testing showed the old band's letters appear a
        // second late).
        {
            let mut st = Console::new(
                &mut *top,
                plane.stride,
                (0, 0),
                (480, STATUS_H),
                2,
                (0x0000, 0x07FF),
            );
            let _ = writeln!(st, "RetroPane 26 loader");
            let _ = writeln!(st, "starting");
        }
        // The previous program's run: if it crashed or hung, the crash
        // screen goes above the log.
        // The previous run's card log first: its run log is still open.
        // C126: whether the timer's interrupt reaches the core, asked awake.
        // Nothing before here waits for it; the main loop does, and stays
        // awake without it. Said in the run's log, on the card with it.
        let tick_ok = !LOSE_TICK && rt::tick_arrives();
        if !tick_ok {
            const LOST: &str = "[loader: the timer's interrupt does not come: staying awake]";
            let _ = writeln!(uart, "{LOST}");
            if devices::log_flags().is_some() {
                devices::log_append(LOST.as_bytes());
                devices::log_append(b"\n");
            }
        }
        let logged = card_log_finish(&mut LogCards(&mut *lun, &mut *cf));
        let mut pending = devices::log_take();
        // Kept for `log`: a log sent while Windows was re-finding the
        // device can be lost on the way; its bytes stay in RAM until the
        // next image starts.
        let last_run = pending;
        let trouble = pending
            .as_ref()
            .is_some_and(|r| !r.handover && (r.crashed || !r.returned));
        let panel_h = if trouble { CRASH_H } else { 0 };
        let (panel, rest) = rest.split_at_mut(plane.stride * panel_h);
        let mut log = Console::new(
            rest,
            plane.stride,
            (0, 0),
            (480, 640 - STATUS_H - panel_h),
            2,
            (0xFFFF, 0x0000),
        );

        let Some(dest) = devices::take_image_area() else {
            let _ = writeln!(log, "loader not at its home address");
            halt()
        };

        let mut udc = Udc::new(udc_bus);
        // R193: the port registers before the loader's first write to the
        // controller (its clock on since `take_udc`; the snapshot above
        // says whether it was before).
        let usb_found = {
            use rp_drv_pxa_udc::reg;
            [
                udc.read_reg(reg::UDCCR),
                udc.read_reg(reg::UP2OCR),
                udc.read_reg(reg::UP3OCR),
            ]
        };
        // R193: the loader's own start-up log, at its first start after
        // HaRET only (a return from an image has the run's own log), its
        // slot reserved with the PC away.
        let mut blog: Option<BootLog<'static>> = None;
        if board.first {
            let found = Found {
                regs: found_regs,
                usb: usb_found,
                cpld_bus: cpld_found,
                cpld_table,
                cpld_source,
                cpld1c_kept: cpld.as_ref().map(|c| c.shadow(0x1C)),
                record1c: devices::board_record().map(|r| r.cpld1c),
            };
            blog = boot_log_begin(
                &mut *lun,
                &mut *cf,
                &mut fat_scratch[..SCRATCH],
                blog_buf,
                &found,
                &mut log,
            );
        }
        let mut blog_track = BootTrack::new(now_ms(), gpio.levels());
        // A line in the start-up log, with its time (nothing once closed).
        macro_rules! blog {
            ($($a:tt)*) => {{
                if let Some(b) = blog.as_mut() {
                    let mut l = bootlog::Text::<200>::new();
                    stamp(&mut l);
                    let _ = write!(l, $($a)*);
                    let _ = l.write_str("
");
                    b.push(l.bytes());
                }
            }};
        }
        // The PC must see a new device: the pull-up is hard-wired, so after
        // HaRET's hand-over it would keep Windows Mobile's (or the last the
        // user's) and never ask this loader anything. The host controller
        // drives SE0 on the connector instead (~155 ms), the PC takes it as
        // an unplug, and the enable below is a fresh plug-in (docs/hw/udc.md
        // T4). Right before the enable: the PC asks at once. R193's opt-in
        // (`docs/research/sheets/r193-x50v-cpld1c-bit3.md`): CPLD `0x1C` bit
        // 3 set at its time, chosen by HaRET's command line at the first
        // start only; without it no CPLD bit changes here.
        let mut bit3 = match (&cmd, board.first) {
            (Ok(n), true) => atags::bit3(&cmd_line[..*n]),
            _ => Bit3::Off,
        };
        // Which Axim (CPLD 0x06, a status input; R193's detect sheet): on
        // the X50v the loader switches its USB on by itself, before USB,
        // as the opt-in's `=0` does; the X51v and unknown boards as before.
        let unit = rp_hal_x51v::board::unit(cpld_found[3]);
        // The cable pin reads the other way round on the X50v: GPIO14 is 0
        // with the cable or cradle in (storfast C9, 2026-11-13: 0 -> 1 when
        // the X50v left its cradle, 1 -> 0 when it went back), 1 on the X51v.
        let cable_low = unit == rp_hal_x51v::board::Unit::X50v;
        if board.first {
            blog!(
                "unit: {} (CPLD 0x06 {:04X}; 0x14 {:04X}){}",
                unit.name(),
                cpld_found[3],
                cpld_found[10],
                if unit == rp_hal_x51v::board::Unit::X50v && bit3 == Bit3::Off {
                    ": CPLD 0x1C bit 3 on at the start, its USB switch"
                } else {
                    ""
                }
            );
            if unit == rp_hal_x51v::board::Unit::X50v && bit3 == Bit3::Off {
                bit3 = Bit3::At(0);
            }
        }
        if board.first {
            match &cmd {
                Ok(n) => blog!(
                    "command line: \"{}\"; {}",
                    core::str::from_utf8(&cmd_line[..*n]).unwrap_or("(not text)"),
                    match bit3 {
                        Bit3::Off => "no opt-in: no CPLD bit changes",
                        Bit3::At(_) => "opt-in rp.x50v-usb-bit3: CPLD 0x1C bit 3 set at its time",
                        Bit3::Bad =>
                            "rp.x50v-usb-bit3 with a value that isn't 0-300 seconds: nothing set",
                    }
                ),
                Err(e) => blog!("command line: none ({}); no CPLD bit changes", e.says()),
            }
            if let Bit3::At(at) = bit3 {
                let _ = writeln!(log, "X50v opt-in: CPLD 0x1C bit 3 at {} s", at / 1000);
            }
        }
        if bit3 == Bit3::At(0) {
            // Dell's order: the bit, then the controller.
            let r = x50v_bit3(cpld.as_mut());
            blog_bit3(blog.as_mut(), r, &mut log);
            bit3 = Bit3::Off;
        }
        let mut uhc = rt::take_uhc();
        let usb = replug(&mut udc, uhc.as_mut());
        // The controller's interrupt wakes the waiting loop (item 74).
        let mut udc_irq = if usb {
            udc.set_interrupts(true);
            rt::take_irq(rp_hal_pxa27x::soc::irq::USB_CLIENT)
        } else {
            None
        };
        if usb {
            gpio.write(USB_PULLUP, true);
        }
        let _ = writeln!(log, "RetroPane loader at {:#x}", devices::LOADER_BASE);
        let _ = writeln!(log, "USB {}", if usb { "connected" } else { "unavailable" });
        let _ = writeln!(log, "SD DMA {}", dma.verdict);
        let _ = writeln!(log, "waiting for an image: cargo xtask load");

        if !tick_ok {
            let _ = writeln!(log, "timer interrupt lost: staying awake");
        }
        stage_done();

        // The previous run's log (an image this loader started, now back):
        // to the FFUART at once, and over USB once the PC has the port open
        // again (the device reconnected when it came back).
        if let Some(run) = &pending {
            let how = if run.handover {
                "handed over to this loader"
            } else if run.crashed {
                "CRASHED"
            } else if run.returned {
                "returned"
            } else {
                "did NOT return"
            };
            let _ = writeln!(log, "previous run {how}: {} bytes of log", run.log.len());
            // A crash or a hang is kept on the card first, so the report
            // survives whatever happens next (the PC may not be there).
            if !run.handover && (run.crashed || !run.returned) {
                let saved = save_report(&mut *lun, run, &mut fat_scratch[..SCRATCH]);
                let _ = writeln!(
                    log,
                    "report {} on the card",
                    if saved { "saved" } else { "NOT saved" }
                );
                crash::draw(
                    panel,
                    plane.stride,
                    (480, CRASH_H),
                    if run.log.windows(8).any(|w| w == b"RunLimit") {
                        "The program ran past its time limit"
                    } else if run.crashed {
                        "The program crashed"
                    } else {
                        "The program stopped responding"
                    },
                    if saved {
                        "Report on the card: crashlog.txt"
                    } else {
                        "Report sent to the PC"
                    },
                    run.log,
                );
            }
            send_log(&mut |b| uart_bytes(&mut uart, b), run);
        }

        let mut rx = Receiver::new();
        // When the last byte of a frame in progress arrived: a frame that
        // stops arriving is abandoned after FRAME_PATIENCE, so a half-sent
        // frame can't swallow the next one, and the PC hears how far it got.
        let mut last_byte = rt::ticks();
        let mut last = rt::ticks().wrapping_sub(TICK_1S);
        // The CF slot's detect, read every [`CF_DETECT_TICKS`].
        let mut cf_detect_at = rt::ticks();
        // Idling: after QUIET of nothing happening the loop sleeps until the
        // next 1 ms tick instead of spinning (battery and heat), so traffic
        // runs at full speed and a waiting loader is mostly asleep.
        rt::start_tick(1000);
        if LOSE_TICK {
            rt::lose_tick_probe();
        }
        // Only while the ticks arrive (C126): a loop asleep on a tick that
        // never comes is a device that needs hands.
        let mut tick_watch = rp_hal_pxa27x::elapsed::TickWatch::new(rt::tick_count());
        let mut active = rt::ticks();
        let mut msc_seen = 0u32;
        let (mut asleep, mut idle_pct) = (0u32, 0u32);
        // Whole packets go straight from the FIFO into it (both buffers).
        let mut buf = [0u8; 512];
        // What of `buf` a frame's end left unread: the next frame's start,
        // sent in the same transfer (the card log's `name` before an image,
        // 2026-10-20: the image's first bytes were dropped with the rest of
        // the read, and the image never arrived).
        let mut carry = 0..0usize;
        // The USB serial session the receiver belongs to (C75): a program
        // closing the port ends it (a bus reset empties the driver's rings,
        // and a half frame then ends by FRAME_PATIENCE: the emulator's host
        // carries a stream on across its resets); and whether a program had
        // the port open at the last pass (READY at once on an open).
        let mut session = udc.stats().closes;
        let mut was_open = udc.host_open();
        // Naps taken with a drive command under way: must stay 0 (a loader
        // napping mid-transfer once made a 1 MiB read take 17 s). Counted,
        // so the check needn't time the transfer on a busy PC's clock.
        let mut naps_mid_command = 0u32;
        // Naps with a drive command under way that waited on the PC (R52).
        let mut naps_on_host = 0u32;
        let mut watchdog = rt::watchdog();
        let mut msc = Msc::new(msc_buf, MSC_SERIAL, 2);
        // Every command for the CF drive (unit 1), from start-up and anew
        // at each pull: where a reseat's time goes, `cf trace` (R43).
        msc.trace(trace_buf, 1);
        // R22 (the ruling, 2026-10-24): after a run that returned and left
        // a card alone (never took it; its log only written inside its
        // slot), and the card in the slot is still that card (its index
        // holds this run where the run's file is), the PC's cached view of
        // it is still right: its first look is served, not sent away, so
        // Explorer doesn't re-read it cold.
        if let Some(run) = &pending
            && run.returned
            && !run.crashed
            && !run.handover
            && let Some(state) = logged
        {
            for unit in [cardlog::SD, cardlog::CF] {
                let seen = rp_usb_msc::Seen {
                    ranges: state.seen[unit],
                    len: state.seen_len[unit],
                };
                // Why a card is not vouched for, said (R556: a CF card the
                // run left alone went unvouched with no word why).
                let what = if unit == cardlog::SD { "SD" } else { "CF" };
                let why = if state.taken & (1 << unit) != 0 {
                    Some("the run took it")
                } else if state.changed & (1 << unit) != 0 {
                    Some("the run changed it")
                } else if state.files[unit].sectors == 0 {
                    Some("the run's log has no file on it")
                } else {
                    None
                };
                if let Some(why) = why {
                    let _ = writeln!(uart, "{what} card: re-read by the PC ({why})");
                }
                if why.is_none()
                    && {
                        // C82: the PC may hold the run's file or the index
                        // as they were: then it re-reads the card.
                        let fresh = state.seen_before & (1 << unit) == 0;
                        if !fresh {
                            let _ = writeln!(
                                log,
                                "{} card: the PC had read the files the run rewrote: it re-reads the card",
                                if unit == cardlog::SD { "SD" } else { "CF" }
                            );
                        }
                        fresh
                    }
                    && {
                        let same = still_the_runs_card(
                            &mut *lun,
                            &mut *cf,
                            unit,
                            &state,
                            &mut fat_scratch[..SCRATCH],
                        );
                        if !same {
                            let _ = writeln!(
                                uart,
                                "{what} card: re-read by the PC (not the run's card)"
                            );
                        }
                        same
                    }
                {
                    msc.vouch(unit, seen);
                    let _ = writeln!(
                        log,
                        "{what} card: unchanged by the run (the PC keeps its view)"
                    );
                    let _ = writeln!(
                        uart,
                        "{what} card: unchanged by the run (the PC keeps its view)"
                    );
                }
            }
        }
        // The backlight, left as Windows Mobile set it until asked.
        let mut backlight = pwm0.map(Backlight::new);
        // The USB controller's DMA channel (item 74).
        let mut udc_dma = rt::take_dma(dma_map::UDC);
        let mut power = PowerButton::new(&mut gpio);
        udc.set_msc_luns(2);
        // The cards over MTP (ADR-0037): its tables in the RAM pool, which
        // nothing else uses while the loader runs. The drive stays the
        // default until the X51v proves MTP (R53): `drive mtp|auto` offers it.
        let mut mtp_t = devices::take_ram_pool().and_then(mtp::Tables::new);
        let mut drive_mode = mtp::Mode::Msc;
        // Since when the MTP layout has been configured with no session.
        let mut mtp_since = now_ms();
        let mut put_seen = mtp::Seen::new();
        // A card changed under the PC: the drive and MTP both hear of it.
        macro_rules! card_changed {
            ($u:expr) => {{
                let u: usize = $u;
                msc.medium_changed(u);
                if let Some(t) = mtp_t.as_mut() {
                    let present = if u == 0 { lun.present() } else { cf.present() };
                    t.card_changed(u as u8, present);
                }
            }};
        }
        // Layout fallback: if the PC keeps trying (bus resets) but never
        // configures the composite device, offer the serial-only layout it
        // already knows, so no host can lock the loop out; and back again.
        let mut layout_since = rt::ticks();
        let mut layout_resets = udc.stats().resets;
        // A PC that goes silent after the plug-in gets it again (docs/hw/udc.md,
        // "Seen again, 2026-10-18"): the fallback above waits for resets.
        let mut patience = rp_drv_pxa_udc::unplug::Patience::new(now_ms(), layout_resets);
        // The SD guard needs rebuilding (something may have written the card).
        let mut guard_due = false;
        // `reboot wm`: when to reset (after the reply has reached the PC).
        let mut reboot_at: Option<u32> = None;
        // `drive mtp|msc|auto`: when to offer the mode's layout (after the
        // reply has reached the PC, as `reboot wm`).
        let mut relayout_at: Option<u32> = None;
        let _ = writeln!(
            log,
            "SD card: {} (a drive on the PC)",
            if lun.present() { "ready" } else { "none" }
        );
        // Boot time (docs/design-brief.md): entry to the waiting loop, every
        // driver set up that the loop needs now.
        let ready_at = rt::since_start();
        let _ = writeln!(uart, "BENCH boot_loader_ready {ready_at} 1");
        // The next image's soft run limit (`limit`), in milliseconds.
        let mut limit_ms = RUN_LIMIT / TICK_1S * 1000;
        // The next image's name for its card log (`name`): `run` unless
        // the PC says.
        let mut run_name = [0u8; cardlog::NAME_MAX];
        run_name[..3].copy_from_slice(b"run");
        let mut run_name_len = 3;
        // LINK_PATIENCE is for a loader started as an image only (the run
        // log says so: `handover`). The card's own loader starts afresh after
        // every image too, with the watchdog still armed from the run; it
        // keeps feeding it whatever the link does (2026-10-17: the PC never
        // configured USB after an rp-today run, and 90 s later this sent the
        // Axim through a watchdog reset to Dell's factory prompt).
        let watched = watchdog.armed() && last_run.as_ref().is_some_and(|r| r.handover);
        let started = rt::ticks();
        let mut link_proven = false;
        // The OS build on the card (docs/design/os-build.md O2): at the
        // loader's first start after HaRET only (a program that returned
        // here, the OS's own "back to the loader" included, never starts
        // it again), read and checked now, started after a countdown
        // unless Record is held or the PC sends anything (a load or a
        // command: the development path wins).
        let mut card_os: Option<(usize, u32, u32)> = None;
        let mut card_crc: Option<u32> = None;
        let mut card_keys: Option<rp_drv_pxa_keypad::Keypad<Mmio>> = None;
        let mut card_shown = u32::MAX;
        let mut card_stray: Option<u8> = None;
        let mut note = Line::new();
        // From HaRET only: `r0` is 0 from HaRET, a start's token when a
        // loader started this one as an image (`cargo xtask install` runs
        // the new loader from RAM: it started the card's OS, 2026-12-05,
        // once stray bytes no longer stopped the countdown).
        let from_haret = rt::handoff().r0 == 0;
        // R694 (2026-12-11): after the card's OS crashed, it is started
        // again the same way (the crash screen and the countdown first,
        // Record or the PC still stop it), up to CARD_OS_RESTARTS times
        // from one HaRET start.
        let restart = if board.first && from_haret {
            None
        } else if last_run.as_ref().is_some_and(|r| r.crashed && !r.handover) {
            devices::card_os_restart()
        } else {
            None
        };
        if restart.is_none() && last_run.as_ref().is_some_and(|r| r.crashed && !r.handover) {
            let _ = uart.write_str("OS: it crashed, nothing is started again\n");
        }
        if let Some(n) = restart {
            let _ = uart.write_str("OS: it crashed, starting it again\n");
            let _ = writeln!(
                log,
                "RetroPane crashed: starting it again ({n} of {})",
                devices::CARD_OS_RESTARTS
            );
            blog!(
                "card start: RetroPane crashed, starting it again ({n} of {})",
                devices::CARD_OS_RESTARTS
            );
        }
        let found = if (board.first && from_haret) || restart.is_some() {
            card_os_read(
                &mut *lun,
                &mut *cf,
                dest,
                &mut fat_scratch[..SCRATCH],
                &mut note,
            )
        } else {
            None
        };
        // On the screen and the serial line (the emulator's check reads it),
        // and in the start-up log on the cards (R500: the kit's run of
        // 2026-12-05 kept no line of the card start, so its failure could
        // not be read back).
        let _ = log.write_str(note.as_str());
        let _ = uart.write_str(note.as_str());
        blog!("card start: {}", note.as_str().trim_end());
        if let Some((len, crc)) = found {
            card_keys = rt::take_keypad().map(|kp| {
                let mut k = rp_drv_pxa_keypad::Keypad::new(kp);
                k.enable();
                k
            });
            card_os = Some((len, crc, rt::ticks()));
        }
        loop {
            // Keeps `now_ms` counting through the timer's wrap (it must be
            // read at least once per 22 minutes).
            let _ = now_ms();
            // Armed by an earlier run (it can't be disarmed): keep it fed
            // while waiting (a loader tried from RAM: once its link works).
            link_proven |= udc.host_open();
            if watchdog.armed()
                && (!watched || link_proven || rt::ticks().wrapping_sub(started) < LINK_PATIENCE)
            {
                watchdog.feed(RUN_LIMIT);
            }
            let may_sleep = tick_watch.may_sleep(rt::tick_count(), rt::ticks());
            if may_sleep && rt::ticks().wrapping_sub(active) > QUIET {
                // R52: a nap counts against the loader only when the
                // controller holds work for it (a packet waiting, or room
                // for the data it has to send); waiting on a slow PC (an
                // emulated host on a busy machine) is counted apart.
                let mtp_mid = mtp_t.as_ref().is_some_and(|t| t.mtp.busy());
                if mtp_mid
                    || (msc.busy()
                        && (udc.msc_packet_waiting() || (msc.sending() && udc.msc_can_write())))
                {
                    naps_mid_command = naps_mid_command.wrapping_add(1);
                } else if msc.busy() {
                    naps_on_host = naps_on_host.wrapping_add(1);
                }
                let t = rt::ticks();
                // Until the next tick, or at once when the PC sends or takes
                // a USB packet (ADR-0007: the controller's interrupt).
                if udc_irq.is_some() {
                    rt::wait_any_signal();
                } else {
                    rt::wait_tick();
                }
                asleep = asleep.wrapping_add(rt::ticks().wrapping_sub(t));
            }
            let usb_woke = udc_irq.as_mut().is_some_and(rt::IrqLine::take);
            udc.poll();
            if usb_woke && let Some(l) = udc_irq.as_mut() {
                // Served: the line may fire again.
                l.done();
            }
            // R193: the start-up log's USB events, closed when the PC
            // configures the device (before the drive serves anything).
            if let Bit3::At(at) = bit3
                && now_ms().wrapping_sub(blog_track.start) >= at
            {
                bit3 = Bit3::Off;
                if udc.configured() {
                    blog!("CPLD 0x1C bit 3 not set: the PC configured the device without it");
                    let _ = writeln!(log, "X50v opt-in: not needed, the PC configured the device");
                } else {
                    let r = x50v_bit3(cpld.as_mut());
                    blog_bit3(blog.as_mut(), r, &mut log);
                    // A fresh attach for the PC, as Dell's driver starts
                    // the controller after the bit.
                    replug(&mut udc, uhc.as_mut());
                    blog!("plugged in again after bit 3");
                }
            }
            if let Some(b) = blog.as_mut()
                && b.open()
            {
                let levels = gpio.levels();
                let cable = gpio.read(USB_DETECT) != cable_low;
                boot_log_tick(
                    b,
                    &mut blog_track,
                    &mut udc,
                    cable,
                    levels,
                    &mut LogCards(&mut *lun, &mut *cf),
                    msc.busy(),
                );
            }
            if udc.take_msc_reset() {
                msc.reset();
                if let Some(t) = mtp_t.as_mut() {
                    t.bus_reset(&mut udc, udc_dma.as_mut(), &mut *lun, &mut *cf, &mut log);
                }
                // R463: the channel is the drive's and MTP's; each stops
                // its own transfer only from its own poll, and the layout
                // a switch leaves never polls the other. A drive transfer
                // in flight at a switch to MTP stayed armed and MTP was
                // refused every DMA after it (the X51v, 2026-12-02): every
                // bus reset (each switch makes one) stops the channel.
                if let Some(d) = udc_dma.as_mut() {
                    rp_hal_api::DmaEngine::abort(d);
                }
            }
            if patience.due(now_ms(), udc.configured(), udc.stats().resets) {
                replug(&mut udc, uhc.as_mut());
                let _ = writeln!(log, "PC silent: plugged in again");
                blog!("PC silent: plugged in again");
            }
            if udc.configured() {
                layout_since = rt::ticks();
                layout_resets = udc.stats().resets;
            } else if udc.stats().resets != layout_resets
                && rt::ticks().wrapping_sub(layout_since) > LAYOUT_PATIENCE
            {
                let next = drive_mode.after(udc.layout());
                udc.set_layout(next);
                replug(&mut udc, uhc.as_mut());
                layout_since = rt::ticks();
                layout_resets = udc.stats().resets;
                let _ = writeln!(
                    log,
                    "PC didn't configure the device: offering the {} layout",
                    layout_name(next)
                );
                blog!(
                    "PC didn't configure the device: offering the {} layout",
                    layout_name(next)
                );
                let _ = writeln!(uart, "USB layout: {}", layout_tag(next));
            }
            // Rule 4: a PC that configures the MTP layout but opens no
            // session (a Mac binds nothing to it) gets the drive. Windows
            // never waits for it: only Windows reads the OS 2.0 set.
            if udc.layout() != Layout::Mtp
                || !udc.configured()
                || mtp_t.as_ref().is_none_or(|t| t.mtp.session() != 0)
            {
                mtp_since = now_ms();
            } else if drive_mode == mtp::Mode::Auto
                && udc.ms_seen() & rp_drv_pxa_udc::usb::ms::SET20 == 0
                && now_ms().wrapping_sub(mtp_since) > mtp::PATIENCE_MS
            {
                udc.set_layout(Layout::Drive);
                replug(&mut udc, uhc.as_mut());
                mtp_since = now_ms();
                layout_since = rt::ticks();
                layout_resets = udc.stats().resets;
                let _ = writeln!(log, "No MTP session from the PC: offering the drive");
                blog!("No MTP session from the PC: offering the drive");
                let _ = writeln!(uart, "USB layout: composite (no MTP session)");
            }
            if core::mem::take(&mut guard_due) {
                if lun.refresh_guard() {
                    card_changed!(0);
                }
                if cf.refresh_guard() {
                    // Named in `cf`'s events: a guard that changed after
                    // start-up is a "medium changed" the PC meets (GitHub
                    // run 47813576011's first question, 2026-12-07).
                    cf.events.push(b'G');
                    card_changed!(1);
                }
            }
            match mtp_t.as_mut() {
                Some(t) if udc.layout() == Layout::Mtp => {
                    t.poll(&mut udc, udc_dma.as_mut(), &mut *lun, &mut *cf, &mut log);
                }
                _ => msc.poll(
                    &mut Pipe(&mut udc, udc_dma.as_mut()),
                    &mut [&mut *lun, &mut *cf],
                    now_ms(),
                ),
            }
            let mtp_busy = mtp_t.as_ref().is_some_and(|t| t.mtp.busy());
            cf.poll_ready(&mut gpio);
            if cf.drop_if_dead() {
                card_changed!(1);
                let _ = writeln!(log, "CF card stopped answering: let go (re-insert or cf)");
            }
            if relayout_at.is_some_and(|t| now_ms().wrapping_sub(t) < 1 << 31) {
                relayout_at = None;
                let first = drive_mode.first();
                udc.set_layout(first);
                replug(&mut udc, uhc.as_mut());
                mtp_since = now_ms();
                layout_since = rt::ticks();
                layout_resets = udc.stats().resets;
                let _ = writeln!(
                    log,
                    "drive {}: offering the {} layout",
                    drive_mode.name(),
                    layout_name(first)
                );
                let _ = writeln!(uart, "USB layout: {}", layout_tag(first));
            }
            if reboot_at.is_some_and(|t| now_ms().wrapping_sub(t) < 1 << 31) {
                reboot_at = None;
                let _ = writeln!(log, "reboot wm: GPIO99 high");
                board_reset(&mut gpio, cpld.as_mut());
                // Still here: the line did nothing (or isn't the reset).
                let _ = writeln!(log, "reboot wm: no reset after 1 s");
                send(
                    &mut uart,
                    &mut udc,
                    "RPL ERR reboot wm: no reset after 1 s (GPIO99 put back low)\r\n",
                );
            }
            if cf.power_down_if_unused(cpld.as_mut()) {
                let _ = writeln!(log, "CF slot powered off (no card attached)");
            }
            // A session ended (C75): the driver dropped its bytes; its half
            // frame goes too, so the next program's first command is read
            // as a command, never as the rest of the last one's.
            let now_session = udc.stats().closes;
            if now_session != session {
                session = now_session;
                if rx.progress().is_some() || !carry.is_empty() {
                    let _ = writeln!(log, "usb: the port closed on a half command; dropped");
                }
                rx = Receiver::new();
                carry = 0..0;
            }
            // An opened port hears READY at once, not at the next second.
            let open = udc.host_open();
            if open
                && !was_open
                && rx.progress().is_none()
                && pending.is_none()
                && udc.tx_pending() == 0
            {
                udc.write(READY.as_bytes());
            }
            was_open = open;
            if udc.host_open() {
                if let Some(run) = pending.take() {
                    send_log(&mut stream(&mut udc), &run);
                }
            }
            let mut outcome = None;
            let mut heard = false;
            // The first stray byte while the card start counts down, and
            // where it came from: named on the screen, never acted on.
            let mut stray: Option<(&str, u8)> = None;
            while outcome.is_none() {
                let Some(b) = uart.read_byte() else { break };
                heard = true;
                stray.get_or_insert(("the serial line", b));
                outcome = feed_slice(&mut rx, &[b], dest).1;
            }
            if outcome.is_none() {
                if carry.is_empty() {
                    let n = udc.read(&mut buf);
                    heard |= n > 0;
                    if n > 0 {
                        stray.get_or_insert(("USB", buf[0]));
                    }
                    carry = 0..n;
                }
                while outcome.is_none() && !carry.is_empty() {
                    let (u, r) = feed_slice(&mut rx, &buf[carry.clone()], dest);
                    carry.start += u;
                    outcome = r;
                }
            }
            // Only a whole frame's magic (a load or a command) keeps the
            // loader: a stray byte (line noise, a port probe) cannot spell
            // it, so it no longer stops the card start (2026-12-05: the
            // X51v said with no command sent).
            if card_os.is_some() && (rx.started() || outcome.is_some()) {
                card_os = None;
                let _ = writeln!(log, "The PC sent a command: staying in the loader");
                blog!("card start: the PC sent a command, staying in the loader");
                let _ = writeln!(uart, "OS: the PC sent a command, staying in the loader");
            } else if card_os.is_some()
                && card_stray.is_none()
                && let Some((from, b)) = stray
            {
                card_stray = Some(b);
                let _ = writeln!(
                    log,
                    "A stray byte {b:#04x} on {from} during the countdown: ignored"
                );
                blog!("card start: a stray byte {b:#04x} on {from} during the countdown, ignored");
            }
            if let Some((len, crc, t0)) = card_os {
                const COUNT: u32 = 3;
                let gone = rt::ticks().wrapping_sub(t0) / TICK_1S;
                let held = card_keys
                    .as_mut()
                    .is_some_and(|k| k.pressed().contains(rp_drv_pxa_keypad::Button::Record));
                if held {
                    card_os = None;
                    let _ = writeln!(log, "Record held: staying in the loader");
                    blog!("card start: Record held, staying in the loader");
                    let _ = writeln!(uart, "OS: Record held, staying in the loader");
                } else if gone >= COUNT {
                    card_os = None;
                    card_crc = Some(crc);
                    let _ = writeln!(uart, "OS: starting from the card");
                    blog!("card start: starting RetroPane from the card");
                    run_name[..2].copy_from_slice(b"os");
                    run_name_len = 2;
                    outcome = Some(Ok(Frame {
                        kind: Kind::Image,
                        len,
                    }));
                } else if gone != card_shown {
                    card_shown = gone;
                    let _ = writeln!(
                        log,
                        "Starting RetroPane in {} s (hold Record to stay in the loader)",
                        COUNT - gone
                    );
                }
            }
            link_proven |= outcome.is_some();
            if heard {
                last_byte = rt::ticks();
            } else if let Some((got, len)) = rx.progress()
                && rt::ticks().wrapping_sub(last_byte) > FRAME_PATIENCE
            {
                rx = Receiver::new();
                let (csr, bcr, ring) = udc.out_state();
                let s = udc.stats();
                let mut line = Line::new();
                let _ = write!(
                    line,
                    "RPL ERR timeout: {got} of {len} bytes, then nothing for 2 s (usb rx {} B, count mismatches {}, out csr {csr:x} bcr {bcr:x} ring {ring})\r\n",
                    s.rx_bytes, s.count_mismatch
                );
                send(&mut uart, &mut udc, line.as_str());
                let _ = writeln!(log, "{}", line.as_str().trim_ascii_end());
            }
            let msc_now = msc.stats().commands;
            if heard
                || outcome.is_some()
                || msc_now != msc_seen
                || msc.busy()
                || mtp_busy
                || udc.tx_pending() > 0
            {
                active = rt::ticks();
                msc_seen = msc_now;
            }
            // Anything the PC tool asks may change the card (a file, `rm`,
            // a repair, an image's run): the guard is rebuilt after it.
            guard_due |= matches!(outcome, Some(Ok(_)));
            match outcome {
                Some(Ok(Frame {
                    kind: Kind::File, ..
                })) => {
                    let frame = outcome.and_then(Result::ok).unwrap_or(Frame {
                        kind: Kind::File,
                        len: 0,
                    });
                    // A card write can take seconds: keep the watchdog fed.
                    if watchdog.armed() {
                        watchdog.feed(RUN_LIMIT);
                    }
                    let mut reply = Line::new();
                    put_file(
                        &mut *lun,
                        &mut *cf,
                        &mut msc,
                        mtp_busy,
                        &mut put_seen,
                        frame,
                        dest,
                        &mut reply,
                    );
                    if let Some(t) = mtp_t.as_mut() {
                        t.put_done(&put_seen, &mut *lun, &mut *cf, &mut log);
                    }
                    send(&mut uart, &mut udc, reply.as_str());
                    // The screen gets plain words; the PC keeps the details
                    // (2026-12-11).
                    let _ = writeln!(log, "{}", screen_words(reply.as_str()));
                }
                Some(Ok(
                    f @ Frame {
                        kind: Kind::Control,
                        ..
                    },
                )) => {
                    let mut status = Line::new();
                    let reply = match f.command(dest) {
                        Ok(b"drive status") => {
                            let s = msc.stats();
                            let flag = |f: Option<bool>| match f {
                                Some(true) => "set",
                                Some(false) => "clear",
                                None => "-",
                            };
                            let dirty = (flag(lun.dirty_found), flag(lun.dirty_flag()));
                            let _ = write!(
                                status,
                                "RPL OK drive {} cmds {} failed, {} blocks read, {} errors (last at {}+{}), {} card retries, {} block-by-block, {} slow-clock, {} weak ranges{}, read ahead {}, kept alive {}, dirty flag found {} now {}, naps mid-command {}, waiting on the PC {}, idle {}%\r\n",
                                s.commands,
                                s.failed,
                                s.blocks_read,
                                s.io_errors,
                                s.last_error.0,
                                s.last_error.1,
                                lun.card.as_ref().map_or(0, SdCard::read_retries),
                                lun.card.as_ref().map_or(0, SdCard::read_fallbacks),
                                lun.card.as_ref().map_or(0, SdCard::slow_reads),
                                lun.card.as_ref().map_or(0, SdCard::weak_ranges),
                                lun.card.as_ref().map_or(
                                    Note {
                                        what: "",
                                        failure: None,
                                        status: 0,
                                    },
                                    card_note
                                ),
                                s.read_ahead_hits,
                                KEPT_ALIVE.with(|k| *k),
                                dirty.0,
                                dirty.1,
                                naps_mid_command,
                                naps_on_host,
                                idle_pct.min(100),
                            );
                            status.as_str()
                        }
                        Ok(b"udc stats") => {
                            let (csr, bcr, ring) = udc.out_state();
                            let s = udc.stats();
                            let _ = write!(
                                status,
                                "RPL OK udc rx {} tx {} resets {} count mismatches {} (last {:x}) unsettled {} bad CBWs {} drive DMA chunks {} largest transfer {} blocks out csr {csr:x} bcr {bcr:x} ring {ring}\r\n",
                                s.rx_bytes,
                                s.tx_bytes,
                                s.resets,
                                s.count_mismatch,
                                s.last_mismatch,
                                s.unsettled,
                                msc.stats().bad_cbw,
                                msc.stats().dma_chunks,
                                msc.stats().max_blocks
                            );
                            status.as_str()
                        }
                        Ok(c) if c.starts_with(b"backlight") => {
                            backlight_command(backlight.as_mut(), &c[9..], &mut status);
                            status.as_str()
                        }
                        Ok(c) if c == b"ls" || c.starts_with(b"ls ") => {
                            if msc.host_writing(now_ms()) || mtp_busy {
                                "RPL ERR card busy: the PC is writing\r\n"
                            } else {
                                ls_command(
                                    &mut *lun,
                                    &mut *cf,
                                    &c[2..],
                                    &mut stream(&mut udc),
                                    &mut status,
                                );
                                status.as_str()
                            }
                        }
                        Ok(c) if c.starts_with(b"hash ") => {
                            if msc.host_writing(now_ms()) || mtp_busy {
                                "RPL ERR card busy: the PC is writing\r\n"
                            } else {
                                hash_command(
                                    &mut *lun,
                                    &mut *cf,
                                    &c[5..],
                                    &mut fat_scratch[..SCRATCH],
                                    &mut status,
                                );
                                status.as_str()
                            }
                        }
                        Ok(c) if c.starts_with(b"get ") => {
                            if msc.host_writing(now_ms()) || mtp_busy {
                                "RPL ERR card busy: the PC is writing\r\n"
                            } else {
                                get_command(
                                    &mut *lun,
                                    &mut *cf,
                                    &c[4..],
                                    &mut fat_scratch[..SCRATCH],
                                    &mut stream(&mut udc),
                                    &mut status,
                                );
                                status.as_str()
                            }
                        }
                        Ok(b"log") => match &last_run {
                            Some(run) => {
                                send_log_lines(&mut stream(&mut udc), run);
                                "RPL OK log: the last run's log, again\r\n"
                            }
                            None => "RPL ERR log: no image has run since the loader started\r\n",
                        },
                        Ok(b"cpld") => {
                            // The CPLD as read at start-up (diagnostics;
                            // offsets 0x00..0x1E), then the shadow of its
                            // latches now and where it came from (non-zero
                            // registers only: the reply is one line).
                            let _ = status.write_str("RPL OK cpld:");
                            cpld_regs(&mut status, &cpld_found, true);
                            if let (Some(c), Some(src)) = (cpld.as_ref(), cpld_source) {
                                let _ = status.write_str("; shadow from ");
                                let _ = status.write_str(src.name());
                                let _ = status.write_str(":");
                                let shadow = core::array::from_fn(|k| c.shadow(k * 2));
                                cpld_regs(&mut status, &shadow, false);
                            }
                            let _ = status.write_str("\r\n");
                            status.as_str()
                        }
                        Ok(b"room") => {
                            // The most bytes one frame may carry (a put's
                            // name and file, an image): the image area less
                            // the put's work room (audit C104: the PC sizes a
                            // put by what this loader says, not a constant;
                            // a loader without it answers "unknown").
                            let _ =
                                write!(status, "RPL OK room {}\r\n", devices::IMAGE_MAX - SCRATCH);
                            status.as_str()
                        }
                        Ok(b"board") => {
                            // What the board step did at this start (C39's
                            // record or put-back), for the PC: the serial
                            // line isn't wired on the X51v (audit C57).
                            let _ = write!(status, "RPL OK {board}\r\n");
                            status.as_str()
                        }
                        Ok(b"handoff") => {
                            // What this start found and waited for: the
                            // previous owner's DMA (HaRET's hand-off
                            // from Windows Mobile, or an image's return), and
                            // the boot time it cost.
                            handoff_command(ready_at, &stages, &mut status);
                            status.as_str()
                        }
                        Ok(c) if matches!(c, b"drive mtp" | b"drive msc" | b"drive auto") => {
                            let mode = match c {
                                b"drive mtp" => mtp::Mode::Mtp,
                                b"drive auto" => mtp::Mode::Auto,
                                _ => mtp::Mode::Msc,
                            };
                            if mode != mtp::Mode::Msc && mtp_t.is_none() {
                                "RPL ERR drive: MTP unavailable (the RAM pool was taken)\r\n"
                            } else {
                                drive_mode = mode;
                                relayout_at = Some(now_ms().wrapping_add(300));
                                match mode {
                                    mtp::Mode::Mtp => {
                                        "RPL OK drive mtp: the cards as a portable device (MTP) in 0.3 s\r\n"
                                    }
                                    mtp::Mode::Auto => {
                                        "RPL OK drive auto: MTP, the drive if the PC opens no session, in 0.3 s\r\n"
                                    }
                                    mtp::Mode::Msc => {
                                        "RPL OK drive msc: the cards as drives in 0.3 s\r\n"
                                    }
                                }
                            }
                        }
                        Ok(b"drive mtp status") => match mtp_t.as_ref() {
                            Some(t) => {
                                let st = t.mtp.stats();
                                let (used, size) = t.mtp.handles_used();
                                let _ = write!(
                                    status,
                                    "RPL OK mtp mode {} layout {} session {} ops {} failed {} handles {used}/{size} table full {} cancels {} ms descriptors {:#x} no session for {} ms dma {} ({} B) overlapped {} ahead {} refused {} channel {} unconfigured {}\r\n",
                                    drive_mode.name(),
                                    layout_tag(udc.layout()),
                                    t.mtp.session(),
                                    st.ops,
                                    st.failed,
                                    st.table_full,
                                    st.cancels,
                                    udc.ms_seen(),
                                    now_ms().wrapping_sub(mtp_since),
                                    st.dma,
                                    st.dma_bytes,
                                    st.overlapped,
                                    st.ahead,
                                    st.refused,
                                    udc_dma.is_some(),
                                    t.unconfigured,
                                );
                                status.as_str()
                            }
                            None => "RPL ERR drive: MTP unavailable (the RAM pool was taken)\r\n",
                        },
                        Ok(b"reboot wm") => {
                            reboot_at = Some(now_ms().wrapping_add(300));
                            "RPL OK reboot wm: resetting into Windows Mobile in 0.3 s\r\n"
                        }
                        Ok(b"trace") => {
                            trace_command(
                                trace_area.as_deref(),
                                &mut stream(&mut udc),
                                &mut status,
                            );
                            status.as_str()
                        }
                        Ok(b"cf log") => {
                            let _ = status.write_str("RPL OK cf:");
                            cf.events.write(&mut status);
                            let _ = status.write_str("; reads");
                            for &(lba, n, ok, h) in &cf.reads[..cf.reads_len] {
                                let _ = write!(
                                    status,
                                    " {lba}+{n} {} {:02x}{:02x}{:02x}{:02x},",
                                    u8::from(ok),
                                    h[0],
                                    h[1],
                                    h[2],
                                    h[3]
                                );
                            }
                            let _ = status.write_str("\r\n");
                            status.as_str()
                        }
                        Ok(c @ (b"cf" | b"cf soft")) => {
                            let had = matches!(cf.slot, CfSlot::Card(_));
                            cf_command(
                                &mut *cf,
                                &mut gpio,
                                cpld.as_mut(),
                                c == b"cf soft",
                                &mut status,
                            );
                            // Attached now: the PC looks at LUN 1 again. A card
                            // already attached is only reported (a medium
                            // change would make Windows remount the drive).
                            if had != matches!(cf.slot, CfSlot::Card(_)) {
                                card_changed!(1);
                            }
                            status.as_str()
                        }
                        Ok(c) if c.starts_with(b"card layout ") => {
                            if msc.host_writing(now_ms()) || mtp_busy {
                                "RPL ERR card busy: the PC is writing\r\n"
                            } else {
                                card_layout(&mut *lun, &mut *cf, &c[12..], &mut status);
                                status.as_str()
                            }
                        }
                        Ok(c) if c.starts_with(b"format ") => {
                            // The arguments out of the frame buffer: the
                            // command reuses it to hold the files it keeps.
                            let mut args = [0u8; 128];
                            let n = (c.len() - 7).min(args.len());
                            args[..n].copy_from_slice(&c[7..7 + n]);
                            let plan = args[..n].split(|&b| b == b' ').any(|w| w == b"plan");
                            let cf_unit = args[..n].starts_with(b"cf");
                            if (msc.host_writing(now_ms()) || mtp_busy) && !plan {
                                "RPL ERR card busy: the PC is writing\r\n"
                            } else {
                                let scratch = &mut fat_scratch[..SCRATCH];
                                let wrote = format_command(
                                    &mut *lun,
                                    &mut *cf,
                                    &args[..n],
                                    dest,
                                    scratch,
                                    &mut status,
                                );
                                if wrote {
                                    // The PC must re-read the volume, and the
                                    // guard is the new card's.
                                    card_changed!(usize::from(cf_unit));
                                    lun.refresh_guard();
                                    cf.refresh_guard();
                                }
                                status.as_str()
                            }
                        }
                        Ok(c) if c.starts_with(b"rm ") => {
                            if msc.host_writing(now_ms()) || mtp_busy {
                                "RPL ERR card busy: the PC is writing\r\n"
                            } else {
                                let unit = u8::from(c[3..].trim_ascii().starts_with(b"cf:"));
                                let gone = arg_path(&c[3..])
                                    .and_then(|p| mtp::locate(&mut *lun, &mut *cf, p));
                                rm_command(&mut *lun, &mut *cf, &c[3..], &mut status);
                                // The PC must re-read the volume (MTP: the
                                // object is gone, rule 10), and the guard is
                                // rebuilt from what the card now holds.
                                msc.medium_changed(usize::from(unit));
                                if status.as_str().starts_with("RPL OK") {
                                    if unit == 1 {
                                        cf.refresh_guard();
                                    } else {
                                        lun.refresh_guard();
                                    }
                                    if let (Some(t), Some(loc)) = (mtp_t.as_mut(), gone) {
                                        t.removed(unit, loc);
                                    }
                                }
                                status.as_str()
                            }
                        }
                        Ok(c) if c.starts_with(b"name ") => {
                            // The next image's name, for its card log's
                            // file (a path on the cards: checked).
                            let n = c[5..].trim_ascii();
                            if cardlog::name_ok(n) {
                                run_name[..n.len()].copy_from_slice(n);
                                run_name_len = n.len();
                                "RPL OK name\r\n"
                            } else {
                                "RPL ERR name: 1-24 of a-z 0-9 - _\r\n"
                            }
                        }
                        Ok(c) if c.starts_with(b"limit ") => {
                            // The next image's run limit, 1-30 s (tests use a
                            // short one; never longer than the default).
                            match core::str::from_utf8(&c[6..])
                                .ok()
                                .and_then(|t| t.trim_ascii().parse::<u32>().ok())
                                .filter(|n| (1..=30).contains(n))
                            {
                                Some(n) => {
                                    limit_ms = n * 1000;
                                    let _ = write!(status, "RPL OK limit {n} s\r\n");
                                    status.as_str()
                                }
                                None => "RPL ERR limit: 1 to 30 seconds\r\n",
                            }
                        }
                        // The loader's deepest stack so far (the CF card's
                        // timing searches at the attach once overflowed it:
                        // quality audit C83; emu-cf checks the headroom).
                        // The CF drive's commands since the last pull (or
                        // start-up): one RPD line each, `at took op lba
                        // blocks result` in ms; the result `ok` or the
                        // sense key/code.
                        Ok(b"cf trace") => {
                            let mut k = 0;
                            while let Some(t) = msc.traced(k) {
                                let mut l = Line::new();
                                let _ = write!(
                                    l,
                                    "RPD {} {} {:02x} {} {} ",
                                    t.at_ms, t.took_ms, t.op, t.lba, t.blocks
                                );
                                let _ = if t.failed {
                                    write!(l, "{:x}/{:02x}\r\n", t.key, t.asc)
                                } else {
                                    l.write_str("ok\r\n")
                                };
                                usb_bytes(&mut udc, l.as_str().as_bytes());
                                k += 1;
                            }
                            let _ = write!(status, "RPL OK cf trace: {k} commands\r\n");
                            status.as_str()
                        }
                        Ok(b"loader stack") => {
                            let (deep, size) = rt::stack_used();
                            // The guard words (C27): written means overflowed.
                            let guard = if rt::stack_guard_intact() {
                                ""
                            } else {
                                " OVERFLOWED"
                            };
                            let _ = write!(status, "RPL OK stack {deep} of {size}{guard}\r\n");
                            status.as_str()
                        }
                        Ok(b"card check") => {
                            if msc.host_writing(now_ms()) || mtp_busy {
                                "RPL ERR card busy: the PC is writing\r\n"
                            } else {
                                let (scratch, seen) = fat_scratch.split_at_mut(SCRATCH);
                                card_check(&mut *lun, seen, scratch, &mut status);
                                status.as_str()
                            }
                        }
                        Ok(c) if c.starts_with(b"card dma") => {
                            card_dma(&mut *lun, &dma, &c[8..], &mut status);
                            status.as_str()
                        }
                        Ok(c)
                            if rp_drv_pxa_mmc::STOP_TEST_BUILD && c.starts_with(b"card test ") =>
                        {
                            if msc.host_writing(now_ms()) || mtp_busy {
                                "RPL ERR card busy: the PC is writing\r\n"
                            } else {
                                let mut args = [0u8; 40];
                                let n = c.len().saturating_sub(10).min(args.len());
                                args[..n].copy_from_slice(&c[10..10 + n]);
                                card_test(
                                    &mut *lun,
                                    &args[..n],
                                    &mut *fat_scratch,
                                    &mut status,
                                    &mut || {
                                        if watchdog.armed() {
                                            watchdog.feed(RUN_LIMIT);
                                        }
                                    },
                                );
                                if &args[..n] == b"make" {
                                    card_changed!(0);
                                }
                                status.as_str()
                            }
                        }
                        Ok(c) if c.starts_with(b"card peek ") => {
                            card_peek(&mut *lun, &c[10..], &mut status);
                            status.as_str()
                        }
                        Ok(c) if c.starts_with(b"card repair ") => {
                            if watchdog.armed() {
                                watchdog.feed(RUN_LIMIT);
                            }
                            if msc.host_writing(now_ms()) || mtp_busy {
                                "RPL ERR card busy: the PC is writing\r\n"
                            } else {
                                card_repair(&mut *lun, &c[12..], &mut status);
                                card_changed!(0);
                                status.as_str()
                            }
                        }
                        Ok(c) if c.starts_with(b"card scrub ") => {
                            if watchdog.armed() {
                                watchdog.feed(RUN_LIMIT);
                            }
                            if msc.host_writing(now_ms()) || mtp_busy {
                                "RPL ERR card busy: the PC is writing\r\n"
                            } else {
                                card_scrub(&mut *lun, &c[11..], &mut status);
                                card_changed!(0);
                                status.as_str()
                            }
                        }
                        Ok(c) if c.starts_with(b"card scan ") => {
                            if watchdog.armed() {
                                watchdog.feed(RUN_LIMIT);
                            }
                            card_scan(&mut *lun, &c[10..], &mut status, &mut || {
                                if watchdog.armed() {
                                    watchdog.feed(RUN_LIMIT);
                                }
                            });
                            status.as_str()
                        }
                        Ok(b"drive off") | Ok(b"drive on") => {
                            lun.offered = f.command(dest) == Ok(b"drive on");
                            card_changed!(0);
                            if lun.offered && !udc.composite() {
                                // The fallback left the serial-only layout
                                // up (the PC was slow after a reset); a
                                // drive asked for needs the composite one
                                // back. The reply can't arrive (the device
                                // re-enumerates), so the host checks for
                                // the drive instead.
                                udc.set_composite(true);
                                replug(&mut udc, uhc.as_mut());
                                layout_since = rt::ticks();
                                layout_resets = udc.stats().resets;
                                "RPL OK drive offered to the PC (serial + drive layout back)\r\n"
                            } else if lun.offered {
                                "RPL OK drive offered to the PC\r\n"
                            } else {
                                "RPL OK drive off: no medium for the PC\r\n"
                            }
                        }
                        Ok(b"drive rw") | Ok(b"drive ro") => {
                            // Both cards are writable (guarded) by default.
                            lun.writable = f.command(dest) == Ok(b"drive rw");
                            cf.writable = lun.writable;
                            // The PC re-reads the media and their protection.
                            card_changed!(0);
                            card_changed!(1);
                            if lun.writable {
                                "RPL OK drive read-write\r\n"
                            } else {
                                "RPL OK drive read-only\r\n"
                            }
                        }
                        _ => LoadError::BadCommand.reply(),
                    };
                    send(&mut uart, &mut udc, reply);
                    let _ = writeln!(log, "{}", screen_words(reply));
                }
                Some(Ok(Frame { len, .. })) => {
                    // Bring-up check: does the image survive the cache flush
                    // the launch does? Flush, drop the cache, re-read from
                    // memory and compare with the CRC the sender gave.
                    rp_hal_pxa27x::cpu::clean_invalidate_all();
                    // The card's OS: the CRC taken as it was read.
                    let from_card = card_crc.is_some();
                    let intact = rp_loadproto::crc32(&dest[..len])
                        == card_crc.take().unwrap_or_else(|| rx.expected_crc());
                    // A fingerprint of what will run, for the PC to compare.
                    let mut ok = Line::new();
                    let digest = rp_crypto::hex(&rp_crypto::Sha256::digest(&dest[..len]));
                    let _ = ok.write_str("RPL OK sha256 ");
                    let _ = ok.write_str(core::str::from_utf8(&digest).unwrap_or(""));
                    let _ = ok.write_str("\r\n");
                    send(&mut uart, &mut udc, ok.as_str());
                    let _ = writeln!(log, "image OK, {len} bytes: starting");
                    // Let the reply leave over USB before disconnecting: on
                    // the device, 50 ms was not enough for the PC's program to
                    // read it before the port went away.
                    let t = rt::ticks();
                    while rt::ticks().wrapping_sub(t) < TICK_1S / 2 {
                        udc.poll();
                    }
                    gpio.write(USB_PULLUP, false);
                    udc.disable();
                    // A new loader never returns: it takes over (and must not
                    // report this run as a hang); it keeps no card log.
                    let handover =
                        dest.get(4..12) == Some(&rp_hal_pxa27x::handoff::LOADER_SIGNATURE[..]);
                    // The card log's files, reserved with the PC away (its
                    // views of the cards are re-read when it comes back).
                    let mut card_note = Line::new();
                    if let Some(b) = blog.as_mut() {
                        let mut c = LogCards(&mut *lun, &mut *cf);
                        b.close("a run starts", &mut |u, lba, s| {
                            cardsink::LoaderCards::write(&mut c, u, lba, s)
                        });
                    }
                    if handover {
                        cardsink::end();
                    } else {
                        card_log_begin(
                            &mut *lun,
                            &mut *cf,
                            &run_name[..run_name_len],
                            &mut fat_scratch[..SCRATCH],
                            &mut card_note,
                            [msc.seen(cardlog::SD), msc.seen(cardlog::CF)],
                        );
                    }
                    // This start's token: in the run log and in the
                    // image's r0, so only this start hands back (C77).
                    let token = handback::token(rt::ticks());
                    devices::log_start(token);
                    // Remembered across the run: a crash of the card's OS
                    // starts it again (R694).
                    devices::set_card_os_run(from_card && !handover);
                    if handover {
                        devices::log_mark_handover();
                    }
                    if let Some(area) = trace_area.as_deref_mut() {
                        let _ = rp_kernel_trace::Persistent::start(area);
                    }
                    // The verdict goes at the top of the image's run log, so
                    // it reaches the PC whatever the image then does.
                    devices::log_append(if intact {
                        b"[loader: image intact after the cache flush]\n"
                    } else {
                        b"[loader: image CHANGED after the cache flush]\n"
                    });
                    devices::log_append(card_note.as_str().as_bytes());
                    cardsink::sync_with(&mut LogCards(&mut *lun, &mut *cf));
                    // A run limit: an image that hangs (never returns, never
                    // feeds the watchdog) resets the device, and the loader
                    // comes back (started again by Windows Mobile's StartUp
                    // folder on the device; the emulator restarts it).
                    //
                    // Two layers (overnight item 55): the soft limit first, an
                    // interrupt that makes the image fault back here with a
                    // crash report and no reset; the hardware watchdog 30 s
                    // later, only for an image that hangs with interrupts
                    // off (its reset lands the X51v on Dell's factory prompt).
                    watchdog.feed(limit_ms / 1000 * TICK_1S + RUN_LIMIT);
                    // Nothing of the loader's may fire under the image.
                    rt::stop_tick();
                    rt::irq_disable();
                    rt::arm_run_limit(limit_ms);
                    handoff::launch_with(IMAGE_BASE as u32, token);
                }
                Some(Err(e)) => {
                    send(&mut uart, &mut udc, e.reply());
                    let _ = writeln!(log, "refused: {}", what(e));
                }
                None => {}
            }
            if power.pressed(&mut gpio)
                && let Some(bl) = backlight.as_mut()
            {
                let on = power.toggle(bl);
                let _ = writeln!(
                    uart,
                    "power button: screen {}",
                    if on { "on" } else { "off" }
                );
            }
            let detect_due = rt::ticks().wrapping_sub(cf_detect_at) >= CF_DETECT_TICKS;
            if detect_due {
                cf_detect_at = rt::ticks();
            }
            if detect_due && cf.poll_detect(&mut gpio, cpld.as_mut()) {
                if !cf.inserted {
                    msc.trace_restart();
                }
                // A card that goes in (or was in at start-up) is attached
                // at once, as the SD card is, so it shows up next to it.
                if cf.inserted {
                    cf_attach(&mut *cf, &mut gpio, cpld.as_mut(), false);
                    cf_attached(&mut *cf, &mut fat_scratch[..SCRATCH]);
                }
                card_changed!(1);
                let _ = writeln!(
                    log,
                    "CF card {}",
                    match (&cf.slot, cf.inserted) {
                        (_, false) => "out",
                        (CfSlot::Card(_), true) => "in: attached",
                        (CfSlot::Idle(_, _, _, why), true) => why,
                        _ => "in: socket unavailable",
                    }
                );
            }
            // The attached card's own timing, measured at the next
            // once-a-second pass with no drive command in progress.
            if rt::ticks().wrapping_sub(last) >= TICK_1S
                && !msc.busy()
                && core::mem::take(&mut cf.tune_pending)
            {
                cf_tune(&mut *cf);
                if let Some(t) = cf.tuned {
                    let _ = writeln!(log, "CF card timing: {}", TunedText(t));
                }
                if cf_write_tune(&mut *cf, &mut fat_scratch[..SCRATCH]) {
                    // Its files changed (the write timing found and kept):
                    // the PC re-reads the card.
                    card_changed!(1);
                }
                if let Some(w) = cf.wtuned {
                    let _ = writeln!(log, "CF card writes: {}", WriteText(w));
                }
            }
            // A card that is in but not attached (failed, or dropped as
            // dead) is taken again, a few times per insertion, spaced out.
            if rt::ticks().wrapping_sub(last) >= TICK_1S
                && cf.inserted
                && matches!(cf.slot, CfSlot::Idle(..))
                && usize::from(cf.retries) < CF_RETRY_SECS.len()
                && rt::ticks().wrapping_sub(cf.retry_at) < u32::MAX / 2
            {
                cf.retry_at =
                    rt::ticks().wrapping_add(CF_RETRY_SECS[usize::from(cf.retries)] * TICK_1S);
                cf.retries += 1;
                cf_attach(&mut *cf, &mut gpio, cpld.as_mut(), false);
                cf_attached(&mut *cf, &mut fat_scratch[..SCRATCH]);
                card_changed!(1);
                let _ = writeln!(
                    log,
                    "CF card retried: {}",
                    match &cf.slot {
                        CfSlot::Card(_) => "attached",
                        CfSlot::Idle(_, _, _, why) => why,
                        _ => "socket unavailable",
                    }
                );
            }
            if rt::ticks().wrapping_sub(last) >= TICK_1S && lun.poll_slot(&mut gpio) {
                card_changed!(0);
                let _ = writeln!(
                    log,
                    "SD card {}{}",
                    if lun.inserted { "in" } else { "out" },
                    if lun.locked { ", locked" } else { "" }
                );
            }
            if rt::ticks().wrapping_sub(last) >= TICK_1S {
                // The share of the last second spent asleep.
                idle_pct = asleep / (rt::ticks().wrapping_sub(last).max(1) / 100).max(1);
                asleep = 0;
                last = rt::ticks();
                if rx.progress().is_none() {
                    // Over USB only once the previous run's log has gone,
                    // so the PC can tell "back with a log" from "restarted
                    // without one" (a hang whose log the reset wiped).
                    let _ = uart.write_str(READY);
                    // At most one READY waits in the USB ring: while no
                    // program on the PC reads the port nothing drains, and
                    // a ring full of stale READYs would cut the reply to the
                    // next frame short (seen on the device after an hour
                    // idle: 36 old lines, one torn, and the reply lost).
                    if pending.is_none() && udc.tx_pending() == 0 {
                        udc.write(READY.as_bytes());
                    }
                }
                let s = udc.stats();
                let mut st = Console::new(
                    &mut *top,
                    plane.stride,
                    (0, 0),
                    (480, STATUS_H),
                    2,
                    (0x0000, 0x07FF),
                );
                let _ = writeln!(st, "RetroPane 26 loader");
                let _ = writeln!(
                    st,
                    "cable {} configured {} open {}",
                    u8::from(gpio.read(USB_DETECT) != cable_low),
                    yes(udc.configured()),
                    yes(udc.host_open())
                );
                let _ = writeln!(st, "usb resets {} setups {}", s.resets, s.setups);
                match rx.progress() {
                    Some((got, len)) => {
                        let _ = writeln!(st, "receiving {got}/{len}");
                    }
                    None => {
                        let _ = writeln!(st, "idle");
                    }
                }
            }
        }
    }

    /// A line to the host on both transports; over USB it goes whole, the
    /// ring draining as the PC reads (never cut short to fit).
    /// Presents the device to the PC afresh (at start, and when the layout
    /// changes): the pull-up is hard-wired, so the controller off and on is
    /// invisible to the PC, which would keep the old device. With the host
    /// controller the PC sees an unplug first (docs/hw/udc.md T4). Whether
    /// the controller came up.
    #[inline(never)]
    /// A layout as the screen names it.
    fn layout_name(l: Layout) -> &'static str {
        match l {
            Layout::Mtp | Layout::Cards => "serial + MTP",
            Layout::Drive => "serial + drive",
            Layout::Serial => "serial-only",
        }
    }

    /// A layout as the serial line names it (`USB layout: ...`).
    fn layout_tag(l: Layout) -> &'static str {
        match l {
            Layout::Mtp | Layout::Cards => "mtp",
            Layout::Drive => "composite",
            Layout::Serial => "serial-only",
        }
    }

    fn replug(udc: &mut Udc<Mmio>, uhc: Option<&mut Mmio>) -> bool {
        match uhc {
            Some(uhc) => {
                udc.unplug(uhc, &mut rt::delay_us);
            }
            None => udc.disable(),
        }
        udc.enable().is_ok()
    }

    fn send(uart: &mut PxaUart<rp_hal_pxa27x::Mmio>, udc: &mut Udc<rp_hal_pxa27x::Mmio>, s: &str) {
        let _ = uart.write_str(s);
        usb_bytes(udc, s.as_bytes());
    }

    // The card log keeps the drive's record of what the PC saw (C82).
    const _: () = assert!(cardlog::SEEN_RANGES == rp_usb_msc::seen::RANGES);

    /// The run log, framed for `cargo xtask load`; a run that didn't return
    /// (a hang the watchdog reset) says so before the end marker. The run's
    /// card log (`rp_hal_x51v::cardlog`): on each card that's in, one of
    /// the [`cardlog::SLOTS`] files `rplog/log-SS.txt`, made once and
    /// reused (the one holding the oldest run, by `rplog/index.txt`),
    /// zeroed and its index line written in place: no file is made or
    /// removed run to run, so the PC's cached view of the card stays right
    /// (reminder R22, the ruling 2026-10-24). The run's number is the
    /// image's next on either card (old `<name>-NNNN.txt` files count), the
    /// same on both. A card whose slots or index had to be made is marked
    /// changed in the state, for the PC to re-read it. Leaves the state for
    /// the program; `note` gets the line for the top of the run log. Run
    /// with the PC away (the USB disconnected).
    #[inline(never)]
    fn card_log_begin(
        lun: &mut Lun,
        cf: &mut CfLun,
        name: &[u8],
        scratch: &mut [u8],
        note: &mut Line,
        seen: [rp_usb_msc::Seen; 2],
    ) {
        cardsink::end();
        let (number, files, sd_id, cf_sectors, changed, indexes) =
            card_log_reserve(lun, cf, name, scratch);
        let mut state = cardlog::State::new(number, files, sd_id, cf_sectors);
        state.changed = changed;
        // C82: what the PC had seen, kept for the next look; and whether it
        // had seen what this run rewrites (its slot, the index).
        for unit in [cardlog::SD, cardlog::CF] {
            let s = &seen[unit];
            state.seen[unit] = s.ranges;
            state.seen_len[unit] = s.len;
            let (f, ix) = (files[unit], indexes[unit]);
            if s.overlaps(f.lba, f.sectors) || s.overlaps(ix.lba, ix.sectors) {
                state.seen_before |= 1 << unit;
            }
        }
        if !state.valid() {
            let _ = note.write_str("[loader: no card log: no card took the file]\n");
            return;
        }
        cardsink::begin(state);
        let _ = write!(note, "[loader: card log ");
        let _ = note.write_str(core::str::from_utf8(name).unwrap_or("run"));
        let _ = write!(
            note,
            "-{number:04} in rplog/ on the {}]\n",
            match (files[0].sectors > 0, files[1].sectors > 0) {
                (true, true) => "SD and CF cards",
                (true, false) => "SD card (no CF card)",
                _ => "CF card (none on SD)",
            }
        );
    }

    /// A run slot for `name` on each card that's in (the slot zeroed, its
    /// index line written in place; see [`card_log_begin`]): the run's
    /// number, each unit's file (no sectors: none), the SD card's identity,
    /// the CF card's size, the units whose slots or index had to be made.
    /// Also the loader's own start-up log's (R193, `bootlog::NAME`).
    #[inline(never)]
    fn card_log_reserve(
        lun: &mut Lun,
        cf: &mut CfLun,
        name: &[u8],
        scratch: &mut [u8],
    ) -> (
        u32,
        [cardlog::File; 2],
        cardlog::SdCard,
        u32,
        u32,
        [cardlog::File; 2],
    ) {
        let (zeros, rest) = scratch.split_at_mut(16 * 1024);
        zeros.fill(0);
        let (indexes, work) = rest.split_at_mut(2 * cardlog::INDEX_BYTES);
        let (index_sd, index_cf) = indexes.split_at_mut(cardlog::INDEX_BYTES);
        let mut highest = 0u32;
        let mut order = 0u32;
        let mut changed = 0u32;
        // Per unit: (slot, its file, the index's file), set up on the card.
        let mut plan: [Option<(usize, cardlog::File, cardlog::File)>; 2] = [None; 2];
        let set_up = |vol: &mut AnyVolume<Fed<'_>>,
                      index: &mut [u8],
                      work: &mut [u8]|
         -> Option<(usize, cardlog::File, cardlog::File, bool, u32, u32)> {
            // Old-style files of this image still count for its numbers.
            let mut old = 0u32;
            let _ = vol.list(cardlog::FOLDER, &mut |file, dir, _| {
                if let Some(n) = cardlog::number_of(name, file).filter(|_| !dir) {
                    old = old.max(n);
                }
            });
            let mut made = false;
            let mut path = [0u8; 32];
            let ix = match vol.extent(cardlog::INDEX) {
                Ok(r) if r.sectors as usize * 512 >= cardlog::INDEX_BYTES => r,
                _ => {
                    made = true;
                    // The slots with it, all at once: one change, ever.
                    for slot in 0..cardlog::SLOTS {
                        let n = cardlog::slot_path(slot, &mut path);
                        let p = core::str::from_utf8(&path[..n]).ok()?;
                        if vol.extent(p).is_err() {
                            vol.reserve(p, cardlog::FILE_BYTES, work).ok()?;
                        }
                    }
                    vol.reserve(cardlog::INDEX, cardlog::INDEX_BYTES, work)
                        .ok()?
                }
            };
            index.fill(0);
            let mut at = 0;
            vol.read_back(cardlog::INDEX, work, &mut |c| {
                let k = c.len().min(index.len().saturating_sub(at));
                index[at..at + k].copy_from_slice(&c[..k]);
                at += k;
            })
            .ok()?;
            let (slot, newest, high) = cardlog::choose(index, name);
            let n = cardlog::slot_path(slot, &mut path);
            let p = core::str::from_utf8(&path[..n]).ok()?;
            // The size this card's slots should have: a whole session's on a
            // roomy card, else the old 256 KiB. A slot that already has it
            // is used as it is (R556: a small card's 256 KiB slot counted
            // as too small for 4 MiB and was "made" every run, so the card
            // was never vouched for and the PC re-read it cold each time).
            let roomy = vol.bytes() >= cardlog::GROW_CARD_BYTES;
            let want = if roomy {
                cardlog::RUN_BYTES
            } else {
                cardlog::FILE_BYTES
            };
            let file = match vol.extent(p) {
                Ok(r) if r.sectors as usize * 512 >= want => r,
                // A slot from before whole sessions (256 KiB), or gone:
                // made a whole session's size where the card has a free
                // run that long, else the size it had (2026-12-05).
                old => {
                    let r = match roomy.then(|| vol.reserve(p, cardlog::RUN_BYTES, work)) {
                        Some(Ok(r)) => r,
                        _ => match old {
                            Ok(r) if r.sectors as usize * 512 >= cardlog::FILE_BYTES => {
                                vol.reserve(p, r.sectors as usize * 512, work).ok()?
                            }
                            _ => vol.reserve(p, cardlog::FILE_BYTES, work).ok()?,
                        },
                    };
                    // Changed only if the slot moved or grew (a roomy card
                    // with no free 4 MiB run keeps its slot as it was).
                    made |= old
                        .as_ref()
                        .map_or(true, |o| o.lba != r.lba || o.sectors != r.sectors);
                    r
                }
            };
            Some((
                slot,
                cardlog::File {
                    lba: file.lba,
                    sectors: file.sectors,
                },
                cardlog::File {
                    lba: ix.lba,
                    sectors: ix.sectors,
                },
                made,
                newest,
                high.max(old),
            ))
        };
        let sd_ok = !lun.locked;
        let mut sd_id = cardlog::SdCard::default();
        if let Some(sd) = lun.card.as_mut().filter(|_| sd_ok) {
            let id = sd.identity();
            sd_id = cardlog::SdCard {
                rca: u32::from(id.rca),
                flags: u32::from(id.high_capacity) | u32::from(id.wide) << 1,
                blocks: id.blocks,
            };
            if let Ok(mut vol) = mount_any(sd)
                && let Some((slot, file, ix, made, newest, high)) =
                    set_up(&mut vol, index_sd, &mut *work)
            {
                plan[cardlog::SD] = Some((slot, file, ix));
                changed |= u32::from(made) << cardlog::SD;
                order = order.max(newest);
                highest = highest.max(high);
            }
        }
        if let Ok(mut vol) = mount_cf(cf)
            && let Some((slot, file, ix, made, newest, high)) =
                set_up(&mut vol, index_cf, &mut *work)
        {
            plan[cardlog::CF] = Some((slot, file, ix));
            changed |= u32::from(made) << cardlog::CF;
            order = order.max(newest);
            highest = highest.max(high);
        }
        let number = highest + 1;
        let entry = cardlog::Entry {
            order: order + 1,
            number,
            name,
        };
        // Each card: the slot zeroed (`join` reads a zero as "not this
        // card's"), then its index line, in place.
        let mut files = [cardlog::File::default(); 2];
        let mut indexes = [cardlog::File::default(); 2];
        let mut cards = LogCards(lun, cf);
        for (unit, index) in [(cardlog::SD, &mut *index_sd), (cardlog::CF, &mut *index_cf)] {
            let Some((slot, file, ix)) = plan[unit] else {
                continue;
            };
            indexes[unit] = ix;
            let mut ok = true;
            let mut at = 0;
            while ok && at < file.sectors {
                let n = (file.sectors - at).min((zeros.len() / 512) as u32);
                // Read back into the zeros themselves (R1344): the log is no
                // file `put` checks, and a card can lose part of a write.
                let part = &mut zeros[..n as usize * 512];
                ok = cards.write_many(unit, file.lba + at, part);
                // (a pattern first: a read that brings nothing must show)
                part.fill(0xA5);
                ok = ok
                    && cards.read_many(unit, file.lba + at, part)
                    && part.iter().all(|&b| b == 0);
                at += n;
            }
            if !ok {
                zeros.fill(0);
            }
            cardlog::set_index_entry(index, slot, entry);
            let n = cardlog::INDEX_BYTES.div_ceil(512).min(ix.sectors as usize);
            ok = ok
                && cards.write_many(unit, ix.lba, &index[..n * 512])
                && index[..n * 512].chunks(512).enumerate().all(|(i, want)| {
                    let mut got = [0u8; 512];
                    cards.read(unit, ix.lba + i as u32, &mut got) && got[..] == *want
                });
            if ok {
                files[unit] = file;
            }
        }
        let cf_sectors = match &cards.1.slot {
            CfSlot::Card(c) => c.sectors(),
            _ => 0,
        };
        (number, files, sd_id, cf_sectors, changed, indexes)
    }

    /// The board as the loader found it, for the start-up log (R193).
    struct Found {
        /// `diag`'s whitelist, in its order, read at step 2.
        regs: [u32; diag::COUNT],
        /// `UDCCR`, `UP2OCR`, `UP3OCR` before the loader's first write to
        /// the controller.
        usb: [u32; 3],
        /// The CPLD's registers read on the bus before its first write
        /// (its latches may not read back).
        cpld_bus: [u16; 16],
        /// The shared shadow table (`0xA8001320`) before `adopt`.
        cpld_table: Option<[u32; handover::WORDS]>,
        /// Where the shadow came from.
        cpld_source: Option<handover::Source>,
        /// `0x1C` as the loader keeps it (its shadow, after `board_step`).
        cpld1c_kept: Option<u16>,
        /// `0x1C` in the board record (quality audit C39).
        record1c: Option<u16>,
    }

    impl Found {
        /// A whitelisted register's value, by its manual name (0 if none).
        fn reg(&self, name: &str) -> u32 {
            diag::GROUPS
                .iter()
                .flat_map(|(_, regs)| regs.iter())
                .position(|r| r.name == name)
                .map_or(0, |i| self.regs[i])
        }
    }

    /// `[  12.345] `: the loader's uptime, for the start-up log's lines.
    fn stamp(l: &mut bootlog::Text<200>) {
        let ms = now_ms();
        let _ = write!(l, "[{:>4}.{:03}] ", ms / 1000, ms % 1000);
    }

    /// One start-up log line: the time, then `f`'s text.
    fn blog_line(b: &mut BootLog<'_>, f: impl FnOnce(&mut bootlog::Text<200>)) {
        let mut l = bootlog::Text::<200>::new();
        stamp(&mut l);
        f(&mut l);
        let _ = l.write_str("\n");
        b.push(l.bytes());
    }

    /// The start-up log (R193): a run slot named `loader` on each card
    /// that's in (as a run's, before the PC is shown the device), the
    /// board as found in it, written at once (the PC is away). `None`
    /// with no card to take it; the screen says which.
    #[inline(never)]
    fn boot_log_begin(
        lun: &mut Lun,
        cf: &mut CfLun,
        scratch: &mut [u8],
        buf: &'static mut [u8],
        f: &Found,
        screen: &mut Console<'_>,
    ) -> Option<BootLog<'static>> {
        let (number, files, _, _, _, _) = card_log_reserve(lun, cf, bootlog::NAME, scratch);
        if files.iter().all(|f| f.sectors == 0) {
            let _ = writeln!(screen, "start-up log: no card took it");
            return None;
        }
        let mut log = BootLog::new(files, buf)?;
        let b = &mut log;
        let on = match (files[0].sectors > 0, files[1].sectors > 0) {
            (true, true) => "SD and CF cards",
            (true, false) => "SD card",
            _ => "CF card",
        };
        let _ = writeln!(screen, "start-up log: loader-{number:04} on the {on}");
        blog_line(b, |l| {
            let _ = write!(
                l,
                "RetroPane loader start-up log (R193), loader-{number:04} on the {on}: the board as found at the first start after HaRET, then each USB event; [seconds since start]"
            );
        });
        // Every whitelisted register, a group a line (seven a line).
        let mut base = 0;
        for (group, regs) in diag::GROUPS {
            for (part, chunk) in regs.chunks(7).enumerate() {
                blog_line(b, |l| {
                    let _ = write!(l, "{group}{}:", if part > 0 { " (more)" } else { "" });
                    for (i, r) in chunk.iter().enumerate() {
                        let _ = write!(l, " {} {:08X}", r.name, f.regs[base + part * 7 + i]);
                    }
                });
            }
            base += regs.len();
        }
        let cken = f.reg("CKEN");
        blog_line(b, |l| {
            let _ = write!(
                l,
                "CKEN {cken:08X}: USB client clock (bit 11) {}, USB host clock (bit 10) {} (as found, before the loader turned the client's on)",
                if cken & 1 << 11 != 0 { "on" } else { "OFF" },
                if cken & 1 << 10 != 0 { "on" } else { "off" }
            );
        });
        blog_line(b, |l| {
            let _ = write!(l, "PSSR {:08X}", f.reg("PSSR"));
        });
        blog_line(b, |l| {
            let _ = write!(l, "UDCCR {:08X} UP2OCR {:08X} (", f.usb[0], f.usb[1]);
            let _ = bootlog::up2ocr(l, f.usb[1]);
            let _ = write!(l, ") UP3OCR {:08X}", f.usb[2]);
        });
        let level = ["GPLR0", "GPLR1", "GPLR2", "GPLR3"].map(|n| f.reg(n));
        let dir = ["GPDR0", "GPDR1", "GPDR2", "GPDR3"].map(|n| f.reg(n));
        let gafr = [
            "GAFR0L", "GAFR0U", "GAFR1L", "GAFR1U", "GAFR2L", "GAFR2U", "GAFR3L", "GAFR3U",
        ]
        .map(|n| f.reg(n));
        // GPIO14: the X51v's cable-detect guess; GPIO2: the old pull-up
        // guess (docs/hw/udc.md); the full words are in the lines above.
        for (pin, what) in [(USB_DETECT, "cable-detect guess"), (2, "old pull-up guess")] {
            blog_line(b, |l| {
                let _ = bootlog::pin_line(l, &level, &dir, &gafr, u32::from(pin));
                let _ = write!(l, " ({what})");
            });
        }
        blog_line(b, |l| match f.cpld_table {
            Some(t) => {
                let _ = l.write_str("CPLD table at 0xA8001320 (0xAC001320 in WM):");
                for w in t {
                    let _ = write!(l, " {w:08X}");
                }
                let _ = write!(
                    l,
                    "; taken as {}",
                    f.cpld_source.map_or("nothing", handover::Source::name)
                );
            }
            None => {
                let _ = l.write_str("CPLD: not reachable (no table read)");
            }
        });
        blog_line(b, |l| {
            let _ = l.write_str("CPLD on the bus (may not read back):");
            for (k, v) in f.cpld_bus.iter().enumerate() {
                let _ = write!(l, " {:02X}={v:04X}", k * 2);
            }
        });
        let slot1c = handover::WM_SLOT_REGS
            .iter()
            .position(|&r| r == 0x1C)
            .and_then(|i| f.cpld_table.map(|t| t[i] as u16));
        let bus1c = f.cpld_bus[0x1C / 2];
        blog_line(b, |l| {
            let _ = write!(
                l,
                "CPLD 0x1C (bit 3: the X50v lead): bus {bus1c:04X} (bit 3 {})",
                bootlog::bit3(bus1c)
            );
            for (what, v) in [
                ("WM slot", slot1c),
                ("kept", f.cpld1c_kept),
                ("record", f.record1c),
            ] {
                let _ = match v {
                    Some(v) => write!(l, ", {what} {v:04X} (bit 3 {})", bootlog::bit3(v)),
                    None => write!(l, ", {what} none"),
                };
            }
            let _ = l.write_str("; the loader changes no bit for this log (reads only)");
        });
        let (sd_in, cf_in) = (lun.present(), cf.present());
        blog_line(b, |l| {
            let _ = write!(
                l,
                "cards: SD {}, CF {}",
                if sd_in { "in" } else { "none" },
                if cf_in { "in" } else { "none" }
            );
        });
        let mut c = LogCards(lun, cf);
        b.flush(&mut |u, lba, s| cardsink::LoaderCards::write(&mut c, u, lba, s));
        Some(log)
    }

    /// What the start-up log last said about USB, and when.
    struct BootTrack {
        start: u32,
        seen: Option<(u32, u32, bool, bool, bool, &'static str)>,
        line_at: u32,
        change_at: u32,
        beat_at: u32,
        /// The GPIO levels' changes (the X50v's cable pin, R193).
        pins: bootlog::Pins,
    }

    impl BootTrack {
        fn new(now: u32, levels: [u32; 4]) -> Self {
            Self {
                start: now,
                seen: None,
                line_at: now,
                change_at: now,
                beat_at: now,
                pins: bootlog::Pins::new(levels),
            }
        }
    }

    /// R193's opt-in: CPLD `0x1C` bit 3 on through the shadow (Windows
    /// Mobile's table slot follows), and in the board record so a return
    /// from an image keeps it (C39's put-back would clear it). The register
    /// before and after (as the shadow holds it); `None` with no CPLD.
    #[inline(never)]
    fn x50v_bit3(cpld: Option<&mut BoardCpld>) -> Option<(u16, u16)> {
        let c = cpld?;
        let before = c.shadow(0x1C);
        c.set(0x1C, 0x0008);
        if let Some(mut r) = devices::board_record() {
            r.cpld1c |= 0x0008;
            devices::set_board_record(&r);
        }
        Some((before, c.shadow(0x1C)))
    }

    /// The opt-in's line, in the start-up log and on screen.
    fn blog_bit3(
        b: Option<&mut BootLog<'_>>,
        r: Option<(u16, u16)>,
        log: &mut impl core::fmt::Write,
    ) {
        let rec = devices::board_record().map(|r| r.cpld1c);
        if let Some(b) = b {
            blog_line(b, |l| {
                let _ = match (r, rec) {
                    (Some((was, now)), Some(rec)) => write!(
                        l,
                        "CPLD 0x1C bit 3 on (R193): {was:04X} -> {now:04X} (WM slot the same), record {rec:04X}"
                    ),
                    (Some((was, now)), None) => write!(
                        l,
                        "CPLD 0x1C bit 3 on (R193): {was:04X} -> {now:04X} (WM slot the same), no record"
                    ),
                    (None, _) => write!(l, "CPLD 0x1C bit 3 not set: no CPLD"),
                };
            });
        }
        let _ = match r {
            Some((was, now)) => writeln!(log, "X50v opt-in: CPLD 0x1C {was:04X} -> {now:04X}"),
            None => writeln!(log, "X50v opt-in: no CPLD, bit 3 not set"),
        };
    }

    /// The start-up log's turn in the loop: a line when USB's state changed
    /// (bursts closer than `EVENT_MS` share one), a heartbeat with the port
    /// registers every `HEARTBEAT_MS`, the queue onto the cards when USB has
    /// been quiet (`QUIET_MS`) or it's half full; closed when the PC
    /// configures the device or after `LIFE_MS`.
    #[inline(never)]
    fn boot_log_tick(
        b: &mut BootLog<'_>,
        t: &mut BootTrack,
        udc: &mut Udc<Mmio>,
        cable: bool,
        levels: [u32; 4],
        cards: &mut LogCards<'_>,
        busy: bool,
    ) {
        let now = now_ms();
        let pins = t.pins.look(levels);
        if !pins.none() {
            blog_line(b, |l| {
                let _ = bootlog::pins_line(l, &pins, &levels);
            });
            t.change_at = now;
        }
        let s = udc.stats();
        let configured = udc.configured();
        let cur = (
            s.resets,
            s.setups,
            configured,
            udc.host_open(),
            cable,
            layout_name(udc.layout()),
        );
        if t.seen != Some(cur)
            && (configured || t.seen.is_none() || now.wrapping_sub(t.line_at) >= bootlog::EVENT_MS)
        {
            blog_line(b, |l| {
                let _ = write!(
                    l,
                    "usb: resets {} setups {} configured {} open {} cable {} layout {}; last request {:04X}, stalls {}, ep0 in {}",
                    cur.0,
                    cur.1,
                    yes(cur.2),
                    yes(cur.3),
                    u8::from(cur.4),
                    cur.5,
                    s.last_request,
                    s.stalls,
                    s.ep0_in
                );
            });
            t.seen = Some(cur);
            t.line_at = now;
            t.change_at = now;
        }
        if now.wrapping_sub(t.beat_at) >= bootlog::HEARTBEAT_MS {
            use rp_drv_pxa_udc::reg;
            let (udccr, up2) = (udc.read_reg(reg::UDCCR), udc.read_reg(reg::UP2OCR));
            blog_line(b, |l| {
                let _ = write!(l, "beat: UDCCR {udccr:08X} UP2OCR {up2:08X} (");
                let _ = bootlog::up2ocr(l, up2);
                let _ = write!(l, ") cable {}", u8::from(cable));
            });
            let noisy = t.pins.noisy();
            blog_line(b, |l| {
                let _ = write!(
                    l,
                    "beat: GPLR {:08X} {:08X} {:08X} {:08X}, {noisy} noisy pins",
                    levels[0], levels[1], levels[2], levels[3]
                );
            });
            t.beat_at = now;
        }
        let write = &mut |u, lba, s: &[u8; 512]| cardsink::LoaderCards::write(cards, u, lba, s);
        // Not before the card start has decided (its read and 3 s
        // countdown: R500, the log closed at 2.3 s, before any of it).
        if configured && now.wrapping_sub(t.start) >= bootlog::DECIDED_MS {
            b.close("the PC configured the device", write);
        } else if now.wrapping_sub(t.start) >= bootlog::LIFE_MS {
            b.close("5 minutes without the PC configuring the device", write);
        } else if b.wants_flush()
            || (b.queued() > 0 && !busy && now.wrapping_sub(t.change_at) >= bootlog::QUIET_MS)
        {
            b.flush(write);
        }
    }

    /// The loader's cards for the card log's writes.
    struct LogCards<'a>(&'a mut Lun, &'a mut CfLun);

    impl LogCards<'_> {
        fn read(&mut self, unit: usize, lba: u32, out: &mut [u8; 512]) -> bool {
            match unit {
                cardlog::SD => self
                    .0
                    .card
                    .as_mut()
                    .is_some_and(|sd| sd.read(lba, out).is_ok()),
                _ => match &mut self.1.slot {
                    CfSlot::Card(c) if self.1.inserted => c.read_blocks(lba, out).is_ok(),
                    _ => false,
                },
            }
        }
    }

    /// Whether the card in `unit`'s slot is the one the run in `state` logged
    /// to: its `rplog/index.txt` names the run's number in a slot whose file
    /// starts where the run's did. Another card (swapped during the run)
    /// fails it, so the PC re-reads that one.
    #[inline(never)]
    fn still_the_runs_card(
        lun: &mut Lun,
        cf: &mut CfLun,
        unit: usize,
        state: &cardlog::State,
        scratch: &mut [u8],
    ) -> bool {
        let check = |vol: &mut AnyVolume<Fed<'_>>, scratch: &mut [u8]| -> bool {
            let (index, work) = scratch.split_at_mut(cardlog::INDEX_BYTES);
            index.fill(0);
            let mut at = 0;
            if vol
                .read_back(cardlog::INDEX, work, &mut |c| {
                    let k = c.len().min(index.len().saturating_sub(at));
                    index[at..at + k].copy_from_slice(&c[..k]);
                    at += k;
                })
                .is_err()
            {
                return false;
            }
            let Some((slot, _)) = cardlog::find(index, None, Some(state.number)) else {
                return false;
            };
            let mut path = [0u8; 32];
            let n = cardlog::slot_path(slot, &mut path);
            core::str::from_utf8(&path[..n])
                .ok()
                .and_then(|p| vol.extent(p).ok())
                .is_some_and(|r| r.lba == state.files[unit].lba)
        };
        match unit {
            cardlog::SD => lun
                .card
                .as_mut()
                .and_then(|sd| mount_any(sd).ok())
                .is_some_and(|mut vol| check(&mut vol, scratch)),
            _ => mount_cf(cf).is_ok_and(|mut vol| check(&mut vol, scratch)),
        }
    }

    impl LogCards<'_> {
        /// Whole sectors from `lba` on `unit` into `buf`.
        fn read_many(&mut self, unit: usize, lba: u32, buf: &mut [u8]) -> bool {
            match unit {
                cardlog::SD => self
                    .0
                    .card
                    .as_mut()
                    .is_some_and(|sd| sd.read_many(lba, buf).is_ok()),
                _ => match &mut self.1.slot {
                    CfSlot::Card(c) if self.1.inserted => c.read_blocks(lba, buf).is_ok(),
                    _ => false,
                },
            }
        }

        /// Whole sectors `buf` from `lba` on `unit` (the card log's set-up:
        /// a slot zeroed, the index written in place).
        fn write_many(&mut self, unit: usize, lba: u32, buf: &[u8]) -> bool {
            match unit {
                cardlog::SD if !self.0.locked => self
                    .0
                    .card
                    .as_mut()
                    .is_some_and(|sd| sd.write_many(lba, buf).is_ok()),
                cardlog::CF => match &mut self.1.slot {
                    CfSlot::Card(c) if self.1.inserted => c.write_blocks(lba, buf).is_ok(),
                    _ => false,
                },
                _ => false,
            }
        }
    }

    impl cardsink::LoaderCards for LogCards<'_> {
        fn write(&mut self, unit: usize, lba: u32, sector: &[u8; 512]) -> bool {
            match unit {
                cardlog::SD if !self.0.locked => self
                    .0
                    .card
                    .as_mut()
                    .is_some_and(|sd| sd.write(lba, sector).is_ok()),
                cardlog::CF => match &mut self.1.slot {
                    CfSlot::Card(c) if self.1.inserted => c.write_blocks(lba, sector).is_ok(),
                    _ => false,
                },
                _ => false,
            }
        }
    }

    /// The previous run's card log, on start (before `log_take` closes its
    /// run log): what a pause held back goes onto a card, then the closing
    /// line, saying how the run ended. A card is written only if its file
    /// still starts with this run's first bytes (after a reset the card in
    /// the slot may not be the one the run reserved on). Its state, as the
    /// log closed (for the vouch, R22); `None` with no card log.
    #[inline(never)]
    fn card_log_finish(cards: &mut LogCards<'_>) -> Option<cardlog::State> {
        let Some(flags) = devices::log_flags() else {
            cardsink::end();
            return None;
        };
        let state = cardsink::current()?;
        state.reclaim();
        let gone = cardsink::keep_after_reset(&mut |unit, lba, out| cards.read(unit, lba, out));
        cardsink::sync_with(cards);
        // R615: the newest bytes kept past the dropped ones, after a note,
        // once the stream is on a card (the ring then has room for them).
        if cardsink::spill_tail() > 0 {
            cardsink::sync_with(cards);
        }
        let state = cardsink::current()?;
        let mut line = Line::new();
        let _ = write!(
            line,
            "[card log closed: the run {}; {} sector writes before this line, {} refused, slowest {} us, {} bytes dropped{}]\n",
            if flags & 4 != 0 {
                "crashed"
            } else if flags & 2 != 0 {
                "returned"
            } else {
                "did not return (closed at the next start)"
            },
            state.writes,
            state.failed,
            // The OS timer counts 3.25 MHz.
            state.worst * 4 / 13,
            cardsink::dropped(),
            if gone != 0 {
                "; a card's file wasn't where the run left it: not written"
            } else {
                ""
            },
        );
        devices::log_append(line.as_str().as_bytes());
        cardsink::sync_with(cards);
        let closed = cardsink::current().map(|s| *s);
        cardsink::end();
        closed
    }

    /// Keeps a crash or hang report on the card as `crashlog.txt`
    /// (replaced each time, crash-safe like every card write).
    #[inline(never)]
    fn save_report(lun: &mut Lun, run: &devices::PreviousRun, scratch: &mut [u8]) -> bool {
        let Some(sd) = lun.card.as_mut() else {
            return false;
        };
        let Ok(mut vol) = mount_any(sd) else {
            return false;
        };
        vol.put("crashlog.txt", run.log, scratch).is_ok()
    }

    #[inline(never)]
    fn send_log(out: &mut dyn FnMut(&[u8]), run: &devices::PreviousRun) {
        out(b"RPL LOG\r\n");
        out(run.log);
        if run.overflow {
            out(b"\r\n[run log full: later output dropped]");
        }
        if run.crashed {
            out(b"\r\n[the image crashed: report kept on the card as crashlog.txt]");
        }
        if run.handover {
            out(b"\r\n[the image was a new loader: it took over]");
        } else if !run.returned {
            out(b"\r\n[the image did not return: it hung and the device was reset]");
        }
        out(b"\r\nRPL END\r\n");
    }

    /// The run log again, for `log`: each line as an `RPD` data line, the
    /// notes `send_log` adds included.
    #[inline(never)]
    fn send_log_lines(out: &mut dyn FnMut(&[u8]), run: &devices::PreviousRun) {
        for line in run.log.split(|&b| b == b'\n') {
            out(b"RPD ");
            out(line.strip_suffix(b"\r").unwrap_or(line));
            out(b"\r\n");
        }
        for (on, note) in [
            (
                run.overflow,
                &b"RPD [run log full: later output dropped]\r\n"[..],
            ),
            (
                run.crashed,
                b"RPD [the image crashed: report kept on the card as crashlog.txt]\r\n",
            ),
            (
                !run.returned && !run.handover,
                b"RPD [the image did not return: it hung and the device was reset]\r\n",
            ),
            (
                run.handover,
                b"RPD [the image was a new loader: it took over]\r\n",
            ),
        ] {
            if on {
                out(note);
            }
        }
    }

    fn uart_bytes(uart: &mut PxaUart<rp_hal_pxa27x::Mmio>, data: &[u8]) {
        for &b in data {
            uart.write_byte(b);
        }
    }

    /// All of `data` over USB, polling as the transmit ring drains (gives
    /// up after 5 s or if the PC goes away).
    /// Sends `data` over the serial port; `false` if the host stopped
    /// taking it for 5 s (or the port isn't configured).
    fn usb_bytes(udc: &mut Udc<rp_hal_pxa27x::Mmio>, mut data: &[u8]) -> bool {
        let start = rt::ticks();
        while !data.is_empty() && udc.configured() && rt::ticks().wrapping_sub(start) < 5 * TICK_1S
        {
            let n = udc.write(data);
            data = &data[n..];
            udc.poll();
        }
        data.is_empty()
    }

    /// A long reply's sender (`get`, `ls`, a run's log, the CF trace): once
    /// the host stops reading for 5 s (it closed the port, or gave up on a
    /// long reply), the rest is dropped at once instead of waiting 5 s a
    /// chunk. Found on the X51v (R50, 2026-10-25): the PC gave up on a
    /// 37 MB `get` after 50 s, the loader kept waiting line by line with
    /// the drives unserved, and Windows reset the device into the
    /// serial-only fallback.
    fn stream(udc: &mut Udc<rp_hal_pxa27x::Mmio>) -> impl FnMut(&[u8]) + '_ {
        let mut stalled = false;
        move |b| {
            if !stalled {
                stalled = !usb_bytes(udc, b);
            }
        }
    }

    fn what(e: LoadError) -> &'static str {
        match e {
            LoadError::TooBig => "too big",
            LoadError::BadCrc => "bad CRC",
            LoadError::BadName => "bad file name",
            LoadError::BadCommand => "bad command",
        }
    }

    fn yes(b: bool) -> &'static str {
        if b { "yes" } else { "no" }
    }

    fn halt() -> ! {
        loop {
            core::hint::spin_loop();
        }
    }

    #[panic_handler]
    fn panic(info: &core::panic::PanicInfo) -> ! {
        // (no place in a build without panic places, os-slim F4: `cargo
        // xtask symbols` names the crash's address on the PC)
        match info.location().filter(|l| l.line() != 0) {
            Some(l) => crash(format_args!("PANIC {}:{}", l.file(), l.line())),
            None => crash(format_args!("PANIC")),
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
