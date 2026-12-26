//! `cargo xtask emu-typing` (R1140): the one typing field as the OS draws
//! it, typed into on its own on-screen keyboard: Songs' search, a contact's
//! first name and a note's title, in both looks. Each step's screen is kept
//! (`target/emulator/apps-typing-*.ppm`).
//!
//! Iterate: the textbook check compares each screen with a picture kept by
//! hand, stale at the next change of look; ours asks what must hold on any
//! look: letters appear where they are typed, the page's marks at its top
//! and foot stay while the keyboard is up, and the foot comes back the same
//! once it is away.

use super::apps::{Hands, tap};
use super::game::ram_log;
use super::happy::{at_rest, card, music_opened, song_long};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_draw::Rect;
use rp_shell::{Input, Key};

const COVER: &[u8] = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");
/// The bars' marks: the three dots' key at the top, the keyboard's mark in
/// the middle of the foot.
const FOOT: Rect = Rect::new(200, 604, 80, 34);

/// Where a note's title is typed.
const TITLE: Rect = Rect::new(60, 60, 60, 16);

/// Where the on-screen keyboard has the letter `c` (`rp_shell::keyboard`:
/// three rows of ten, nine and seven, the space under them).
fn key_at(c: u8) -> Rect {
    let mid = |x: usize, y: u16| Rect::new(x as u16 - 3, y, 6, 8);
    for (row, x0, step, y) in [
        (&b"qwertyuiop"[..], 6 + 21, 47, 469),
        (b"asdfghjkl", 28 + 21, 47, 503),
        (b"zxcvbnm", 70 + 22, 49, 537),
    ] {
        if let Some(k) = row.iter().position(|&k| k == c) {
            return mid(x0 + k * step, y);
        }
    }
    mid(220, 571)
}

/// The pixels of `r` two screens differ in.
fn differ_in(a: &[u8], b: &[u8], r: Rect) -> usize {
    (r.y..r.bottom())
        .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let i = (usize::from(y) * rp_today::W + usize::from(x)) * 3;
            a[i..i + 3] != b[i..i + 3]
        })
        .count()
}

/// Whether `r` has a mark on it: pixels far from its commonest shade.
fn marked(rgb: &[u8], r: Rect) -> bool {
    let shade = |x: u16, y: u16| {
        let i = (usize::from(y) * rp_today::W + usize::from(x)) * 3;
        rgb[i..i + 3].iter().map(|&v| i32::from(v)).sum::<i32>()
    };
    let mut all: Vec<i32> = (r.y..r.bottom())
        .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
        .map(|(x, y)| shade(x, y))
        .collect();
    all.sort_unstable();
    let mid = all[all.len() / 2];
    all.iter().filter(|&&v| (v - mid).abs() > 180).count() > 20
}

