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

/// What every run that must repeat is given (taping, a check, a replay,
/// the X51v's): R435's load rule off (it reads the clock), and the
/// monsters' route-search windows counted in trial steps, 60 a frame,
/// not microseconds (`-rpsearchwork`, schedule.cpp: K13's check found a
/// grunt choosing otherwise on a busier moment of the PC).
pub const REPEAT: &str = "-rpnoload -rpsearchwork 60";

/// Where the tapes and their entry saves are kept between runs.
#[must_use]
pub fn store(root: &Path) -> PathBuf {
    home(root).join("store")
}

/// The runs' home: `target/hl-tape`, or `target/<RP_TAPE_HOME>` so a run
/// (a segment retaped alone with `-rptapetrace`, to find a drift) can go
/// on beside a whole recording without wiping its folder or its store
fn home(root: &Path) -> PathBuf {
    let name = std::env::var("RP_TAPE_HOME")
        .ok()
        .filter(|n| !n.is_empty() && !n.contains(['/', '\\', '.']))
        .unwrap_or_else(|| "hl-tape".into());
    root.join("target").join(name)
}

/// The engine's words for a mode (`secs`: the run's limit in seconds of
/// play). Never drawn here (`r_norefresh`): the moves are the tape's or
/// the bot's, the pictures nobody's; the X51v's replay draws.
#[must_use]
pub fn args(mode: &Mode, secs: u32) -> String {
    let common = format!(
        "-rpend {secs} -rpnoholdend {REPEAT} -rpbase /rp-xash/game -rodir /Ports -console -log \
         +cl_nopred 0 +cl_lw 1 +rp_defaults 5 +rp_emit 2"
    );
    match mode {
        // recorded undrawn too: the bot reads no pictures, and each frame
        // drawn through the PC's 2700G model cost the run 4 s of real time
        // for 1 of play (2026-12-22); the moves' light level is taped, so
        // a drawn replay sends the server the same
        // `from:N`: a stopped recording picked up at segment N, from the
        // entry save it made there (the finished tapes before it kept)
        Mode::Record(first) => match resume_at(first) {
            Some(n) => format!(
                "{} -rptape{} -rpfrom {n} {REPEAT} +r_norefresh 1",
                hlbot::args("c0a0", secs).replacen("+map c0a0", &format!("+load rpt-{n:03}"), 1),
                if only(first) { " -rponly" } else { "" }
            ),
            None => format!(
                "{} -rptape {REPEAT} +r_norefresh 1",
                hlbot::args(first, secs)
            ),
        },
        Mode::Check(n) => {
            format!("+load rpt-{n:03} -rptapeplay -rponly -rpfrom {n} {common} +r_norefresh 1")
        }
        Mode::Play(0) => format!("+map c0a0 -rptapeplay {common} +r_norefresh 1"),
        Mode::Play(n) => {
            format!("+load rpt-{n:03} -rptapeplay -rpfrom {n} {common} +r_norefresh 1")
        }
    }
}

/// A run's (taped, replayed exactly, not) counts from its lines: "not"
/// is a replay that drifted, ran out or could not run.
#[must_use]
pub fn counts(lines: &str) -> (usize, usize, usize) {
    let tape = |what: &str| {
        lines
            .lines()
            .filter(|l| l.starts_with("rp-tape:") && l.contains(what))
            .count()
    };
    (
        tape(") taped: "),
        tape(") replayed exactly"),
        tape(") did not replay exactly") + tape(" check failed: "),
    )
}

/// `from:N`'s segment, or None for a map name.
#[must_use]
pub fn resume_at(first: &str) -> Option<u32> {
    first
        .strip_prefix("from:")
        .or_else(|| first.strip_prefix("only:"))?
        .parse()
        .ok()
}

/// `only:N`: segment N retaped alone, from its entry save as its check
/// loads it (the save not made again), and the run ends at its map's end
fn only(first: &str) -> bool {
    first.starts_with("only:")
}

