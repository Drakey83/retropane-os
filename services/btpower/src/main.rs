//! Bluetooth's power on its own (ADR-0033, R667; docs/hw/bluetooth.md
//! "The radio's power-up and power-down"): what the OS needs to use
//! Bluetooth with no Windows Mobile to switch the radio on. The BRF6150 is
//! powered up from off by Dell's sequence (read from `BTuartDMA.dll`, never
//! run by our code before), set up by TI's script and its address read;
//! then powered down by Dell's sequence and checked silent (no answer to
//! HCI Reset); then the whole cycle once more, so a second power-up is
//! shown to work too. The power is left as it was found. Watched by the
//! owner: these board bits are switched by our code for the first time.
//!
//! Rule 0: Windows Mobile powers the radio whenever Bluetooth is "on" in
//! its settings and leaves it powered while idle. Ours powers it only while
//! a bonded device or the Bluetooth screen needs it (ADR-0033 R7), so this
//! sequence runs on every use and must be proven both ways.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-BTPOWER-OK";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_bt_x51v::{Power, bring_up_on, power_down, power_up, powered, us_since};
    use rp_drv_cpld::Cpld;
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_pxa_gpio::Gpio;
    use rp_hal_pxa27x::rt;
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    use super::MARKER;

    rp_image::entry!(main);

    /// Steps shown on the screen.
    const STEPS: u32 = 8;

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
        let _ = writeln!(out, "RetroPane Bluetooth power");
        run(&mut out);
        finish()
    }

    #[inline(never)]
    fn run(out: &mut dyn Write) {
        let (Some(gpio_bus), Some((bus, table)), Some(scratch)) = (
            rt::take_gpio(),
            devices::take_cpld(),
            devices::take_scratch(),
        ) else {
            let _ = writeln!(out, "GPIO, CPLD or scratch memory unavailable");
            return;
        };
        let mut gpio = Gpio::new(gpio_bus);
        let (mut cpld, _) = Cpld::adopt(bus, table);
        let was_on = powered(&cpld);
        let _ = writeln!(
            out,
            "  found {}",
            if was_on {
                "on (Windows Mobile's Bluetooth on): powered down first"
            } else {
                "off"
            }
        );
        if was_on {
            power_down(&mut gpio, &mut cpld);
        }

        // 1-5: powered up from off, set up by TI's script (bring_up's
        // steps; step 1 powers it by Dell's sequence)
        let t0 = rt::ticks();
        let Some(mut port) =
            bring_up_on(out, STEPS, &mut gpio, &mut cpld, scratch, Power::Up, None)
        else {
            let _ = writeln!(out, "  the radio didn't come up from off");
            power_down(&mut gpio, &mut cpld);
            return;
        };
        let _ = writeln!(out, "  up and set up in {} ms", us_since(t0) / 1000);

        // 6. Its address.
        let _ = writeln!(out, "step 6 of {STEPS}: the radio's address");
        let mut buf = [0u8; 64];
        match rp_bt_x51v::ask(&mut port, rp_drv_brf6150::hci::READ_BD_ADDR, &mut buf) {
            Ok(a) if a.len() >= 6 => {
                let _ = writeln!(
                    out,
                    "  {:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                    a[5], a[4], a[3], a[2], a[1], a[0]
                );
            }
            other => {
                let _ = writeln!(out, "  no address: {:?}", other.map(<[u8]>::len));
            }
        }

        // 7. Powered down, and silent.
        let _ = writeln!(out, "step 7 of {STEPS}: powered down by Dell's sequence");
        power_down(&mut gpio, &mut cpld);
        let silent = rp_bt_x51v::ask(&mut port, rp_drv_brf6150::hci::RESET, &mut buf).is_err();
        let _ = writeln!(
            out,
            "  {}",
            if silent {
                "silent: no answer to HCI Reset"
            } else {
                "it still answered: not powered down"
            }
        );

        // 8. Up once more: the cycle repeats.
        let _ = writeln!(out, "step 8 of {STEPS}: up again");
        power_up(out, &mut gpio, &mut cpld);
        port.serial_reset();
        let again = rp_bt_x51v::ask(&mut port, rp_drv_brf6150::hci::RESET, &mut buf).is_ok() || {
            rt::delay_us(100_000);
            rp_bt_x51v::ask(&mut port, rp_drv_brf6150::hci::RESET, &mut buf).is_ok()
        };
        let _ = writeln!(
            out,
            "  {}",
            if again {
                "it answered HCI Reset again"
            } else {
                "no answer the second time"
            }
        );
        if !was_on {
            power_down(&mut gpio, &mut cpld);
            let _ = writeln!(out, "  left off, as found");
        } else {
            let _ = writeln!(out, "  left on, as found (Windows Mobile sets it up again)");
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
