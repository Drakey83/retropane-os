//! Wi-Fi's second device step (R569; docs/hw/acx100.md plan step 6): the
//! ACX100's MAC firmware started by RetroPane's own driver
//! (`rp_drv_acx100`), on a chip found powered.
//!
//! Rule 0: Windows Mobile's driver starts the chip inside its own power
//! manager and says nothing when a step fails (a download it never reads
//! back, a start that times out silently). This image runs our driver's
//! start step by step and logs each with its time: the firmware file
//! checked whole before a byte reaches the chip, the ID, the reset, the
//! download read back word for word, and the firmware's "up". It writes
//! no CPLD bit, GPIO direction or memory-controller register (the
//! no-blind-board-bits rule): with Wi-Fi found off it says so and returns,
//! as `rp-wifiprobe` does.
//!
//! 1. The five power bits (the CPLD shadow Windows Mobile shares) and the
//!    reset line GPIO89, as found.
//! 2. The MAC firmware from the card, `RetroPane/wifi/acx100_dl.bin` (the
//!    user's own, taken from their device by `tools/romdump`: the OS never
//!    ships it, CLEANROOM.md section 5), checked by `Image::parse`.
//! 3. The chip's ID through the window (`check_id`).
//! 4. The start (`Window::start`): the reset, the download to chip address
//!    0 with the CPU held, the CPU let go, "firmware up" waited for.
//!
//! 5. The firmware's memory map (INTERROGATE), every word logged: the X51v's
//!    own answer replaces the Claims in acx100.md.
//! 6. The radio's firmware, `RetroPane/wifi/maxim_radio_dl.bin` (the user's
//!    own, as the MAC's), checked whole and uploaded where the map says the
//!    code ends (SLEEP, download read back, WAKE, RADIOINIT).
//! 7. The rings laid and given to the firmware (CONFIGURE), then one
//!    broadcast probe request and every network that answers within half a
//!    second, logged by name, channel and protection.
//!
//! Rule 0 for step 7: Windows Mobile's scans send from the card's own
//! address; ours sends from a fresh locally administered address each
//! scan (as phones have since 2014), so a scan does not announce the
//! device to every access point in range.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-WIFISTART-OK";

/// Where the user's own MAC firmware is on the card.
pub const MAC_FILE: &str = "RetroPane/wifi/acx100_dl.bin";

