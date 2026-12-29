//! `cargo xtask emu-typing` (R1140): the one typing field as the OS draws
//! it, typed into on its own on-screen keyboard in its three sizes, by the
//! stylus, a held letter and the D-pad: Songs' search, a contact's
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
use rp_app::system::KeySize;
use rp_draw::Rect;
use rp_shell::{Input, Key, key_map};

const COVER: &[u8] = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");
/// The bars' marks: the three dots' key at the top, the keyboard's mark in
/// the middle of the foot.
const FOOT: Rect = Rect::new(200, 604, 80, 34);

/// Where a note's title is typed.
const TITLE: Rect = Rect::new(60, 60, 60, 16);

/// The middle of the key that types `c` (its own layout says where, so the
/// check moves with the keys).
fn key_at(size: KeySize, c: u8) -> Result<Rect, String> {
    let r = key_map::key_at(size, c).ok_or(format!("typing: no key types {:?}", c as char))?;
    Ok(Rect::new(r.x + r.w / 2 - 3, r.y + r.h / 2 - 4, 6, 8))
}

/// The keyboard's size put in the card's settings.
fn sized(sd: &Path, size: KeySize) -> Result<(), String> {
    let bytes = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut disk = Disk(bytes);
    let mut work = vec![0u8; 64 * 1024];
    let start = rp_fat::format::PARTITION_START;
    let (mut kept, _) = rp_today::syscard::open(&mut disk, start, &mut work, 0)
        .map_err(|e| format!("typing: the card's settings file: {e}"))?;
    let sys = rp_app::system::System {
        keys: size,
        ..rp_app::system::System::DEFAULT
    };
    rp_today::syscard::save(&mut disk, &mut kept, &sys, &rp_today::syscard::Desk::NONE)
        .map_err(|e| format!("typing: the card's settings: {e}"))?;
    std::fs::write(sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))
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

/// How much of the page over the keyboard two screens differ in, down to
/// the keys: a list's text bar stands right on them, and a page read down to
/// row 350 missed what was typed there (2026-12-26).
fn typed_in(size: KeySize, a: &[u8], b: &[u8]) -> usize {
    differ_in(a, b, Rect::new(0, 40, 480, key_map::top(size) - 4 - 40))
}

/// How much of the keyboard two screens differ in.
fn keys_in(size: KeySize, a: &[u8], b: &[u8]) -> usize {
    let top = key_map::top(size);
    differ_in(a, b, Rect::new(0, top, 480, 600 - top))
}

/// E held until its choices come up, then lifted: the lit one is typed.
fn held(
    hands: &Hands,
    qmp: &mut crate::screen::Qmp,
    size: KeySize,
    name: &str,
) -> Result<(), String> {
    let before = hands.dump(&format!("{name}-hold-before"))?;
    let e = key_at(size, b'e')?;
    let (x, y) = (e.x + 3, e.y + 4);
    hands.play(qmp, &[Input::PenDown { x, y }])?;
    hands.hold(1500)?;
    let up = hands.dump(&format!("{name}-hold"))?;
    // more than one key pressed
    let shown = choices_in(size, &up, &before);
    hands.play(qmp, &[Input::PenUp { x, y }])?;
    hands.hold(1500)?;
    let after = hands.dump(&format!("{name}-hold-typed"))?;
    let typed = typed_in(size, &after, &before);
    eprintln!("    typing: {name}: E held, {shown} pixels of choices, {typed} typed");
    if shown < 4000 || typed < 30 {
        return Err(format!(
            "typing: {name}: a held E gave no choices or no letter"
        ));
    }
    Ok(())
}

