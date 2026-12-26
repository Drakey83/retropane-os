//! The desktop host with the real Classic program behind it (O3): its
//! icons, its Start menu with the keyboard, its card questions, its kept
//! arrangement and the switch back to Modern, by the stylus and the D-pad.

extern crate std;

use super::*;
use crate::START;
use crate::tests::{drawn, shell, tap};
use rp_app::system::Change;
use std::boxed::Box;

fn classic() -> Shell {
    let mut s = shell(true);
    s.use_programs(true);
    let mut sys = s.system();
    sys.desktop = Desktop::Classic;
    s.set_system(sys);
    s.set_desktop(Some(Box::leak(Box::new(rp_app_classic::Classic::new(sys)))));
    let f = drawn(&mut s);
    assert!(!f.overflowed());
    s
}

/// Desktop icon place `k`'s cell (48 px, four columns under the large
/// widget and the music line, R810: Classic's default; three rows tighten
/// to 83 so all twelve fit the page).
fn cell(k: u16) -> Rect {
    Rect::new((k % 4) * 120, 36 + 306 + (k / 4) * 83, 120, 83)
}

#[test]
fn classic_s_icons_open_apps_the_game_and_say_not_yet() {
    let mut s = classic();
    assert!(s.desk_home());
    assert_eq!(s.desktop_name(), "Classic");
    assert_eq!(tap(&mut s, cell(0)), Action::OpenProgram(0));
    s.go_today();
    drawn(&mut s);
    // Half-Life (place 7): Game Mode.
    assert_eq!(tap(&mut s, cell(7)), Action::Game(0));
    drawn(&mut s);
    // Inbox: the placeholder, named.
    assert_eq!(tap(&mut s, cell(3)), Action::Redraw);
    let mut w = [0u8; 40];
    let n = s.notice_words("Not yet", &mut w);
    assert_eq!(&w[..n], b"Not yet: Inbox");
}

#[test]
fn classic_s_start_menu_types_with_the_keyboard_and_fits_the_frame() {
    let mut s = classic();
    tap(&mut s, START);
    assert!(s.desk_start);
    // Its slide in, a step a frame, to its place.
    for t in [20, 60, 120, 200, 260] {
        s.tick(t);
    }
    let f = drawn(&mut s);
    assert!(!f.overflowed(), "{} commands", f.cmds().count());
    // The find line: the keyboard comes, and the frame still fits.
    tap(&mut s, Rect::new(12, 46, 280, 40));
    assert_eq!(s.kb_field(), Some(rp_app::Field::Line));
    let f = drawn(&mut s);
    assert!(
        !f.overflowed(),
        "{} commands with the keyboard",
        f.cmds().count()
    );
    for &c in b"calc" {
        s.kb_event(rp_app::Event::Char(char::from(c)));
    }
    assert_eq!(s.kb_event(rp_app::Event::Done), Action::OpenProgram(4));
    assert!(!s.desk_start, "closed as the app opens");
}

#[test]
fn classic_asks_the_card_for_its_icons_only_when_no_app_asks() {
    let mut s = classic();
    let mut asked = std::vec::Vec::new();
    while let Some((what, arg, _)) = s.card_ask() {
        if what == b"CARDPLAY" {
            // the "now playing" line's question once the icons are in
            // (R708): no player, no line
            s.card_answer(false, b"no player");
            continue;
        }
        assert_eq!(what, b"CARDPACK");
        asked.push(arg.get().to_vec());
        s.card_answer(false, b"not on the card");
        assert!(asked.len() < 8);
    }
    // (the music line's Play key last: the line is always there, R810)
    assert_eq!(
        asked,
        [&b"DKI48"[..], b"DKI32", b"DKI24", b"DKIWX", b"MUSOP"]
    );
    // Drawn plainly without them.
    assert!(!drawn(&mut s).overflowed());
}

#[test]
fn the_d_pad_goes_from_the_desktop_to_start_and_back() {
    let mut s = classic();
    assert_eq!(s.input(Input::Key(Key::Down)), Action::Redraw);
    drawn(&mut s);
    // Up from the widget, the top: Start's focus (the shell's).
    s.input(Input::Key(Key::Up));
    assert_eq!(s.focus, Some(Target::Start));
    s.input(Input::Key(Key::Enter));
    assert!(s.desk_start);
    s.input(Input::Key(Key::Home));
    assert!(!s.desk_start);
}

