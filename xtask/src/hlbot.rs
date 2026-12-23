//! `cargo xtask hl-bot [first-map] [--maps N]` (R737, ROADMAP 7h8-7h9):
//! the campaign bot plays Half-Life on the PC build of the port.
//!
//! Iterate, don't imitate (rule 0). A campaign test that needs a person
//! to play all 96 maps is never run; deathmatch bots know nothing of the
//! campaign's buttons and lifts, and tool-assisted runs replay a fixed
//! file on Valve's own binary. Ours: the routes `cargo xtask hl-route`
//! makes from each map's own BSP (`target/hl-route/rpbot.txt`), walked by
//! the bot in the engine's platform layer (`ports/xash/platform/bot_rp.c`,
//! `-rpbot`) through the game's own input, the whole game running at the
//! fixed step (the same play every run), on the PC build of the X51v's own
//! C (`cargo xtask xash-pc`, R620) far faster than the device. The play's
//! "rp-bot:" lines are its report: each map entered, each exit with its
//! time, every fight and every assist (the target none).

use std::path::Path;

/// The run's words: the card's own settings for the PC (`-rpbase`,
/// `-rodir`, the client's), the bot, and a clock long enough for the
/// campaign (`-rpend` in seconds of play).
pub(crate) fn args(first: &str, end_s: u32) -> String {
    // -log: the engine's console to engine.log, flushed line by line (its
    // own Sys_PrintLog): a level that hangs before the bot's first frame
    // still shows where (R782, c2a5d 2026-12-14).
    // `resume:<folder>`: the saves kept from a stopped run, the game
    // loaded from its last autosave (the owner, 2026-12-14: "i dont want
    // you to lose progress")
    let start = if first.starts_with("resume:") {
        "+load autosave".to_string()
    } else {
        format!("+map {first}")
    };
    format!(
        "{start} -rpbot -rpend {end_s} -rpnoholdend -rpbase /rp-xash/game -rodir /Ports -console -log \
         +cl_nopred 0 +cl_lw 1 +rp_defaults 5 +rp_emit 2{}",
        avoid_words()
    )
}

/// ` -rpavoid <map:point;...>`: the put-ons that came just before an
/// engine stop in this run's earlier attempts (RP_BOT_AVOID, set by the
/// attempt loop; R791), or nothing. Only the list's own characters are
/// kept (a map name, digits, `:` and `;`), so it is always one word.
fn avoid_words() -> String {
    let list: String = std::env::var("RP_BOT_AVOID")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | ';' | '_'))
        .take(200)
        .collect();
    if list.is_empty() {
        String::new()
    } else {
        format!(" -rpavoid {list}")
    }
}

/// The routes a run plays, and the name of its files: the ones a speedrun
/// taught (R782, `cargo xtask hl-demo-routes`) when made since the
/// generated ones (`hl-bot-taught`), else the generated (`hl-bot`).
#[must_use]
pub fn routes(root: &Path) -> (std::path::PathBuf, &'static str) {
    let routes = root.join("target").join("hl-route").join("rpbot.txt");
    let taught = routes.with_file_name("rpbot-demo.txt");
    let when = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    if when(&taught).is_some() && when(&taught) >= when(&routes) {
        (taught, "hl-bot-taught")
    } else {
        (routes, "hl-bot")
    }
}

