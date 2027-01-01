//! The motion verdict (R562): every device run's movements graded against
//! the decided targets (docs/design/interaction.md, Motion: 60 fps when
//! the finger drives it, 30 the floor for everything else; 2026-12-06).
//! `cargo xtask cardlog` prints it after every log it reads, so a run's
//! frame rates are read against the targets every time, not only when
//! someone thinks to look; `cargo xtask motion <log>` grades a saved log
//! again.
//!
//! The image logs a movement only when it misses its target (the log's
//! room), as `movement at <ms> ms (<kind>): <n> frames in <ms> ms, period
//! median <us> us ...`; logs before the kind was written are graded at
//! the 30 fps floor as `untagged`. Bursts with nothing moving, content
//! arriving (start-up's icons, a desktop's files), are no movements: the
//! image counts them in its closing line and the verdict says how many,
//! ungraded (R580; logs before that graded them as `unattended`). What an
//! app's page moves by itself is a kind of its own, `page <its name>`
//! (R1111; it had counted as nothing moving): the first twelve slow ones a
//! line each, the rest in a closing line whose count fails here too.

use std::fmt::Write as _;

/// One movement as the log gave it.
#[derive(Debug, PartialEq, Eq)]
pub struct Movement {
    pub at_ms: u64,
    pub kind: String,
    pub frames: u32,
    pub period_us: u32,
    /// Its longest period, us (0: its line doesn't say).
    pub worst_us: u32,
}

/// The longest a frame may take anywhere: the 30 fps floor, two of the
/// panel's refreshes, and half a one for the timer's own jitter.
const FLOOR_US: u32 = 41_400;

/// The target frame period (us) for a movement of `kind`.
#[must_use]
pub fn target_us(kind: &str) -> u32 {
    if kind == "finger" { 16_667 } else { 33_333 }
}

/// The movements in a run's log.
#[must_use]
pub fn movements(log: &str) -> Vec<Movement> {
    log.lines()
        .filter_map(|l| {
            let rest = l.strip_prefix("movement at ")?;
            let (at, rest) = rest.split_once(" ms")?;
            let (kind, rest) = match rest.strip_prefix(" (") {
                Some(r) => {
                    let (k, r) = r.split_once(')')?;
                    (k.to_owned(), r)
                }
                None => ("untagged".to_owned(), rest),
            };
            let frames = rest
                .trim_start_matches(':')
                .trim_start()
                .split(' ')
                .next()?;
            let after = rest.split_once("period median ")?.1;
            let period = after.split(' ').next()?;
            let worst = after
                .split_once(", worst ")
                .and_then(|(_, w)| w.split(' ').next()?.parse().ok());
            Some(Movement {
                at_ms: at.trim().parse().ok()?,
                kind,
                frames: frames.parse().ok()?,
                period_us: period.parse().ok()?,
                worst_us: worst.unwrap_or(0),
            })
        })
        .collect()
}

/// Each movement once: the log says most of them on two lines (the page's
/// count and the shell's), and today-0277's one slow repaint was graded as
/// two. The slower of its lines is the one kept.
fn once_each(all: Vec<Movement>) -> Vec<Movement> {
    let mut out: Vec<Movement> = Vec::new();
    for m in all {
        match out
            .iter_mut()
            .find(|o| (o.at_ms, &o.kind) == (m.at_ms, &m.kind))
        {
            Some(o) if m.period_us > o.period_us => *o = m,
            Some(_) => {}
            None => out.push(m),
        }
    }
    out
}

/// The verdict as printed, and how many movements missed their target.
#[must_use]
/// The bytes the card log says it dropped (its closing line's count; 0
/// when it says none, or has no closing line).
fn dropped(log: &str) -> u64 {
    log.lines()
        .filter(|l| l.starts_with("[card log closed"))
        .filter_map(|l| {
            let (head, _) = l.split_once(" bytes dropped")?;
            head.rsplit(' ').next()?.parse::<u64>().ok()
        })
        .sum()
}

/// The number after `before` in `l`.
fn number(l: &str, before: &str) -> Option<u32> {
    let d = l.split_once(before)?.1;
    d[..d.find(|c: char| !c.is_ascii_digit()).unwrap_or(d.len())]
        .parse()
        .ok()
}

