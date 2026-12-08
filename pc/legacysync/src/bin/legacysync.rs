//! LegacySync's commands, run by hand until its dock service runs them
//! itself (ADR-0028).
//!
//! `legacysync capture <recording.rpcap> [--out <video.avi>]
//! [--wallpaper <file>] [--fps <n>] [--quality <1-100>]`: the screen
//! recorder's recording (R554) made a Motion-JPEG video, beside it unless
//! told where.
//!
//! `legacysync receive [--from <drive>] [--to <folder>]` (the owner,
//! 2026-12-07: "so that i can manually receive screen recording"): the
//! X51v's card found among the PC's drives (it shows as one in drive mode,
//! ADR-0014, or in a card reader: the drive with `Recordings\*.rpcap`),
//! each recording not yet received copied to `Videos\RetroPane` (or
//! `--to`) with the game demos it names, every copy read back and
//! compared (a drive's copy can be lost: the 2026-11-25 runs), and its
//! video made beside it. A recording that went through a game: its demo
//! played into the video frame by frame when this PC has the RetroPane
//! checkout and emulator (`cargo xtask rec-video`), else the span holds
//! the screen before the game, and that is said.

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage:\n  legacysync receive [--from <drive>] [--to <folder>]\n  legacysync capture <recording.rpcap> [--out <video.avi>] [--wallpaper <file>] [--fps <n>] [--quality <1-100>]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        Some("capture") => capture(&args[1..]),
        Some("receive") => receive(&args[1..]),
        _ => Err(USAGE.into()),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("legacysync: {e}");
            ExitCode::FAILURE
        }
    }
}

fn capture(args: &[String]) -> Result<(), String> {
    let mut input = None;
    let mut out = None;
    let mut wall = None;
    let mut fps = 30;
    let mut quality = 92;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(val()?)),
            "--wallpaper" => wall = Some(PathBuf::from(val()?)),
            "--fps" => fps = val()?.parse().map_err(|_| "--fps: a number")?,
            "--quality" => quality = val()?.parse().map_err(|_| "--quality: 1-100")?,
            _ if input.is_none() => input = Some(PathBuf::from(a)),
            _ => return Err(format!("what is {a}? {USAGE}")),
        }
    }
    let input = input.ok_or(USAGE)?;
    let file = std::fs::read(&input).map_err(|e| format!("{}: {e}", input.display()))?;
    let wall = match wall {
        Some(p) => Some(std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?),
        None => None,
    };
    let out = out.unwrap_or_else(|| input.with_extension("avi"));
    let started = std::time::Instant::now();
    let pics = rp_legacysync::capture::new_pics();
    let video = rp_legacysync::capture::video(&file, wall.as_deref(), pics, fps, quality)?;
    std::fs::write(&out, &video).map_err(|e| format!("{}: {e}", out.display()))?;
    eprintln!(
        "legacysync: {} made from {} ({} KB) in {:.1} s: {} KB",
        out.display(),
        input.display(),
        file.len() / 1024,
        started.elapsed().as_secs_f32(),
        video.len() / 1024
    );
    Ok(())
}

/// The card's folder of recordings (`rp_today::rec`'s names).
const RECORDINGS: &str = "Recordings";
/// The game demos' folder on the card (the port's `-rpbase`, `valve`).
const DEMOS: &str = "rp-xash/game/valve";
/// What was received, one line a recording (`<size> <name>`), in the
/// folder they go to.
const RECEIVED: &str = "received.txt";

