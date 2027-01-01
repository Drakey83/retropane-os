//! The real taps (X51v, 2026-10-13), replayed through the filter.
//!
//! `data/session-2026-10-13.txt` is `rp-today`'s recorder output: one line a
//! sample, `R <ms> <x> <y> <z1> <z2> <verdict>`, `-` for no pressure. The
//! session followed a script, so where each touch was meant to land is
//! known: the five quick buttons left to right, then holds on Note and
//! Games (the softkey taps after them never reached the program).

use rp_touch_cal::{Calibration, Filter, Pen, Sample};

/// A touch: its samples (`None`: no pressure), each with its time.
type Touch = Vec<(u32, Option<Sample>)>;

/// A screen rectangle: x, y, width, height.
type Area = (u16, u16, u16, u16);

/// One recorded sample through the filter as the device feeds it: after an
/// empty one, while the touch is still down, the loop samples again on its
/// next pass (~7 ms later), which is what lifts it (`LIFT_SAMPLES`).
fn feed(f: &mut Filter, s: Option<Sample>, ms: u32) -> Pen {
    let v = f.sample(s, ms);
    let empty = s.is_none_or(|s| s.z1 < rp_touch_cal::Z_MIN);
    if empty && v == Pen::Nothing && f.down() {
        return f.sample(None, ms + 7);
    }
    v
}

fn touches() -> Vec<Touch> {
    let text = include_str!("data/session-2026-10-13.txt");
    let mut out: Vec<Touch> = Vec::new();
    let mut cur: Touch = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let ms: u32 = f[1].parse().unwrap();
        if f[2] == "-" {
            cur.push((ms, None));
            out.push(std::mem::take(&mut cur));
        } else {
            let n = |i: usize| f[i].parse::<u16>().unwrap();
            cur.push((
                ms,
                Some(Sample {
                    x: n(2),
                    y: n(3),
                    z1: n(4),
                }),
            ));
        }
    }
    out
}

/// The screen rectangles the script asked for, in order (rp-shell's
/// layout: quick buttons at x 16 + 90 i, y 416, 82 square).
fn targets() -> Vec<(&'static str, Area)> {
    let quick = |i: u16| (16 + 90 * i, 416, 82, 82);
    vec![
        ("Note", quick(0)),
        ("Record", quick(1)),
        ("Reader", quick(2)),
        ("Media", quick(3)),
        ("Games", quick(4)),
        ("Note (held)", quick(0)),
        ("Games (held)", quick(4)),
    ]
}

fn inside(r: Area, p: (u16, u16)) -> bool {
    p.0 >= r.0 && p.0 < r.0 + r.2 && p.1 >= r.1 && p.1 < r.1 + r.3
}

#[test]
fn every_recorded_touch_lands_where_it_was_meant_and_soon() {
    let cal = Calibration::X51V_DEFAULT;
    let map = |x, y| cal.to_screen(x, y, (480, 640));
    let touches = touches();
    let targets = targets();
    assert_eq!(touches.len(), targets.len());
    let mut report = Vec::new();
    for (touch, (name, rect)) in touches.iter().zip(&targets) {
        let mut f = Filter::new();
        let start = touch[0].0;
        let (mut down, mut up) = (None, None);
        for &(ms, s) in touch {
            match feed(&mut f, s, ms) {
                Pen::Down(x, y) => down = Some((ms - start, map(x, y))),
                Pen::Up(x, y) => up = Some(map(x, y)),
                _ => {}
            }
        }
        report.push(format!("{name}: down {down:?} up {up:?}"));
        eprintln!("{}", report.last().unwrap());
        let (after, at) = down.unwrap_or_else(|| panic!("{name}: never down"));
        assert!(
            inside(*rect, at),
            "{name}: down at {at:?}\n{}",
            report.join("\n")
        );
        let up = up.unwrap_or_else(|| panic!("{name}: never up"));
        assert!(
            inside(*rect, up),
            "{name}: up at {up:?}\n{}",
            report.join("\n")
        );
        // Samples came ~11 ms apart: down by the third after the first
        // (the second where it lands where the first was).
        assert!(
            after <= 22,
            "{name}: down {after} ms after the touch\n{}",
            report.join("\n")
        );
    }
}

