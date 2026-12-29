//! One board bit known only from Dell's code, changed for two seconds and
//! put back, with watched (R740, `docs/hw/cpld.md`).
//!
//! `RP_BOARDBIT=<step>` at the build picks the one step
//! (`rp_boardbit::Step::ALL`); without it nothing is changed. Every line is
//! on the card before the next write, so a hang names its bit. The SD step
//! can't write to a card without power: from there its lines stay in memory,
//! and the loader, which starts the card again itself, saves them.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed, with the step's name, once everything is put back.
pub const MARKER: &str = "RETROPANE-BOARDBIT-OK";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_boardbit::{Step, put, table_right, undo};
    use rp_drv_cpld::Cpld;
    use rp_drv_cpld::handover::{Source, Table};
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_pxa_gpio::{Gpio, mmc};
    use rp_hal_pxa27x::{Mmio, rt};
    use rp_hal_x51v::{MBX_VRAM_SIZE, cardsink, devices};

    rp_image::entry!(main);

    /// The infrared part's shutdown: high = off (docs/hw/serial.md).
    const IR_OFF: u8 = 81;
    /// A step's longest: its two seconds take no more, so past this it hangs.
    const STEP_LIMIT_MS: u32 = 5_000;
    /// Where an emulator's build fails on purpose (`emu-boardbit`): `fault`
    /// in the change, `crash` in its two seconds, `limit` past the limit.
    const FAIL: Option<&str> = option_env!("RP_BOARDBIT_FAIL");
    /// The registers the steps change.
    const SHOWN: [usize; 4] = [0x10, 0x14, 0x16, 0x1A];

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
        let name = option_env!("RP_BOARDBIT").unwrap_or("look");
        let _ = writeln!(out, "RetroPane: one board bit, step \"{name}\"");
        let done = match Step::named(name) {
            None => Err("no such step"),
            Some(Step::Infrared) => infrared(&mut out),
            Some(step) => cpld(&mut out, step),
        };
        if let (Ok(()), Some(s)) = (done, Step::named(name)) {
            let _ = writeln!(out, "\n{}\n", s.answers());
        }
        let _ = match done {
            Ok(()) => writeln!(out, "{} {name}", super::MARKER),
            Err(why) => writeln!(out, "NOT DONE: {why}"),
        };
        if devices::loader_present() {
            read_it();
        }
        rp_image::finish()
    }

    /// The slot's power steady before its lines go back to the controller.
    const POWER_STEADY_US: u32 = 10_000;

    /// What is changed now and how to undo it: the end's and a crash's one
    /// way back. The pins with the SD step: its lines go low before the
    /// power goes, and come back after it (`rp_drv_pxa_gpio::mmc`).
    enum Live {
        Board(
            Cpld<Mmio, Table<'static>>,
            Step,
            [u16; 4],
            Option<Gpio<Mmio>>,
        ),
        Pin(Gpio<Mmio>),
    }

    static LIVE: rt::Lend<Live> = rt::Lend::new();

    /// Whatever is changed put back; twice does it once. A crash and the
    /// time limit come through here too (`rp_image::on_crash`).
    fn put_back() {
        let _ = LIVE.with(|l| match l {
            Live::Board(c, step, found, lines) => {
                undo(c, *step, |at| {
                    SHOWN.iter().position(|r| *r == at).map_or(0, |i| found[i])
                });
                if let Some(g) = lines
                    && *step != Step::Look
                {
                    rt::delay_us(POWER_STEADY_US);
                    mmc::live(g);
                }
                *step = Step::Look;
            }
            Live::Pin(g) => g.write(IR_OFF, false),
        });
    }

    /// The change made, two seconds, and put back, all within
    /// [`STEP_LIMIT_MS`]: past it the run limit ends the step by the crash's
    /// way, which puts it back. Nothing is written to a card or the screen
    /// in between, so nothing there can fail for want of what is off.
    ///
    /// The change is a guarded call: a fault in it comes back here with the
    /// registers free, so they can be put back (a crash's way would find
    /// them still held). Whether it ran whole.
    fn step(live: Live, change: impl FnOnce(&mut Live)) -> bool {
        rp_image::on_crash(put_back);
        // (a panic in the guarded change ends the change, not the image)
        rp_image::catch_panics();
        let was = rt::run_limit_ms();
        rt::arm_run_limit(STEP_LIMIT_MS);
        let _ = LIVE.put(live);
        let ran = LIVE.with_guarded(|l| {
            change(l);
            // (the emulator's builds only: a failure at each place, 1.5 s
            // in, so the check sees the change from outside)
            if FAIL.is_some() {
                rt::delay_us(1_500_000);
            }
            assert!(FAIL != Some("fault"), "asked for");
        });
        let ran = matches!(ran, Some(Some(())));
        if ran {
            assert!(FAIL != Some("crash"), "asked for");
            while FAIL == Some("limit") {
                core::hint::spin_loop();
            }
            rt::delay_us(2_000_000);
        }
        put_back();
        match was {
            Some(ms) => rt::arm_run_limit(ms),
            None => rt::disarm_run_limit(),
        }
        ran
    }

    /// The words up long enough to read, before a change and after it.
    fn read_it() {
        for _ in 0..6 {
            rt::check_in();
            rt::delay_us(1_000_000);
        }
    }

    fn cpld(out: &mut impl Write, which: Step) -> Result<(), &'static str> {
        let (bus, table) = devices::take_cpld().ok_or("the board's chip is taken")?;
        let (mut c, source) = Cpld::adopt(bus, table);
        let found = SHOWN.map(|r| c.shadow(r));
        let _ = writeln!(out, "table: {}", source.name());
        for (r, v) in SHOWN.into_iter().zip(found) {
            // what reads back is the board's inputs, never what was written
            let _ = writeln!(out, "{r:02X}: holds {v:04X}, reads {:04X}", c.read(r));
        }
        if matches!(source, Source::Defaults(_)) || !table_right(&c) {
            return Err("the table can't be trusted");
        }
        if which == Step::Look {
            return Ok(());
        }
        if which
            .changes()
            .iter()
            .all(|&(r, m, to)| c.shadow(r) & m == to)
        {
            return Err("it is so already");
        }
        let mut lines = None;
        if which == Step::SdPower {
            let mut g = rt::take_gpio().map(Gpio::new).ok_or("the pins are taken")?;
            if !mmc::is_live(&mut g) {
                return Err("the card's lines aren't as every start leaves them");
            }
            lines = Some(g);
        }
        let _ = writeln!(out, "\n{}\n", which.watch());
        read_it();
        if lines.is_some() {
            let _ = writeln!(out, "next: GPIO32, 92, 109-112 low");
        }
        for &(r, bits, to) in which.changes() {
            let _ = writeln!(out, "next: {r:02X} bits {bits:04X} to {to:04X}");
        }
        // every line on the card and the card done writing
        cardsink::flush();
        if which == Step::SdPower {
            cardsink::hold(true);
        }
        let ran = step(Live::Board(c, which, found, lines), |l| {
            if let Live::Board(c, _, _, lines) = l {
                if let Some(g) = lines {
                    mmc::quiet(g);
                }
                which.changes().iter().for_each(|&ch| put(c, ch));
            }
        });
        let back = LIVE.with(|l| match l {
            Live::Board(c, _, _, lines) => (
                SHOWN.map(|r| c.shadow(r)),
                lines.as_mut().is_none_or(mmc::is_live),
            ),
            Live::Pin(_) => ([0; 4], true),
        });
        let (back, lines_back) = back.unwrap_or_default();
        let _ = write!(out, "put back:");
        for v in back {
            let _ = write!(out, " {v:04X}");
        }
        let _ = writeln!(out);
        match (back == found && lines_back, ran) {
            (true, true) => Ok(()),
            (true, false) => Err("a fault in the change"),
            (false, _) => Err("not as it was found"),
        }
    }

    fn infrared(out: &mut impl Write) -> Result<(), &'static str> {
        let mut g = rt::take_gpio().map(Gpio::new).ok_or("the pins are taken")?;
        let (is_out, function, level) = (g.is_output(IR_OFF), g.function(IR_OFF), g.read(IR_OFF));
        let _ = writeln!(
            out,
            "GPIO81: output {is_out}, function {function}, level {}",
            u8::from(level)
        );
        if !is_out || function != 0 || level {
            return Err("not the plain output at 0 every saved log shows");
        }
        let _ = writeln!(out, "\n{}\n", Step::Infrared.watch());
        read_it();
        let _ = writeln!(out, "next: GPIO81 to 1");
        cardsink::flush();
        let mut high = false;
        let ran = step(Live::Pin(g), |l| {
            if let Live::Pin(g) = l {
                g.write(IR_OFF, true);
                high = g.read(IR_OFF);
            }
        });
        let _ = writeln!(out, "it read {}; put back: 0", u8::from(high));
        ran.then_some(()).ok_or("a fault in the change")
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
