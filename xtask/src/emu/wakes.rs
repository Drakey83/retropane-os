//! `cargo xtask emu-wakes` (R659): how often the OS wakes with nothing to
//! do, on a still Today, under the standby clock and with its light off, as
//! it is and with the pen's thread looking every 5 ms as before.
//!
//! Iterate: the usual measure is wake-ups a second; ours holds the sleep
//! asked for against the sleep had, so a timer that cuts it short fails the
//! check by itself, whatever the right number of wakes is. The same run
//! holds what the fix must not touch: how often a finger is read, held still
//! and moving, and how soon a button is seen while the loop sleeps.
//!
//! Then once more with rain in the forecast kept on the card: Today's sky
//! moves, and behind the standby clock nothing may wake for it. Without
//! this the check never had a sky at all, and passed what the X51v's log
//! showed on 2026-12-26: ~285 wakes a second behind the clock (R1192).

#[allow(clippy::wildcard_imports)]
use super::*;

/// One `wakes:` line: its screen, seconds x 1000, the loop's wakes, the
/// ones before their time, the sleep asked for and had (ms).
pub(super) fn read(line: &str) -> Option<(&str, [u64; 5])> {
    let r = line.split("wakes: ").nth(1)?;
    let (screen, r) = r.split_once(": in ")?;
    let mut n = r
        .split(|c: char| !c.is_ascii_digit())
        .filter(|w| !w.is_empty())
        .map_while(|w| w.parse().ok());
    let mut next = || n.next();
    Some((screen, [next()?, next()?, next()?, next()?, next()?]))
}

/// Each screen's last line (the first may hold the screen before's end).
fn last(log: &str) -> Vec<(String, [u64; 5])> {
    [
        "docked",
        "the screen on",
        "standby",
        "standby, the light off",
    ]
    .into_iter()
    .filter_map(|s| {
        log.lines()
            .filter_map(read)
            .rfind(|(on, _)| *on == s)
            .map(|(on, v)| (on.to_string(), v))
    })
    .collect()
}

/// The number after `key` in `line`.
fn after(line: &str, key: &str) -> Option<u32> {
    let r = line.split(key).nth(1)?;
    let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
    r[..n].parse().ok()
}

/// The touch samples of the fullest 10 s in `log`.
fn samples(log: &str) -> u32 {
    log.lines()
        .filter_map(|l| after(l, "; touch samples "))
        .max()
        .unwrap_or(0)
}

/// The most wakes a second a still screen may have in the dock: the look
/// every 50 ms (20) while a PC may answer, a ping's 10, and a third more.
const DOCKED_WAKES: u64 = 40;

/// The same off the dock, the screen on or behind the standby clock: the
/// look every 250 ms (4), a ping's 20 wakes every 15 s, and as many again.
/// The X51v made 23 to 29 there (kit 22.1, 2026-12-27): the old allowance,
/// 120 and 40, passed that. And 11 passed the 10 a second of a notice waiting
/// in the dark (R1502, 2026-12-31): 4 is what it makes, 7.4 with a ping.
const ALONE_WAKES: u64 = 8;

/// The forecast the OS keeps on its card ([`rp_weather::fcard`]), made to
/// rain.
fn rain() -> Vec<u8> {
    sky(63, 16)
}

/// The same with the weather `code` and `cover` percent of cloud now.
pub(super) fn sky(code: u8, cover: u8) -> Vec<u8> {
    const SEATTLE: &str = include_str!("../../../shell/weather/tests/data/open-meteo-seattle.json");
    // (the first is the weather now)
    let was = "\"weather_code\":0,\"is_day\":1,\"cloud_cover\":16,";
    assert!(SEATTLE.contains(was));
    let now = format!("\"weather_code\":{code},\"is_day\":1,\"cloud_cover\":{cover},");
    let body = SEATTLE.replacen(was, &now, 1);
    let place = rp_weather::settings::Settings::DEFAULT.place();
    let (utc, _) = rp_today::build_minutes();
    let at = utc * 60;
    let h = rp_weather::fcard::head(
        rp_weather::fcard::Head {
            provider: rp_weather::settings::Provider::OpenMeteo,
            lat: place.lat,
            lon: place.lon,
            at,
            good_until: at + 900,
            len: 0,
            crc: 0,
        },
        body.as_bytes(),
    );
    [&h[..], body.as_bytes()].concat()
}