/// The lyrics' slow roll (R1064), judged apart from every frame rate: a
/// pixel is due 10 to 20 times a second and no more frames are wanted, so
/// what is graded is how late each step came after its pixel was due, a
/// step of two pixels at once, a frame while the song was paused, and how
/// long a step's frame took (16.7 ms the aim, over 33 slow). Its lines in
/// words, how many of these missed, and whether it couldn't be judged: the
/// lyrics were open and the log lacks either of its lines.
///
/// `emulated`: the log is the emulator's. Its clock runs on by the PC's own
/// time while the image sleeps, with no limit (QEMU's `icount_warp_rt`), so
/// a busy PC stretches a 4 ms sleep to 290: a step no later than that sleep
/// ran over, past what a step may be, is the emulator's. It is named, not
/// counted. On the X51v a sleep that runs over is a fault like any other.
fn roll(log: &str, emulated: bool) -> (String, usize, bool) {
    // (each line counts from the OS's start: the last holds them all, but
    // for an app closed and begun again, whose count starts over)
    let (mut steps, mut worst) = (0, 0);
    let mut all = [0u32; 4];
    let mut last = [0u32; 5];
    let mut said = false;
    for l in log.lines().filter_map(|l| l.split_once("lyrics roll: ")) {
        let l = l.1;
        let end = |word: &str| {
            let head = l.split_once(word)?.0;
            head.rsplit(' ').next()?.parse::<u32>().ok()
        };
        let (Some(n), Some(w), Some(s), Some(p), Some(a), Some(still)) = (
            end(" steps"),
            number(l, "worst "),
            end(" stutters"),
            end(" paused"),
            end(" away"),
            end(" stood still"),
        ) else {
            continue;
        };
        let now = [s, p, a, still, n];
        if n < last[4] {
            last = [0; 5];
        }
        said = true;
        steps += n - last[4];
        for (all, (now, was)) in all.iter_mut().zip(now.into_iter().zip(last)) {
            *all += now.saturating_sub(was);
        }
        worst = worst.max(w);
        last = now;
    }
    let [stutters, paused, away, stood] = all;
    let frames = log
        .lines()
        .filter(|l| l.contains("lyrics roll frames: "))
        // (steps and not one frame of the roll's own: its times are no times)
        .filter(|l| !l.contains("lyrics roll frames: 0,"))
        .filter_map(|l| Some((number(l, "median ")?, number(l, "worst ")?)))
        .next_back();
    let open = log.lines().any(|l| l.contains("lyrics: line "));
    let mut out = String::new();
    if !said {
        if open {
            out.push_str(
                "  lyrics roll: could not judge (the lyrics were open and the log doesn't say how they rolled)\n",
            );
        }
        return (out, 0, open);
    }
    let slow = frames.is_some_and(|(_, w)| w > 33_333);
    let told = late_steps(log);
    let slept = |&&(late, _, over): &&(u32, u32, u32)| emulated && late <= over + 33;
    // (one the log had no room to name is never let off)
    let let_off = (told.iter().filter(slept).count() as u32).min(stutters);
    let stutters = stutters - let_off;
    let worst = match let_off {
        0 => worst,
        _ => {
            let own = told.iter().filter(|s| !slept(s)).map(|s| s.0).max();
            own.unwrap_or(0)
        }
    };
    // the OS says it again as it is left: without its closing lines the
    // steps since the last doubling were never told
    let whole = log
        .lines()
        .any(|l| l.starts_with("movement: ") && l.contains("more at"));
    let fails =
        usize::from(worst > 33 || stutters > 0) + usize::from(paused > 0) + usize::from(slow);
    let some = |n: u32, words: &str| match n {
        0 => String::new(),
        n => format!(", {n} {words}"),
    };
    let _ = writeln!(
        out,
        "  {} lyrics roll: {steps} steps, {}, {stutters} stutters{}{}{}{}",
        if fails > 0 { "FAIL" } else { "ok  " },
        if let_off > 0 && worst == 0 {
            String::from("none late by its own doing")
        } else {
            format!("worst {worst} ms late")
        },
        some(paused, "frames while paused"),
        some(stood, "times the page stood still for over a second"),
        some(away, "times another screen was up, or the light off"),
        if whole {
            ""
        } else {
            "; the log ends before the last steps were told: could not judge them"
        },
    );
    for s in &told {
        let (late, at, over) = *s;
        let _ = writeln!(
            out,
            "       {late} ms late at {at} ms, the loop's sleep before it {over} ms too long{}",
            if slept(&s) {
                ": the emulator's clock, not counted"
            } else {
                ""
            }
        );
    }
    let _ = match frames {
        Some((m, w)) => writeln!(
            out,
            "       a step's frame: median {:.1} ms (the aim 16.7), worst {:.1} ms (over 33 is slow)",
            f64::from(m) / 1000.0,
            f64::from(w) / 1000.0
        ),
        None => writeln!(
            out,
            "       a step's frame: could not judge (the log has no time of one)"
        ),
    };
    (out, fails, frames.is_none() || !whole)
}