/// The free tapping (2026-10-13, after the scripted session): 26 touches
/// anywhere. Every touch that gives three samples with steady pressure
/// must be recognised within 45 ms of landing (the 50 ms promise), and
/// no press may wander from its release by more than a button's
/// half-width.
#[test]
fn free_tapping_is_recognised_promptly() {
    let text = include_str!("data/session-2026-10-13-free.txt");
    let cal = Calibration::X51V_DEFAULT;
    let map = |x, y| cal.to_screen(x, y, (480, 640));
    let mut f = Filter::new();
    let (mut landed, mut down) = (None::<u32>, None::<(u32, (u16, u16))>);
    let mut slow = Vec::new();
    let mut touches = 0;
    let mut seen: Vec<&str> = Vec::new();
    for line in text.lines() {
        seen.push(line);
        let v: Vec<&str> = line.split_whitespace().collect();
        let ms: u32 = v[1].parse().unwrap();
        let s = (v[2] != "-").then(|| {
            let n = |i: usize| v[i].parse::<u16>().unwrap();
            Sample {
                x: n(2),
                y: n(3),
                z1: n(4),
            }
        });
        if s.is_some_and(|s| s.z1 >= rp_touch_cal::Z_MIN) && landed.is_none() {
            landed = Some(ms);
        }
        match feed(&mut f, s, ms) {
            Pen::Down(x, y) => down = Some((ms, map(x, y))),
            Pen::Up(x, y) => {
                touches += 1;
                let (at, p) = down.expect("up without down");
                let after = at - landed.unwrap();
                if after > 45 {
                    slow.push(after);
                    eprintln!(
                        "late {after} ms:
  {}",
                        seen.join(
                            "
  "
                        )
                    );
                }
                seen.clear();
                let q = map(x, y);
                assert!(
                    p.0.abs_diff(q.0) < 41 && p.1.abs_diff(q.1) < 41,
                    "pressed {p:?}, released {q:?}"
                );
                landed = None;
                down = None;
            }
            _ => {}
        }
        if s.is_none_or(|s| s.z1 < rp_touch_cal::Z_MIN) && down.is_none() {
            landed = None;
        }
    }
    assert!(touches >= 24, "{touches} touches");
    // The program was busy redrawing during one touch (a 56 ms gap
    // between its samples): at most that one may be late.
    assert!(slow.len() <= 1, "late: {slow:?} ms");
}

/// Every recording, as the filter saw it: `(file, ms, sample, verdict)`.
///
/// The recorder logs a sample with no pressure only when it ends a
/// reported touch, so a touch that lifted before it was reported runs on
/// into the next one in the log; the filter saw them apart. A gap of more
/// than 30 ms between samples before anything was reported (the loop
/// samples every ~11 ms while down) is taken as that lift: with it, the
/// filter of 2026-10-13 replays the device's own verdicts exactly on the
/// GPU runs.
fn all_samples() -> Vec<(&'static str, u32, Option<Sample>, char)> {
    let files = [
        ("scripted", include_str!("data/session-2026-10-13.txt")),
        ("free", include_str!("data/session-2026-10-13-free.txt")),
        (
            "session3",
            include_str!("data/session-2026-10-13-session3.txt"),
        ),
        ("gpu2", include_str!("data/session-2026-10-14-gpu2.txt")),
        ("gpu3", include_str!("data/session-2026-10-14-gpu3.txt")),
        ("gpu4", include_str!("data/session-2026-10-14-gpu4.txt")),
        ("merge", include_str!("data/session-2026-10-14-merge.txt")),
    ];
    let mut out = Vec::new();
    for (name, text) in files {
        let (mut last, mut reported) = (None::<u32>, false);
        for line in text.lines() {
            let v: Vec<&str> = line.split_whitespace().collect();
            let ms: u32 = v[1].parse().unwrap();
            let verdict = v[6].chars().next().unwrap();
            let s = (v[2] != "-").then(|| {
                let n = |i: usize| v[i].parse::<u16>().unwrap();
                Sample {
                    x: n(2),
                    y: n(3),
                    z1: n(4),
                }
            });
            if s.is_some() && !reported && last.is_some_and(|t| ms - t > 30) {
                out.push((name, last.unwrap() + 1, None, 'n'));
            }
            reported = match verdict {
                'D' | 'M' | 'H' => true,
                'U' => false,
                _ => reported && s.is_some(),
            };
            last = s.map(|_| ms);
            out.push((name, ms, s, verdict));
        }
    }
    out
}

/// One touch replayed: when it landed, when and where it was pressed,
/// where it was released (screen pixels).
#[derive(Debug)]
struct Replayed {
    file: &'static str,
    landed: u32,
    down: Option<(u32, (u16, u16))>,
    up: Option<(u16, u16)>,
}

