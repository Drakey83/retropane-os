//! `cargo xtask emu-today-switches`: the X51v's buttons and switches off
//! the keypad, on the OS as its card starts it (R740,
//! `shell/today/src/image/switches.rs`).
//!
//! 1. The power button: a press puts the backlight out, a tap where Start
//!    is does nothing, the next press lights it again; held, the light goes
//!    out with the OS awake, held again it is back.
//! 2. The hold switch: Calendar's button opens nothing while it is on and
//!    opens Calendar once it is off.
//! 3. The battery's latch: opened, the log says it was seen.
//! 4. A serial cradle and a snap-on keyboard on the dock connector, told
//!    apart. The SD card's lock tab: locked, not a byte of the card changes;
//!    open again, the log's waiting lines reach it.
//! 5. The SD card out and in: the same one goes on. Out again and in as
//!    another card (its volume's serial number changed): Contacts opens
//!    from it, and not one byte of it is written though the log has lines
//!    waiting and the screen going off wants the settings saved. In as
//!    itself again: it goes on, and the waiting lines reach it.
//!
//!    In a build with `RP_TODAY_SD_POWER` the slot's power goes off with the
//!    card and on with it (CPLD 0x16 bit 0, as the emulated latch holds it);
//!    else it stays on.
//! 6. Power and the D-pad's centre together: the align screen, once, and
//!    neither button does its own job.
//! 7. A song playing, headphones in with no microphone: never a button.
//!    With one: a press pauses, another 8 s later (the sound chip asleep by
//!    then, left alone) plays on, two are the next song, three the one
//!    before.
//! 8. Started again on the same card: the on-time counted on from the run
//!    before, and its last stop told as one without a word.
//!
//! Four board writes are off until each is shown on the X51v: a build with
//! `RP_TODAY_LIGHT`, `RP_TODAY_DOCK_PORT`, `RP_TODAY_SD_POWER` or
//! `RP_TODAY_IR_OFF` makes one, and this check, run with the same variable,
//! asks for it. Without it the check asks that it is never made.
//!
//! 2 to 8 need the fork's switches (`hold`, `latch`, `sdtab`, `sdout`,
//! `dock86`, `dock87`); on a release without them the check runs 1 and says
//! what it left out.

use super::apps::Hands;
use super::happy::{at_rest, card, tap, tap_at, until};
#[allow(clippy::wildcard_imports)]
use super::*;

/// Whether this run's build makes the board write `name` turns on.
fn made(name: &str) -> bool {
    std::env::var_os(name).is_some()
}

/// Moves the switch named `id`.
fn switch(id: &str, on: bool) -> Result<(), String> {
    let said = crate::screen::Monitor::connect(monitor_port())?
        .query(&format!("qom-set /machine/peripheral/{id} pressed {on}"))?;
    if said.trim().is_empty() {
        Ok(())
    } else {
        Err(format!("switches: {id}: {}", said.trim()))
    }
}

/// The backlight's duty as the PWM has it.
fn duty() -> Result<u32, String> {
    let d = crate::screen::Monitor::connect(monitor_port())?
        .query("qom-get /machine/peripheral/pwm dcr0")?;
    d.trim()
        .parse()
        .map_err(|_| format!("switches: the backlight's duty reads {d:?}"))
}

/// The SD slot's power is `want` (CPLD 0x16 bit 0, as last written).
fn slot_power(want: bool, when: &str) -> Result<(), String> {
    let v = crate::screen::Monitor::connect(monitor_port())?
        .query("qom-get /machine/peripheral/cpld latch-16")?;
    let bits: u16 = v
        .trim()
        .parse()
        .map_err(|_| format!("switches: the slot's latch reads {v:?}"))?;
    if (bits & 1 != 0) == want {
        Ok(())
    } else {
        Err(format!("switches: {when}: CPLD 0x16 holds {bits:#06x}"))
    }
}

