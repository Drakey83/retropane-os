//! `emu-apps`' last part (`cargo xtask emu-lists` alone): each long list
//! dragged once its app's window has landed, and every one of its frames
//! told apart: by the 3D core, or by the 2D path and why.
//!
//! Its screens' walk never drags (each stop is compared with the PC's
//! model, which a list in flight can't be), so its rule "the 3D core
//! composed a list frame" sees openings, whose frames go by 2D on purpose,
//! and the few frames a tap makes. Here a made card has more people, songs
//! and films than a page holds, and the image is the motion replay's
//! (`RP_TODAY_REPLAY_REALTIME`): the stylus' samples at its own pace, every
//! movement logged with its rate and its worst frame.
//!
//! The emulator's engines and CPU take no time: a rate under its target
//! here is a wait in the pacing. How fast a list is, only the X51v says.

use super::card::Disk;
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_graphics::compose::Why;

/// The rows on the card of each list: a few pages.
const PEOPLE: usize = 60;
const SONGS: usize = 40;
const FILMS: usize = 9;

/// A list's frames, and its drags.
#[derive(Default, Debug, PartialEq, Eq)]
struct Tally {
    app: String,
    by_3d: u32,
    /// By the 2D path, per [`Why`].
    by_2d: [u32; Why::COUNT],
    /// Each movement's line from its kind on.
    moves: Vec<String>,
}

/// The run log's list frames, app by app.
///
/// The image writes a `3d list:` line with its totals at the first frame of
/// each stretch by 2D (a new reason, or after frames by the 3D core), and
/// every 256 frames: what two lines' totals differ by is the stretch
/// between them, all of the first's reason but the second's own frame.
fn tally(log: &str) -> Vec<Tally> {
    let mut all: Vec<Tally> = Vec::new();
    // (frames, by 2D, the last reason) at the last line
    let mut last = (0u32, 0u32, None::<usize>);
    // whose frames the open stretch are: the app as its line was written
    let mut open = 0usize;
    let num = |s: &str| s.split(' ').next().and_then(|n| n.parse::<u32>().ok());
    for l in log.lines() {
        if let Some(app) = l
            .strip_prefix("program: ")
            .and_then(|r| r.split_once(" started in "))
            .map(|(a, _)| a.trim())
        {
            all.push(Tally {
                app: app.to_string(),
                ..Tally::default()
            });
        } else if let Some(r) = l.strip_prefix("movement at ") {
            if let (Some(t), Some((_, line))) = (all.last_mut(), r.split_once(" ms ("))
                && line.contains("period median")
            {
                t.moves.push(line.to_string());
            }
        } else if let Some(r) = l.strip_prefix("3d list: ")
            && let Some(frames) = num(r)
        {
            if all.is_empty() {
                // (a list before any app: Today's own)
                all.push(Tally::default());
            }
            let now = all.len() - 1;
            // the closing line's totals, no new stretch
            let closing = r.contains(" by the 2D path:");
            let (skipped, why) = if closing {
                (r.split_once("composed, ").and_then(|(_, r)| num(r)), None)
            } else {
                (
                    r.split_once("; ").and_then(|(_, r)| num(r)),
                    r.split_once("(last Some(")
                        .and_then(|(_, r)| r.split(')').next()?.parse().ok()),
                )
            };
            let Some(skipped) = skipped else { continue };
            let (d3, d2) = (
                frames.saturating_sub(last.0),
                skipped.saturating_sub(last.1),
            );
            all[open].by_3d += d3;
            let own = u32::from(d2 > 0 && !closing);
            if let Some(w) = last.2.or(why).filter(|w| *w < Why::COUNT) {
                all[open].by_2d[w] += d2 - own;
            }
            if let Some(w) = why.filter(|w| *w < Why::COUNT) {
                all[now].by_2d[w] += own;
            }
            last = (frames, skipped, why.or(last.2));
            open = now;
        }
    }
    all
}

