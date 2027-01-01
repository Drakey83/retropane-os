//! The processor's clocks no part of the OS uses, off (R659, ADR-0031).
//! In a kit once its start has allowed it ([`allowed`]); `RP_CLOCKS_OFF`: at
//! every start.
//!
//! Rule 0: Windows Mobile's drivers each leave theirs off by never starting.
//! Here one place takes away what the loader or the last OS left on, and
//! only that, so a driver that takes its unit later (`rt::take_*` turns its
//! clock on) is never undone.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_hal_x51v::savings;

/// Whether the OS takes them away by itself.
const ON: bool = option_env!("RP_CLOCKS_OFF").is_some();
/// FFUART, USB host and the camera's: off in Windows Mobile, and off on this
/// X51v on 2026-10-23 without harm. A crash's report turns the first on again
/// (`rt::emergency_uart`).
pub(super) const CLOCKS: [u32; 3] = [6, 10, 24];

/// Those we took away (`CKEN` bits).
static TAKEN: rt::Global<u32> = rt::Global::new(0);

/// Off, and only those found on; or those back.
pub(super) fn rest(off: bool) {
    TAKEN.with(|t| {
        if off && *t == 0 {
            let on = rt::clock_enables();
            for b in CLOCKS {
                // (the build with keyboards on the USB port keeps the host's)
                let kept = usbhost::USB_HOST && b == rt::CKEN_UHC;
                if on & 1 << b != 0 && !kept {
                    rt::disable_clock(b);
                    *t |= 1 << b;
                }
            }
        } else if !off && *t != 0 {
            for b in CLOCKS {
                if *t & 1 << b != 0 {
                    rt::enable_clock(b);
                }
            }
            *t = 0;
        }
    });
}

/// This start may use the kit's savings.
pub(super) fn allowed() {
    if savings::KIT & savings::CLOCKS != 0 {
        rest(true);
        said();
    }
}

fn said() {
    let _ = rp_logln!(
        RunLog,
        "clocks: those nothing uses off, the enables {:#010x}",
        rt::clock_enables()
    );
}

/// Once, at the end of the start: the PC's port, which borrows the USB host
/// for its fresh plug-in, is up by then.
pub(super) fn at_start() {
    if ON && !draws::ON {
        rest(true);
        said();
    }
}
