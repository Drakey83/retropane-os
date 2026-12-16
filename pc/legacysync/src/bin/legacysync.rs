//! LegacySync's commands, run by hand until its dock service runs them
//! itself (ADR-0028).
//!
//! `legacysync capture <recording.rpcap> [--out <video.avi or .mp4>]
//! [--wallpaper <file>] [--fps <n>] [--quality <1-100>]`: the screen
//! recorder's recording (R554) made a video beside it unless told where:
//! H.264 MP4 by default (R557: a quarter of the Motion-JPEG `.avi`'s
//! size), the `.avi` when `--out` names one.
//!
//! `legacysync receive [--from <drive>] [--to <folder>]` (the owner,
//! 2026-12-07: "so that i can manually receive screen recording"): the
//! X51v's card found among the PC's drives (it shows as one in drive mode,
//! ADR-0014, or in a card reader: the drive with `Recordings\*.rpcap`),
//! each recording not yet received copied to `Videos\RetroPane` (or
//! `--to`) with the game demos it names, every copy read back and
//! compared (a drive's copy can be lost: the 2026-11-25 runs), and its
//! video made beside it as MP4 (the `.avi` if Windows' encoder can't). A recording that went through a game: its demo
//! played into the video frame by frame when this PC has the RetroPane
//! checkout and emulator (`cargo xtask rec-video`), else the span holds
//! the screen before the game, and that is said.

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage:\n  legacysync receive [--from <drive>] [--to <folder>]\n  legacysync watch [--to <folder>]\n  legacysync install\n  legacysync spotify [--address <https://your PC's Tailscale name>] [--port <n>] [--kbps <96|128|160|192>] [--program <file.exe>]\n  legacysync spotify-login <your Spotify app's client id>\n  legacysync capture <recording.rpcap> [--out <video.avi or .mp4>] [--wallpaper <file>] [--fps <n>] [--quality <1-100>] [--card <folder>]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        Some("capture") => capture(&args[1..]),
        Some("receive") => receive(&args[1..]),
        Some("watch") => watch(&args[1..]),
        Some("install") => install(),
        #[cfg(windows)]
        Some("spotify") => spotify(&args[1..]),
        #[cfg(windows)]
        Some("spotify-login") => spotify_login(&args[1..]),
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

/// LegacySync's own folder, made if it isn't there.
#[cfg(windows)]
fn own_folder() -> Result<PathBuf, String> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("no LOCALAPPDATA")?)
        .join("LegacySync");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// `legacysync spotify-login <client id>` (K12c): the owner signs in to
/// Spotify in this PC's browser, once in six months; the sign-in is kept
/// here, sealed to his Windows account.
#[cfg(windows)]
fn spotify_login(args: &[String]) -> Result<(), String> {
    use rp_legacysync::spotify::auth;
    let [client] = args else {
        return Err(USAGE.into());
    };
    if client.len() != 32 || !client.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(
            "a client id is 32 letters and digits (your app's page on developer.spotify.com)"
                .into(),
        );
    }
    println!(
        "legacysync: your Spotify app's redirect must be {}",
        auth::redirect()
    );
    auth::sign_in(&own_folder()?, client, |url| {
        println!("legacysync: sign in in the browser; if none opened, go to\n{url}");
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    })?;
    println!("legacysync: signed in");
    Ok(())
}

