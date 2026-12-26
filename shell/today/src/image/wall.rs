//! The apps' wall tried on the running OS (O5 P2, `RP_TODAY_WALL_TEST=1`,
//! docs/design/app-processes.md): code in user mode does what an app may,
//! then what it may not (write or read the shell's, past its own memory's
//! end, a device; a bad instruction; a game's system calls), and each must end
//! its call with the OS running on. What a call costs is timed.

#[allow(clippy::wildcard_imports)]
use super::*;

/// How many calls are timed.
const CALLS: u32 = 1000;

/// The tries, one line each in the run log and a verdict line.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn test() {
    let verdict = match tries() {
        Ok(()) => "PASS",
        Err(e) => {
            let _ = rp_logln!(RunLog, "APPWALL what failed: {e}");
            "FAIL"
        }
    };
    let _ = rp_logln!(RunLog, "APPWALL {verdict}");
}

/// In a room of its own: the first page the test app's own memory, the
/// second its stack, the third one it was not given.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn tries() -> Result<(), &'static str> {
    use rp_kernel_os::{Right, app_may, app_touched, apps_wall};
    use rp_kernel_os::{free_frames, room_at, room_close, room_open, room_page, room_settle};
    let [store, undefined, syscall, load] = rp_hal_pxa27x::user::probes();
    let call_app = |entry, sp, args| rp_kernel_os::call_app(entry, sp, args, &mut |_, _| u32::MAX);
    let image = rp_kernel_os::code_and_constants();
    let room = rp_kernel_os::ROOMS - 1;
    let free = free_frames().0;
    room_open(room, 3 * 4096)?;
    let at = room_at(room);
    let (own, sp, shells) = (at as u32, (at + 8192) as u32, (at + 8192) as u32);
    let t = rt::ticks();
    apps_wall()?;
    app_may(at..at + 8192, Some(Right::Write))?;
    let up = rt::ticks().wrapping_sub(t);
    let word = |page: usize| {
        let mut w = 0xDEAD;
        room_settle(room);
        room_page(room, page, |p| {
            w = rp_hal_mem::load32_volatile(p, 0).unwrap_or(w);
        });
        w
    };
    let device = rp_hal_pxa27x::devmap::va(0x40E0_0018) as u32;
    let ok = call_app(store, sp, [own, 0x600D_F00D, 0, 0]);
    let _ = rp_logln!(RunLog, "APPWALL own memory: {ok}, {:#010x}", word(0));
    if !ok || word(0) != 0x600D_F00D {
        return Err("its own memory");
    }
    // the OS's constants may be read: its fonts are there
    let ok = call_app(load, sp, [own, store, 0, 0]);
    let _ = rp_logln!(RunLog, "APPWALL the OS's code read: {ok}");
    if !ok || word(0) == 0x600D_F00D {
        return Err("the OS's constants");
    }
    let here = [0u32; 2];
    let stack = core::ptr::from_ref(&here).addr() as u32;
    for (what, entry, args, touched) in [
        (
            "the page after its own",
            store,
            [shells, 0xBAD, 0, 0],
            shells,
        ),
        ("the OS's code", store, [store, 0xBAD, 0, 0], store),
        ("a device (the GPIO)", store, [device, 0xBAD, 0, 0], device),
        (
            "reading the page after its own",
            load,
            [own, shells, 0, 0],
            shells,
        ),
        (
            "reading the OS's own data",
            load,
            [own, image.end as u32, 0, 0],
            image.end as u32,
        ),
        ("reading the shell's stack", load, [own, stack, 0, 0], stack),
        (
            "an address with nothing there",
            store,
            [0x0000_1000, 0xBAD, 0, 0],
            0x0000_1000,
        ),
        ("a bad instruction", undefined, [0; 4], 0),
        ("a jump to a device", device, [0; 4], device),
    ] {
        let ok = call_app(entry, sp, args);
        let (_, pc) = rt::guarded_fault();
        let _ = rp_logln!(
            RunLog,
            "APPWALL {what}: {}, at {pc:#010x}, touched {:#010x}",
            if ok { "NOT STOPPED" } else { "stopped" },
            app_touched(),
        );
        if ok || (touched != 0 && app_touched() != touched) {
            return Err(what);
        }
    }
    if word(2) != 0 {
        return Err("the shell's memory changed");
    }
    // the card's DMA, a game's call: refused, the app running on
    let ok = call_app(syscall, sp, [own, 10, 0, 0]);
    if !ok || word(0) != u32::MAX {
        return Err("a game's system call");
    }
    let t = rt::ticks();
    for n in 0..CALLS {
        if !call_app(store, sp, [own, n, 0, 0]) {
            return Err("a timed call");
        }
    }
    let took = rt::ticks().wrapping_sub(t);
    if word(0) != CALLS - 1 {
        return Err("the last timed call's word");
    }
    app_may(at..at + 8192, None)?;
    if call_app(store, sp, [own, 7, 0, 0]) {
        return Err("a write after its memory was taken back");
    }
    room_close(room);
    if app_may(at..at + 4096, Some(Right::Read)).is_ok() || free_frames().0 != free {
        return Err("its memory given back");
    }
    // ticks of 3.25 MHz: 4/13 us each
    let _ = rp_logln!(
        RunLog,
        "APPWALL {CALLS} calls in {} us; the wall up in {} us",
        took * 4 / 13,
        up * 4 / 13,
    );
    hosts()
}

/// O5 P6a: a closed host's device touched opens it for the thread (one
/// domain fault, naming the host and the address); touched again in the
/// same unit, no fault; closed, the next touch opens it again.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn hosts() -> Result<(), &'static str> {
    use rp_hal_pxa27x::hosts::{self, Host};
    // the card controller's status register (a read changes nothing)
    const STAT: u32 = 0x4110_0004;
    let stat = rp_hal_pxa27x::devmap::va(STAT as usize) as u32;
    hosts::close();
    let (f0, _) = hosts::faults();
    let raw = hosts::touch(STAT);
    let (f1, last) = hosts::faults();
    let right = matches!(last, Some((_, a, Host::Storage)) if a == stat);
    let _ = hosts::touch(STAT);
    let (f2, _) = hosts::faults();
    hosts::close();
    let _ = hosts::touch(STAT);
    let (f3, _) = hosts::faults();
    hosts::close();
    let _ = rp_logln!(
        RunLog,
        "APPWALL hosts: the card's controller touched closed: {} opening(s), {} (it read {raw:#x}); again in the unit: {}; closed and touched: {}",
        f1.wrapping_sub(f0),
        if right { "named storage" } else { "NOT NAMED" },
        f2.wrapping_sub(f1),
        f3.wrapping_sub(f2)
    );
    if !right || f1.wrapping_sub(f0) != 1 || f2 != f1 || f3.wrapping_sub(f2) != 1 {
        return Err("a closed host's touch not opened once a unit");
    }
    Ok(())
}
