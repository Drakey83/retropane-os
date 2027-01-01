//! `cargo xtask emu-volts` (R659, ADR-0031's amendment of 2026-12-25): the
//! OS at Dell's voltage for 208 MHz under the standby clock, and what goes
//! wrong while it is low: a faster clock asked for, a crash, a hang, pins
//! that never come back up. One build (`RP_LOW_VOLTS=2`,
//! `RP_LOW_VOLTS_TEST`), the run limit's seconds naming the fault.
//!
//! Iterate: the model has no regulator, so the usual check, that it still
//! runs, proves nothing here; ours reads the pins and the clock in the log
//! at each step, and the last run must end in the hardware watchdog's
//! reset, never back at the loader.
//!
//! The order of the writes is the image's own record: every write of the
//! two pins, and every write of the clock with the pins as they read just
//! before it. A faster clock before its voltage fails here even when both
//! end up right. Run 25 is the real standby clock left by a button, docked, and
//! rung by an alarm, which must sound only once the voltage is up.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The number after `key` in `line`.
fn after(line: &str, key: &str) -> Option<u64> {
    let r = line.split(key).nth(1)?;
    let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
    r[..n].parse().ok()
}

/// The pins' code a PLL needs (docs/hw/clocks.md's table, written out here
/// so a wrong one in the image can't agree with itself).
fn carries(pins: &str, mhz: u64) -> bool {
    let most = match pins {
        "000" => 104,
        "100" => 208,
        "101" => 312,
        "110" => 520,
        "111" => 624,
        _ => 0,
    };
    mhz <= most
}

/// The wait after a raise (`vcore::RAISE_SETTLE_US`, written out again as
/// the table above is), less a timer tick's rounding.
const SETTLE_US: u64 = 2_490;

/// The rests a log tells: how many went low, their ms low, and the seconds
/// they lasted. A saving's pass says its share, not that it came on.
pub(super) fn rests(log: &str) -> (usize, u32, u32) {
    let one = |l: &str| -> Option<(u32, u32)> {
        let r = l
            .split("volts: up at ")
            .nth(1)?
            .split(" ms, after ")
            .nth(1)?;
        let (s, r) = r.split_once(" s of standby")?;
        let ms = r.split(", low for ").nth(1)?.split(' ').next()?;
        Some((ms.parse().ok()?, s.parse().ok()?))
    };
    log.lines()
        .filter_map(one)
        .fold((0, 0, 0), |(n, ms, s), r| (n + 1, ms + r.0, s + r.1))
}

/// One `volts: order:` line (`+0 us pins 111, +2612 us clock 520 pins 111`):
/// how many clocks past 208 MHz it holds, each written with the pins
/// already right for it and settled. Every step, up or down, is held to it:
/// pins that don't carry the clock last written are caught whichever of the
/// two moved.
pub(super) fn order(line: &str) -> Result<u32, String> {
    let bad = |why: &str| format!("{why}: {}", line.trim());
    let said = line.split("volts: order: ").nth(1).unwrap_or("");
    let (mut faster, mut raised): (u32, Option<(u64, String)>) = (0, None);
    let mut running = None;
    for step in said.split(", ") {
        let at = after(step, "+").ok_or_else(|| bad("not read"))?;
        let pins = step
            .split("pins ")
            .nth(1)
            .and_then(|p| p.get(..3))
            .ok_or_else(|| bad("not read"))?;
        running = after(step, "clock ").or(running);
        if running.is_some_and(|mhz| !carries(pins, mhz)) {
            return Err(bad("the pins don't carry the clock"));
        }
        match after(step, "clock ") {
            None if pins == "100" || pins == "000" => raised = None,
            None => raised = Some((at, pins.into())),
            Some(mhz) if mhz > 208 => {
                if raised
                    .as_ref()
                    .is_none_or(|(t, p)| at - t < SETTLE_US || p != pins)
                {
                    return Err(bad("no settled raise before the clock"));
                }
                faster += 1;
            }
            Some(_) => {}
        }
    }
    Ok(faster)
}