fn replay_all() -> Vec<Replayed> {
    let cal = Calibration::X51V_DEFAULT;
    let map = |x, y| cal.to_screen(x, y, (480, 640));
    let mut f = Filter::new();
    let mut out = Vec::new();
    let mut cur: Option<Replayed> = None;
    for (file, ms, s, _) in all_samples() {
        let pressed = s.is_some_and(|s| s.z1 >= rp_touch_cal::Z_MIN);
        if pressed && cur.is_none() {
            cur = Some(Replayed {
                file,
                landed: ms,
                down: None,
                up: None,
            });
        }
        let ev = feed(&mut f, s, ms);
        if let (Pen::Down(x, y), Some(t)) = (ev, cur.as_mut()) {
            t.down = Some((ms - t.landed, map(x, y)));
        }
        if !pressed && let Some(mut t) = cur.take() {
            if let Pen::Up(x, y) = ev {
                t.up = Some(map(x, y));
            }
            out.push(t);
        }
    }
    out
}

/// The 262 recorded touches (2026-10-13 and 14, seven sessions): each
/// must be pressed as soon as the rule of 2026-10-14 presses it, and no
/// press may land away from where the stylus came to rest. The numbers
/// are the replay's when that rule was adopted (docs/hw/touch.md: the
/// previous rule took a median of 22 ms, p90 33): a change that makes
/// taps slower, adds or loses taps, or makes presses jump fails here.
#[test]
fn every_recorded_touch_is_pressed_promptly_and_in_place() {
    let touches = replay_all();
    let pressed: Vec<&Replayed> = touches.iter().filter(|t| t.down.is_some()).collect();
    // 6 touches never steadied (brushes, a stylus bouncing off): no tap.
    assert_eq!(touches.len(), 262, "touches");
    assert_eq!(pressed.len(), 256, "taps (none new, none lost)");
    let mut after: Vec<u32> = pressed.iter().map(|t| t.down.unwrap().0).collect();
    after.sort_unstable();
    let at = |q: usize| after[(after.len() - 1) * q / 100];
    eprintln!(
        "landing to press: median {} ms, p90 {}, worst {}",
        at(50),
        at(90),
        at(100)
    );
    // Samples ~11 ms apart: most presses come on the second sample. The
    // seventh session ("merge", the rule's first device run, two screen
    // alignments) slid more on landing: 6 of its 31 taps pressed on the
    // second sample, its own median 22 ms; with it the median is 12.
    assert!(at(50) <= 12, "median {} ms", at(50));
    assert!(at(90) <= 23, "p90 {} ms", at(90));
    assert!(at(100) <= 45, "worst {} ms", at(100));
    // Press to release, in pixels (the larger axis). Five are deliberate
    // drags (up to 340 px); every tap stays within a few pixels.
    let jumps: Vec<(&str, u32, u16)> = pressed
        .iter()
        .filter_map(|t| {
            let (_, p) = t.down?;
            let q = t.up?;
            Some((t.file, t.landed, p.0.abs_diff(q.0).max(p.1.abs_diff(q.1))))
        })
        .filter(|j| j.2 > 20)
        .collect();
    assert!(
        jumps.len() <= 5,
        "pressed more than 20 px from release: {jumps:?}"
    );
}