/// How often `what` is in the run log once it has come `n` times.
fn seen_times(hands: &Hands, what: &str, n: usize) -> Result<String, String> {
    until(hands, 30, &format!("{what:?} the {n}. time"), &|l| {
        l.matches(what).count() >= n
    })
}

/// Where the volume's serial number begins in the card's image `sd`.
fn serial_at(sd: &Path) -> Result<usize, String> {
    let img = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let start = img
        .get(454..458)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u32::from_le_bytes) as usize
        * 512;
    let boot = img.get(start..start + 512).ok_or("switches: no volume")?;
    Ok(start
        + if &boot[3..8] == b"EXFAT" {
            100
        } else if &boot[82..87] == b"FAT32" {
            67
        } else {
            39
        })
}

/// One byte of the card in the emulator's slot set.
///
/// Read back from its image `sd`: `qemu-io` answers on the emulator's own
/// output, never on the monitor (2026-12-25).
fn poke(sd: &Path, at: usize, byte: u8) -> Result<(), String> {
    let said = crate::screen::Monitor::connect(monitor_port())?
        .query(&format!("qemu-io sd0 \"write -P {byte} {at} 1\""))?;
    let img = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    if img.get(at) == Some(&byte) {
        Ok(())
    } else {
        Err(format!(
            "switches: the card's byte at {at} isn't {byte:#04x} in its image: {said:?}"
        ))
    }
}

/// Step 5: the card lifted, changed for another, and back.
fn lifted(hands: &Hands, sd: &Path, qmp: &mut crate::screen::Qmp) -> Result<(), String> {
    let on = "SD slot: the card is the same, and goes on";
    let read = || std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()));
    slot_power(true, "the card in")?;
    switch("sdout", true)?;
    seen_times(hands, "SD slot: the card out", 1)?;
    slot_power(!made("RP_TODAY_SD_POWER"), "the card out")?;
    switch("sdout", false)?;
    seen_times(hands, on, 1)?;
    slot_power(true, "the card back")?;
    hands.hold(2000)?;

    switch("sdout", true)?;
    seen_times(hands, "SD slot: the card out", 2)?;
    hands.hold(1000)?;
    let at = serial_at(sd)?;
    let ours = read()?[at];
    poke(sd, at, ours ^ 0x55)?;
    let before = read()?;
    if before[at] != ours ^ 0x55 {
        return Err("switches: the changed card isn't seen in its image".into());
    }
    switch("sdout", false)?;
    seen_times(hands, "SD slot: the card another card: a visitor", 1)?;
    // a program read from it
    hands.hold(1000)?;
    let contacts = "program: Contacts read in ";
    let was = until(hands, 5, "the log", &|_| true)?
        .matches(contacts)
        .count();
    hands.press_key(qmp, "f2")?;
    seen_times(hands, contacts, was + 1)?;
    // the settings wanted saved, twice
    for on in [true, false, true, false] {
        switch("power", on)?;
        hands.hold(500)?;
    }
    // lines for the log, which wants the card
    for on in [true, false, true, false] {
        switch("latch", on)?;
        hands.hold(1000)?;
    }
    hands.hold(3000)?;
    let after = read()?;
    if let Some(k) = (0..before.len()).find(|&k| before[k] != after[k]) {
        return Err(format!(
            "switches: another card was written, sector {}",
            k / 512
        ));
    }

    switch("sdout", true)?;
    seen_times(hands, "SD slot: the card out", 3)?;
    poke(sd, at, ours)?;
    let before = read()?;
    switch("sdout", false)?;
    seen_times(hands, on, 2)?;
    hands.hold(5000)?;
    if read()? == before {
        return Err("switches: the card is back and the log never went on in it".into());
    }
    Ok(())
}