/// The segments a run's lines say were taped to their end (a tape cut off
/// by the run's limit has no end record, so it is neither checked nor
/// played: a later `from:N` retapes it).
#[must_use]
pub fn finished(lines: &str) -> Vec<u32> {
    lines
        .lines()
        .filter(|l| l.starts_with("rp-tape: segment ") && l.contains(") taped: "))
        .filter_map(|l| {
            l["rp-tape: segment ".len()..]
                .split(' ')
                .next()?
                .parse()
                .ok()
        })
        .collect()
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
    let kept = store(root);
    // a base of its own per run (a check per segment, so checks may run
    // side by side)
    let base = home(root).join(match mode {
        Mode::Record(_) => "game-record".to_string(),
        Mode::Check(n) => format!("game-check-{n:03}"),
        Mode::Play(_) => "game-play".to_string(),
    });
    let _ = std::fs::remove_dir_all(&base);
    hlbot::copy_dir(&xash.join("game"), &base)?;
    let bvalve = base.join("valve");
    std::fs::create_dir_all(&bvalve).map_err(|e| format!("{}: {e}", bvalve.display()))?;
    match mode {
        Mode::Record(first) => {
            let routes = hlbot::routes(root).0;
            std::fs::copy(&routes, bvalve.join("rpbot.txt"))
                .map_err(|e| format!("{}: {e}", routes.display()))?;
            if let Some(n) = resume_at(first) {
                let entry = kept.join("save").join(format!("rpt-{n:03}.sav"));
                if !entry.is_file() {
                    return Err(format!(
                        "{}: no entry save to pick up from",
                        entry.display()
                    ));
                }
                // its own entry save only: the later ones are this run's
                let to = bvalve.join("save");
                std::fs::create_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
                std::fs::copy(&entry, to.join(format!("rpt-{n:03}.sav")))
                    .map_err(|e| format!("{}: {e}", entry.display()))?;
            }
        }
        Mode::Check(_) | Mode::Play(_) => {
            // the bot's routes too: a replay given `-rpbot` (the X51v's)
            // hands a drifted map to the bot
            let routes = hlbot::routes(root).0;
            std::fs::copy(&routes, bvalve.join("rpbot.txt"))
                .map_err(|e| format!("{}: {e}", routes.display()))?;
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
    let over = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let engine_log = base.join("engine.log");
        let named = std::env::var_os("RP_BOT_LOG").map(PathBuf::from);
        let (limit, progress) = (hlbot::stall_limit(), hlbot::progress_limit());
        let over = over.clone();
        let (root, bvalve, first) = (
            root.to_path_buf(),
            bvalve.clone(),
            match mode {
                Mode::Record(first) => Some(first.clone()),
                _ => None,
            },
        );
        std::thread::spawn(move || {
            let last = || {
                if let Some(first) = &first {
                    let text = std::fs::read_to_string(&engine_log).unwrap_or_default();
                    match keep(&root, first, &bvalve, &text) {
                        Ok(()) => eprintln!(
                            "    hl-tape: its finished tapes and entry saves kept in {}",
                            store(&root).display()
                        ),
                        Err(e) => eprintln!("    hl-tape: the store not kept: {e}"),
                    }
                }
            };
            hlbot::watch_live(
                &engine_log,
                named.as_deref(),
                limit,
                progress,
                Some(&over),
                Some(&last),
            );
        });
    }
    let started = std::time::Instant::now();
    let played = game::play(&play, &mut |_, _| true);
    over.store(true, std::sync::atomic::Ordering::Relaxed);
    let played = played?;
    let mut out = String::new();
    for l in &played.kept {
        let at = l
            .find("rp-tape:")
            .or_else(|| l.find("rp-bot:"))
            .unwrap_or(0);
        out.push_str(&l[at..]);
        out.push('\n');
    }
    if let Mode::Record(first) = mode {
        keep(root, first, &bvalve, &out)?;
    }
    let (taped, exact, not) = counts(&out);
    out.push_str(&format!(
        "hl-tape: {:.0} s of real time; {taped} segments taped, {exact} replayed exactly, {not} drifted\n",
        started.elapsed().as_secs_f64()
    ));
    Ok(out)
}

/// A recording's finished tapes (those `lines` say were taped) and every
/// entry save it made, kept in the store: a fresh store when it started at
/// a map (`first`; its segments are numbered from there); `from:N` keeps
/// the segments before N and replaces the rest. Also run by the watcher
/// before it ends a stuck run, so `from:N` finds them.
fn keep(root: &Path, first: &str, bvalve: &Path, lines: &str) -> Result<(), String> {
    let kept = store(root);
    let from = resume_at(first);
    let (tapes, save) = (kept.join("tapes"), kept.join("save"));
    if from.is_none() {
        let _ = std::fs::remove_dir_all(&kept);
    }
    for d in [&tapes, &save] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    for n in segments(root) {
        if from.is_some_and(|f| n >= f) {
            let _ = std::fs::remove_file(tapes.join(format!("{n:03}.rpt")));
        }
    }
    for n in finished(lines) {
        let name = format!("{n:03}.rpt");
        std::fs::copy(bvalve.join("tapes").join(&name), tapes.join(&name))
            .map_err(|e| format!("{name}: {e}"))?;
    }
    // the saves all kept, the unfinished segment's too: from:N starts
    // there; from:N's own from N on replace the store's (an older
    // recording's, numbered another way, never left behind)
    if let Some(f) = from {
        for e in std::fs::read_dir(&save)
            .map_err(|e| e.to_string())?
            .flatten()
        {
            if save_number(&e.file_name().to_string_lossy()).is_some_and(|n| n >= f) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    for e in std::fs::read_dir(bvalve.join("save"))
        .map_err(|e| e.to_string())?
        .flatten()
    {
        let name = e.file_name().to_string_lossy().into_owned();
        if save_number(&name).is_some_and(|n| from.is_none_or(|f| n >= f)) {
            std::fs::copy(e.path(), save.join(&name)).map_err(|e| format!("{name}: {e}"))?;
        }
    }
    Ok(())
}

/// The segment of an entry save's file name (`rpt-NNN.sav`).
fn save_number(name: &str) -> Option<u32> {
    name.strip_prefix("rpt-")?
        .strip_suffix(".sav")?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only `rpt-NNN.sav` names are a segment's entry save.
    #[test]
    fn save_numbers() {
        assert_eq!(save_number("rpt-019.sav"), Some(19));
        assert_eq!(save_number("rpt-019.bmp"), None);
        assert_eq!(save_number("autosave.sav"), None);
        assert_eq!(save_number("c1a2.HL1"), None);
    }

    /// The tape's own engine words, read by tape_rp.c only: a word another
    /// platform file reads too turns its run on as well (the first replay,
    /// 2026-12-22, used `-rpplay`, R425's hand-play start, which put the
    /// player at the fight's spot 3 s in and toggled god mode back off).
    const TAPE_WORDS: [&str; 6] = [
        "-rptape",
        "-rptapeplay",
        "-rponly",
        "-rpfrom",
        "-rptapelog",
        "-rptapedrift",
    ];

    #[test]
    fn only_tapes_taped_to_their_end_are_kept_and_a_recording_picks_up_where_it_stopped() {
        let lines = "rp-tape: segment 0 (c2a2e) taped: 8662 frames, on to c2a2f\n\
                     rp-bot: on c2a2f 2 s in\n\
                     rp-tape: segment 1 (c2a2f) taping\n\
                     rp-tape: segment 1 (c2a2f) taped: 418 frames, on to c2a2g\n\
                     rp-tape: segment 4 (c2a3a) taping\n";
        assert_eq!(finished(lines), vec![0, 1]);
        assert_eq!(resume_at("from:4"), Some(4));
        assert_eq!(resume_at("c0a0"), None);
        let a = args(&Mode::Record("from:4".into()), 600);
        assert!(a.starts_with("+load rpt-004 -rpbot "), "{a}");
        assert!(a.contains(" -rptape -rpfrom 4 "));
        assert!(!a.contains("+map"));
    }

    #[test]
    fn a_check_that_could_not_run_counts_as_not_replayed() {
        let lines = "rp-tape: segment 0 (c0a0) replayed exactly: 10 frames\n\
                     rp-tape: segment 1 (c0a0a) did not replay exactly: its tape ran out\n\
                     rp-tape: segment 2 check failed: no PC build\n\
                     rp-tape: segment 3 (c1a0) taped: 5 frames, on to c1a0d\n\
                     rp-bot: a line that says replayed exactly\n";
        assert_eq!(counts(lines), (1, 1, 2));
    }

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
