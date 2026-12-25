//! R775: the full-screen apps can't drift (docs/design/full-screen-apps.md
//! section 4; the owner, 2026-12-13: "i dont want to fight this every new
//! app we make"). Every full-screen app is opened on the PC in both looks
//! and checked against the frame's rules from what it draws and answers:
//! nothing in the title bar (F4), the band's title in the same place in
//! every app (F4), its own window and never the wallpaper (F3), the menu
//! at the three-dot key ending in Settings and About (F5), the menu's key
//! reached by the D-pad (F8), and every app with settings listed under
//! Settings > YOUR APPS opening its own page (F6). It runs in `cargo xtask
//! ci` with the workspace's tests, so a new app that breaks a rule fails
//! the build, not the owner's next test.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile kept its look by a
//! printed style guide (the "Designed for Windows Mobile" logo program's
//! checklist), checked by people, and its own programs drifted from it;
//! Android's and iOS's guidelines are documents too. Ours is the rule
//! list run against every app on every build, both looks, from the
//! frames the X51v would draw.

use rp_app::{Ctx, Event, Frame, Key, Program};
use std::boxed::Box;
use std::string::String;
use std::vec::Vec;

const TODAY: i32 = 20_435;

/// A context in the look `light`, as the shell lends a program one.
fn ctx(light: bool) -> Ctx<'static, 'static> {
    let fonts: &'static rp_app::Fonts = Box::leak(Box::new(rp_app::Fonts {
        ui: &rp_today::fonts::UI,
        label: &rp_today::fonts::LABEL,
        big: &rp_today::fonts::BIG,
        num: &rp_today::fonts::NUM,
        title: &rp_today::fonts::TITLE,
    }));
    let glass = rp_shell::glass::Glass::APPROVED;
    let look: &'static rp_app::Look = Box::leak(Box::new(rp_app::Look {
        light,
        panel: rp_shell::panel::art(glass, light),
        pressed: rp_shell::panel::pressed(glass, light),
        key: rp_shell::panel::art(glass, light),
        key_down: rp_shell::panel::art(glass, light),
        on: rp_shell::panel::art(glass, light),
    }));
    Ctx {
        fonts,
        look,
        now: rp_app::Now {
            day: TODAY,
            minute: 600,
        },
        pics: None,
        forecast: &[],
        us: true,
        clock12: true,
        utc_offset: 0,
        shapes: Box::leak(Box::new(rp_app::Shapes::new())),
        clip: Box::leak(Box::new(core::cell::RefCell::new(rp_app::Text::EMPTY))),
        pim: None,
        ms: 0,
        levels: None,
    }
}

/// The right softkey's words (design-language.md, R867): one main action
/// a screen, or none. A new word joins the page's list first, then here.
const RIGHT_WORDS: [&str; 14] = [
    "",
    "New",
    "Edit",
    "Save",
    "Send",
    "Play",
    "Pause",
    "Done",
    "Copy",
    "Find",
    "Scan",
    "Delete",
    "Refresh",
    "Full screen",
];

/// The full-screen apps by their names in `rp_app::system::APPS`.
const NAMES: [&str; 9] = [
    "Calendar",
    "Contacts",
    "Tasks",
    "Notes",
    "Calculator",
    "Settings",
    "Wireless",
    "Music",
    "Videos",
];

/// Settings' own screens: Settings and Wireless are where settings are
/// changed, so they carry no three-dot menu of Settings and About
/// (full-screen-apps.md F5; Claude's call under the owner's delegation
/// 2026-11-30: a Settings row inside Settings would open itself).
const SETTINGS_OWN: [&str; 2] = ["Settings", "Wireless"];

