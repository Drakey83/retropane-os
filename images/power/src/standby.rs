//! Standby and waking by the clock (`RP_POWER_STANDBY`; R136, R372,
//! ADR-0031 D3). **The user must be there:** no log has shown this board
//! waking from standby, and if it doesn't, only its reset button helps.
//!
//! Three standbys ended by the clock's alarm (3, 5 and 20 s), then one the
//! power button may end within 20 s. Each is named and on the card before
//! it starts, and the first BAD ends the run. It is refused at a clock or a
//! voltage Intel doesn't give for standby (`standby::fit`). After each: did it wake on its second, did the 3.25 MHz timer
//! stand still (standby) or run (only idle), is SDRAM as it was, is the
//! core at its clock, and is every power register as found.

use core::fmt::Write;

use rp_hal_pxa27x::{clocks, diag, rt, standby};
use rp_hal_x51v::cardsink;

/// Printed when every step ran.
pub const MARKER: &str = "RETROPANE-POWER-STANDBY";

/// SDRAM written before the first standby and read after each.
const KEEP: usize = 1024 * 1024;

fn word(i: usize) -> [u8; 4] {
    (i as u32).wrapping_mul(0x9E37_79B1).to_le_bytes()
}

/// The voltage's code on its three pins now.
fn code() -> u32 {
    [38, 4, 3]
        .iter()
        .fold(0, |c, p| c << 1 | u32::from(diag::pin_level(*p)))
}

pub fn run(out: &mut impl Write, ram: &mut [u8]) {
    const ASK: [(u32, bool); 4] = [(3, false), (5, false), (20, false), (20, true)];
    let n = ASK.len();
    let mut bad = 0;
    let mut stood = 0;
    let _ = writeln!(
        out,
        "RetroPane standby. Asleep 3 s, 5 s, 20 s, then up to 20 s more."
    );
    for (i, w) in ram[..KEEP].chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&word(i));
    }
    let mut asleep = [0; 2];
    for (w, v) in asleep.iter_mut().enumerate() {
        let _ = writeln!(out, "  reading PGSR{w}, the pins' levels in standby");
        cardsink::flush();
        *v = standby::pins_asleep(w);
        let _ = writeln!(out, "  PGSR{w} {v:08x}");
    }
    let _ = writeln!(
        out,
        "  the voltage pins' code in standby: {:03b}",
        standby::voltage_code([asleep[0], asleep[1], 0, 0])
    );
    let regs = standby::Wake::read();
    let before = clocks::read();
    let volts = code();
    let khz = before.point().core_khz();
    let _ = writeln!(out, "  as found: {regs:08x?}, {} MHz", khz / 1000);
    let mut ran = 0;
    for (k, (secs, button)) in ASK.into_iter().enumerate() {
        if bad != 0 {
            break;
        }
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
        // no command left on either card as its clock stops
        cardsink::settle_sd();
        cardsink::settle_cf();
        // the run limit from its start: a chip that only idles counts it
        rt::check_in();
        let w = match standby::enter(secs, button, asleep) {
            Ok(w) => w,
            Err(why) => {
                let _ = writeln!(out, "  BAD refused: {why:?}");
                bad += 1;
                continue;
            }
        };
        rt::check_in();
        ran += 1;
        // the pins are the GPIO's again (PH cleared): the clock as found, or
        // the loader gets a slow core; never on another voltage than it had
        let held = code() == volts;
        let after = clocks::read();
        let same = after == before;
        if !same {
            let back = held && clocks::restore(before);
            let _ = writeln!(
                out,
                "  the clocks came back {after:08x?}, not {before:08x?}; put back: {back}"
            );
        }
        let still = w.ticks < rt::TICK_HZ;
        stood += u32::from(still);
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
            ("the voltage pins as they were", held),
            ("the clocks as they were", same),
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
    let _ = writeln!(out, "{MARKER}: {ran} steps, {bad} BAD, {stood} in standby");
    cardsink::flush();
}