/// What is wrong with a screen's count: `[ms, loops, early, asked, had]`.
fn judged(screen: &str, [ms, loops, _, asked, had]: [u64; 5]) -> Vec<String> {
    let a_second = loops * 1000 / ms.max(1);
    let most = if screen == "docked" {
        DOCKED_WAKES
    } else {
        ALONE_WAKES
    };
    let mut bad = Vec::new();
    if had * 10 < asked * 8 {
        bad.push(format!("{screen}: sleeps still cut short"));
    }
    if a_second > most {
        bad.push(format!(
            "{screen}: {a_second} wakes a second, {most} at most"
        ));
    }
    bad
}

/// A screen's count, said.
fn say(name: &str, screen: &str, [ms, loops, early, asked, had]: [u64; 5]) {
    let ms = ms.max(1);
    eprintln!(
        "    wakes: {name}: {screen}: the loop {} a second, {} before their time; slept {had} of {asked} ms asked",
        loops * 1000 / ms,
        early * 1000 / ms
    );
}

/// The lines saying who asked.
fn asked_by(name: &str, log: &str) {
    for l in log.lines().filter(|l| l.contains("; asked by ")) {
        eprintln!(
            "    wakes: {name}: {}",
            l.rsplit("wakes: ").next().unwrap_or(l)
        );
    }
}

/// A press's line: us from the loop's waking to reading it, and whether its
/// interrupt had come.
fn press(line: &str) -> Option<(u32, bool)> {
    Some((after(line, ", ")?, line.contains("by its interrupt,")))
}

/// Presses to time.
const PRESSES: usize = 12;

/// What one build did.
struct Seen {
    /// The log until the finger went down, and all of it.
    still: String,
    all: String,
    held: u32,
    moving: u32,
    /// Each press: how long after the loop woke it was read, us, and
    /// whether its interrupt had come.
    buttons: Vec<(u32, bool)>,
}