/// `name` as its program opens it (made in a slot of its own, as the
/// program makes it, and kept for the test's life).
fn open(name: &str) -> &'static mut dyn Program {
    use rp_app::system::System;
    fn slot<T>() -> &'static mut core::mem::MaybeUninit<T> {
        Box::leak(Box::new_uninit())
    }
    fn kept<T: Program + 'static>(p: T) -> &'static mut dyn Program {
        Box::leak(Box::new(p))
    }
    match name {
        "Calendar" => kept(rp_app_calendar::opened(TODAY)),
        "Contacts" => kept(rp_app_contacts::opened(TODAY)),
        "Tasks" => rp_app_tasks::opened_in(slot(), TODAY),
        "Notes" => rp_app_notes::opened_in(slot(), TODAY, 0),
        "Calculator" => kept(rp_app_calculator::opened(TODAY)),
        "Settings" => kept(rp_app_settings::Settings::new(TODAY, System::DEFAULT)),
        "Wireless" => kept(rp_app_wireless::Wireless::new(
            rp_app_wireless::Layout::Tabs,
            false,
            false,
        )),
        "Videos" => rp_app_videos::make_in(slot(), System::DEFAULT),
        "Music" => rp_app_music::MusicApp::make_in(slot(), System::DEFAULT),
        _ => unreachable!("{name}"),
    }
}

/// A frame's identity: every command it draws.
fn state(p: &mut dyn Program, cx: &Ctx) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut f = Box::new(Frame::new());
    p.draw(&mut f, cx);
    let mut h = std::hash::DefaultHasher::new();
    for c in f.cmds() {
        format!("{c:?}").hash(&mut h);
        if let rp_draw::Cmd::Text { text, .. } = *c {
            f.text_of(text).hash(&mut h);
        }
    }
    h.finish()
}

/// Whether the D-pad alone reaches the app's menu key: every screen the
/// arrows reach from the opening (a breadth-first walk, each screen known
/// by what it draws, each reached afresh by its keys), and Enter tried on
/// each. The first screen whose Enter brings the menu up ends it.
fn dpad_reaches_menu(name: &str, cx: &Ctx) -> bool {
    use std::collections::{HashSet, VecDeque};
    const ARROWS: [Key; 4] = [Key::Up, Key::Down, Key::Left, Key::Right];
    let replay = |keys: &[Key]| {
        let p = open(name);
        state(p, cx);
        if name == "Music" {
            music_band(p, cx);
        }
        for &k in keys {
            p.event(Event::Key(k), cx);
            state(p, cx);
        }
        p
    };
    // The key sits at the band's right, above everything: a few presses
    // right, then up, is where it is on every app so far (Calculator's is
    // right twice, up five); the full walk proves it where that isn't so.
    for rights in 0..=3 {
        for ups in 1..=6 {
            let mut keys = vec![Key::Right; rights];
            keys.extend(vec![Key::Up; ups]);
            let p = replay(&keys);
            p.event(Event::Key(Key::Enter), cx);
            if menu_up(&frame(p, cx).0) {
                return true;
            }
        }
    }
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([Vec::new()]);
    seen.insert(state(replay(&[]), cx));
    while let Some(keys) = queue.pop_front() {
        let p = replay(&keys);
        p.event(Event::Key(Key::Enter), cx);
        let (texts, _) = frame(p, cx);
        if menu_up(&texts) {
            return true;
        }
        if keys.len() >= 24 || seen.len() > 160 {
            continue;
        }
        for k in ARROWS {
            let mut next = keys.clone();
            next.push(k);
            let p = replay(&next);
            if seen.insert(state(p, cx)) {
                queue.push_back(next);
            }
        }
    }
    false
}

/// One frame of `p`: every text it draws with where (x, baseline), and
/// every command's reach on screen (its bounds inside its clip).
/// A frame's texts (each with x and baseline) and its commands' reaches.
type Drawn = (Vec<(String, u16, u16)>, Vec<(String, rp_draw::Rect)>);

