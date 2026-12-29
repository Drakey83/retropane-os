//! K14's grade of an unattended X51v run's card log (`cargo xtask
//! smoke-grade <log>`): each of kit os-0032's failures as a line that
//! passes or fails, so no kit reaches the user on a log nobody read.
//!
//! Rule 0: a person reading a 300 KB log for the bugs the user remembers
//! misses the ones the user doesn't (os-0032 shipped with every song
//! silent on the speaker); ours checks every failure ever found, as a
//! list that only grows, in a second.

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
    // M1's proof (docs/design/multitasking.md "Steps"): through the song
    // (the loop held 2 s, an app's file read mid-song) the speaker's ring
    // never lapped (a lapped look is a gap heard)
    // (logs before the count was said have nothing to check)
    if let Some((_, _, l)) = played.filter(|p| p.2.contains(" looks after its ring had lapped")) {
        let lapped = l
            .split(" looks after its ring had lapped")
            .next()
            .and_then(|h| h.rsplit(' ').next())
            .and_then(|n| n.parse::<u32>().ok());
        out.push(check(
            "the speaker's ring never lapped (M1)",
            lapped == Some(0),
            l.to_string(),
        ));
    }
    // M4 (R765): the app's file read off the card during play, whole
    if let Some(l) = log
        .lines()
        .find(|l| l.starts_with("sound test: the program's file during play: "))
    {
        let read = l
            .split("during play: ")
            .nth(1)
            .and_then(|r| r.split(' ').next())
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(0);
        out.push(check(
            "an app's file read during play (M4)",
            read > 0 && (l.contains("Some(Read(") || l.ends_with("None") && read >= 4096),
            l.to_string(),
        ));
    }
    // K10's proof (a paging-test run: its store cut so the card tier is
    // used): pictures copied to the card, released from RAM, read back
    // before a program opened warm, and no program opened fresh for a
    // picture lost (the last warm return's cumulative counts)
    if log.contains("paging test: ") {
        let last = log
            .lines()
            .rfind(|l| l.contains(" back warm in ") && l.contains("the card tier: "));
        let counts = last.and_then(|l| {
            let t = l.split("the card tier: ").nth(1)?;
            let n =
                |k: &str| -> Option<u32> { t.split(k).next()?.rsplit(' ').next()?.parse().ok() };
            Some((n(" copied")?, n(" released")?, n(" read back")?))
        });
        out.push(check(
            "the card tier copied, released and read back (K10)",
            counts.is_some_and(|(c, r, b)| c > 0 && r > 0 && b > 0),
            last.unwrap_or("no warm return logged").to_string(),
        ));
        let fresh = log.lines().find(|l| l.contains("was kept but opens fresh"));
        out.push(check(
            "no kept program opened fresh (K10)",
            fresh.is_none(),
            fresh.unwrap_or("none").to_string(),
        ));
    }
    out.extend(os_0038(log));
    // nothing crashed: the lines rp_image's crash path writes (a fault, a
    // panic, a failed setup, the backtrace that ends every crash report),
    // not any line naming a crash (the load's size table lists rp-crash)
    let crash = log.lines().find(|l| {
        let l = l.trim_start();
        ["FAULT ", "PANIC ", "SETUP-FAIL ", "CHAIN ", "abort"]
            .iter()
            .any(|p| l.starts_with(p))
            || l.contains("panicked")
            // an app closed by the OS (Music at its Songs tab, 2026-12-16:
            // four runs graded "nothing crashed" over it)
            || l.starts_with("app fault:")
            || l.starts_with("app wall:")
            // a driver thread touching a host outside its grants (O5 P6b:
            // counted; strict: refused), and any driver's unit a fault or a
            // failed check ended with the OS running on (R847): each is a
            // driver's bug the user may not have seen
            || l.starts_with("hosts: OUTSIDE")
            || (l.starts_with("hosts: ") || l.starts_with("unit: ")) && l.contains(" ended by a ")
    });
    out.push(check(
        "nothing crashed",
        crash.is_none(),
        crash.unwrap_or("no panic or crash line").to_string(),
    ));
    out
}

/// The number written right after `key` in `l`.
fn after(l: &str, key: &str) -> Option<u64> {
    let t = l.split(key).nth(1)?.trim_start();
    let end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    t[..end].parse().ok()
}