/// The bar's keyboard button held and slid along to the next size, then
/// held, let go and the first size tapped: the keys change and come back,
/// what is typed stays.
fn resized(
    hands: &Hands,
    qmp: &mut crate::screen::Qmp,
    size: KeySize,
    name: &str,
) -> Result<(), String> {
    use crate::typing::{BUTTON, size_key};
    let (x, y) = BUTTON;
    let keys = Rect::new(0, 392, 480, 208);
    let page = Rect::new(0, 40, 480, 310);
    let before = hands.dump(&format!("{name}-size-before"))?;
    let (to, home) = (size_key((size as usize + 1) % 3), size_key(size as usize));
    hands.play(qmp, &[Input::PenDown { x, y }])?;
    hands.hold(1500)?;
    let up = hands.dump(&format!("{name}-size-held"))?;
    hands.play(
        qmp,
        &[
            Input::PenMove { x: to.0, y: to.1 },
            Input::PenUp { x: to.0, y: to.1 },
        ],
    )?;
    hands.hold(1500)?;
    let other = hands.dump(&format!("{name}-size-next"))?;
    hands.play(qmp, &[Input::PenDown { x, y }])?;
    hands.hold(1500)?;
    hands.play(qmp, &[Input::PenUp { x, y }])?;
    hands.hold(500)?;
    hands.play(qmp, &tap(Rect::new(home.0 - 4, home.1 - 4, 8, 8)))?;
    hands.hold(1500)?;
    let after = hands.dump(&format!("{name}-size-back"))?;
    let shown = differ_in(&up, &before, Rect::new(102, 542, 276, 52));
    let changed = differ_in(&other, &before, keys);
    let back = differ_in(&after, &before, keys);
    // (the cursor doesn't blink: the page is still)
    let moved = differ_in(&other, &before, page) + differ_in(&after, &before, page);
    eprintln!(
        "    typing: {name}: the button held, {shown} pixels of sizes; the keys {changed} changed, {back} not back; the page {moved}"
    );
    if shown < 2000 || changed < 10_000 || back > 200 || moved > 200 {
        return Err(format!("typing: {name}: the keyboard's size not switched"));
    }
    Ok(())
}

/// How much of a held letter's choices two screens differ in: over E's key,
/// which in Large is the first row, so they stand over the page's foot.
fn choices_in(size: KeySize, a: &[u8], b: &[u8]) -> usize {
    let top = key_map::top(size) - 60;
    differ_in(a, b, Rect::new(0, top, 480, 600 - top))
}

/// The centre held on E's key (the D-pad's light on `from`'s): its accents
/// come up, Right goes to the next, the centre types it over the plain E.
/// Then DEL, and the same again, `RP_TYPING_HELD` times over (one, unless
/// said). The one step here where a button's own time matters: each screen
/// is waited for, up to 10 s of the image's own clock.
fn enter_held(
    hands: &Hands,
    qmp: &mut crate::screen::Qmp,
    size: KeySize,
    name: &str,
    from: u8,
) -> Result<(), String> {
    let times = std::env::var("RP_TYPING_HELD")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1);
    let go = |qmp: &mut crate::screen::Qmp, from: u8, to: u8| -> Result<(), String> {
        let mut way = Vec::new();
        if !key_map::walk(size, Some(from), to, &mut |k| way.push(Input::Key(k))) {
            return Err(format!("typing: {name}: no way from {from} to {to}"));
        }
        hands.play(qmp, &way)
    };
    let until = |shot: &str, good: &dyn Fn(&[u8]) -> bool| -> Result<(Vec<u8>, bool), String> {
        let mut now = Vec::new();
        for _ in 0..50 {
            hands.hold(200)?;
            now = hands.dump(&format!("{name}-{shot}"))?;
            if good(&now) {
                return Ok((now, true));
            }
        }
        Ok((now, false))
    };
    go(qmp, from, b'e')?;
    hands.hold(800)?;
    let before = hands.dump(&format!("{name}-enter-held-before"))?;
    let mut lost = 0;
    for n in 1..=times {
        qmp.key("ret", true)?;
        // more than E's own key pressed
        let (up, shown) = until("enter-held", &|s| choices_in(size, s, &before) > 4000)?;
        qmp.key("ret", false)?;
        hands.hold(500)?;
        if !shown {
            return Err(format!(
                "typing: {name}: {n}: the centre held on E, no choices"
            ));
        }
        hands.play(qmp, &[Input::Key(Key::Right), Input::Key(Key::Enter)])?;
        // the choices away, and in the field neither nothing nor the plain
        // E it had while they were up
        let (after, typed) = until("enter-held-typed", &|s| {
            keys_in(size, s, &before) == 0
                && typed_in(size, s, &before) >= 30
                && typed_in(size, s, &up) >= 4
        })?;
        eprintln!(
            "    typing: {name}: enter_held {n}: {} pixels typed, {} unlike the plain E, {} left over",
            typed_in(size, &after, &before),
            typed_in(size, &after, &up),
            keys_in(size, &after, &before)
        );
        if !typed {
            lost += 1;
            let _ = hands.dump(&format!("{name}-enter-held-lost-{n}"));
        }
        if times > 1 {
            go(qmp, b'e', 8)?;
            hands.play(qmp, &[Input::Key(Key::Enter)])?;
            go(qmp, 8, b'e')?;
            let (_, back) = until("enter-held-back", &|s| {
                typed_in(size, s, &before) == 0 && keys_in(size, s, &before) == 0
            })?;
            if !back {
                return Err(format!(
                    "typing: {name}: {n}: DEL didn't bring the field back"
                ));
            }
        }
    }
    eprintln!(
        "    typing: {name}: enter_held: {} of {times} typed",
        times - lost
    );
    if lost > 0 {
        return Err(format!(
            "typing: {name}: the held centre's choice not typed, or its choices left up, {lost} of {times}"
        ));
    }
    Ok(())
}

