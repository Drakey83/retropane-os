//! `cargo xtask emu-dark` (R659, ADR-0031): the screen put out and on again
//! by the power button, over and over and at every stage of the way, silent
//! and with a song playing, and a song left to play minutes in the dark, on
//! the everyday OS with every saving on.
//!
//! Iterate: the usual soak presses at one steady beat, so a wake always finds
//! the way down finished. Ours lets go after 40 ms, 90, 160 and so on: inside
//! the panel's own waits, before the voltage's 2 s and after them, so each
//! wake meets another half of the way. What came back is held to the very
//! picture that went, and a finger lands the moment it is on again.

use super::apps::{Hands, tap};
use super::game::{below_bar_differ, ram_log};
use super::happy::{at_rest, card, music_opened, song_long};
use super::rings::loudest;
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app_music::Target;
use rp_shell::{Input, Key};

/// Off the dock with half a battery, no PC on the cable.
const ENVS: [(&str, &str); 1] = [("RP_TODAY_WAKE_LOG", "4")];
/// How long each dark lasts, ms: the panel's own steps take 80 and more, the
/// voltage goes down 2 s after the last use of the card or the sound.
const DARKS: [u32; 10] = [40, 5000, 90, 160, 3000, 300, 700, 1200, 2100, 6000];
/// Rounds of [`DARKS`], silent and with the song.
const ROUNDS: usize = 2;
/// The long dark, in looks of 20 s each.
const LOOKS: usize = 15;
const COVER: &[u8] = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");
const OFF: &str = "power: the button: Off";
const WAKE: &str = "power: the button: Wake";
const GONE: &str = "panel: back after ";

/// The first line of `log` that is a fault, whoever says it.
fn fault(log: &str) -> Option<&str> {
    log.lines().find(|l| {
        crashed(l)
            || l.contains("the sound chip ran dry")
            || ["volts: ", "still: ", "panel: ", "savings: "]
                .iter()
                .any(|w| l.split(w).nth(1).is_some_and(|r| r.contains("BAD")))
            || l.contains("savings: off")
    })
}

/// Each time the panel came back: how long it had been off, ms, and whether
/// it was all the way out when it was asked back.
fn darks(log: &str) -> Vec<(u32, bool)> {
    log.lines()
        .filter_map(|l| {
            let r = l.split(GONE).nth(1)?;
            let (ms, r) = r.split_once(" ms")?;
            Some((ms.parse().ok()?, !r.contains(", asked on its way out")))
        })
        .collect()
}

/// What the whole run's log must hold for `wakes` wakes.
fn judged(log: &str, wakes: usize) -> Result<String, String> {
    if let Some(l) = fault(log) {
        return Err(l.trim().into());
    }
    if !log.contains("savings: on (0xff)") {
        return Err("not every saving was on".into());
    }
    let (off, on) = (log.matches(OFF).count(), log.matches(WAKE).count());
    if (off, on) != (wakes, wakes) {
        return Err(format!("{off} times off and {on} on, {wakes} asked"));
    }
    // the voltage: down in the silent darks well past its 2 s, each step in
    // Dell's order
    let long = ROUNDS * DARKS.iter().filter(|&&ms| ms >= 3_000).count();
    let (low, low_ms, secs) = super::volts::rests(log);
    if low < long {
        return Err(format!("the voltage down in {low} darks, {long} at least"));
    }
    for l in log.lines().filter(|l| l.contains("volts: order: ")) {
        super::volts::order(l)?;
    }
    let d = darks(log);
    let whole = d.iter().filter(|d| d.1).count();
    // (a dark of 40 ms may end before the panel's first step)
    if whole * 2 < wakes || whole == d.len() {
        return Err(format!(
            "the panel was asked back all the way out {whole} times and on its way {}, in {wakes} darks",
            d.len() - whole
        ));
    }
    Ok(format!(
        "{wakes} times off and on, the voltage low in {low}, for {low_ms} ms of their {secs} s ({}%), the panel asked back all the way out in {whole} and on its way in {}",
        low_ms / 10 / secs.max(1),
        d.len() - whole
    ))
}

