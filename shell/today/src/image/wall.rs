//! The apps' wall tried on the running OS (O5 P2, `RP_TODAY_WALL_TEST=1`,
//! docs/design/app-processes.md): code in user mode does what an app may,
//! then what it may not (write to the shell, past its own memory's end, to
//! a device; a bad instruction; a game's system calls), and each must end
//! its call with the OS running on. What a call costs is timed.

#[allow(clippy::wildcard_imports)]
use super::*;

/// How many calls are timed.
const CALLS: u32 = 1000;

/// The tries, one line each in the run log and a verdict line.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn test(slot: &mut [u8]) {
    let verdict = match tries(slot) {
        Ok(()) => "PASS",
        Err(e) => {
            let _ = writeln!(RunLog, "APPWALL what failed: {e}");
            "FAIL"
        }
    };
    let _ = writeln!(RunLog, "APPWALL {verdict}");
}

/// `slot` is an app's, none loaded yet: its first page the test app's own
/// memory, the second its stack, the third one it was not given.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn tries(slot: &mut [u8]) -> Result<(), &'static str> {
    use rp_kernel_os::{app_may_write, app_touched, apps_wall, call_app};
    let [store, undefined, syscall] = rp_hal_pxa27x::user::probes();
    let pages = slot.get_mut(..3 * 4096).ok_or("the slot is short")?;
    pages.fill(0);
    let at = pages.as_ptr() as usize;
    let (own, sp, shells) = (at as u32, (at + 8192) as u32, (at + 8192) as u32);
    let t = rt::ticks();
    apps_wall()?;
    app_may_write(at..at + 8192, true)?;
    let up = rt::ticks().wrapping_sub(t);
    let word =
        |p: &[u8], page: usize| rp_hal_mem::load32_volatile(p, page * 4096).unwrap_or(0xDEAD);
    let device = rp_hal_pxa27x::devmap::va(0x40E0_0018) as u32;
    let ok = call_app(store, sp, [own, 0x600D_F00D, 0, 0]);
    let _ = writeln!(RunLog, "APPWALL own memory: {ok}, {:#010x}", word(pages, 0));
    if !ok || word(pages, 0) != 0x600D_F00D {
        return Err("its own memory");
    }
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
        let _ = writeln!(
            RunLog,
            "APPWALL {what}: {}, at {pc:#010x}, touched {:#010x}",
            if ok { "NOT STOPPED" } else { "stopped" },
            app_touched(),
        );
        if ok || (touched != 0 && app_touched() != touched) {
            return Err(what);
        }
    }
    if word(pages, 2) != 0 {
        return Err("the shell's memory changed");
    }
    // the card's DMA, a game's call: refused, the app running on
    let ok = call_app(syscall, sp, [own, 10, 0, 0]);
    if !ok || word(pages, 0) != u32::MAX {
        return Err("a game's system call");
    }
    let t = rt::ticks();
    for n in 0..CALLS {
        if !call_app(store, sp, [own, n, 0, 0]) {
            return Err("a timed call");
        }
    }
    let took = rt::ticks().wrapping_sub(t);
    if word(pages, 0) != CALLS - 1 {
        return Err("the last timed call's word");
    }
    app_may_write(at..at + 8192, false)?;
    if call_app(store, sp, [own, 7, 0, 0]) {
        return Err("a write after its memory was taken back");
    }
    // ticks of 3.25 MHz: 4/13 us each
    let _ = writeln!(
        RunLog,
        "APPWALL {CALLS} calls in {} us; the wall up in {} us",
        took * 4 / 13,
        up * 4 / 13,
    );
    Ok(())
}
