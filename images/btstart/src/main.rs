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

/// Where the user's own copies of TI's scripts are on the card.
pub const SCRIPT_DIR: &str = rp_bt_x51v::SCRIPT_DIR;

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_bt_x51v::{Shown, Uart, ask, bring_up, us_since};
    use rp_drv_brf6150::{Error, Port, hci};
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_hal_pxa27x::rt;
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    use super::MARKER;

    rp_image::entry!(main);

    /// Steps shown on the screen.
    const STEPS: u32 = 7;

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
        // 1-5. Power, the BTUART, the radio's version, TI's script checked
        // whole and run (`rp-bt-x51v`).
        let Some(mut port) = bring_up(&mut out, STEPS) else {
            finish()
        };
        let mut buf = [0u8; 260];

        // 6. The radio's address.
        let _ = writeln!(out, "step 6 of {STEPS}: the radio's address");
        match ask(&mut port, hci::READ_BD_ADDR, &mut buf) {
            Ok(a) if a.len() >= 6 => {
                let mut addr = [0u8; 6];
                addr.copy_from_slice(&a[..6]);
                let _ = writeln!(out, "  the radio's address {}", Shown(&addr));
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
        port.leave_as_found(&mut out);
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
            let _ = write!(
                out,
                "  {} class {:06X} {} dBm: ",
                Shown(&dv.found.addr),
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
