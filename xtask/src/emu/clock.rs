//! `cargo xtask emu-clock` (R136, R659, ADR-0031): the standby clock over an
//! open app, off the dock: a station playing in Music (kit 21), a film held
//! up in Videos, and an alarm that comes due under the clock.
//!
//! Iterate: the usual check compares a screenshot of the clock with a kept
//! one. Ours lands each waking touch on the app's own Pause or Play, so a
//! touch that got through is heard or seen by itself, listens to what the
//! sound chip was given while the clock was up, and times the wake inside
//! the OS from the pen's own time for the landing, where a clock outside
//! would add its own delay.

use super::apps::{Hands, tap};
use super::game::{below_bar_differ, ram_log};
use super::happy::{card, music_opened, song_long, tap_at};
use super::radio::{Desk, KEY, Pc, STATIONS, legacysync, place, relay};
use super::videos::{LONG, colors, differ};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app_music::Target;
use rp_app_videos::bar::Key as BarKey;
use rp_app_videos::{BAR, FILM, bar};
use rp_draw::Rect;
use rp_shell::Shell;
use std::sync::atomic::{AtomicBool, Ordering};

/// What the check's image is built with: its lines and a played battery off
/// the dock, the cable's link kept; the film drawn by the driver's twin.
const ENVS: [(&str, &str); 2] = [("RP_TODAY_WAKE_LOG", "3"), ("RP_TODAY_FILM_TWIN", "1")];
const CAME: &str = "wakes: the clock came over Program";
const WENT: &str = "wakes: the clock went over Program";
const WHOLE: &str = "wakes: the clock's touch to the picture whole: ";
const LINE: &str = "wakes: the clock's line: ";
/// The longest a wake may take, landing to picture (ms).
const MOST_MS: u32 = 100;
const COVER: &[u8] = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");

/// The wakes' times in `log`, ms.
fn times(log: &str) -> Vec<u32> {
    log.lines()
        .filter_map(|l| l.split(WHOLE).nth(1)?.split(' ').next()?.parse().ok())
        .collect()
}

/// Whether `rgb` is the clock: black but for its few words and its sky.
fn is_clock(rgb: &[u8]) -> bool {
    let lit = rgb.chunks(3).filter(|p| p.iter().any(|&b| b > 8)).count();
    (500..rgb.len() / 3 / 8).contains(&lit)
}

/// Whether the clock's line of what plays has words.
fn lined(rgb: &[u8]) -> bool {
    differ(rgb, &vec![0; rgb.len()], Rect::new(0, 476, 480, 32)) > 60
        && colors(rgb, Rect::new(0, 476, 480, 32)) > 1
}

/// The loudest sample in the last `secs` seconds the sound chip was given
/// so far (`wav`: 16-bit stereo at 48 kHz at most, still being written).
fn loudest(wav: &Path, secs: usize) -> Result<u16, String> {
    let b = std::fs::read(wav).map_err(|e| format!("{}: {e}", wav.display()))?;
    let b = b.get(44..).unwrap_or(&[]);
    let whole = &b[..b.len() & !3];
    let from = whole.len().saturating_sub(secs * 48_000 * 4);
    Ok(whole[from..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes(*s).unsigned_abs())
        .max()
        .unwrap_or(0))
}

/// Until the run log has `n` of `what`, `secs` of the image's time at most.
fn logged(hands: &Hands, what: &str, n: usize, secs: u32) -> Result<String, String> {
    for _ in 0..secs {
        let log = ram_log(hands.root, hands.wsl)?;
        if log.matches(what).count() >= n {
            return Ok(log);
        }
        hands.hold(1000)?;
    }
    Err(format!("clock: {n} of {what:?} never in the run log"))
}

/// The clock waited for over the open app, its `n`th time, and seen.
fn clock_up(hands: &Hands, name: &str, n: usize) -> Result<(), String> {
    logged(hands, CAME, n, 120)?;
    hands.hold(1500)?;
    if !is_clock(&hands.dump(&format!("clock-{name}"))?) {
        return Err(format!(
            "clock: {name}: something else than the clock shows"
        ));
    }
    Ok(())
}

/// The waking touch on `at`, the clock's `n`th going, its time held to
/// [`MOST_MS`]; the screen after it.
fn touched(
    hands: &Hands,
    qmp: &mut crate::screen::Qmp,
    (name, n): (&str, usize),
    at: Rect,
) -> Result<Vec<u8>, String> {
    hands.play(qmp, &tap(at))?;
    logged(hands, WENT, n, 10)?;
    let log = logged(hands, WHOLE, n, 10)?;
    let ms = *times(&log).last().ok_or("clock: a wake with no time")?;
    eprintln!("    clock: {name}: the touch to the app's picture: {ms} ms");
    if ms > MOST_MS {
        return Err(format!("clock: {name}: {ms} ms to wake, {MOST_MS} at most"));
    }
    hands.dump(&format!("clock-{name}-after"))
}

