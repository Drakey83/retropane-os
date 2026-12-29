//! Test image for the crash path: started by the resident loader, it says
//! hello and crashes on purpose. The crash goes the way every image's crash
//! goes (`rp-image`'s crash path, quality audit C38): the serial line, the
//! crash box on screen, the run log, back to the loader, to the PC as a
//! crash, and onto the card as `crashlog.txt`. `cargo xtask emu` checks all
//! of it.
//!
//! It panics, unless built with one of the fault switches, which make it
//! fault instead (MMU on, so the bring-up map's unmapped 0x80000000 aborts):
//! `RP_CRASH_DATA` a data abort (a read there), `RP_CRASH_PREFETCH` a
//! prefetch abort (a jump there), `RP_CRASH_UNDEFINED` an undefined
//! instruction, `RP_CRASH_SWI` a system call with no handler,
//! `RP_CRASH_RUN_LIMIT` the soft run limit (a 1 s limit, then a spin with
//! interrupts off: the FIQ stops it), `RP_CRASH_LDRD` an `LDRD` off an
//! 8-byte boundary (the PXA27x's alignment fault, R790). `emu-crash` runs
//! them all.
//!
//! Built with frame pointers (xtask's list, ADR-0001): each crash's report
//! carries its backtrace (`CHAIN ...`), which `emu-crash` follows back to
//! `_start`.
//!
//! Before crashing it moves the visible plane to offset 0 of the 2700G's
//! memory, where Windows Mobile leaves it on a real X51v (the emulator
//! starts from reset, so the loader set one up at `FRAMEBUFFER_OFFSET`):
//! the crash box must show on that plane, not land off screen.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed before the deliberate crash.
pub const MARKER: &str = "RETROPANE-CRASH-TEST";

/// An address nothing is mapped at in the bring-up map.
pub const UNMAPPED: usize = 0x8000_0000;

/// Four words on an 8-byte boundary: the doubleword probe reads from the
/// second (R790).
#[repr(C, align(8))]
pub struct Eight(pub [u32; 4]);

/// The doubleword probe's words (plain RAM, no side effects).
pub static EIGHT: Eight = Eight([1, 2, 3, 4]);

/// The crash this build makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `panic!` (the default).
    Panic,
    /// A read of [`UNMAPPED`].
    DataAbort,
    /// A jump to [`UNMAPPED`].
    PrefetchAbort,
    /// `UDF #0`.
    Undefined,
    /// `SVC #0`, with no system-call handler.
    Swi,
    /// A spin past a 1 s run limit, interrupts off.
    RunLimit,
    /// An `LDRD` from plain RAM 4 bytes off an 8-byte boundary (R790: the
    /// PXA27x's alignment fault, which the emulator once let through).
    Doubleword,
}

/// Built with `RP_CRASH_BOARD` (the emulator's check of quality audit C39):
/// before crashing, it changes every kind of board state the loader keeps
/// (`rp_hal_x51v::board`): the amplifier and a `0x1C` bit, the backlight
/// (dark), a gamma word and the gamma enable, `MBXCLK`'s divider and
/// `M24CLK`. The loader must put each back. For the emulator: on the
/// device it would switch the speaker amplifier (an owned bit) for a
/// moment.
pub const BOARD: bool = option_env!("RP_CRASH_BOARD").is_some();

/// Built with `RP_CRASH_BOARD_DOCKED`: the same for an X51v with nobody
/// beside it (quality audit C39's crash on the device). Only what the OS
/// changes there every day: the backlight, the gamma table, the 3D clock
/// and the decoder's clock on or off, their dividers kept. No CPLD bit:
/// the amplifier could pop, and `0x1C` bit 2 is not proven.
pub const BOARD_DOCKED: bool = option_env!("RP_CRASH_BOARD_DOCKED").is_some();

