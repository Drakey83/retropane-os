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
/// The owner's own network to join, written by him alone (never in the
/// repository or a log): its name on the first line, its passphrase on
/// the second. Without it the image joins only the emulator's networks.
pub const NETWORK_FILE: &str = "RetroPane/wifi/network.txt";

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

    use super::{MAC_FILE, MARKER, NETWORK_FILE, RADIO_FILE};
    use rp_crypto::drbg::{self, Generator, Pool};
    use rp_hal_pxa27x::soc::irq;
    use rp_wlan::{KeyMgmt, Wpa2, Wpa3, sae};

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
    const STEPS: u32 = 11;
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
    /// SAE's join: two elliptic-curve exchanges in software on the way.
    const SAE_JOIN_MS: u32 = 6000;
    /// Room for [`NETWORK_FILE`] (a 32-byte name and a 63-character
    /// passphrase, with their line ends).
    const NET_ROOM: usize = 256;
    /// Source A's samples for the generator: 65,536 32 kHz ticks (2 s),
    /// 2,064 bits credited at half the measured rate, eight times
    /// ADR-0029's 256 (Claude's call: margin while the restart test,
    /// R651, is still to run).
    const NOISE_SAMPLES: u32 = 65_536;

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
    /// The firmware's messages taken so far (R652), each with the
    /// interrupt status read with it, under `when`.
    fn log_infos<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        chip: &mut Window<B>,
        when: &str,
    ) {
        let unread = chip.unread_max();
        let ([opened, sent], closed) = chip.gate_counts();
        let (n, last) = chip.infos();
        let _ = write!(
            out,
            "  ring unread at most {} us, gates opened {opened} (receive) {sent} (send), {closed} closed looks; firmware messages {when}: {n}",
            u64::from(unread) * 1_000_000 / u64::from(rt::TICK_HZ)
        );
        for i in last {
            let _ = write!(
                out,
                " [type {:#06X} status {:#06X} detail {:#06X} irq {:#06X}]",
                i.kind, i.status, i.detail, i.irq
            );
        }
        let _ = writeln!(out);
    }

    /// The owner's network can be joined: WPA3 or WPA2 (ADR-0029), or open
    /// (R652: his Axim set open for a moment proves our sends reach an
    /// access point with one open authentication, no keys in the way).
    fn joinable(b: &frame::Bss) -> bool {
        b.protection == Protection::Open
            || (b.protection == Protection::Rsn && (b.sae_ccmp || b.psk_ccmp))
    }

    /// What `b` offers, as the log names it (an open network was named
    /// "WPA2 only" before, wifistart-65 and -72).
    fn security(b: &frame::Bss) -> &'static str {
        match (b.protection, b.sae_ccmp, b.psk_ccmp) {
            (Protection::Open, _, _) => "open, no security",
            (Protection::Rsn, true, _) => "WPA3 offered",
            (Protection::Rsn, false, true) => "WPA2 only",
            _ => "a security this test can't join",
        }
    }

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
        let (Some(mut gpio_bus), Some((bus, table))) = (rt::take_gpio(), devices::take_cpld())
        else {
            let _ = writeln!(out, "GPIO or CPLD unavailable");
            rp_image::fail("GPIO or CPLD unavailable")
        };
        // R652: the CPU's pins as the image finds them (levels, directions,
        // functions: 0x00-0x70 and 0x100-0x12C), to set beside rp-wmwifi's
        // read under Windows Mobile's working Wi-Fi
        {
            use rp_hal_api::RegisterBus as _;
            for row in [0x00usize, 0x20, 0x40, 0x60, 0x100, 0x120] {
                let _ = write!(out, "  gpio {row:03X}:");
                for r in (row..row + 0x20).step_by(4) {
                    if row >= 0x100 && r > 0x12C {
                        break;
                    }
                    let _ = write!(out, " {:08X}", gpio_bus.read32(r));
                }
                let _ = writeln!(out);
            }
        }
        let mut gpio = Gpio::new(gpio_bus);
        let (cpld, _) = Cpld::adopt(bus, table);

        let _ = write!(out, "  cpld");
        for reg in [
            0x02usize, 0x10, 0x12, 0x14, 0x16, 0x18, 0x1A, 0x1C, 0x1E, 0x08,
        ] {
            let _ = write!(out, " {reg:02X}={:04X}", cpld.shadow(reg));
        }
        let _ = writeln!(out);
        // 1. Power as found: nothing is switched here.
        let _ = writeln!(out, "step 1 of {STEPS}: power as found");
        let all_on = POWER_BITS
            .iter()
            .all(|&(reg, bit)| cpld.shadow(reg) & bit != 0);
        let reset_high = gpio.read(WIFI_RESET);
        // the GPIO and CPLD aren't used past here: kept for the battery
        // meter (R655 (3)), with SSP1 for the touch chip
        let mut meter = if METER_ON {
            rt::take_ssp1().map(|ssp| Meter::new(gpio, cpld, ssp))
        } else {
            None
        };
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
        let (netf, rest) = rest.split_at_mut(NET_ROOM);
        let Some(back) = rp_hal_mem::bytes_as_words_mut(&mut rest[..BACK_WORDS * 4]) else {
            let _ = writeln!(out, "  scratch not word-aligned");
            finish()
        };
        // Both files in one card session: the controller is taken once.
        let (mac_len, radio_len, net_len) = read_files(
            MAC_FILE,
            file,
            RADIO_FILE,
            radio_file,
            (NETWORK_FILE, netf),
            fat,
        );
        let net = net_len.ok().and_then(|n| network(&netf[..n]));
        match net {
            Some((ssid, pass)) => {
                let _ = writeln!(
                    out,
                    "  {NETWORK_FILE}: \"{}\", a passphrase of {} characters",
                    core::str::from_utf8(ssid).unwrap_or("?"),
                    pass.len()
                );
            }
            None => {
                let _ = writeln!(out, "  {NETWORK_FILE}: none (the emulator's networks only)");
            }
        }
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
        // R656: the current-sense line reads only what the battery gives
        // (0 on the dock's power, wifistart-104's survey), so the measured
        // run goes on battery: the dock's power cable out (its USB cable
        // stays in) before the chip starts (the
        // screen is free here), back in at the end
        let on_battery = meter.as_mut().is_some_and(|m| {
            let _ = writeln!(
                out,
                "
  >>> UNPLUG THE DOCK'S POWER CABLE NOW, leave the USB in (the battery meter needs the X51v on battery) <<<
"
            );
            let ok = m.wait_cable(false, 90);
            let _ = writeln!(
                out,
                "  the dock's power {} (battery {} mV)",
                if ok {
                    "out: on battery"
                } else {
                    "still in after 90 s: measuring on it"
                },
                m.battery_mv()
            );
            ok
        });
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
        // R652: every line held in memory from here to the end ([`held`]):
        // a line cost 148 ms (screen, USB and card; wifistart-71, the card
        // already held), the receive ring went unread that long, and the
        // firmware restarted itself (wifistart-68: a line a round, round
        // 4; wifistart-69: a 150 ms pause a round and no line, round 5;
        // 160 rounds read without a pause, none)
        held(true);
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
        let mut target: Option<rp_drv_acx100::frame::Bss> = None;
        let (mut heard, mut other, mut next) = (0usize, 0u32, 0u16);
        // one buffer for received frames and the probes (the frame's 4 KiB)
        // the frame buffer off the stack (the stack rule: 1,400 bytes under
        // every step's frames)
        static BUF: rt::Slot<[u8; PROBE_LEN]> = rt::Slot::new();
        let Some(buf) = BUF.put_with(|| [0u8; PROBE_LEN]) else {
            finish()
        };
        let mut passive = 0;
        // the antennas measured before the scan, when the owner named a
        // network (rule 0: Windows Mobile sets them from its configuration
        // through setting 0x100B, `FUN_024ef8b8`/`FUN_024ef928`; ours are
        // picked by what this X51v hears)
        // ADR-0029's generator made before the radio listens: its two
        // seconds of sampling left the receive ring unserved on a busy
        // channel, and no join frame was sent after (wifistart-26)
        // our private address given to the chip, so the ACKs and answers
        // sent to it are taken (wifistart-33/34: never set, no join frame
        // acknowledged)
        match chip.station_id(sta, &mut pause) {
            Ok(()) => {
                let _ = writeln!(out, "  station address {sta:02X?} set");
            }
            Err(e) => {
                let _ = writeln!(out, "  station address refused: {e:?}");
            }
        }
        // R652: no receive filter. Set ([0010, 0E54]) the firmware stopped
        // within seconds in every run (wifistart-41..48: commands answered
        // with status 0, every descriptor left at 0x68, status 0x4000);
        // refused (run 40) it ran the whole step. The ring jam it was put
        // in for is fixed by `rx_unfill`.
        // the retry limits (settings 0x1005 and 0x1006, Windows Mobile's
        // `FUN_024f1d34`/`FUN_024f1d9c` from its configuration): the
        // chip's own gave a join frame up after one missed ACK
        // (wifistart-32: result 0x20, one ACK failure, each of 3); set to
        // 802.11's dot11ShortRetryLimit, 7, both read before and after
        // (setting 0x1010 = 1 tried, wifistart-54: no change; by acx-mac80211's
        // names it is the default WEP key, not the power, so left alone)
        for (ie, v) in [(0x1005u16, 7u8), (0x1006, 7)] {
            let mut q = [0u8; 6];
            q[..2].copy_from_slice(&ie.to_le_bytes());
            q[2..4].copy_from_slice(&2u16.to_le_bytes());
            let mut a = [0u32; 2];
            let was = chip
                .command(rp_drv_acx100::cmd::INTERROGATE, &q, &mut a, 100, &mut pause)
                .map(|()| a[1] & 0xFF);
            q[4] = v;
            let set = chip.command(rp_drv_acx100::cmd::CONFIGURE, &q, &mut [], 100, &mut pause);
            q[4] = 0;
            let now = chip
                .command(rp_drv_acx100::cmd::INTERROGATE, &q, &mut a, 100, &mut pause)
                .map(|()| a[1] & 0xFF);
            let _ = writeln!(
                out,
                "  setting {ie:#06X}: was {was:?}, set {v} {set:?}, reads {now:?}"
            );
        }
        let mut rng = None;
        if net.is_some() {
            rng = generator(&mut out);
            if rng.is_none() {
                finish()
            }
        }
        setup_step(&mut out, &mut chip, &mut pause);
        chip.watch_reads(rt::ticks);
        // R655 (1): the ring read only when the interrupt status says a
        // frame landed or a send finished (a register read), as Windows
        // Mobile reads it from its interrupt, not a descriptor read through
        // the slave port every 20 us
        chip.wait_for_interrupts(true);
        // R657: the chip's line out for what we serve, and the processor
        // sleeps on it (GPIO107, falling) between frames
        chip.interrupts_out(rp_drv_acx100::IRQ_WAKE);
        WAKE.with(|w| {
            if w.is_none() {
                *w = rt::take_gpio_irq(WIFI_IRQ, rt::Edge::Falling);
            }
        });
        // R652: a 40-round stress test ran here (wifistart-63..76): 160
        // rounds read without a pause never restarted the firmware, a
        // 148 ms pause a round did; with the lines held, clean every run.
        if let Some((ssid, _)) = net {
            target = antennas(
                &mut out,
                (&mut chip, &mut area, &rings, &mut next),
                &mut buf[..],
                (sta, ssid),
                &mut pause,
            );
        }
        let scan_t0 = rt::ticks();
        // Odd phases listen on a channel, even ones are skipped (R652);
        // the last sends the grown probe on channel 11 (R627's chained
        // blocks), naming the owner's network when he gave one.
        for phase in 1..=2 * CHANNELS + 1 {
            // the owner's network heard already: no scan (a scan's
            // channel changes left the radio taking and sending nothing,
            // wifistart-21..25, R652)
            if target.is_some() {
                break;
            }
            let channel = phase.div_ceil(2).min(CHANNELS);
            let mut us = DWELL_US;
            if phase <= 2 * CHANNELS && phase % 2 == 1 {
                // a refusal is logged with the mailbox's state (R652's
                // evidence) and tried once more, never the end
                let t = rt::ticks();
                let mut taken = chip.enable(channel, &mut pause);
                if taken.is_err() {
                    // the evidence first: where the mailbox stands, and
                    // whether "done" comes late (up to 20x the wait)
                    let (irq, head, came) = chip.mailbox_state(400_000, &mut pause);
                    let _ = writeln!(
                        out,
                        "  channel {channel}: the command not done after {} us: IRQ status {irq:#06X}, mailbox {head:#010X}, done {}",
                        us_since(t),
                        match came {
                            Some(_) => "came late",
                            None => "never came",
                        }
                    );
                    let _ = writeln!(out, "  ({} us in all)", us_since(t));
                    taken = chip.enable(channel, &mut pause);
                }
                if let Err(e) = taken {
                    let _ = writeln!(out, "  channel {channel} not taken: {e:?}, skipped");
                    continue;
                }
            } else if phase <= 2 * CHANNELS {
                // No probe between channels: a send just before a channel
                // change left the firmware taking no command at all (the
                // X51v 2026-12-09: 4 runs in 6 with a probe a channel, none
                // in 4 listening only; R652). Listening hears every
                // network that beacons at 1 Mbit/s.
                continue;
            } else {
                passive = heard;
                let _ = writeln!(
                    out,
                    "  listened on {CHANNELS} channels in {} us: {heard} networks, {other} other frames",
                    us_since(scan_t0)
                );
                // for the owner's network by name, when he gave one (a
                // hidden network answers only a probe that names it)
                let ask = net.map_or(&b""[..], |(n, _)| n);
                let Some(n) =
                    frame::probe_request(&sta, ask, &[0x82, 0x84, 0x8B, 0x96], 0, &mut buf[..])
                // its own size: padded to PROBE_LEN across chained blocks
                // the send never ended and the radio took and sent nothing
                // after it (wifistart-23: 0 frames, 8 sends stuck, R652)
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
                let got = chip.rx_frame(&f, &mut buf[..], &mut pause).unwrap_or(0);
                // R648: the buffer's header, read only for a network's
                // first beacon (below)
                let head = chip.rx_head(&f, &mut pause).unwrap_or([0; 12]);
                TX.with(|t| t.note(&buf[..got], channel, &f));
                match frame::parse_bss(&buf[..got]) {
                    Ok(b) if !TX.with(|t| t.first_heard(&b.bssid)) => {}
                    Ok(b) => {
                        heard += 1;
                        let ours = (b.name() == TEST_AP && b.protection == Protection::Open)
                            || (b.name() == TEST_WPA2
                                && b.protection == Protection::Rsn
                                && b.psk_ccmp);
                        let users = net.is_some_and(|(n, _)| b.name() == n && joinable(&b));
                        if (ours || users) && b.b_joins {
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
                            "  heard \"{name}\" {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} listening on {channel}: channel {}, {lock}, up to {} kbit/s{join}, level {} ({} dBm, provisional); R648: header +4..+8 {:02X?}, descriptor +2B {:02X} +2C {:02X}",
                            a[0],
                            a[1],
                            a[2],
                            a[3],
                            a[4],
                            a[5],
                            b.channel,
                            u32::from(b.top_rate) * 500,
                            f.signal,
                            rp_drv_acx100::level_dbm(f.signal),
                            &head[4..8],
                            f.tail[3],
                            f.tail[4],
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
        TX.with(|t| t.report(&mut out));

        // The owner's network unheard in the quick scan: listened for
        // alone, a second a channel (ten beacons), until it's heard (his
        // Axim on the Upstairs AP came through in 2 scans of 9 at one
        // interval a channel, the X51v 2026-12-09).
        if target.is_none()
            && let Some((ssid, _)) = net
        {
            target = listen_for(
                &mut out,
                (&mut chip, &mut area, &rings, &mut next),
                &mut buf[..],
                (sta, ssid),
                &mut pause,
            );
        }

        // 8. Joining (acx100.md "Joining"): JOIN, then open authentication
        // and association, the machine in `rp_drv_acx100::join`.
        let Some(bss) = target else {
            let _ = writeln!(out, "step 8 of {STEPS}: joining a test network");
            let _ = writeln!(out, "  no test network heard: nothing to join");
            finish()
        };
        let name = core::str::from_utf8(bss.name()).unwrap_or("?");
        let _ = writeln!(out, "step 8 of {STEPS}: joining {name}");
        // the owner's network: keys only from ADR-0029's generator
        let user = net.filter(|(n, _)| bss.name() == *n).map(|(_, p)| p);
        if user.is_none() {
            rng = None;
        }
        let join_t0 = rt::ticks();
        if let Err(e) = chip.join(&bss, &mut pause) {
            let _ = writeln!(out, "  JOIN not taken: {e:?}");
            finish()
        }
        let sae_with = user.filter(|_| bss.sae_ccmp).zip(rng.as_mut());
        let (joined, sae_pmk) = join_step(
            &mut out,
            (&mut chip, &mut area, &rings, &mut next),
            &mut buf[..],
            &mut pause,
            (sta, &bss),
            join_t0,
            sae_with,
            None,
        );

        let _ = writeln!(
            out,
            "  frames given back unread to keep commands off a full ring: {}",
            chip.rx_dropped()
        );
        log_infos(&mut out, &mut chip, "by the join's end");
        // R652: the chip's whole memory was read here (wifistart-60..73)
        // to diff with Windows Mobile's; its findings are in acx100.md, and
        // it held up the 4-way handshake's first message, so it's out.

        // 9. The keys (WPA2-Personal's 4-way handshake, `rp_wlan`), then a
        // frame sealed each way with CCMP and one from the group key.
        let _ = writeln!(out, "step 9 of {STEPS}: the keys and a sealed frame");
        if !joined {
            let _ = writeln!(out, "  not joined: nothing to agree");
            finish()
        }
        if bss.protection != Protection::Rsn {
            let _ = writeln!(out, "  open network: no keys, nothing sealed");
            open_steps(
                &mut out,
                (&mut chip, &mut area, &rings, &mut next),
                &mut buf[..],
                &mut pause,
                (sta, &bss),
            );
            measures(
                &mut out,
                (&mut chip, &mut area, &rings, &mut next),
                &mut buf[..],
                &mut pause,
                (sta, &bss),
                &mut meter,
            );
            chip.interrupts_out(0);
            out.release();
            if on_battery && let Some(m) = meter.as_mut() {
                let _ = writeln!(
                    out,
                    "
  >>> PLUG THE DOCK'S POWER CABLE BACK IN NOW <<<
"
                );
                let back_in = m.wait_cable(true, 180);
                let _ = writeln!(out, "  the dock's power back: {back_in}");
            }
            finish()
        }
        // the network key: SAE's, the owner's passphrase's, or the
        // emulator's test passphrase's
        let key_t0 = rt::ticks();
        let pmk = sae_pmk
            .map(|k| k.0)
            .or_else(|| rp_crypto::wpa::psk(user.unwrap_or(TEST_PASS), bss.name()));
        let Some(pmk) = pmk else {
            let _ = writeln!(out, "  the passphrase refused");
            finish()
        };
        let pmk_us = us_since(key_t0);
        let snonce = rng.as_mut().map_or(TEST_SNONCE, Generator::bytes32);
        let secret = Secret {
            pmk,
            pmk_us,
            snonce,
            wpa3: sae_pmk.is_some(),
            real: user.is_some(),
        };
        keys_on(
            &mut out,
            (&mut chip, &mut area, &rings, &mut next),
            &mut buf[..],
            &mut pause,
            (sta, &bss),
            secret,
        );
        // R655 (3, 6, 5): power save, the sends, PMF's SA Query
        measures(
            &mut out,
            (&mut chip, &mut area, &rings, &mut next),
            &mut buf[..],
            &mut pause,
            (sta, &bss),
            &mut meter,
        );
        // 11. R655 (4): the firmware stopped on purpose, then back and
        // rejoined from the kept keys, timed
        if let Some(keys) = sae_pmk {
            restart_and_rejoin(
                &mut out,
                &mut chip,
                (&mac, &radio, back),
                &mut buf[..],
                &mut pause,
                (sta, &bss),
                keys,
                (user, rng.as_mut()),
            );
        }
        // the passphrase wiped after its last use (step 11's SAE fallback)
        netf.fill(0);
        // the chip's line quiet again before the loader takes over
        chip.interrupts_out(0);
        out.release();
        if on_battery && let Some(m) = meter.as_mut() {
            let _ = writeln!(
                out,
                "
  >>> PLUG THE DOCK'S POWER CABLE BACK IN NOW <<<
"
            );
            let back_in = m.wait_cable(true, 180);
            let _ = writeln!(out, "  the dock's power back: {back_in}");
        }
        finish()
    }

    /// Steps 9 to 11 in their own frame (the stack rule: the keys held
    /// across step 11 would put `main`'s at 4 KiB).
    #[inline(never)]
    fn keys_on<B: rp_hal_api::RegisterBus>(
        out: &mut Tee<'_, '_>,
        (chip, area, rings, next): (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        buf: &mut [u8],
        pause: &mut dyn FnMut(),
        (sta, bss): ([u8; 6], &frame::Bss),
        secret: Secret,
    ) {
        let addr = sealed_steps(
            out,
            (chip, area, rings, next),
            buf,
            pause,
            (sta, bss),
            secret,
            (None, None),
        );
        // kept for step 11 off the stack (called from `main`, so its
        // rejoin's frames don't stack on this one's: wifistart-93 reached
        // 15,644 of 16,384 bytes)
        if let Some((Some(a), pairwise, group)) = addr {
            KEPT.with(|k| *k = Some((a, pairwise, group)));
        }
    }

    /// Step 11 (R655 (4)): the firmware stopped on purpose (the ring left
    /// unread 400 ms: it restarts itself past ~150 ms, R652), then brought
    /// back and rejoined from the kept SAE key, every phase timed.
    /// Windows Mobile and Linux's acx reset the card and join from the
    /// start (scan, SAE or PSK, 4-way, DHCP discover); ours reloads only
    /// the chip, JOINs the channel it knows, skips SAE with the PMKID
    /// (`Join::start_cached`), and asks DHCP for the address it had (one
    /// request, no discover). An access point that dropped the PMKID gets
    /// SAE after all.
    #[inline(never)]
    fn restart_and_rejoin<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        chip: &mut Window<B>,
        (mac, radio, back): (&Image<'_>, &Image<'_>, &mut [u32]),
        buf: &mut [u8],
        pause: &mut dyn FnMut(),
        (sta, bss): ([u8; 6], &frame::Bss),
        (pmk, pmkid): ([u8; 32], [u8; 16]),
        (pass, mut rng): (Option<&[u8]>, Option<&mut Generator>),
    ) {
        // the keys stay in `KEPT` until `resume` takes them (the stack
        // rule: two CCMP keys, ~700 B, out of this frame)
        let Some(addr) = KEPT.with(|k| k.as_ref().map(|x| x.0)) else {
            return;
        };
        let _ = writeln!(
            out,
            "step 11 of {STEPS}: the firmware stopped, then back and rejoined"
        );
        let t = rt::ticks();
        while us_since(t) < 400_000 {
            rt::check_in();
        }
        let st = chip.read(rp_drv_acx100::reg::IRQ_STATUS);
        let _ = writeln!(
            out,
            "  the ring left unread 400 ms: status {st:#06X} ({})",
            if st & 0x4000 != 0 {
                "the firmware restarted itself"
            } else {
                "still up"
            }
        );
        let t0 = rt::ticks();
        let Some((rings, back_us)) = reload(out, chip, (mac, radio, back), pause, sta, t0) else {
            return;
        };
        let mut area = rp_drv_acx100::TxArea::new(&rings);
        let mut next = 0u16;
        // the transmitter and receiver on, on the channel kept (the first
        // bring-up does it in its probes; JOIN alone sent nothing,
        // wifistart-83)
        if let Err(e) = chip.enable(bss.channel, pause) {
            let _ = writeln!(out, "  channel {} not taken: {e:?}", bss.channel);
            return;
        }
        if let Err(e) = chip.join(bss, pause) {
            let _ = writeln!(out, "  JOIN not taken: {e:?}");
            return;
        }
        // first, no rejoin at all: the keys and their packet numbers live
        // on the host, so the association survived the chip's restart; the
        // address asked for again (one request) proves it
        let resumed = resume(
            out,
            (chip, &mut area, &rings, &mut next),
            buf,
            pause,
            (sta, bss),
            addr,
        );
        if resumed == Some(addr) {
            let _ = writeln!(
                out,
                "  resumed with no handshake at all: the chip back in {} ms, the address confirmed and the gateway pinged at {} ms",
                back_us / 1000,
                us_since(t0) / 1000
            );
            return;
        }
        let _ = writeln!(
            out,
            "  not resumed ({resumed:?}): a rejoin from the kept key"
        );
        let join_t0 = rt::ticks();
        let (mut joined, _) = join_step(
            out,
            (chip, &mut area, &rings, &mut next),
            buf,
            pause,
            (sta, bss),
            join_t0,
            None,
            Some(pmkid),
        );
        let mut keys = (pmk, Some(pmkid));
        if !joined {
            // the access point no longer holds the PMKID: SAE after all
            let _ = writeln!(out, "  the kept key refused: SAE again");
            let with = pass.zip(rng.as_deref_mut());
            let (j, k) = join_step(
                out,
                (chip, &mut area, &rings, &mut next),
                buf,
                pause,
                (sta, bss),
                rt::ticks(),
                with,
                None,
            );
            joined = j;
            if let Some((p, _)) = k {
                keys = (p, None);
            }
        }
        if !joined {
            let _ = writeln!(out, "  not rejoined");
            return;
        }
        let joined_us = us_since(t0);
        let back_addr = seal_again(
            out,
            (chip, &mut area, &rings, &mut next),
            buf,
            pause,
            (sta, bss),
            (keys, pmkid),
            rng.map_or(TEST_SNONCE, |g| g.bytes32()),
            addr,
        );
        let _ = writeln!(
            out,
            "  rejoined: the chip {} ms, associated at {} ms, address {:?} at {} ms (the same: {})",
            back_us / 1000,
            joined_us / 1000,
            back_addr,
            us_since(t0) / 1000,
            back_addr == Some(addr)
        );
    }

    /// Step 11 after the rejoin: the 4-way handshake again with the key
    /// the rejoin holds, in its own frame (the stack rule: its secret and
    /// RSN element stay out of the rejoin's frame under SAE); the address
    /// asked for again.
    #[inline(never)]
    fn seal_again<B: rp_hal_api::RegisterBus>(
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
        (keys, pmkid): (([u8; 32], Option<[u8; 16]>), [u8; 16]),
        snonce: [u8; 32],
        addr: [u8; 4],
    ) -> Option<[u8; 4]> {
        let cached = frame::sta_rsn_sae_cached(&pmkid);
        let secret = Secret {
            pmk: keys.0,
            pmk_us: 0,
            snonce,
            wpa3: true,
            real: true,
        };
        sealed_steps(
            out,
            (chip, area, rings, next),
            buf,
            pause,
            (sta, bss),
            secret,
            (keys.1.map(|_| &cached[..]), Some(addr)),
        )
        .and_then(|r| r.0)
    }

    /// Step 10 on an open network: the address and a ping with nothing
    /// sealed (the measures after it run as on a protected one); kept as
    /// step 10's are.
    #[inline(never)]
    fn open_steps<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        link: (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        buf: &mut [u8],
        pause: &mut dyn FnMut(),
        at: ([u8; 6], &frame::Bss),
    ) {
        let _ = writeln!(out, "step 10 of {STEPS}: an address and a ping (open)");
        if let (Some(a), p, g) =
            address_and_ping(out, link, buf, pause, at, (Lk::Open, Lk::Open), None)
        {
            KEPT.with(|k| *k = Some((a, p, g)));
        }
    }

    /// Step 11's resume: the kept keys taken from `KEPT` here, in their
    /// own frame, and the address asked for again under them (one DHCP
    /// request, the gateway pinged); the address it got.
    #[inline(never)]
    fn resume<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        link: (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        buf: &mut [u8],
        pause: &mut dyn FnMut(),
        at: ([u8; 6], &frame::Bss),
        addr: [u8; 4],
    ) -> Option<[u8; 4]> {
        let (_, p, g) = KEPT.with(Option::take)?;
        address_and_ping(out, link, buf, pause, at, (p, g), Some(addr)).0
    }

    /// Step 11's reload: the firmware, the radio image, the memory map and
    /// the settings, in its own frame (the stack rule: its inlined loads
    /// would otherwise sit under the SAE fallback's frames). The rings
    /// and the time taken.
    #[inline(never)]
    fn reload<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        chip: &mut Window<B>,
        (mac, radio, back): (&Image<'_>, &Image<'_>, &mut [u32]),
        pause: &mut dyn FnMut(),
        sta: [u8; 6],
        t0: u32,
    ) -> Option<(rp_drv_acx100::Rings, u64)> {
        let up = chip
            .start(mac, back, pause)
            .and_then(|()| chip.memory_map(pause))
            .and_then(|map| chip.upload_radio(map.code_end, radio, back, pause))
            .and_then(|()| chip.bring_up(pause));
        let rings = match up {
            Ok(r) => r,
            Err(e) => {
                let _ = writeln!(out, "  not back: {e:?} after {} us", us_since(t0));
                return None;
            }
        };
        let _ = chip.station_id(sta, pause);
        for ie in [0x1005u16, 0x1006] {
            let mut q = [0u8; 6];
            q[..2].copy_from_slice(&ie.to_le_bytes());
            q[2..4].copy_from_slice(&2u16.to_le_bytes());
            q[4] = 7;
            let _ = chip.command(rp_drv_acx100::cmd::CONFIGURE, &q, &mut [], 100, pause);
        }
        setup_step(out, chip, pause);
        chip.watch_reads(rt::ticks);
        chip.wait_for_interrupts(true);
        // R657: the chip's line out for what we serve, and the processor
        // sleeps on it (GPIO107, falling) between frames
        chip.interrupts_out(rp_drv_acx100::IRQ_WAKE);
        WAKE.with(|w| {
            if w.is_none() {
                *w = rt::take_gpio_irq(WIFI_IRQ, rt::Edge::Falling);
            }
        });
        let back_us = us_since(t0);
        let _ = writeln!(
            out,
            "  the chip back (firmware, radio, memory, settings) in {back_us} us"
        );
        Some((rings, back_us))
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
        sae_with: Option<(&[u8], &mut Generator)>,
        cached: Option<[u8; 16]>,
    ) -> (bool, Option<([u8; 32], [u8; 16])>) {
        let name = core::str::from_utf8(bss.name()).unwrap_or("?");
        // ms since the join began (never across the tick counter's wrap)
        let ms = || (us_since(join_t0) / 1000) as u32;
        let mut req = [0u8; 256];
        let mut commit: Option<sae::Commit> = None;
        let mut exchange: Option<sae::Exchange> = None;
        let mut pmk: Option<([u8; 32], [u8; 16])> = None;
        let limit = if sae_with.is_some() {
            SAE_JOIN_MS
        } else {
            JOIN_MS
        };
        let (mut j, mut d) = match (cached, sae_with) {
            (Some(id), _) => {
                let _ = writeln!(
                    out,
                    "  rejoining from the kept SAE key (PMKID {:02X?}..): no SAE",
                    &id[..4]
                );
                Join::start_cached(sta, *bss, ms(), id, &mut req)
            }
            (None, Some((pass, rng))) => {
                let t = rt::ticks();
                let Some((c, body)) = sae_commit(pass, rng, sta, bss) else {
                    let _ = writeln!(out, "  SAE: no password element found");
                    return (false, None);
                };
                commit = Some(c);
                let _ = writeln!(
                    out,
                    "  SAE ({}): our commit made in {} us",
                    if bss.h2e {
                        "hash to element"
                    } else {
                        "hunting and pecking"
                    },
                    us_since(t)
                );
                Join::start_sae(sta, *bss, ms(), &body, &mut req)
            }
            (None, None) => Join::start(sta, *bss, ms(), &mut req),
        };
        let mut sent = 0u32;
        let mut waiting = false;
        let mut joined = false;
        let mut last = 0usize;
        let start_ms = ms();
        loop {
            match d {
                Do::Send(n) => match chip.tx_send(area, &req[..n], 10, false, pause) {
                    Ok(true) => {
                        if sent == 0 {
                            let _ = writeln!(
                                out,
                                "  request header: {:02X?} (the AP {:02X?}, us {:02X?}), {n} bytes",
                                &req[..n.min(24)],
                                bss.bssid,
                                sta
                            );
                        }
                        sent += 1;
                        waiting = true;
                    }
                    other => {
                        let _ = writeln!(out, "  request not sent: {other:?}");
                        finish()
                    }
                },
                Do::Joined(aid) => {
                    AID.with(|a| *a = aid);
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
                // the access point's commit: checked, our confirms made
                Do::SaeCommit => {
                    let t = rt::ticks();
                    let peer = buf
                        .get(frame::AUTH_BODY..last)
                        .and_then(|b| b.get(..sae::COMMIT_LEN));
                    d = match (commit.as_ref(), peer) {
                        (Some(c), Some(p)) => match sae_answer(c, p) {
                            Ok((x, confirms)) => {
                                exchange = Some(x);
                                let _ = writeln!(
                                    out,
                                    "  SAE: the access point's commit checked, our confirm made in {} us",
                                    us_since(t)
                                );
                                j.confirm(&confirms, ms(), &mut req)
                            }
                            Err(e) => {
                                let _ = writeln!(
                                    out,
                                    "  SAE: the access point's commit refused: {e:?}"
                                );
                                j.sae_failed()
                            }
                        },
                        _ => j.sae_failed(),
                    };
                    continue;
                }
                // the access point's confirm: checked, the network key ours
                Do::SaeConfirm => {
                    let peer = buf
                        .get(frame::AUTH_BODY..last)
                        .and_then(|b| b.get(..sae::CONFIRM_LEN));
                    d = match (exchange.as_ref(), peer) {
                        (Some(x), Some(p)) => match sae_accept(x, p) {
                            Ok(k) => {
                                pmk = Some((k.pmk, k.pmkid));
                                let _ = writeln!(
                                    out,
                                    "  SAE: the access point's confirm checked: both sides hold the password, the network key agreed"
                                );
                                j.accepted(ms(), &mut req)
                            }
                            Err(e) => {
                                let _ = writeln!(
                                    out,
                                    "  SAE: the access point's confirm refused: {e:?}"
                                );
                                j.sae_failed()
                            }
                        },
                        _ => j.sae_failed(),
                    };
                    continue;
                }
            }
            if ms().wrapping_sub(start_ms) > limit {
                let _ = writeln!(out, "  no answer in {limit} ms: {:?}", j.state());
                break;
            }
            if waiting {
                match chip.tx_done(area, pause) {
                    Ok(Some(r)) => {
                        waiting = false;
                        let _ = writeln!(
                            out,
                            "  request {sent} sent: result {:02X?}, rate {}, at {} ms, {:?}",
                            r.result,
                            r.rate,
                            ms(),
                            j.state()
                        );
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
                    last = got;
                    // what the access point sent us, by kind (the
                    // evidence when a join gets no answer)
                    if got >= 24 && buf[10..16] == bss.bssid && buf[4..10] == sta {
                        let _ = writeln!(
                            out,
                            "  from the access point: frame {:#04X}, {got} bytes, at {} ms",
                            buf[0],
                            ms()
                        );
                    }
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
        (joined, pmk.filter(|_| joined))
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
        secret: Secret,
        (our_rsn, prev): (Option<&[u8]>, Option<[u8; 4]>),
    ) -> Option<(Option<[u8; 4]>, Lk, Lk)> {
        let keys = if secret.wpa3 {
            keys_and_seal::<B, Wpa3>(
                out,
                (chip, area, rings, next),
                buf,
                pause,
                (sta, bss),
                &secret,
                our_rsn.unwrap_or(&frame::STA_RSN_SAE),
            )
        } else {
            keys_and_seal::<B, Wpa2>(
                out,
                (chip, area, rings, next),
                buf,
                pause,
                (sta, bss),
                &secret,
                &frame::STA_RSN,
            )
        };
        let keys = keys.map(|(p, g)| (Lk::Ccmp(p), Lk::Ccmp(g)))?;
        // 10. An address (DHCP, `rp_net`), the gateway (ARP) and a ping,
        // every frame sealed.
        let _ = writeln!(out, "step 10 of {STEPS}: an address and a ping");
        let (addr, pairwise, group) = address_and_ping(
            out,
            (chip, area, rings, next),
            buf,
            pause,
            (sta, bss),
            keys,
            prev,
        );
        Some((addr, pairwise, group))
    }

    /// Step 9: WPA2-Personal's 4-way handshake (`rp_wlan`) with the
    /// network joined, then a frame sealed each way with CCMP and one from
    /// the group key. Its own frame, so `main`'s stays under 4 KiB (the
    /// stack rule).
    #[inline(never)]
    fn keys_and_seal<B: rp_hal_api::RegisterBus, K: KeyMgmt>(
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
        secret: &Secret,
        our_rsn: &[u8],
    ) -> Option<(ccmp::Key, ccmp::Key)> {
        let key_t0 = rt::ticks();
        let pmk_us = secret.pmk_us;
        let mut hs: Handshake<'_, K> = Handshake::with(
            secret.pmk,
            bss.bssid,
            sta,
            secret.snonce,
            our_rsn,
            bss.rsn(),
        );
        // message 2 is the longest answer: 99 bytes and our 22-byte RSN
        // element; its data frame 24 + 8 more (the stack rule: main's
        // frame under 4 KiB)
        // (a cached rejoin's element is 18 bytes longer: its PMKID)
        let mut eapol = [0u8; 160];
        let mut tx = [0u8; 192];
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
            let Some((da, ap)) = ccmp::from_ds(fr) else {
                skipped += 1;
                continue;
            };
            if (da != sta && da != all) || ap != bss.bssid {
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
                    // a real network: the keys agreed and message 4 sent
                    // is this step's end (no test ping to answer)
                    if secret.real && hs.done() && m > 0 {
                        let _ = writeln!(
                            out,
                            "  message 4 sent: {} keys in place, every frame from here sealed",
                            if K::PMF_REQUIRED {
                                "WPA3-Personal's"
                            } else {
                                "WPA2-Personal's"
                            }
                        );
                        return pairwise.zip(group);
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
        (mut pairwise, mut group): (Lk, Lk),
        prev: Option<[u8; 4]>,
    ) -> (Option<[u8; 4]>, Lk, Lk) {
        use rp_net::{arp, dhcp, ip};
        // a resume asks for the address it had: answered in tens of ms
        // (wifistart-85..90), so 1.5 s before the rejoin
        let limit_ms = if prev.is_some() { 1500 } else { 6000 };
        // R655 (5): an SA Query of ours under way after an unprotected
        // deauthentication: (transaction, first sent, last sent) in ms
        let mut sa_pending: Option<(u16, u64, u64)> = None;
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
        RATE.with(|r| {
            *r = Some(rp_drv_acx100::ratectl::RateCtl::new(
                bss.rates,
                bss.cap & 0x20 != 0,
                xid,
            ));
        });
        let (mut c, mut d) = dhcp::Client::start(sta, xid, prev, ms(), &mut dh);
        let mut lease: Option<dhcp::Lease> = None;
        let mut gw_mac: Option<[u8; 6]> = None;
        let mut sent_dhcp = 0u32;
        let mut ping_at = 0u64;
        // R652: what came from the access point and how our sends ended,
        // for a step that times out (wifistart-74: DHCP unanswered):
        // [from the AP to us, broadcast, in the clear, opened, refused]
        // and [sends finished, of them with a nonzero result]
        let (mut rx_n, mut tx_n, mut tx_last) = ([0u32; 5], [0u32; 2], [0u8; 4]);
        // every frame taken, and those the access point sent (the last's
        // frame control)
        let (mut any_n, mut any_fc) = ([0u32; 3], 0u16);
        let mut kinds = [(0u16, 0u32); 10];
        loop {
            // 802.11-2020 11.13: retried every 201 TU, the link given up
            // after 1000 TU unanswered
            if let Some((id, first, last)) = sa_pending {
                if ms() - first > 1024 {
                    let _ = writeln!(
                        out,
                        "  SA Query {id:#06X} unanswered in 1 s: the network let us go"
                    );
                    return (None, pairwise, group);
                }
                if ms() - last > 206 {
                    sa_pending = Some((id, first, ms()));
                    let _ = sa_query_out(
                        (chip, area, pause),
                        &mut pairwise,
                        &mut tx,
                        (&sta, bss, &mut seq),
                        (false, id),
                    );
                }
            }
            if ms() > limit_ms {
                let stage = match c.state() {
                    dhcp::State::Selecting { .. } => "selecting",
                    dhcp::State::Requesting { .. } => "requesting",
                    dhcp::State::Rebooting { .. } => "rebooting",
                    dhcp::State::Bound { .. } => "bound",
                    dhcp::State::Failed(_) => "failed",
                };
                let _ = writeln!(
                    out,
                    "  no end in {limit_ms} ms: DHCP {stage}, gateway found {}, {sent_dhcp} DHCP messages; from the access point: {} to us, {} broadcast, {} in the clear, {} opened, {} refused; sends: {} finished, {} with a nonzero result (last {tx_last:02X?}); frames taken {}, from the access point {} (last frame control {any_fc:#06X}, kinds {kinds:04X?}), protected from anyone {}",
                    gw_mac.is_some(),
                    rx_n[0],
                    rx_n[1],
                    rx_n[2],
                    rx_n[3],
                    rx_n[4],
                    tx_n[0],
                    tx_n[1],
                    any_n[0],
                    any_n[1],
                    any_n[2]
                );
                return (lease.map(|l| l.addr), pairwise, group);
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
                    return (lease.map(|l| l.addr), pairwise, group);
                }
                dhcp::Do::Wait => {}
            }
            d = dhcp::Do::Wait;
            if let Ok(Some(t)) = chip.tx_done(area, pause) {
                rate_done(&t);
                tx_n[0] += 1;
                if t.result != [0; 4] {
                    tx_n[1] += 1;
                }
                tx_last = t.result;
            }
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
                    return (lease.map(|l| l.addr), pairwise, group);
                }
            };
            let fr = &mut buf[..got];
            any_n[0] += 1;
            if got >= 16 && fr[10..16] == bss.bssid {
                any_n[1] += 1;
                any_fc = u16::from_le_bytes([fr[0], fr[1]]);
                // the kinds the access point sent: frame control (type,
                // subtype, direction and protected bits), counted
                let k = any_fc & 0x43FC;
                if let Some(e) = kinds.iter_mut().find(|e| e.1 > 0 && e.0 == k) {
                    e.1 += 1;
                } else if let Some(e) = kinds.iter_mut().find(|e| e.1 == 0) {
                    *e = (k, 1);
                }
            }
            if got >= 2 && fr[1] & 0x40 != 0 {
                any_n[2] += 1;
            }
            // R655 (5): a deauthentication or disassociation from the
            // network obeyed only when it opens under the pairwise key (PMF:
            // a forged one is ignored, wifistart-93's real one ends the step)
            if got >= 24
                && matches!(fr[0], 0xA0 | 0xC0)
                && fr[4..10] == sta
                && fr[10..16] == bss.bssid
            {
                if fr[1] & 0x40 != 0
                    && let Ok(r) = pairwise.open(fr)
                {
                    let _ = writeln!(
                        out,
                        "  the network let us go (reason {:02X?}, its frame proven)",
                        &fr[r]
                    );
                    return (None, pairwise, group);
                }
                // an open network has nothing to prove a frame with: obeyed
                if !pairwise.sealed() {
                    let _ = writeln!(out, "  the network let us go (an open network)");
                    return (None, pairwise, group);
                }
                // unprotected: perhaps forged; the network asked (SA Query)
                if sa_pending.is_none() {
                    let id = ms() as u16 | 1;
                    sa_pending = Some((id, ms(), ms()));
                    let ok = sa_query_out(
                        (chip, area, pause),
                        &mut pairwise,
                        &mut tx,
                        (&sta, bss, &mut seq),
                        (false, id),
                    );
                    let _ = writeln!(
                        out,
                        "  an unprotected deauthentication: not obeyed; SA Query {id:#06X} sent ({ok})"
                    );
                }
                continue;
            }
            if let Some((true, q)) = sa_query_in(fr, &sta, bss, &mut pairwise)
                && sa_pending.is_some_and(|p| p.0 == q)
            {
                sa_pending = None;
                let _ = writeln!(
                    out,
                    "  SA Query {q:#06X} answered: the deauthentication was forged, the link kept"
                );
                continue;
            }
            // R655 (5): the access point's SA Query answered
            if let Some((false, q)) = sa_query_in(fr, &sta, bss, &mut pairwise) {
                let ok = sa_query_out(
                    (chip, area, pause),
                    &mut pairwise,
                    &mut tx,
                    (&sta, bss, &mut seq),
                    (true, q),
                );
                let _ = writeln!(out, "  the access point's SA Query {q:#06X} answered: {ok}");
                continue;
            }
            let Some((da, ap)) = ccmp::from_ds(fr) else {
                continue;
            };
            if (da != sta && da != all) || ap != bss.bssid {
                continue;
            }
            rx_n[usize::from(da != sta)] += 1;
            if fr[1] & 0x40 == 0 && pairwise.sealed() {
                rx_n[2] += 1;
                continue;
            }
            let key = if da == sta { &mut pairwise } else { &mut group };
            let Ok(r) = key.open(fr) else {
                rx_n[4] += 1;
                continue;
            };
            rx_n[3] += 1;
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
                        // R655 (2, 3, 5, 6): the first join's gateway, for
                        // the measures `main` runs next
                        if prev.is_none()
                            && let (Some(g), Some(m)) = (l.router, gw_mac)
                        {
                            GW.with(|x| *x = Some((g, m)));
                        }
                        return (lease.map(|l| l.addr), pairwise, group);
                    }
                }
                _ => {}
            }
        }
    }

    /// R655 (3, 6, 5) after step 10, in their own frame with step 10's keys
    /// and gateway: the firmware's power save (with the battery's current
    /// if the meter is on), the sends measured, then PMF's SA Query (last:
    /// it ends the association on purpose).
    #[inline(never)]
    fn measures<B: rp_hal_api::RegisterBus>(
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
        meter: &mut Option<Meter>,
    ) {
        let (Some((a, mut p, mut g)), Some((gw, gw_mac))) =
            (KEPT.with(Option::take), GW.with(Option::take))
        else {
            return;
        };
        let mut seq = 1500u16;
        ps_step(
            out,
            (chip, area, rings, next),
            pause,
            (sta, bss),
            (&mut p, &mut g),
            (a, gw, gw_mac),
            &mut seq,
            meter,
        );
        burst(
            out,
            (chip, area, rings, next),
            pause,
            (sta, bss),
            &mut p,
            (a, gw, gw_mac),
            &mut seq,
            meter,
        );
        if p.sealed() {
            rx_filter_other(out, chip, pause);
            // R660: what each filter costs, 2 s each (frames taken, from
            // other networks, to other stations); the last one stays set
            // for the SA Query step
            for (label, w) in [
                ("ours (2810/0F79)", [0x2810u16, 0x0F79u16]),
                ("promiscuous (2818/0F79)", [0x2818, 0x0F79]),
                (
                    "promiscuous, our network only (2838/0F79)",
                    [0x2838, 0x0F79],
                ),
            ] {
                filter_cost(
                    out,
                    (chip, area, rings, next),
                    buf,
                    pause,
                    (sta, bss),
                    label,
                    w,
                );
            }
            // the action window (Claude's call): promiscuous on our
            // network only, opened just for the SA Query exchanges, which
            // only our own query or association starts; then ours again
            let f = chip.rx_config(rp_drv_acx100::scan::ACTION_WINDOW, pause);
            let _ = writeln!(out, "  the action window opened: {f:?}");
            sa_query_step(
                out,
                (chip, area, rings, next),
                buf,
                pause,
                (sta, bss),
                &mut p,
            );
            let f = chip.rx_config(rp_drv_acx100::scan::RX_FILTER, pause);
            let _ = writeln!(out, "  the action window closed: {f:?}");
        }
        if let Some(m) = meter {
            let _ = writeln!(
                out,
                "  the AUX mux surveyed (setting, raw as Dell reads it 0xE4, raw with the 2.5 V reference 0xE7): {:?}",
                m.survey()
            );
            let (was, vbat, temp0) = m.last;
            let _ = writeln!(
                out,
                "  the meter: CPLD 0x1E low bits found {was:#X}; raw VBAT {vbat}, TEMP0 {temp0} (the link's check: both non-zero on a working link)"
            );
        }
        KEPT.with(|k| *k = Some((a, p, g)));
    }

    /// R658 (b): the firmware's doze state read from chip memory (its
    /// option handler `FUN_000065ec` and the routines it calls, through
    /// REA): the flags at `0x9E08` (`0x9E09` is `FUN_00000ee8`'s), the
    /// doze block at `0x9E0C` (its mode byte, and at `+2` the state
    /// `FUN_0000228c` steps through 2-4 and clears), the host's receive
    /// word at `0x9F08`, and the MAC's receive control `0xFFFF01C8`
    /// (bit `0x10` cleared by the doze routine `FUN_00001f88`).
    #[inline(never)]
    fn doze_state<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        chip: &mut Window<B>,
        pause: &mut dyn FnMut(),
        label: &str,
    ) {
        let mut a = [0u32; 2];
        let mut h = [0u32; 1];
        let mut r = [0u32; 1];
        let ra = chip.read_mem(0x9E08, &mut a, pause);
        let rh = chip.read_mem(0x9F08, &mut h, pause);
        let rr = chip.read_mem(0xFFFF_01C8, &mut r, pause);
        let _ = writeln!(
            out,
            "  {label}: the firmware's doze: 9E08 {:08X} 9E0C {:08X} ({ra:?}); host word 9F08 {:08X} ({rh:?}); receive control FFFF01C8 {:08X} ({rr:?})",
            a[0], a[1], h[0], r[0]
        );
    }

    /// R660: frames taken in 2 s with the receive filter `w`: all, from
    /// other networks (address 3 not our access point's), unicast to
    /// other stations, and action frames to us.
    #[inline(never)]
    fn filter_cost<B: rp_hal_api::RegisterBus>(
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
        label: &str,
        w: [u16; 2],
    ) {
        let set = chip.rx_config(w, pause);
        let t = rt::ticks();
        let mut n = [0u32; 4];
        while us_since(t) < 2_000_000 {
            while let Ok(Some(d)) = chip.tx_done(area, pause) {
                rate_done(&d);
            }
            let got = match chip.rx_take(rings.rx_desc(*next), pause) {
                Ok(Some(f)) => {
                    let got = chip.rx_frame(&f, buf, pause).unwrap_or(0);
                    let _ = chip.rx_give_back(&f, pause);
                    *next = (*next + 1) % rings.rx_n;
                    got
                }
                Ok(None) => {
                    nap(2_000);
                    continue;
                }
                Err(_) => break,
            };
            n[0] += 1;
            if got < 22 {
                continue;
            }
            if buf[16..22] != bss.bssid && buf[10..16] != bss.bssid && buf[4..10] != bss.bssid {
                n[1] += 1;
            }
            if buf[4] & 1 == 0 && buf[4..10] != sta {
                n[2] += 1;
            }
            if buf[0] == 0xD0 && buf[4..10] == sta {
                n[3] += 1;
            }
        }
        let _ = writeln!(
            out,
            "  filter {label}: set {set:?}; in 2 s: {} frames, {} from other networks, {} to other stations, {} action frames to us",
            n[0], n[1], n[2], n[3]
        );
    }

    /// R658 (a): the receive filter (setting 0x10) read back (we never set
    /// it: the firmware's own), then the same with bit 0 added, acx-
    /// mac80211's "other frames" (Claim): the MAC is from 2002, before
    /// action frames (subtype 13) were common, so they may be filed
    /// there and dropped; read back again.
    #[inline(never)]
    fn rx_filter_other<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        chip: &mut Window<B>,
        pause: &mut dyn FnMut(),
    ) {
        let read = |chip: &mut Window<B>, pause: &mut dyn FnMut()| {
            let mut q = [0u8; 8];
            q[..2].copy_from_slice(&rp_drv_acx100::ie::RX_CONFIG.to_le_bytes());
            q[2..4].copy_from_slice(&4u16.to_le_bytes());
            let mut a = [0u32; 2];
            chip.command(rp_drv_acx100::cmd::INTERROGATE, &q, &mut a, 100, pause)
                .ok()
                .map(|()| [a[1] as u16, (a[1] >> 16) as u16])
        };
        let was = read(chip, pause);
        let _ = writeln!(
            out,
            "  the receive filter as the firmware keeps it: {was:04X?}"
        );
        let Some([w1, w2]) = was else {
            return;
        };
        // R660: wifistart-121 showed the access point's SA Query requests
        // never arrive (its status-30 answer, then its protected
        // disassociation, reason 2, arrived): action frames (subtype 13,
        // newer than this 2002 MAC) are dropped by the hardware filter.
        // acx-mac80211's names (Claim): first word 0x0008 promiscuous;
        // second 0x0001 other frames, 0x0020 broken frames
        let set = chip.rx_config([w1, w2 | 0x0021], pause);
        let now = read(chip, pause);
        let _ = writeln!(
            out,
            "  the receive filter with other and broken frames: set {set:?}, reads {now:04X?}"
        );
    }

    /// The firmware's option word set to `word` (setting 0x15), read back.
    fn set_options<B: rp_hal_api::RegisterBus>(
        chip: &mut Window<B>,
        pause: &mut dyn FnMut(),
        word: u32,
    ) -> Option<u32> {
        let mut q = [0u8; 8];
        q[..2].copy_from_slice(&rp_drv_acx100::ie::FEATURE_CONFIG.to_le_bytes());
        q[2..4].copy_from_slice(&4u16.to_le_bytes());
        q[4..8].copy_from_slice(&word.to_le_bytes());
        chip.command(rp_drv_acx100::cmd::CONFIGURE, &q, &mut [], 100, pause)
            .ok()?;
        q[4..8].fill(0);
        let mut a = [0u32; 2];
        chip.command(rp_drv_acx100::cmd::INTERROGATE, &q, &mut a, 100, pause)
            .ok()?;
        Some(a[1])
    }

    /// R655 (3): the firmware's own power save (option word bits 0-2, as
    /// Windows Mobile's `FUN_024efd78` sets them once joined; the
    /// firmware's handler at `0x65EC` arms bit 0 only when joined and puts
    /// bits 1-3 in its doze mode at `0x9E0C`), seen without a meter: a
    /// dozing station's frames wait at the access point for the next
    /// beacon (102.4 ms here), so ping times rise toward it. Ten pings 300
    /// ms apart with it off, on, and off again. The option word alone
    /// (wifistart-96..98) dozed but lost frames and never woke cleanly:
    /// Windows Mobile also gives the firmware the association ID (setting
    /// `0x000A`) and its power block (setting `0x0002`).
    #[inline(never)]
    fn ps_step<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        (chip, area, rings, next): (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        pause: &mut dyn FnMut(),
        (sta, bss): ([u8; 6], &frame::Bss),
        (key, gkey): (&mut Lk, &mut Lk),
        (me, gw, gw_mac): ([u8; 4], [u8; 4], [u8; 6]),
        seq: &mut u16,
        meter: &mut Option<Meter>,
    ) {
        use rp_net::ip;
        let mut rx = [0u8; 1600];
        let mut pkt = [0u8; 64];
        let mut tx = [0u8; 128];
        let base = rp_drv_acx100::coexist::options(false);
        let mut n: u16 = 100;
        // the association ID (setting 0x000A, Windows Mobile's
        // `FUN_024f2354` from `FUN_024ef894`), once
        let aid = AID.with(|a| *a);
        let aid_set = configure(chip, pause, 0x000A, &aid.to_le_bytes());
        let _ = writeln!(
            out,
            "  the association ID {aid} given to the firmware: {aid_set}"
        );
        // R658 (b): the receive filter set by us, to the firmware's own
        // start-up words (wifistart-111 read 2810/0F58), so the word it
        // keeps for the host (0x9F08, read 0 when never set) is the one
        // `FUN_00001fca` rebuilds the MAC's receive control from when
        // doze ends
        let f = chip.rx_config(rp_drv_acx100::scan::RX_FILTER, pause);
        let _ = writeln!(out, "  the receive filter set to 2810/0F58: {f:?}");
        doze_state(out, chip, pause, "before the phases");
        // R658 (b): off, on, off as before, then on and off once more with
        // the firmware's WAKE command (0x10, Windows Mobile's interrupt
        // start sends it) after the settings: which pings come back
        // (WAKE ruled out in wifistart-111..114.) Then the receive
        // filter's address match (first word bit 0x10, which the doze
        // routines `FUN_00001f88`/`FUN_00001fca` clear and rebuild) opened
        // to every address, then put back: replies appearing only when
        // open mean our own address match is what doze broke
        for (label, word, wake) in [
            ("power save off", base, 0u8),
            ("power save on", base | 7, 0),
            ("off again", base, 0),
            ("off, every address", base, 1),
            ("off, filter back", base, 2),
        ] {
            // the power block (setting 0x0002, Windows Mobile's
            // `FUN_024ef398`/`FUN_024f23b8`): 0x80 on (0 off), listen
            // interval 0, options 1, hangover 30, then the option word
            let on = word & 7 != 0;
            let pm = configure(
                chip,
                pause,
                0x0002,
                &[if on { 0x80 } else { 0 }, 0, 1, 0x1E, 0, 0],
            );
            let read = set_options(chip, pause, word);
            if wake != 0 {
                let w = if wake == 1 { 0x2800 } else { 0x2810 };
                let f = chip.rx_config([w, 0x0F58], pause);
                let _ = writeln!(out, "  {label}: receive filter {w:04X}/0F58: {f:?}");
            }
            // the access point told which: a null-data frame to it with the
            // power-management bit as the mode (802.11-2020 11.2.3: a
            // station's mode changes only by a frame it sends; the
            // firmware sends none when the word clears, wifistart-96: 4 of
            // 10 pings after)
            *seq = (*seq + 1) & 0xFFF;
            let mut null = [0u8; 24];
            null[0] = 0x48;
            null[1] = 0x01 | if word & 7 != 0 { 0x10 } else { 0 };
            null[4..10].copy_from_slice(&bss.bssid);
            null[10..16].copy_from_slice(&sta);
            null[16..22].copy_from_slice(&bss.bssid);
            null[22..24].copy_from_slice(&(*seq << 4).to_le_bytes());
            // the null frame's own result (R658 (b)): acknowledged by the
            // access point, and in how many tries (the sends before it are
            // finished first, so the next result is the null's)
            while let Ok(Some(t)) = chip.tx_done(area, pause) {
                rate_done(&t);
            }
            let told = chip.tx_send(area, &null, 10, false, pause);
            let t_null = rt::ticks();
            let mut null_result: Option<[u8; 4]> = None;
            while null_result.is_none() && us_since(t_null) < 100_000 {
                match chip.tx_done(area, pause) {
                    Ok(Some(t)) => null_result = Some(t.result),
                    _ => nap(2_000),
                }
            }
            let _ = writeln!(
                out,
                "  {label}: the null frame (PM {}) sent: {told:?}, its result {null_result:02X?} (00 first: acknowledged; second: ACK failures)",
                u8::from(null[1] & 0x10 != 0)
            );
            serve_idle((chip, area, rings, next), pause, 300_000);
            let mut rtt = [0u32; 10];
            let mut got = 0usize;
            let mut which = 0u16;
            // taken, beacons, data to us, to us but not opened, opened
            // then broadcast/multicast data, data to other stations
            let mut census = [0u32; 7];
            // our beacons: our bit clear, set
            let mut tim = [0u32; 2];
            // ARP requests for our address: unicast, broadcast
            let mut arp_n = [0u32; 2];
            // the pings' sends: acknowledged, not, handed to the chip
            let mut txr = [0u32; 3];
            // management frames to us (their first byte), up to four
            let mut mgmt = [0u8; 4];
            let mut mgmt_n = 0usize;
            for ping in 0..10 {
                n += 1;
                let t0 = rt::ticks();
                let sent = ip::echo(&mut pkt, (me, gw), false, (0x5250, n), n, b"RetroPane")
                    .is_some_and(|p| {
                        send_sealed(
                            (chip, area, pause),
                            key,
                            &mut tx,
                            (&sta, &bss.bssid, seq),
                            (&gw_mac, ccmp::snap::IPV4, &pkt[..p]),
                        )
                    });
                let mut answered = false;
                txr[2] += u32::from(sent);
                while sent && us_since(t0) < 300_000 {
                    while let Ok(Some(t)) = chip.tx_done(area, pause) {
                        rate_done(&t);
                        txr[usize::from(t.result[0] != 0)] += 1;
                    }
                    let len = match chip.rx_take(rings.rx_desc(*next), pause) {
                        Ok(Some(f)) => {
                            let len = chip.rx_frame(&f, &mut rx, pause).unwrap_or(0);
                            let _ = chip.rx_give_back(&f, pause);
                            *next = (*next + 1) % rings.rx_n;
                            len
                        }
                        Ok(None) => {
                            nap(5_000);
                            continue;
                        }
                        Err(_) => break,
                    };
                    // R658 census: every frame the ping window took
                    census[0] += 1;
                    if answered {
                        continue;
                    }
                    let fr = &mut rx[..len];
                    if fr.first().is_some_and(|&b| b == 0x80) {
                        census[1] += 1;
                        // our access point's beacon: its traffic map (TIM,
                        // element 5) holding our association ID's bit means
                        // it counts us asleep with frames held for us
                        if fr.len() > 36 && fr[16..22] == bss.bssid {
                            let mut at = 36;
                            while at + 2 <= fr.len() {
                                let (id, l) = (fr[at], usize::from(fr[at + 1]));
                                if at + 2 + l > fr.len() {
                                    break;
                                }
                                if id == 5 && l >= 4 {
                                    let e = &fr[at + 2..at + 2 + l];
                                    let n1 = usize::from(e[2] & 0xFE);
                                    let byte = usize::from(aid / 8);
                                    let set = byte >= n1
                                        && byte - n1 < l - 3
                                        && e[3 + byte - n1] & (1 << (aid % 8)) != 0;
                                    tim[usize::from(set)] += 1;
                                }
                                at += 2 + l;
                            }
                        }
                    } else if fr.len() >= 10 && fr[0] & 0x0C == 0 && fr[4..10] == sta {
                        if mgmt_n < mgmt.len() {
                            mgmt[mgmt_n] = fr[0];
                        }
                        mgmt_n += 1;
                    }
                    let Some((da, ap)) = ccmp::from_ds(fr) else {
                        continue;
                    };
                    if da == sta {
                        census[2] += 1;
                    } else if da[0] & 1 != 0 {
                        census[5] += 1;
                    } else {
                        census[6] += 1;
                    }
                    // R658: group frames opened with the group key too, so
                    // the gateway's ARP requests for us are answered (ours
                    // went unanswered in this step: the gateway's entry
                    // for us expired and our replies had nowhere to go)
                    let group = da[0] & 1 != 0;
                    if (da != sta && !group)
                        || ap != bss.bssid
                        || (fr[1] & 0x40 == 0 && key.sealed())
                    {
                        continue;
                    }
                    let opened = if group { gkey.open(fr) } else { key.open(fr) };
                    let Ok(r) = opened else {
                        census[3] += u32::from(!group);
                        continue;
                    };
                    census[4] += u32::from(!group);
                    if let Some((ccmp::snap::ARP, a)) = ccmp::snap::parse(&fr[r.clone()])
                        && let Some(a) = rp_net::arp::Arp::parse(a)
                    {
                        if a.op == 1 && a.tpa == me {
                            arp_n[usize::from(group)] += 1;
                        }
                        if let Some(ans) = a.answer(sta, me) {
                            let mut b = [0u8; rp_net::arp::LEN];
                            ans.write(&mut b);
                            let _ = send_sealed(
                                (chip, area, pause),
                                key,
                                &mut tx,
                                (&sta, &bss.bssid, seq),
                                (&a.sha, ccmp::snap::ARP, &b),
                            );
                        }
                        continue;
                    }
                    if group {
                        continue;
                    }
                    if let Some((ccmp::snap::IPV4, p)) = ccmp::snap::parse(&fr[r])
                        && let Ok(p) = ip::parse(p)
                        && let Ok((true, 0x5250, s, _)) = ip::parse_echo(&p)
                        && s == n
                    {
                        rtt[got] = us_since(t0) as u32;
                        got += 1;
                        which |= 1 << ping;
                        answered = true;
                    }
                }
            }
            // the battery's current with the link idle (five readings over
            // about a second), if the meter is on
            // (R657: the mux switched once, the link served with the
            // processor asleep between frames, a sample every 200 ms: the
            // idle draw itself, not a busy wait's)
            let mut ma = [0u32; 5];
            let mut raw = [0u16; 5];
            let naps0 = NAPS.with(|n| *n);
            let t_idle = rt::ticks();
            if let Some(m) = meter.as_mut() {
                let was = m.begin();
                serve_idle((chip, area, rings, next), pause, 100_000);
                for (a, w) in ma.iter_mut().zip(&mut raw) {
                    serve_idle((chip, area, rings, next), pause, 200_000);
                    (*a, *w) = m.sample();
                }
                m.end(was);
            } else {
                serve_idle((chip, area, rings, next), pause, 1_100_000);
            }
            let idle_us = us_since(t_idle).max(1);
            let naps1 = NAPS.with(|n| *n);
            let _ = writeln!(
                out,
                "  {label}: idle {} ms, asleep {}% of it ({} naps, {} ended by the chip)",
                idle_us / 1000,
                (naps1.2 - naps0.2) * 100 / idle_us,
                naps1.0 - naps0.0,
                naps1.1 - naps0.1
            );
            if METER_ON {
                let _ = writeln!(
                    out,
                    "  {label}: battery current, the link idle: {ma:?} mA (raw {raw:?})"
                );
            }
            // ping k answered shows its digit (0 = the tenth), lost a dot
            let mut marks = [b'.'; 10];
            for (k, m) in marks.iter_mut().enumerate() {
                if which & 1 << k != 0 {
                    *m = b'0' + ((k + 1) % 10) as u8;
                }
            }
            let _ = writeln!(
                out,
                "  {label}: pings answered, in order: {}",
                core::str::from_utf8(&marks).unwrap_or("?")
            );
            doze_state(out, chip, pause, label);
            let mut ring = [0u8; 16];
            for (i, c) in ring.iter_mut().enumerate().take(usize::from(rings.rx_n)) {
                let mut b = [0u8; 1];
                let _ = chip.read_bytes(
                    rings.rx_desc(i as u16) + rp_drv_acx100::rx::CTL as u32,
                    &mut b,
                    pause,
                );
                *c = b[0];
            }
            let _ = writeln!(
                out,
                "  {label}: frames in the ping window: taken {}, beacons {}, data to us {}, not opened {}, opened {}, group data {}, others' data {}; ring next {} of {}, gate {:?}, dropped {}; ring controls {ring:02X?}; pings sent {}, acknowledged {}, not {}; management to us {mgmt_n} {:02X?}; our access point's beacons: our bit clear {}, set {}; ARP requests for us: unicast {}, broadcast {} (answered)",
                census[0],
                census[1],
                census[2],
                census[3],
                census[4],
                census[5],
                census[6],
                *next,
                rings.rx_n,
                chip.gate_counts(),
                chip.rx_dropped(),
                txr[2],
                txr[0],
                txr[1],
                &mgmt[..mgmt_n.min(4)],
                tim[0],
                tim[1],
                arp_n[0],
                arp_n[1]
            );
            // R658: pings unanswered: a PS-Poll (the access point hands
            // over one frame it holds for a dozing station); data to us in
            // the next 300 ms means it still counts us asleep
            if got == 0 {
                let mut poll = [0u8; 16];
                poll[0] = 0xA4;
                poll[2..4].copy_from_slice(&(aid | 0xC000).to_le_bytes());
                poll[4..10].copy_from_slice(&bss.bssid);
                poll[10..16].copy_from_slice(&sta);
                let mut held = [0u32; 3];
                for _ in 0..3 {
                    let sent = chip.tx_send(area, &poll, 10, false, pause);
                    let t = rt::ticks();
                    while us_since(t) < 100_000 {
                        let f = match chip.rx_take(rings.rx_desc(*next), pause) {
                            Ok(Some(f)) => f,
                            Ok(None) => {
                                nap(2_000);
                                continue;
                            }
                            Err(_) => break,
                        };
                        let len = chip.rx_frame(&f, &mut rx, pause).unwrap_or(0);
                        let _ = chip.rx_give_back(&f, pause);
                        *next = (*next + 1) % rings.rx_n;
                        if let Some((da, _)) = ccmp::from_ds(&mut rx[..len])
                            && da == sta
                        {
                            held[0] += 1;
                            held[1] += u32::from(rx[1] & 0x20 != 0);
                        }
                    }
                    held[2] += u32::from(sent == Ok(true));
                    while let Ok(Some(t)) = chip.tx_done(area, pause) {
                        rate_done(&t);
                    }
                }
                let _ = writeln!(
                    out,
                    "  {label}: 3 PS-Polls sent ({} taken): data to us after them {}, of which marked more-data {}",
                    held[2], held[0], held[1]
                );
            }
            let r = &mut rtt[..got];
            r.sort_unstable();
            let avg = if got > 0 {
                r.iter().map(|&x| u64::from(x)).sum::<u64>() / got as u64
            } else {
                0
            };
            let _ = writeln!(
                out,
                "  {label}: power block {pm}, option word {read:08X?}, the access point told {told:?}; pings answered {got} of 10, us min {} median {} max {} mean {avg}",
                r.first().copied().unwrap_or(0),
                r.get(got / 2).copied().unwrap_or(0),
                r.last().copied().unwrap_or(0),
            );
        }
    }

    /// R655 (2, 6): UDP datagrams of 1,400 bytes sent sealed to the
    /// gateway's discard port as fast as the ring takes them, 2 s each way:
    /// at 1 Mbit/s (every frame before R655), at 11 Mbit/s fixed, and by
    /// the rate chooser; delivered (acknowledged) bytes over the time, the
    /// sealing's CPU time beside it. iperf's UDP test measured at the
    /// sender's radio: the access point's ACK is the delivery, so no
    /// program is needed on the far side.
    #[inline(never)]
    fn burst<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        (chip, area, rings, next): (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        pause: &mut dyn FnMut(),
        (sta, bss): ([u8; 6], &frame::Bss),
        key: &mut Lk,
        (me, gw, gw_mac): ([u8; 4], [u8; 4], [u8; 6]),
        seq: &mut u16,
        meter: &mut Option<Meter>,
    ) {
        use rp_net::ip;
        const PAYLOAD: usize = 1400;
        const EACH_US: u64 = 2_000_000;
        // the datagram's bytes from flash, the packet and the sealed frame
        // in this frame (3 KiB: the shared receive buffer is 1,400)
        static DATA: [u8; PAYLOAD] = [0x52; PAYLOAD];
        let mut pkt = [0u8; PAYLOAD + 28];
        let mut tx = [0u8; PAYLOAD + 28 + 24 + 8 + ccmp::OVERHEAD];
        let _ = writeln!(
            out,
            "  sends of {PAYLOAD}-byte UDP datagrams to the gateway, 2 s each:"
        );
        for (label, fixed) in [
            ("at 1 Mbit/s (before R655)", Some(10u8)),
            ("at 11 Mbit/s fixed", Some(110)),
            ("by the rate chooser", None),
        ] {
            let t0 = rt::ticks();
            let (mut sent, mut acked, mut failed, mut tries) = (0u32, 0u32, 0u32, 0u32);
            let (mut id, mut seal_us) = (0u16, 0u64);
            let mut pending: Option<usize> = None;
            let mut went = [0u32; 4];
            // where the time goes: in tx_send, in tx_done, the ring full
            let (mut send_us, mut done_us, mut full) = (0u64, 0u64, 0u32);
            // R656: the battery's current once, mid-round (the reading's
            // 100 ms settle a pause in the sends: ~5% of the round)
            let mut mid_ma: Option<u32> = None;
            let mut mid_read = false;
            loop {
                let open = us_since(t0) < EACH_US;
                if open && !mid_read && us_since(t0) > 1_000_000 {
                    mid_read = true;
                    mid_ma = meter.as_mut().map(|m| m.ma().0);
                }
                let d0 = rt::ticks();
                while let Ok(Some(t)) = chip.tx_done(area, pause) {
                    if fixed.is_none() {
                        rate_done(&t);
                    }
                    if t.result[0] == 0 {
                        acked += 1;
                    } else {
                        failed += 1;
                    }
                    tries += u32::from(t.result[1]) + 1;
                    if let Some(i) = rp_drv_acx100::ratectl::CODES
                        .iter()
                        .position(|&c| c == t.rate)
                    {
                        went[i] += 1;
                    }
                }
                done_us += us_since(d0);
                if let Ok(Some(f)) = chip.rx_take(rings.rx_desc(*next), pause) {
                    let _ = chip.rx_give_back(&f, pause);
                    *next = (*next + 1) % rings.rx_n;
                }
                if !open {
                    if area.in_flight() == 0 || us_since(t0) > EACH_US + 500_000 {
                        break;
                    }
                    rt::check_in();
                    continue;
                }
                let l = match pending {
                    Some(l) => l,
                    None => {
                        let s0 = rt::ticks();
                        id = id.wrapping_add(1);
                        *seq = (*seq + 1) & 0xFFF;
                        let Some(l) = ip::udp(&mut pkt, (me, 5250), (gw, 9), id, &DATA)
                            .and_then(|p| {
                                ccmp::to_ds(
                                    &sta,
                                    &bss.bssid,
                                    &gw_mac,
                                    *seq,
                                    ccmp::snap::IPV4,
                                    &pkt[..p],
                                    &mut tx,
                                )
                            })
                            .and_then(|l| key.seal(&mut tx, l).ok())
                        else {
                            let _ = writeln!(out, "  a datagram wouldn't build or seal");
                            return;
                        };
                        seal_us += us_since(s0);
                        l
                    }
                };
                let (rate, short) = match fixed {
                    Some(r) => (r, RATE.with(|c| c.as_ref().is_some_and(|c| c.short()))),
                    None => data_rate(l),
                };
                let s1 = rt::ticks();
                let r = chip.tx_send(area, &tx[..l], rate, short, pause);
                send_us += us_since(s1);
                match r {
                    Ok(true) => {
                        sent += 1;
                        pending = None;
                    }
                    Ok(false) => {
                        full += 1;
                        pending = Some(l);
                    }
                    Err(e) => {
                        let _ = writeln!(out, "  send: {e:?}");
                        return;
                    }
                }
                rt::check_in();
            }
            let el = us_since(t0).max(1);
            let _ = writeln!(
                out,
                "   {label}: {acked} of {sent} delivered ({failed} not, {tries} tries), {} kbit/s of UDP; went at 1/2/5.5/11: {went:?}; sealing {} us a datagram",
                u64::from(acked) * PAYLOAD as u64 * 8 * 1000 / el,
                seal_us / u64::from(sent.max(1))
            );
            let _ = writeln!(
                out,
                "    tx_send {} us a frame ({full} times the ring full), tx_done {} us in all; battery {mid_ma:?} mA mid-round",
                send_us / u64::from(sent.max(1)),
                done_us
            );
        }
        if let Some(t) = RATE.with(|c| c.map(|c| c.table())) {
            let _ = writeln!(
                out,
                "  the chooser per rate (1/2/5.5/11: success %, tries, delivered): {t:?}"
            );
        }
    }

    /// R655 (5): a protected SA Query (802.11w) from the network to us in
    /// `fr`, opened in place with the pairwise key: (response, transaction).
    /// Anything else, or one that doesn't open, `None`.
    fn sa_query_in(
        fr: &mut [u8],
        sta: &[u8; 6],
        bss: &frame::Bss,
        pairwise: &mut Lk,
    ) -> Option<(bool, u16)> {
        if fr.len() < 24 || fr[0] != 0xD0 || fr[1] & 0x40 == 0 {
            return None;
        }
        if fr[4..10] != *sta || fr[10..16] != bss.bssid {
            return None;
        }
        let r = pairwise.open(fr).ok()?;
        rp_wlan::pmf::sa_query_of(&fr[r])
    }

    /// An SA Query request or response, sealed with the pairwise key, sent
    /// at the network's lowest basic rate (a management frame); whether it
    /// went.
    fn sa_query_out<B: rp_hal_api::RegisterBus>(
        (chip, area, pause): (&mut Window<B>, &mut rp_drv_acx100::TxArea, &mut dyn FnMut()),
        key: &mut Lk,
        tx: &mut [u8],
        (sta, bss, seq): (&[u8; 6], &frame::Bss, &mut u16),
        (response, id): (bool, u16),
    ) -> bool {
        *seq = (*seq + 1) & 0xFFF;
        let sealed = rp_wlan::pmf::sa_query(sta, &bss.bssid, *seq, response, id, tx)
            .and_then(|n| key.seal(tx, n).ok());
        match sealed {
            Some(l) => matches!(chip.tx_send(area, &tx[..l], 10, false, pause), Ok(true)),
            None => false,
        }
    }

    /// R655 (5): our own SA Query to the access point, protected, and its
    /// protected answer awaited (500 ms): PMF's management frames proven
    /// both ways on the air. Requests from the access point met meanwhile
    /// are answered.
    #[inline(never)]
    fn sa_query_step<B: rp_hal_api::RegisterBus>(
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
        pairwise: &mut Lk,
    ) {
        let mut tx = [0u8; 192];
        let mut seq = 3000u16;
        let id = (rt::ticks() as u16) | 1;
        let t0 = rt::ticks();
        if !sa_query_out(
            (chip, area, pause),
            pairwise,
            &mut tx,
            (&sta, bss, &mut seq),
            (false, id),
        ) {
            let _ = writeln!(out, "  SA Query: ours not sent");
            return;
        }
        // what came back: our frame's result, the network's action frames
        // (frame control, length, opened or why not)
        let mut done: Option<[u8; 4]> = None;
        let mut actions = 0u32;
        // after 500 ms unanswered, an association request while associated:
        // the access point refuses it (status 30) and queries us itself
        let mut reassoc = false;
        let mut ours_answered = false;
        let mut theirs = 0u32;
        while us_since(t0) < 2_500_000 {
            if !reassoc && (us_since(t0) > 500_000 || ours_answered) {
                reassoc = true;
                let _ = writeln!(
                    out,
                    "  SA Query {id:#06X}: {}; associating again to draw the access point's",
                    if ours_answered {
                        "answered"
                    } else {
                        "no answer in 500 ms"
                    }
                );
                seq = (seq + 1) & 0xFFF;
                if let Some(n) = frame::assoc_request(&sta, bss, true, 10, seq, &mut tx) {
                    let _ = chip.tx_send(area, &tx[..n], 10, false, pause);
                }
            }
            while let Ok(Some(t)) = chip.tx_done(area, pause) {
                rate_done(&t);
                if t.asked == 10 && done.is_none() {
                    done = Some(t.result);
                    let _ = writeln!(
                        out,
                        "  SA Query: ours went, result {:02X?}, at {} us",
                        t.result,
                        us_since(t0)
                    );
                }
            }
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
                    return;
                }
            };
            if got >= 24 && buf[0] & 0x0C == 0 && buf[10..16] == bss.bssid && buf[4..10] == sta {
                actions += 1;
                if actions <= 6 {
                    let _ = writeln!(
                        out,
                        "  from the access point: management {:02X} {:02X}, {got} bytes, body {:02X?}",
                        buf[0],
                        buf[1],
                        &buf[24..got.min(40)]
                    );
                }
            }
            // a protected deauthentication or disassociation: opened with
            // the pairwise key (PMF's receive side proven on the air)
            if got >= 32
                && matches!(buf[0], 0xA0 | 0xC0)
                && buf[1] & 0x40 != 0
                && buf[10..16] == bss.bssid
                && buf[4..10] == sta
            {
                match pairwise.open(&mut buf[..got]) {
                    Ok(r) => {
                        let _ = writeln!(
                            out,
                            "  the access point's protected {} opened: reason {:02X?} (we were let go)",
                            if buf[0] == 0xA0 {
                                "disassociation"
                            } else {
                                "deauthentication"
                            },
                            &buf[r]
                        );
                    }
                    Err(e) => {
                        let _ = writeln!(out, "  its protected frame not opened: {e:?}");
                    }
                }
                continue;
            }
            match sa_query_in(&mut buf[..got], &sta, bss, pairwise) {
                Some((true, q)) if q == id && !ours_answered => {
                    let _ = writeln!(
                        out,
                        "  SA Query {id:#06X}: the access point's protected answer in {} us; now an association request, so the access point queries us",
                        us_since(t0)
                    );
                    ours_answered = true;
                }
                Some((false, q)) => {
                    let ok = sa_query_out(
                        (chip, area, pause),
                        pairwise,
                        &mut tx,
                        (&sta, bss, &mut seq),
                        (true, q),
                    );
                    theirs += 1;
                    let _ = writeln!(out, "  the access point's SA Query {q:#06X} answered: {ok}");
                }
                _ => {}
            }
        }
        let _ = writeln!(
            out,
            "  SA Query: 2.5 s over: ours answered {ours_answered}, the access point's answered {theirs}"
        );
    }

    /// `payload` of `ethertype` to `da`, in a data frame sealed with `key`
    /// and sent; false if it wouldn't seal or go.
    fn send_sealed<B: rp_hal_api::RegisterBus>(
        (chip, area, pause): (&mut Window<B>, &mut rp_drv_acx100::TxArea, &mut dyn FnMut()),
        key: &mut Lk,
        tx: &mut [u8],
        (sta, bssid, seq): (&[u8; 6], &[u8; 6], &mut u16),
        (da, ethertype, payload): (&[u8; 6], u16, &[u8]),
    ) -> bool {
        *seq = (*seq + 1) & 0xFFF;
        let sealed = ccmp::to_ds(sta, bssid, da, *seq, ethertype, payload, tx)
            .and_then(|l| key.seal(tx, l).ok());
        match sealed {
            Some(l) => {
                let (rate, short) = data_rate(l);
                matches!(chip.tx_send(area, &tx[..l], rate, short, pause), Ok(true))
            }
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
        (c, cbuf): (&str, &mut [u8]),
        fat: &mut [u8],
    ) -> (
        Result<usize, &'static str>,
        Result<usize, &'static str>,
        Result<usize, &'static str>,
    ) {
        match mount(fat) {
            Ok(mut sd) => {
                let start = sd.1;
                let Ok(mut vol) = AnyVolume::mount(Fed(&mut sd.0), start) else {
                    let e = Err("not FAT or exFAT");
                    return (e, e, e);
                };
                let ra = read_one(&mut vol, a, abuf, fat);
                let rb = read_one(&mut vol, b, bbuf, fat);
                let rc = read_one(&mut vol, c, cbuf, fat);
                (ra, rb, rc)
            }
            Err(why) => (Err(why), Err(why), Err(why)),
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

    /// SAE's password element for this pair of stations and our commit
    /// (its scalars from ADR-0029's generator, drawn again until valid):
    /// the commit kept and its body. Its own frame (the stack rule).
    #[inline(never)]
    fn sae_commit(
        pass: &[u8],
        rng: &mut Generator,
        sta: [u8; 6],
        bss: &frame::Bss,
    ) -> Option<(sae::Commit, [u8; sae::COMMIT_LEN])> {
        let pwe = if bss.h2e {
            Some(sae::pwe(&sae::pt(bss.name(), pass, None), &sta, &bss.bssid))
        } else {
            sae::pwe_hunting(pass, None, &sta, &bss.bssid)
        }?;
        loop {
            let (mut rand, mut mask) = (rng.bytes32(), rng.bytes32());
            let c = sae::Commit::new(&pwe, &rand, &mask);
            rand.fill(0);
            mask.fill(0);
            if let Some(c) = c {
                let body = c.body();
                return Some((c, body));
            }
        }
    }

    /// The access point's commit checked: the exchange and our confirms
    /// for each try. Its own frame (the stack rule).
    #[inline(never)]
    fn sae_answer(
        c: &sae::Commit,
        peer: &[u8],
    ) -> Result<
        (
            sae::Exchange,
            [[u8; rp_drv_acx100::join::SAE_CONFIRM]; rp_drv_acx100::join::TRIES as usize],
        ),
        sae::Refused,
    > {
        let x = c.process(peer)?;
        let mut confirms =
            [[0u8; rp_drv_acx100::join::SAE_CONFIRM]; rp_drv_acx100::join::TRIES as usize];
        for (n, cf) in (1u16..).zip(confirms.iter_mut()) {
            *cf = x.confirm(n);
        }
        Ok((x, confirms))
    }

    /// The access point's confirm checked: the keys. Its own frame.
    #[inline(never)]
    fn sae_accept(x: &sae::Exchange, peer: &[u8]) -> Result<sae::Keys, sae::Refused> {
        x.accept(peer)
    }

    /// Windows Mobile's setup step and the option word (setting 0x15),
    /// written before the chip's first send or channel change, while its
    /// state machine is idle, as Windows Mobile writes them at bring-up
    /// (`FUN_024efd78`). The firmware's handler (`0x65EC`) with bits 1-3
    /// clear goes through `FUN_0000228c`, which spins on a hardware counter
    /// when the state byte (`0x9E0E`) is 2 to 4, a scan or send under way:
    /// written mid-test, after sends, the firmware restarted itself
    /// (status 0x4000) within seconds in 3 runs of 4 (wifistart-61..63;
    /// the 40-round stress test before it ran clean, R652).
    #[inline(never)]
    fn setup_step<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        chip: &mut Window<B>,
        pause: &mut dyn FnMut(),
    ) {
        // Windows Mobile's setup step (`FUN_024f0330`): 0x194 = 0x60; with
        // the EEPROM's byte 3 at 3 (`FUN_024fec54`: 0x254 address, 0x250
        // bit 1 to read, 0x258 the byte), 0x288 bit 24 and 0x298 bit 9
        let ee3 = {
            chip.write(0x254, 3);
            chip.write(0x250, 2);
            let mut n = 0;
            while chip.read(0x250) & 2 != 0 && n < 10_000 {
                n += 1;
            }
            (n < 10_000).then(|| chip.read(0x258) & 0xFF)
        };
        let _ = writeln!(
            out,
            "  before: EEPROM byte 3 {ee3:02X?}, 0x154 {:08X}, 0x194 {:08X}, 0x288 {:08X}, 0x298 {:08X}",
            chip.read(0x154),
            chip.read(0x194),
            chip.read(0x288),
            chip.read(0x298)
        );
        // the radio's PHY registers 0x00-0x3F (Windows Mobile's read,
        // `FUN_024efa38`: 0x268 the address, 0x270 = 2, wait, 0x26C the
        // value); 0x11 is the transmit power in acx-mac80211
        // R652: the whole direct window (0x000-0x3FC) was read here once
        // for rp-wmwifi's comparison (wifistart-43); kept out since, the
        // firmware stopped in every run that read it (43-51)
        let _ = write!(out, "  PHY 00-3F:");
        for r in 0..0x40u32 {
            chip.write(0x268, r);
            chip.write(0x270, 2);
            let mut n = 0;
            while chip.read(0x270) & 2 != 0 && n < 1000 {
                n += 1;
            }
            let _ = write!(out, " {:02X}", chip.read(0x26C) & 0xFF);
        }
        let _ = writeln!(out);
        // the firmware's option word (setting 0x15, Windows Mobile's
        // `FUN_024f246c`): read, then Windows Mobile's always-set bit with
        // combo mode off (Bluetooth isn't on the air in this test)
        {
            let mut q = [0u8; 8];
            q[..2].copy_from_slice(&rp_drv_acx100::ie::FEATURE_CONFIG.to_le_bytes());
            q[2..4].copy_from_slice(&4u16.to_le_bytes());
            let mut a = [0u32; 2];
            let was = chip
                .command(rp_drv_acx100::cmd::INTERROGATE, &q, &mut a, 100, pause)
                .map(|()| a[1]);
            q[4..8].copy_from_slice(&rp_drv_acx100::coexist::options(false).to_le_bytes());
            let set = chip.command(rp_drv_acx100::cmd::CONFIGURE, &q, &mut [], 100, pause);
            q[4..8].fill(0);
            let now = chip
                .command(rp_drv_acx100::cmd::INTERROGATE, &q, &mut a, 100, pause)
                .map(|()| a[1]);
            let _ = writeln!(
                out,
                "  option word: was {was:08X?}, set {:#X} {set:?}, reads {now:08X?}",
                rp_drv_acx100::coexist::options(false)
            );
        }
        chip.write(0x194, 0x60);
        if ee3 == Some(3) {
            let v = chip.read(0x288);
            chip.write(0x288, v | 0x0100_0000);
            let v = chip.read(0x298);
            chip.write(0x298, v | 0x200);
        }
        let _ = writeln!(
            out,
            "  after: 0x194 {:08X}, 0x288 {:08X}, 0x298 {:08X}",
            chip.read(0x194),
            chip.read(0x288),
            chip.read(0x298)
        );
    }

    /// The antenna setting (0x100B, one byte: bits 6-7 the receive
    /// antenna, bit 5 the transmit one, Windows Mobile's `FUN_024ef928` and
    /// `FUN_024ef8b8`) measured on channel 11: each of the six, a probe
    /// naming `ssid` and 800 ms listening; the one that hears the most from
    /// the owner's Upstairs radio (then the most frames, then a finished
    /// send) is kept.
    #[inline(never)]
    fn antennas<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        (chip, area, rings, next): (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        buf: &mut [u8],
        (sta, ssid): ([u8; 6], &[u8]),
        pause: &mut dyn FnMut(),
    ) -> Option<frame::Bss> {
        const ANTENNA: u16 = 0x100B;
        let mut found: Option<frame::Bss> = None;
        // does anything hear us? the radio settings read back, then a
        // wildcard probe on channels 1, 6 and 11 and every answer sent to
        // us counted (Axim's AP answered none of six, wifistart-36)
        // R652: the 0x1000-range settings were all read back here
        // (wifistart-36..65); the firmware restarted itself within a few
        // commands after them in about half the runs, and never in 120
        // stress rounds without them (wifistart-63..65); three copy
        // straight from the MAC's registers (0x1001 0xFFFF0120, 0x1008
        // 0xFFFF0160, 0x1009 0xFFFF01CC), which Windows Mobile never reads.
        // Taken out.
        // R652: Windows Mobile's steady register and PHY values (rp-wmwifi,
        // its Wi-Fi working) written in: no answer either (wifistart-44),
        // taken out again.
        for ch in [1u8, 6, 11] {
            if chip.enable(ch, pause).is_err() {
                continue;
            }
            let mut probe = [0u8; 64];
            // R652: control bit 0 set (channels 6 and 11, wifistart-45..50)
            // stopped the firmware at the next command every time; clear
            let queued = frame::probe_request(
                &sta,
                b"",
                &[0x82, 0x84, 0x8B, 0x96],
                u16::from(ch),
                &mut probe,
            )
            .map(|n| chip.tx_send(area, &probe[..n], 10, false, pause));
            let (mut sent, mut answers, mut frames) = (None, 0u32, 0u32);
            let t = rt::ticks();
            while us_since(t) < 600_000 {
                if sent.is_none()
                    && let Ok(Some(d)) = chip.tx_done(area, pause)
                {
                    sent = Some(d.result);
                }
                let f = match chip.rx_take(rings.rx_desc(*next), pause) {
                    Ok(Some(f)) => f,
                    Ok(None) => {
                        pause();
                        continue;
                    }
                    Err(_) => break,
                };
                let got = chip.rx_frame(&f, buf, pause).unwrap_or(0);
                let _ = chip.rx_give_back(&f, pause);
                *next = (*next + 1) % rings.rx_n;
                frames += 1;
                if got >= 10 && buf[0] == 0x50 && buf[4..10] == sta {
                    answers += 1;
                }
            }
            let _ = writeln!(
                out,
                "  wildcard probe on {ch}: queued {queued:?}, sent {sent:02X?}, {answers} answers to us in {frames} frames"
            );
        }
        log_infos(out, chip, "after the probes");
        // R652's outside receiver (2026-12-09): 293 beacons for "RetroPane
        // TX test" on channel 6 through this send path, all finished; the
        // owner's phone never listed it (wifistart-46.txt)
        // R652's decisive test: channel 11 taken once, then 8 s of listening
        // with no command at all, frames counted each second (does the
        // radio stop by time, or after a command sent while frames land?)
        if chip.enable(11, pause).is_ok() {
            let mut per = [0u32; 8];
            let t = rt::ticks();
            while us_since(t) < 8_000_000 {
                let f = match chip.rx_take(rings.rx_desc(*next), pause) {
                    Ok(Some(f)) => f,
                    Ok(None) => {
                        pause();
                        continue;
                    }
                    Err(_) => break,
                };
                let _ = chip.rx_frame(&f, buf, pause);
                let _ = chip.rx_give_back(&f, pause);
                *next = (*next + 1) % rings.rx_n;
                per[((us_since(t) / 1_000_000) as usize).min(7)] += 1;
            }
            let _ = writeln!(
                out,
                "  8 s on channel 11, no commands: frames each second {per:?}, status {:#06X}",
                chip.read(rp_drv_acx100::reg::IRQ_STATUS)
            );
        }
        log_infos(out, chip, "after the 8 s");
        let mut q = [0u8; 6];
        q[..2].copy_from_slice(&ANTENNA.to_le_bytes());
        q[2..4].copy_from_slice(&2u16.to_le_bytes());
        let mut a = [0u32; 2];
        let was = match chip.command(rp_drv_acx100::cmd::INTERROGATE, &q, &mut a, 100, pause) {
            Ok(()) => (a[1] & 0xFF) as u8,
            Err(e) => {
                let _ = writeln!(out, "  antennas: the setting not read: {e:?}");
                return None;
            }
        };
        let _ = writeln!(out, "  antennas: the chip starts at {was:#04X}");
        let mut best = (was, (0u32, 0u32, false));
        // R652: the sweep (0x00-0xA0 over the low bits) stopped the firmware
        // at its second value every run (0x2D after 0x0D, wifistart-46..52,
        // status 0 then 0x4000): the chip's own setting only, from here
        for v in [was & 0xE0] {
            let v = (was & 0x1F) | v;
            let t = rt::ticks();
            while area.in_flight() > 0 && us_since(t) < 300_000 {
                let _ = chip.tx_done(area, pause);
            }
            q[4] = v;
            if let Err(e) = chip.command(rp_drv_acx100::cmd::CONFIGURE, &q, &mut [], 100, pause) {
                let (irq, head, came) = chip.mailbox_state(20_000, pause);
                let _ = writeln!(
                    out,
                    "  antennas {v:#04X}: refused: {e:?} (status {irq:#06X}, mailbox {head:#010X}, done {came:?})"
                );
                continue;
            }
            if let Err(e) = chip.enable(11, pause) {
                let _ = writeln!(out, "  antennas {v:#04X}: channel 11 not taken: {e:?}");
                continue;
            }
            let mut probe = [0u8; 64];
            let queued = frame::probe_request(
                &sta,
                ssid,
                &[0x82, 0x84, 0x8B, 0x96],
                u16::from(v),
                &mut probe,
            )
            .map(|n| chip.tx_send(area, &probe[..n], 10, false, pause));
            let (mut sent, mut frames, mut ap, mut axim, mut level) = (None, 0u32, 0u32, 0u32, 0u8);
            // R648: up to 8 access points: BSSID, [min, max] of the four
            // signal bytes, beacons counted
            let mut sig = [([0u8; 6], [[0u8; 4]; 2], 0u32); 8];
            // probe responses sent to us: the AP heard our probe
            let mut answers = 0u32;
            let t = rt::ticks();
            while us_since(t) < 800_000 {
                if sent.is_none()
                    && let Ok(Some(d)) = chip.tx_done(area, pause)
                {
                    sent = Some((d.result, us_since(t)));
                }
                let f = match chip.rx_take(rings.rx_desc(*next), pause) {
                    Ok(Some(f)) => f,
                    Ok(None) => {
                        pause();
                        continue;
                    }
                    Err(_) => break,
                };
                let got = chip.rx_frame(&f, buf, pause).unwrap_or(0);
                // R648: each access point's beacons, the buffer header's
                // +6 and +7 and the descriptor's +2B and +2C (min, max)
                if got >= 22 && buf[0] == 0x80 {
                    let h = chip.rx_head(&f, pause).unwrap_or([0; 12]);
                    let v = [h[6], h[7], f.tail[3], f.tail[4]];
                    let mut id = [0u8; 6];
                    id.copy_from_slice(&buf[16..22]);
                    let slot = sig
                        .iter()
                        .position(|e| e.0 == id)
                        .or_else(|| sig.iter().position(|e| e.2 == 0));
                    if let Some(i) = slot {
                        let e = &mut sig[i];
                        if e.2 == 0 {
                            *e = (id, [v, v], 0);
                        }
                        for k in 0..4 {
                            e.1[0][k] = e.1[0][k].min(v[k]);
                            e.1[1][k] = e.1[1][k].max(v[k]);
                        }
                        e.2 += 1;
                    }
                }
                let _ = chip.rx_give_back(&f, pause);
                *next = (*next + 1) % rings.rx_n;
                frames += 1;
                if got >= 16 && buf[11..16] == [0x2a, 0x6f, 0xac, 0xfd, 0x51] {
                    ap += 1;
                    if buf[0] == 0x50 && buf[4..10] == sta {
                        answers += 1;
                    }
                    level = level.max(f.tail[4]);
                    if let Ok(b) = frame::parse_bss(&buf[..got])
                        && b.name() == ssid
                    {
                        axim += 1;
                        if found.is_none() && joinable(&b) && b.b_joins {
                            found = Some(b);
                            // its rates as sent (elements 1 and 50; the
                            // 0x80 bit marks a basic rate, the ones an
                            // access point answers and ACKs at)
                            let mut at = 36;
                            while at + 2 <= got {
                                let (id, len) = (buf[at], usize::from(buf[at + 1]));
                                if at + 2 + len > got {
                                    break;
                                }
                                if id == 1 || id == 50 {
                                    let _ = writeln!(
                                        out,
                                        "  {} rates (element {id}, frame {:#04X}): {:02X?}",
                                        core::str::from_utf8(ssid).unwrap_or("?"),
                                        buf[0],
                                        &buf[at + 2..at + 2 + len]
                                    );
                                }
                                at += 2 + len;
                            }
                        }
                    }
                }
            }
            let _ = writeln!(
                out,
                "  antennas {v:#04X}: probe queued {queued:?}, sent {sent:02X?}; {frames} frames, {answers} probe answers to us, {ap} from the Upstairs radio ({axim} naming the network), best level {level:#04X}"
            );
            for (id, mm, n) in sig.iter().filter(|e| e.2 > 0) {
                let _ = writeln!(
                    out,
                    "    R648 beacons from ..{:02x}:{:02x}:{:02x}: {n}, head +6 {}-{}, +7 {}-{}, descriptor +2B {}-{}, +2C {}-{}",
                    id[3],
                    id[4],
                    id[5],
                    mm[0][0],
                    mm[1][0],
                    mm[0][1],
                    mm[1][1],
                    mm[0][2],
                    mm[1][2],
                    mm[0][3],
                    mm[1][3]
                );
            }
            // the chip's state after the try: its interrupt status, the
            // ring's place and each receive descriptor's control byte (the
            // radio stops after ~3 s, wifistart-25..27)
            let _ = write!(
                out,
                "    status {:#06X}, ring at {}, {} in flight, controls",
                chip.read(rp_drv_acx100::reg::IRQ_STATUS),
                *next,
                area.in_flight()
            );
            for i in 0..rings.rx_n {
                let mut c = [0u8; 1];
                let _ = chip.read_bytes(
                    rings.rx_desc(i) + rp_drv_acx100::rx::CTL as u32,
                    &mut c,
                    pause,
                );
                let _ = write!(out, " {:02X}", c[0]);
            }
            let _ = writeln!(out);
            let score = (ap, frames, sent.is_some());
            if score > best.1 {
                best = (v, score);
            }
        }
        q[4] = best.0;
        let kept = chip.command(rp_drv_acx100::cmd::CONFIGURE, &q, &mut [], 100, pause);
        let _ = writeln!(out, "  antennas: {:#04X} kept ({kept:?})", best.0);
        log_infos(out, chip, "after the antennas");
        if let Some(b) = &found {
            let _ = writeln!(
                out,
                "  heard {} on channel {} ({}): joined without a scan",
                core::str::from_utf8(ssid).unwrap_or("?"),
                b.channel,
                security(b)
            );
        }
        found
    }

    /// The network named `ssid` listened for alone when the quick scan
    /// missed it: three passes over every channel, 250 ms on each (two
    /// beacon intervals and a half), until heard. Its scan entry (an
    /// access point that sends no 802.11b rate is reported, not taken).
    /// No probes: a send before a channel change stalls the firmware, and
    /// the firmware's own scan delivered no frame to the ring (R652).
    #[inline(never)]
    fn listen_for<B: rp_hal_api::RegisterBus>(
        out: &mut impl Write,
        (chip, area, rings, next): (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        buf: &mut [u8],
        (sta, ssid): ([u8; 6], &[u8]),
        pause: &mut dyn FnMut(),
    ) -> Option<frame::Bss> {
        let name = core::str::from_utf8(ssid).unwrap_or("?");
        let t0 = rt::ticks();
        let t = rt::ticks();
        while area.in_flight() > 0 && us_since(t) < 200_000 {
            let _ = chip.tx_done(area, pause);
        }
        for pass in 1..=3 {
            for channel in 1..=CHANNELS {
                // the last probe's send ended before the channel changes
                // (R652)
                let t = rt::ticks();
                while area.in_flight() > 0 && us_since(t) < 200_000 {
                    let _ = chip.tx_done(area, pause);
                }
                if chip.enable(channel, pause).is_err() {
                    let _ = writeln!(out, "  listening for {name}: channel {channel} not taken");
                    continue;
                }
                let mut queued = Ok(false);
                // asked by name: Axim's AP is heard only answering a probe,
                // never by its beacons (wifistart-6/7/16/18), and Windows
                // Mobile's list comes from its active scan
                let mut probe = [0u8; 64];
                if let Some(n) = frame::probe_request(
                    &sta,
                    ssid,
                    &[0x82, 0x84, 0x8B, 0x96],
                    pass * 16 + u16::from(channel),
                    &mut probe,
                ) {
                    queued = chip.tx_send(area, &probe[..n], 10, false, pause);
                }
                let (mut sent, mut frames, mut ap) = (None, 0u32, 0u32);
                let t = rt::ticks();
                while us_since(t) < 250_000 {
                    if sent.is_none()
                        && let Ok(Some(d)) = chip.tx_done(area, pause)
                    {
                        sent = Some((d.result, us_since(t)));
                    }
                    let f = match chip.rx_take(rings.rx_desc(*next), pause) {
                        Ok(Some(f)) => f,
                        Ok(None) => {
                            pause();
                            continue;
                        }
                        Err(_) => break,
                    };
                    let got = chip.rx_frame(&f, buf, pause).unwrap_or(0);
                    let _ = chip.rx_give_back(&f, pause);
                    *next = (*next + 1) % rings.rx_n;
                    frames += 1;
                    if got >= 16 && buf[11..16] == [0x2a, 0x6f, 0xac, 0xfd, 0x51] {
                        ap += 1;
                    }
                    if let Ok(b) = frame::parse_bss(&buf[..got])
                        && b.name() == ssid
                        && joinable(&b)
                    {
                        let _ = writeln!(
                            out,
                            "  listening for {name}: heard on channel {} in pass {pass} ({}), level {:#04X}, snr {:#04X}, after {} us{}",
                            b.channel,
                            security(&b),
                            f.tail[4],
                            f.tail[3],
                            us_since(t0),
                            if b.b_joins {
                                ""
                            } else {
                                ", but it sends no 802.11b rate"
                            }
                        );
                        return b.b_joins.then_some(b);
                    }
                }
                if pass == 1 || channel == 11 {
                    let _ = writeln!(
                        out,
                        "  listening for {name}, pass {pass} channel {channel}: probe queued {queued:?}, sent {sent:02X?}, {frames} frames, {ap} from the Upstairs radio, {} in flight",
                        area.in_flight()
                    );
                }
            }
        }
        let _ = writeln!(
            out,
            "  listening for {name}: not heard in 3 passes, {} us",
            us_since(t0)
        );
        None
    }

    /// The secret step 9 works from.
    struct Secret {
        pmk: [u8; 32],
        pmk_us: u64,
        snonce: [u8; 32],
        wpa3: bool,
        real: bool,
    }

    impl Drop for Secret {
        fn drop(&mut self) {
            self.pmk.fill(0);
        }
    }

    /// [`NETWORK_FILE`]'s name and passphrase (8 to 63 characters, as
    /// WPA's passphrase is): `None` if it doesn't read so.
    fn network(f: &[u8]) -> Option<(&[u8], &[u8])> {
        fn line(s: &[u8]) -> &[u8] {
            s.strip_suffix(b"\r").unwrap_or(s)
        }
        let mut it = f.split(|&b| b == b'\n');
        let name = line(it.next()?);
        let pass = line(it.next()?);
        (!name.is_empty() && name.len() <= 32 && (8..=63).contains(&pass.len()))
            .then_some((name, pass))
    }

    /// ADR-0029's generator from source A: the 32 kHz crystal's ticks
    /// taken as interrupts, each timed by the core clock as the IRQ path
    /// is entered (`rp-noise` run 4's way, 0.0629 bit a sample on the
    /// X51v), into the SHA-256 pool under both health tests; `None` (and
    /// no join) if a test fails or the ticks don't come.
    #[inline(never)]
    fn generator(out: &mut impl Write) -> Option<Generator> {
        // OS timer channel 5 counts the 32 kHz clock only with OMCR bit 6
        // (entropy.md): 0xC1
        const CH: u8 = 5;
        const MODE: u32 = 0xC1;
        // 10 ms at 624 MHz: hundreds of ticks
        const TIMEOUT: u32 = 6_240_000;
        let t0 = rt::ticks();
        rt::cycle_counter_start();
        let Some(mut ost) = rt::take_ost_channels() else {
            let _ = writeln!(out, "  the generator: no OS timer channels");
            return None;
        };
        let limit = rt::run_limit_ms();
        rt::disarm_run_limit();
        let Some(mut line) = rt::take_irq(irq::OST_4_11) else {
            let _ = writeln!(out, "  the generator: the timer interrupt taken");
            if let Some(ms) = limit {
                rt::arm_run_limit(ms);
            }
            return None;
        };
        ost.set_mode(CH, 0);
        ost.set_mode(CH, MODE);
        ost.set_count(CH, 0);
        let mut pool = Pool::new(drbg::SOURCE_A_MILLIBITS);
        let wait = |line: &mut rt::IrqLine| {
            let t = rt::cycles();
            while !line.take() {
                if rt::cycles().wrapping_sub(t) > TIMEOUT {
                    return false;
                }
            }
            true
        };
        let mut at = ost.count(CH).wrapping_add(2);
        rt::irq_disable();
        ost.arm_match(CH, at);
        line.done();
        rt::irq_enable();
        let mut ok = wait(&mut line);
        let mut prev = rt::last_irq_cycles();
        let mut missed = 0u32;
        while ok && pool.samples() < NOISE_SAMPLES {
            rt::irq_disable();
            at = at.wrapping_add(1);
            ost.arm_match(CH, at);
            line.done();
            rt::irq_enable();
            if pool.samples() % 4096 == 0 {
                rt::check_in();
            }
            if !wait(&mut line) {
                // a match already past: resynchronised, not counted
                missed += 1;
                rt::irq_disable();
                at = ost.count(CH).wrapping_add(2);
                ost.arm_match(CH, at);
                line.done();
                rt::irq_enable();
                ok = missed < 100 && wait(&mut line);
                prev = rt::last_irq_cycles();
                continue;
            }
            let c = rt::last_irq_cycles();
            pool.add(c.wrapping_sub(prev) as u16);
            prev = c;
        }
        rt::irq_disable();
        ost.disarm_match(CH);
        ost.set_mode(CH, 0);
        drop(line);
        if let Some(ms) = limit {
            rt::arm_run_limit(ms);
        }
        // mixed, credited nothing: every other IRQ's timing so far
        let (words, n) = rt::irq_pool();
        for w in words {
            pool.mix(&w.to_le_bytes());
        }
        pool.mix(&n.to_le_bytes());
        pool.mix(&rt::ticks().to_le_bytes());
        let (samples, credited) = (pool.samples(), pool.credited());
        match pool.seed() {
            Ok(seed) => {
                let _ = writeln!(
                    out,
                    "  the generator: {samples} samples of the 32 kHz crystal's jitter, {credited} bits credited (256 needed), both health tests passed, {missed} ticks resynchronised, in {} us",
                    us_since(t0)
                );
                Some(Generator::new(seed))
            }
            Err(e) => {
                let _ = writeln!(
                    out,
                    "  the generator refused: {e:?} after {samples} samples, {missed} ticks resynchronised: no key made, no join"
                );
                None
            }
        }
    }

    /// Every transmitter the scan heard, by its address (the frame's
    /// second address): how many frames, on which channels, of which
    /// kinds, at which rates, and the first one's descriptor tail (R648,
    /// R650).
    struct Transmitters {
        a: [[u8; 6]; 48],
        n: [u16; 48],
        channels: [u16; 48],
        /// Bit `type * 16 + subtype` for each kind seen.
        kinds: [u64; 48],
        rates: [[u8; 2]; 48],
        tail: [[u8; 12]; 48],
        used: usize,
        /// The networks heard, each once (the scan's own table: an area
        /// with dozens of networks in reach, the owner's home 2026-12-09).
        nets: [[u8; 6]; 48],
        n_nets: usize,
        /// Frames with no second address (ACK, CTS) and frames past the
        /// table.
        short: u32,
        over: u32,
    }

    /// R655 (3): whether step 10 reads the battery's current. It switches
    /// CPLD `0x1E`'s AUX mux (Dell's `battdrvr` owns those bits), so by the
    /// board-bit rule it runs only with the owner watching (R656).
    const METER_ON: bool = false;
    /// The touch chip's select (GPIO24, a plain output: audio-s1's way).
    const TS_CS: u8 = 24;

    /// The battery's current, read as Windows Mobile's `battdrvr` reads it
    /// (docs/hw/cpld.md `0x1E`, touch.md "The AUX input"): the AUX mux set
    /// to the current sense (bits 1, 2, 4 = 1, 0, 0), 100 ms to settle,
    /// the TSC2046's AUX input single-ended, and Dell's scale
    /// (`0x023dec30`): mA = (raw x 30000 / 4096, in tenths of a mV) x 0.04019; wifistart-106 read 342-359 mA, Windows Mobile 235-345.
    struct Meter {
        gpio: Gpio<rp_hal_pxa27x::Mmio>,
        cpld: Cpld<rp_hal_pxa27x::Mmio, rp_drv_cpld::handover::Table<'static>>,
        ssp: rp_drv_pxa_ssp::Ssp<rp_hal_pxa27x::Mmio>,
        /// The last reading's 0x1E low bits as found and raw VBAT.
        last: (u16, u16, u16),
    }

    impl Meter {
        fn new(
            mut gpio: Gpio<rp_hal_pxa27x::Mmio>,
            cpld: Cpld<rp_hal_pxa27x::Mmio, rp_drv_cpld::handover::Table<'static>>,
            ssp: rp_hal_pxa27x::Mmio,
        ) -> Self {
            gpio.make_output(TS_CS, true);
            gpio.set_function(TS_CS, 0);
            let mut ssp = rp_drv_pxa_ssp::Ssp::new(ssp);
            ssp.configure_spi(2_600_000);
            Self {
                gpio,
                cpld,
                ssp,
                last: (0, 0, 0),
            }
        }

        /// One conversion: the command, then the two result bytes.
        fn convert(&mut self, cmd: u8) -> u16 {
            use rp_hal_api::SpiBus as _;
            self.gpio.write(TS_CS, false);
            let _ = self.ssp.transfer(cmd);
            let hi = self.ssp.transfer(0);
            let lo = self.ssp.transfer(0);
            self.gpio.write(TS_CS, true);
            rp_drv_tsc2046::decode(hi, lo)
        }

        /// One AUX reading at mux setting `mux` as Dell reads it (`0xE4`,
        /// 100 ms after the switch), the mux put back.
        fn aux(&mut self, mux: u16) -> u16 {
            let was = self.cpld.shadow(0x1E) & 7;
            self.cpld.clear(0x1E, 7);
            self.cpld.set(0x1E, mux);
            let t = rt::ticks();
            while us_since(t) < 100_000 {
                rt::check_in();
            }
            let _ = self.convert(0xE4);
            let v = self.convert(0xE4);
            let _ = self.convert(rp_drv_tsc2046::command(rp_drv_tsc2046::channel::X));
            self.cpld.clear(0x1E, 7);
            self.cpld.set(0x1E, was);
            v
        }

        /// The battery's voltage in mV (mux 0: Dell's `raw x 30000 / 4096
        /// x 1.5`).
        fn battery_mv(&mut self) -> u32 {
            u32::from(self.aux(0)) * 4500 / 4096
        }

        /// Waits up to `secs` for the dock's power to be in (`want_in`: the
        /// battery gives nothing, the current line reads 0) or out (it
        /// reads above 0); whether it came. Two readings in a row agree
        /// first, so a moment's contact doesn't count.
        fn wait_cable(&mut self, want_in: bool, secs: u32) -> bool {
            let t = rt::ticks();
            let mut agree = 0;
            while us_since(t) < u64::from(secs) * 1_000_000 {
                let raw = self.aux(1);
                if (raw == 0) == want_in {
                    agree += 1;
                    if agree >= 2 {
                        return true;
                    }
                } else {
                    agree = 0;
                }
            }
            false
        }

        /// Every AUX mux setting Dell's `battdrvr` uses (voltage 0,
        /// current 1, thermistor 2, type 3, unknown 6), each read as Dell
        /// reads it (`0xE4`: single-ended, the reference off) and with
        /// the internal 2.5 V reference on (`0xE7`); the mux put back.
        fn survey(&mut self) -> [(u8, u16, u16); 5] {
            let was = self.cpld.shadow(0x1E) & 7;
            let mut r = [(0u8, 0u16, 0u16); 5];
            for (slot, mux) in r.iter_mut().zip([0u8, 1, 2, 3, 6]) {
                self.cpld.clear(0x1E, 7);
                self.cpld.set(0x1E, u16::from(mux));
                let t = rt::ticks();
                while us_since(t) < 100_000 {
                    rt::check_in();
                }
                let _ = self.convert(0xE4);
                let dell = self.convert(0xE4);
                let _ = self.convert(0xE7);
                let ours = self.convert(0xE7);
                *slot = (mux, dell, ours);
            }
            let _ = self.convert(rp_drv_tsc2046::command(rp_drv_tsc2046::channel::X));
            self.cpld.clear(0x1E, 7);
            self.cpld.set(0x1E, was);
            r
        }

        /// The battery's current in mA and the mean raw reading (eight
        /// conversions), the mux put back as found.
        fn ma(&mut self) -> (u32, u16) {
            let was = self.begin();
            let t = rt::ticks();
            loop {
                let gone = us_since(t);
                if gone >= 100_000 {
                    break;
                }
                nap((100_000 - gone) as u32);
            }
            let (ma, raw) = self.sample();
            self.end(was);
            // the battery's voltage too (the TSC2046's own VBAT input,
            // no mux): a check the link to the chip works
            let vbat = self.convert(rp_drv_tsc2046::command_single(
                rp_drv_tsc2046::single::VBAT,
                rp_drv_tsc2046::PD_REF_ON,
            ));
            let temp0 = self.convert(rp_drv_tsc2046::command_single(
                rp_drv_tsc2046::single::TEMP0,
                rp_drv_tsc2046::PD_REF_ON,
            ));
            let _ = self.convert(rp_drv_tsc2046::command(rp_drv_tsc2046::channel::X));
            self.last = (was, vbat, temp0);
            (ma, raw)
        }

        /// The AUX mux to the current sense (setting 1); the low bits it
        /// held, for [`Self::end`]. 100 ms to settle before a sample.
        fn begin(&mut self) -> u16 {
            let was = self.cpld.shadow(0x1E) & 7;
            self.cpld.clear(0x1E, 7);
            self.cpld.set(0x1E, 1);
            was
        }

        /// The current now (the mux already on it): eight conversions'
        /// mean, in mA and raw, the touch chip powered down after.
        fn sample(&mut self) -> (u32, u16) {
            let cmd = rp_drv_tsc2046::command_single(
                rp_drv_tsc2046::single::AUX,
                rp_drv_tsc2046::PD_REF_ON,
            );
            let _ = self.convert(cmd);
            let mut sum = 0u32;
            for _ in 0..8 {
                sum += u32::from(self.convert(cmd));
            }
            // powered down, the pen interrupt armed again
            let _ = self.convert(rp_drv_tsc2046::command(rp_drv_tsc2046::channel::X));
            let raw = (sum / 8) as u16;
            ((u32::from(raw) * 3000 >> 12) * 4019 / 10000, raw)
        }

        /// The mux put back as [`Self::begin`] found it.
        fn end(&mut self, was: u16) {
            self.cpld.clear(0x1E, 7);
            self.cpld.set(0x1E, was);
        }
    }

    /// The gateway (address, hardware address) step 10 found, for the
    /// measures after it.
    static GW: rt::Global<Option<([u8; 4], [u8; 6])>> = rt::Global::new(None);

    /// The ACX100's interrupt pin (acx100.md: GPIO107, falling).
    const WIFI_IRQ: u8 = 107;

    /// R657: the chip's interrupt line, taken once the gate is on.
    static WAKE: rt::Global<Option<rt::IrqLine>> = rt::Global::new(None);

    /// R657's count: naps, naps the chip ended, microseconds asleep.
    static NAPS: rt::Global<(u32, u32, u64)> = rt::Global::new((0, 0, 0));

    /// R657: the processor asleep (PXA270 idle mode, PWRMODE 1) until the
    /// chip's line falls or `max_us` passes (Windows Mobile's driver waits
    /// in its interrupt thread while the kernel idles the core; ours
    /// sleeps in place, bounded so the ring is read well inside the
    /// firmware's ~150 ms). Busy only before the line is taken.
    fn nap(max_us: u32) {
        if !WAKE.with(|w| w.is_some()) {
            rt::check_in();
            return;
        }
        let t = rt::ticks();
        let at = t.wrapping_add((u64::from(max_us) * u64::from(rt::TICK_HZ) / 1_000_000) as u32);
        rt::sleep_until(at, || false);
        let woke = WAKE.with(|w| {
            w.as_mut().is_some_and(|l| {
                let fired = l.take();
                if fired {
                    l.done();
                }
                fired
            })
        });
        let slept = us_since(t);
        NAPS.with(|n| {
            n.0 += 1;
            n.1 += u32::from(woke);
            n.2 += slept;
        });
        rt::check_in();
    }

    /// The link served for `us` with the processor asleep between frames:
    /// sends finished to the rate chooser, frames in given back, a nap
    /// (at most 20 ms) whenever nothing came.
    fn serve_idle<B: rp_hal_api::RegisterBus>(
        (chip, area, rings, next): (
            &mut Window<B>,
            &mut rp_drv_acx100::TxArea,
            &rp_drv_acx100::Rings,
            &mut u16,
        ),
        pause: &mut dyn FnMut(),
        us: u64,
    ) {
        let t = rt::ticks();
        loop {
            let gone = us_since(t);
            if gone >= us {
                return;
            }
            let mut did = false;
            while let Ok(Some(d)) = chip.tx_done(area, pause) {
                rate_done(&d);
                did = true;
            }
            if let Ok(Some(f)) = chip.rx_take(rings.rx_desc(*next), pause) {
                let _ = chip.rx_give_back(&f, pause);
                *next = (*next + 1) % rings.rx_n;
                did = true;
            }
            if did {
                rt::check_in();
            } else {
                nap((us - gone).min(20_000) as u32);
            }
        }
    }

    /// The association ID the access point gave (R655 (3): the firmware
    /// needs it to find us in a beacon's traffic map while dozing).
    static AID: rt::Global<u16> = rt::Global::new(0);

    /// One setting written (CONFIGURE `ie` with `body`); whether taken.
    fn configure<B: rp_hal_api::RegisterBus>(
        chip: &mut Window<B>,
        pause: &mut dyn FnMut(),
        ie: u16,
        body: &[u8],
    ) -> bool {
        let mut q = [0u8; 16];
        let n = 4 + body.len().min(12);
        q[..2].copy_from_slice(&ie.to_le_bytes());
        q[2..4].copy_from_slice(&(body.len().min(12) as u16).to_le_bytes());
        q[4..n].copy_from_slice(&body[..n - 4]);
        chip.command(rp_drv_acx100::cmd::CONFIGURE, &q[..n], &mut [], 100, pause)
            .is_ok()
    }

    /// A data path's protection: CCMP's key, or none on an open network
    /// (the same calls either way, so every step past the join runs on
    /// both). `Open` seals nothing and opens only unprotected frames;
    /// `Ccmp` opens only protected ones.
    enum Lk {
        Ccmp(ccmp::Key),
        Open,
    }

    impl Lk {
        /// Whether frames are sealed on this link.
        fn sealed(&self) -> bool {
            matches!(self, Self::Ccmp(_))
        }

        /// `buf[..len]` sealed (CCMP) or left as it is (open): its length.
        fn seal(&mut self, buf: &mut [u8], len: usize) -> Result<usize, ccmp::Refused> {
            match self {
                Self::Ccmp(k) => k.seal(buf, len),
                Self::Open => Ok(len),
            }
        }

        /// The body of frame `f`: opened with the key, or (open) the bytes
        /// after an unprotected frame's MAC header.
        fn open(&mut self, f: &mut [u8]) -> Result<core::ops::Range<usize>, ccmp::Refused> {
            match self {
                Self::Ccmp(k) => k.open(f),
                Self::Open => match ccmp::header_len(f) {
                    Some(n) if f[1] & 0x40 == 0 && n <= f.len() => Ok(n..f.len()),
                    _ => Err(ccmp::Refused::Malformed),
                },
            }
        }
    }

    /// Step 10's address and keys, kept for step 11 (off the stack).
    static KEPT: rt::Global<Option<([u8; 4], Lk, Lk)>> = rt::Global::new(None);

    /// R655 (2): the association's rate chooser (`rp_drv_acx100::ratectl`),
    /// set once joined; every data frame's rate from it, every result to it.
    static RATE: rt::Global<Option<rp_drv_acx100::ratectl::RateCtl>> = rt::Global::new(None);

    /// A data frame of `len` bytes: its rate and preamble (1 Mbit/s, long,
    /// before the join).
    fn data_rate(len: usize) -> (u8, bool) {
        RATE.with(|r| r.as_mut().map_or((10, false), |c| (c.pick(len), c.short())))
    }

    /// A finished send's result, to the rate chooser.
    fn rate_done(t: &rp_drv_acx100::TxDone) {
        RATE.with(|r| {
            if let Some(c) = r {
                c.report(t.asked, t.result[0] == 0, t.result[1], t.rate);
            }
        });
    }

    /// The scan's table, kept off `main`'s stack (the stack rule).
    static TX: rt::Global<Transmitters> = rt::Global::new(Transmitters::new());

    impl Transmitters {
        const fn new() -> Self {
            Self {
                a: [[0; 6]; 48],
                n: [0; 48],
                channels: [0; 48],
                kinds: [0; 48],
                rates: [[0xFF, 0]; 48],
                tail: [[0; 12]; 48],
                used: 0,
                nets: [[0; 6]; 48],
                n_nets: 0,
                short: 0,
                over: 0,
            }
        }

        /// Whether network `bssid` is heard here for the first time (kept
        /// once; a table full says yes again, never drops a network).
        fn first_heard(&mut self, bssid: &[u8; 6]) -> bool {
            if self.nets[..self.n_nets].contains(bssid) {
                return false;
            }
            if self.n_nets < self.nets.len() {
                self.nets[self.n_nets] = *bssid;
                self.n_nets += 1;
            }
            true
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

    /// Lines kept in memory while the radio works ([`held`]).
    struct Held {
        buf: [u8; HELD_BYTES],
        len: usize,
        on: bool,
    }

    /// The radio phase's lines: up to 30 KB (wifistart-60, with the
    /// memory dump); a full buffer goes out at once.
    const HELD_BYTES: usize = 32 * 1024;

    static HELD: rt::Global<Held> = rt::Global::new(Held {
        buf: [0; HELD_BYTES],
        len: 0,
        on: false,
    });

    /// Every line kept in memory (`on`) while the radio works, out to the
    /// run log (USB and card) at [`finish`] or when the buffer fills, and
    /// to the screen at [`Tee::release`]: a line written as it came cost
    /// 148 ms, longer than the chip's receive ring lasts unread (R652).
    fn held(on: bool) {
        HELD.with(|h| h.on = on);
        rp_hal_x51v::cardsink::hold(on);
    }

    /// Held lines out a line at a time, to the screen (`con`) and the run
    /// log, checking in between lines: 32 KiB written at once ran past the
    /// run limit (wifistart-73, after the WPA3 join).
    fn emit(mut con: Option<&mut Console<'_>>, bytes: &[u8]) {
        for line in bytes.split_inclusive(|&b| b == b'\n') {
            if let Some(c) = con.as_deref_mut() {
                let _ = c.write_str(core::str::from_utf8(line).unwrap_or(""));
            }
            devices::log_write(line);
            rt::check_in();
        }
    }

    fn finish() -> ! {
        // the radio done with: the held lines go out
        HELD.with(|h| {
            emit(None, &h.buf[..h.len]);
            h.len = 0;
            h.on = false;
        });
        rp_hal_x51v::cardsink::hold(false);
        rp_hal_x51v::cardsink::flush();
        let _ = writeln!(devices::RunLog, "{MARKER}");
        if devices::loader_present() {
            rt::delay_us(3_000_000);
        }
        rp_image::finish()
    }

    /// Writes to the screen and the run log.
    struct Tee<'a, 'b>(&'a mut Console<'b>);

    impl Tee<'_, '_> {
        /// The held lines onto the screen and out to the run log, the
        /// holding ended.
        fn release(&mut self) {
            let con = &mut *self.0;
            HELD.with(|h| {
                emit(Some(&mut *con), &h.buf[..h.len]);
                h.len = 0;
                h.on = false;
            });
            rp_hal_x51v::cardsink::hold(false);
        }
    }

    impl Write for Tee<'_, '_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let con = &mut *self.0;
            let kept = HELD.with(|h| {
                if !h.on || s.len() > HELD_BYTES {
                    return false;
                }
                if h.len + s.len() > HELD_BYTES {
                    emit(Some(&mut *con), &h.buf[..h.len]);
                    h.len = 0;
                }
                h.buf[h.len..h.len + s.len()].copy_from_slice(s.as_bytes());
                h.len += s.len();
                true
            });
            if !kept {
                let _ = con.write_str(s);
                devices::log_write(s.as_bytes());
            }
            Ok(())
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
