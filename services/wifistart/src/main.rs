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
    use rp_wlan::Handshake;
    use rp_wlan::ccmp::{self, snap};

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
    /// A channel's listen: two beacon intervals (102.4 ms each) and a
    /// margin, so a beacon missed once is heard (the X51v 2026-12-09: one
    /// interval heard 2 networks one run, 5 the next).
    const DWELL_US: u32 = 215_000;
    /// How long the probe's answers are waited for.
    const ANSWER_US: u32 = 50_000;
    /// Steps shown on the screen (the label-the-screen rule).
    const STEPS: u32 = 10;
    /// The networks step 8 joins: the emulator's (a test never joins a
    /// network it doesn't own; on the X51v the step reports them unheard):
    /// RetroPane-AP (open, the model's own) and RetroPane-WPA2 (WPA2, the
    /// access point `xtask emu-wifistart` plays over the model's air).
    const TEST_AP: &[u8] = b"RetroPane-AP";
    const TEST_WPA2: &[u8] = b"RetroPane-WPA2";
    /// RetroPane-WPA2's passphrase: a test value, the emulator's network
    /// only.
    const TEST_PASS: &[u8] = b"retropane-test";
    /// The station's handshake nonce, fixed: ADR-0029 rule 4 lets no key
    /// be made before its generator is ready, and it isn't built (R486),
    /// so this test makes keys only with the emulator's own test network,
    /// never a real one (R632: the generator's nonce before step 9 runs on
    /// the X51v).
    const TEST_SNONCE: [u8; 32] = [0x52; 32];
    /// What step 9 sends sealed, and what the access point answers.
    const PING: &[u8] = b"RetroPane ping";
    const PONG: &[u8] = b"RetroPane pong";
    const GROUP: &[u8] = b"RetroPane group";
    /// A local experimental ethertype (IEEE 802 local use) for them.
    const TEST_TYPE: u16 = 0x88B5;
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
        // GPIO89 is the chip's reset, held high while it powers up and
        // low while it runs (AxDroid's board file; the X51v 2026-12-09:
        // 0 with Wi-Fi on): powered and low is running
        if !(all_on && !reset_high) {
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
        // A wildcard probe for each channel (R650's proof): every access
        // point that can hear the X51v answers one, hidden ones excepted,
        // at its lowest basic rate; an answer we can't decode says the
        // access point sends no 802.11b rate.
        let mut area = rp_drv_acx100::TxArea::new(&rings);
        let mut tx = Transmitters::new();
        let mut probes_ok = 0u32;
        let mut seen = [[0u8; 6]; 16];
        let mut target: Option<rp_drv_acx100::frame::Bss> = None;
        let (mut heard, mut other, mut next) = (0usize, 0u32, 0u16);
        // one buffer for received frames and the probes (the frame's 4 KiB)
        let mut buf = [0u8; PROBE_LEN];
        let mut passive = 0;
        let scan_t0 = rt::ticks();
        // Odd phases listen on a channel, even ones probe it; the last
        // sends the grown probe on channel 11 (R627's chained blocks).
        for phase in 1..=2 * CHANNELS + 1 {
            let channel = phase.div_ceil(2).min(CHANNELS);
            let mut us = DWELL_US;
            while let Ok(Some(d)) = chip.tx_done(&mut area, &mut pause) {
                if d.result == [0; 4] {
                    probes_ok += 1;
                }
            }
            if phase <= 2 * CHANNELS && phase % 2 == 1 {
                if let Err(e) = chip.enable(channel, &mut pause) {
                    let _ = writeln!(out, "  channel {channel} not taken: {e:?}");
                    finish()
                }
            } else if phase <= 2 * CHANNELS {
                // built in the receive buffer, free between frames
                let sent = frame::probe_request(&sta, b"", &[0x82, 0x84, 0x8B, 0x96], 1, &mut buf)
                    .map(|n| chip.tx_send(&mut area, &buf[..n], 10, false, &mut pause));
                if !matches!(sent, Some(Ok(true))) {
                    let _ = writeln!(out, "  channel {channel}'s probe not sent");
                }
                us = ANSWER_US;
            } else {
                passive = heard;
                let _ = writeln!(
                    out,
                    "  listened on {CHANNELS} channels in {} us: {heard} networks, {other} other frames",
                    us_since(scan_t0)
                );
                let Some(n) =
                    frame::probe_request(&sta, b"", &[0x82, 0x84, 0x8B, 0x96], 0, &mut buf)
                        .and_then(|n| frame::pad_vendor(&mut buf, n, PROBE_LEN))
                else {
                    finish()
                };
                match chip.tx_send(&mut area, &buf[..n], 10, false, &mut pause) {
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
                tx.note(&buf[..got], channel, &f);
                match frame::parse_bss(&buf[..got]) {
                    Ok(b) if seen[..heard].contains(&b.bssid) => {}
                    Ok(b) => {
                        if heard < seen.len() {
                            seen[heard] = b.bssid;
                            heard += 1;
                        }
                        let ours = (b.name() == TEST_AP && b.protection == Protection::Open)
                            || (b.name() == TEST_WPA2
                                && b.protection == Protection::Rsn
                                && b.psk_ccmp);
                        if ours && b.b_joins {
                            target = Some(b);
                        }
                        let name = core::str::from_utf8(b.name()).unwrap_or("(not UTF-8)");
                        let lock = match b.protection {
                            Protection::Open => "open",
                            Protection::Wep => "WEP",
                            Protection::Wpa => "WPA",
                            Protection::Rsn if b.sae_ccmp && b.psk_ccmp => "WPA2/WPA3",
                            Protection::Rsn if b.sae_ccmp => "WPA3",
                            Protection::Rsn => "WPA2",
                        };
                        let a = b.bssid;
                        let join = if b.b_joins {
                            ""
                        } else {
                            ", needs 802.11g rates"
                        };
                        let _ = writeln!(
                            out,
                            "  heard \"{name}\" {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} listening on {channel}: channel {}, {lock}, up to {} kbit/s{join}, signal {}",
                            a[0],
                            a[1],
                            a[2],
                            a[3],
                            a[4],
                            a[5],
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
            "  scan done: {heard} networks ({} new from the last probe), {other} other frames, {probes_ok} channel probes sent, in {} us",
            heard - passive,
            us_since(scan_t0)
        );
        tx.report(&mut out);

        // 8. Joining (acx100.md "Joining"): JOIN, then open authentication
        // and association, the machine in `rp_drv_acx100::join`.
        let Some(bss) = target else {
            let _ = writeln!(out, "step 8 of {STEPS}: joining a test network");
            let _ = writeln!(out, "  no test network heard: nothing to join");
            finish()
        };
        let name = core::str::from_utf8(bss.name()).unwrap_or("?");
        let _ = writeln!(out, "step 8 of {STEPS}: joining {name}");
        let join_t0 = rt::ticks();
        if let Err(e) = chip.join(&bss, &mut pause) {
            let _ = writeln!(out, "  JOIN not taken: {e:?}");
            finish()
        }
        let joined = join_step(
            &mut out,
            (&mut chip, &mut area, &rings, &mut next),
            &mut buf,
            &mut pause,
            (sta, &bss),
            join_t0,
        );

        // 9. The keys (WPA2-Personal's 4-way handshake, `rp_wlan`), then a
        // frame sealed each way with CCMP and one from the group key.
        let _ = writeln!(out, "step 9 of {STEPS}: the keys and a sealed frame");
        if !joined {
            let _ = writeln!(out, "  not joined: nothing to agree");
            finish()
        }
        if bss.protection != Protection::Rsn {
            let _ = writeln!(out, "  open network: no keys, nothing sealed");
            finish()
        }
        sealed_steps(
            &mut out,
            (&mut chip, &mut area, &rings, &mut next),
            &mut buf,
            &mut pause,
            (sta, &bss),
        );
        finish()
    }

    /// Step 8's exchange: authentication and association with the network
    /// JOINed, the machine in `rp_drv_acx100::join`. Its own frame, so
    /// `main`'s stays under 4 KiB (the stack rule: the join's state holds
    /// SAE's commit and confirms). Whether it joined.
    #[inline(never)]
    fn join_step<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        (chip, area, rings, next): (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        buf: &mut [u8],
        pause: &mut dyn FnMut(),
        (sta, bss): ([u8; 6], &frame::Bss),
        join_t0: u32,
    ) -> bool {
        let name = core::str::from_utf8(bss.name()).unwrap_or("?");
        // ms since the join began (never across the tick counter's wrap)
        let ms = || (us_since(join_t0) / 1000) as u32;
        let mut req = [0u8; 128];
        let (mut j, mut d) = Join::start(sta, *bss, ms(), &mut req);
        let mut sent = 0u32;
        let mut waiting = false;
        let mut joined = false;
        let start_ms = ms();
        loop {
            match d {
                Do::Send(n) => match chip.tx_send(area, &req[..n], 10, false, pause) {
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
                        "  joined {name} on channel {}: association ID {aid}, {sent} requests, in {} us",
                        bss.channel,
                        us_since(join_t0)
                    );
                    joined = true;
                    break;
                }
                Do::Failed(why) => {
                    let _ = writeln!(out, "  the join failed: {why:?} after {sent} requests");
                    break;
                }
                Do::Wait => {}
                // never started here (WPA2-Personal's join): no SAE to check
                Do::SaeCommit | Do::SaeConfirm => {
                    d = j.sae_failed();
                    continue;
                }
            }
            if ms().wrapping_sub(start_ms) > JOIN_MS {
                let _ = writeln!(out, "  no answer in {JOIN_MS} ms: {:?}", j.state());
                break;
            }
            if waiting {
                match chip.tx_done(area, pause) {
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
            match chip.rx_take(rings.rx_desc(*next), pause) {
                Ok(Some(f)) => {
                    let got = chip.rx_frame(&f, buf, pause).unwrap_or(0);
                    let _ = chip.rx_give_back(&f, pause);
                    *next = (*next + 1) % rings.rx_n;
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
        joined
    }

    /// Steps 9 and 10 in their own frame: the keys step 9 agrees live here,
    /// so `main`'s frame stays under 4 KiB (the stack rule).
    #[inline(never)]
    fn sealed_steps<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        (chip, area, rings, next): (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        buf: &mut [u8],
        pause: &mut dyn FnMut(),
        (sta, bss): ([u8; 6], &frame::Bss),
    ) {
        let Some(keys) = keys_and_seal(out, (chip, area, rings, next), buf, pause, (sta, bss))
        else {
            return;
        };
        // 10. An address (DHCP, `rp_net`), the gateway (ARP) and a ping,
        // every frame sealed.
        let _ = writeln!(out, "step 10 of {STEPS}: an address and a ping");
        address_and_ping(out, (chip, area, rings, next), buf, pause, (sta, bss), keys);
    }

    /// Step 9: WPA2-Personal's 4-way handshake (`rp_wlan`) with the
    /// network joined, then a frame sealed each way with CCMP and one from
    /// the group key. Its own frame, so `main`'s stays under 4 KiB (the
    /// stack rule).
    #[inline(never)]
    fn keys_and_seal<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        (chip, area, rings, next): (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        buf: &mut [u8],
        pause: &mut dyn FnMut(),
        (sta, bss): ([u8; 6], &frame::Bss),
    ) -> Option<(ccmp::Key, ccmp::Key)> {
        let key_t0 = rt::ticks();
        let Some(pmk) = rp_crypto::wpa::psk(TEST_PASS, bss.name()) else {
            let _ = writeln!(out, "  the passphrase refused");
            return None;
        };
        let pmk_us = us_since(key_t0);
        let mut hs = Handshake::new(pmk, bss.bssid, sta, TEST_SNONCE, &frame::STA_RSN, bss.rsn());
        // message 2 is the longest answer: 99 bytes and our 22-byte RSN
        // element; its data frame 24 + 8 more (the stack rule: main's
        // frame under 4 KiB)
        let mut eapol = [0u8; 128];
        let mut tx = [0u8; 160];
        let mut seq: u16 = 100;
        let mut pairwise: Option<ccmp::Key> = None;
        let mut group: Option<ccmp::Key> = None;
        let (mut pong, mut heard_group) = (false, false);
        // frames taken, and those not for this step (another network's,
        // another station's, not data): the timeout's evidence
        let (mut taken, mut skipped) = (0u32, 0u32);
        let all = [0xFFu8; 6];
        let ms = || (us_since(key_t0) / 1000) as u32;
        let t9 = ms();
        loop {
            if pong && heard_group {
                let _ = writeln!(
                    out,
                    "  sealed ping answered sealed, a group frame opened, in {} us",
                    us_since(key_t0)
                );
                return pairwise.zip(group);
            }
            if ms().wrapping_sub(t9) > 3000 {
                let _ = writeln!(
                    out,
                    "  no end in 3000 ms: keys {}, pong {pong}, group frame {heard_group}, {taken} frames taken, {skipped} skipped",
                    pairwise.is_some()
                );
                break;
            }
            // finished sends give their blocks back
            let _ = chip.tx_done(area, pause);
            let got = match chip.rx_take(rings.rx_desc(*next), pause) {
                Ok(Some(f)) => {
                    let got = chip.rx_frame(&f, buf, pause).unwrap_or(0);
                    let _ = chip.rx_give_back(&f, pause);
                    *next = (*next + 1) % rings.rx_n;
                    got
                }
                Ok(None) => {
                    pause();
                    continue;
                }
                Err(e) => {
                    let _ = writeln!(out, "  receive: {e:?}");
                    break;
                }
            };
            taken += 1;
            let fr = &mut buf[..got];
            let Some((da, sa)) = ccmp::from_ds(fr) else {
                skipped += 1;
                continue;
            };
            if (da != sta && da != all) || sa != bss.bssid {
                skipped += 1;
                continue;
            }
            let hl = ccmp::header_len(fr).unwrap_or(24);
            if fr[1] & 0x40 == 0 {
                // the handshake, in the clear
                let Some((snap::EAPOL, body)) = snap::parse(&fr[hl..]) else {
                    continue;
                };
                let answer = match hs.message1(body, &mut eapol) {
                    Ok(m) => Some(m),
                    Err(_) => match hs.message3(body, &mut eapol) {
                        Ok((m, Some(k))) => {
                            pairwise = Some(ccmp::Key::new(&k.tk, 0));
                            group = Some(ccmp::Key::new(&k.gtk, k.gtk_id));
                            let _ = writeln!(
                                out,
                                "  keys agreed in {} us (the network key {pmk_us} us), group key {}",
                                us_since(key_t0),
                                k.gtk_id
                            );
                            Some(m)
                        }
                        Ok((m, None)) => Some(m),
                        Err(e) => {
                            let _ = writeln!(out, "  a key frame dropped: {e:?}");
                            None
                        }
                    },
                };
                if let Some(m) = answer {
                    seq += 1;
                    if let Some(l) = ccmp::to_ds(
                        &sta,
                        &bss.bssid,
                        &bss.bssid,
                        seq,
                        snap::EAPOL,
                        &eapol[..m],
                        &mut tx,
                    ) {
                        let _ = chip.tx_send(area, &tx[..l], 10, false, pause);
                    }
                    // the keys in: the ping goes sealed
                    if let Some(p) = pairwise.as_mut()
                        && m > 0
                        && hs.done()
                    {
                        seq += 1;
                        let sealed = ccmp::to_ds(
                            &sta, &bss.bssid, &bss.bssid, seq, TEST_TYPE, PING, &mut tx,
                        )
                        .and_then(|l| p.seal(&mut tx, l).ok());
                        match sealed {
                            Some(l) => {
                                let _ = chip.tx_send(area, &tx[..l], 10, false, pause);
                            }
                            None => {
                                let _ = writeln!(out, "  the ping wouldn't seal");
                            }
                        }
                    }
                }
                continue;
            }
            let key = if da == sta {
                pairwise.as_mut()
            } else {
                group.as_mut()
            };
            let Some(key) = key else {
                continue;
            };
            match key.open(fr) {
                Ok(r) => match snap::parse(&fr[r]) {
                    Some((TEST_TYPE, PONG)) if da == sta => pong = true,
                    Some((TEST_TYPE, GROUP)) if da == all => heard_group = true,
                    _ => {
                        let _ = writeln!(out, "  a sealed frame with something else");
                    }
                },
                Err(e) => {
                    let _ = writeln!(out, "  a sealed frame refused: {e:?}");
                }
            }
        }
        None
    }

    /// Step 10: DHCP (Rapid Commit) for an address, ARP for the gateway, a
    /// ping to it; every frame sealed with the pairwise key, the group key
    /// opening broadcasts. Its own frame (the stack rule).
    #[inline(never)]
    fn address_and_ping<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        (chip, area, rings, next): (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        buf: &mut [u8],
        pause: &mut dyn FnMut(),
        (sta, bss): ([u8; 6], &frame::Bss),
        (mut pairwise, mut group): (ccmp::Key, ccmp::Key),
    ) {
        use rp_net::{arp, dhcp, ip};
        let t0 = rt::ticks();
        let ms = || us_since(t0) / 1000;
        let all = [0xFFu8; 6];
        let mut dh = [0u8; dhcp::MAX_LEN];
        let mut pkt = [0u8; dhcp::MAX_LEN + ip::HEADER + ip::UDP];
        let mut tx = [0u8; dhcp::MAX_LEN + ip::HEADER + ip::UDP + 24 + 8 + ccmp::OVERHEAD];
        let mut seq: u16 = 200;
        let mut id: u16 = 1;
        // any value not repeated soon: it matches answers, it guards nothing
        let xid = u32::from_le_bytes([sta[2], sta[3], sta[4], sta[5]]) ^ rt::ticks();
        let (mut c, mut d) = dhcp::Client::start(sta, xid, None, ms(), &mut dh);
        let mut lease: Option<dhcp::Lease> = None;
        let mut gw_mac: Option<[u8; 6]> = None;
        let mut sent_dhcp = 0u32;
        let mut ping_at = 0u64;
        loop {
            if ms() > 3000 {
                let stage = match c.state() {
                    dhcp::State::Selecting { .. } => "selecting",
                    dhcp::State::Requesting { .. } => "requesting",
                    dhcp::State::Rebooting { .. } => "rebooting",
                    dhcp::State::Bound { .. } => "bound",
                    dhcp::State::Failed(_) => "failed",
                };
                let _ = writeln!(
                    out,
                    "  no end in 3000 ms: DHCP {stage}, gateway found {}, {sent_dhcp} DHCP messages",
                    gw_mac.is_some()
                );
                return;
            }
            match d {
                dhcp::Do::Send(n, to) => {
                    let src = lease.map_or([0; 4], |l| l.addr);
                    id += 1;
                    if let Some(p) = ip::udp(
                        &mut pkt,
                        (src, 68),
                        (to.unwrap_or([255; 4]), 67),
                        id,
                        &dh[..n],
                    ) {
                        sent_dhcp += 1;
                        if !send_sealed(
                            (chip, area, pause),
                            &mut pairwise,
                            &mut tx,
                            (&sta, &bss.bssid, &mut seq),
                            (&all, ccmp::snap::IPV4, &pkt[..p]),
                        ) {
                            let _ = writeln!(out, "  a DHCP message not sent");
                        }
                    }
                }
                dhcp::Do::Bound(l) => {
                    let bits = u32::from_be_bytes(l.mask).count_ones();
                    let a = l.addr;
                    let _ = writeln!(
                        out,
                        "  address {}.{}.{}.{}/{bits} in {} us ({sent_dhcp} DHCP messages sent)",
                        a[0],
                        a[1],
                        a[2],
                        a[3],
                        us_since(t0)
                    );
                    lease = Some(l);
                    // announced, and the gateway asked for
                    let mut b = [0u8; arp::LEN];
                    arp::Arp::announce(sta, l.addr).write(&mut b);
                    let _ = send_sealed(
                        (chip, area, pause),
                        &mut pairwise,
                        &mut tx,
                        (&sta, &bss.bssid, &mut seq),
                        (&all, ccmp::snap::ARP, &b),
                    );
                    if let Some(gw) = l.router {
                        arp::Arp::request(sta, l.addr, gw).write(&mut b);
                        let _ = send_sealed(
                            (chip, area, pause),
                            &mut pairwise,
                            &mut tx,
                            (&sta, &bss.bssid, &mut seq),
                            (&all, ccmp::snap::ARP, &b),
                        );
                    }
                }
                dhcp::Do::Failed(why) => {
                    let why = if why == dhcp::Why::NoAnswer {
                        "no answer"
                    } else {
                        "the lease ended"
                    };
                    let _ = writeln!(out, "  no address: {why}");
                    return;
                }
                dhcp::Do::Wait => {}
            }
            d = dhcp::Do::Wait;
            let _ = chip.tx_done(area, pause);
            let got = match chip.rx_take(rings.rx_desc(*next), pause) {
                Ok(Some(f)) => {
                    let got = chip.rx_frame(&f, buf, pause).unwrap_or(0);
                    let _ = chip.rx_give_back(&f, pause);
                    *next = (*next + 1) % rings.rx_n;
                    got
                }
                Ok(None) => {
                    d = c.on_tick(ms(), &mut dh);
                    pause();
                    continue;
                }
                Err(e) => {
                    let _ = writeln!(out, "  receive: {e:?}");
                    return;
                }
            };
            let fr = &mut buf[..got];
            let Some((da, sa)) = ccmp::from_ds(fr) else {
                continue;
            };
            if (da != sta && da != all) || sa != bss.bssid || fr[1] & 0x40 == 0 {
                continue;
            }
            let key = if da == sta { &mut pairwise } else { &mut group };
            let Ok(r) = key.open(fr) else {
                continue;
            };
            match ccmp::snap::parse(&fr[r]) {
                Some((ccmp::snap::ARP, a)) => {
                    let Some(a) = arp::Arp::parse(a) else {
                        continue;
                    };
                    let Some(l) = lease else {
                        continue;
                    };
                    if a.op == 2 && Some(a.spa) == l.router && a.tpa == l.addr {
                        let g = a.spa;
                        let m = a.sha;
                        let _ = writeln!(
                            out,
                            "  gateway {}.{}.{}.{} at {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                            g[0], g[1], g[2], g[3], m[0], m[1], m[2], m[3], m[4], m[5]
                        );
                        gw_mac = Some(m);
                        id += 1;
                        if let Some(p) =
                            ip::echo(&mut pkt, (l.addr, g), false, (0x5250, 1), id, b"RetroPane")
                            && send_sealed(
                                (chip, area, pause),
                                &mut pairwise,
                                &mut tx,
                                (&sta, &bss.bssid, &mut seq),
                                (&m, ccmp::snap::IPV4, &pkt[..p]),
                            )
                        {
                            ping_at = ms();
                        }
                    } else if let Some(ans) = a.answer(sta, l.addr) {
                        let mut b = [0u8; arp::LEN];
                        ans.write(&mut b);
                        let _ = send_sealed(
                            (chip, area, pause),
                            &mut pairwise,
                            &mut tx,
                            (&sta, &bss.bssid, &mut seq),
                            (&a.sha, ccmp::snap::ARP, &b),
                        );
                    }
                }
                Some((ccmp::snap::IPV4, p)) => {
                    let Ok(p) = ip::parse(p) else {
                        continue;
                    };
                    if let Ok((67, 68, m)) = ip::parse_udp(&p) {
                        d = c.on_packet(m, ms(), &mut dh);
                    } else if let (Ok((true, 0x5250, 1, b"RetroPane")), Some(l)) =
                        (ip::parse_echo(&p), lease)
                        && Some(p.src) == l.router
                    {
                        let _ = writeln!(
                            out,
                            "  ping to the gateway answered in {} ms",
                            ms() - ping_at
                        );
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    /// `payload` of `ethertype` to `da`, in a data frame sealed with `key`
    /// and sent; false if it wouldn't seal or go.
    fn send_sealed<B: rp_hal_api::RegisterBus>(
        (chip, area, pause): (&mut Window<B>, &mut rp_drv_acx100::TxArea, &mut dyn FnMut()),
        key: &mut ccmp::Key,
        tx: &mut [u8],
        (sta, bssid, seq): (&[u8; 6], &[u8; 6], &mut u16),
        (da, ethertype, payload): (&[u8; 6], u16, &[u8]),
    ) -> bool {
        *seq = (*seq + 1) & 0xFFF;
        let sealed = ccmp::to_ds(sta, bssid, da, *seq, ethertype, payload, tx)
            .and_then(|l| key.seal(tx, l).ok());
        match sealed {
            Some(l) => matches!(chip.tx_send(area, &tx[..l], 10, false, pause), Ok(true)),
            None => false,
        }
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

    /// Every transmitter the scan heard, by its address (the frame's
    /// second address): how many frames, on which channels, of which
    /// kinds, at which rates, and the first one's descriptor tail (R648,
    /// R650).
    struct Transmitters {
        a: [[u8; 6]; 16],
        n: [u16; 16],
        channels: [u16; 16],
        /// Bit `type * 16 + subtype` for each kind seen.
        kinds: [u64; 16],
        rates: [[u8; 2]; 16],
        tail: [[u8; 12]; 16],
        used: usize,
        /// Frames with no second address (ACK, CTS) and frames past the
        /// table.
        short: u32,
        over: u32,
    }

    impl Transmitters {
        fn new() -> Self {
            Self {
                a: [[0; 6]; 16],
                n: [0; 16],
                channels: [0; 16],
                kinds: [0; 16],
                rates: [[0xFF, 0]; 16],
                tail: [[0; 12]; 16],
                used: 0,
                short: 0,
                over: 0,
            }
        }

        fn note(&mut self, f: &[u8], channel: u8, d: &rp_drv_acx100::RxFrame) {
            if f.len() < 16 {
                self.short += 1;
                return;
            }
            let mut a = [0u8; 6];
            a.copy_from_slice(&f[10..16]);
            let i = match self.a[..self.used].iter().position(|x| *x == a) {
                Some(i) => i,
                None if self.used < self.a.len() => {
                    self.a[self.used] = a;
                    self.tail[self.used] = d.tail;
                    self.used += 1;
                    self.used - 1
                }
                None => {
                    self.over += 1;
                    return;
                }
            };
            self.n[i] = self.n[i].saturating_add(1);
            self.channels[i] |= 1 << channel;
            self.kinds[i] |= 1 << (((f[0] >> 2) & 3) * 16 + (f[0] >> 4));
            self.rates[i][0] = self.rates[i][0].min(d.rate);
            self.rates[i][1] = self.rates[i][1].max(d.rate);
        }

        fn report(&self, out: &mut impl Write) {
            let _ = writeln!(
                out,
                "  transmitters heard: {} (and {} frames without a sender, {} past the table)",
                self.used, self.short, self.over
            );
            for i in 0..self.used {
                let a = self.a[i];
                let _ = write!(
                    out,
                    "  tx {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} {} frames, channels",
                    a[0], a[1], a[2], a[3], a[4], a[5], self.n[i]
                );
                for c in 1..15 {
                    if self.channels[i] & 1 << c != 0 {
                        let _ = write!(out, " {c}");
                    }
                }
                let _ = write!(
                    out,
                    ", kinds {:012X}, rate {}-{}, tail",
                    self.kinds[i], self.rates[i][0], self.rates[i][1]
                );
                for b in self.tail[i] {
                    let _ = write!(out, " {b:02X}");
                }
                let _ = writeln!(out);
            }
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