/// One build's run. `sky`: with [`rain`] on its card, left alone all the
/// way to the clock.
fn run(root: &Path, image: &Path, sky: bool) -> Result<Seen, String> {
    let loader = raw_image(root, "rp-loader")?;
    let sd = today_card(root, &crate::arm_release(root))?;
    if let Some(sd) = sd.as_deref().filter(|_| sky) {
        super::loader::card_put(sd, rp_weather::fcard::PATH, &rain(), "wakes")?;
    }
    let payload = std::fs::read(image).map_err(|e| format!("{}: {e}", image.display()))?;
    let hands = super::apps::Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen = std::cell::RefCell::new(Seen {
        still: String::new(),
        all: String::new(),
        held: 0,
        moving: 0,
        buttons: Vec::new(),
    });
    let steps = || -> Result<(), String> {
        let log = || super::game::ram_log(root, hands.wsl);
        // what the log gained past `was`
        let new = |was: &str, now: &str| now.get(was.len()..).unwrap_or(now).to_string();
        let until = |mark: &str, n: usize| -> Result<String, String> {
            for _ in 0..200 {
                hands.hold(2000)?;
                let l = log()?;
                if l.matches(mark).count() >= n {
                    return Ok(l);
                }
            }
            Err(format!("wakes: never {n} times {mark:?}"))
        };
        let still = until("wakes: the screen on", 2)?;
        seen.borrow_mut().still.clone_from(&still);
        if sky {
            if !still.contains("sky: running") {
                return Err("wakes: the rain never moved on Today".into());
            }
            until("wakes: standby, the light off", 2)?;
            return Ok(());
        }
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let at = |x: u32| Some((x * 0x7FFF / (SCREEN.0 - 1), 300 * 0x7FFF / (SCREEN.1 - 1)));
        // a finger held still, then one moving, each past two whole lines
        qmp.touch(at(240))?;
        hands.hold(21_000)?;
        let held = log()?;
        seen.borrow_mut().held = samples(&new(&still, &held));
        {
            let mut mon = crate::screen::Monitor::connect(monitor_port())?;
            let mut clock = super::audio::GuestClock::start(&mut mon, "wakes")?;
            let mut k = 0;
            while clock.ms()? < 21_000 {
                k += 1;
                qmp.touch(at(200 + k % 80))?;
            }
        }
        let moved = log()?;
        seen.borrow_mut().moving = samples(&new(&held, &moved));
        qmp.touch(None)?;
        hands.hold(1000)?;
        // Home, then presses while nothing moves
        qmp.key("f4", true)?;
        hands.hold(60)?;
        qmp.key("f4", false)?;
        super::happy::at_rest(&hands, "wakes-today")?;
        for _ in 0..PRESSES {
            hands.hold(731)?;
            let was = log()?;
            qmp.key("down", true)?;
            hands.hold(60)?;
            qmp.key("down", false)?;
            hands.hold(200)?;
            let gained = new(&was, &log()?);
            let line = gained
                .lines()
                .find(|l| l.contains("wakes: a button seen"))
                .ok_or("wakes: a press was never seen")?;
            seen.borrow_mut()
                .buttons
                .push(press(line).ok_or("wakes: a button's line not read")?);
        }
        until("wakes: standby, the light off", 2)?;
        Ok(())
    };
    let watch = || {
        let done = steps();
        if let Ok(l) = super::game::ram_log(root, hands.wsl) {
            seen.borrow_mut().all = l;
        }
        done
    };
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: sd.as_deref(),
            steps: &[],
            extra: &["-icount", "shift=0"],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&watch),
            then: None,
            timeout: Duration::from_secs(1800),
        },
    );
    let seen = seen.into_inner();
    let name = image.file_stem().unwrap_or_default().to_string_lossy();
    let kept = scratch(
        root,
        &format!("wakes-{name}{}.txt", if sky { "-sky" } else { "" }),
    )?;
    std::fs::write(&kept, &seen.all).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran.map_err(|e| format!("{e} ({})", kept.display()))?;
    Ok(seen)
}

/// Both builds counted; the one as it is must sleep out what it asks for,
/// follow a finger as often, and see a button at once; then it once more
/// with a moving sky. `build`: the images only; `sky`: that last run only.
pub fn wakes(root: &Path, only: Option<&str>) -> Result<(), String> {
    const LOG: (&str, &str) = ("RP_TODAY_WAKE_LOG", "2");
    if only == Some("sky") {
        let now = variant_image_envs(root, "rp-today", &[LOG])?;
        let bad = with_sky(root, &now)?;
        return if bad.is_empty() {
            Ok(())
        } else {
            Err(format!("wakes: {}", bad.join("; ")))
        };
    }
    let before = variant_image_envs(root, "rp-today", &[LOG, ("RP_TODAY_LOOK_ALWAYS", "1")])?;
    let now = variant_image_envs(root, "rp-today", &[LOG])?;
    if only == Some("build") {
        return Ok(());
    }
    let mut bad = Vec::new();
    let mut felt = Vec::new();
    for (name, image) in [("before", &before), ("now", &now)] {
        let seen = run(root, image, false)?;
        let mut screens = last(&seen.still);
        screens.extend(
            last(&seen.all)
                .into_iter()
                .filter(|(s, _)| s.starts_with("standby")),
        );
        if screens.len() != 4 {
            return Err(format!("wakes: {name}: only {screens:?}"));
        }
        for (screen, n) in screens {
            say(name, &screen, n);
            if name == "now" {
                bad.extend(judged(&screen, n));
            }
        }
        asked_by(name, &seen.all);
        let mut us: Vec<u32> = seen.buttons.iter().map(|b| b.0).collect();
        us.sort_unstable();
        let by_irq = seen.buttons.iter().filter(|b| b.1).count();
        eprintln!(
            "    wakes: {name}: touch samples in 10 s: {} held still, {} moving; {} presses seen, {by_irq} by their interrupt, read after waking: middle {} us, longest {} us",
            seen.held,
            seen.moving,
            us.len(),
            us[us.len() / 2],
            us[us.len() - 1]
        );
        // (every press ends the sleep by itself, and is read at once)
        if name == "now" && (by_irq < us.len() || us[us.len() - 1] > 5_000) {
            bad.push("a button waits".into());
        }
        felt.push((seen.held, seen.moving));
    }
    if let [was, now] = felt[..]
        && (now.0 * 20 < was.0 * 19 || now.1 * 20 < was.1 * 19 || was.0 < 500)
    {
        bad.push(format!(
            "a finger is followed less often: {was:?}, now {now:?}"
        ));
    }
    bad.extend(with_sky(root, &now)?);
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("wakes: {}", bad.join("; ")))
    }
}