/// Kit os-0038's failures (the user with the A50 and the PS4 controller,
/// 2026-12-15), each graded only where the run did what could show it.
fn os_0038(log: &str) -> Vec<Check> {
    let mut out = Vec::new();
    // the headset's echo of a volume set taken for a turn of its wheel:
    // 499 level changes, the sound garbled and cut (R807). A hand on the
    // wheel makes a few a second; an echo makes ten and goes on
    let turns: Vec<u64> = log
        .lines()
        .filter(|l| l.contains(" from the headset's own wheel at "))
        .filter_map(|l| after(l, "wheel at "))
        .collect();
    if log.contains("bluetooth: Streaming(") {
        let most = (0..turns.len())
            .map(|i| {
                turns[i..]
                    .iter()
                    .take_while(|&&t| t < turns[i] + 5000)
                    .count()
            })
            .max()
            .unwrap_or(0);
        out.push(check(
            "the headset's volume is never echoed back to it (R807)",
            most <= 20,
            format!(
                "{} changes from its wheel, {most} in the worst 5 s",
                turns.len()
            ),
        ));
    }
    // Bluetooth's share of the loop (R805: 47 ms of every pass for 24 s as
    // it seeded, 670-697 ms at each switch-on)
    let passes = log.lines().filter_map(|l| {
        Some((
            after(l, "gave Bluetooth ")?,
            after(l, "(one pass at most ")?,
            l,
        ))
    });
    if let Some((_, worst, l)) = passes.max_by_key(|p| p.1) {
        // (what is left of a switch-on, with nothing moving, is ~370 ms)
        out.push(check(
            "Bluetooth never holds the loop half a second (R805)",
            worst < 500_000,
            format!(
                "{worst} us in one pass, {}",
                l.split(':').next().unwrap_or(l)
            ),
        ));
    }
    if let Some(l) = log
        .lines()
        .find(|l| l.contains("the generator: ") && l.contains(" samples of the 32 kHz"))
    {
        let spread = after(l, "(sampled every ").unwrap_or(0);
        out.push(check(
            "the random generator seeds without slowing down (R805)",
            spread <= 4,
            l.trim().to_string(),
        ));
    }
    // a kit's pixel check has to run to mean anything (R803); a run
    // that drew no list (the sound test) says so, and has none to check
    if !log.contains("3d list: 0 frames composed, 0 by the 2D path")
        && let Some(l) = log
            .lines()
            .rfind(|l| l.starts_with("3d check: ") && l.contains(" unlike the CPU's"))
    {
        let (n, wrong) = (after(l, "3d check: "), after(l, "tiles read, "));
        out.push(check(
            "the 3D core's lists were checked and drawn right (R803)",
            n.is_some_and(|n| n > 0) && wrong == Some(0),
            l.to_string(),
        ));
    }
    // the 2700G left by a game as the game found it (R808: the picture
    // garbled on the way out of Half-Life, MBXCLK 5 before and 6 after)
    let clk = |k: &str| {
        log.lines()
            .filter(|l| l.starts_with("clock: the 2700G to ") && l.contains(k))
            .filter_map(|l| l.split("MBXCLK ").nth(1)?.split(';').next())
            .next_back()
    };
    if let (Some(a), Some(b)) = (clk(" at start: "), clk(" after the game: ")) {
        out.push(check(
            "a game leaves the 2700G's clock as it found it (R808)",
            a == b,
            format!("MBXCLK {a} at start, {b} after the game"),
        ));
    }
    out
}

/// R800: every long stroke of the motion replay ended on the screen the
/// recording says, in the recording's order (os-0037-paging-27 and -28
/// opened Contacts where the model had the carousel, and every step after
/// was measured on another screen, unsaid). `None`: the log names no
/// stroke, so it isn't a motion replay's.
fn strokes(log: &str, taps: &str) -> Option<Check> {
    let name = "the replay's strokes ended on the recording's screens (R800)";
    // "... of 80 samples from raw (1238, 2007) in 438 ms, ended at 19198 ms on Weather (opening false)"
    let seen: Vec<String> = log
        .lines()
        .filter_map(|l| {
            let t = l.strip_prefix("replay: a stroke of ")?;
            let (n, t) = t.split_once(" samples from raw ")?;
            let (at, t) = t.split_once(" in ")?;
            let on = t.split_once(" ms on ")?.1.split_once(" (opening ")?.0;
            Some(format!("{n} {at} {on}"))
        })
        .collect();
    let want: Vec<&str> = taps
        .lines()
        .filter_map(|l| l.strip_prefix(crate::lookcheck::STROKE))
        .map(str::trim)
        .collect();
    if seen.is_empty() || want.is_empty() {
        return None;
    }
    let wrong = (0..seen.len().max(want.len()))
        .find(|&i| seen.get(i).map(String::as_str) != want.get(i).copied());
    Some(match wrong {
        None => check(name, true, format!("{} strokes", seen.len())),
        Some(i) => check(
            name,
            false,
            format!(
                "stroke {} of {}: the recording has {:?}, the X51v {:?}",
                i + 1,
                want.len(),
                want.get(i).unwrap_or(&"none"),
                seen.get(i).map_or("none", String::as_str)
            ),
        ),
    })
}

