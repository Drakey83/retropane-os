//! `cargo xtask emu-radar-loop` (R1180): Radar opened with a dock that has
//! rain for it and only the band slots kit 20 had (48 of 143, the rest of
//! the 2700G's memory taken), left alone, paused and played: its key says
//! what it does and its loop keeps its pace.
//!
//! Iterate: the textbook check of an animation looks at two screenshots and
//! sees that they differ, which a loop that stutters or skips passes; ours
//! reads each step the image logged against the image's own clock, every
//! 1.2 s of a minute, so a step late, lost or out of order fails.

use super::apps::Hands;
use super::game::ram_log;
#[allow(clippy::wildcard_imports)]
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// The PC's time the relay gives, and the newest frame's (seconds, UTC).
const PC_UTC: i64 = 1_793_457_300;
const NEWEST: i64 = 1_793_457_000;
/// The past frames (two hours, ten minutes apart).
const PAST: usize = 13;
/// The band slots kit 20 had on the X51v.
const SLOTS: &str = "48";
/// The two presses on the radar's key (kit 20's log): where each landed
/// and lifted, the second a pixel above the key.
const PRESSES: [[(u16, u16); 2]; 2] = [[(47, 509), (53, 513)], [(58, 502), (55, 473)]];
/// The left top of the key's mark.
const MARK: (usize, usize) = (40, 494);

/// Each frame's answer: a real rain tile over the whole view, moved on by a
/// few rows a frame, so every frame wants bands of its own.
fn rain() -> Result<Vec<Vec<u8>>, String> {
    use rp_weather::tiles::{VIEW_H, VIEW_W, View};
    let png = include_bytes!("../../../shell/weather/tests/data/rainviewer-7-29-52.png");
    let mut tile = vec![0u32; 256 * 256];
    let mut data = vec![0u8; 256 * 1024];
    let mut raw = vec![0u8; 256 * (1 + 256 * 4)];
    rp_weather::png::decode(png, &mut tile, &mut data, &mut raw)
        .map_err(|e| format!("radar loop: the rain tile: {e:?}"))?;
    let p = rp_weather::settings::Settings::DEFAULT.place();
    let v = View::centred(p.lat, p.lon);
    (0..PAST)
        .map(|f| {
            let mut moved = tile.clone();
            moved.rotate_right(256 * 6 * f);
            let mut px = vec![0u32; VIEW_W * VIEW_H];
            for k in 0..9 {
                v.place(k, &moved, &mut px);
            }
            rp_weather::rprn::encode(&px).ok_or("radar loop: too many rain colors".into())
        })
        .collect()
}

/// The dock: the time, the frames, the map and each frame's rain; every
/// other question refused.
///
/// It joins again when its cable drops, as the PC's own relay does, and says
/// each join, the first question heard and each drop: a dock that had left
/// without a word looked like a radar that never played (2026-12-31).
fn relay(map: &[u8], rain: &[Vec<u8>], stop: &AtomicBool) -> Result<(), String> {
    let mut joins = 0;
    while !stop.load(Ordering::Relaxed) {
        let mut s = match usb_connect(3) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("    radar loop: the dock can't join: {e}");
                continue;
            }
        };
        joins += 1;
        eprintln!("    radar loop: the dock joined ({joins})");
        let why = serve(&mut s, map, rain, stop);
        eprintln!("    radar loop: the dock left: {why}");
        std::thread::sleep(Duration::from_millis(300));
    }
    if joins == 0 {
        return Err("radar loop: its dock never joined".into());
    }
    Ok(())
}

/// The dock's answers on one join; why it ended.
fn serve(s: &mut std::net::TcpStream, map: &[u8], rain: &[Vec<u8>], stop: &AtomicBool) -> String {
    let mut heard = false;
    let times: Vec<String> = (0..PAST as i64)
        .map(|k| (NEWEST - 600 * (PAST as i64 - 1 - k)).to_string())
        .collect();
    let ok = |b: &[u8]| [format!("RPNET 200 {}\n", b.len()).as_bytes(), b].concat();
    let (mut line, mut buf) = (Vec::new(), [0u8; 512]);
    while !stop.load(Ordering::Relaxed) {
        let n = match s.read(&mut buf) {
            Ok(0) => return "the cable closed".into(),
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(e) => return format!("the cable: {e}"),
        };
        for &b in &buf[..n] {
            if b != b'\n' {
                line.push(b);
                continue;
            }
            let text = String::from_utf8_lossy(&line).trim_end().to_string();
            line.clear();
            let Some(at) = text.find("RPNET ") else {
                continue;
            };
            if !core::mem::replace(&mut heard, true) {
                eprintln!("    radar loop: the dock's first question: {}", &text[at..]);
            }
            let w: Vec<&str> = text[at..].split(' ').collect();
            let answer = match w[1] {
                "PING" => format!("RPNET 200 0 {PC_UTC} 0\n").into_bytes(),
                "FRAMES" => ok(times.join(" ").as_bytes()),
                "LAYERS" => ok(map),
                "RAIN" => match w.get(2).and_then(|f| rain.get(f.parse::<usize>().ok()?)) {
                    Some(r) => ok(r),
                    None => b"RPNET 404 0\n".to_vec(),
                },
                _ => b"RPNET 404 0\n".to_vec(),
            };
            if let Err(e) = s.write_all(&answer) {
                return format!("an answer not taken: {e}");
            }
        }
    }
    "the check is over".into()
}