fn frame(p: &mut dyn Program, cx: &Ctx) -> Drawn {
    let mut f = Box::new(Frame::new());
    p.draw(&mut f, cx);
    let mut texts = Vec::new();
    let mut reach = Vec::new();
    for (c, clip) in f.cmds_clipped() {
        if let rp_draw::Cmd::Text {
            x, baseline, text, ..
        } = *c
        {
            texts.push((
                String::from_utf8_lossy(f.text_of(text)).into_owned(),
                x,
                baseline,
            ));
        }
        let seen = c.bounds(&f).intersect(&clip);
        if seen.w > 0 && seen.h > 0 {
            reach.push((format!("{c:?}").chars().take(60).collect(), seen));
        }
    }
    (texts, reach)
}

/// Where the band's title is drawn: the first text in the title font
/// (x, baseline).
fn band_title(p: &mut dyn Program, cx: &Ctx) -> Option<(u16, u16)> {
    let mut f = Box::new(Frame::new());
    p.draw(&mut f, cx);
    f.cmds().find_map(|c| match *c {
        rp_draw::Cmd::Text {
            x, baseline, font, ..
        } if core::ptr::eq(font, cx.fonts.title) => Some((x, baseline)),
        _ => None,
    })
}

fn tap(p: &mut dyn Program, cx: &Ctx, r: rp_draw::Rect) {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    p.event(Event::PenDown { x, y }, cx);
    p.event(Event::PenUp { x, y }, cx);
}

/// Music taken from a page with no band to one with it, by its menu: Radio
/// (Open URL until R1014; an address is typed in its search).
fn music_band(p: &mut dyn Program, cx: &Ctx) {
    frame(p, cx);
    // (the ⋯: R867 made the right softkey Play or Pause)
    tap(p, cx, rp_app::menu::MORE);
    let (texts, _) = frame(p, cx);
    // the menu's row: drawn last, over the page (R1024's Radio foot tab,
    // under the menu, reads the same and sits where About's row is)
    let row = texts.iter().rfind(|t| t.0 == "Radio");
    let (_, x, y) = row.expect("Music's menu has Radio");
    tap(p, cx, rp_draw::Rect::new(*x, *y - 4, 4, 4));
    frame(p, cx);
}

/// Whether the app's menu is up: the kit's tail rows drawn, Settings above
/// About.
fn menu_up(texts: &[(String, u16, u16)]) -> bool {
    let at = |w: &str| texts.iter().rposition(|t| t.0 == w).map(|k| texts[k].2);
    matches!((at("Settings"), at("About")), (Some(s), Some(a)) if s < a)
        && texts.iter().any(|t| t.0 == "Version, credits")
}

