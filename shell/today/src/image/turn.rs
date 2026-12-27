//! A driver class's turn in the shell's loop as a guarded unit (R694, R847;
//! `rp_today::units`): a fault or a panic in it ends that turn, said in the
//! run log, and the loop goes on to the next.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_today::units::{Unit, Units};

static UNITS: rt::Global<Units> = rt::Global::new(Units::new());

/// `f`, unit `u`'s turn at the loop's `now_ms`: its answer; `None` when a
/// fault ended it, or it rests after one.
#[inline(always)]
pub(super) fn turn<R>(u: Unit, now_ms: u64, f: impl FnOnce() -> R) -> Option<R> {
    let (mut f, mut out) = (Some(f), None);
    run(u, now_ms as u32, &mut || {
        if let Some(f) = f.take() {
            out = Some(f());
        }
    });
    out
}

/// [`turn`], once for every unit.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn run(u: Unit, now: u32, f: &mut dyn FnMut()) {
    if !UNITS.with(|n| n.due(u, now)) {
        return;
    }
    if rp_kernel_os::guarded_unit(&mut || {
        if WALL_TEST {
            planted(u);
        }
        f();
    }) {
        return;
    }
    let (kind, pc) = rt::guarded_fault();
    let (n, rest) = UNITS.with(|s| s.faulted(u, now));
    // (each of the first eight, then the 16th, 32nd ...: a unit that
    // faults all night never fills the log)
    if n <= 8 || n.is_power_of_two() {
        let _ = rp_logln!(
            RunLog,
            "unit: {} ended by a {} at pc {pc:#010x} ({n} so far), the OS running on; again in {rest} ms",
            u.name(),
            kind.name()
        );
    }
}

/// The wall check's faults (`emu-today-wall`): Wi-Fi's turn reads an
/// address with nothing there three times in a row, with the player's and
/// Bluetooth's parts held; the battery's fails a check once.
#[cold]
fn planted(u: Unit) {
    static LEFT: rt::Global<(u8, u8)> = rt::Global::new((3, 1));
    let hit = LEFT.with(|l| {
        let n = match u {
            Unit::Wifi => &mut l.0,
            Unit::Battery => &mut l.1,
            _ => return false,
        };
        let hit = *n > 0;
        *n = n.saturating_sub(1);
        hit
    });
    match u {
        Unit::Wifi if hit => sound::with(|_| {
            sound::bt(|_| {
                let _ = core::hint::black_box(rt::fault_probe(core::hint::black_box(0x1000)));
            });
        }),
        Unit::Battery if hit => panic!("the wall check's failed check"),
        _ => {}
    }
}