/// `legacysync spotify` (hub step H3, R786): Soloist's sound served to
/// the X51v's Music app as a station. The key (made once, kept beside
/// LegacySync's other files, never on the X51v but in its station's URL)
/// and the station's address are printed; one X51v is served at a time,
/// each listen capturing Soloist afresh (found by name when it starts).
#[cfg(windows)]
fn spotify(args: &[String]) -> Result<(), String> {
    use rp_legacysync::spotify::{auth::Account, player, service::Service};
    use rp_legacysync::stream::{loopback::Loopback, near, process, serve};
    let (mut port, mut kbps, mut program) = (8443u16, 160u32, "Soloist.exe".to_string());
    let mut address = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or(format!("{a}: a value"));
        match a.as_str() {
            "--address" => address = Some(val()?.clone()),
            "--port" => port = val()?.parse().map_err(|_| "--port: a number")?,
            "--kbps" => kbps = val()?.parse().map_err(|_| "--kbps: 96, 128, 160 or 192")?,
            "--program" => program = val()?.clone(),
            other => return Err(format!("{other}: not an option\n{USAGE}")),
        }
    }
    let dir = own_folder()?;
    let kf = dir.join("spotify-key.txt");
    let key = match std::fs::read_to_string(&kf) {
        Ok(k) if k.trim().len() == 32 => k.trim().to_string(),
        _ => {
            let k = serve::new_key()?;
            std::fs::write(&kf, &k).map_err(|e| format!("{}: {e}", kf.display()))?;
            k
        }
    };
    let listener =
        std::net::TcpListener::bind(("0.0.0.0", port)).map_err(|e| format!("port {port}: {e}"))?;
    println!("legacysync: serving {program}'s sound at {kbps} kbit/s");
    // Given once, kept: the dock's relay hands it to the X51v, so nobody
    // types 32 letters of key with a stylus.
    let kept = dir.join(serve::FOR_X51V);
    let away = address.is_some()
        || std::fs::read_to_string(&kept).is_ok_and(|s| s.starts_with("https://"));
    // (with no Tailscale it is the home network's alone)
    let home = (!away).then(|| serve::HOME.to_string());
    if let Some(a) = address.or(home) {
        std::fs::write(&kept, serve::for_x51v(&a, &key)?)
            .map_err(|e| format!("{}: {e}", kept.display()))?;
    }
    println!(
        "legacysync: {}",
        match away {
            true => "the X51v finds this PC at home, and through Tailscale away",
            false => "the X51v finds this PC at home (away too with --address)",
        }
    );
    // The X51v calls, this PC answers (one other program in the way leaves
    // Tailscale's way alone).
    match std::net::UdpSocket::bind(("0.0.0.0", rp_hublink::near::PORT)) {
        Ok(s) => {
            let key = key.clone();
            std::thread::spawn(move || near::answer_calls(&s, &key, port));
        }
        Err(e) => println!("legacysync: the X51v can't find this PC at home: {e}"),
    }
    let soloist = player::soloist_folder().ok_or("no LOCALAPPDATA")?;
    let hub = Service::new(dir.clone(), soloist);
    match Account::open(&dir) {
        Ok(a) => println!(
            "legacysync: the library's sign-in lasts {} more days",
            a.days_left()
        ),
        Err(e) => println!("legacysync: the sound only, no library ({e})"),
    }
    std::thread::scope(|all| {
        all.spawn(|| hub.run(|| true));
        serve::serve(&listener, &key, (48_000, 2, kbps), &hub, || {
            let pid = process::find(&program).ok_or(format!("{program} isn't running"))?;
            Loopback::start(pid, 48_000, 2)
        })
    })
}

