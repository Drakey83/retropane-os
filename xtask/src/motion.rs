//! The motion verdict (R562): every device run's movements graded against
//! the decided targets (docs/design/interaction.md, Motion: 60 fps when
//! the finger drives it, 30 the floor for everything else; the owner
//! 2026-12-06: "animations are supposed to be 60 fps, 30 at the
//! slowest"). `cargo xtask cardlog` prints it after every log it reads,
//! so a run's frame rates are read against the targets every time, not
//! only when someone thinks to look; `cargo xtask motion <log>` grades a
//! saved log again.
//!
//! The image logs a movement only when it misses its target (the log's
//! room), as `movement at <ms> ms (<kind>): <n> frames in <ms> ms, period
//! median <us> us ...`; logs before the kind was written are graded at
//! the 30 fps floor as `untagged`. Bursts with nothing moving, content
//! arriving (start-up's icons, a desktop's files), are no movements: the
//! image counts them in its closing line and the verdict says how many,
//! ungraded (R580; logs before that graded them as `unattended`).

use std::fmt::Write as _;

/// One movement as the log gave it.
#[derive(Debug, PartialEq, Eq)]
pub struct Movement {
    pub at_ms: u64,
    pub kind: String,
    pub frames: u32,
    pub period_us: u32,
}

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
            let period = rest.split_once("period median ")?.1.split(' ').next()?;
            Some(Movement {
                at_ms: at.trim().parse().ok()?,
                kind,
                frames: frames.parse().ok()?,
                period_us: period.parse().ok()?,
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

pub fn verdict(log: &str) -> (String, usize) {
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
    }
    // Lines whose words weren't found hold movements nobody can read: kit
    // 20's log (2026-12-25) was graded PASS with 52 movements hidden so.
    let unread = log.lines().filter(|l| l.contains("[rplog ?] ")).count();
    if all.is_empty() && unread == 0 {
        out.push_str("  no movement under its target was logged\n");
    }
    // full: the log says it dropped bytes, or it reached a run file's
    // whole size (2026-12-19, today-0180: "the log is full" said of a
    // 597 KB log in a 4 MiB file, 0 bytes dropped, by a 262,000-byte
    // test left from the 256 KiB log; the owner took it for the log
    // running out again)
    let full = dropped(log) > 0 || log.len() >= rp_hal_x51v::cardlog::RUN_BYTES - 4096;
    let quiet = log
        .lines()
        .any(|l| l.starts_with("movement: ") && l.contains("more at"));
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
                    period_us: 199_000
                },
                Movement {
                    at_ms: 5000,
                    kind: "finger".into(),
                    frames: 30,
                    period_us: 20_000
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
}