/// The drags and swipes on the X51v (2026-10-30, two runs of the plane
/// path's Weather app, `data/session-2026-10-30-drags.txt`): every long
/// stroke follows the pen. The taps' rule alone (two samples within
/// `STABLE_WITHIN`, 95% of peak pressure) gave them 0-3 moves.
#[test]
fn the_owners_drags_follow_the_pen() {
    let text = include_str!("data/session-2026-10-30-drags.txt");
    let mut strokes: Vec<Touch> = Vec::new();
    let mut cur: Touch = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let ms: u32 = f[1].parse().unwrap();
        // A stroke ends where the pen leaves (no pressure, or under the
        // filter's contact floor: the log runs touches together).
        let p = (f[2] != "-").then(|| {
            let n = |i: usize| f[i].parse::<u16>().unwrap();
            Sample {
                x: n(2),
                y: n(3),
                z1: n(4),
            }
        });
        match p.filter(|p| p.z1 >= rp_touch_cal::Z_MIN) {
            Some(p) => cur.push((ms, Some(p))),
            None if !cur.is_empty() => {
                cur.push((ms, None));
                strokes.push(std::mem::take(&mut cur));
            }
            None => {}
        }
    }
    let mut long = 0;
    for (k, s) in strokes.iter().enumerate() {
        // Where the pen was pressing, first to last: samples at the drag
        // rule's pressure (the landing's and the lift's light ones out).
        let peak = s
            .iter()
            .filter_map(|&(_, p)| p)
            .map(|p| u32::from(p.z1))
            .max()
            .unwrap_or(0);
        let pressed: Vec<Sample> = s
            .iter()
            .filter_map(|&(_, p)| p)
            .filter(|p| u32::from(p.z1) * 256 >= rp_touch_cal::Z_HELD_DRAG * peak)
            .collect();
        if pressed.len() < 3 {
            continue;
        }
        // Where it started: the middle of the first three pressed samples
        // (a landing can read one wild position first: x 1,541 then 2,865).
        let mid = |a: u16, b: u16, c: u16| a.max(b).min(a.min(b).max(c));
        let (p0, p1, p2) = (pressed[0], pressed[1], pressed[2]);
        let first = &Sample {
            x: mid(p0.x, p1.x, p2.x),
            y: mid(p0.y, p1.y, p2.y),
            z1: p2.z1,
        };
        // Where it stopped: the last sample before the pressure collapses
        // into the lift (above a third of the peak: a slide eases off long
        // before it lifts, the owner's down to a third).
        let Some(last) = s
            .iter()
            .rev()
            .filter_map(|&(_, p)| p)
            .find(|p| u32::from(p.z1) * 3 > peak)
        else {
            continue;
        };
        let travel = first.x.abs_diff(last.x).max(first.y.abs_diff(last.y));
        if travel < 800 || pressed.len() < 10 {
            continue;
        }
        long += 1;
        let mut f = Filter::new();
        let (mut moves, mut at) = (0, None);
        let mut trace = String::new();
        for &(ms, p) in s {
            let v = feed(&mut f, p, ms);
            if let Some(p) = p {
                trace += &format!(" {},{},{}:{v:?}", p.x, p.y, p.z1);
            }
            match v {
                Pen::Move(x, y) => {
                    moves += 1;
                    at = Some((x, y));
                }
                Pen::Down(x, y) => at = Some((x, y)),
                _ => {}
            }
        }
        let (x, y) = at.unwrap_or_else(|| panic!("stroke {k}: never down"));
        assert!(
            moves >= 4,
            "stroke {k} (travel {travel}): only {moves} moves:{trace}"
        );
        let off = x.abs_diff(last.x).max(y.abs_diff(last.y));
        assert!(
            off <= 200,
            "stroke {k}: ended {off} raw from where the pen stopped:{trace}"
        );
    }
    assert!(long >= 20, "{long} long strokes recorded");
}

/// R841 (kit os-0041): how far a press that was meant still wanders, as
/// the filter reports it, from its press to every later position, screen
/// pixels (the larger axis): the measurement the tap/drag threshold is
/// fitted to.
fn still_wander() -> Vec<u16> {
    let cal = Calibration::X51V_DEFAULT;
    let map = |x, y| cal.to_screen(x, y, (480, 640));
    let mut f = Filter::new();
    let mut out = Vec::new();
    let mut cur: Option<((u16, u16), u16)> = None;
    for (_, ms, s, _) in all_samples() {
        let ev = feed(&mut f, s, ms);
        match ev {
            Pen::Down(x, y) => cur = Some((map(x, y), 0)),
            Pen::Move(x, y) | Pen::Hold(x, y) | Pen::Up(x, y) => {
                if let Some((p, w)) = cur.as_mut() {
                    let q = map(x, y);
                    *w = (*w).max(p.0.abs_diff(q.0).max(p.1.abs_diff(q.1)));
                }
                if matches!(ev, Pen::Up(..))
                    && let Some((_, w)) = cur.take()
                {
                    out.push(w);
                }
            }
            Pen::Nothing => {}
        }
    }
    out
}

/// The apps' and the shell's tap/drag threshold (`rp_app::scroll::DRAG_PX`),
/// fitted here: every scroller shares it.
const DRAG_PX: u16 = 28;