/// The frames shown, in order, that `log` tells of.
fn shown(log: &str) -> Vec<usize> {
    log.lines()
        .filter_map(|l| {
            let r = l.split("radar: frame Some(").nth(1)?;
            let (n, rest) = r.split_once(')')?;
            rest.starts_with(" shown").then(|| n.parse().ok())?
        })
        .collect()
}

/// Halfway between the least the two bars show and the most the key shows
/// without them (the sum of three colors).
const HALFWAY: i32 = 256;

/// Whether the key's mark is the two bars (playing), by the screen: its
/// left bar and the gap beside it differ, the triangle covers both. Told
/// apart halfway between the two marks as drawn (the test below).
fn bars(rgb: &[u8]) -> bool {
    contrast(rgb, MARK.1 + 14) > HALFWAY
}

/// How far the left bar's place is from the gap beside it, in row `y`.
fn contrast(rgb: &[u8], y: usize) -> i32 {
    let at = |x: usize| {
        let i = (y * rp_today::W + MARK.0 + x) * 3;
        rgb[i..i + 3].iter().map(|&b| i32::from(b)).sum::<i32>()
    };
    (at(3) - at(9)).abs()
}

/// The check.
pub fn radar_loop(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        return Err("radar loop: this emulator has no USB controller model".into());
    }
    let release = crate::arm_release(root);
    let loader = emu_dir(root)?.join("rp-loader.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let image = variant_image(root, "rp-today", ("RP_TODAY_BAND_SLOTS", SLOTS))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let (map, rain) = (today_output(&release, "radar.zz")?, rain()?);
    let sd = today_card(root, &release)?;
    let mut args: Vec<String> = usb_args(3).into();
    args.extend(["-icount".into(), "shift=0".into()]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let stop = AtomicBool::new(false);
    let log = || ram_log(root, hands.wsl);
    let walk = || -> Result<(), String> {
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let mut press = |[down, up]: [(u16, u16); 2]| -> Result<(), String> {
            touch(&mut qmp, &Action::TouchDown(down.0, down.1))?;
            hands.hold(80)?;
            touch(&mut qmp, &Action::TouchDown(up.0, up.1))?;
            hands.hold(80)?;
            touch(&mut qmp, &Action::TouchUp).map(|_| ())
        };
        hands.hold(8000)?;
        // Weather (Today's weather), then its Radar tab.
        press([(240, 150); 2])?;
        hands.hold(3000)?;
        press([(420, 580); 2])?;
        // Untouched, it plays once every frame is in.
        let mut waited = 0;
        while shown(&log()?).len() < PAST + 2 {
            hands.hold(500)?;
            waited += 1;
            if waited > 240 {
                return Err("radar loop: it never played, untouched, in 120 s".into());
            }
        }
        if !log()?.contains(&format!("radar: {SLOTS} band slots of 143")) {
            return Err(format!("radar loop: not {SLOTS} band slots of 143"));
        }
        if !bars(&hands.dump("radar-playing")?) {
            return Err("radar loop: playing, its key doesn't show two bars".into());
        }
        // A minute of it, a look every 1.2 s: the longest a step may take
        // is the hold on the newest frame.
        let begun = shown(&log()?).len();
        let mut before = begun;
        for look in 0..50 {
            hands.hold(1300)?;
            let now = shown(&log()?).len();
            if now == before {
                return Err(format!("radar loop: it stood still at look {look}"));
            }
            before = now;
        }
        let steps = shown(&log()?);
        let minute = &steps[begun..];
        if let Some(w) = minute.windows(2).find(|w| w[1] != (w[0] + 1) % PAST) {
            return Err(format!("radar loop: frame {} came after {}", w[1], w[0]));
        }
        // 65 s at 12 steps of 400 ms and one of 1.2 s: 6 s a turn of 13.
        let want = 65 * PAST / 6;
        eprintln!(
            "    radar loop: {} steps in 65 s of the image's time, in order ({want} at its full pace)",
            minute.len()
        );
        if minute.len() * 10 < want * 9 {
            return Err(format!("radar loop: {} steps of {want}", minute.len()));
        }
        let text = log()?;
        for never in ["not shown (", "not composed (", "frame None shown"] {
            if let Some(l) = text
                .lines()
                .find(|l| l.contains("radar: ") && l.contains(never))
            {
                return Err(format!("radar loop: {l}"));
            }
        }
        let state = |text: &str| -> String {
            let l = text.lines().rfind(|l| l.contains("radar loop: waits"));
            l.unwrap_or("").to_string()
        };
        let s = state(&text);
        // (Room for every frame isn't asked: this rain wants 143 band slots
        // of 48, and the loop composes as it comes round, at the pace above.)
        // Each fault from here on is kept and the walk goes on, so a run
        // says them all.
        let mut faults = Vec::new();
        if !s.contains("complete true, playing true, on the tab true") {
            faults.push(format!("radar loop: playing, its state: {s}"));
        }
        // The key pauses it and says play; again, it plays at once.
        press(PRESSES[0])?;
        hands.hold(800)?;
        let at = shown(&log()?).len();
        hands.hold(3000)?;
        if shown(&log()?).len() != at {
            faults.push("radar loop: paused, it went on".to_string());
        }
        if !state(&log()?).contains("playing false") {
            faults.push(format!("radar loop: paused, its state: {}", state(&log()?)));
        }
        if bars(&hands.dump("radar-paused")?) {
            faults.push("radar loop: paused, its key still shows two bars".to_string());
        }
        press(PRESSES[1])?;
        hands.hold(1600)?;
        if shown(&log()?).len() == at {
            faults.push("radar loop: played again, it stood still".to_string());
        }
        if !bars(&hands.dump("radar-again")?) {
            faults.push("radar loop: playing again, its key doesn't show two bars".to_string());
        }
        // Paused, left for another page of Weather and opened again: it
        // plays (kit 20 stayed paused on every later visit).
        press(PRESSES[0])?;
        hands.hold(800)?;
        if !state(&log()?).contains("playing false") {
            faults.push("radar loop: the third press didn't pause it".to_string());
        }
        press([(60, 580); 2])?;
        hands.hold(4000)?;
        hands.dump("radar-left")?;
        let at = shown(&log()?).len();
        press([(420, 580); 2])?;
        hands.hold(9000)?;
        let text = log()?;
        if !state(&text).contains("playing true, on the tab true") {
            faults.push(format!(
                "radar loop: opened again, its state: {}",
                state(&text)
            ));
        }
        let again = shown(&text)[at..].to_vec();
        eprintln!("    radar loop: opened again, frames {again:?} in 9 s");
        if again.len() < 10 {
            faults.push(format!(
                "radar loop: opened again, {} steps in 9 s",
                again.len()
            ));
        }
        if !bars(&hands.dump("radar-second-visit")?) {
            faults.push("radar loop: opened again, its key doesn't show two bars".to_string());
        }
        if faults.is_empty() {
            Ok(())
        } else {
            Err(faults.join("; "))
        }
    };
    let kept = scratch(root, "radar-loop-log.txt")?;
    let run = || -> Result<(), String> {
        std::thread::scope(|t| {
            let r = t.spawn(|| relay(&map, &rain, &stop));
            let done = walk();
            if let Ok(text) = log() {
                let _ = std::fs::write(&kept, text);
            }
            stop.store(true, Ordering::Relaxed);
            let relayed = r
                .join()
                .map_err(|_| "radar loop: the relay fell".to_string())?;
            // (a dock that never came is why nothing played: said first)
            relayed.and(done)
        })
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: sd.as_deref(),
            steps: &[],
            extra: &extra,
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(1800),
        },
    )?;
    eprintln!("    radar loop OK: it plays untouched and in step, and its key says what it does");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_shell::Input;

    /// The radar's key as the X51v draws it, playing, paused, and its bare
    /// glass above the mark: the check says bars for the first alone, and
    /// its line lies halfway.
    #[test]
    fn the_two_bars_are_told_from_a_key_without_them() {
        let wall = vec![0x80; rp_today::W * rp_today::H * 3 / 2];
        let tap = |x, y| [Input::PenDown { x, y }, Input::PenUp { x, y }];
        let steps = [tap(240, 150), tap(420, 580), tap(47, 509)].concat();
        let all = crate::emu::today_screens(
            &wall,
            None,
            &steps,
            true,
            None,
            &crate::emu::empty_organiser,
        );
        let (playing, paused) = (&all[all.len() - 3], &all[all.len() - 1]);
        let (with, without) = (
            contrast(playing, MARK.1 + 14),
            contrast(paused, MARK.1 + 14).max(contrast(playing, MARK.1 - 8)),
        );
        std::println!("the bars {with}, no bars {without}");
        assert!(bars(playing) && !bars(paused));
        assert!((HALFWAY - (with + without) / 2).abs() <= 15);
    }
}