/// The walk.
pub fn typing(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, "typing-card.img")?;
    card(
        root,
        &sd,
        &[
            ("Music/A1.mp3", song_long("Blue Hour", 1, COVER, 4)),
            ("Music/B1.mp3", song_long("Harbor", 1, COVER, 4)),
        ],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let log = std::cell::RefCell::new(String::new());
    let walk = || -> Result<(), String> {
        at_rest(&hands, "typing-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        for look in ["light", "dark"] {
            // The look, by the shade's own switch.
            // (the clock opens it, at its bar's end; the speaker beside the
            // battery moves with the clock's digits)
            let bar = rp_shell::shade::BAR;
            hands.play(
                &mut qmp,
                &tap(Rect::new(bar.right() - 50, bar.y + 8, 20, 20)),
            )?;
            hands.hold(1500)?;
            let key = rp_shell::shade::segment(u8::from(look == "dark"));
            hands.play(&mut qmp, &tap(key))?;
            hands.hold(2500)?;
            hands.dump(&format!("typing-{look}-shade"))?;
            hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
            hands.hold(2500)?;
            hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
            hands.hold(2500)?;
            at_rest(&hands, &format!("typing-{look}-today"))?;
            let types =
                |qmp: &mut crate::screen::Qmp, page: &str, words: &[u8]| -> Result<(), String> {
                    let before = hands.dump(&format!("typing-{look}-{page}-empty"))?;
                    for &c in words {
                        hands.play(qmp, &tap(key_at(c)))?;
                    }
                    hands.hold(800)?;
                    let typed = hands.dump(&format!("typing-{look}-{page}"))?;
                    let n = differ_in(&typed, &before, Rect::new(0, 40, 480, 350));
                    eprintln!("    typing: {look} {page}: {n} pixels of the page changed");
                    if n < 200 {
                        return Err(format!("typing: {look} {page}: no letters came"));
                    }
                    if !marked(&typed, FOOT) {
                        return Err(format!(
                            "typing: {look} {page}: the keyboard's mark is gone"
                        ));
                    }
                    Ok(())
                };
            // Songs' search.
            music_opened(&hands, &mut qmp)?;
            hands.play(&mut qmp, &tap(rp_app_music::library::tab_rect(1)))?;
            hands.hold(3000)?;
            hands.dump(&format!("typing-{look}-songs-list"))?;
            hands.play(&mut qmp, &tap(rp_app_music::library::FIND))?;
            hands.hold(2000)?;
            types(&mut qmp, "songs", b"harbor")?;
            // The keyboard away, and the search let go by its X, where the
            // next look's visit finds its key.
            hands.play(&mut qmp, &tap(Rect::new(400, 567, 40, 10)))?;
            hands.hold(2000)?;
            hands.play(&mut qmp, &tap(rp_app_music::library::FIND))?;
            hands.hold(1500)?;
            hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
            hands.hold(2500)?;
            // A new contact's first name.
            hands.play(&mut qmp, &[Input::Key(Key::Contacts)])?;
            hands.hold(4000)?;
            hands.play(&mut qmp, &tap(Rect::new(360, 606, 80, 28)))?;
            hands.hold(2500)?;
            types(&mut qmp, "contact", b"ada")?;
            // Past the field's room (a name keeps 128 letters, the search
            // 24, which fit): its first letters fade.
            types(
                &mut qmp,
                "contact-long",
                b" lights by the northern shore road",
            )?;
            hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
            hands.hold(2500)?;
            // A note's title.
            hands.play(&mut qmp, &[Input::Key(Key::Record)])?;
            hands.hold(4000)?;
            let page = hands.dump(&format!("typing-{look}-note-page"))?;
            hands.play(&mut qmp, &tap(TITLE))?;
            hands.hold(2000)?;
            types(&mut qmp, "note", b"boat jobs")?;
            // The keyboard away (its Done): the foot whole again.
            hands.play(&mut qmp, &tap(Rect::new(400, 567, 40, 10)))?;
            hands.hold(2000)?;
            let after = hands.dump(&format!("typing-{look}-note-done"))?;
            let left = differ_in(&page, &after, Rect::new(0, 400, 480, 190));
            if left > 200 {
                return Err(format!(
                    "typing: {look}: the keyboard put away, {left} pixels of the note's foot not as before"
                ));
            }
            hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
            hands.hold(2500)?;
        }
        Ok(())
    };
    let run = || -> Result<(), String> {
        let done = walk();
        if let Ok(text) = ram_log(root, hands.wsl) {
            *log.borrow_mut() = text;
        }
        done
    };
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: "OS: starting from the card",
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &["-icount", "shift=0"],
            input: None,
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(1800),
        },
    );
    let log = log.into_inner();
    let kept = scratch(root, "typing-runlog.txt")?;
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran?;
    if crashed(&log) {
        return Err(format!("typing: the image crashed:{log}"));
    }
    eprintln!(
        "    typing OK: letters, marks and foot on three pages in both looks (target/emulator/apps-typing-*.ppm)"
    );
    Ok(())
}