#[test]
fn an_arrangement_changed_is_handed_out_to_keep_and_modern_comes_back() {
    let mut s = classic();
    assert!(s.desk_kept(&mut [0u8; 256]).is_none());
    // Hold Notes (place 2): its menu; Remove from desktop by the keys.
    let c = cell(2);
    let (x, y) = (c.x + c.w / 2, c.y + c.h / 2);
    s.tick(1000);
    s.input(Input::PenDown { x, y });
    for t in [1040, 1200, 1400, 1600] {
        s.tick(t);
    }
    s.input(Input::PenUp { x, y });
    drawn(&mut s);
    for _ in 0..4 {
        s.input(Input::Key(Key::Down));
    }
    s.input(Input::Key(Key::Enter));
    let mut b = [0u8; 256];
    let n = s.desk_kept(&mut b).expect("changed");
    assert_eq!(b[2], 11, "eleven icons kept ({n} bytes)");
    assert!(s.desk_kept(&mut b).is_none(), "once");
    // Restored into a new copy, as at the next start.
    s.set_desktop(Some(Box::leak(Box::new(rp_app_classic::Classic::new(
        s.system(),
    )))));
    s.restore_desk(&b[..n]);
    let mut b2 = [0u8; 256];
    // (Nothing changed by the restore itself.)
    assert!(s.desk_kept(&mut b2).is_none());
    // Back to Modern: the shell's own home.
    assert_eq!(
        s.change_system(Change::Desktop(Desktop::Modern)),
        Action::Changed(Change::Desktop(Desktop::Modern))
    );
    assert!(!s.has_desk());
    assert!(!drawn(&mut s).overflowed());
}

#[test]
fn today_kept_ahead_under_classic_holds_classic_s_desktop() {
    // R715 (the owner, kit os-0019: "classic theme flashes"): with Classic
    // home, the picture kept behind an app was composed ahead without the
    // desktop (`today_ahead` drew the scene and the look, not the desktop
    // `frame` draws after them): it never matched, so every app's close
    // landed on a bare picture and Classic was drawn whole over it (495
    // blits, 278 ms of CPU on the X51v).
    let mut s = classic();
    s.keep_today_list(std::vec![0; crate::LIST_WORDS].leak());
    let mut f = Frame::new();
    s.frame(&mut f);
    s.frame(&mut f);
    assert_eq!(tap(&mut s, cell(0)), Action::OpenProgram(0));
    s.open_program(Box::leak(Box::new(crate::tests::Plain)));
    s.frame(&mut f);
    assert!(s.take_left_today(), "leaving Classic's home is said");
    s.settle();
    s.frame(&mut f);
    let mut g = Frame::new();
    assert_eq!(
        s.today_ahead(&mut g),
        Some(true),
        "the kept picture is Classic's home as it was left"
    );
    assert!(
        !g.is_empty() && !g.overflowed(),
        "the desktop's commands in the frame composed ahead"
    );
}

/// One glass, all of it, at the settings (the owner, kit os-0023: "ALL of
/// the glass panes are still not editable in settings and they are not
/// UNIVERSAL ... I also want ALL of them to be universally edited in REAL
/// TIME ... for both light and dark mode"). On every home screen and its
/// menus, in both looks, at settings away from the approved ones: every
/// panel drawn is the settings' own art (a pane, a key, the chosen glow:
/// [`crate::glass::Glass::art`]) and carries the settings' transform; no
/// bar or box is a translucent fill of its own; and a change of the
/// settings changes every one of them in the very next frame.
#[test]
fn every_pane_on_every_home_screen_is_the_one_glass_at_the_settings() {
    use crate::glass::{GRID, Grid, NO_SET, Which, make};
    use rp_app::system::Light;
    let sets = make(Box::leak(Box::new(Grid {
        sets: [NO_SET; GRID],
        glows: crate::glass::NO_GLOWS,
    })));
    let set = |s: &mut Shell, light: bool, tints: [u8; 2], glass: u8| {
        let mut sys = s.system();
        sys.tints = tints;
        sys.glass = glass;
        sys.light = if light { Light::Light } else { Light::Dark };
        s.give_glass(Some(sets));
        s.set_system(sys);
    };
    // the panes of a frame: (place, the art's transform)
    let panes = |s: &mut Shell, light: bool, what: &str| {
        let f = drawn(s);
        let own: std::vec::Vec<*const rp_draw::PanelArt> = [
            Which::Window,
            Which::WindowPressed,
            Which::Key,
            Which::KeyDown,
            Which::On,
        ]
        .iter()
        .map(|&w| core::ptr::from_ref(s.glass.art(w, light)))
        .collect();
        let bar = rp_app::kit::keep(crate::panel::bar(s.glass, light));
        let mut seen = std::vec::Vec::new();
        for (c, clip) in f.cmds_clipped() {
            match *c {
                rp_draw::Cmd::Panel { r, art, .. } => {
                    assert!(
                        own.contains(&core::ptr::from_ref(art)),
                        "{what}, light {light}: the panel at {r:?} is not the settings' glass (its body {:08X}, {:?})",
                        art.rows[32],
                        art.xf
                    );
                    seen.push((r, art.xf));
                }
                rp_draw::Cmd::Fill { r, color }
                | rp_draw::Cmd::HGradient { r, left: color, .. } => {
                    let v = r.intersect(&clip);
                    let a = color >> 24;
                    if (0x10..0xF8).contains(&a) && v.w >= 40 && v.h >= 18 {
                        assert_eq!(
                            color, bar,
                            "{what}, light {light}: a translucent box {color:08X} at {v:?} of its own, not the glass"
                        );
                    }
                }
                _ => {}
            }
        }
        assert!(!seen.is_empty(), "{what}: panes drawn");
        seen
    };
    let mut screens: std::vec::Vec<(&str, Shell)> = std::vec::Vec::new();
    let mut s = shell(true);
    drawn(&mut s);
    screens.push(("Modern Today", s));
    let mut s = shell(true);
    drawn(&mut s);
    tap(&mut s, START);
    screens.push(("Modern's Start menu", s));
    screens.push(("Classic's home", classic()));
    let mut s = classic();
    tap(&mut s, START);
    screens.push(("Classic's Start menu", s));
    for (what, s) in &mut screens {
        for light in [false, true] {
            set(s, light, [20, 80], 30);
            s.dirty(Rect::new(0, 0, crate::W, H));
            let a = panes(s, light, what);
            // every pane away from the approved art: none ignores them
            for (r, xf) in &a {
                assert!(
                    xf.level == 30,
                    "{what}, light {light}: the pane at {r:?} ignores the transparency ({xf:?})"
                );
            }
            // the settings moved: every pane changed in the next frame,
            // with nothing else asked of the shell (real time)
            set(s, light, [70, 30], 80);
            let b = panes(s, light, what);
            assert_eq!(a.len(), b.len(), "{what}: the same panes");
            for ((r, x0), (_, x1)) in a.iter().zip(&b) {
                assert!(
                    x1.level == 80 && x0 != x1,
                    "{what}, light {light}: the pane at {r:?} did not follow the settings ({x0:?} then {x1:?})"
                );
            }
        }
    }
}

