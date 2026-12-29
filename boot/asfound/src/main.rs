//! What a start from the built-in flash must set itself, read as found
//! (R740, docs/design/flash-start.md): the day clock's trim (`RTTR`), the
//! reset's cause (`RCSR`) and the buttons' settling time (`KPKDI`).
//!
//! **Reading only.** Three reads, first thing, none with a side effect. No
//! board register, no flash, no card, no radio, no key. Nothing of ours
//! writes any of the three, so what is read is what ran before our loader:
//! Windows Mobile, or Dell's start code.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-ASFOUND-OK";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_hal_pxa27x::rt;
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    rp_image::entry!(main);

    fn main() -> ! {
        rt::init_mmu();
        let (trim, reset, keys) = rt::trims_found();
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
        let _ = writeln!(out, "RetroPane: three registers as found, READING ONLY");
        let _ = writeln!(out, "day clock's trim, RTTR: {trim:08X}");
        let _ = writeln!(out, "reset's cause, RCSR: {reset:08X}");
        let _ = match keys {
            Some(k) => writeln!(out, "buttons' settling time, KPKDI: {k:08X}"),
            None => writeln!(out, "KPKDI not read: the keypad's clock is off"),
        };
        let _ = writeln!(
            out,
            "start unknown here: Windows Mobile's if the loader's log says \"taken as WM's table\""
        );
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