fn capture(args: &[String]) -> Result<(), String> {
    let mut input = None;
    let mut out = None;
    let mut wall = None;
    let mut fps = 30;
    let mut quality = 92;
    let mut card = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(val()?)),
            "--wallpaper" => wall = Some(PathBuf::from(val()?)),
            "--fps" => fps = val()?.parse().map_err(|_| "--fps: a number")?,
            "--quality" => quality = val()?.parse().map_err(|_| "--quality: 1-100")?,
            "--card" => card = Some(PathBuf::from(val()?)),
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
    let out = out.unwrap_or_else(|| input.with_extension("mp4"));
    let started = std::time::Instant::now();
    if let Some(card) = card {
        // its games played in from the card's own files (`receive` does
        // this with the card it reads)
        game_video_pc(&input, &out, &card)?;
        eprintln!(
            "legacysync: {} made with its games played in, in {:.1} s",
            out.display(),
            started.elapsed().as_secs_f32()
        );
        return Ok(());
    }
    let pics = rp_legacysync::capture::new_pics();
    let format = rp_legacysync::capture::Format::for_path(&out, quality);
    let video =
        rp_legacysync::capture::video_as(&file, wall.as_deref(), pics, fps, format, &mut |_| None)?;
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
            // R624: the game's inputs' tape, beside the runner
            // (`rp-xash/<name>.rpin`)
            let tape = format!("{game}.rpin");
            let src = from.join("rp-xash").join(&tape);
            if src.exists() {
                copy_checked(&src, &to.join(&tape))?;
            }
        }
        // MP4 (R557: the owner's 4-minute recording 12.0 MB, against the
        // .avi's 50.2 MB); the .avi if Windows' encoder can't make it.
        let mut avi = rpcap.with_extension("mp4");
        let started = std::time::Instant::now();
        let played = !games.is_empty() && demos > 0 && game_video(&rpcap, &avi, &from);
        if !played {
            let pics = rp_legacysync::capture::new_pics();
            let format = rp_legacysync::capture::Format::for_path(&avi, 92);
            let video =
                match rp_legacysync::capture::video_as(&bytes, None, pics, 30, format, &mut |_| {
                    None
                }) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("legacysync: the MP4 couldn't be made ({e}): an .avi instead");
                        avi = rpcap.with_extension("avi");
                        rp_legacysync::capture::video(
                            &bytes,
                            None,
                            rp_legacysync::capture::new_pics(),
                            30,
                            92,
                        )?
                    }
                };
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

/// How often the drives are looked at for the X51v's card (s).
const WATCH_EVERY: u64 = 5;
/// While the card stays (docked in drive mode), how often it is looked at
/// again for recordings it didn't have (s).
const WATCH_AGAIN: u64 = 600;

/// R735 (the owner, 2026-12-11: "building out LegacySync so I don't need
/// to rely on you for the screen capture videos"): the X51v's card
/// watched for; each time it comes (the X51v in drive mode on its cable,
/// or its card in a reader), its new recordings received and made videos
/// (`receive`), the folder opened on the newest when there were new ones.
/// Runs until stopped; `legacysync-watch` runs it with no window at
/// sign-in (`legacysync install`).
fn watch(args: &[String]) -> Result<(), String> {
    let mut to = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--to" => to = Some(it.next().ok_or("--to needs a value")?.clone()),
            _ => return Err(format!("what is {a}? {USAGE}")),
        }
    }
    let to = match to {
        Some(t) => PathBuf::from(t),
        None => videos()?.join("RetroPane"),
    };
    eprintln!(
        "legacysync: watching for the X51v's card every {WATCH_EVERY} s; videos go to {}",
        to.display()
    );
    let mut done_at: Option<std::time::Instant> = None;
    loop {
        match find_card() {
            Ok(card) => {
                let due = done_at.is_none_or(|t| t.elapsed().as_secs() >= WATCH_AGAIN);
                if due {
                    let book = to.join(RECEIVED);
                    let before = std::fs::read_to_string(&book)
                        .unwrap_or_default()
                        .lines()
                        .count();
                    let args = [
                        "--from".to_owned(),
                        card.display().to_string(),
                        "--to".to_owned(),
                        to.display().to_string(),
                    ];
                    if let Err(e) = receive(&args) {
                        eprintln!("legacysync: {e}");
                    }
                    let after = std::fs::read_to_string(&book)
                        .unwrap_or_default()
                        .lines()
                        .count();
                    if after > before {
                        newest_shown(&to);
                    }
                    done_at = Some(std::time::Instant::now());
                }
            }
            // gone (or not yet come): the next time it comes is new
            Err(_) => done_at = None,
        }
        std::thread::sleep(std::time::Duration::from_secs(WATCH_EVERY));
    }
}