/// The list frames that went by 2D for another reason than those of a walk
/// that drags nothing: covered (a window's or a menu's edge over it), still,
/// an opening, its rows drawn while still first. `None`: none did.
pub(super) fn by_2d_unasked(log: &str) -> Option<String> {
    const FINE: [usize; 4] = [
        Why::Covered as usize,
        Why::Still as usize,
        Why::Depth as usize,
        Why::Cold as usize,
    ];
    let odd: Vec<String> = tally(log)
        .iter()
        .flat_map(|t| {
            (0..Why::COUNT)
                .filter(|w| !FINE.contains(w) && t.by_2d[*w] > 0)
                .map(|w| format!("{} frames in {:?}: {}", t.by_2d[w], t.app, Why::NAMES[w]))
        })
        .collect();
    (!odd.is_empty()).then(|| odd.join("; "))
}

/// Whether `t`'s dragged list never reached the 3D core. Videos' two rows
/// under its film are drawn by the app: no list the core is asked for.
fn never_3d(t: &Tally) -> bool {
    t.by_3d == 0 && (t.app != "Videos" || t.by_2d.iter().any(|n| *n > 0))
}

/// The card: the apps' (their programs, the clock, the icons) with the
/// rows of each list on it.
fn made_card(root: &Path) -> Result<Vec<u8>, String> {
    use rp_pim::store::{Kind, Store, tag};
    let release = crate::arm_release(root);
    let (mut disk, start) = super::apps::card(&release, 64 << 20)?;
    let (files, _) = rp_today::organiser::find(&mut disk, start, &mut vec![0; 32 * 1024])
        .map_err(|e| format!("lists: the organiser's files: {e}"))?;
    let mut store = Store::new(vec![0u8; rp_pim::store::MEMORY].leak());
    store.load_start(None);
    const FIRST: [&str; 10] = [
        "Ada", "Ben", "Clara", "Dev", "Elin", "Farid", "Greta", "Hugo", "Ines", "Jonas",
    ];
    const LAST: [&str; 6] = ["Abbott", "Garcia", "Kim", "Novak", "Singh", "Young"];
    for k in 0..PEOPLE {
        let mobile = format!("(555) 555-{:04}", 100 + k);
        store
            .put(
                Kind::Contact,
                None,
                &[
                    (tag::FIRST, FIRST[k % 10].as_bytes()),
                    (tag::LAST, LAST[k / 10].as_bytes()),
                    (tag::MOBILE, mobile.as_bytes()),
                ],
            )
            .map_err(|e| format!("lists: a person not kept: {e:?}"))?;
    }
    while store.dirty() {
        if rp_today::organiser::save(&mut disk, &files, &mut store, 64).1 {
            return Err("lists: the people not written to the card".into());
        }
    }
    let Disk(img) = disk;
    let mut vol = rp_fat::AnyVolume::mount(Disk(img), start)
        .map_err(|e| format!("lists: the card: {}", e.name()))?;
    let mut put = |path: &str, data: &[u8]| {
        vol.put(path, data, &mut vec![0u8; 64 * 1024])
            .map_err(|e| format!("lists: {path}: {}", e.name()))
    };
    let art = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");
    for k in 0..SONGS {
        let album = ["Blue Hour", "Harbor", "Lanterns", "Night Train"][k % 4];
        put(
            &format!("Music/Song {k:02}.mp3"),
            &super::happy::song_long(album, k + 1, art, 1),
        )?;
    }
    // Videos, where this branch has the app: its engine, Music's decoders
    // and the films (`emu-videos`' own way)
    let film = root.join("services/video/testdata/small.avi");
    if rp_today::program::PROGRAMS
        .iter()
        .any(|(n, _)| *n == "Videos")
    {
        for (krate, stem) in [("rp-film-program", "FLMPR"), ("rp-decode", "DCMUS")] {
            let pe = release.join(format!("{krate}.pe"));
            let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
            for (part, data) in super::apps::card_parts(stem, &bytes) {
                put(&part, &data)?;
            }
        }
        let film = std::fs::read(&film).map_err(|e| format!("{}: {e}", film.display()))?;
        for k in 0..FILMS {
            put(&format!("Films/Film {k:02}.avi"), &film)?;
        }
    }
    Ok(vol.device().0.clone())
}