/// The power button, held for 120 ms of the image's time.
fn power(hands: &Hands) -> Result<(), String> {
    for (on, ms) in [("true", 120), ("false", 0)] {
        crate::screen::Monitor::connect(monitor_port())?
            .query(&format!("qom-set /machine/peripheral/power pressed {on}"))?;
        hands.hold(ms)?;
    }
    Ok(())
}

/// The walk: the wakes it made.
fn walk(hands: &Hands, wav: &Path, wakes: &std::cell::Cell<usize>) -> Result<(), String> {
    let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
    let log = || ram_log(hands.root, hands.wsl);
    let fine = |what: &str| match fault(&log()?) {
        Some(l) => Err(format!("dark: {what}: {}", l.trim())),
        None => Ok(()),
    };
    let heard = |what: &str| -> Result<(), String> {
        let most = loudest(wav, 8)?;
        eprintln!("    dark: {what}: the loudest sample {most} of 32767");
        if most < 300 {
            return Err(format!("dark: {what}: the song isn't heard"));
        }
        Ok(())
    };
    let dark = |ms: u32| -> Result<(), String> {
        power(hands)?;
        hands.hold(ms)?;
        power(hands)?;
        wakes.set(wakes.get() + 1);
        Ok(())
    };
    // every length of dark, the page after each held to the page before; and
    // each second time a finger the moment it wakes
    let rounds = |qmp: &mut crate::screen::Qmp, what: &str| -> Result<(), String> {
        hands.play(qmp, &[Input::Key(Key::Calendar)])?;
        let page = at_rest(hands, &format!("dark-{what}"))?;
        for (k, ms) in DARKS.iter().cycle().take(ROUNDS * DARKS.len()).enumerate() {
            dark(*ms)?;
            if k % 2 == 1 {
                hands.play(qmp, &tap(rp_shell::START))?;
                hands.hold(1500)?;
                if below_bar_differ(&page, &hands.dump("dark-start")?) == 0 {
                    return Err(format!(
                        "dark: {what}: a touch after {ms} ms opened nothing"
                    ));
                }
                // (Start put away by a touch on its own button)
                hands.play(qmp, &tap(rp_shell::START))?;
            }
            hands.hold(1200)?;
            let now = hands.dump(&format!("dark-{what}-after"))?;
            let n = below_bar_differ(&page, &now);
            if n > 0 {
                return Err(format!(
                    "dark: {what}: {n} pixels not as before {ms} ms of dark"
                ));
            }
            fine(what)?;
        }
        eprintln!("    dark: {what}: {} times", ROUNDS * DARKS.len());
        Ok(())
    };
    at_rest(hands, "dark-today")?;
    for _ in 0..60 {
        if log()?.contains("savings: ") {
            break;
        }
        hands.hold(1000)?;
    }
    rounds(&mut qmp, "silent")?;
    hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
    at_rest(hands, "dark-today-again")?;
    music_opened(hands, &mut qmp)?;
    hands.play(
        &mut qmp,
        &tap(super::spots::place(Target::Player(1), false)?),
    )?;
    hands.hold(10_000)?;
    heard("the light on")?;
    power(hands)?;
    for k in 1..=LOOKS {
        hands.hold(20_000)?;
        heard(&format!("{} s in the dark", k * 20))?;
        fine("the long dark")?;
    }
    power(hands)?;
    wakes.set(wakes.get() + 1);
    hands.hold(9_000)?;
    heard("the light on again")?;
    rounds(&mut qmp, "with the song")?;
    heard("after them all")
}