/// Plays from `first` for at most `end_s` seconds of game time, the
/// bot's lines into `local/runs/<name>.txt` ([`routes`]); the counts
/// summed.
///
/// # Errors
/// No PC build, no routes, no game files, or the play failed.
pub fn run(root: &Path, valve: &Path, first: &str, end_s: u32) -> Result<String, String> {
    use rp_legacysync::game;
    let (routes, name) = routes(root);
    if name != "hl-bot" {
        eprintln!(
            "    hl-bot: the routes taught by the speedrun ({})",
            routes.display()
        );
    }
    if !routes.is_file() {
        return Err(format!(
            "{}: none yet (cargo xtask hl-route)",
            routes.display()
        ));
    }
    let dlls = crate::xashpc::out_dir(root).join("dll");
    if !dlls.join("engine.dll").is_file() {
        return Err(format!(
            "{}: no PC build (cargo xtask xash-pc)",
            dlls.display()
        ));
    }
    let xash = root
        .join("target")
        .join("xash-kit")
        .join("card")
        .join("rp-xash");
    if !xash.join("engine.rpm").is_file() {
        return Err(format!(
            "{}: no kit folder (cargo xtask xash-kit)",
            xash.display()
        ));
    }
    let ports = valve
        .parent()
        .ok_or("the game's folder has no parent")?
        .to_path_buf();
    // a fresh base each run: its settings as the kit's, the routes in the
    // game's folder where the engine's file system finds them
    // (its own per routes: a taught run beside a generated one)
    let base = root
        .join("target")
        .join("hl-bot")
        .join(if name == "hl-bot" {
            "game".into()
        } else {
            format!("game-{name}")
        });
    let _ = std::fs::remove_dir_all(&base);
    copy_dir(&xash.join("game"), &base)?;
    let bvalve = base.join("valve");
    std::fs::create_dir_all(&bvalve).map_err(|e| format!("{}: {e}", bvalve.display()))?;
    if let Some(kept) = first.strip_prefix("resume:") {
        copy_dir(Path::new(kept), &bvalve.join("save"))?;
    }
    std::fs::copy(&routes, bvalve.join("rpbot.txt"))
        .map_err(|e| format!("{}: {e}", routes.display()))?;
    let play = game::Play {
        dlls,
        mounts: vec![("/Ports".into(), ports), ("/rp-xash".into(), xash.clone())],
        base: ("/rp-xash/game".into(), base.clone()),
        args: args(first, end_s),
        tape: None,
        // the bot's lines, and the engine's on a level change or an
        // error (a change that hangs shows where)
        keep: Some(
            "rp-bot:|hangelevel|Loading|loading|Error|ERROR|error|isconnect|landmark|Couldn't|can't|Can't|SV_Spawn|restore|Restor"
                .into(),
        ),
    };
    let started = std::time::Instant::now();
    let mut last = std::time::Instant::now();
    // R782: the bot writes each line to the live log as it plays
    // (RP_BOT_LOG, set by the command that runs this); a run whose bot
    // writes nothing new for the limit ends here, its lines already safe
    // in that file (the owner's run of 2026-12-14 sat 6 hours in c2a5d and
    // the stop lost its log; the play hands a bot run no frames, so the
    // watch is a thread of its own)
    // the engine's own log is the live one (the bot prints through its
    // console, -log flushes each line); copied to the runner's named live
    // file as it grows
    {
        let engine_log = base.join("engine.log");
        let named = std::env::var_os("RP_BOT_LOG").map(std::path::PathBuf::from);
        let limit = stall_limit();
        let progress = progress_limit();
        std::thread::spawn(move || {
            watch_live(&engine_log, named.as_deref(), limit, progress, None, None)
        });
    }
    let played = game::play(&play, &mut |n, _rgb| {
        if last.elapsed().as_secs() >= 30 {
            last = std::time::Instant::now();
            eprintln!(
                "    hl-bot: {n} frames ({:.0} s of play)",
                f64::from(n) / 30.0
            );
        }
        true
    })?;
    // the console's last lines beside the report: a run that stalls (the
    // bot's lines stop) shows what the engine was doing
    let tail = root
        .join("local")
        .join("runs")
        .join(format!("{name}-tail.txt"));
    let _ = std::fs::write(&tail, played.tail.join("\n") + "\n");
    let lines: Vec<&String> = played.kept.iter().collect();
    let mut out = String::new();
    for l in &lines {
        // from "rp-bot:" on (the console's color codes before it off)
        out.push_str(l.find("rp-bot:").map_or(l.as_str(), |at| &l[at..]));
        out.push('\n');
    }
    let entered = lines
        .iter()
        .filter(|l| l.contains(" entered from "))
        .count();
    let left = lines.iter().filter(|l| l.contains(" left for ")).count();
    let assists = lines.iter().filter(|l| l.contains(": assist ")).count();
    let fights = lines.iter().filter(|l| l.contains(": fighting a ")).count();
    out.push_str(&format!(
        "hl-bot: {:.0} s of real time; {entered} maps entered ({} different), {left} left by their exits, {fights} fights, {assists} assists\n",
        started.elapsed().as_secs_f64(),
        maps_entered(&out)
    ));
    out.push_str(&format!("hl-bot: {}\n", ending(&out)));
    Ok(out)
}

/// How long the bot may write nothing (`RP_HLBOT_STALL_S`, default
/// 10 minutes of real time: the owner, 2026-12-14, "a time limit 6 hours
/// is rediculous"; the slowest map so far took 13 at low priority).
pub(crate) fn stall_limit() -> std::time::Duration {
    std::time::Duration::from_secs(
        std::env::var("RP_HLBOT_STALL_S")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10 * 60),
    )
}