/// The late steps the log names, its last line of them (each says all so
/// far): how late, when, and how far past its time the loop's sleep before
/// it ran (ms).
fn late_steps(log: &str) -> Vec<(u32, u32, u32)> {
    let Some((_, all)) = log
        .lines()
        .filter_map(|l| l.split_once("lyrics roll late: "))
        .next_back()
    else {
        return Vec::new();
    };
    all.split("), ")
        .filter_map(|s| {
            let late = s.split_once(' ')?.0.parse().ok()?;
            Some((late, number(s, " at ")?, number(s, "(slept ")?))
        })
        .collect()
}

/// Whether the lyrics rolled evenly by the emulator's log, judged whole;
/// what was wrong else.
// (its one caller, the lyrics' run, is built on Windows alone)
#[cfg(any(windows, test))]
pub fn rolled_even(log: &str) -> Result<(), String> {
    match roll(log, true) {
        (said, 0, false) if !said.is_empty() => Ok(()),
        (said, ..) if said.is_empty() => Err("the log says nothing of the roll".into()),
        (said, ..) => Err(format!("the roll isn't even, or can't be judged:\n{said}")),
    }
}

/// The verdict on a log of the X51v's.
pub fn verdict(log: &str) -> (String, usize) {
    judged(log, false)
}

/// The verdict on a log of the emulator's ([`roll`]).
pub fn verdict_emulated(log: &str) -> (String, usize) {
    judged(log, true)
}