/// `cargo xtask smoke-grade <log>`: the checks printed, an error if any
/// failed.
///
/// # Errors
/// The log couldn't be read, or a check failed.
pub fn run(path: &str) -> Result<(), String> {
    let log = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let mut checks = grade(&log);
    // (the recording the last motion run was built from)
    if let Ok(taps) = std::fs::read_to_string(crate::lookcheck::MOTION_RECORDING) {
        checks.extend(strokes(&log, &taps));
    }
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
    use super::{grade, strokes};

    #[test]
    fn a_stroke_on_another_screen_fails_the_replay() {
        let taps = "R 1 2 3 4\n# stroke 80 (1238, 2007) Weather\nR 5 - - - - U\n# stroke 125 (2650, 2001) Program\n";
        let line = |n: u32, at: &str, on: &str| {
            format!(
                "replay: a stroke of {n} samples from raw {at} in 438 ms, ended at 19198 ms on {on} (opening false)\n"
            )
        };
        let a = line(80, "(1238, 2007)", "Weather");
        let b = line(125, "(2650, 2001)", "Program");
        let pass = |log: &str| strokes(log, taps).map(|c| c.pass);
        assert_eq!(pass(&format!("{a}{b}")), Some(true));
        // another screen, a stroke missing, one too many, another order
        let today = line(125, "(2650, 2001)", "Today");
        assert_eq!(pass(&format!("{a}{today}")), Some(false));
        assert_eq!(pass(&a), Some(false));
        assert_eq!(pass(&format!("{a}{b}{b}")), Some(false));
        assert_eq!(pass(&format!("{b}{a}")), Some(false));
        // not a motion replay's log: nothing to check
        assert_eq!(pass(GOOD), None);
    }

    const GOOD: &str = "music: song 0 opened\nmusic: song 0 stopped by the sound test: 9 s played from 44100 Hz, 3424 blocks sent, 0 ms behind at most\nsound test: done at 12017 ms; the thread: 9 passes, 0 waits timed out, 3 set, early returns: 0 no player or DMA, 0 no speaker ring, 0 the song's state\n[card log closed: the run returned; 906 sector writes before this line, 0 refused, slowest 138236 us, 0 bytes dropped]\n";

    /// The sound test draws no list and says so: its "0 checks" is no failure, where a
    /// motion replay's is (R803).
    #[test]
    fn only_a_run_with_lists_must_have_checked_them() {
        let none = "3d check: 0 checks of the 3D-composed lists, 0 tiles read, 0 unlike the CPU's reference (R471)\n";
        let failed = |log: &str| {
            grade(log)
                .iter()
                .any(|c| !c.pass && c.name.contains("R803"))
        };
        assert!(!failed(&format!(
            "{GOOD}3d list: 0 frames composed, 0 by the 2D path:\n{none}"
        )));
        assert!(failed(&format!("{GOOD}{none}")));
        assert!(failed(none));
    }

    #[test]
    fn a_clean_run_passes_every_check() {
        assert!(grade(GOOD).iter().all(|c| c.pass));
    }

    #[test]
    fn a_driver_s_ended_unit_fails_the_run() {
        for l in [
            "hosts: OUTSIDE its grants: thread 5 (granted 0x01) touched the display and input host at pc 0xa80d31bc, address 0x94000000 (1 so far)",
            "hosts: the storage worker's piece ended by a fault (DataAbort at pc 0xa80d31bc), its device handed back, the OS running on (1 so far)",
            "unit: Wi-Fi's turn ended by a DataAbort at pc 0xa8032ee0 (1 so far), the OS running on; again in 0 ms",
        ] {
            let failed: Vec<_> = grade(&format!("{GOOD}{l}\n"))
                .into_iter()
                .filter(|c| !c.pass)
                .collect();
            assert_eq!(failed.len(), 1, "{l}");
        }
    }

    #[test]
    fn k10_s_card_tier_is_graded_on_a_paging_run() {
        let warm = |c: u32| {
            format!(
                "program: Notes back warm in 9592 us (6 kept; pictures frozen 12, put back 8, refused 0, 13190 bytes held; the card tier: {c} copied, {c} released, {c} read back, 40 KiB written; its idle passes 9, 1 with nothing frozen)\n"
            )
        };
        let run = format!(
            "paging test: 122 of the programs' picture slots held, the frozen store 96 KiB (K10)\n{GOOD}{}",
            warm(3)
        );
        assert!(grade(&run).iter().all(|c| c.pass));
        let none = format!("paging test: held\n{GOOD}{}", warm(0));
        let failed: Vec<&str> = grade(&none)
            .iter()
            .filter(|c| !c.pass)
            .map(|c| c.name)
            .collect();
        assert_eq!(
            failed,
            ["the card tier copied, released and read back (K10)"]
        );
        let fresh = format!(
            "{run}program: Notes was kept but opens fresh (intent 0, a new day, a picture lost or a fault)\n"
        );
        let failed: Vec<&str> = grade(&fresh)
            .iter()
            .filter(|c| !c.pass)
            .map(|c| c.name)
            .collect();
        assert_eq!(failed, ["no kept program opened fresh (K10)"]);
    }

    #[test]
    fn m1_s_lapped_ring_and_m4_s_unread_file_fail() {
        let now = GOOD.replace(
            "0 ms behind at most\n",
            "0 ms behind at most, 0 frames skipped; the speaker's longest gap between looks 2002800 us, 0 looks after its ring had lapped, 20 parts\nsound test: the program's file during play: 187904 bytes read, Some(Read(187904))\n",
        );
        assert!(
            grade(&now).iter().all(|c| c.pass),
            "{:?}",
            grade(&now)
                .iter()
                .filter(|c| !c.pass)
                .map(|c| c.name)
                .collect::<Vec<_>>()
        );
        let bad = now.replace("0 looks after", "3 looks after").replace(
            "187904 bytes read, Some(Read(187904))",
            "0 bytes read, None",
        );
        let failed: Vec<&str> = grade(&bad)
            .iter()
            .filter(|c| !c.pass)
            .map(|c| c.name)
            .collect();
        assert_eq!(
            failed,
            [
                "the speaker's ring never lapped (M1)",
                "an app's file read during play (M4)"
            ]
        );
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

    #[test]
    fn os_0038_s_failures_each_fail_their_check() {
        let mut bad = String::from(
            "clock: the 2700G to 149.50 / 2 at start: Some(Applied); COREPLL 00000ba1 MBXCLK 00000005; underrun flag true\nbluetooth: Streaming(00:00:00:00:00:00) at 1 ms\nslow answer at 92519 ms: 1 us; since the last answer the loop gave Bluetooth 8882808 us (one pass at most 697258) and Wi-Fi 1 us\n  the generator: 65536 samples of the 32 kHz crystal's jitter, 49 ticks resynchronised (sampled every 16 at the end), in 24509237 us\nclock: the 2700G to 149.50 / 2 after the game: Some(Applied); COREPLL 00000ba1 MBXCLK 00000006; underrun flag false\n3d check: 0 checks of the 3D-composed lists, 0 tiles read, 0 unlike the CPU's reference (R471)\n",
        );
        for k in 0..60 {
            bad.push_str(&format!(
                "music: volume 50 from the headset's own wheel at {} ms\n",
                1000 + 90 * k
            ));
        }
        bad.push_str(GOOD);
        assert_eq!(grade(&bad).iter().filter(|c| !c.pass).count(), 5);
        // the same run with each put right
        let good = bad
            .replace("697258", "2100")
            .replace("every 16 at", "every 1 at")
            .replace("MBXCLK 00000006", "MBXCLK 00000005")
            .replace("3d check: 0 checks", "3d check: 31 checks")
            .lines()
            .filter(|l| !l.contains("own wheel at 5"))
            .filter(|l| !l.contains("own wheel at") || l.ends_with("000 ms"))
            .flat_map(|l| [l, "\n"])
            .collect::<String>();
        let failed: Vec<_> = grade(&good)
            .into_iter()
            .filter(|c| !c.pass)
            .map(|c| c.name)
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
    }
}
