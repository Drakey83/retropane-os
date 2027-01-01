//! What a standby draws (`RP_POWER_STANDBY_DRAW`, R659, R372; ADR-0031 D3).
//! Out of the dock, about 80 minutes, nobody needed after the cable is out.
//!
//! The X51v has no chip that counts charge, and nothing can read the current
//! while the processor stands by. So two ways, each checking the other:
//!
//! - **The line's own memory.** How fast the current's line follows is
//!   measured first (the light switched off, a conversion every 50 us). Then
//!   the line is read first thing after each wake, before the draw of being
//!   awake can have reached it, if it is slow enough to show it.
//! - **The voltage.** Four marks at the same load, each a mean of the
//!   voltage: two before an hour of standby, two after. The charge between
//!   the first two and the last two is counted from the current; the hour's
//!   charge is what the voltage fell beyond that. Worked out on the PC from
//!   the lines below, where its error is worked out too.

use core::fmt::Write;

use rp_drv_battmeter::{AUX_DELL, SETTLE_US, ma, mux, mv};
use rp_drv_pxa_gpio::Gpio;
use rp_hal_pxa27x::{Mmio, clocks, rt, standby};
use rp_hal_x51v::{cardsink, lowstandby, panel};

use crate::image::{Meter, QUICK, sleep, us_since};
use crate::standby::{Cpld, Real, Screen, alarm_comes, as_found, look};

/// Printed when every step ran.
pub const MARKER: &str = "RETROPANE-POWER-DRAW";

/// A stretch at the marks' load, and the standbys between the second mark
/// and the third (the emulator's are short: it has no battery).
const LOAD_S: u32 = if QUICK { 4 } else { 240 };
const FIRST_LOAD_S: u32 = if QUICK { 4 } else { 420 };
const STANDBYS: u32 = if QUICK { 2 } else { 6 };
const STANDBY_S: u32 = if QUICK { 3 } else { 600 };
/// Under it (at the first mark) an hour more could end at Dell's critical
/// level: not started. Under the second, the run goes home early.
const START_MV: u32 = 3_900;
const LEAST_MV: u32 = 3_620;

struct Board(Meter);

impl panel::Board for Board {
    fn cpld(&mut self, reg: usize, bit: u16, on: bool) {
        if on {
            self.0.cpld().set(reg, bit);
        } else {
            self.0.cpld().clear(reg, bit);
        }
    }
    fn pin(&mut self, pin: u8, high: bool) {
        self.0.gpio().write(pin, high);
    }
    fn edge(&mut self) {
        rt::delay_us(1);
    }
}

/// The current's line against time: a conversion every 50 us for 10 ms, then
/// every ms. A word each: the us from the start over the 12 bits read.
const POINTS: usize = 400;
type Curve = [u32; POINTS];

/// Read from now on; the mux is on the current already. `t0`: the ticks the
/// times count from.
fn curve(m: &mut Meter, t0: u32, c: &mut Curve) {
    let from = rt::ticks();
    for (k, p) in c.iter_mut().enumerate() {
        let due = if k < 200 {
            50 * k as u64
        } else {
            10_000 + 1_000 * (k as u64 - 200)
        };
        while us_since(from) < due {}
        *p = (us_since(t0) as u32) << 12 | u32::from(m.convert(AUX_DELL) & 0xFFF);
    }
    m.rest();
}

/// Said thinned: the first 32 as they are, then every eighth.
fn say_curve(out: &mut impl Write, what: &str, c: &Curve) {
    let _ = write!(out, "  CURVE {what}:");
    for (k, p) in c.iter().enumerate() {
        let (us, raw) = (p >> 12, p & 0xFFF);
        if k < 32 || k % 8 == 0 {
            let _ = write!(out, " {us}:{raw}");
        }
    }
    let _ = writeln!(out);
}

/// `secs` at the marks' load, the current counted, and the mark at its end.
/// The charge in uAh; the mark in tenths of a mV.
fn load(out: &mut impl Write, m: &mut Meter, name: &str, secs: u32) -> (u32, u32) {
    let t0 = rt::ticks();
    let was = m.begin();
    sleep(SETTLE_US);
    let (mut sum, mut n) = (0u64, 0u32);
    let reads = if QUICK { 8 } else { 256 };
    // the mark takes the last seconds; the load does not change for it
    while us_since(t0) < u64::from(secs) * 1_000_000 {
        sleep(250_000);
        sum += u64::from(m.sample().1);
        n += 1;
    }
    let raw = (sum * 100 / u64::from(n.max(1))) as u32;
    m.switch(mux::VOLTAGE);
    sleep(SETTLE_US);
    // (in eight parts: their scatter is the mark's own error)
    let mut parts = [0u32; 8];
    for k in 0..reads {
        parts[(k * 8 / reads) as usize] += u32::from(m.convert(AUX_DELL));
        sleep(20_000);
    }
    let volts: u32 = parts.iter().sum();
    m.rest();
    m.end(was);
    let us = us_since(t0);
    let mean = ma((raw / 100) as u16);
    let uah = (u64::from(mean) * us / 3_600_000) as u32;
    let tenths = (u64::from(volts) * 45_000 / 4096 / reads) as u32;
    let heat = m.aux(mux::THERMISTOR, &mut |us| sleep(us));
    let _ = writeln!(
        out,
        "MARK {name}: {} ms, current raw x100 {raw}, {mean} mA, {uah} uAh; voltage raw sum {volts} of {reads}, its eighths {parts:?}, {tenths} tenths of a mV; thermistor raw {heat}",
        us / 1000
    );
    cardsink::flush();
    (uah, tenths)
}