/// Where the user's own radio firmware is on the card.
pub const RADIO_FILE: &str = "RetroPane/wifi/maxim_radio_dl.bin";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_acx100::frame::{self, Protection};
    use rp_drv_acx100::join::{Do, Join};
    use rp_drv_acx100::{Image, Window};
    use rp_drv_cpld::Cpld;
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_pxa_gpio::Gpio;
    use rp_drv_pxa_mmc::PxaMmc;
    use rp_drv_sdcard::{SdCard, mbr_partitions};
    use rp_fat::AnyVolume;
    use rp_hal_api::{BlockDevice, BlockError};
    use rp_hal_pxa27x::dma::Dma;
    use rp_hal_pxa27x::{Mmio, rt};
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    use super::{MAC_FILE, MARKER, RADIO_FILE};

    rp_image::entry!(main);

    type Sd = SdCard<PxaMmc<Mmio, Dma>>;

    /// The ACX100's reset line (docs/hw/cpld.md): high while it runs.
    const WIFI_RESET: u8 = 89;
    /// The Wi-Fi power sequence's five CPLD bits (cpld.md), as
    /// `rp-wifiprobe` reads them.
    const POWER_BITS: [(usize, u16); 5] = [
        (0x02, 0x0040),
        (0x1C, 0x0001),
        (0x16, 0x0004),
        (0x10, 0x2000),
        (0x10, 0x0008),
    ];
    /// The window's direct bound: Windows Mobile's (`0x400`; R444's read
    /// with Wi-Fi on settles it against acx-mac80211's `0x20`).
    const DIRECT_BELOW: u32 = 0x400;
    /// Room for the MAC firmware (43,532 B in ROMs A08 and L11).
    const FILE_ROOM: usize = 64 * 1024;
    /// The FAT's working room.
    const FAT_ROOM: usize = 64 * 1024;
    /// Words read back per piece of the download.
    const BACK_WORDS: usize = 1024;
    /// Room for the radio's firmware (1,976 B in ROMs A08 and L11).
    const RADIO_ROOM: usize = 8 * 1024;
    /// Channels listened to (1-11: every country allows them; 12-14
    /// wait for the country setting, the international rule).
    const CHANNELS: u8 = 11;
    /// Step 7's probe request, grown to this many bytes (six chained
    /// blocks; R627).
    const PROBE_LEN: usize = 1400;
    /// A channel's listen: a beacon interval (102.4 ms) and a margin.
    const DWELL_US: u32 = 110_000;
    /// How long the probe's answers are waited for.
    const ANSWER_US: u32 = 50_000;
    /// Steps shown on the screen (the label-the-screen rule).
    const STEPS: u32 = 8;
    /// The one network step 8 joins: the emulator's (a test never joins a
    /// network it doesn't own; on the X51v the step reports it unheard).
    const TEST_AP: &[u8] = b"RetroPane-AP";
    /// How long step 8 tries before it gives up, in ms.
    const JOIN_MS: u32 = 1500;

    struct Fed<'a>(&'a mut Sd);

    impl BlockDevice for Fed<'_> {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            rt::check_in();
            self.0.read_blocks(lba, buf)
        }
        fn write_blocks(&mut self, _lba: u32, _buf: &[u8]) -> Result<(), BlockError> {
            // Read only: this image never writes the card itself (its log
            // goes by the loader's card sink).
            Err(BlockError::ReadOnly)
        }
    }

    /// Microseconds since `t0` (the OS timer's ticks).
    fn us_since(t0: u32) -> u64 {
        u64::from(rt::ticks().wrapping_sub(t0)) * 1_000_000 / u64::from(rt::TICK_HZ)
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
        let _ = writeln!(out, "RetroPane Wi-Fi start (the MAC firmware)");
        let (Some(gpio_bus), Some((bus, table))) = (rt::take_gpio(), devices::take_cpld()) else {
            let _ = writeln!(out, "GPIO or CPLD unavailable");
            rp_image::fail("GPIO or CPLD unavailable")
        };
        let mut gpio = Gpio::new(gpio_bus);
        let (cpld, _) = Cpld::adopt(bus, table);

        // 1. Power as found: nothing is switched here.
        let _ = writeln!(out, "step 1 of {STEPS}: power as found");
        let all_on = POWER_BITS
            .iter()
            .all(|&(reg, bit)| cpld.shadow(reg) & bit != 0);
        let reset_high = gpio.read(WIFI_RESET);
        let _ = writeln!(
            out,
            "  power bits {}, GPIO89 (reset) {}",
            if all_on { "all set" } else { "not all set" },
            u8::from(reset_high)
        );
        if !(all_on && reset_high) {
            let _ = writeln!(
                out,
                "  Wi-Fi is off: the chip is not touched. Switch Wi-Fi on in Windows Mobile before starting the run."
            );
            finish()
        }

        // 2. The firmware file, checked whole.
        let _ = writeln!(out, "step 2 of {STEPS}: the MAC firmware from the card");
        let Some(scratch) = devices::take_scratch() else {
            let _ = writeln!(out, "  no scratch memory");
            finish()
        };
        let (file, rest) = scratch.split_at_mut(FILE_ROOM);
        let (radio_file, rest) = rest.split_at_mut(RADIO_ROOM);
        let (fat, rest) = rest.split_at_mut(FAT_ROOM);
        let Some(back) = rp_hal_mem::bytes_as_words_mut(&mut rest[..BACK_WORDS * 4]) else {
            let _ = writeln!(out, "  scratch not word-aligned");
            finish()
        };
        // Both files in one card session: the controller is taken once.
        let (mac_len, radio_len) = read_files(MAC_FILE, file, RADIO_FILE, radio_file, fat);
        let len = match mac_len {
            Ok(n) => n,
            Err(why) => {
                let _ = writeln!(out, "  {MAC_FILE}: {why}");
                finish()
            }
        };
        let mac = match Image::parse(&file[..len]) {
            Ok(m) => m,
            Err(e) => {
                let _ = writeln!(out, "  {MAC_FILE}: refused whole ({e:?}), nothing sent");
                finish()
            }
        };
        let _ = writeln!(
            out,
            "  {MAC_FILE}: {len} bytes, image {} bytes, checksum and length true",
            mac.len()
        );

        // 3. The chip's ID.
        let _ = writeln!(out, "step 3 of {STEPS}: the chip's ID");
        let Some((_attr, common, _timings)) = devices::take_wifi() else {
            let _ = writeln!(out, "  the Wi-Fi windows are unavailable");
            finish()
        };
        let mut chip = Window::new(common, DIRECT_BELOW);
        if let Err(e) = chip.check_id() {
            let _ = writeln!(out, "  not started: {e:?}");
            finish()
        }
        let _ = writeln!(out, "  the ACX100's ID");

        // 4. The start.
        let _ = writeln!(out, "step 4 of {STEPS}: the start");
        let mut pause = || {
            rt::delay_us(20);
            rt::check_in();
        };
        let t0 = rt::ticks();
        match chip.start(&mac, back, &mut pause) {
            Ok(()) => {
                let _ = writeln!(
                    out,
                    "  firmware up: reset, {} bytes downloaded and read back the same, started in {} us",
                    mac.len(),
                    us_since(t0)
                );
            }
            Err(e) => {
                let _ = writeln!(out, "  not started after {} us: {e:?}", us_since(t0));
                finish()
            }
        }

        // 5. The memory map.
        let _ = writeln!(out, "step 5 of {STEPS}: the firmware's memory map");
        let map = match chip.memory_map(&mut pause) {
            Ok(m) => m,
            Err(e) => {
                let _ = writeln!(out, "  not answered: {e:?}");
                finish()
            }
        };
        let _ = writeln!(
            out,
            "  code ends 0x{:X}, queues 0x{:X}-0x{:X}, pool 0x{:X}-0x{:X}",
            map.code_end, map.queue_start, map.queue_end, map.pool_start, map.pool_end
        );

        // 6. The radio's firmware.
        let _ = writeln!(out, "step 6 of {STEPS}: the radio's firmware");
        let len = match radio_len {
            Ok(n) => n,
            Err(why) => {
                let _ = writeln!(out, "  {RADIO_FILE}: {why}");
                finish()
            }
        };
        let radio = match Image::parse(&radio_file[..len]) {
            Ok(r) => r,
            Err(e) => {
                let _ = writeln!(out, "  {RADIO_FILE}: refused whole ({e:?}), nothing sent");
                finish()
            }
        };
        let t0 = rt::ticks();
        if let Err(e) = chip.upload_radio(map.code_end, &radio, back, &mut pause) {
            let _ = writeln!(out, "  not taken after {} us: {e:?}", us_since(t0));
            finish()
        }
        let _ = writeln!(
            out,
            "  radio up: {} bytes at 0x{:X}, read back the same, RADIOINIT done in {} us",
            radio.len(),
            map.code_end,
            us_since(t0)
        );

        // 7. The firmware's memory laid out, then a scan.
        let _ = writeln!(out, "step 7 of {STEPS}: the memory, the rings and a scan");
        let t0 = rt::ticks();
        let rings = match chip.bring_up(&mut pause) {
            Ok(r) => r,
            Err(e) => {
                let _ = writeln!(out, "  the memory not laid out: {e:?}");
                finish()
            }
        };
        let _ = writeln!(
            out,
            "  memory laid out in {} us: {} to send at 0x{:X}, {} to receive at 0x{:X}, blocks from 0x{:X}",
            us_since(t0),
            rings.tx_n,
            rings.tx,
            rings.rx_n,
            rings.rx,
            rings.tx_buf
        );
        if let Ok(w) = chip.map_words(&mut pause) {
            let _ = write!(out, "  map:");
            for v in w {
                let _ = write!(out, " {v:X}");
            }
            let _ = writeln!(out);
        }
        // Rule 0 (wireless.md "Scanning"): Windows Mobile probes on every
        // channel each scan; ours listens first, a beacon interval per
        // channel, each network kept once by its address, and sends one
        // probe at the end (the transmit check; later only for the user's
        // hidden networks).
        let t = rt::ticks().to_le_bytes();
        // locally administered (bit 1), unicast (bit 0 clear)
        let sta = [0x02, 0x52, t[0], t[1], t[2], t[3]];
        // The probe grown with vendor elements to PROBE_LEN bytes (six
        // blocks), so the one send also proves the transmit chains (R627):
        // an access point skips elements it doesn't know.
        let mut probe = [0u8; PROBE_LEN];
        let Some(n) = frame::probe_request(&sta, b"", &[0x82, 0x84, 0x8B, 0x96], 0, &mut probe)
            .and_then(|n| frame::pad_vendor(&mut probe, n, PROBE_LEN))
        else {
            finish()
        };
        let mut area = rp_drv_acx100::TxArea::new(&rings);
        let mut seen = [[0u8; 6]; 16];
        let mut target: Option<rp_drv_acx100::frame::Bss> = None;
        let (mut heard, mut other, mut next) = (0usize, 0u32, 0u16);
        let mut buf = [0u8; 512];
        let mut passive = 0;
        let scan_t0 = rt::ticks();
        // Phases 1-11 listen on each channel; phase 12 probes on the last.
        for phase in 1..=CHANNELS + 1 {
            let channel = phase.min(CHANNELS);
            let mut us = DWELL_US;
            if phase <= CHANNELS {
                if let Err(e) = chip.enable(channel, &mut pause) {
                    let _ = writeln!(out, "  channel {channel} not taken: {e:?}");
                    finish()
                }
            } else {
                passive = heard;
                let _ = writeln!(
                    out,
                    "  listened on {CHANNELS} channels in {} us: {heard} networks, {other} other frames",
                    us_since(scan_t0)
                );
                match chip.tx_send(&mut area, &probe[..n], 10, false, &mut pause) {
                    Ok(true) => {}
                    other => {
                        let _ = writeln!(out, "  the probe request not sent: {other:?}");
                        finish()
                    }
                }
                let _ = writeln!(
                    out,
                    "  probe request sent on {channel} ({n} bytes in {} chained blocks, 1 Mbit/s)",
                    n.div_ceil(rp_drv_acx100::BLOCK_ROOM)
                );
                us = ANSWER_US;
            }
            let t0 = rt::ticks();
            while us_since(t0) < u64::from(us) {
                let f = match chip.rx_take(rings.rx_desc(next), &mut pause) {
                    Ok(Some(f)) => f,
                    Ok(None) => {
                        pause();
                        continue;
                    }
                    Err(e) => {
                        let _ = writeln!(out, "  receive: {e:?}");
                        break;
                    }
                };
                let got = chip.rx_frame(&f, &mut buf, &mut pause).unwrap_or(0);
                match frame::parse_bss(&buf[..got]) {
                    Ok(b) if seen[..heard].contains(&b.bssid) => {}
                    Ok(b) => {
                        if heard < seen.len() {
                            seen[heard] = b.bssid;
                            heard += 1;
                        }
                        if b.name() == TEST_AP && b.protection == Protection::Open && b.b_joins {
                            target = Some(b);
                        }
                        let name = core::str::from_utf8(b.name()).unwrap_or("(not UTF-8)");
                        let lock = match b.protection {
                            Protection::Open => "open",
                            Protection::Wep => "WEP",
                            Protection::Wpa => "WPA",
                            Protection::Rsn => "WPA2",
                        };
                        let join = if b.b_joins {
                            ""
                        } else {
                            ", needs 802.11g rates"
                        };
                        let _ = writeln!(
                            out,
                            "  heard \"{name}\" listening on {channel}: channel {}, {lock}, up to {} kbit/s{join}, signal {}",
                            b.channel,
                            u32::from(b.top_rate) * 500,
                            f.signal,
                        );
                    }
                    Err(_) => other += 1,
                }
                let _ = chip.rx_give_back(&f, &mut pause);
                next = (next + 1) % rings.rx_n;
            }
        }
        match chip.tx_done(&mut area, &mut pause) {
            Ok(Some(d)) => {
                let _ = writeln!(
                    out,
                    "  the probe's send finished: result {:02X?}, {} blocks free again",
                    d.result,
                    area.free_blocks()
                );
            }
            other => {
                let _ = writeln!(out, "  the probe's send not finished: {other:?}");
            }
        }
        let _ = writeln!(
            out,
            "  scan done: {heard} networks ({} new from the probe), {other} other frames, in {} us",
            heard - passive,
            us_since(scan_t0)
        );

        // 8. Joining (acx100.md "Joining"): JOIN, then open authentication
        // and association, the machine in `rp_drv_acx100::join`.
        let _ = writeln!(out, "step 8 of {STEPS}: joining RetroPane-AP");
        let Some(bss) = target else {
            let _ = writeln!(out, "  RetroPane-AP not heard: nothing to join");
            finish()
        };
        let join_t0 = rt::ticks();
        // ms since the join began (never across the tick counter's wrap)
        let ms = || (us_since(join_t0) / 1000) as u32;
        if let Err(e) = chip.join(&bss, &mut pause) {
            let _ = writeln!(out, "  JOIN not taken: {e:?}");
            finish()
        }
        let mut req = [0u8; 128];
        let (mut j, mut d) = Join::start(sta, bss, ms(), &mut req);
        let mut sent = 0u32;
        let mut waiting = false;
        let start_ms = ms();
        loop {
            match d {
                Do::Send(n) => match chip.tx_send(&mut area, &req[..n], 10, false, &mut pause) {
                    Ok(true) => {
                        sent += 1;
                        waiting = true;
                    }
                    other => {
                        let _ = writeln!(out, "  request not sent: {other:?}");
                        finish()
                    }
                },
                Do::Joined(aid) => {
                    let _ = writeln!(
                        out,
                        "  joined RetroPane-AP on channel {}: association ID {aid}, {sent} requests, in {} us",
                        bss.channel,
                        us_since(join_t0)
                    );
                    break;
                }
                Do::Failed(why) => {
                    let _ = writeln!(out, "  the join failed: {why:?} after {sent} requests");
                    break;
                }
                Do::Wait => {}
            }
            d = Do::Wait;
            if ms().wrapping_sub(start_ms) > JOIN_MS {
                let _ = writeln!(out, "  no answer in {JOIN_MS} ms: {:?}", j.state());
                break;
            }
            if waiting {
                match chip.tx_done(&mut area, &mut pause) {
                    Ok(Some(r)) => {
                        waiting = false;
                        d = j.on_sent(r.result[0] == 0, ms(), &mut req);
                        continue;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        let _ = writeln!(out, "  send: {e:?}");
                        break;
                    }
                }
            }
            match chip.rx_take(rings.rx_desc(next), &mut pause) {
                Ok(Some(f)) => {
                    let got = chip.rx_frame(&f, &mut buf, &mut pause).unwrap_or(0);
                    let _ = chip.rx_give_back(&f, &mut pause);
                    next = (next + 1) % rings.rx_n;
                    d = j.on_frame(&buf[..got], ms(), &mut req);
                }
                Ok(None) => {
                    d = j.on_tick(ms(), &mut req);
                    pause();
                }
                Err(e) => {
                    let _ = writeln!(out, "  receive: {e:?}");
                    break;
                }
            }
        }
        finish()
    }

    /// The files at `a` and `b` on the SD card into `abuf` and `bbuf`, in
    /// one session (the controller and its DMA channel are taken once); each
    /// one's length, or why not.
    fn read_files(
        a: &str,
        abuf: &mut [u8],
        b: &str,
        bbuf: &mut [u8],
        fat: &mut [u8],
    ) -> (Result<usize, &'static str>, Result<usize, &'static str>) {
        match mount(fat) {
            Ok(mut sd) => {
                let start = sd.1;
                let Ok(mut vol) = AnyVolume::mount(Fed(&mut sd.0), start) else {
                    return (Err("not FAT or exFAT"), Err("not FAT or exFAT"));
                };
                let ra = read_one(&mut vol, a, abuf, fat);
                let rb = read_one(&mut vol, b, bbuf, fat);
                (ra, rb)
            }
            Err(why) => (Err(why), Err(why)),
        }
    }

    /// The card started and its first partition's start.
    fn mount(fat: &mut [u8]) -> Result<(Sd, u32), &'static str> {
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
        Ok((sd, start))
    }

    /// The file at `path` on `vol` into `buf`; its length.
    fn read_one<D: BlockDevice>(
        vol: &mut AnyVolume<D>,
        path: &str,
        buf: &mut [u8],
        fat: &mut [u8],
    ) -> Result<usize, &'static str> {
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
        .map_err(|_| "not on the card (tools/romdump takes it from your device)")?;
        if fits {
            Ok(have)
        } else {
            Err("larger than any ACX100 firmware: refused")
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
