//! `cargo xtask emu-link-speed` (R1165): the link's speed test run in the
//! emulator over the dock's cable, against LegacySync's own server in this
//! program: its near call answered, its sealed frames carried, its numbered
//! pieces counted at both ends. The emulator's speed says nothing of the
//! X51v's; what this shows is that the image's three quiet rounds over the
//! dock run to their end with no piece lost, before the time goes into a
//! run.
//!
//! Iterate: the textbook tries such a test against a stand-in that answers
//! as its writer thinks the server does. Ours is the server itself, key,
//! seal and all, so the two ends can't agree in a test and differ at home.

use super::game::ram_log;
use super::happy::{at_rest, card};
use super::radio::Pc;
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_legacysync::stream::link::Hub;
use rp_legacysync::stream::serve::{Source, serve};
use std::sync::atomic::{AtomicBool, Ordering};

/// This run's own key: no LegacySync's.
const KEY: &str = "00112233445566778899aabbccddeeff";
/// The rounds that can run here: over the dock, no film.
const ROUNDS: [&str; 3] = [
    "speed: dock, speed-down: ",
    "speed: dock, speed-up: ",
    "speed: dock, speed-both: ",
];

/// A LegacySync with nothing playing and nothing to say.
struct Quiet;

impl Hub for Quiet {
    fn answer(&self, _: &rp_hublink::Do<'_>) -> Option<(rp_hublink::Kind, Vec<u8>)> {
        None
    }
    fn state(&self) -> (String, u32) {
        (String::new(), 0)
    }
    fn said(&self, line: &str) {
        eprintln!("    LegacySync's end: {line}");
    }
}

/// Never asked for: no round has sound.
struct Silent;

impl Source for Silent {
    fn read(&mut self, _: &mut Vec<i16>, _: u32) -> Result<usize, String> {
        Err("no sound here".into())
    }
}

/// What the log must say: each round once, its bytes both ways as asked for
/// and none lost.
fn judged(log: &str) -> Result<(), String> {
    for r in ROUNDS {
        let line = log
            .lines()
            .find(|l| l.contains(r) && l.contains(" B/s"))
            .ok_or_else(|| format!("link speed: no \"{r}\" round ended"))?;
        eprintln!("    {}", line.trim());
        let rate = |way: &str| -> u64 {
            line.split_once(&format!("{way} "))
                .and_then(|(_, t)| t.split(' ').next()?.parse().ok())
                .unwrap_or(0)
        };
        // (after the round's own name, which has the words in it)
        let (down, up) = (rate("ms, down"), rate("), up"));
        // (up alone, LegacySync still says it is there, a piece in 5 s)
        if (down > 1_000) == r.contains("-up")
            || (up > 0) == r.contains("-down")
            || line.contains("LOST")
        {
            return Err(format!("link speed: wrong: {line}"));
        }
    }
    Ok(())
}

/// The run (the module's words).
pub fn link_speed(root: &Path) -> Result<(), String> {
    if std::env::var_os("RP_TODAY_LINK_SPEED").is_none() {
        return Err("link speed: set RP_TODAY_LINK_SPEED=1, for the image is the test's".into());
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let pc = Pc {
        key: KEY,
        port: listener.local_addr().map_err(|e| e.to_string())?.port(),
    };
    // (it serves until this program ends)
    std::thread::spawn(move || {
        serve(&listener, KEY, (48_000, 2, 128), &Quiet, || {
            Ok::<_, String>(Silent)
        })
    });
    // (three rounds of a minute, their rests, and what an emulator is
    // behind by)
    let (log, kept) = watched(root, "link-speed", &[], Some(pc), 60, &|t| {
        t.matches("speed: dock, ").count() >= ROUNDS.len()
    })?;
    judged(&log)?;
    eprintln!("    link speed OK ({})", kept.display());
    Ok(())
}

/// The OS started from a card with `files` on it, the dock's relay beside it
/// (`pc` its LegacySync), and left alone until its log is `over` (looked at
/// every 10 s, `looks` times at most): the log, and where it is kept.
pub(super) fn watched(
    root: &Path,
    name: &str,
    files: &[(&str, Vec<u8>)],
    pc: Option<Pc>,
    looks: u32,
    over: &dyn Fn(&str) -> bool,
) -> Result<(String, std::path::PathBuf), String> {
    if !has_usb_model(root) {
        return Err(format!("{name}: this emulator has no USB controller model"));
    }
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, &format!("{name}-card.img"))?;
    card(root, &sd, files)?;
    let hands = super::apps::Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let mut args: Vec<String> = usb_args(18).into();
    args.extend(["-icount".into(), "shift=0".into()]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let (stop, seen) = (AtomicBool::new(false), std::sync::Mutex::new(Vec::new()));
    let log = std::cell::RefCell::new(String::new());
    let run = || -> Result<(), String> {
        std::thread::scope(|t| {
            let r = t.spawn(|| super::radio::relay(18, &stop, &seen, pc));
            let walk = || -> Result<(), String> {
                at_rest(&hands, &format!("{name}-today"))?;
                for _ in 0..looks {
                    hands.hold(10_000)?;
                    let text = ram_log(root, hands.wsl)?;
                    let done = over(&text) || crashed(&text);
                    *log.borrow_mut() = text;
                    if done {
                        break;
                    }
                }
                Ok(())
            };
            let done = walk();
            stop.store(true, Ordering::Relaxed);
            let relayed = r.join().map_err(|_| format!("{name}: the relay fell"))?;
            done.and(relayed)
        })
    };
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: "OS: starting from the card",
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(1500),
        },
    );
    let log = log.into_inner();
    let kept = dir.join(format!("{name}-runlog.txt"));
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran?;
    if crashed(&log) {
        return Err(format!("{name}: the image crashed:{log}"));
    }
    Ok((log, kept))
}