/// How long the run may go without new ground ([`ground`]: a map it hasn't
/// entered, or a route point further than it had come on one)
/// (`RP_HLBOT_PROGRESS_S`, default 30 minutes of real time: the slowest
/// map so far took 13 at low priority). A bot that goes round writes all
/// the while, so the log's growth alone never ends it: the run of
/// 2026-12-15 went between c4a3 and c5a1 for six hours.
pub(crate) fn progress_limit() -> std::time::Duration {
    std::time::Duration::from_secs(
        std::env::var("RP_HLBOT_PROGRESS_S")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(30 * 60),
    )
}

/// The different maps the bot's lines say it entered.
fn maps_entered(bot: &str) -> usize {
    let mut seen: Vec<&str> = bot
        .lines()
        .filter(|l| l.contains(" entered from "))
        .filter_map(|l| l.split("rp-bot: ").nth(1)?.split_whitespace().next())
        .collect();
    seen.sort_unstable();
    seen.dedup();
    seen.len()
}

/// How far the run has come: the different maps entered, and on each map
/// the furthest route point the bot named. It only grows on ground the run
/// hasn't covered, so a bot going round two maps stands still by it while
/// one working up a long map doesn't (R799: c4a1e's tower took the run's
/// 30 minutes at 12 s of play a minute, at its last point when it was
/// ended for "no new map").
fn ground(bot: &str) -> usize {
    let mut best: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for l in bot.lines() {
        let Some(l) = l.split("rp-bot: ").nth(1) else {
            continue;
        };
        let w: Vec<&str> = l.split_whitespace().collect();
        let Some(map) = w.windows(2).find(|p| p[0] == "on").map(|p| p[1]) else {
            continue;
        };
        let point = w
            .windows(3)
            .find(|p| p[0] == "point" && p[2] == "of")
            .and_then(|p| p[1].parse().ok());
        if let Some(n) = point {
            let b = best.entry(map.trim_end_matches(':')).or_default();
            *b = (*b).max(n);
        }
    }
    // a taped run's segments (K13, hltape.rs): each one begun is ground
    let segments = bot
        .lines()
        .filter(|l| {
            l.contains("rp-tape: segment") && (l.ends_with("taping") || l.ends_with("playing"))
        })
        .count();
    maps_entered(bot) + best.values().sum::<usize>() + segments
}

/// How the run ended, from the bot's lines, plainly.
fn ending(bot: &str) -> String {
    let said = |w: &str| bot.lines().rev().find(|l| l.contains(w));
    if let Some(l) = said("the game's end reached") {
        return format!("PASS: {}", l.split("rp-bot: ").nth(1).unwrap_or(l));
    }
    for w in ["going round:", "gave up on "] {
        if let Some(l) = said(w) {
            return format!("FAIL: {}", l.split("rp-bot: ").nth(1).unwrap_or(l));
        }
    }
    "FAIL: the run ended before the game's end (no line from the bot says why)".into()
}

/// Ends the process when the engine's log (`live`) hasn't grown for
/// `limit`, or the run has covered no new ground for `progress`, its
/// bot lines copied to `named` as it grows (a stuck engine or bot never
/// hands the play back; one going round writes all the while).
pub(crate) fn watch_live(
    live: &Path,
    named: Option<&Path>,
    limit: std::time::Duration,
    progress: std::time::Duration,
    // set when the run it watches is over: a process playing runs one
    // after another (hl-tape check) ends each run's watcher with its run,
    // never leaves it to call a finished log stuck
    stop: Option<&std::sync::atomic::AtomicBool>,
    // what is kept before it ends the process (hl-tape: the store, so a
    // stuck recording's finished tapes and entry saves are there for
    // `from:N`, 2026-12-22)
    before_end: Option<&dyn Fn()>,
) {
    let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
    let copy = || {
        if let (Some(to), Ok(text)) = (named, std::fs::read_to_string(live)) {
            let bot: String = text
                .lines()
                .filter_map(|l| {
                    l.find("rp-bot:")
                        .or_else(|| l.find("rp-tape:"))
                        .map(|at| &l[at..])
                })
                .flat_map(|l| [l, "\n"])
                .collect();
            let _ = std::fs::write(to, bot);
        }
    };
    let (mut seen, mut since) = (size(live), std::time::Instant::now());
    let (mut far, mut new_at) = (0, std::time::Instant::now());
    loop {
        std::thread::sleep(std::time::Duration::from_secs(15));
        if stop.is_some_and(|s| s.load(std::sync::atomic::Ordering::Relaxed)) {
            return;
        }
        let now = size(live);
        let m = std::fs::read_to_string(live).map_or(far, |t| ground(&t));
        if m > far {
            (far, new_at) = (m, std::time::Instant::now());
        } else if new_at.elapsed() >= progress {
            copy();
            let last = std::fs::read_to_string(live)
                .ok()
                .and_then(|t| {
                    t.lines()
                        .rev()
                        .find(|l| l.contains("rp-bot: on "))
                        .map(|l| l[l.find("rp-bot: ").unwrap_or(0)..].to_string())
                })
                .unwrap_or_default();
            eprintln!(
                "    hl-bot: no new map or route point for {} s (the bot's last place: {last}): going round; the run ends, its lines in {}",
                progress.as_secs(),
                live.display()
            );
            if let Some(f) = before_end {
                f();
            }
            std::process::exit(4);
        }
        if now != seen {
            (seen, since) = (now, std::time::Instant::now());
            copy();
        } else if since.elapsed() >= limit {
            copy();
            eprintln!(
                "    hl-bot: the engine's log stopped for {} s: stuck; the run ends, its lines in {}",
                limit.as_secs(),
                live.display()
            );
            if let Some(f) = before_end {
                f();
            }
            std::process::exit(3);
        }
    }
}