/// Step 6: power held and the centre pressed.
fn aligned(hands: &Hands, qmp: &mut crate::screen::Qmp) -> Result<(), String> {
    let off = "power: the button: ";
    let was = until(hands, 5, "the log", &|_| true)?.matches(off).count();
    let today = at_rest(hands, "switches-before-align")?;
    switch("power", true)?;
    hands.hold(300)?;
    qmp.key("ret", true)?;
    hands.hold(300)?;
    qmp.key("ret", false)?;
    hands.hold(200)?;
    switch("power", false)?;
    let log = seen_times(hands, "power and the centre: align screen", 1)?;
    if log.matches(off).count() != was {
        return Err(format!("switches: power did its own job too:\n{log}"));
    }
    if at_rest(hands, "switches-align")? == today {
        return Err("switches: the align screen never showed".into());
    }
    // Home leaves it with the calibration it had
    hands.play(qmp, &[rp_shell::Input::Key(rp_shell::Key::Home)])?;
    hands.hold(1000)
}

/// Step 7: the button on a headset's cord, `n` presses.
fn cord(hands: &Hands, n: usize) -> Result<(), String> {
    for _ in 0..n {
        switch("cord", true)?;
        hands.hold(150)?;
        switch("cord", false)?;
        hands.hold(150)?;
    }
    Ok(())
}

/// Step 7.
fn headset(hands: &Hands, qmp: &mut crate::screen::Qmp) -> Result<(), String> {
    use super::radio::place;
    use rp_app_music::Target;
    let pressed = "headset: its button, ";
    hands.play(qmp, &[rp_shell::Input::Key(rp_shell::Key::Home)])?;
    hands.hold(2000)?;
    super::happy::music_opened(hands, qmp)?;
    hands.play(qmp, &tap(place(Target::Player(1), false)?))?;
    hands.hold(4000)?;
    // plain headphones: the line reads as a pressed button for good
    switch("jack", true)?;
    hands.hold(3000)?;
    let log = until(hands, 5, "the log", &|_| true)?;
    if log.contains(pressed) {
        return Err(format!(
            "switches: headphones without a button pressed one:\n{log}"
        ));
    }
    switch("jack", false)?;
    hands.hold(1000)?;
    switch("mic", true)?;
    switch("jack", true)?;
    hands.hold(2000)?;
    let word = |w: &str, n| seen_times(hands, &format!("music: a button's {w} -> done"), n);
    cord(hands, 1)?;
    seen_times(hands, "headset: its button, 1", 1)?;
    word("pause", 1)?;
    // longer than the sound chip stays awake by itself
    hands.hold(8000)?;
    cord(hands, 1)?;
    seen_times(hands, "headset: its button, 1", 2)?;
    word("pause", 2)?;
    cord(hands, 2)?;
    seen_times(hands, "headset: its button, 2", 1)?;
    word("next", 1)?;
    hands.hold(2000)?;
    cord(hands, 3)?;
    seen_times(hands, "headset: its button, 3", 1)?;
    let log = word("back", 1)?;
    if log.matches(pressed).count() != 4 {
        return Err(format!("switches: more presses than were made:\n{log}"));
    }
    switch("jack", false)?;
    switch("mic", false)?;
    // the plug pulled: the sound chip is let go
    seen_times(hands, "headset: its button let go", 1)?;
    Ok(())
}

/// Step 8: the second start's own line of the time before it.
fn counted_on(hands: &Hands) -> Result<(), String> {
    let log = seen_times(hands, "on time: ", 1)?;
    let line = log
        .lines()
        .find(|l| l.contains("on time: "))
        .unwrap_or_default();
    let secs: u32 = line
        .split("on time: ")
        .nth(1)
        .and_then(|r| r.split(' ').next())
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("switches: no seconds in {line:?}"))?;
    if secs < 10 || !line.contains("1 without a word") || !line.contains("the last: without a word")
    {
        return Err(format!("switches: the second start: {line}"));
    }
    eprintln!("    switches: started again: {line}");
    Ok(())
}

