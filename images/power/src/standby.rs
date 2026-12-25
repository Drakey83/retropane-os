//! Standby and waking by the clock (`RP_POWER_STANDBY`; R136, R372,
//! ADR-0031 D3). **The owner must be there:** no log has shown this board
//! waking from standby, and if it doesn't, only its reset button helps.
//!
//! Three standbys ended by the clock's alarm (3, 5 and 20 s), then one the
//! power button may end within 20 s. Each is named and on the card before
//! it starts. After each: did it wake on its second, did the 3.25 MHz timer
//! stand still (standby) or run (only idle), is SDRAM as it was, is the
//! core at its clock, and is every power register as found.

use core::fmt::Write;

use rp_hal_pxa27x::{clocks, rt, standby};
use rp_hal_x51v::cardsink;

/// Printed when every step ran.
pub const MARKER: &str = "RETROPANE-POWER-STANDBY";

/// SDRAM written before the first standby and read after each.
const KEEP: usize = 1024 * 1024;

fn word(i: usize) -> [u8; 4] {
    (i as u32).wrapping_mul(0x9E37_79B1).to_le_bytes()
}

pub fn run(out: &mut impl Write, ram: &mut [u8]) {
    const ASK: [(u32, bool); 4] = [(3, false), (5, false), (20, false), (20, true)];
    let n = ASK.len();
    let mut bad = 0;
    let _ = writeln!(
        out,
        "RetroPane standby. If the screen says 'asleep' for more than a minute, press reset."
    );
    for (i, w) in ram[..KEEP].chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&word(i));
    }
    let regs = standby::Wake::read();
    let khz = clocks::read().point().core_khz();
    let _ = writeln!(out, "  as found: {regs:08x?}, {} MHz", khz / 1000);
    for (k, (secs, button)) in ASK.into_iter().enumerate() {
        let _ = writeln!(
            out,
            "step {} of {n}: asleep for {secs} s{}",
            k + 1,
            if button {
                "; PRESS THE POWER BUTTON to wake it sooner"
            } else {
                ", then awake by itself"
            }
        );
        cardsink::flush();
        // the run limit from its start: a chip that only idles counts it
        rt::check_in();
        let Some(w) = standby::enter(secs, button) else {
            let _ = writeln!(out, "  BAD refused");
            bad += 1;
            continue;
        };
        rt::check_in();
        let still = w.ticks < rt::TICK_HZ;
        let _ = writeln!(
            out,
            "  awake after {} s, by the alarm {}, edges {:08x}, PSSR {:02x}; the timer ran {} ms: {}",
            w.seconds,
            w.by_alarm,
            w.edges,
            w.pssr,
            w.ticks / (rt::TICK_HZ / 1000),
            if still { "standby" } else { "only idle" }
        );
        let counted = clocks::measure_core_khz(20);
        let checks = [
            (
                "woke when it should",
                w.by_alarm && w.seconds == secs || button && w.edges & 1 != 0,
            ),
            (
                "the memory kept",
                ram[..KEEP]
                    .chunks_exact(4)
                    .enumerate()
                    .all(|(i, w)| w == word(i)),
            ),
            ("the core at its clock", counted.abs_diff(khz) <= khz / 100),
            (
                "the power registers as found",
                standby::Wake::read() == regs,
            ),
        ];
        for (what, ok) in checks {
            bad += u32::from(!ok);
            let _ = writeln!(out, "  {} {what}", if ok { "ok " } else { "BAD" });
        }
        cardsink::flush();
    }
    let _ = writeln!(out, "{MARKER}: {n} steps, {bad} BAD");
    cardsink::flush();
}
