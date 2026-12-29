//! `cargo xtask draw LOG...`: what the X51v drew in each state, from the
//! OS's own card logs, beside Windows Mobile's figure for the same state
//! (R659: "at least as good as WM is"). It fails when a state draws more, or
//! when a part was powered that nothing had asked for.
//!
//! Rule 0: nobody compares states with a battery gauge; the OS already
//! writes one reading a minute and, since 2026-12-25, what was on beside
//! it, so every kit's log is a measurement for free. A minute in which
//! something worked reads higher than a still one, so a state is judged by
//! its middle reading: a busy minute now and then doesn't fail it, a part on
//! half the time does (a lower quarter let that pass).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

/// Windows Mobile on this X51v, mA (docs/hw/battery.md): its light off, what
/// its light cost at the share of full it uses, and Wi-Fi joined.
const WM_DARK: u32 = 50;
const WM_LIGHT: u32 = 118;
const WM_LIGHT_PERMILLE: u32 = 634;
const WM_WIFI: u32 = 185;

/// What was on at a reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct State {
    /// The light, tenths of a percent of its cycle, to the nearest tenth of
    /// the scale (levels a hair apart are one state).
    pub light: u32,
    pub wifi: bool,
    pub bluetooth: bool,
}

/// A log's readings by state, and its complaints of a part left on.
#[derive(Debug, Default)]
pub struct Seen {
    pub by_state: BTreeMap<State, Vec<u32>>,
    pub left_on: Vec<String>,
}

/// The most Windows Mobile draws in `s`: its light's cost is taken as even
/// in the share of the cycle it is on.
pub fn wm(s: State) -> u32 {
    WM_DARK + WM_LIGHT * s.light / WM_LIGHT_PERMILLE + if s.wifi { WM_WIFI } else { 0 }
}

/// The number right after `key` in `line`.
fn after(line: &str, key: &str) -> Option<u32> {
    let rest = &line[line.find(key)? + key.len()..];
    let n = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..n].parse().ok()
}

/// The number right before `key` in `line`.
fn before(line: &str, key: &str) -> Option<u32> {
    let head = &line[..line.find(key)?];
    let n = head
        .rfind(|c: char| !c.is_ascii_digit())
        .map_or(0, |i| i + 1);
    head[n..].parse().ok()
}

/// Adds a log's readings: each `battery:` line on battery with the `power:
/// on:` line after it. Logs from before that line have none and add nothing.
pub fn read(log: &str, seen: &mut Seen) {
    let mut ma = None;
    for line in log.lines() {
        if line.contains("battery: ") {
            // none on the dock's power
            ma = before(line, " mA from the battery");
        }
        let Some(at) = line.find("power: on: ") else {
            continue;
        };
        let line = &line[at..];
        if line.contains("LEFT ON") {
            seen.left_on.push(line.to_string());
        }
        let (Some(ma), Some(light)) = (ma.take(), after(line, "light ")) else {
            continue;
        };
        let s = State {
            light: (light + 50) / 100 * 100,
            wifi: line.contains("Wi-Fi"),
            bluetooth: line.contains("Bluetooth"),
        };
        seen.by_state.entry(s).or_default().push(ma);
    }
}

/// The table, and whether every state is within Windows Mobile's.
pub fn report(seen: &mut Seen) -> (String, bool) {
    let mut out = String::from("light  Wi-Fi  Bluetooth  minutes  ours  WM   gap (mA)\n");
    let mut ok = seen.left_on.is_empty();
    for (s, mas) in &mut seen.by_state {
        mas.sort_unstable();
        let (ours, theirs) = (mas[mas.len() / 2], wm(*s));
        ok &= ours <= theirs;
        let _ = writeln!(
            out,
            "{:>4}%  {:<5}  {:<9}  {:>7}  {ours:>4}  {theirs:>3}  {:+}",
            s.light / 10,
            if s.wifi { "on" } else { "off" },
            if s.bluetooth { "on" } else { "off" },
            mas.len(),
            i64::from(ours) - i64::from(theirs),
        );
    }
    for l in &seen.left_on {
        let _ = writeln!(out, "a part nobody asked for: {l}");
    }
    (out, ok)
}

/// `cargo xtask draw LOG...`.
pub fn run(root: &Path, logs: &[String]) -> Result<(), String> {
    if logs.is_empty() {
        return Err("draw: name the card logs to read".into());
    }
    let mut seen = Seen::default();
    for l in logs {
        let raw = std::fs::read(l).map_err(|e| format!("{l}: {e}"))?;
        read(
            &String::from_utf8_lossy(&crate::rplog::text(root, &raw)),
            &mut seen,
        );
    }
    if seen.by_state.is_empty() && seen.left_on.is_empty() {
        return Err(
            "draw: no reading on battery with what was on beside it (on the dock's power the battery gives nothing)"
                .into(),
        );
    }
    let (table, ok) = report(&mut seen);
    eprint!("{table}");
    if ok {
        Ok(())
    } else {
        Err("draw: more than Windows Mobile, or a part left on (R659)".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(ma: u32, on: &str) -> String {
        format!(
            "battery: 3912 mV (about 83%), {ma} mA from the battery, 4015 mV at rest, 390 mohm (0 learned), at 124 s\npower: on: {on}, clocks 00d91ee3, 624 MHz, at 124 s\n"
        )
    }

    #[test]
    fn windows_mobiles_own_figures_come_out() {
        let s = State::default();
        assert_eq!(wm(s), 50);
        let lit = State { light: 634, ..s };
        assert_eq!(wm(lit), 168);
        assert_eq!(wm(State { wifi: true, ..lit }), 353);
    }

    #[test]
    fn one_busy_minute_passes_and_half_of_them_fails() {
        let mut seen = Seen::default();
        // one busy minute among still ones
        for ma in [45, 48, 400, 47, 49] {
            read(&log(ma, "light 0"), &mut seen);
        }
        assert!(report(&mut seen).1);
        for _ in 0..5 {
            read(&log(300, "light 12"), &mut seen);
        }
        let (table, ok) = report(&mut seen);
        assert!(!ok, "{table}");
    }

    #[test]
    fn the_dock_and_old_logs_say_nothing() {
        let mut seen = Seen::default();
        read(
            "battery: 4151 mV (about 99%), on the dock's power, at 3 s\npower: on: light 1000, clocks 0, 624 MHz, at 3 s\n",
            &mut seen,
        );
        read(
            "battery: 3950 mV (about 89%), 305 mA from the battery, at 64 s\n",
            &mut seen,
        );
        assert!(seen.by_state.is_empty());
    }

    #[test]
    fn states_are_kept_apart_and_a_part_left_on_fails() {
        let mut seen = Seen::default();
        read(&log(10, "light 634, Wi-Fi"), &mut seen);
        read(&log(10, "light 634, Bluetooth"), &mut seen);
        assert_eq!(seen.by_state.len(), 2);
        assert!(report(&mut seen).1);
        read(&log(10, "light 634, Wi-Fi (LEFT ON)"), &mut seen);
        let (table, ok) = report(&mut seen);
        assert!(!ok && table.contains("nobody asked"));
    }
}