/// The check, itself started again with its build's switch set if need be;
/// `judge`: the last run's kept log once more, no emulator.
pub fn dark(root: &Path, only: Option<&str>) -> Result<(), String> {
    let to = scratch(root, "dark-runlog.txt")?;
    let wakes = 2 * ROUNDS * DARKS.len() + 1;
    if only == Some("judge") {
        let log = std::fs::read_to_string(&to).map_err(|e| format!("{}: {e}", to.display()))?;
        eprintln!(
            "    dark OK, by its kept log: {}",
            judged(&log, wakes).map_err(|e| format!("dark: {e}"))?
        );
        return Ok(());
    }
    if ENVS
        .iter()
        .any(|(k, v)| std::env::var(k).as_deref() != Ok(v))
    {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let done = Command::new(&me)
            .arg("emu-dark")
            .args(only)
            .current_dir(root)
            .envs(ENVS)
            .status()
            .map_err(|e| format!("dark: {e}"))?;
        return if done.success() {
            Ok(())
        } else {
            Err("dark: the check failed".into())
        };
    }
    crate::cross()?;
    crate::osbuild::build(root)?;
    let loader = raw_image(root, "rp-loader")?;
    let sd = scratch(root, "dark-card.img")?;
    // (3 s a time: 12 minutes, past the end of the walk)
    card(
        root,
        &sd,
        &[("Music/A1.mp3", song_long("Blue Hour", 1, COVER, 240))],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let wav = scratch(root, "dark.wav")?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = if hands.wsl {
        to_wsl_path(&wav)
    } else {
        wav.display().to_string()
    };
    let mut args = super::draws::wm_board_args();
    args.extend([
        "-icount".into(),
        "shift=0".into(),
        "-audiodev".into(),
        format!("wav,id=snd,path={wav_path}{WAV_VOICE}"),
        "-machine".into(),
        "audiodev=snd".into(),
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let (log, made) = (
        std::cell::RefCell::new(String::new()),
        std::cell::Cell::new(0),
    );
    let run = || -> Result<(), String> {
        let done = walk(&hands, &wav, &made);
        if let Ok(text) = ram_log(root, hands.wsl) {
            *log.borrow_mut() = text;
        }
        done
    };
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: "OS: starting from the card",
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(3600),
        },
    );
    let log = log.into_inner();
    std::fs::write(&to, &log).map_err(|e| format!("{}: {e}", to.display()))?;
    ran.map_err(|e| format!("{e} ({})", to.display()))?;
    let said = judged(&log, wakes).map_err(|e| format!("dark: {e} ({})", to.display()))?;
    eprintln!("    dark OK: {said}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wake_missed_a_fault_or_a_panel_left_on_fails_it() {
        let mut good = String::from("savings: on (0xff) from 8000 ms\n");
        for (ms, how) in [(5000, ""), (120, ", asked on its way out"), (3000, "")] {
            good += &format!("{OFF} at 1 ms\n{WAKE} at 2 ms\n{GONE}{ms} ms{how}\n");
        }
        assert!(judged(&good, 3).is_err(), "never at the low voltage");
        const UP: &str = "volts: up at 9 ms, after 5 s of standby: down 1 times, low for 2500 ms in all\nvolts: order: +0 us clock 104 pins 110, +0 us pins 100, +0 us pins 000, +9000 us pins 100, +9000 us pins 110, +11612 us clock 520 pins 110\n";
        good += &UP.repeat(6);
        assert!(judged(&good, 3).is_ok(), "{:?}", judged(&good, 3));
        let turned = good.replace(
            "clock 104 pins 110, +0 us pins 100",
            "clock 208 pins 110, +0 us pins 000",
        );
        assert!(judged(&turned, 3).is_err(), "a step out of its order");
        assert!(judged(&good, 4).is_err(), "a press never seen");
        assert!(judged(&good.replace(GONE, "panel: "), 3).is_err());
        assert!(judged(&good.replace(", asked on its way out", ""), 3).is_err());
        assert!(judged(&good.replace("0xff", "0x7f"), 3).is_err());
        for bad in [
            "still: BAD the memory",
            "panel: BAD left on",
            "volts: BAD left as they were",
            "music: the sound chip ran dry at 9 ms",
        ] {
            assert!(judged(&format!("{good}{bad}\n"), 3).is_err(), "{bad}");
        }
    }
}