/// R558 (the owner, kit os-0025: the footer's notice "gabled and clipped",
/// "it should have its own pop up menu"): every notice is a toast above
/// the soft-key bar, on screen whole, the longest radio words included,
/// and never over the bar's soft keys.
#[test]
fn every_notice_is_a_toast_above_the_bar_and_fits() {
    let mut s = shell(true);
    assert_eq!(s.notice_style, crate::NoticeStyle::Toast);
    let longest = [b'W'; crate::radio_notice::WORDS];
    for words in [
        &b"Bluetooth: pairing..."[..],
        &b"That picture can't be made a wallpaper"[..],
        &longest[..],
    ] {
        s.radio_say(&[words], 2_000);
        let r = s.notice_rect();
        assert!(r.x >= 8 && r.right() <= crate::W - 8, "{r:?}");
        assert!(r.bottom() <= crate::SOFTKEYS.y, "{r:?} over the soft keys");
        let mut w = [0u8; 40];
        let k = s.notice_words("", &mut w);
        assert!(
            s.fonts.ui.width(&w[..k]) + 16 <= r.w,
            "{} words wider than the toast",
            k
        );
        drawn(&mut s);
    }
}

/// R757: the Wireless app up, the radio's steps are said on its own rows,
/// never in a toast over its list (kit os-0026: the search's toast lay over
/// the Bluetooth page for the whole search, every frame by the 2D path);
/// over any other screen the toast still says them.
#[test]
fn the_radio_toast_stays_down_over_the_wireless_app() {
    struct Radios;
    impl rp_app::Program for Radios {
        fn title(&self) -> &'static str {
            "Wireless"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _: &mut rp_draw::Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
        fn shows_radios(&self) -> bool {
            true
        }
    }
    let mut s = shell(true);
    s.radio_asked(rp_app::radio::Ask::Search);
    assert!(s.notice().is_some(), "over Today: said");
    let mut s = shell(true);
    s.open_program(Box::leak(Box::new(Radios)));
    s.radio_asked(rp_app::radio::Ask::Search);
    assert!(
        s.notice().is_none(),
        "over the Wireless app: its own rows say it"
    );
}

