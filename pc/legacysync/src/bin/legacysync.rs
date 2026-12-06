//! LegacySync's commands, run by hand until its dock service runs them
//! itself (ADR-0028).
//!
//! `legacysync capture <recording.rpcap> [--out <video.avi>]
//! [--wallpaper <file>] [--fps <n>] [--quality <1-100>]`: the screen
//! recorder's recording (R554) made a Motion-JPEG video, beside it unless
//! told where.

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: legacysync capture <recording.rpcap> [--out <video.avi>] [--wallpaper <file>] [--fps <n>] [--quality <1-100>]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        Some("capture") => capture(&args[1..]),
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