/// R841: of the 256 recorded presses, at most 2 wander past the shared
/// threshold (the textbook 8 px read 53 as swipes), and the deliberate
/// drags all pass it.
#[test]
fn a_still_press_wanders_this_far() {
    let mut w = still_wander();
    w.sort_unstable();
    let at = |q: usize| w[(w.len() - 1) * q / 100];
    eprintln!(
        "still presses: {} touches, wander median {} px, p90 {}, p98 {}; over 8: {}, over {DRAG_PX}: {}",
        w.len(),
        at(50),
        at(90),
        at(98),
        w.iter().filter(|&&v| v > 8).count(),
        w.iter().filter(|&&v| v > DRAG_PX).count(),
    );
    assert_eq!(w.len(), 256);
    let drags: Vec<u16> = w.iter().copied().filter(|&v| v > 40).collect();
    assert!(drags.iter().all(|&v| v >= 61), "{drags:?}");
    let still_past = w.iter().filter(|&&v| v > DRAG_PX && v <= 40).count();
    assert!(
        still_past <= 2,
        "{still_past} still presses past {DRAG_PX} px"
    );
}

/// The pen's thread's paces (rp-today, `image/pen.rs`): 5 ms, and 3 in a drag.
const SLOW: u32 = 5;
const FAST: u32 = 3;

/// Where each touch lifted, after the landing it began with.
type Ends = Vec<(u32, (u16, u16))>;

/// The owner's recorded strokes sampled again as the pen's thread would, every
/// `SLOW` ms and every `fast` in a drag: where the pen was in between is the
/// line between two recorded samples. `drop`: every so many samples one reads
/// empty; `phase`: how long after a landing its first sample is. The presses, the lifts, the positions, the ms spent dragging and
/// where each lift was.
fn resampled(fast: u32, drop: Option<u32>, phase: u32) -> (u32, u32, u32, u32, Ends) {
    let mut ups = Vec::new();
    let mut landed = 0;
    let (mut downs, mut lifts, mut n, mut drag_ms, mut taken) = (0, 0, 0, 0, 0);
    for file in [
        include_str!("data/session-2026-10-30-drags.txt"),
        include_str!("data/session-2026-10-31-weather.txt"),
    ] {
        let mut all: Vec<(u32, Option<Sample>)> = Vec::new();
        for line in file.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            let Some(ms) = f.get(1).and_then(|v| v.parse().ok()) else {
                continue;
            };
            let v = |i: usize| f.get(i).and_then(|v| v.parse::<u16>().ok());
            all.push((
                ms,
                v(2).zip(v(3))
                    .zip(v(4))
                    .map(|((x, y), z1)| Sample { x, y, z1 }),
            ));
        }
        let mut f = Filter::new();
        let mut t = all[0].0;
        let mut k = 0;
        while k + 1 < all.len() {
            if all[k + 1].0 <= t {
                k += 1;
                continue;
            }
            let ((t0, a), (t1, b)) = (all[k], all[k + 1]);
            // the pen's interrupt wakes the thread at each landing
            if a.is_none() && b.is_some() && !f.down() {
                t = t1 + phase;
                k += 1;
                landed = t1;
                continue;
            }
            // a pause between touches is jumped over, its empty samples given
            let s = match (a, b) {
                (Some(a), Some(b)) if t1 - t0 < 40 => {
                    let mix = |a: u16, b: u16| {
                        (u32::from(a) * (t1 - t) + u32::from(b) * (t - t0)) / (t1 - t0)
                    };
                    Some(Sample {
                        x: mix(a.x, b.x) as u16,
                        y: mix(a.y, b.y) as u16,
                        z1: mix(a.z1, b.z1) as u16,
                    })
                }
                (Some(a), None) if t == t0 => Some(a),
                _ => None,
            };
            taken += 1;
            let s = s.filter(|_| drop.is_none_or(|d| taken % d != 0));
            let was = f.dragging();
            match f.sample(s, t) {
                Pen::Down(..) => downs += 1,
                Pen::Up(x, y) => {
                    lifts += 1;
                    ups.push((landed, (x, y)));
                }
                Pen::Move(..) | Pen::Hold(..) if was => n += 1,
                _ => {}
            }
            let step = if f.dragging() { fast } else { SLOW };
            drag_ms += if f.dragging() { step } else { 0 };
            t += step;
        }
    }
    (downs, lifts, n, drag_ms, ups)
}