/// What the log of the run with `limit` must say.
///
/// `deep`: Dell's 104 MHz instead of the 208.
fn judge(limit: u32, log: &str, deep: bool) -> Result<String, String> {
    let (mhz, low) = if deep { (104, "000") } else { (208, "100") };
    let line = |what: &str| log.lines().find(|l| l.contains(what));
    if let Some(l) = line("volts: BAD") {
        return Err(l.trim().into());
    }
    let ways = line(" ways down and up, the RAM wrong 0 times").ok_or("no ways down and up")?;
    line(&format!("volts: down to Dell's for {mhz} MHz")).ok_or("never went down")?;
    let reset = log.contains("the image did not return: it hung and the device was reset");
    let raised = line("volts: raised by the way out, the pins ");
    let safe = |l: &str, pins: &str, pll: &str| -> Result<(), String> {
        let p = l.split(pins).nth(1).and_then(|r| r.get(..3)).unwrap_or("");
        let mhz = after(l, pll).unwrap_or(u64::MAX);
        if carries(p, mhz) && mhz > 208 {
            Ok(())
        } else {
            Err(format!("the pins don't carry the clock: {}", l.trim()))
        }
    };
    let orders = log
        .lines()
        .filter(|l| l.contains("volts: order: "))
        .map(order)
        .collect::<Result<Vec<_>, _>>()?;
    if limit != 24 && (orders.is_empty() || orders.contains(&0)) {
        return Err(format!("a way up without its order: {orders:?}"));
    }
    // by the point and the pins asked for, not by lesser ones
    if deep
        && log
            .lines()
            .filter(|l| l.contains("volts: order: "))
            .any(|l| !l.contains(" pins 000"))
    {
        return Err("a way that never was at 104 MHz".into());
    }
    // each way up says what kept it from going down, and for how long
    if let Some(l) = line("volts: up at ")
        && !(l.contains("held up ") && l.contains(" by the sound; the core"))
    {
        return Err(format!("what held it up not said: {}", l.trim()));
    }
    // and how long it was low: never down, or down for a moment, is no pass
    if let Some(l) = log.lines().find(|l| {
        l.contains("volts: never down in ")
            || l.contains("volts: up at ") && after(l, " low for ").is_none_or(|ms| ms < 1_000)
    }) {
        return Err(format!("not low for a second: {}", l.trim()));
    }
    match limit {
        27 => {
            let ran = line("volts: test: the sound's channel ran by itself: low in ")
                .ok_or("the channel never ran")?;
            if after(ran, "low in 0 of ").unwrap_or(0) < 20 {
                return Err(ran.trim().into());
            }
            let up = line("volts: up at ").ok_or("never down after the channel stopped")?;
            Ok(format!("{}; {}", ran.trim(), up.trim()))
        }
        25 => {
            let ups: Vec<&str> = log
                .lines()
                .filter(|l| l.contains("volts: up at "))
                .collect();
            let [button, docked, alarm, ..] = ups[..] else {
                return Err(format!(
                    "not up by a button, the dock and an alarm: {ups:?}"
                ));
            };
            if orders.len() < 3 {
                return Err(format!("only {} orders for three ways up", orders.len()));
            }
            // the sound only after the third raise, at the full voltage
            let rang = line("volts: a chime sounds, ").ok_or("the alarm did not sound")?;
            safe(rang, "the pins ", "PLL at ")?;
            if log.find(rang) < log.find(alarm) {
                return Err(format!(
                    "it rang before the voltage was up: {}",
                    rang.trim()
                ));
            }
            Ok(format!(
                "{}; {}; {}; {}",
                button.trim(),
                docked.trim(),
                alarm.trim(),
                rang.trim()
            ))
        }
        26 => {
            let held = line("volts: test: another thread held the card open: low in ")
                .ok_or("the card was never held")?;
            if !held.contains("low in 0 of ")
                || after(held, "low in 0 of ").unwrap_or(0) < 20
                || after(held, " looks, for ").unwrap_or(0) < 10_000
            {
                return Err(held.trim().into());
            }
            let own = line("volts: test: down asked with the loop's own card open: ")
                .ok_or("the loop's own card was never asked")?;
            if !own.contains("Err(Busy { card: true") {
                return Err(own.trim().into());
            }
            // and down after both let go
            let up = line("volts: up at ").ok_or("never down after the card was let go")?;
            // (low in none of the hold's looks: all of this came after it)
            if after(up, ": down ").unwrap_or(0) < 1 || after(up, ", low for ").unwrap_or(0) < 5_000
            {
                return Err(format!("not low again after the hold: {}", up.trim()));
            }
            Ok(format!("{}; {}; {}", held.trim(), own.trim(), up.trim()))
        }
        21 => {
            let asked = line(&format!("volts: test: the pins {low}, "))
                .ok_or("the clock was not asked low")?;
            safe(asked, "): the pins ", "the PLL at ")?;
            let up = line("volts: up at ").ok_or("never came up")?;
            if after(up, "the core's PLL at ").is_none_or(|m| m <= 208) {
                return Err(format!("the clock not put back: {}", up.trim()));
            }
            if after(up, ": down ").is_none_or(|n| n < 2) {
                return Err(format!("not down again after a raise: {}", up.trim()));
            }
            Ok(format!("{}; {}", ways.trim(), up.trim()))
        }
        22 | 23 => {
            let r = raised.ok_or("not raised by the way out")?;
            safe(r, "the pins ", "PLL at ")?;
            if reset {
                return Err("reset, not back at the loader".into());
            }
            Ok(r.trim().into())
        }
        _ => {
            if !reset || raised.is_some() || log.contains("came back from dead pins") {
                return Err("pins that stay low did not end in the watchdog's reset".into());
            }
            Ok("no report and no return, the hardware watchdog reset it".into())
        }
    }
}