/// A serial cradle, then a snap-on keyboard, put on the dock connector: each
/// told for what it is, the serial port joined to it, and off again with
/// nothing there. Nothing was said of an empty connector at the start.
fn docked(hands: &Hands) -> Result<(), String> {
    let log = until(hands, 5, "the log", &|_| true)?;
    if log.contains("dock connector: ") {
        return Err(format!("switches: an empty dock connector told:\n{log}"));
    }
    let port = |on: bool| match (made("RP_TODAY_DOCK_PORT"), on) {
        (false, _) => "left alone",
        (true, true) => "on",
        (true, false) => "off",
    };
    let nothing = format!("dock connector: Nothing, its port {}", port(false));
    for (n, (id, what)) in [("dock87", "SerialCradle"), ("dock86", "Keyboard")]
        .into_iter()
        .enumerate()
    {
        switch(id, true)?;
        seen_times(
            hands,
            &format!("dock connector: {what}, its port {}", port(true)),
            1,
        )?;
        switch(id, false)?;
        seen_times(hands, &nothing, n + 1)?;
    }
    // both lines low, as most of the X51v's saved logs read
    switch("dock86", true)?;
    switch("dock87", true)?;
    seen_times(
        hands,
        &format!("dock connector: DebugCable, its port {}", port(false)),
        1,
    )?;
    switch("dock86", false)?;
    switch("dock87", false)?;
    seen_times(hands, &nothing, 3)?;
    Ok(())
}

/// The lock tab on: lines wait for the log and not a byte of the card
/// changes. Off again: they reach it (one refused write once gave the card's
/// log up for the whole run).
fn locked(hands: &Hands, sd: &Path) -> Result<(), String> {
    let read = || std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()));
    switch("sdtab", true)?;
    seen_times(hands, "SD slot: the lock tab locked", 1)?;
    hands.hold(1000)?;
    let before = read()?;
    for on in [true, false, true, false] {
        switch("latch", on)?;
        hands.hold(1000)?;
    }
    hands.hold(3000)?;
    let after = read()?;
    if let Some(k) = (0..before.len()).find(|&k| before[k] != after[k]) {
        return Err(format!(
            "switches: the locked card was written, at byte {k:#x}"
        ));
    }
    switch("sdtab", false)?;
    seen_times(hands, "SD slot: the lock tab open", 1)?;
    hands.hold(5000)?;
    if read()? == before {
        return Err("switches: the card is unlocked and the log never went on in it".into());
    }
    Ok(())
}

