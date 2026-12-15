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
fn args(first: &str, end_s: u32) -> String {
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
    let dlls = root.join("target").join("xash-pc").join("dll");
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
        std::thread::spawn(move || watch_live(&engine_log, named.as_deref(), limit));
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
        "hl-bot: {:.0} s of real time; {entered} maps entered, {left} left by their exits, {fights} fights, {assists} assists\n",
        started.elapsed().as_secs_f64()
    ));
    Ok(out)
}

/// How long the bot may write nothing (`RP_HLBOT_STALL_S`, default
/// 10 minutes of real time: the owner, 2026-12-14, "a time limit 6 hours
/// is rediculous"; the slowest map so far took 13 at low priority).
fn stall_limit() -> std::time::Duration {
    std::time::Duration::from_secs(
        std::env::var("RP_HLBOT_STALL_S")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10 * 60),
    )
}

/// Ends the process when the engine's log (`live`) hasn't grown for
/// `limit`, its bot lines copied to `named` as it grows (a stuck engine or
/// bot never hands the play back).
fn watch_live(live: &Path, named: Option<&Path>, limit: std::time::Duration) {
    let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
    let copy = || {
        if let (Some(to), Ok(text)) = (named, std::fs::read_to_string(live)) {
            let bot: String = text
                .lines()
                .filter_map(|l| l.find("rp-bot:").map(|at| &l[at..]))
                .flat_map(|l| [l, "\n"])
                .collect();
            let _ = std::fs::write(to, bot);
        }
    };
    let (mut seen, mut since) = (size(live), std::time::Instant::now());
    loop {
        std::thread::sleep(std::time::Duration::from_secs(15));
        let now = size(live);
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
            std::process::exit(3);
        }
    }
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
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
    fn the_bot_s_words_start_the_map_with_the_bot_and_the_card_s_folders() {
        let a = super::args("c1a0", 600);
        assert!(a.starts_with("+map c1a0 -rpbot -rpend 600"));
        assert!(!a.contains("-rpavoid") || std::env::var_os("RP_BOT_AVOID").is_some());
        assert!(a.contains("-rpbase /rp-xash/game -rodir /Ports"));
    }
}
