//! `cargo xtask hl-tape record | check | play` (K13, R816): the
//! Half-Life play-through as a taped, segmented run
//! (docs/research/hl-taped-run.md).
//!
//! Iterate, don't imitate (rule 0). The live bot (`hl-bot`) found its way
//! anew every run, and each 6-hour run met a new map that lost it. Half-
//! Life's TAS tools (Bunnymod XT's `.hltas`) make a run repeat instead: the
//! inputs frame by frame, at a fixed frame time, each segment from a save.
//! Ours, in the engine (`ports/xash/platform/tape_rp.c`): one segment a map
//! visit, each started from a load of its own entry save in recording,
//! checking and the whole replay alike, at an exact 1/32 s step, reseeded
//! every frame, with sync marks that name the frame a replay drifts at.
//!
//! - `record [first-map] [secs]`: the bot plays and every segment is taped;
//!   the tapes and their entry saves are kept in `target/hl-tape/store`.
//! - `check [N]`: each kept segment (or segment N) replayed alone from its
//!   save, nothing drawn, and named: replayed exactly, or where it drifted.
//! - `play [N]`: the whole run replayed from segment N (0: the start).

use std::path::{Path, PathBuf};

use crate::hlbot;

/// What a run does.
pub enum Mode {
    /// The bot plays from this map; every segment taped.
    Record(String),
    /// One kept segment replayed alone.
    Check(u32),
    /// The kept segments replayed in order from this one.
    Play(u32),
}

/// Where the tapes and their entry saves are kept between runs.
#[must_use]
pub fn store(root: &Path) -> PathBuf {
    root.join("target").join("hl-tape").join("store")
}

/// The engine's words for a mode (`secs`: the run's limit in seconds of
/// play). Never drawn here (`r_norefresh`): the moves are the tape's or
/// the bot's, the pictures nobody's; the X51v's replay draws.
#[must_use]
pub fn args(mode: &Mode, secs: u32) -> String {
    let common = format!(
        "-rpend {secs} -rpnoholdend -rpnoload -rpbase /rp-xash/game -rodir /Ports -console -log \
         +cl_nopred 0 +cl_lw 1 +rp_defaults 5 +rp_emit 2"
    );
    match mode {
        // recorded undrawn too: the bot reads no pictures, and each frame
        // drawn through the PC's 2700G model cost the run 4 s of real time
        // for 1 of play (2026-12-22); the moves' light level is taped, so
        // a drawn replay sends the server the same
        Mode::Record(first) => format!(
            "{} -rptape -rpnoload +r_norefresh 1",
            hlbot::args(first, secs)
        ),
        Mode::Check(n) => {
            format!("+load rpt-{n:03} -rptapeplay -rponly -rpfrom {n} {common} +r_norefresh 1")
        }
        Mode::Play(0) => format!("+map c0a0 -rptapeplay {common} +r_norefresh 1"),
        Mode::Play(n) => {
            format!("+load rpt-{n:03} -rptapeplay -rpfrom {n} {common} +r_norefresh 1")
        }
    }
}

/// The kept segments' numbers, in order.
#[must_use]
pub fn segments(root: &Path) -> Vec<u32> {
    let mut n: Vec<u32> = std::fs::read_dir(store(root).join("tapes"))
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    name.strip_suffix(".rpt")?.parse().ok()
                })
                .collect()
        })
        .unwrap_or_default();
    n.sort_unstable();
    n
}

