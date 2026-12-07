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
//! The radio's firmware is the next step: where it goes is the MAC
//! firmware's answer to its memory map, which only the chip gives.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-WIFISTART-OK";

/// Where the user's own MAC firmware is on the card.
pub const MAC_FILE: &str = "RetroPane/wifi/acx100_dl.bin";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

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

    use super::{MAC_FILE, MARKER};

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
    /// Steps shown on the screen (the label-the-screen rule).
    const STEPS: u32 = 4;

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
        let (fat, rest) = rest.split_at_mut(FAT_ROOM);
        let Some(back) = rp_hal_mem::bytes_as_words_mut(&mut rest[..BACK_WORDS * 4]) else {
            let _ = writeln!(out, "  scratch not word-aligned");
            finish()
        };
        let len = match read_file(MAC_FILE, file, fat) {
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
            }
        }
        finish()
    }

    /// The file at `path` on the SD card into `buf`; its length.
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