/// R1151: a drag sampled every 3 ms is the same strokes as at 5 ms, with more
/// positions a second than Windows Mobile's 234 (its 4 ms timer,
/// docs/hw/touch.md). Where in a landing the first sample falls changes how
/// some of the hurried touches read at any pace, so each pace is tried at five
/// places in it, with and without empty samples in between; the fast one breaks
/// no more strokes than the slow one's worst. (2 ms breaks more, and the
/// panel's settling alone takes 2.2. With one sample in 17 empty, far more than
/// any recording has, 3 ms read 505 touches in the five tries to 493.)
#[test]
fn a_drag_sampled_faster_is_the_same_strokes() {
    for drop in [None, Some(41)] {
        let at = |pace| -> Vec<_> { (0..5).map(|p| resampled(pace, drop, p)).collect() };
        let (slow, fast) = (at(SLOW), at(FAST));
        let lifts =
            |r: &[(u32, u32, u32, u32, Ends)]| -> Vec<u32> { r.iter().map(|r| r.1).collect() };
        let (a, b) = (lifts(&slow), lifts(&fast));
        assert!(
            b.iter().max() <= a.iter().max().map(|m| m + 2).as_ref()
                && b.iter().min() >= a.iter().min(),
            "drop {drop:?}: {a:?} touches every {SLOW} ms, {b:?} every {FAST}"
        );
        for r in &fast {
            let rate = r.2 * 1000 / r.3;
            assert!(rate > 290, "drop {drop:?}: {rate} positions a second");
        }
        // where the strokes end, those that lifted once at both paces: half
        // of them within what the filter calls the same place
        let ends = |a: &[_], b: &[_], shift: usize| -> u16 {
            let mut far: Vec<u16> = (0..a.len())
                .flat_map(|p| {
                    let (s, f): (&Ends, &Ends) = (&a[p], &b[(p + shift) % b.len()]);
                    let one = |v: &Ends, l| v.iter().filter(|u| u.0 == l).count() == 1;
                    s.iter()
                        .filter(|u| one(s, u.0) && one(f, u.0))
                        .filter_map(|(l, p)| {
                            let (_, q) = f.iter().find(|(m, _)| m == l)?;
                            Some(p.0.abs_diff(q.0).max(p.1.abs_diff(q.1)))
                        })
                        .collect::<Vec<_>>()
                })
                .collect();
            assert!(far.len() > 100);
            rp_touch_cal::median(&mut far)
        };
        let (s, f): (Vec<Ends>, Vec<Ends>) = (
            slow.into_iter().map(|r| r.4).collect(),
            fast.into_iter().map(|r| r.4).collect(),
        );
        // (10 and 12 raw, ~2 px; the slow pace a millisecond later: 7)
        let apart = ends(&s, &f, 0);
        assert!(
            apart <= rp_touch_cal::STABLE_WITHIN,
            "drop {drop:?}: the ends {apart} raw apart, {} by chance",
            ends(&s, &s, 1)
        );
    }
}

/// How many of the recorded taps, begun at ten places in its frame, a game
/// that looks once every 50 ms sees go down and up, and how late the lift is
/// at worst. `ends`: a look goes on until the touch is settled (what an old
/// program's stylus does since 2026-12-29); else a reading takes four looks.
fn seen_once_a_frame(ends: bool) -> (usize, usize, u32) {
    const FRAME: u32 = 50;
    let (mut seen, mut all, mut late) = (0, 0, 0);
    for touch in touches() {
        let (first, last) = (touch[0].0, touch[touch.len() - 1].0);
        for phase in (0..FRAME).step_by(5) {
            let at = |t: u32| {
                let k = touch.partition_point(|s| s.0 <= t);
                k.checked_sub(1).and_then(|k| touch[k].1)
            };
            let mut f = Filter::new();
            let (mut down, mut up) = (false, None);
            for look in 0..100 {
                let mut t = first - phase + look * FRAME;
                if !ends && look % 4 != 0 {
                    continue;
                }
                loop {
                    match f.sample(at(t), t) {
                        Pen::Down(..) => down = true,
                        Pen::Up(..) => up = up.or(Some(t)),
                        _ => {}
                    }
                    if !ends || !f.unsettled(t, 40) {
                        break;
                    }
                    t += 4;
                }
            }
            all += 1;
            seen += usize::from(down && up.is_some());
            late = late.max(up.map_or(0, |t| t.saturating_sub(last)));
        }
    }
    (seen, all, late)
}

#[test]
fn a_game_that_looks_once_a_frame_misses_no_tap() {
    let (old, new) = (seen_once_a_frame(false), seen_once_a_frame(true));
    eprintln!("seen, of, the lift late by ms: {old:?} before, {new:?} now");
    assert_eq!(new.0, new.1, "every tap");
    assert!(new.2 <= 60, "the lift by the next frame: {}", new.2);
    assert!(old.0 < new.0);
}