/// A run's log kept, and nothing in it crashed.
fn kept(root: &Path, name: &str, log: &str, ran: Result<(), String>) -> Result<(), String> {
    let at = scratch(root, &format!("clock-{name}.txt"))?;
    std::fs::write(&at, log).map_err(|e| format!("{}: {e}", at.display()))?;
    ran.map_err(|e| format!("{e} ({})", at.display()))?;
    if crashed(log) {
        return Err(format!(
            "clock: {name}: the image crashed ({})",
            at.display()
        ));
    }
    Ok(())
}

/// A station in Music, then a film held up in Videos, on the OS from its
/// card with the dock's relay on the PC's end.
fn apps(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        return Err("clock: this emulator has no USB controller model".into());
    }
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, "clock-card.img")?;
    card(
        root,
        &sd,
        &[
            ("Music/A1.mp3", song_long("Blue Hour", 1, COVER, 40)),
            ("Films/Alpha pattern.avi", LONG.to_vec()),
        ],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let wav = scratch(root, "clock.wav")?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = if hands.wsl {
        to_wsl_path(&wav)
    } else {
        wav.display().to_string()
    };
    let mut args: Vec<String> = usb_args(18).into();
    args.extend([
        "-icount".into(),
        "shift=0".into(),
        "-audiodev".into(),
        format!("wav,id=snd,path={wav_path}{WAV_VOICE}"),
        "-machine".into(),
        "audiodev=snd".into(),
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let (stop, seen) = (AtomicBool::new(false), std::sync::Mutex::new(Vec::new()));
    let desk: &'static Desk = Box::leak(Box::default());
    let pc = Pc {
        key: KEY,
        port: legacysync(desk)?,
    };
    let log = std::cell::RefCell::new(String::new());
    let heard = |when: &str| -> Result<(), String> {
        let most = loudest(&wav, 8)?;
        eprintln!("    clock: the station {when}: its loudest sample {most} of 32767");
        if most < 300 {
            return Err(format!("clock: the station isn't heard {when}"));
        }
        Ok(())
    };
    let walk = || -> Result<(), String> {
        hands.hold(5000)?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        music_opened(&hands, &mut qmp)?;
        hands.play(&mut qmp, &tap(place(Target::Tuner, false)?))?;
        hands.hold(4000)?;
        let g = place(Target::Dial, true)?;
        let x = g.x + g.w / 2 + 2 * rp_app_music::tuner::TICK + 1;
        hands.play(&mut qmp, &tap_at((x, g.y + 70)))?;
        hands.hold(15_000)?;
        hands.play(&mut qmp, &tap(place(Target::Tab(0), true)?))?;
        hands.hold(8000)?;
        let before = hands.dump("clock-radio-before")?;
        heard("before the clock")?;
        clock_up(&hands, "radio", 1)?;
        // (twenty seconds of it: the app is held, the station isn't)
        hands.hold(20_000)?;
        heard("under the clock")?;
        // the station's name on its line, drawn once
        let text = ram_log(root, hands.wsl)?;
        let lines: Vec<_> = text.lines().filter_map(|l| l.split(LINE).nth(1)).collect();
        if lines != [format!("\"{}\"", STATIONS[2].1)] || !lined(&hands.dump("clock-radio-name")?) {
            return Err(format!("clock: radio: its line says {lines:?}"));
        }
        // the touch lands on Pause: had it got through, the station stops
        let pause = place(Target::Player(1), false)?;
        let after = touched(&hands, &mut qmp, ("radio", 1), pause)?;
        if is_clock(&after) || below_bar_differ(&before, &after) > before.len() / 3 / 2 {
            return Err("clock: radio: not Music's page after the touch".into());
        }
        hands.hold(12_000)?;
        heard("after the touch")?;
        // Paused by the next one: it is Music's again.
        hands.play(&mut qmp, &tap(pause))?;
        hands.press_key(&mut qmp, "f4")?;
        // A film, open and held up.
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.play(&mut qmp, &tap(Shell::menu_entry(Shell::menu_row("Videos"))))?;
        let mut page = hands.dump("clock-film-before")?;
        for _ in 0..60 {
            if colors(&page, FILM) > 16 {
                break;
            }
            hands.hold(1000)?;
            page = hands.dump("clock-film-before")?;
        }
        hands.hold(6000)?;
        let page = hands.dump("clock-film-before")?;
        if colors(&page, FILM) <= 16 {
            return Err("clock: the film never showed".into());
        }
        clock_up(&hands, "film", 2)?;
        if colors(&hands.dump("clock-film")?, Rect::new(0, 200, 60, 200)) > 1 {
            return Err("clock: the film shows beside the clock".into());
        }
        // (the station paused: no line)
        if lined(&hands.dump("clock-film")?) {
            return Err("clock: a name with nothing playing".into());
        }
        let go = bar::PAGE.rect(BarKey::Go);
        let go = Rect::new(BAR.x + go.x, BAR.y + go.y, go.w, go.h);
        touched(&hands, &mut qmp, ("film", 2), go)?;
        // its picture is back where it was, and stands
        for wait in [1500, 3000] {
            hands.hold(wait)?;
            let now = hands.dump("clock-film-back")?;
            let (film, all) = (differ(&page, &now, FILM), below_bar_differ(&page, &now));
            if film > 0 || all > 0 {
                return Err(format!(
                    "clock: film: {film} pixels of its picture and {all} of the page not as before"
                ));
            }
        }
        Ok(())
    };
    let run = || -> Result<(), String> {
        std::thread::scope(|t| {
            let r = t.spawn(|| relay(18, &stop, &seen, Some(pc)));
            let done = walk();
            let text = ram_log(root, hands.wsl);
            stop.store(true, Ordering::Relaxed);
            let relayed = r.join().map_err(|_| "clock: the relay fell".to_string())?;
            if let Ok(text) = text {
                *log.borrow_mut() = text;
            }
            done.and(relayed)
        })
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
            timeout: Duration::from_secs(1800),
        },
    );
    kept(root, "apps", &log.into_inner(), ran.map(drop))
}

/// An alarm due while the clock is over an open app: lit, seen and heard.
fn alarm(root: &Path) -> Result<(), String> {
    const RANG: &str = "% played from";
    let release = crate::arm_release(root);
    let loader = raw_image(root, "rp-loader")?;
    let image = variant_image_envs(root, "rp-today", &ENVS)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let (mut disk, start) = super::apps::card(&release, 64 << 20)?;
    super::volts::with_alarm(&mut disk, start, 3)?;
    let sd = scratch(root, "clock-alarm-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let log = std::cell::RefCell::new(String::new());
    let steps = || -> Result<(), String> {
        hands.hold(3000)?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.play(
            &mut qmp,
            &tap(Shell::menu_entry(Shell::menu_row("Calculator"))),
        )?;
        clock_up(&hands, "alarm", 1)?;
        if ram_log(root, hands.wsl)?.contains(RANG) {
            return Err("clock: the alarm rang before the clock was up".into());
        }
        logged(&hands, RANG, 1, 200)?;
        logged(&hands, WENT, 1, 5)?;
        hands.hold(1000)?;
        if is_clock(&hands.dump("clock-alarm-rings")?) {
            return Err("clock: the alarm sounded and was not seen".into());
        }
        // it rings on, the clock staying away
        hands.hold(12_000)?;
        let text = ram_log(root, hands.wsl)?;
        let (rings, came) = (text.matches(RANG).count(), text.matches(CAME).count());
        if rings < 3 || came != 1 {
            return Err(format!(
                "clock: {rings} rings in 12 s, the clock up {came} times"
            ));
        }
        eprintln!("    clock: an alarm over it: seen, {rings} rings in 12 s");
        Ok(())
    };
    let run = || -> Result<(), String> {
        let done = steps();
        if let Ok(text) = ram_log(root, hands.wsl) {
            *log.borrow_mut() = text;
        }
        done
    };
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &["-icount", "shift=0"],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(1200),
        },
    );
    kept(root, "alarm", &log.into_inner(), ran.map(drop))
}