/// Three letters by the D-pad alone: the centre on the field, or Down
/// past the page's own, until its light is on the keyboard's first key, the arrows to each letter, Enter.
fn by_d_pad(
    hands: &Hands,
    qmp: &mut crate::screen::Qmp,
    size: KeySize,
    name: &str,
) -> Result<(), String> {
    let home = key_map::home(size);
    let mut last = hands.dump(&format!("{name}-pad-before"))?;
    let mut there = false;
    for i in 0..12 {
        let k = if i == 0 { Key::Enter } else { Key::Down };
        hands.play(qmp, &[Input::Key(k)])?;
        hands.hold(800)?;
        let now = hands.dump(&format!("{name}-pad-down"))?;
        there = differ_in(&now, &last, home) > 60;
        last = now;
        if there {
            break;
        }
    }
    if !there {
        return Err(format!("typing: {name}: Down never came to the keyboard"));
    }
    let mut from = None;
    for c in *b"sea" {
        let mut keys = Vec::new();
        if !key_map::walk(size, from, c, &mut |k| keys.push(Input::Key(k))) {
            return Err(format!("typing: {name}: no way to {:?}", c as char));
        }
        keys.push(Input::Key(Key::Enter));
        hands.play(qmp, &keys)?;
        from = Some(c);
    }
    hands.hold(800)?;
    let after = hands.dump(&format!("{name}-pad"))?;
    let typed = typed_in(size, &after, &last);
    eprintln!("    typing: {name}: by the D-pad, {typed} pixels of the page changed");
    if typed < 100 {
        return Err(format!("typing: {name}: the D-pad typed nothing"));
    }
    enter_held(hands, qmp, size, name, b'a')
}