/// An appointment for the card `minutes` into the run, to ring as an alarm.
pub(super) fn with_alarm(disk: &mut Disk, start: u32, minutes: i64) -> Result<(), String> {
    use rp_pim::store::{Kind, tag};
    use rp_today::organiser;
    let (files, _) = organiser::find(&mut *disk, start, &mut vec![0u8; 32 * 1024])?;
    let mut memory = vec![0u8; rp_pim::store::MEMORY];
    let mut store = rp_pim::store::Store::new(&mut memory);
    store.load_start(None);
    let at = (super::apps::NOON + minutes) as u32;
    store
        .put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Volts"),
                (tag::START, &at.to_le_bytes()),
                (tag::REMIND, &0u32.to_le_bytes()),
                (tag::RING, &[1]),
                (tag::TONE, &[1]),
            ],
        )
        .map_err(|e| format!("volts: the alarm: {e:?}"))?;
    while organiser::save(&mut *disk, &files, &mut store, 64).0 > 0 {}
    Ok(())
}

/// The check, or the run of one limit (21 to 27); `build`: its image only.
/// `104`, or `104-21` and so on: the same at Dell's 104 MHz.
pub fn volts(root: &Path, only: Option<&str>) -> Result<(), String> {
    let deep = only.is_some_and(|o| o.starts_with("104"));
    let only = if deep {
        only.and_then(|o| o.strip_prefix("104-"))
    } else {
        only
    };
    let mut envs = vec![("RP_LOW_VOLTS", "2"), ("RP_LOW_VOLTS_TEST", "1")];
    if deep {
        envs.push(("RP_LOW_VOLTS_104", "1"));
    }
    let image = variant_image_envs(root, "rp-today", &envs)?;
    if only == Some("build") {
        return Ok(());
    }
    let loader = raw_image(root, "rp-loader")?;
    let sd = today_card(root, &crate::arm_release(root))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let (mut disk, start) = super::apps::card(&crate::arm_release(root), 64 << 20)?;
    with_alarm(&mut disk, start, 4)?;
    let alarm = scratch(root, "volts-card.img")?;
    std::fs::write(&alarm, &disk.0).map_err(|e| format!("{}: {e}", alarm.display()))?;
    for (limit, what) in [
        (21, "a faster clock asked for while low"),
        (22, "a crash while low"),
        (23, "a hang while low"),
        (24, "pins that never come back up"),
        (25, "a wake by a button, an alarm and the dock"),
        (
            26,
            "the card held open by another thread as the face comes up",
        ),
        (27, "the sound's DMA channel running with no thread near it"),
    ] {
        if only.is_some_and(|o| o != limit.to_string()) {
            continue;
        }
        let mut input = rp_loadproto::control_frame(&format!("limit {limit}"));
        input.extend(rp_loadproto::frame(&payload));
        let hands = super::apps::Hands {
            root,
            wsl: matches!(emulator(root)?, Emulator::Wsl),
        };
        let seen = std::cell::RefCell::new(String::new());
        // the face is played from 20 s to 40 s: watch the log in RAM
        let watch = || -> Result<(), String> {
            // (the emulator may run at a tenth of the X51v's speed)
            for _ in 0..1_200 {
                hands.hold(500)?;
                *seen.borrow_mut() = super::game::ram_log(root, hands.wsl)?;
                if seen.borrow().contains("volts: order: ")
                    || seen.borrow().contains("volts: never down in ")
                {
                    break;
                }
            }
            Ok(())
        };
        // the button once the clock is up and the voltage down, then the
        // dock and the alarm by themselves
        let wakes = || -> Result<(), String> {
            let mut pressed = false;
            for _ in 0..1_600 {
                hands.hold(500)?;
                *seen.borrow_mut() = super::game::ram_log(root, hands.wsl)?;
                if !pressed && seen.borrow().contains("volts: down to ") {
                    // (said before it goes: 2 s of quiet follow the line, and
                    // the thousand ways; the dock comes 135 s after it)
                    hands.hold(75_000)?;
                    let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
                    hands.press_key(&mut qmp, "down")?;
                    pressed = true;
                }
                if seen.borrow().contains("volts: a chime sounds") {
                    break;
                }
            }
            Ok(())
        };
        let ends = !matches!(limit, 21 | 25 | 26 | 27);
        let ran = boot(
            root,
            &Boot {
                image: &loader,
                marker: LOADER_MARKER,
                screenshot: None,
                sd_image: if limit == 25 {
                    Some(&alarm)
                } else {
                    sd.as_deref()
                },
                steps: &[],
                extra: &["-icount", "shift=0"],
                input: Some((&input, if ends { "RPL LOG" } else { rp_today::MARKER })),
                during: match limit {
                    21 | 26 | 27 => Some(&watch),
                    25 => Some(&wakes),
                    _ => None,
                },
                then: ends.then_some("RPL END"),
                timeout: Duration::from_secs(1_800),
            },
        );
        let log = match (&ran, ends) {
            (Ok(out), true) => out
                .rsplit_once("RPL LOG")
                .map_or(String::new(), |(_, l)| l.into()),
            _ => seen.into_inner(),
        };
        let kept = scratch(
            root,
            &format!("volts-{}{limit}.txt", if deep { "104-" } else { "" }),
        )?;
        std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
        // refused, the image runs with the loader's own limit and none of
        // this run's faults (2026-12-26: the runs were numbered past the 30
        // the loader takes, so each was the plain one)
        if !ran?.contains(&format!("RPL OK limit {limit} s")) {
            return Err(format!("volts: {what}: the loader refused limit {limit}"));
        }
        match judge(limit, &log, deep) {
            Ok(said) => eprintln!("    volts OK: {what}: {said}"),
            Err(e) => return Err(format!("volts: {what}: {e} ({})", kept.display())),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: &str = "volts: 1000 ways down and up, the RAM wrong 0 times; the longest down 90 us, up 2600 us\nvolts: down to Dell's for 208 MHz with the standby clock, at 22000 ms\n";

    const ORDER: &str = "volts: order: +0 us clock 208 pins 110, +40 us pins 100, +9000000 us pins 110, +9002600 us clock 520 pins 110\n";

    fn judge208(limit: u32, log: &str) -> Result<String, String> {
        judge(limit, log, false)
    }

    /// One way to Dell's 104 MHz and back, as the image writes it.
    const DEEP: [&str; 6] = [
        "clock 104 pins 110",
        "pins 100",
        "pins 000",
        "pins 100",
        "pins 110",
        "clock 520 pins 110",
    ];

    fn deep(steps: &[&str]) -> String {
        let at: Vec<String> = steps
            .iter()
            .enumerate()
            .map(|(i, s)| format!("+{} us {s}", i * 3_000))
            .collect();
        format!("volts: order: {}", at.join(", "))
    }

    /// A hold that ended after one look (2026-12-28), one cut short, or a
    /// voltage once low in it is no pass.
    #[test]
    fn the_card_held_must_be_held_long_and_looked_at_often() {
        let log = |held: &str| {
            format!(
                "{DOWN}volts: test: another thread held the card open: low in {held}\nvolts: test: down asked with the loop's own card open: Err(Busy {{ card: true, sound: false }})\nvolts: up at 70045 ms, after 50 s of standby: down 1 times, low for 34708 ms in all, raised 0 times by the card or the sound; held up 57 passes by the card, 0 by the sound; the core's PLL at 520 MHz\n{ORDER}"
            )
        };
        let good = judge208(26, &log("0 of 40 looks, for 10000 ms"));
        assert!(good.is_ok(), "{good:?}");
        // and a guard that never lets go again
        let stuck = log("0 of 40 looks, for 10000 ms").replace("low for 34708 ms", "low for 0 ms");
        assert!(judge208(26, &stuck).is_err());
        for bad in [
            "0 of 1 looks",
            "0 of 1 looks, for 10000 ms",
            "0 of 40 looks, for 3000 ms",
            "1 of 40 looks, for 10000 ms",
        ] {
            assert!(judge208(26, &log(bad)).is_err(), "{bad}");
        }
    }

    /// Dell's order at 104 MHz, and each way to break it.
    #[test]
    fn every_step_to_104_out_of_place_is_caught() {
        assert_eq!(order(&deep(&DEEP)), Ok(1));
        // the voltage down first, by one step or both
        assert!(
            order(&deep(&[
                "clock 208 pins 110",
                "pins 100",
                "pins 000",
                "clock 104 pins 000"
            ]))
            .is_err()
        );
        // up: the clock before the last pin, or with none of them
        for n in [3, 4] {
            let mut s = DEEP[..n].to_vec();
            s.push(if n == 3 {
                "clock 520 pins 000"
            } else {
                "clock 520 pins 100"
            });
            assert!(order(&deep(&s)).is_err(), "{n}");
        }
        // up, the regulator not waited for
        assert!(order(&deep(&DEEP).replace("+15000", "+12900")).is_err());
        // and a log of the 208 MHz way is no pass for this one
        let shallow = format!(
            "{DOWN}volts: raised by the way out, the pins 110, the core's PLL at 520 MHz\n{ORDER}"
        );
        assert!(judge(22, &shallow, true).is_err());
        assert!(judge(22, &shallow.replace("for 208", "for 104"), true).is_err());
        let own = shallow
            .replace("for 208", "for 104")
            .replace(ORDER, &deep(&DEEP));
        assert!(judge(22, &own, true).is_ok(), "{:?}", judge(22, &own, true));
    }

    #[test]
    fn a_clock_before_its_voltage_is_caught() {
        assert_eq!(order(ORDER), Ok(1));
        // the clock written first, the pins right a moment later
        assert!(
            order("volts: order: +0 us pins 100, +5 us clock 520 pins 100, +6 us pins 110")
                .is_err()
        );
        // the pins up, the regulator not waited for
        assert!(order("volts: order: +0 us pins 110, +900 us clock 520 pins 110").is_err());
        assert!(order("volts: order: +0 us pins 101, +2600 us clock 520 pins 101").is_err());
        assert!(order("volts: order: nonsense").is_err());
        // three wakes, each with its order said, then the sound
        let up = |ms| {
            format!(
                "volts: up at {ms} ms, after 1 s of standby: down 1 times, low for 9000 ms in all, raised 0 times by the card or the sound; held up 9 passes by the card, 0 by the sound; the core's PLL at 520 MHz\n{ORDER}"
            )
        };
        let rang = "volts: a chime sounds, the pins 110, the core's PLL at 520 MHz\n";
        let all = format!("{DOWN}{}{}{}{rang}", up(1), up(2), up(3));
        assert!(judge208(25, &all).is_ok());
        assert!(
            judge208(
                25,
                &all.replace("sounds, the pins 110", "sounds, the pins 100")
            )
            .is_err()
        );
        assert!(judge208(25, &format!("{DOWN}{}{}{rang}{}", up(1), up(2), up(3))).is_err());
        assert!(judge208(25, &format!("{DOWN}{}{}{rang}", up(1), up(2))).is_err());
        assert!(judge208(25, &all.replacen(ORDER, "", 1)).is_err());
    }

    #[test]
    fn a_log_is_judged_by_its_pins_and_clock() {
        let asked = |p| {
            format!(
                "{DOWN}volts: test: the pins 100, 312 MHz asked for (true): the pins {p}, the PLL at 312 MHz\nvolts: up at 40010 ms, after 18 s of standby: down 3 times, low for 9000 ms in all, raised 2 times by the card or the sound; held up 9 passes by the card, 0 by the sound; the core's PLL at 520 MHz\n{ORDER}"
            )
        };
        assert!(judge208(21, &asked("110")).is_ok());
        assert!(judge208(21, &asked("100")).is_err());
        assert!(judge208(21, &asked("000")).is_err());
        assert!(judge208(21, &asked("110").replace("9000 ms in", "40 ms in")).is_err());
        let never = "volts: never down in 20 s of standby: held up 564 passes by the card, 0 by the sound\n";
        assert!(judge208(21, &format!("{}{never}", asked("110"))).is_err());
        let ring = |low| {
            asked("110").replace(
                "volts: test: the pins",
                &format!("volts: test: the sound's channel ran by itself: low in {low} of 280 looks\nvolts: test: the pins"),
            )
        };
        assert!(judge208(27, &ring(0)).is_ok());
        assert!(judge208(27, &ring(90)).is_err());
        let out = format!(
            "{DOWN}volts: raised by the way out, the pins 110, the core's PLL at 520 MHz\n{ORDER}"
        );
        assert!(judge208(22, &out).is_ok());
        assert!(judge208(22, &out.replace("110", "100")).is_err());
        assert!(judge208(24, &out).is_err());
        let reset = format!("{DOWN}the image did not return: it hung and the device was reset\n");
        assert!(judge208(24, &reset).is_ok());
        assert!(judge208(23, &reset).is_err());
        assert!(judge208(21, "volts: BAD left as they were: Clock").is_err());
    }
}