pub fn run(out: &mut impl Write, mut cpld: Cpld, mut gpio: Gpio<Mmio>, ssp: Mmio, pwm: Mmio) {
    static CURVE: rt::Global<Curve> = rt::Global::new([0; POINTS]);
    let seen = look(&mut cpld, &mut gpio);
    let mut m = rp_drv_battmeter::Meter::new(gpio, cpld, ssp);
    let _ = writeln!(
        out,
        "\nBATTERY TEST: standby\n\n  Take the Axim OUT of the dock.\n\nThe screen then goes grey for about 80 minutes.\nLeave it alone. Press nothing.\n"
    );
    cardsink::flush();
    if !QUICK && !m.wait_cable(false, 10_000, &mut |us| sleep(us)) {
        let _ = writeln!(out, "{MARKER}: still in the dock, nothing measured, 1 BAD");
        return;
    }
    let at = mv(m.aux(mux::VOLTAGE, &mut |us| sleep(us)));
    if !QUICK && at < START_MV {
        let _ = writeln!(
            out,
            "{MARKER}: the battery is too low ({at} mV): charge it, 1 BAD"
        );
        return;
    }
    let _ = writeln!(out, "Out of the dock, {at} mV. Going grey now.");
    // the way down and up first, without a standby, then the alarm awake
    let found = clocks::read();
    let (first, up) = lowstandby::trip(&mut Real(out, None), None, false);
    let ok = first == Ok(None) && up && as_found(found, clocks::read());
    let _ = writeln!(
        out,
        "  {} the way down and up without a standby{}",
        if ok { "ok " } else { "BAD" },
        if ok { ": PASS" } else { ", so none is tried" }
    );
    if !ok || !alarm_comes(out) {
        cardsink::flush();
        return;
    }
    cardsink::flush();
    let regs = standby::Wake::read();
    let before = clocks::read();
    let mut screen = match Screen::found(Board(m), seen, pwm) {
        Ok(s) => s,
        Err(f) => {
            let _ = writeln!(out, "  BAD the panel isn't as Dell's order expects: {f:?}");
            return;
        }
    };
    sleep(4_000_000);
    // the line against the light and the panel going off
    let was = screen.wires.0.begin();
    sleep(SETTLE_US);
    let lit = screen.wires.0.sample().1;
    let t0 = rt::ticks();
    screen.light_off();
    CURVE.with(|c| curve(&mut screen.wires.0, t0, c));
    screen.wires.0.end(was);
    let mut bad = u32::from(!screen.turn(true));
    let _ = writeln!(out, "  the line lit: raw {lit}");
    CURVE.with(|c| say_curve(out, "the light off", c));

    let mut mah = [(0, 0); 4];
    mah[0] = load(out, &mut screen.wires.0, "A", FIRST_LOAD_S);
    mah[1] = load(out, &mut screen.wires.0, "B", LOAD_S);
    let mut stood = 0;
    for k in 0..STANDBYS {
        if bad != 0 {
            break;
        }
        // the mux is on the current before, so nothing waits after
        let was = screen.wires.0.begin();
        let m = &mut screen.wires.0;
        // (`OSCR` begins again in standby: its count is the time since)
        let mut first = || CURVE.with(|c| curve(m, 0, c));
        let trip = lowstandby::trip(&mut Real(out, Some(&mut first)), Some(STANDBY_S), false);
        rt::check_in();
        screen.wires.0.end(was);
        match trip {
            (Ok(Some(w)), true) => {
                let ok = w.by_alarm
                    && w.seconds == STANDBY_S
                    && clocks::read() == before
                    && standby::Wake::read() == regs;
                stood += u32::from(w.pssr & 1 << 3 != 0);
                bad += u32::from(!ok);
                let _ = writeln!(
                    out,
                    "STANDBY {} of {STANDBYS}: {} s, by the alarm {}, PSSR {:02x}, edges {:08x}, OSCR {:08x}: {}",
                    k + 1,
                    w.seconds,
                    w.by_alarm,
                    w.pssr,
                    w.edges,
                    w.after[3],
                    if ok { "ok" } else { "BAD" }
                );
            }
            (r, up) => {
                bad += 1;
                let _ = writeln!(out, "  BAD {r:?}, the voltage back up: {up}");
            }
        }
        CURVE.with(|c| say_curve(out, "after the wake", c));
        cardsink::flush();
        let at = mv(screen.wires.0.aux(mux::VOLTAGE, &mut |us| sleep(us)));
        if !QUICK && at < LEAST_MV {
            let _ = writeln!(out, "  {at} mV: the battery is low, home early");
            bad += 1;
        }
    }
    if bad == 0 {
        mah[2] = load(out, &mut screen.wires.0, "C", LOAD_S);
        mah[3] = load(out, &mut screen.wires.0, "D", LOAD_S);
    }
    let on = screen.turn(false);
    bad += u32::from(!on);
    let _ = writeln!(out, "  uAh, tenths of a mV at A, B, C, D: {mah:?}");
    let _ = writeln!(
        out,
        "{MARKER}: {STANDBYS} asked, {bad} BAD, {stood} in standby\n\nDONE: put the Axim back in the dock."
    );
    cardsink::flush();
}