fn judged(log: &str, emulated: bool) -> (String, usize) {
    let all = once_each(movements(log));
    let mut out =
        String::from("motion verdict (interaction.md: 60 fps under the finger, 30 the floor):\n");
    let mut kinds: Vec<&str> = all.iter().map(|m| m.kind.as_str()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let mut fails = 0;
    for k in kinds {
        let target = target_us(k);
        let mut p: Vec<u32> = all
            .iter()
            .filter(|m| m.kind == k)
            .map(|m| m.period_us)
            .collect();
        p.sort_unstable();
        let miss = p.iter().filter(|&&x| x > target).count();
        fails += miss;
        let fps = |us: u32| 1_000_000.0 / f64::from(us.max(1));
        let _ = writeln!(
            out,
            "  {} {k}: {miss} of {} movements under {:.0} fps; median {:.1} fps, slowest {:.1} fps",
            if miss > 0 { "FAIL" } else { "ok  " },
            p.len(),
            fps(target),
            fps(p[p.len() / 2]),
            fps(*p.last().unwrap_or(&1)),
        );
        // the floor holds for each frame, not only the median
        let dips: Vec<&Movement> = all
            .iter()
            .filter(|m| m.kind == k && m.period_us <= target && m.worst_us > FLOOR_US)
            .collect();
        if let Some(w) = dips.iter().max_by_key(|m| m.worst_us) {
            fails += dips.len();
            let _ = writeln!(
                out,
                "  FAIL {k}: {} at their target had a frame under 30 fps; the longest {:.1} ms, at {} ms",
                dips.len(),
                f64::from(w.worst_us) / 1000.0,
                w.at_ms
            );
        }
    }
    // the same, of the movements the image counts and doesn't log
    if let Some(l) = log.lines().rev().find(|l| l.starts_with("movement: "))
        && let Some((head, tail)) = l.split_once(" of those at their target had ")
        && let Some(n) = head
            .rsplit(' ')
            .next()
            .and_then(|n| n.parse::<usize>().ok())
        && n > 0
    {
        fails += n;
        let _ = writeln!(
            out,
            "  FAIL {n} movements not logged one by one had {}",
            tail.trim_end()
        );
    }
    let (rolled, roll_fails, roll_unjudged) = roll(log, emulated);
    out.push_str(&rolled);
    // Lines whose words weren't found hold movements nobody can read: kit
    // 20's log (2026-12-25) was graded PASS with 52 movements hidden so.
    let unread = log.lines().filter(|l| l.contains("[rplog ?] ")).count();
    if all.is_empty() && unread == 0 {
        out.push_str("  no movement under its target was logged\n");
    }
    // full: the log says it dropped bytes, or it reached a run file's
    // whole size (2026-12-19, today-0180 said of a 597 KB log in a 4
    // MiB file, 0 bytes dropped, by a 262,000-byte test left from the
    // 256 KiB log; the user took it for the log running out again)
    let full = dropped(log) > 0 || log.len() >= rp_hal_x51v::cardlog::RUN_BYTES - 4096;
    let quiet = log
        .lines()
        .any(|l| l.starts_with("movement: ") && l.contains("more at"));
    // pages' own movements (R1111): the slow ones past those with lines,
    // and the slowest that met its target, which has no line else
    for l in log
        .lines()
        .filter_map(|l| l.strip_prefix("page movements: "))
    {
        let us = |word| number(l, word).unwrap_or(0);
        if let Some(l) = l.strip_prefix("the slowest at 30 fps or better: ") {
            let _ = writeln!(
                out,
                "  ok   pages: the slowest at its target: {}, {:.1} fps; its frames in the 2D engine: median {:.1} ms, worst {:.1} ms",
                l.split(',').next().unwrap_or(""),
                1_000_000.0 / f64::from(us("period median ").max(1)),
                f64::from(us("queue to flip median ")) / 1000.0,
                f64::from(number(l.rsplit("; ").next().unwrap_or(""), "worst ").unwrap_or(0))
                    / 1000.0,
            );
        } else if let Some(n) = number(l, "") {
            fails += n as usize;
            let _ = writeln!(
                out,
                "  FAIL pages: {n} more movements under 30 fps past those logged, the slowest {:.1} fps",
                1_000_000.0 / f64::from(us("period median ").max(1)),
            );
        }
    }
    // the closing line's count of repaints as content arrived (R580)
    if let Some(n) = log
        .lines()
        .rev()
        .filter_map(|l| l.strip_prefix("movement: "))
        .filter_map(|l| l.split_once("; ")?.1.split(' ').next()?.parse::<u32>().ok())
        .next()
    {
        let _ = writeln!(
            out,
            "  {n} bursts of repaints as content arrived, nothing moving: not movements, not graded"
        );
    }
    if full || !quiet {
        let _ = writeln!(
            out,
            "  NOTE: the run's closing count of movements at their target is missing{} (R563): the verdict covers only what was logged",
            if full { " (the log is full)" } else { "" }
        );
    }
    // A replay moves things all through (a drag's line is written met or
    // not): strokes played and no movement is a screen that stood still
    // (today-0122: frozen at 12 s, graded PASS).
    let strokes = log
        .lines()
        .filter(|l| l.starts_with("replay: a stroke of "))
        .count();
    let still = strokes > 0 && all.is_empty();
    // Records whose words weren't found: movements may be among them
    // (2026-12-25: today-0275's, read as saved, said over a dial at 12
    // fps).
    let unread = log
        .lines()
        .filter(|l| l.contains('\u{1}') || l.contains("[rplog ?]"))
        .count();
    if unread > 0 {
        let _ = writeln!(
            out,
            "  FAIL: {unread} lines of this log couldn't be read (its build's ELF isn't in target/ or local/builds): movements may be among them"
        );
        fails += 1;
    }
    let _ = writeln!(
        out,
        "  {}",
        if still {
            fails = strokes;
            format!(
                "FAIL: {strokes} strokes replayed and no movement logged: the screen stood still"
            )
        } else if unread > 0 {
            let known = fails;
            fails = fails.max(1);
            format!(
                "COULD NOT JUDGE: {unread} lines of the log can't be read (their build's words weren't found); {known} movements under their target in the rest"
            )
        } else if roll_fails > 0 {
            let slow = fails;
            fails += roll_fails;
            format!(
                "FAIL: the lyrics' roll is not even; {slow} movements under their target; the run does not pass on motion"
            )
        } else if fails == 0 && roll_unjudged {
            fails = 1;
            "COULD NOT JUDGE: the lyrics' roll; no other movement under its target".to_owned()
        } else if fails == 0 {
            "PASS: no logged movement under its target".to_owned()
        } else {
            format!("FAIL: {fails} movements under their target; the run does not pass on motion")
        }
    );
    (out, fails)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "movement at 479662 ms: 7 frames in 1169 ms, period median 199000 us (~5.0 fps), worst 213000 us; CPU median 26944 us";
    const NEW: &str = "movement at 5000 ms (finger): 30 frames in 600 ms, period median 20000 us (~50.0 fps), worst 21000 us; CPU median 9000 us";
    const OK: &str = "movement at 9000 ms (opening): 12 frames in 360 ms, period median 30000 us (~33.3 fps), worst 31000 us";

    #[test]
    fn a_log_that_cannot_be_read_is_never_a_pass() {
        let hidden = "[rplog ?] 2554|8874941|610860|29164|97";
        for log in [hidden.to_owned(), format!("{OK}\n{hidden}\n")] {
            let (said, fails) = verdict(&log);
            assert!(said.contains("COULD NOT JUDGE: 1 lines"), "{said}");
            assert!(!said.contains("PASS") && !said.contains("no movement under"));
            assert_eq!(fails, 1);
        }
        assert!(verdict(OK).0.contains("PASS"));
    }

    /// The app's line and the image's, as the log holds them.
    fn rolled(worst: u32, stutters: u32, paused: u32, frame: u32) -> String {
        format!(
            "program: Music: lyrics: line 3, its time 9000 ms, the song at 9004\n\
             lyrics roll: 640 steps, median 12 ms late, worst {worst} ms, {stutters} stutters, {paused} paused, 0 away, 0 stood still\n\
             lyrics roll frames: 700, median 16000 us, worst {frame} us\n\
             movement: 3 more at 30 fps or better\n"
        )
    }

    #[test]
    fn an_even_roll_passes_and_is_named_in_words() {
        let (said, fails) = verdict(&rolled(16, 0, 0, 24_000));
        assert_eq!(fails, 0, "{said}");
        assert!(
            said.contains("lyrics roll: 640 steps, worst 16 ms late, 0 stutters"),
            "{said}"
        );
        assert!(
            said.contains("PASS") && !said.contains("fps; median"),
            "{said}"
        );
    }

    #[test]
    fn a_late_step_a_jump_a_paused_frame_and_a_slow_frame_each_fail() {
        for log in [
            rolled(40, 1, 0, 24_000),
            rolled(20, 1, 0, 24_000),
            rolled(16, 0, 3, 24_000),
            rolled(16, 0, 0, 41_000),
        ] {
            let (said, fails) = verdict(&log);
            assert_eq!(fails, 1, "{said}");
            assert!(
                said.contains("FAIL lyrics roll") && !said.contains("PASS"),
                "{said}"
            );
        }
    }

    #[test]
    fn lyrics_open_and_no_line_of_their_roll_is_not_judged() {
        let all = rolled(16, 0, 0, 24_000);
        for gone in ["lyrics roll: ", "lyrics roll frames: "] {
            let log: String = all
                .lines()
                .filter(|l| !l.contains(gone))
                .map(|l| format!("{l}\n"))
                .collect();
            let (said, fails) = verdict(&log);
            assert_eq!(fails, 1, "{said}");
            assert!(
                said.contains("could not judge") && !said.contains("PASS"),
                "{said}"
            );
        }
        assert!(!verdict(OK).0.contains("lyrics"));
        // emu-lyrics, 2026-12-26: 816 steps, and none of them timed
        let none = all.replace(
            "lyrics roll frames: 700, median 16000",
            "lyrics roll frames: 0, median 0",
        );
        let (said, fails) = verdict(&none);
        assert!(fails > 0 && said.contains("could not judge"), "{said}");
    }

    /// The run that named them (kit21-emu-lyrics-cause.txt, 2026-12-26): five
    /// steps the emulator slept through, one of our own. Its own fails on
    /// both; the five are the emulator's there and faults on the X51v.
    #[test]
    fn a_step_the_emulator_slept_through_is_named_and_not_counted() {
        const OWN: &str = "61 ms at 51155 ms (slept 0 ms too long)";
        const SLEPT: &str = "206 ms at 111680 ms (slept 234 ms too long), 114 ms at 114240 ms (slept 235 ms too long), 220 ms at 114744 ms (slept 290 ms too long), 240 ms at 117068 ms (slept 248 ms too long), 201 ms at 122128 ms (slept 264 ms too long)";
        let log = |n: u32, worst: u32, late: &str| {
            format!("{}lyrics roll late: {late}\n", rolled(worst, n, 0, 5_236))
        };
        let slept = log(5, 240, SLEPT);
        assert!(rolled_even(&slept).is_ok(), "{:?}", rolled_even(&slept));
        let said = verdict_emulated(&slept).0;
        assert!(
            said.contains("0 stutters") && !said.contains("FAIL"),
            "{said}"
        );
        assert_eq!(said.matches("the emulator's clock, not counted").count(), 5);
        assert_eq!(verdict(&slept).1, 1, "the X51v's: a fault");
        assert!(!verdict(&slept).0.contains("not counted"));
        let own = log(6, 240, &format!("{OWN}, {SLEPT}"));
        let why = rolled_even(&own).unwrap_err();
        assert!(why.contains("worst 61 ms late, 1 stutters"), "{why}");
        // a sleep a little long excuses no more than itself, and a step
        // the log had no room to name is never let off
        assert!(rolled_even(&log(1, 90, "90 ms at 5000 ms (slept 20 ms too long)")).is_err());
        assert!(rolled_even(&log(6, 240, SLEPT)).is_err());
    }

    /// A page that stood still, and steps the log ended before telling, are
    /// never a pass.
    #[test]
    fn a_standstill_and_steps_never_told_are_no_pass() {
        let still = rolled(4_700, 1, 0, 24_000).replace("0 stood", "1 stood");
        let (said, fails) = verdict(&still);
        assert_eq!(fails, 1, "{said}");
        assert!(said.contains("stood still for over a second"), "{said}");
        let cut = rolled(16, 0, 0, 24_000).replace("movement: 3 more", "x");
        let (said, fails) = verdict(&cut);
        assert_eq!(fails, 1, "{said}");
        assert!(said.contains("COULD NOT JUDGE"), "{said}");
        let away = rolled(16, 0, 0, 24_000).replace("0 away", "2 away");
        let (said, fails) = verdict(&away);
        assert_eq!(fails, 0, "{said}");
        assert!(said.contains("2 times another screen was up"), "{said}");
    }

    /// An even roll excuses nothing beside it: a drag at 20 fps in the
    /// middle of it still fails, as the finger's.
    #[test]
    fn a_slow_drag_in_the_middle_of_a_roll_fails_as_a_drag() {
        let drag = "movement at 5000 ms (finger): 30 frames in 1500 ms, period median 50000 us (~20.0 fps), worst 52000 us";
        let (said, fails) = verdict(&format!("{}{drag}\n", rolled(16, 0, 0, 24_000)));
        assert_eq!(fails, 1, "{said}");
        assert!(said.contains("FAIL finger: 1 of 1"), "{said}");
        assert!(said.contains("ok   lyrics roll"), "{said}");
    }

    /// The OS begun again counts from nothing: both held.
    #[test]
    fn a_roll_begun_again_is_added_to_the_one_before() {
        let one = "lyrics roll: 64 steps, median 8 ms late, worst 16 ms, 0 stutters, 0 paused, 0 away, 0 stood still\n";
        let two = one.replace("64 steps", "128 steps");
        let (said, _) = verdict(&format!("{one}{two}{one}"));
        assert!(said.contains("lyrics roll: 192 steps"), "{said}");
    }

    #[test]
    fn both_line_forms_are_read() {
        let m = movements(&format!("x\n{OLD}\n{NEW}\n"));
        assert_eq!(
            m,
            [
                Movement {
                    at_ms: 479_662,
                    kind: "untagged".into(),
                    frames: 7,
                    period_us: 199_000,
                    worst_us: 213_000
                },
                Movement {
                    at_ms: 5000,
                    kind: "finger".into(),
                    frames: 30,
                    period_us: 20_000,
                    worst_us: 21_000
                },
            ]
        );
    }

    /// One movement on two lines is one, at the slower of them; two
    /// movements stay two.
    #[test]
    fn a_movement_said_twice_is_graded_once() {
        let line = |at: u32, us: u32| {
            format!(
                "movement at {at} ms (repaint): 12 frames in 708 ms, period median {us} us of 10"
            )
        };
        let of = |l: &[String]| verdict(&l.join("\n")).1;
        assert_eq!(of(&[line(26139, 57972), line(26139, 57972)]), 1);
        assert_eq!(of(&[line(26139, 20000), line(26139, 57972)]), 1);
        assert_eq!(of(&[line(26139, 57972), line(26139, 20000)]), 1);
        assert_eq!(of(&[line(26139, 57972), line(30000, 57972)]), 2);
    }

    #[test]
    fn a_replay_with_no_movement_fails() {
        let end = "movement: 0 more at 30 fps or better\n";
        let stroke = "replay: a stroke of 80 samples from raw (1, 2) in 409 ms, ended at 9 ms\n";
        assert_eq!(verdict(&format!("{stroke}{end}")).1, 1);
        assert!(verdict(&format!("{stroke}{end}")).0.contains("stood still"));
        assert_eq!(verdict(&format!("{stroke}{OK}\n{end}")).1, 0);
        assert_eq!(verdict(end).1, 0, "no replay: nothing to say");
    }

    #[test]
    fn the_finger_is_held_to_60_and_the_rest_to_30() {
        // 50 fps under the finger fails; 33.3 fps for an opening passes.
        let (text, fails) = verdict(&format!("{NEW}\n{OK}\nmovement: 9 more at 30 fps\n"));
        assert_eq!(fails, 1, "{text}");
        assert!(text.contains("FAIL finger: 1 of 1"), "{text}");
        assert!(text.contains("ok   opening: 0 of 1"), "{text}");
        assert!(!text.contains("NOTE"), "{text}");
    }

    /// "Never below 30 anywhere": a movement at its target with one long
    /// frame fails, whether it has its own line or only the closing count.
    #[test]
    fn one_frame_under_the_floor_fails() {
        let dip = "movement at 9500 ms (finger): 30 frames in 600 ms, period median 16569 us of 28, worst 62000 us; 1 frames under 30 fps; CPU mean 9000 us";
        let (text, fails) = verdict(&format!("{dip}\nmovement: 9 more at 30 fps\n"));
        assert_eq!(fails, 1, "{text}");
        assert!(text.contains("the longest 62.0 ms, at 9500 ms"), "{text}");
        let end = |n: u32| {
            format!(
                "movement: 9 more at 30 fps or better, or of a frame or two (not logged one by one); 7 bursts of repaints as content arrived, nothing moving (not movements); {n} of those at their target had a frame under 30 fps, the worst 71000 us in the movement at 88 ms\n"
            )
        };
        let (text, fails) = verdict(&end(3));
        assert_eq!(fails, 3, "{text}");
        assert!(text.contains("  7 bursts of repaints"), "{text}");
        assert_eq!(verdict(&end(0)).1, 0);
    }

    /// A log whose records weren't written back can't pass.
    #[test]
    fn a_log_that_was_not_read_fails() {
        let end = "movement: 9 more at 30 fps\n";
        for r in ["\u{1}1f0\u{1f}12\u{2}", "[rplog ?] 1f0|12"] {
            let (text, fails) = verdict(&format!("{r}\n{end}"));
            assert_eq!(fails, 1, "{text}");
            assert!(!text.contains("PASS"), "{text}");
        }
    }

    #[test]
    fn a_log_without_its_closing_count_says_so() {
        let (text, fails) = verdict(OLD);
        assert_eq!(fails, 1);
        assert!(text.contains("NOTE: the run's closing count"), "{text}");
        let (text, fails) = verdict("nothing moved\nmovement: 0 more at 30 fps");
        assert_eq!(fails, 0);
        assert!(text.contains("PASS"), "{text}");
        assert!(
            !text.contains("repaints"),
            "an older log has no count: {text}"
        );
    }

    /// 2026-12-19 (today-0180): a long log that dropped nothing isn't
    /// called full; one whose closing line says it dropped bytes is.
    #[test]
    fn a_long_log_is_full_only_when_it_dropped_bytes() {
        let mut log = "x".repeat(600_000);
        log.push_str("\nmovement: 0 more at 30 fps\n[card log closed: the run returned; 1827 sector writes before this line, 0 refused, slowest 47519 us, 0 bytes dropped]\n");
        assert!(
            !verdict(&log).0.contains("the log is full"),
            "{}",
            verdict(&log).0
        );
        let log = log.replace(" 0 bytes dropped", " 512 bytes dropped");
        assert!(
            verdict(&log).0.contains("the log is full"),
            "{}",
            verdict(&log).0
        );
    }

    /// R580: the image's closing line counts repaints apart; the verdict
    /// says how many and grades none of them.
    #[test]
    fn repaints_are_counted_not_graded() {
        let log = format!(
            "{OK}\nmovement: 4 more at 30 fps or better, or of a frame or two (not logged one by one); 7 bursts of repaints as content arrived, nothing moving (not movements)\n"
        );
        let (text, fails) = verdict(&log);
        assert_eq!(fails, 0, "{text}");
        assert!(
            text.contains("  7 bursts of repaints as content arrived"),
            "{text}"
        );
        assert!(!text.contains("NOTE"), "{text}");
    }

    /// R1111: a page's own movement is graded at the 30 fps floor under the
    /// page's name, those past the log's twelve lines fail too, and the
    /// slowest that met its target is told.
    #[test]
    fn a_page_s_own_movement_is_graded_by_its_name() {
        let end = "movement: 4 more at 30 fps or better, or of a frame or two (not logged one by one); 7 bursts of repaints as content arrived, nothing moving (not movements)\n";
        let met = "page movements: the slowest at 30 fps or better: Videos at 91000 ms, 48 frames, period median 33138 us, worst 49707 us; queue to flip median 20300 us, worst 29200 us\n";
        let (text, fails) = verdict(&format!("{end}{met}"));
        assert_eq!(fails, 0, "{text}");
        assert!(
            text.contains("slowest at its target: Videos at 91000 ms, 30.2 fps; its frames in the 2D engine: median 20.3 ms, worst 29.2 ms"),
            "{text}"
        );
        let slow = "movement at 91000 ms (page Videos): 48 frames in 2400 ms, period median 49707 us (~20.1 fps), worst 66276 us; CPU median 900 us, worst 2000 us\n";
        let more = "page movements: 28 more under 30 fps past the first 12 (counted, not logged one by one), the slowest one's period median 66276 us\n";
        let (text, fails) = verdict(&format!("{slow}{end}{more}"));
        assert_eq!(fails, 29, "{text}");
        assert!(
            text.contains("FAIL page Videos: 1 of 1 movements under 30 fps"),
            "{text}"
        );
        assert!(
            text.contains("28 more movements under 30 fps past those logged, the slowest 15.1 fps"),
            "{text}"
        );
        assert!(!text.contains("NOTE") && !text.contains("PASS"), "{text}");
    }
}