/// The folder opened in Explorer with the newest video picked.
fn newest_shown(to: &std::path::Path) {
    let newest = std::fs::read_dir(to).ok().and_then(|r| {
        r.flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                n.ends_with(".mp4") || n.ends_with(".avi")
            })
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
            .map(|e| e.path())
    });
    if let Some(v) = newest {
        let _ = std::process::Command::new("explorer.exe")
            .arg(format!("/select,{}", v.display()))
            .spawn();
    }
}

/// Where `install` puts LegacySync: the user's own programs folder.
fn install_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("no LOCALAPPDATA")?;
    Ok(PathBuf::from(base)
        .join("Programs")
        .join("RetroPane LegacySync"))
}

/// R735: LegacySync installed for the owner, needing no checkout: this
/// program, its windowless watcher and the game's PC DLLs (R620: a
/// recording's game played in on this PC) copied to the user's programs
/// folder, and the watcher started at every sign-in (the user's Run key)
/// and now.
fn install() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let here = exe.parent().ok_or("no folder for this program")?;
    let dir = install_dir()?;
    std::fs::create_dir_all(dir.join("game")).map_err(|e| format!("{}: {e}", dir.display()))?;
    for name in ["legacysync.exe", "legacysync-watch.exe"] {
        let src = here.join(name);
        copy_checked(&src, &dir.join(name))?;
    }
    let dlls = rp_legacysync::game::dll_dir(&exe)
        .ok_or("no game DLLs to install (cargo xtask xash-pc)")?;
    let mut n = 0;
    for e in std::fs::read_dir(&dlls).map_err(|e| format!("{}: {e}", dlls.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        if e.file_type().is_ok_and(|t| t.is_file()) {
            copy_checked(&e.path(), &dir.join("game").join(e.file_name()))?;
            n += 1;
        }
    }
    let watcher = dir.join("legacysync-watch.exe");
    let ok = std::process::Command::new("reg.exe")
        .args([
            "add",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "RetroPane LegacySync",
            "/t",
            "REG_SZ",
            "/d",
        ])
        .arg(format!("\"{}\"", watcher.display()))
        .arg("/f")
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return Err("the watcher couldn't be added to sign-in (reg add failed)".into());
    }
    let _ = std::process::Command::new(&watcher).spawn();
    eprintln!(
        "legacysync: installed in {} ({n} game files), the watcher started and set to start at sign-in",
        dir.display()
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
/// A recording's video with its games played in (R620): on this PC, by
/// the game's own code built for it (`cargo xtask xash-pc`'s DLLs beside
/// LegacySync, or this checkout's), its files read from the card;
/// without them, by the emulator (a checkout's `cargo xtask rec-video`).
fn game_video(rpcap: &std::path::Path, avi: &std::path::Path, card: &std::path::Path) -> bool {
    match game_video_pc(rpcap, avi, card) {
        Ok(()) => return true,
        Err(e) => eprintln!("legacysync: the game's PC build couldn't play it in: {e}"),
    }
    game_video_emu(rpcap, avi)
}

/// The game's PC build plays each game span's demo, its frames kept
/// packed until the video takes them.
fn game_video_pc(
    rpcap: &std::path::Path,
    avi: &std::path::Path,
    card: &std::path::Path,
) -> Result<(), String> {
    use rp_legacysync::game;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dlls = game::dll_dir(&exe).ok_or("no game DLLs (cargo xtask xash-pc)")?;
    let xash = card.join("rp-xash");
    let args = std::fs::read_to_string(xash.join("args.txt"))
        .map_err(|e| format!("{}: {e}", xash.join("args.txt").display()))?;
    // the game's own files: the card's, else this checkout's copy
    let ports = [card.join("Ports")]
        .into_iter()
        .chain(exe.ancestors().map(|a| a.join("local").join("hl")))
        .find(|p| p.join("valve").is_dir())
        .ok_or("the game's files aren't on the card")?;
    let file = std::fs::read(rpcap).map_err(|e| format!("{}: {e}", rpcap.display()))?;
    let dems = rpcap.parent().unwrap_or(std::path::Path::new("."));
    let scratch = std::env::temp_dir().join("legacysync-game");
    let mut spans: Vec<(String, Vec<Vec<u8>>, Option<game::Sound>)> = Vec::new();
    for (_, name) in rp_legacysync::capture::games(&file)? {
        let _ = std::fs::remove_dir_all(&scratch);
        copy_tree(&xash.join("game"), &scratch)?;
        let valve = scratch.join("valve");
        std::fs::create_dir_all(&valve).map_err(|e| format!("{}: {e}", valve.display()))?;
        for part in 0.. {
            let f = if part == 0 {
                format!("{name}.dem")
            } else {
                format!("{name}-{part}.dem")
            };
            if std::fs::copy(dems.join(&f), valve.join(&f)).is_err() {
                break;
            }
        }
        let started = std::time::Instant::now();
        let mut frames = Vec::new();
        // R624: the device's tape of the play's inputs when there is one
        // (received beside the recording, or still on the card): the game
        // run from it at the device's own pace, with the words it ran with;
        // else its demo frame by frame. LEGACYSYNC_NOTAPE: the demo anyway.
        let tape = if std::env::var_os("LEGACYSYNC_NOTAPE").is_some() {
            None
        } else {
            [
                dems.join(format!("{name}.rpin")),
                xash.join(format!("{name}.rpin")),
            ]
            .into_iter()
            .find_map(|p| std::fs::read(p).ok())
        };
        let tape_args = tape.as_deref().and_then(|t| {
            let mut r = rp_port::tape::Replay::new(t)?;
            let words: Vec<String> = r
                .args()?
                .skip(1)
                .map(|w| String::from_utf8_lossy(w).into_owned())
                .collect();
            Some(words.join(" "))
        });
        if tape.is_some() {
            eprintln!(
                "legacysync: {name}: played from its tape of the X51v's inputs (R624), the words it ran with: {}",
                tape_args.as_deref().unwrap_or("?")
            );
        }
        let play = game::Play {
            dlls: dlls.clone(),
            mounts: vec![
                ("/Ports".into(), ports.clone()),
                ("/rp-xash".into(), xash.clone()),
            ],
            base: ("/rp-xash/game".into(), scratch.clone()),
            // more words for a look inside (`-dev 2`), by hand
            args: format!(
                "{} {}",
                tape_args.clone().unwrap_or_else(|| demo_args(&args, &name)),
                std::env::var("LEGACYSYNC_GAME_ARGS").unwrap_or_default()
            ),
            tape,
            keep: None,
        };
        // With LEGACYSYNC_COMPARE (a folder of the emulator's kept frames,
        // `00001.f` and on): each frame checked against the emulator's, the
        // pixels that differ counted (R620's proof the PC draws the same).
        let compare = std::env::var_os("LEGACYSYNC_COMPARE").map(PathBuf::from);
        let (mut same, mut differ, mut pixels) = (0u32, 0u32, 0u64);
        // With LEGACYSYNC_HASHES (a file): each frame's number and a hash
        // of its pixels, a line each, so two plays can be diffed.
        let mut hashes = std::env::var_os("LEGACYSYNC_HASHES").map(|_| String::new());
        let played = game::play(&play, &mut |n, rgb| {
            let packed = game::pack_frame(rgb);
            if let Some(h) = hashes.as_mut() {
                use std::hash::{Hash, Hasher};
                let mut s = std::collections::hash_map::DefaultHasher::new();
                rgb.hash(&mut s);
                h.push_str(&format!("{n} {:016x}\n", s.finish()));
            }
            if let Some(dir) = &compare {
                let f = dir.join(format!("{n:05}.f"));
                if let Some(theirs) = std::fs::read(&f)
                    .ok()
                    .and_then(|b| game::unpack_frame(&b).ok())
                {
                    let ours = game::unpack_frame(&packed).unwrap_or_default();
                    let d = ours
                        .chunks(3)
                        .zip(theirs.chunks(3))
                        .filter(|(a, b)| a != b)
                        .count();
                    if let Some(out) = std::env::var_os("LEGACYSYNC_DUMP").map(PathBuf::from)
                        && std::env::var("LEGACYSYNC_DUMP_FRAMES")
                            .ok()
                            .is_some_and(|l| l.split(',').any(|x| x.parse() == Ok(n)))
                    {
                        let _ = std::fs::create_dir_all(&out);
                        let _ = std::fs::write(out.join(format!("{n:05}-pc.rgb")), &ours);
                        let _ = std::fs::write(out.join(format!("{n:05}-emu.rgb")), &theirs);
                    }
                    if d == 0 {
                        same += 1;
                    } else {
                        differ += 1;
                        pixels += d as u64;
                        if differ <= 5 || std::env::var_os("LEGACYSYNC_TRACE").is_some() {
                            eprintln!(
                                "legacysync: frame {n}: {d} pixels differ from the emulator's"
                            );
                        }
                    }
                }
            }
            frames.push(packed);
            true
        })?;
        if let (Some(h), Some(to)) = (hashes, std::env::var_os("LEGACYSYNC_HASHES")) {
            std::fs::write(&to, h).map_err(|e| format!("{}: {e}", PathBuf::from(&to).display()))?;
        }
        if compare.is_some() {
            eprintln!(
                "legacysync: against the emulator's frames: {same} the same, {differ} differ ({pixels} pixels in all)"
            );
        }
        eprintln!(
            "legacysync: {name}: {} frames played on this PC in {:.1} s",
            played.frames,
            started.elapsed().as_secs_f32()
        );
        if let Some(left) = &played.left {
            eprintln!("legacysync: {name}: the replay left its tape: {left}");
        }
        spans.push((name, frames, played.sound));
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let pics = rp_legacysync::capture::new_pics();
    let mut sounds: Vec<Option<game::Sound>> = spans.iter_mut().map(|s| s.2.take()).collect();
    let spans = &spans;
    let format = rp_legacysync::capture::Format::for_path(avi, 92);
    let video = rp_legacysync::capture::video_as(&file, None, pics, 30, format, &mut |name| {
        let k = spans.iter().position(|s| s.0 == name)?;
        let sound = sounds[k].take();
        let frames = &spans[k].1;
        Some(rp_legacysync::capture::GameSpan {
            frames: frames.len(),
            frame: Box::new(move |k| game::unpack_frame(&frames[k])),
            sound,
        })
    })?;
    std::fs::write(avi, &video).map_err(|e| format!("{}: {e}", avi.display()))
}

/// The card's command line for playing a demo into frames: its own words
/// but the ones a play's own run sets (the chain to the OS, the quiet
/// console, an earlier demo).
fn demo_args(card: &str, name: &str) -> String {
    let mut out = vec!["-rpnochain", "-rpquiet", "-rpdemoshots", name];
    let mut it = card.split_whitespace();
    while let Some(w) = it.next() {
        match w {
            "-rpnochain" | "-rpquiet" => {}
            "-rpdemoshots" | "-rpdemofrom" | "-rpdemoto" => {
                let _ = it.next();
            }
            _ => out.push(w),
        }
    }
    out.join(" ")
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let Ok(rd) = std::fs::read_dir(from) else {
        return Ok(());
    };
    for e in rd.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        // a game's demos are copied by name, never the card's whole pile
        if src
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("dem"))
        {
            continue;
        }
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}

fn game_video_emu(rpcap: &std::path::Path, avi: &std::path::Path) -> bool {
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
        "legacysync: its game played in by the emulator, frame by frame (about 0.6 s a frame: a minute of play is about 20 minutes)"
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