/// The walk, once in each of the keyboard's sizes (`RP_TYPING_SIZE=<n>`:
/// that one alone, 0 Small, 1 Medium, 2 Large; `RP_TYPING_LOOK=dark`: that
/// look alone).
pub fn typing(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let one = std::env::var("RP_TYPING_SIZE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok());
    for (i, size) in KeySize::ALL.into_iter().enumerate() {
        if one.is_none_or(|n| n == i) {
            walk_in(root, size)?;
        }
    }
    Ok(())
}

/// The walk with the keyboard in `size`.
fn walk_in(root: &Path, size: KeySize) -> Result<(), String> {
    let named = String::from_utf8_lossy(size.name()).to_lowercase();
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
    sized(&sd, size)?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let log = std::cell::RefCell::new(String::new());
    let walk = || -> Result<(), String> {
        at_rest(&hands, &format!("typing-{named}-today"))?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let only = std::env::var("RP_TYPING_LOOK").ok();
        for look in ["light", "dark"] {
            if only.as_deref().is_some_and(|o| o != look) {
                continue;
            }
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
            hands.dump(&format!("typing-{named}-{look}-shade"))?;
            hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
            hands.hold(2500)?;
            hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
            hands.hold(2500)?;
            at_rest(&hands, &format!("typing-{named}-{look}-today"))?;
            let types =
                |qmp: &mut crate::screen::Qmp, page: &str, words: &[u8]| -> Result<(), String> {
                    let before = hands.dump(&format!("typing-{named}-{look}-{page}-empty"))?;
                    for &c in words {
                        hands.play(qmp, &tap(key_at(size, c)?))?;
                    }
                    hands.hold(800)?;
                    let typed = hands.dump(&format!("typing-{named}-{look}-{page}"))?;
                    let n = differ_in(&typed, &before, Rect::new(0, 40, 480, 350));
                    eprintln!("    typing: {named} {look} {page}: {n} pixels of the page changed");
                    if n < 200 {
                        return Err(format!("typing: {named} {look} {page}: no letters came"));
                    }
                    if !marked(&typed, FOOT) {
                        return Err(format!(
                            "typing: {named} {look} {page}: the keyboard's mark is gone"
                        ));
                    }
                    Ok(())
                };
            // Songs' search.
            music_opened(&hands, &mut qmp)?;
            hands.play(&mut qmp, &tap(rp_app_music::library::tab_rect(1)))?;
            hands.hold(3000)?;
            hands.dump(&format!("typing-{named}-{look}-songs-list"))?;
            hands.play(&mut qmp, &tap(rp_app_music::library::FIND))?;
            hands.hold(2000)?;
            types(&mut qmp, "songs", b"harbor")?;
            by_d_pad(&hands, &mut qmp, size, &format!("typing-{named}-{look}"))?;
            // The keyboard away, and the search let go by its X, where the
            // next look's visit finds its key.
            hands.play(&mut qmp, &tap(key_at(size, b'\n')?))?;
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
            held(&hands, &mut qmp, size, &format!("typing-{named}-{look}"))?;
            resized(&hands, &mut qmp, size, &format!("typing-{named}-{look}"))?;
            // Past the field's room (a name keeps 128 letters, the search
            // 24, which fit): its first letters fade.
            types(
                &mut qmp,
                "contact-long",
                b" lights by the northern shore road",
            )?;
            // Saved: left open, the next look's visit comes back to it, and
            // its New is this Save.
            hands.play(&mut qmp, &tap(Rect::new(360, 606, 80, 28)))?;
            hands.hold(2500)?;
            hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
            hands.hold(2500)?;
            // (Large and Medium lay the same pages under the same keys)
            if size != KeySize::Small {
                continue;
            }
            // A note's title.
            hands.play(&mut qmp, &[Input::Key(Key::Record)])?;
            hands.hold(4000)?;
            let page = hands.dump(&format!("typing-{named}-{look}-note-page"))?;
            hands.play(&mut qmp, &tap(TITLE))?;
            hands.hold(2000)?;
            types(&mut qmp, "note", b"boat jobs")?;
            // The keyboard away (its Done): the foot whole again.
            hands.play(&mut qmp, &tap(key_at(size, b'\n')?))?;
            hands.hold(2000)?;
            let after = hands.dump(&format!("typing-{named}-{look}-note-done"))?;
            let left = differ_in(&page, &after, Rect::new(0, 400, 480, 190));
            if left > 200 {
                return Err(format!(
                    "typing: {named} {look}: the keyboard put away, {left} pixels of the note's foot not as before"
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
            timeout: Duration::from_secs(3600),
        },
    );
    let log = log.into_inner();
    let kept = scratch(root, &format!("typing-{named}-runlog.txt"))?;
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran?;
    if crashed(&log) {
        return Err(format!("typing: the image crashed:{log}"));
    }
    let looks = match std::env::var("RP_TYPING_LOOK") {
        Ok(one) => format!("the {one} look only"),
        Err(_) => "both looks".into(),
    };
    eprintln!(
        "    typing OK, {named}: by the stylus, a held letter and the D-pad in {looks} (target/emulator/apps-typing-{named}-*.ppm)"
    );
    Ok(())
}