/// `emu-today-switches`.
pub fn switches(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, "switches-card.img")?;
    let art: &[u8] = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");
    card(
        root,
        &sd,
        &[
            (
                "Music/A1.mp3",
                super::happy::song_long("Blue Hour", 1, art, 40),
            ),
            (
                "Music/B1.mp3",
                super::happy::song_long("Harbor", 1, art, 40),
            ),
        ],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let left_out = std::cell::Cell::new(false);
    let run = || -> Result<(), String> {
        at_rest(&hands, "switches-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let has = |id: &str| -> Result<bool, String> {
            Ok(device_has_runtime(
                &mut crate::screen::Monitor::connect(monitor_port())?,
                &format!("/machine/peripheral/{id}"),
                "pressed",
            ))
        };
        // what a build of its own does once at its start: the infrared part
        // off, the notification light Windows Mobile may have left on out
        let log = seen_times(&hands, "on time: 0 s in all", 1)?;
        for (flag, line) in [
            ("RP_TODAY_IR_OFF", "infrared: off (GPIO81 0 -> 1)"),
            ("RP_TODAY_LIGHT", "light: Off"),
        ] {
            if !made(flag) && log.contains(line) {
                return Err(format!("switches: {line:?} without {flag}:\n{log}"));
            }
            if made(flag) && (flag != "RP_TODAY_IR_OFF" || has("dock87")?) {
                seen_times(&hands, line, 1)?;
            }
        }
        let lit = duty()?;
        if lit == 0 {
            return Err("switches: the backlight was never on".into());
        }
        let dark = |want: bool, when: &str| -> Result<(), String> {
            let d = duty()?;
            if (d == 0) == want {
                Ok(())
            } else {
                Err(format!("switches: {when}: the backlight's duty is {d}"))
            }
        };
        // A press for `ms` of the image's own time.
        let press = |ms: u32| -> Result<(), String> {
            switch("power", true)?;
            hands.hold(ms)?;
            switch("power", false)?;
            hands.hold(500)
        };
        press(200)?;
        seen_times(&hands, "power: the button: Off", 1)?;
        dark(true, "off")?;
        // a pocket's touch, where Start is
        hands.play(&mut qmp, &tap_at((20, 620)))?;
        hands.hold(1000)?;
        dark(true, "a touch while off")?;
        press(200)?;
        seen_times(&hands, "power: the button: Wake", 1)?;
        dark(false, "on again")?;
        press(2500)?;
        seen_times(&hands, "power: the button: Light", 1)?;
        dark(true, "held")?;
        press(2500)?;
        seen_times(&hands, "power: the button: Light", 2)?;
        dark(false, "held again")?;
        let log = until(&hands, 5, "the log", &|_| true)?;
        if log.matches("power: the button: Off").count() != 1 {
            return Err(format!("switches: a held press was also a press:\n{log}"));
        }

        if !has("hold")? || !has("dock87")? {
            left_out.set(true);
            return Ok(());
        }
        let calendar = "program: Calendar ";
        switch("hold", true)?;
        seen_times(&hands, "hold: the switch on", 1)?;
        qmp.key("f1", true)?;
        hands.hold(300)?;
        qmp.key("f1", false)?;
        hands.hold(2000)?;
        let log = until(&hands, 5, "the log", &|_| true)?;
        if log.contains(calendar) {
            return Err(format!("switches: hold let Calendar's button by:\n{log}"));
        }
        switch("hold", false)?;
        seen_times(&hands, "hold: the switch off", 1)?;
        at_rest(&hands, "switches-hold-off")?;
        hands.press_key(&mut qmp, "f1")?;
        seen_times(&hands, calendar, 1)?;
        switch("latch", true)?;
        seen_times(&hands, "battery: the latch open", 1)?;
        switch("latch", false)?;
        seen_times(&hands, "battery: the latch closed", 1)?;
        docked(&hands)?;
        aligned(&hands, &mut qmp)?;
        locked(&hands, &sd)?;
        lifted(&hands, &sd, &mut qmp)?;
        // last: its songs are read from the card all the while
        headset(&hands, &mut qmp)?;
        // off and on: the counts kept as the screen goes off
        press(200)?;
        hands.hold(3000)
    };
    let mut args = super::wm_cpld_table_args_radios(false, false);
    args.extend(["-icount", "shift=0"].map(String::from));
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let start = |during: &dyn Fn() -> Result<(), String>| {
        boot(
            root,
            &Boot {
                image: &loader,
                marker: "OS: starting from the card",
                screenshot: None,
                sd_image: Some(&sd),
                steps: &[],
                extra: &extra,
                input: None,
                during: Some(during),
                then: None,
                // on a busy PC step 1 began 7 minutes in (2026-12-26)
                timeout: Duration::from_secs(1800),
            },
        )
    };
    start(&run)?;
    if !left_out.get() {
        start(&|| counted_on(&hands))?;
    }
    if left_out.get() {
        eprintln!(
            "    switches OK: the power button's press and hold; NOT RUN: the infrared part, the hold switch, the battery's latch, the dock, the SD slot, the align screen, the headset's button and the on-time over a restart (this emulator hasn't them)"
        );
    } else {
        eprintln!(
            "    switches OK: the power button's press and hold, a touch ignored while off, the hold switch, the battery's latch, the dock connector, the SD card's lock tab, the card lifted and back, a program opened from another card and that card left unwritten, its slot's power, power and the centre for the align screen, the button on a headset's cord, the on-time counted on over a restart"
        );
    }
    Ok(())
}