fn receive(args: &[String]) -> Result<(), String> {
    let mut from = None;
    let mut to = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--from" => from = Some(drive_root(val()?)),
            "--to" => to = Some(PathBuf::from(val()?)),
            _ => return Err(format!("what is {a}? {USAGE}")),
        }
    }
    let from = match from {
        Some(f) => f,
        None => find_card()?,
    };
    let to = match to {
        Some(t) => t,
        None => videos()?.join("RetroPane"),
    };
    std::fs::create_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
    eprintln!(
        "legacysync: the X51v's card is {}; recordings go to {}",
        from.display(),
        to.display()
    );
    let book = to.join(RECEIVED);
    let mut received = std::fs::read_to_string(&book).unwrap_or_default();
    let mut found: Vec<(String, u64)> = Vec::new();
    let dir = from.join(RECORDINGS);
    for e in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let name = e.file_name().to_string_lossy().into_owned();
        if name.to_ascii_lowercase().ends_with(".rpcap") {
            found.push((name, e.metadata().map_err(|e| e.to_string())?.len()));
        }
    }
    found.sort();
    let mut new = 0;
    for (name, size) in &found {
        let line = format!("{size} {name}");
        if received.lines().any(|l| l == line) {
            continue;
        }
        new += 1;
        eprintln!("legacysync: receiving {name} ({} KB)", size / 1024);
        let rpcap = to.join(name);
        let bytes = copy_checked(&dir.join(name), &rpcap)?;
        // The demos its games name, each part (`<name>-1.dem` and on).
        let games = rp_legacysync::capture::games(&bytes)?;
        let mut demos = 0;
        for (_, game) in &games {
            for part in 0.. {
                let file = if part == 0 {
                    format!("{game}.dem")
                } else {
                    format!("{game}-{part}.dem")
                };
                let src = from.join(DEMOS).join(&file);
                if !src.exists() {
                    break;
                }
                copy_checked(&src, &to.join(&file))?;
                demos += 1;
            }
        }
        let avi = rpcap.with_extension("avi");
        let started = std::time::Instant::now();
        let played = !games.is_empty() && demos > 0 && game_video(&rpcap, &avi);
        if !played {
            let pics = rp_legacysync::capture::new_pics();
            let video = rp_legacysync::capture::video(&bytes, None, pics, 30, 92)?;
            std::fs::write(&avi, &video).map_err(|e| format!("{}: {e}", avi.display()))?;
            if !games.is_empty() {
                eprintln!(
                    "legacysync: {} game span(s) in it ({demos} demo file(s) received): not played in, this PC has no RetroPane emulator; each holds the screen before the game",
                    games.len()
                );
            }
        }
        eprintln!(
            "legacysync: made {} in {:.1} s",
            avi.display(),
            started.elapsed().as_secs_f32()
        );
        received.push_str(&line);
        received.push('\n');
        std::fs::write(&book, &received).map_err(|e| format!("{}: {e}", book.display()))?;
    }
    eprintln!(
        "legacysync: {} recording(s) on the card, {new} new, received into {}",
        found.len(),
        to.display()
    );
    Ok(())
}

/// `X`, `X:` or `X:\` as the drive's root.
fn drive_root(d: &str) -> PathBuf {
    let d = d.trim_end_matches(['\\', '/']);
    if d.len() == 1 {
        PathBuf::from(format!("{d}:\\"))
    } else if d.len() == 2 && d.ends_with(':') {
        PathBuf::from(format!("{d}\\"))
    } else {
        PathBuf::from(d)
    }
}

/// The X51v's card: the one drive with recordings on it.
fn find_card() -> Result<PathBuf, String> {
    let mut cards = Vec::new();
    for l in b'D'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\", l as char));
        let dir = root.join(RECORDINGS);
        let has = std::fs::read_dir(&dir).is_ok_and(|mut r| {
            r.any(|e| {
                e.is_ok_and(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .ends_with(".rpcap")
                })
            })
        });
        if has {
            cards.push(root);
        }
    }
    match &cards[..] {
        [one] => Ok(one.clone()),
        [] => Err("no X51v card found: put the X51v in drive mode on its cable (or its card in a reader), then run this again; or name it: --from I:".into()),
        many => Err(format!(
            "more than one drive has recordings ({}): name the X51v's with --from",
            many.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// The PC's Videos folder.
fn videos() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or("no home folder (USERPROFILE): name the folder with --to")?;
    Ok(PathBuf::from(home).join("Videos"))
}

/// `src` copied to `dst`, read back and compared byte for byte; its bytes.
fn copy_checked(src: &std::path::Path, dst: &std::path::Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(src).map_err(|e| format!("{}: {e}", src.display()))?;
    std::fs::write(dst, &bytes).map_err(|e| format!("{}: {e}", dst.display()))?;
    let back = std::fs::read(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    if back != bytes {
        return Err(format!(
            "{} copied to {} but the copy differs: nothing kept from it",
            src.display(),
            dst.display()
        ));
    }
    Ok(bytes)
}

/// The video with its games played in, by the RetroPane checkout's
/// emulator (`cargo xtask rec-video`), when this PC has one
/// (`RETROPANE_ROOT`, or the checkout this program was built in): true if
/// it made `avi`.
fn game_video(rpcap: &std::path::Path, avi: &std::path::Path) -> bool {
    let root = std::env::var_os("RETROPANE_ROOT")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe().ok()?.ancestors().find_map(|a| {
                a.join("xtask")
                    .join("Cargo.toml")
                    .exists()
                    .then(|| a.to_path_buf())
            })
        });
    let Some(root) = root else {
        return false;
    };
    eprintln!(
        "legacysync: its game played in by the emulator, frame by frame (about a second a frame: a minute of play is about half an hour)"
    );
    let ok = std::process::Command::new("cargo")
        .current_dir(&root)
        .args(["xtask", "rec-video"])
        .arg(rpcap)
        .arg("--out")
        .arg(avi)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!(
            "legacysync: the game couldn't be played in (its lines above say why): the video is made without it"
        );
    }
    ok && avi.exists()
}