/// Each list's strokes: slow up and down, flicked up and down.
const STROKES: usize = 4;

/// A flick's pen is down 84 ms: a movement this long glided on.
const GLIDES_MS: u32 = 200;

/// How long a movement's line says it lasted.
fn ms_of(line: &str) -> Option<u32> {
    let (_, r) = line.split_once(" frames in ")?;
    r.split_once(" ms")?.0.parse().ok()
}

/// `cargo xtask emu-lists`, and `emu-apps`' last part.
pub fn lists(root: &Path) -> Result<(), String> {
    // a build with the 2D lists asked for composes none
    if std::env::var_os("RP_TODAY_LIST_2D").is_some() {
        return Ok(());
    }
    let taps = "target/lists-taps.txt";
    let apps = crate::lookcheck::lists_recording(root, taps)?;
    let bin = variant_image_envs(
        root,
        "rp-today",
        &[
            ("RP_TODAY_REPLAY", "1"),
            ("RP_TODAY_REPLAY_FILE", taps),
            ("RP_TODAY_REPLAY_GAP_MS", "12000"),
            ("RP_TODAY_REPLAY_REALTIME", "1"),
            // (Videos' film: the emulator has no decoder chip)
            ("RP_TODAY_FILM_TWIN", "1"),
        ],
    )?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let sd = scratch(root, "lists-card.img")?;
    std::fs::write(&sd, made_card(root)?).map_err(|e| format!("{}: {e}", sd.display()))?;
    let exe = super::memo::host_exe()?;
    let Some(memo) = super::memo::run(root, "lists", &[&loader, &bin, &sd], &[&exe])? else {
        return Ok(());
    };
    let kept = scratch(root, "lists-runlog.txt")?;
    let out = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &["-icount", "shift=1"],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(1800),
        },
    )
    .inspect_err(|e| {
        let _ = std::fs::write(&kept, e);
    })?;
    let log = out
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("lists: the image never came back to the loader")?;
    std::fs::write(&kept, log).map_err(|e| format!("{}: {e}", kept.display()))?;
    if crashed(log) || log.contains("did not return") {
        return Err(format!(
            "lists: the image didn't return cleanly (log {})",
            kept.display()
        ));
    }
    let all = tally(log);
    for t in &all {
        eprintln!("    {}: {} list frames by the 3D core", t.app, t.by_3d);
        for (n, why) in t.by_2d.iter().zip(Why::NAMES).filter(|(n, _)| **n > 0) {
            eprintln!("      {n} by 2D: {why}");
        }
        for m in &t.moves {
            eprintln!("      {}", m.split("; queue to flip").next().unwrap_or(m));
        }
    }
    // (all that is wrong said at once: a run is 15 minutes)
    let mut wrong = Vec::new();
    for app in apps {
        let Some(t) = all.iter().find(|t| t.app == app) else {
            wrong.push(format!("the log never names {app}"));
            continue;
        };
        // a stroke that moves nothing proves nothing: one that began on
        // the bar under Music's rows passed for a drag until this counted
        let moved = t.moves.iter().filter(|m| m.contains("finger)")).count();
        if moved < STROKES {
            wrong.push(format!(
                "{moved} of {app}'s {STROKES} strokes moved its list"
            ));
        }
        // nor does a list too short to scroll, only stretched and let back:
        // a flick up a long one glides on after the pen has left (Music's
        // Artists, one on this card, was dragged for its Songs)
        let up = t.moves.iter().filter(|m| m.starts_with("finger)")).nth(2);
        if up.is_some_and(|m| ms_of(m).is_none_or(|ms| ms < GLIDES_MS)) {
            wrong.push(format!("{app}'s list didn't glide when flicked"));
        }
        if never_3d(t) {
            wrong.push(format!(
                "no frame of {app}'s list was composed by the 3D core"
            ));
        }
        // never for room (R559): those reasons are 7 and 10 to 19
        for w in (0..Why::COUNT)
            .filter(|&w| (w == Why::Memory as usize || (10..=19).contains(&w)) && t.by_2d[w] > 0)
        {
            wrong.push(format!(
                "{app}'s list went by the 2D path for want of room, {} frames: {}",
                t.by_2d[w],
                Why::NAMES[w]
            ));
        }
    }
    if !wrong.is_empty() {
        return Err(format!(
            "lists: {} (log {})",
            wrong.join("; "),
            kept.display()
        ));
    }
    eprintln!("    lists OK (log {})", kept.display());
    memo.passed();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_list_s_frames_are_told_apart_by_reason() {
        let log = "3d list: 0 frames, 0 rows drawn, tiles (x) [0]; 1 by 2D (last Some(20))\n\
            program: Contacts started in 28 us; more\n\
            3d list: 0 frames, 0 rows drawn, tiles (x) [0]; 2 by 2D (last Some(5))\n\
            3d list: 0 frames, 0 rows drawn, tiles (x) [0]; 6 by 2D (last Some(20))\n\
            3d list: 1 frames, 9 rows drawn, tiles (x) [0]; 23 by 2D (last Some(20)); renders 1\n\
            movement at 900 ms (finger): 40 frames in 640 ms, period median 16000 us (~62.5 fps), worst 17000 us; CPU median 1 us\n\
            movement at 900 ms: between frames (R777): asleep 1 us\n\
            3d list: 41 frames, 90 rows drawn, tiles (x) [0]; 24 by 2D (last Some(21))\n\
            program: Music started in 30 us\n\
            3d list: 41 frames, 90 rows drawn, tiles (x) [0]; 27 by 2D (last Some(5))\n\
            3d list: 50 frames composed, 30 by the 2D path: covered 1,\n";
        let t = tally(log);
        // (before any app: Today's own)
        assert_eq!((t.len(), t[0].app.as_str()), (3, ""));
        let t = &t[1..];
        let by = |t: &Tally| {
            t.by_2d
                .iter()
                .copied()
                .enumerate()
                .filter(|(_, n)| *n > 0)
                .collect::<Vec<_>>()
        };
        assert_eq!((t[0].app.as_str(), t[0].by_3d), ("Contacts", 41));
        assert_eq!(by(&t[0]), [(5, 4), (20, 18), (21, 3)]);
        assert_eq!(t[0].moves.len(), 1);
        assert!(t[0].moves[0].starts_with("finger)"));
        assert_eq!(ms_of(&t[0].moves[0]), Some(640));
        assert_eq!((t[1].app.as_str(), t[1].by_3d), ("Music", 9));
        assert_eq!(by(&t[1]), [(5, 4)]);
        assert_eq!(by_2d_unasked(log), None);
        // one frame for want of a scene, its line not the last: said
        let odd = log.replacen("6 by 2D (last Some(20))", "6 by 2D (last Some(12))", 1);
        assert!(by_2d_unasked(&odd).is_some_and(|w| w.contains("\"Contacts\": no room (scene)")));
    }

    #[test]
    fn a_dragged_list_with_no_3d_frame_fails() {
        let t = |app: &str, by_3d, covered| {
            let mut t = Tally {
                app: app.into(),
                by_3d,
                ..Tally::default()
            };
            t.by_2d[Why::Covered as usize] = covered;
            t
        };
        assert!(never_3d(&t("Contacts", 0, 9)));
        // no list frame of either kind: nothing was looked at
        assert!(never_3d(&t("Contacts", 0, 0)));
        assert!(!never_3d(&t("Contacts", 1, 9)));
        assert!(!never_3d(&t("Videos", 0, 0)));
        assert!(never_3d(&t("Videos", 0, 1)));
    }
}