/// The check, itself started again with its build's switches if need be.
/// `only`: `apps` or `alarm` alone.
pub fn clock(root: &Path, only: Option<&str>) -> Result<(), String> {
    if let Some(o) = only
        && !["apps", "alarm"].contains(&o)
    {
        return Err(format!("clock: no part {o:?}, only apps and alarm"));
    }
    if ENVS
        .iter()
        .any(|(k, v)| std::env::var(k).as_deref() != Ok(*v))
    {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let done = Command::new(&me)
            .arg("emu-clock")
            .args(only)
            .current_dir(root)
            .envs(ENVS)
            .status()
            .map_err(|e| format!("clock: {e}"))?;
        return if done.success() {
            Ok(())
        } else {
            Err("clock: the check failed".into())
        };
    }
    crate::cross()?;
    if only != Some("apps") {
        alarm(root)?;
    }
    if only != Some("alarm") {
        apps(root)?;
    }
    eprintln!("    clock OK: {}", only.unwrap_or("both parts"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_is_told_from_a_page_and_from_a_dark_screen() {
        let n = rp_today::W * rp_today::H;
        let mut s = vec![0u8; 3 * n];
        assert!(!is_clock(&s), "all dark");
        s[..3 * 6000].fill(200);
        assert!(is_clock(&s));
        s.fill(90);
        assert!(!is_clock(&s), "a page");
        let log = format!("a\n{WHOLE}41 ms\nb\n{WHOLE}97 ms\n");
        assert_eq!(times(&log), [41, 97]);
    }
}