#[test]
fn every_full_screen_app_keeps_the_frame_s_rules() {
    let mut problems = Vec::new();
    for light in [false, true] {
        let cx = ctx(light);
        let look = if light { "light" } else { "dark" };
        let mut title_at: Option<(&str, u16, u16)> = None;
        for name in NAMES {
            let p = open(name);
            // F3: its own window, its tint
            if p.over_wallpaper() {
                problems.push(format!(
                    "{name} ({look}): over the wallpaper as it opens (F3)"
                ));
            }
            if p.accent().is_none() {
                problems.push(format!(
                    "{name} ({look}): no tint for the shared background (F3)"
                ));
            }
            // Music's Now Playing has no band (the owner's pick N1, R805):
            // there, as on the library's tabs, the ⋯ brings the menu up
            // (R864, R867: the right softkey is Play or Pause), and the
            // band's rules are read on a page opened from it
            if name == "Music" {
                for page in ["Now Playing", "Songs"] {
                    if page == "Songs" {
                        tap(p, &cx, rp_app_music::library::tab_rect(1));
                    }
                    let (texts, _) = frame(p, &cx);
                    tap(p, &cx, rp_app::menu::MORE);
                    if menu_up(&texts) || !menu_up(&frame(p, &cx).0) {
                        problems.push(format!(
                            "{name} ({look}): its ⋯ opens no menu on {page} (F5)"
                        ));
                    }
                    p.event(Event::Key(Key::SoftLeft), &cx);
                }
                music_band(p, &cx);
            }
            let (texts, reach) = frame(p, &cx);
            let band = band_title(p, &cx);
            // F4: nothing in the title bar
            for (c, r) in &reach {
                if r.y < 36 {
                    problems.push(format!(
                        "{name} ({look}): draws in the title bar: {c} at {r:?} (F4)"
                    ));
                    break;
                }
            }
            // F4: the band's title where every app has it
            match band {
                None => problems.push(format!(
                    "{name} ({look}): no band title in the title font (F4)"
                )),
                Some((x, y)) => match title_at {
                    None => title_at = Some((name, x, y)),
                    Some((first, fx, fy)) if (fx, fy) != (x, y) => problems.push(format!(
                        "{name} ({look}): its title at ({x}, {y}), {first}'s at ({fx}, {fy}) (F4)"
                    )),
                    Some(_) => {}
                },
            }
            let _ = texts;
            // R867 (design-language.md, the softkeys): Back left on every
            // screen, the right one a word from the fixed list or none
            let (left, right) = p.softkeys();
            if left != "Back" || !RIGHT_WORDS.contains(&right) {
                problems.push(format!(
                    "{name} ({look}): softkeys ({left:?}, {right:?}): Back left, the right from the fixed list (R867)"
                ));
            }
            if SETTINGS_OWN.contains(&name) {
                continue;
            }
            // F5: the three-dot key opens the menu ending Settings, About
            tap(p, &cx, rp_app::menu::MORE);
            let (texts, _) = frame(p, &cx);
            if !menu_up(&texts) {
                problems.push(format!(
                    "{name} ({look}): the three-dot key opens no menu ending Settings, About (F5)"
                ));
            }
        }
        // F8: the menu's key reached by the D-pad
        for name in NAMES.iter().filter(|n| !SETTINGS_OWN.contains(n)) {
            if !dpad_reaches_menu(name, &cx) {
                problems.push(format!(
                    "{name} ({look}): the D-pad never reaches the three-dot key (F8)"
                ));
            }
        }
    }
    // F6: every app with settings listed under YOUR APPS, opening its own
    let listed: Vec<_> = rp_app_settings::your_apps().collect();
    for (k, name) in rp_app::system::APPS.iter().enumerate() {
        if ["Settings", "Pages", "Wireless"].contains(name) {
            continue;
        }
        let want = rp_app::system::Place::AppSettings(k as u8);
        match listed.iter().find(|(_, p)| *p == want) {
            Some((n, _)) if *n == name.as_bytes() => {}
            Some((n, _)) => problems.push(format!(
                "YOUR APPS: {name}'s settings listed as \"{}\" (F6)",
                String::from_utf8_lossy(n)
            )),
            None => problems.push(format!("YOUR APPS: {name} isn't listed (F6)")),
        }
    }
    assert!(
        problems.is_empty(),
        "full-screen-apps.md's rules broken:\n  {}",
        problems.join("\n  ")
    );
}