/// The run with rain on Today: what is wrong behind the clock. (On Today
/// itself the sky is seen, and its wakes are only said.)
fn with_sky(root: &Path, image: &Path) -> Result<Vec<String>, String> {
    let seen = run(root, image, true)?;
    let screens = last(&seen.all);
    let mut bad = Vec::new();
    let mut clocks = 0;
    for (screen, n) in &screens {
        say("rain", screen, *n);
        if screen.starts_with("standby") {
            clocks += 1;
            bad.extend(judged(screen, *n).into_iter().map(|b| format!("rain, {b}")));
        }
    }
    asked_by("rain", &seen.all);
    if clocks != 2 {
        return Err(format!("wakes: rain: only {screens:?}"));
    }
    Ok(bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_is_held_to_its_own_count_and_the_card_s_rain_is_read() {
        // kit 21 on the X51v, 2026-12-26: 304 a second, 1 ms asked each
        let x51v = [60_000, 18_240, 0, 18_240, 18_240];
        assert_eq!(judged("standby", x51v).len(), 1);
        // kit 22.1 off the dock, 2026-12-27: 23 a second, fine only docked
        let looks = [60_000, 1_380, 0, 55_000, 55_000];
        assert!(judged("docked", looks).is_empty());
        assert_eq!(judged("the screen on", looks).len(), 1);
        assert_eq!(judged("standby, the light off", looks).len(), 1);
        let still = [10_000, 60, 0, 10_000, 9_900];
        assert!(judged("standby", still).is_empty());
        let place = rp_weather::settings::Settings::DEFAULT.place();
        let file = rain();
        let (_, body) = rp_weather::fcard::check(
            &file,
            rp_weather::settings::Provider::OpenMeteo,
            place.lat,
            place.lon,
        )
        .expect("a file the OS takes");
        assert!(body.windows(17).any(|w| w == b"\"weather_code\":63"));
    }

    #[test]
    fn a_line_is_read_and_each_screen_s_last_kept() {
        let l = "wakes: standby, the light off: in 10003 ms the loop woke 1960 times, 1900 before its time; asked 98000 ms of sleep, had 9500; the pen's thread 3900, interrupts 1970; the processor slept 1960 times, 9400 ms; touch samples 812";
        assert_eq!(
            read(l),
            Some(("standby, the light off", [10003, 1960, 1900, 98000, 9500]))
        );
        let log = format!("{}\n{l}\n", l.replace("1960", "7"));
        assert_eq!(last(&log).len(), 1);
        assert_eq!(last(&log)[0].1[1], 1960);
        assert_eq!(read("wakes: nothing"), None);
        assert_eq!(samples(&log), 812);
        let l = "wakes: a button seen by its interrupt, 212 us after waking, 12100 us of the sleep left, slept 37900 us";
        assert_eq!(press(l), Some((212, true)));
        assert_eq!(
            press(&l.replace("its interrupt", "a look")),
            Some((212, false))
        );
    }
}