/// Built with `RP_CRASH_DEAD_TIMER` (quality audit C126): the OS timer
/// stands still for this image from just before the crash, and the crash
/// must still get home. The loader reads the real timer again.
pub const DEAD_TIMER: bool = option_env!("RP_CRASH_DEAD_TIMER").is_some();

/// Built with `RP_CRASH_LEFTOVER`: a timer channel on the run limit's line
/// matched and left waiting before the program's start, as the X51v handed
/// over on 2026-12-26; the start must clear it and go on.
pub const LEFTOVER: bool = option_env!("RP_CRASH_LEFTOVER").is_some();

/// The crash this build makes, from the build switches (the first set wins,
/// in the order data, prefetch, undefined, SWI, run limit).
pub const KIND: Kind = if option_env!("RP_CRASH_DATA").is_some() {
    Kind::DataAbort
} else if option_env!("RP_CRASH_PREFETCH").is_some() {
    Kind::PrefetchAbort
} else if option_env!("RP_CRASH_UNDEFINED").is_some() || LEFTOVER {
    Kind::Undefined
} else if option_env!("RP_CRASH_SWI").is_some() {
    Kind::Swi
} else if option_env!("RP_CRASH_RUN_LIMIT").is_some() {
    Kind::RunLimit
} else if option_env!("RP_CRASH_LDRD").is_some() {
    Kind::Doubleword
} else {
    Kind::Panic
};

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_mbx_display::{Display, PixelFormat, Plane, X51V_VGA};
    use rp_drv_pxa_uart::PxaUart;
    use rp_hal_pxa27x::rt;

    use super::{BOARD, BOARD_DOCKED, DEAD_TIMER, EIGHT, KIND, Kind, LEFTOVER, MARKER, UNMAPPED};

    /// `RP_CRASH_BOARD`: every kind of kept board state changed (see
    /// [`BOARD`]); `regs` the 2700G's window.
    fn change_board(regs: &mut rp_hal_pxa27x::Mmio) {
        use rp_hal_api::RegisterBus;
        if let Some(bus) = rp_hal_x51v::devices::take_cpld() {
            let (mut c, _) = rp_drv_cpld::Cpld::adopt(bus.0, bus.1);
            let (a, u) = (c.shadow(0x14), c.shadow(0x1C));
            if a & 2 == 0 {
                c.set(0x14, 2)
            } else {
                c.clear(0x14, 2)
            }
            if u & 4 == 0 {
                c.set(0x1C, 4)
            } else {
                c.clear(0x1C, 4)
            }
        }
        if let Some(mut p) = rt::take_pwm0() {
            p.write32(rp_drv_pxa_pwm::reg::DCR, 0);
        }
        {
            use rp_drv_mbx_display::{clock::MBXCLK, reg};
            let g = regs.read32(reg::GFXGAM0);
            regs.write32(reg::GFXGAM0, g ^ 0x0001_0101);
            let s = regs.read32(reg::GSCTRL);
            regs.write32(reg::GSCTRL, s ^ (1 << 26));
            let m = regs.read32(MBXCLK);
            rp_drv_mbx_display::clock::restore(regs, m ^ (1 << 2));
            let v = regs.read32(rp_drv_mved::M24CLK);
            regs.write32(rp_drv_mved::M24CLK, v ^ (1 << 1));
        }
        let _ = writeln!(
            rp_hal_x51v::devices::RunLog,
            "{MARKER}: the board changed (amplifier, 0x1C bit 2, backlight dark, gamma, MBXCLK, M24CLK)"
        );
    }

    /// `RP_CRASH_BOARD_DOCKED`: see [`BOARD_DOCKED`]. What was found is
    /// logged beside what was written.
    fn change_docked(regs: &mut rp_hal_pxa27x::Mmio) {
        use rp_drv_mbx_display::{clock, reg};
        use rp_drv_mved::{M24CLK, m24clk_on};
        use rp_hal_api::RegisterBus;
        let duty = rt::take_pwm0().map(|mut p| {
            let was = p.read32(rp_drv_pxa_pwm::reg::DCR);
            p.write32(rp_drv_pxa_pwm::reg::DCR, was / 2);
            (was, p.read32(rp_drv_pxa_pwm::reg::DCR))
        });
        let g = regs.read32(reg::GFXGAM0);
        regs.write32(reg::GFXGAM0, g ^ 0x0001_0101);
        let m = regs.read32(clock::MBXCLK);
        let other = if clock::has_3d(m) {
            clock::two_d_only(m)
        } else {
            clock::with_3d(m)
        };
        clock::restore(regs, other);
        let v = regs.read32(M24CLK);
        regs.write32(M24CLK, if v & 1 == 0 { m24clk_on(v) } else { v & !1 });
        let _ = writeln!(
            rp_hal_x51v::devices::RunLog,
            "{MARKER}: the board changed, (found, now): the backlight's duty {duty:x?}, gamma word 0 ({g:x}, {:x}), MBXCLK ({m:x}, {:x}), M24CLK ({v:x}, {:x})",
            regs.read32(reg::GFXGAM0),
            regs.read32(clock::MBXCLK),
            regs.read32(M24CLK)
        );
        rp_hal_x51v::cardsink::flush();
    }

    /// `RP_CRASH_LEFTOVER`: channel 5 matched, its interrupt allowed.
    fn leave_one_waiting() {
        let Some(mut t) = rt::take_ost_channels() else {
            return;
        };
        t.set_mode(5, 0x82); // its own counter, 1 ms
        t.arm_match(5, 2);
        t.set_count(5, 0);
        rt::delay_us(10_000);
        let _ = writeln!(
            rp_hal_x51v::devices::RunLog,
            "left waiting: channel 5 matched {}",
            t.status().0 & 1 << 5 != 0
        );
    }

    rp_image::entry!(main);

    fn main() -> ! {
        if let Some(bus) = rt::take_ffuart() {
            let mut uart = PxaUart::new(bus);
            uart.init(115_200);
            let _ = writeln!(uart, "{MARKER}");
        }
        let _ = writeln!(
            rp_hal_x51v::devices::RunLog,
            "{MARKER}: crashing on purpose ({KIND:?})"
        );
        if LEFTOVER {
            leave_one_waiting();
        }
        if KIND != Kind::Panic {
            rt::init_mmu();
            if let Some(l) = rt::fiq_left() {
                let _ = writeln!(
                    rp_hal_x51v::devices::RunLog,
                    "found waiting and cleared: FIQ {:x}, timer matched {:x}",
                    l.waiting,
                    l.matched
                );
            }
            guarded_faults();
        } else if DEAD_TIMER {
            rt::init_mmu();
        }
        if let Some((mut regs, _vram)) = rp_image::take_mbx() {
            if BOARD {
                change_board(&mut regs);
            }
            if BOARD_DOCKED {
                change_docked(&mut regs);
                // The plane is left alone: Windows Mobile's own is there.
                crash()
            }
            let wm = Plane {
                offset: 0,
                ..Plane::fullscreen(&X51V_VGA, PixelFormat::Rgb565)
            };
            Display::new(regs).enable(&X51V_VGA, &wm);
        }
        if DEAD_TIMER {
            // the scratch area is nobody else's in this image
            let dead = rt::dead_timer_probe(rp_hal_x51v::devices::SCRATCH_BASE as u32);
            let t = rt::ticks();
            let still = (0..100_000).all(|_| rt::ticks() == t);
            let _ = writeln!(
                rp_hal_x51v::devices::RunLog,
                "{MARKER}: the timer stands still: {}",
                dead && still
            );
        }
        crash()
    }

    /// The crash this build makes. In `main`'s own frame, so the run
    /// limit's chain is `spin`, then `main` (`emu-crash` checks it).
    #[inline(always)]
    fn crash() -> ! {
        match KIND {
            Kind::Panic => panic!("deliberate test panic"),
            Kind::DataAbort => {
                let _ = core::hint::black_box(rt::fault_probe(core::hint::black_box(UNMAPPED)));
                rp_image::fail("the data abort probe didn't fault")
            }
            Kind::PrefetchAbort => rt::prefetch_probe(UNMAPPED),
            Kind::Undefined => rt::undefined_probe(),
            Kind::Doubleword => {
                let at = core::ptr::addr_of!(EIGHT.0) as usize + 4;
                let _ = core::hint::black_box(rt::ldrd_probe(core::hint::black_box(at)));
                rp_image::fail("the doubleword probe 4 off its boundary didn't fault")
            }
            Kind::Swi => rt::swi_probe(),
            Kind::RunLimit => {
                // As rp-hang: interrupts on (the tick), then off, and spin,
                // which only the FIQ-routed run limit can stop.
                rt::start_tick(100);
                rt::irq_disable();
                rt::arm_run_limit(1000);
                spin()
            }
        }
    }

    /// R694: each fault kind an app can take, inside a guarded call,
    /// comes back here as `false` (the image goes on to its own crash);
    /// the line says which did. Then a guarded call that doesn't fault
    /// says `true`, and this frame's values (kept in callee-saved
    /// registers across the calls) are as they were.
    fn guarded_faults() {
        let canary = core::hint::black_box(0x5AFE_C0DEu32);
        let data = !rt::guarded(&mut || {
            let _ = core::hint::black_box(rt::fault_probe(core::hint::black_box(UNMAPPED)));
        });
        let prefetch = !rt::guarded(&mut || rt::prefetch_probe(UNMAPPED));
        let (pk, ppc) = rt::guarded_fault();
        let undefined = !rt::guarded(&mut || rt::undefined_probe());
        let (uk, _) = rt::guarded_fault();
        let mut ran = false;
        let clean = rt::guarded(&mut || ran = true) && ran;
        let kept = core::hint::black_box(canary) == 0x5AFE_C0DE;
        rp_image::catch_panics();
        // R847: what a faulted call held is free again; a call inside
        // another is its own (the fault comes back to it, the outer one
        // still armed); a panic inside one ends it as a fault does.
        static HELD: rt::Global<u32> = rt::Global::new(1);
        static LENT: rt::Lend<u32> = rt::Lend::new();
        let _ = LENT.put(2);
        let probe = || {
            let _ = core::hint::black_box(rt::fault_probe(core::hint::black_box(UNMAPPED)));
        };
        let held = !rt::guarded(&mut || {
            HELD.with(|_| LENT.with(|_| probe()));
        });
        let again = HELD.with(|v| *v) == 1 && LENT.with(|v| *v) == Some(2);
        let (mut inner, mut outer) = (false, false);
        let nested = !rt::guarded(&mut || {
            HELD.with(|_| inner = !rt::guarded(&mut || probe()));
            outer = true;
            probe();
        }) && inner
            && outer;
        let panicked = !rt::guarded(&mut || {
            HELD.with(|_| panic!("a guarded call's test panic"));
        });
        let (nk, _) = rt::guarded_fault();
        let after = HELD.with(|v| *v) == 1 && !rt::in_guarded();
        let _ = writeln!(
            rp_hal_x51v::devices::RunLog,
            "{MARKER}: guarded holds (R847): free after a fault {}, a call inside another its own {nested}, a panic caught {panicked} ({}), free after it {after}",
            held && again,
            nk.name()
        );
        let _ = writeln!(
            rp_hal_x51v::devices::RunLog,
            "{MARKER}: guarded calls (R694): data abort caught {data}, prefetch abort caught {prefetch} ({} at {ppc:#010x}), undefined caught {undefined} ({}), a clean call returned {clean}, the caller's values kept {kept}",
            pk.name(),
            uk.name()
        );
    }

    /// Spins forever, in a frame of its own: the run limit interrupts it
    /// here, a call below `main` (the chain's first link).
    #[inline(never)]
    fn spin() -> ! {
        loop {
            core::hint::spin_loop();
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