pub(crate) fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for e in std::fs::read_dir(from)
        .map_err(|e| format!("{}: {e}", from.display()))?
        .flatten()
    {
        let (s, d) = (e.path(), to.join(e.file_name()));
        if s.is_dir() {
            copy_dir(&s, &d)?;
        } else {
            std::fs::copy(&s, &d).map_err(|e| format!("{}: {e}", s.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_map_is_progress_and_going_round_is_not() {
        // R799: the run on c4a1e, ended at its last point for no new map
        let a = "rp-bot: c4a1e entered from c4a1d\nrp-bot: on c4a1e 330 s in, point 197 of 206, at (1 2 3), 14 assists\n";
        let b = format!(
            "{a}rp-bot: assist 17 on c4a1e: put 3136 units on, at point 206 of 206 (1 2 3)\n"
        );
        use super::ground;
        assert!(ground(&b) > ground(a));
        // the same two maps again, no further on either
        let round = "rp-bot: c4a3 entered from c5a1\nrp-bot: on c4a3 30 s in, point 9 of 80, at (1 2 3), 0 assists\nrp-bot: c5a1 entered from c4a3\nrp-bot: on c5a1 30 s in, point 2 of 2, at (1 2 3), 0 assists\n";
        assert_eq!(ground(&round.repeat(5)), ground(round));
    }

    #[test]
    fn going_round_two_maps_is_no_new_map_and_the_end_is_a_pass() {
        // the 2026-12-15 run's lines: c4a3 and c5a1 again and again
        let mut round = String::new();
        for _ in 0..20 {
            round.push_str("rp-bot: c5a1 entered from c4a3: its route (2 points, 1 legs)\n");
            round.push_str("rp-bot: c4a3 entered from c5a1: its route (265 points, 4 legs)\n");
        }
        assert_eq!(super::maps_entered(&round), 2);
        assert!(super::ending(&round).starts_with("FAIL: the run ended before"));
        let stuck = format!(
            "{round}rp-bot: going round: c4a3 and c5a1 lead only to each other (entered a fourth time); the run ends\n"
        );
        assert_eq!(
            super::ending(&stuck),
            "FAIL: going round: c4a3 and c5a1 lead only to each other (entered a fourth time); the run ends"
        );
        let end = "rp-bot: c4a3 entered from c4a1f: its route\nrp-bot: c5a1 entered from c4a3: its route\n\
                   rp-bot: the game's end reached: c5a1, the campaign's last map, after 98 maps and 412 assists; the run ends\n";
        assert_eq!(super::maps_entered(end), 2);
        assert!(super::ending(end).starts_with("PASS: the game's end reached: c5a1"));
        // the console's color codes before the bot's words don't count
        assert_eq!(
            super::maps_entered("^7rp-bot: c1a0 entered from c0a0e: its route\n"),
            1
        );
    }

    #[test]
    fn the_bot_s_words_start_the_map_with_the_bot_and_the_card_s_folders() {
        let a = super::args("c1a0", 600);
        assert!(a.starts_with("+map c1a0 -rpbot -rpend 600"));
        assert!(!a.contains("-rpavoid") || std::env::var_os("RP_BOT_AVOID").is_some());
        assert!(a.contains("-rpbase /rp-xash/game -rodir /Ports"));
    }
}

/// One map visit in a bot's lines: the map, his places in order (each
/// "on MAP n s in ... at (x y z)" and the place he left from) and where
/// each put-on set him (K13: [`crate::hlroute::walk_picture`] draws them).
#[derive(Debug, Default, PartialEq)]
pub struct Walk {
    pub map: String,
    pub at: Vec<[f32; 3]>,
    pub put_ons: Vec<[f32; 3]>,
}

/// The last "(x y z)" in a line.
fn place(line: &str) -> Option<[f32; 3]> {
    let open = line.rfind('(')?;
    let close = open + line[open..].find(')')?;
    let mut it = line[open + 1..close]
        .split_whitespace()
        .map(str::parse::<f32>);
    Some([it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?])
}

/// A bot run's lines split into its map visits, in order.
#[must_use]
pub fn walks(lines: &str) -> Vec<Walk> {
    let mut out: Vec<Walk> = Vec::new();
    // the emulator's lines come twice, the serial log's (with its time)
    // then the engine's: a line the same as the one before is the same
    let mut prev = "";
    for l in lines.lines() {
        let Some(at) = l.find("rp-bot: ") else {
            continue;
        };
        let l = &l[at + 8..];
        if l == prev {
            continue;
        }
        prev = l;
        if let Some((map, _)) = l.split_once(" entered from") {
            out.push(Walk {
                map: map.to_string(),
                ..Walk::default()
            });
        } else if let Some(rest) = l.strip_prefix("walk ") {
            let mut it = rest.split_whitespace();
            let map = it.next().unwrap_or("");
            let v: Vec<f32> = it.filter_map(|x| x.parse().ok()).collect();
            if v.len() == 3 && out.last().is_some_and(|w| w.map == map) {
                out.last_mut().unwrap().at.push([v[0], v[1], v[2]]);
            }
        } else if let Some(rest) = l.strip_prefix("on ") {
            let map = rest.split([' ', ':']).next().unwrap_or("");
            if rest.contains(" s in, point ") && out.last().is_some_and(|w| w.map == map) {
                if let Some(p) = place(l) {
                    out.last_mut().unwrap().at.push(p);
                }
            }
        } else if let Some(rest) = l.strip_prefix("assist ") {
            let map = rest
                .split(" on ")
                .nth(1)
                .and_then(|r| r.split(':').next())
                .unwrap_or("");
            if rest.contains(": put ") && out.last().is_some_and(|w| w.map == map) {
                if let Some(p) = place(l) {
                    out.last_mut().unwrap().put_ons.push(p);
                }
            }
        } else if l.contains(" left for ") {
            let map = l.split(' ').next().unwrap_or("");
            if out.last().is_some_and(|w| w.map == map) {
                if let Some(p) = place(l) {
                    out.last_mut().unwrap().at.push(p);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod walk_tests {
    use super::*;

    #[test]
    fn walks_split_by_map_with_places_and_put_ons() {
        let log = "rp-bot: c0a0 entered from (start): its route (156 points, 1 legs, 0 low)\n\
                   rp-bot: on c0a0 2 s in, point 2 of 156, at (2858 2807 496), 0 assists\n\
                   [00:01] rp-bot: on c0a0 4 s in, point 3 of 156, at (2668 2811 496), 0 assists\n\
                   rp-bot: walk c0a0 2700 2810 496\n\
                   [00:00:18] rp-bot: walk c0a0 2700 2810 496\n\
                   rp-bot: on c0a0 blocked before point 4: round it to the left\n\
                   rp-bot: assist 1 on c0a0: put 180 units on, at point 5 of 156 (-2452 3156 -481)\n\
                   rp-bot: c0a0 left for c0a0a after 38.5 s, 0 assists, from (-2307 -2272 496)\n\
                   rp-bot: c0a0a entered from c0a0: its route (212 points, 1 legs, 0 low)\n\
                   rp-bot: on c0a0a 2 s in, point 1 of 212, at (-1758 -1491 47), 0 assists\n";
        let w = walks(log);
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].map, "c0a0");
        assert_eq!(
            w[0].at,
            vec![
                [2858.0, 2807.0, 496.0],
                [2668.0, 2811.0, 496.0],
                [2700.0, 2810.0, 496.0],
                [-2307.0, -2272.0, 496.0]
            ]
        );
        assert_eq!(w[0].put_ons, vec![[-2452.0, 3156.0, -481.0]]);
        assert_eq!(w[1].map, "c0a0a");
        assert_eq!(w[1].at.len(), 1);
    }
}
