//! K14's grade of an unattended X51v run's card log (`cargo xtask
//! smoke-grade <log>`): each of kit os-0032's failures as a line that
//! passes or fails, so no kit reaches the owner on a log nobody read.
//!
//! Rule 0: a person reading a 300 KB log for the bugs he remembers misses
//! the ones he doesn't (os-0032 shipped with every song silent on the
//! speaker); ours checks every failure ever found, as a list that only
//! grows, in a second.

/// One check: its name, whether it passed, what the log said.
pub struct Check {
    pub name: &'static str,
    pub pass: bool,
    pub said: String,
}

fn check(name: &'static str, pass: bool, said: impl Into<String>) -> Check {
    Check {
        name,
        pass,
        said: said.into(),
    }
}

/// The checks of `log` (a card log as `cargo xtask cardlog` writes it).
#[must_use]
pub fn grade(log: &str) -> Vec<Check> {
    let mut out = Vec::new();
    // the log reached its end and lost nothing (K8: os-0032 dropped 563 KB)
    match log
        .lines()
        .rev()
        .find(|l| l.starts_with("[card log closed"))
    {
        Some(l) => {
            let dropped = l
                .split(", ")
                .find_map(|p| p.strip_suffix(" bytes dropped]"))
                .and_then(|n| n.trim().parse::<u64>().ok());
            out.push(check(
                "the card log kept every byte",
                dropped == Some(0),
                l.to_string(),
            ));
        }
        None => out.push(check(
            "the card log kept every byte",
            false,
            "no closing line: the run never returned",
        )),
    }
    // the speaker's ring started for every song (K2)
    let refused = log
        .lines()
        .filter(|l| l.contains("the speaker's ring was refused"))
        .count();
    out.push(check(
        "every song reached the speaker",
        refused == 0,
        format!("{refused} songs stopped with the speaker's ring refused"),
    ));
    // the sound test played and finished
    // (the thread's "no speaker ring" early returns are its passes before
    // the song starts and after it stops: today-0030 on the X51v had 11
    // with the song played whole; what counts is the song's own line)
    let played = log
        .lines()
        .find(|l| l.contains(" stopped by the sound test: "))
        .and_then(|l| {
            let s = l.split(" stopped by the sound test: ").nth(1)?;
            let secs = s.split(" s played").next()?.trim().parse::<u32>().ok()?;
            Some((secs, s.contains(" 0 ms behind"), l))
        });
    match log.lines().find(|l| l.starts_with("sound test: done")) {
        Some(_) => out.push(match played {
            Some((secs, on_time, l)) => check(
                "the sound test's song played through",
                secs >= 8 && on_time,
                l.to_string(),
            ),
            None => check(
                "the sound test's song played through",
                false,
                "the test said done but no song stopped by it",
            ),
        }),
        // an ordinary run (no sound test in its image) has nothing to check
        None if !log.contains("sound test: ") => out.push(check(
            "the sound test finished",
            true,
            "not a sound-test run",
        )),
        None => out.push(check(
            "the sound test finished",
            false,
            "the sound test began but never said \"done\"",
        )),
    }
    // nothing crashed: the lines rp_image's crash path writes (a fault, a
    // panic, a failed setup, the backtrace that ends every crash report),
    // not any line naming a crash (the load's size table lists rp-crash)
    let crash = log.lines().find(|l| {
        let l = l.trim_start();
        ["FAULT ", "PANIC ", "SETUP-FAIL ", "CHAIN ", "abort"]
            .iter()
            .any(|p| l.starts_with(p))
            || l.contains("panicked")
    });
    out.push(check(
        "nothing crashed",
        crash.is_none(),
        crash.unwrap_or("no panic or crash line").to_string(),
    ));
    out
}

/// `cargo xtask smoke-grade <log>`: the checks printed, an error if any
/// failed.
///
/// # Errors
/// The log couldn't be read, or a check failed.
pub fn run(path: &str) -> Result<(), String> {
    let log = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let checks = grade(&log);
    for c in &checks {
        eprintln!(
            "    {} {}: {}",
            if c.pass { "PASS" } else { "FAIL" },
            c.name,
            c.said
        );
    }
    let failed = checks.iter().filter(|c| !c.pass).count();
    if failed == 0 {
        Ok(())
    } else {
        Err(format!(
            "smoke-grade: {failed} of {} checks failed",
            checks.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::grade;

    const GOOD: &str = "music: song 0 opened\nmusic: song 0 stopped by the sound test: 9 s played from 44100 Hz, 3424 blocks sent, 0 ms behind at most\nsound test: done at 12017 ms; the thread: 9 passes, 0 waits timed out, 3 set, early returns: 0 no player or DMA, 0 no speaker ring, 0 the song's state\n[card log closed: the run returned; 906 sector writes before this line, 0 refused, slowest 138236 us, 0 bytes dropped]\n";

    #[test]
    fn a_clean_run_passes_every_check() {
        assert!(grade(GOOD).iter().all(|c| c.pass));
    }

    #[test]
    fn os_0032_s_failures_each_fail_their_check() {
        let bad = GOOD
            .replace("0 bytes dropped", "563088 bytes dropped")
            .replace(
                "music: song 0 opened",
                "music: song 0 stopped: the speaker's ring was refused: 0 s played",
            );
        let failed: Vec<&str> = grade(&bad)
            .iter()
            .filter(|c| !c.pass)
            .map(|c| c.name)
            .collect();
        assert_eq!(
            failed,
            [
                "the card log kept every byte",
                "every song reached the speaker"
            ]
        );
        // a run that never returned
        let cut = GOOD.lines().take(2).collect::<Vec<_>>().join("\n");
        assert!(!grade(&cut)[0].pass);
        // a panic, a fault, a crash's backtrace
        assert!(!grade(&format!("{GOOD}panicked at main.rs:1\n"))[3].pass);
        assert!(!grade(&format!("{GOOD}PANIC oops at main.rs:1\n"))[3].pass);
        assert!(!grade(&format!("{GOOD}FAULT DataAbort at 0x4 word 0x0 spsr 0x0\n"))[3].pass);
        assert!(
            !grade(&format!(
                "{GOOD}the card wasn't given back\nCHAIN 0x1 0x2\n"
            ))[3]
                .pass
        );
        // the load's size table naming the crash test image is no crash
        assert!(
            grade(&format!(
                "    rp-crash: 24600 B loaded (budget 26624)\n{GOOD}"
            ))[3]
                .pass
        );
    }
}