/// Plays one run in `mode`; its "rp-tape:" and "rp-bot:" lines returned.
///
/// # Errors
/// No PC build, kit or game files; a check with nothing kept; the play
/// failed.
pub fn run(root: &Path, valve: &Path, mode: &Mode, secs: u32) -> Result<String, String> {
    use rp_legacysync::game;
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
    let kept = store(root);
    // a base of its own per run (a check per segment, so checks may run
    // side by side)
    let base = root.join("target").join("hl-tape").join(match mode {
        Mode::Record(_) => "game-record".to_string(),
        Mode::Check(n) => format!("game-check-{n:03}"),
        Mode::Play(_) => "game-play".to_string(),
    });
    let _ = std::fs::remove_dir_all(&base);
    hlbot::copy_dir(&xash.join("game"), &base)?;
    let bvalve = base.join("valve");
    std::fs::create_dir_all(&bvalve).map_err(|e| format!("{}: {e}", bvalve.display()))?;
    match mode {
        Mode::Record(_) => {
            let routes = hlbot::routes(root).0;
            std::fs::copy(&routes, bvalve.join("rpbot.txt"))
                .map_err(|e| format!("{}: {e}", routes.display()))?;
        }
        Mode::Check(_) | Mode::Play(_) => {
            if segments(root).is_empty() {
                return Err(format!(
                    "{}: no tapes yet (cargo xtask hl-tape record)",
                    kept.display()
                ));
            }
            hlbot::copy_dir(&kept.join("tapes"), &bvalve.join("tapes"))?;
            hlbot::copy_dir(&kept.join("save"), &bvalve.join("save"))?;
        }
    }
    let play = game::Play {
        dlls,
        mounts: vec![("/Ports".into(), ports), ("/rp-xash".into(), xash.clone())],
        base: ("/rp-xash/game".into(), base.clone()),
        // RP_TAPE_WORDS: engine words added by hand (`-rptapelog`: every
        // command a replay gives, with its frame)
        args: format!(
            "{} {}",
            args(mode, secs),
            std::env::var("RP_TAPE_WORDS").unwrap_or_default()
        )
        .trim_end()
        .to_string(),
        tape: None,
        keep: Some("rp-tape:|rp-bot:|Error|ERROR|Couldn't|can't|Can't".into()),
    };
    {
        let engine_log = base.join("engine.log");
        let named = std::env::var_os("RP_BOT_LOG").map(PathBuf::from);
        let (limit, progress) = (hlbot::stall_limit(), hlbot::progress_limit());
        std::thread::spawn(move || {
            hlbot::watch_live(&engine_log, named.as_deref(), limit, progress)
        });
    }
    let started = std::time::Instant::now();
    let played = game::play(&play, &mut |_, _| true)?;
    // a recording's tapes and entry saves kept (a fresh store: a run's
    // segments are numbered from its start)
    if let Mode::Record(_) = mode {
        let _ = std::fs::remove_dir_all(&kept);
        hlbot::copy_dir(&bvalve.join("tapes"), &kept.join("tapes"))?;
        let save = kept.join("save");
        std::fs::create_dir_all(&save).map_err(|e| format!("{}: {e}", save.display()))?;
        for e in std::fs::read_dir(bvalve.join("save"))
            .map_err(|e| e.to_string())?
            .flatten()
        {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("rpt-") {
                std::fs::copy(e.path(), save.join(&name)).map_err(|e| format!("{name}: {e}"))?;
            }
        }
    }
    let mut out = String::new();
    for l in &played.kept {
        let at = l
            .find("rp-tape:")
            .or_else(|| l.find("rp-bot:"))
            .unwrap_or(0);
        out.push_str(&l[at..]);
        out.push('\n');
    }
    let exact = out
        .lines()
        .filter(|l| l.starts_with("rp-tape:") && l.contains(") replayed exactly"))
        .count();
    let not = out
        .lines()
        .filter(|l| l.starts_with("rp-tape:") && l.contains(") did not replay exactly"))
        .count();
    let taped = out
        .lines()
        .filter(|l| l.starts_with("rp-tape:") && l.contains(") taped: "))
        .count();
    out.push_str(&format!(
        "hl-tape: {:.0} s of real time; {taped} segments taped, {exact} replayed exactly, {not} drifted\n",
        started.elapsed().as_secs_f64()
    ));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tape's own engine words, read by tape_rp.c only: a word another
    /// platform file reads too turns its run on as well (the first replay,
    /// 2026-12-22, used `-rpplay`, R425's hand-play start, which put the
    /// player at the fight's spot 3 s in and toggled god mode back off).
    const TAPE_WORDS: [&str; 5] = ["-rptape", "-rptapeplay", "-rponly", "-rpfrom", "-rptapelog"];

    #[test]
    fn the_tapes_words_are_read_by_the_tape_alone() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ports/xash/platform");
        let tape = std::fs::read_to_string(dir.join("tape_rp.c")).unwrap();
        for w in TAPE_WORDS {
            assert!(
                tape.contains(&format!("\"{w}\"")),
                "{w} not read by tape_rp.c"
            );
        }
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name == "tape_rp.c" || !name.ends_with(".c") {
                continue;
            }
            let text = std::fs::read_to_string(e.path()).unwrap();
            for w in TAPE_WORDS {
                assert!(
                    !text.contains(&format!("\"{w}\"")),
                    "{name} reads the tape's word {w}"
                );
            }
        }
        // and every mode's words hold only the tape's own, never R425's
        for m in [Mode::Check(1), Mode::Play(0), Mode::Play(2)] {
            assert!(!args(&m, 60).split_whitespace().any(|w| w == "-rpplay"));
        }
    }

    #[test]
    fn each_mode_starts_where_its_segment_was_taped_and_never_draws_a_replay() {
        let r = args(&Mode::Record("c1a0".into()), 600);
        assert!(
            r.starts_with("+map c1a0 -rpbot") && r.contains("-rptape") && r.contains("-rpnoload")
        );
        assert!(r.contains("+r_norefresh 1"));
        let c = args(&Mode::Check(7), 600);
        assert!(c.starts_with("+load rpt-007 -rptapeplay -rponly -rpfrom 7 "));
        assert!(c.contains("-rpnoload") && c.contains("+r_norefresh 1") && !c.contains("-rpbot"));
        assert!(args(&Mode::Play(0), 600).starts_with("+map c0a0 -rptapeplay "));
        assert!(args(&Mode::Play(12), 600).starts_with("+load rpt-012 -rptapeplay -rpfrom 12 "));
    }
}