/// R779 M5b: a program kept warm and opened again for something (a page of
/// the ring, a new note, a settings page) draws what a fresh opening for
/// it draws, after a frame of its own first (so state a frame takes, such
/// as Notes' new note, is taken again); an opening it doesn't take is
/// refused (the shell opens it fresh). Both looks.
#[test]
fn a_warm_program_opened_for_something_draws_what_a_fresh_one_does() {
    use rp_app::system::System;
    use rp_app::{
        INTENT_BLUETOOTH, INTENT_NEW, INTENT_PAGE, INTENT_SETTINGS, INTENT_SOUNDS, INTENT_WALLPAPER,
    };
    fn slot<T>() -> &'static mut core::mem::MaybeUninit<T> {
        Box::leak(Box::new_uninit())
    }
    fn kept<T: Program + 'static>(p: T) -> &'static mut dyn Program {
        Box::leak(Box::new(p))
    }
    // (what's opened, the intent, the program as a fresh opening for it
    // makes it, as its entry in apps/*/src/main.rs does)
    type Fresh = fn() -> &'static mut dyn Program;
    let mut cases: Vec<(&str, u8, Fresh)> = std::vec![
        ("Notes", INTENT_NEW, || rp_app_notes::opened_in(
            slot(),
            TODAY,
            INTENT_NEW
        )),
        ("Notes", INTENT_SETTINGS, || rp_app_notes::opened_in(
            slot(),
            TODAY,
            INTENT_SETTINGS
        )),
        ("Settings", INTENT_WALLPAPER, || {
            rp_app_settings::Settings::new_in(slot(), TODAY, System::DEFAULT, INTENT_WALLPAPER)
        }),
        ("Settings", INTENT_SOUNDS, || {
            rp_app_settings::Settings::new_in(slot(), TODAY, System::DEFAULT, INTENT_SOUNDS)
        }),
        ("Wireless", INTENT_BLUETOOTH, || {
            let mut w = rp_app_wireless::Wireless::new(rp_app_wireless::Layout::Tabs, false, false);
            w.show_tab(rp_app_wireless::Radio::Bluetooth);
            kept(w)
        }),
        ("Calendar", INTENT_SETTINGS, || {
            let mut a = rp_app_calendar::opened(TODAY);
            a.show_settings();
            kept(a)
        }),
        ("Contacts", INTENT_SETTINGS, || {
            let mut a = rp_app_contacts::opened(TODAY);
            a.show_settings();
            kept(a)
        }),
        ("Tasks", INTENT_SETTINGS, || {
            let a = rp_app_tasks::opened_in(slot(), TODAY);
            a.show_settings();
            a
        }),
        ("Calculator", INTENT_SETTINGS, || {
            let mut a = rp_app_calculator::opened(TODAY);
            a.show_settings();
            kept(a)
        }),
        ("Music", INTENT_SETTINGS, || {
            let a = rp_app_music::MusicApp::make_in(slot(), System::DEFAULT);
            a.show_settings();
            a
        }),
    ];
    // every page of the ring, from a ring opened on another
    static RING: [Fresh; 7] = [
        || rp_app_home::Pages::opened_in(slot(), System::DEFAULT, INTENT_PAGE),
        || rp_app_home::Pages::opened_in(slot(), System::DEFAULT, INTENT_PAGE + 1),
        || rp_app_home::Pages::opened_in(slot(), System::DEFAULT, INTENT_PAGE + 2),
        || rp_app_home::Pages::opened_in(slot(), System::DEFAULT, INTENT_PAGE + 3),
        || rp_app_home::Pages::opened_in(slot(), System::DEFAULT, INTENT_PAGE + 4),
        || rp_app_home::Pages::opened_in(slot(), System::DEFAULT, INTENT_PAGE + 5),
        || rp_app_home::Pages::opened_in(slot(), System::DEFAULT, INTENT_PAGE + 6),
    ];
    for (k, f) in RING.iter().enumerate() {
        cases.push(("Pages", INTENT_PAGE + k as u8, *f));
    }
    for light in [false, true] {
        let cx = ctx(light);
        for &(name, intent, fresh) in &cases {
            let fresh_state = state(fresh(), &cx);
            // kept warm: opened plainly (the ring on another page), a
            // frame drawn, left, opened again for `intent`
            let warm: &mut dyn Program = if name == "Pages" {
                let other = if intent == INTENT_PAGE { 1 } else { 0 };
                rp_app_home::Pages::opened_in(slot(), System::DEFAULT, INTENT_PAGE + other)
            } else {
                open(name)
            };
            let _ = state(warm, &cx);
            assert!(warm.reopen(intent), "{name} takes intent {intent} warm");
            assert_eq!(
                state(warm, &cx),
                fresh_state,
                "{name} warm for intent {intent} draws as a fresh opening (light {light})"
            );
            // a plain opening is always taken; one it doesn't know never
            assert!(warm.reopen(0), "{name} carries on");
            assert!(!warm.reopen(15), "{name} refuses an intent it doesn't know");
        }
    }
}