#[test]
fn classic_s_start_menu_over_the_weather_app_takes_the_page_off_its_layer() {
    // The owner on the X51v, 2026-12-15 (os-0037-paging-11, Classic): "start
    // menu is appearing behind the glass planes sometimes ... in the
    // weather app". The page's layer is above screen 0, where the menu is
    // drawn: Classic's own Start menu (`desk_start`) took the layer off
    // nowhere; the Modern one (`menu_open`) always did.
    let mut s = classic();
    s.use_planes(true);
    s.open_place(rp_app::system::Place::Weather);
    s.settle();
    drawn(&mut s);
    assert_eq!(s.screen(), Screen::Weather);
    assert!(s.page_layer().is_some(), "the page on its layer");
    tap(&mut s, START);
    assert!(s.desk_start, "Classic's Start menu open");
    assert!(
        s.page_layer().is_none(),
        "the page drawn on screen 0, under the menu"
    );
    tap(&mut s, START);
    drawn(&mut s);
    assert!(!s.desk_start);
    assert!(
        s.page_layer().is_some(),
        "back on its layer once the menu closes"
    );
}

/// A fault anywhere in Classic puts Modern back as the home, and says so
/// (O5 P4): the OS stays up.
#[test]
fn a_faulted_desktop_leaves_modern_home() {
    fn faults_on_events(c: &mut rp_app::call::Call<'_, '_, '_, '_>) -> bool {
        if matches!(c.op, rp_app::call::Op::Event(..)) {
            return false;
        }
        rp_app::guard::unguarded(c)
    }
    let mut s = shell(true);
    s.use_programs(true);
    s.set_guard(faults_on_events);
    let sys = rp_app::system::System {
        desktop: Desktop::Classic,
        ..s.system()
    };
    s.set_system(sys);
    s.set_desktop(Some(Box::leak(Box::new(rp_app_classic::Classic::new(sys)))));
    assert!(s.has_desk());
    assert_eq!(s.app_fault(), None);
    let _ = s.desk_tick();
    assert_eq!(s.app_fault(), Some("the desktop"));
    assert!(!s.has_desk());
    assert_eq!(s.system().desktop, Desktop::Modern);
    assert_eq!(s.app_fault(), None);
}

/// R1010 (the owner, os-slim kit, on Classic: "ligt mode still shows grey
/// on light colored glass planes making it very hard to see text", "it
/// only looked bad on the today screen"): Classic's home, drawn by its
/// program, held to the same check as the default Today's (WCAG AA on
/// the pixels behind each word, both looks), and its Start menu.
#[test]
fn every_word_on_classic_reads_in_both_looks() {
    let mut bad = std::vec::Vec::new();
    let mut words = 0usize;
    let mut s = classic();
    crate::tests::unreadable_words(&mut s, "Classic's home", &mut bad, &mut words);
    tap(&mut s, START);
    crate::tests::unreadable_words(&mut s, "Classic's Start menu", &mut bad, &mut words);
    // (Classic's card glass and icons are the 3D compose's: the words
    // over its 2D panels are what this sees, ten a look)
    assert!(words >= 20, "only {words} words checked");
    assert!(
        bad.is_empty(),
        "{} of {words} words below WCAG AA:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// R1027 (the owner's photo, 2026-12-23: in Classic the top right's
/// drop-down opened behind the widgets, their words over it): the shade
/// comes after the desktop's home in the frame, in both looks: every word
/// the home draws on the sheet's rows is drawn before the sheet's glass.
#[test]
fn the_drop_down_opens_over_classic_s_home() {
    let mut s = classic();
    let sheet_rows = |b: u16| b > crate::shade::SHEET.y && b < crate::shade::SHEET.bottom();
    for light in [rp_app::system::Light::Dark, rp_app::system::Light::Light] {
        let mut sys = s.system();
        sys.light = light;
        s.set_system(sys);
        s.set_shade(false);
        drawn(&mut s);
        let f = drawn(&mut s);
        let home: std::vec::Vec<std::vec::Vec<u8>> = f
            .cmds()
            .filter_map(|c| match *c {
                rp_draw::Cmd::Text { baseline, text, .. } if sheet_rows(baseline) => {
                    Some(f.text_of(text).to_vec())
                }
                _ => None,
            })
            .collect();
        assert!(home.len() >= 3, "{light:?}: the home's words {home:?}");
        s.set_shade(true);
        let f = drawn(&mut s);
        let all: std::vec::Vec<&rp_draw::Cmd> = f.cmds().collect();
        let sheet = all
            .iter()
            .position(|c| {
                matches!(c, rp_draw::Cmd::Panel { r, .. } if r.x == crate::shade::SHEET.x && r.y == crate::shade::SHEET.y)
            })
            .expect("the shade's glass");
        for (k, c) in all.iter().enumerate().skip(sheet) {
            if let rp_draw::Cmd::Text { baseline, text, .. } = **c {
                let w = f.text_of(text);
                assert!(
                    !(sheet_rows(baseline) && home.iter().any(|h| h == w)) || k < sheet,
                    "{light:?}: the home's {:?} over the shade",
                    std::string::String::from_utf8_lossy(w)
                );
            }
        }
    }
}
