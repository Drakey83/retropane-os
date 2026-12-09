//! Wi-Fi's first device step (R444, docs/hw/acx100.md "The first device
//! step"): the ACX100 as Windows Mobile left it, **read only**.
//!
//! Rule 0: the textbook first step powers the chip up by its sequence and
//! loads the firmware; Windows Mobile already does both when its Wi-Fi is
//! switched on before the run, so this image switches nothing: no CPLD bit,
//! no GPIO direction, no memory-controller register. It reads:
//!
//! 1. The five Wi-Fi power bits from the CPLD's shared shadow (what Windows
//!    Mobile wrote; no bus read) and the reset line GPIO89's level.
//! 2. The memory controller's socket-0 timings and `MECR` as found.
//! 3. Only if every power bit is set and GPIO89 is low (the reset released): the window's first
//!    eight words read directly, then the chip ID through the address/data
//!    pair (the register's address to the window's `+4`, the answer at
//!    `+8`; `0x900` as Windows Mobile's driver reads it, `0x24` as
//!    acx-mac80211 does), the only writes it makes, into the chip's own
//!    address register. With Wi-Fi off it
//!    never touches the socket (an unpowered socket's read may hold the bus:
//!    the rp-unplug lesson, 2026-10-16).

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-WIFIPROBE-OK";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_cpld::Cpld;
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_pxa_gpio::Gpio;
    use rp_hal_api::RegisterBus;
    use rp_hal_pxa27x::rt;
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    rp_image::entry!(main);

    /// The ACX100's reset line (docs/hw/cpld.md): high while it runs.
    const WIFI_RESET: u8 = 89;
    /// The Wi-Fi power sequence's five CPLD bits, in order (cpld.md "Wi-Fi
    /// (ACX100) power-up"): (register, bit).
    const POWER_BITS: [(usize, u16); 5] = [
        (0x02, 0x0040),
        (0x1C, 0x0001),
        (0x16, 0x0004),
        (0x10, 0x2000),
        (0x10, 0x0008),
    ];
    /// The chip's ID, read through the pair at both addresses the two
    /// sources use (acx100.md): Windows Mobile's driver reads `0x900` and
    /// compares it with `0x8400104C` before it starts the chip;
    /// acx-mac80211 reads `0x24`.
    const ID_REGISTERS: [u32; 2] = [0x900, 0x24];
    /// The ID Windows Mobile's driver expects (`FUN_024efeb8`).
    const ACX100_ID: u32 = 0x8400_104C;
    /// The pair: the address word and the data word in the window.
    const PAIR_ADDR: usize = 0x04;
    const PAIR_DATA: usize = 0x08;
    /// Steps shown on the screen (the label-the-screen rule).
    const STEPS: u32 = 3;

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
        let _ = writeln!(out, "RetroPane Wi-Fi probe (read only)");
        let (Some(gpio_bus), Some((bus, table))) = (rt::take_gpio(), devices::take_cpld()) else {
            let _ = writeln!(out, "GPIO or CPLD unavailable");
            rp_image::fail("GPIO or CPLD unavailable")
        };
        // Read only: no `make_input` (the reset line may be an output
        // Windows Mobile drives; changing its direction could reset the
        // chip).
        let mut gpio = Gpio::new(gpio_bus);
        let (cpld, _) = Cpld::adopt(bus, table);

        // 1. The power bits as Windows Mobile wrote them, and the reset line.
        let _ = writeln!(out, "step 1 of {STEPS}: power as found");
        let mut all_on = true;
        for (k, &(reg, bit)) in POWER_BITS.iter().enumerate() {
            let on = cpld.shadow(reg) & bit != 0;
            all_on &= on;
            let _ = writeln!(
                out,
                "  power step {}: CPLD 0x{reg:02X} bit 0x{bit:04X} {}",
                k + 1,
                if on { "set" } else { "clear" }
            );
        }
        let reset_high = gpio.read(WIFI_RESET);
        let _ = writeln!(out, "  GPIO89 (reset) {}", u8::from(reset_high));

        // 2. The socket as Windows Mobile left it.
        let _ = writeln!(out, "step 2 of {STEPS}: socket 0 as found");
        let Some((_attr, mut common, t)) = devices::take_wifi() else {
            let _ = writeln!(out, "  the Wi-Fi windows are unavailable");
            finish()
        };
        let _ = writeln!(
            out,
            "  MCMEM0 0x{:08X} MCATT0 0x{:08X} MCIO0 0x{:08X} MECR 0x{:08X}",
            t[0], t[1], t[2], t[3]
        );

        // 3. The chip, only when powered and out of reset.
        let _ = writeln!(out, "step 3 of {STEPS}: the chip");
        // GPIO89 is the chip's reset, held high while it powers up and
        // low while it runs (AxDroid's board file; the X51v 2026-12-09:
        // 0 with Wi-Fi on): powered and low is running
        if !(all_on && !reset_high) {
            let _ = writeln!(
                out,
                "  Wi-Fi is off: the socket is not touched. For the read, switch Wi-Fi on in Windows Mobile before starting the run."
            );
            finish()
        }
        for w in 0..8usize {
            let v = common.read32(4 * w);
            let _ = writeln!(out, "  window +0x{:02X}: 0x{v:08X}", 4 * w);
            rt::check_in();
        }
        for reg in ID_REGISTERS {
            common.write32(PAIR_ADDR, reg);
            let id = common.read32(PAIR_DATA);
            let _ = writeln!(
                out,
                "  register 0x{reg:03X} through the pair: 0x{id:08X}{}",
                if id == ACX100_ID {
                    " (the ACX100's ID, as Windows Mobile's driver expects)"
                } else if id & 0xFFFF == 0x104C {
                    " (TI's vendor ID in the low half)"
                } else {
                    ""
                }
            );
        }
        finish()
    }

    fn finish() -> ! {
        let _ = writeln!(devices::RunLog, "{}", super::MARKER);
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
