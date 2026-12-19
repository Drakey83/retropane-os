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

use rp_legacysync::recordings::{game_video_pc, install, receive, watch};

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
    use rp_legacysync::stream::home;
    let (mut port, mut kbps, mut program) = (home::PORT, 160u32, home::PROGRAM.to_string());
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
    let key = home::key(&dir)?;
    println!("legacysync: serving {program}'s sound at {kbps} kbit/s");
    println!(
        "legacysync: {}",
        match home::address(&dir, &key, address.as_deref())? {
            true => "the X51v finds this PC at home, and through Tailscale away",
            false => "the X51v finds this PC at home (away too with --address)",
        }
    );
    let soloist = player::soloist_folder().ok_or("no LOCALAPPDATA")?;
    match Account::open(&dir) {
        Ok(a) => println!(
            "legacysync: the library's sign-in lasts {} more days",
            a.days_left()
        ),
        Err(e) => println!("legacysync: the sound only, no library ({e})"),
    }
    let hub = Service::new(dir, soloist);
    hub.set_kbps(kbps);
    home::run(&hub, &key, port, &program)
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
    rp_legacysync::recordings::use_start(&input);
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
    let video = rp_legacysync::capture::video_as(
        &file,
        wall.as_deref(),
        pics,
        fps,
        format,
        &mut |_| None,
        &|p| rp_legacysync::recordings::song_file(None, p),
    )?;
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
