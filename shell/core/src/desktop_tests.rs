//! The desktop host with the real Classic program behind it (O3): its
//! icons, its Start menu with the keyboard, its card questions, its kept
//! arrangement and the switch back to Modern, by the stylus and the D-pad.

extern crate std;

use super::*;
use crate::tests::{drawn, shell, tap};
use crate::{Cmd, START};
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

/// Desktop icon place `k`'s cell: Classic's default has the weather on two
/// of the grid's rows, the music on one and the twelve icons under them.
fn cell(k: u16) -> Rect {
    Rect::new((k % 4) * 120, 36 + (3 + k / 4) * 94, 120, 94)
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
    assert!(s.prog_field.is_some(), "up with the tap, not the next one");
    let f = drawn(&mut s);
    assert!(
        !f.overflowed(),
        "{} commands with the keyboard",
        f.cmds().count()
    );
    // and in every size, over the home and over an app
    for page in [false, true] {
        let mut s = classic();
        if page {
            tap(&mut s, cell(0));
        }
        for size in rp_app::system::KeySize::ALL {
            s.set_system(s.system().with(Change::Keys(size)).unwrap());
            tap(&mut s, START);
            for _ in 0..20 {
                s.tick(s.now + 20);
                drawn(&mut s);
            }
            tap(&mut s, Rect::new(12, 46, 280, 40));
            assert!(s.prog_field.is_some(), "{size:?}, over an app {page}");
            let n = drawn(&mut s).cmds().count();
            assert!(n <= 240, "{size:?}, over an app {page}: {n} commands");
            tap(&mut s, START);
        }
    }
    for &c in b"calc" {
        s.kb_event(rp_app::Event::Char(char::from(c)));
    }
    assert_eq!(s.kb_event(rp_app::Event::Done), Action::OpenProgram(4));
    assert!(!s.desk_start, "closed as the app opens");
}

/// Start opened, its slide over, and its find line tapped.
fn finding(s: &mut Shell) {
    tap(s, START);
    for _ in 0..20 {
        s.tick(s.now + 20);
        drawn(s);
    }
    tap(s, Rect::new(12, 46, 280, 40));
    drawn(s);
}

#[test]
fn classic_s_find_line_has_the_keyboard_s_button() {
    use rp_app::system::KeySize;
    let wait = |s: &mut Shell| {
        for _ in 0..40 {
            s.tick(s.now + 20);
            assert!(!drawn(s).overflowed());
        }
    };
    let button = Rect::new(236, 616, 8, 8);
    // over the home, an app, and a field of the shell's own
    for under in 0..3 {
        let mut s = classic();
        match under {
            1 => {
                tap(&mut s, cell(0));
            }
            2 => s.open(Screen::AddPlace),
            _ => {}
        }
        let screen = s.screen();
        assert_eq!(s.keys_shown(), under == 2, "{under}");
        finding(&mut s);
        assert!(s.keys_shown(), "{under}");
        s.typed(crate::hwkeys::Typed::Char('c'));
        // held and slid to Large: the menu and its line stay
        s.input(Input::PenDown { x: 240, y: 620 });
        wait(&mut s);
        assert!(s.sizes_up(), "{under}");
        s.input(Input::PenMove { x: 329, y: 568 });
        s.input(Input::PenUp { x: 329, y: 568 });
        wait(&mut s);
        assert_eq!(
            (s.system().keys, s.kb.size),
            (KeySize::Large, KeySize::Large)
        );
        assert!(s.desk_start && s.prog_field.is_some() && s.typed_n == 0);
        // a tap outside the sizes only puts them away
        s.input(Input::PenDown { x: 240, y: 620 });
        wait(&mut s);
        s.input(Input::PenUp { x: 240, y: 620 });
        tap(&mut s, Rect::new(400, 200, 8, 8));
        assert!(!s.sizes_up() && s.desk_start, "{under}");
        // tapped: away; the D-pad comes to it past the menu's end, and back
        tap(&mut s, button);
        assert!(s.prog_field.is_none() && s.keys_shown() && s.desk_start);
        for _ in 0..20 {
            if s.focus != Some(Target::Keys) {
                s.input(Input::Key(Key::Down));
            }
        }
        assert_eq!(s.focus, Some(Target::Keys), "{under}");
        s.input(Input::Key(Key::Enter));
        s.input(Input::Lifted(Key::Enter));
        assert!(s.prog_field.is_some(), "{under}");
        // and past the keys' last row
        s.set_focus(Some(Target::Cap(s.kb.home())));
        for _ in 0..8 {
            if s.focus != Some(Target::Keys) {
                s.input(Input::Key(Key::Down));
            }
        }
        assert_eq!(s.focus, Some(Target::Keys), "{under}");
        // Start closed: the button goes with it, the page as it was
        tap(&mut s, START);
        assert!(!s.desk_start && s.screen() == screen);
        assert_eq!(s.keys_shown(), under == 2, "{under}");
        assert_ne!(s.focus, Some(Target::Keys), "{under}");
    }
}

#[test]
fn classic_s_bottom_keys_press_in_the_blue_bar_s_own_blue() {
    let mut s = classic();
    use rp_weather::settings::Appearance;
    for (look, light) in [(Appearance::Light, true), (Appearance::Dark, false)] {
        s.set_appearance(look);
        assert_eq!(s.light(), light);
        drawn(&mut s);
        for (t, x) in [(Target::SoftLeft, 80), (Target::SoftRight, 400)] {
            s.input(Input::PenDown { x, y: 620 });
            assert_eq!(s.pressed, Some(t));
            let r = s.rect_of(t);
            let f = drawn(&mut s);
            // (one press, over the bar and never in its place: the bar's own
            // blue in the light look, solid slate in the dark)
            let press: std::vec::Vec<_> = f
                .cmds()
                .filter_map(|c| match c {
                    Cmd::Tint { r: q, color } if *q == r => Some(*color),
                    Cmd::Fill { r: q, .. } if *q == r => Some(0),
                    _ => None,
                })
                .collect();
            assert_eq!(press.len(), 1, "{t:?}");
            if light {
                assert_eq!(press[0], rp_app::kit::keep(0x6000_0000), "{t:?}");
            } else {
                assert_eq!(press[0] >> 24, 0xFF, "{t:?}");
            }
            // (slid off: nothing opened)
            s.input(Input::PenMove { x: 240, y: 300 });
            s.input(Input::PenUp { x: 240, y: 300 });
        }
    }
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
        if what == b"CARDGAMESNEW" {
            // (the cards' games, for an icon each: no card)
            s.card_answer(false, b"no card");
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
    assert!(s.desk_kept(&mut [0u8; rp_app::desktop::KEEP]).is_none());
    // Hold Notes (place 2): its menu; Delete by the keys.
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
    let mut b = [0u8; rp_app::desktop::KEEP];
    let n = s.desk_kept(&mut b).expect("changed");
    // (after the version, flags, the recent six, fourteen counts, how many
    // of the cards' own, none, and how many pages)
    assert_eq!(b[24], 13, "eleven icons and two widgets ({n} bytes)");
    assert!(s.desk_kept(&mut b).is_none(), "once");
    // Restored into a new copy, as at the next start.
    s.set_desktop(Some(Box::leak(Box::new(rp_app_classic::Classic::new(
        s.system(),
    )))));
    s.restore_desk(&b[..n]);
    let mut b2 = [0u8; rp_app::desktop::KEEP];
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
fn only_the_user_changes_motion_never_a_look() {
    // Finding 36: to Classic and back, and the sky stood still for good.
    use rp_app::system::Motion;
    let mut s = crate::tests::shell(true);
    for m in [Motion::Full, Motion::Calm, Motion::None] {
        s.change_system(Change::Motion(m));
        for d in [Desktop::Classic, Desktop::Modern] {
            s.change_system(Change::Desktop(d));
            assert_eq!(s.system().motion, m, "{d:?}");
        }
    }
}

#[test]
fn today_kept_ahead_under_classic_holds_classic_s_desktop() {
    // R715 (kit os-0019): with Classic home, the picture kept behind an
    // app was composed ahead without the desktop (`today_ahead` drew the
    // scene and the look, not the desktop `frame` draws after them): it
    // never matched, so every app's close landed on a bare picture and
    // Classic was drawn whole over it (495 blits, 278 ms of CPU on the
    // X51v).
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

/// One glass, all of it, at the settings (kit os-0023). On every home
/// screen and its menus, in both looks, at settings away from the
/// approved ones: every panel drawn is the settings' own art (a pane, a
/// key, the chosen glow: [`crate::glass::Glass::art`]) and carries the
/// settings' transform; no bar or box is a translucent fill of its own;
/// and a change of the settings changes every one of them in the very
/// next frame.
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

/// R558 (kit os-0025: the footer's notice): every notice is a toast above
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
        // over the page's own words, which don't show through it
        let f = drawn(&mut s);
        let under = |c: &Cmd| {
            matches!(c, Cmd::Tint { r: g, color }
                if g.y >= r.y && g.bottom() <= r.bottom() && g.w + 30 > r.w && color >> 24 == 0xFF)
        };
        assert!(f.cmds().any(under), "the page reads through the toast");
    }
}

/// R843's pictures: Calendar's own tabs were drawn after the note at the
/// foot, over its words. The note is over an app's page, nothing of it after.
#[test]
fn a_notice_is_drawn_over_the_app_s_own_page() {
    struct Tabs;
    impl rp_app::Program for Tabs {
        fn title(&self) -> &'static str {
            "Tabs"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, f: &mut rp_draw::Frame, cx: &rp_app::Ctx) {
            f.text(210, 584, cx.fonts.ui, rp_app::kit::TEXT, b"Day");
        }
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
    }
    for light in [false, true] {
        let mut s = shell(true);
        s.open_program(Box::leak(Box::new(Tabs)));
        s.set_appearance(if light {
            rp_weather::settings::Appearance::Light
        } else {
            rp_weather::settings::Appearance::Dark
        });
        s.radio_say(&[b"A50 connected"], 2_000);
        let r = s.notice_rect();
        let f = drawn(&mut s);
        let said: std::vec::Vec<_> = f
            .cmds()
            .enumerate()
            .filter_map(|(k, c)| match c {
                Cmd::Text { .. } | Cmd::Tint { .. } => {
                    let b = c.bounds(&f);
                    let on =
                        b.bottom() > r.y && b.y < r.bottom() && b.right() > r.x && b.x < r.right();
                    on.then_some((k, matches!(c, Cmd::Tint { .. })))
                }
                _ => None,
            })
            .collect();
        // the page's word, the note's ground over it, the note's words
        let ground = said.iter().rposition(|w| w.1).expect("its ground");
        assert!(ground > 0, "the page first: {said:?}");
        assert_eq!(said.len(), ground + 2, "only its words after: {said:?}");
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
    // The user on the X51v, 2026-12-15 (os-0037-paging-11, Classic). The
    // page's layer is above screen 0, where the menu is drawn: Classic's own
    // Start menu (`desk_start`) took the layer off nowhere; the Modern one
    // (`menu_open`) always did.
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

/// R1010 (os-slim kit, on Classic): Classic's home, drawn by its program,
/// held to the same check as the default Today's (WCAG AA on the pixels
/// behind each word, both looks), and its Start menu.
#[test]
fn every_word_on_classic_reads_in_both_looks() {
    let mut bad = std::vec::Vec::new();
    let mut words = 0usize;
    let mut s = classic();
    crate::tests::unreadable_words(&mut s, "Classic's home", &mut bad, &mut words);
    tap(&mut s, START);
    crate::tests::unreadable_words(&mut s, "Classic's Start menu", &mut bad, &mut words);
    // (Classic's card glass and icons are the 3D compose's: the words
    // over its 2D panels are what this sees, eight a look: Start's
    // mark was a letter on each of the two screens until R127 made it art)
    assert!(words >= 16, "only {words} words checked");
    assert!(
        bad.is_empty(),
        "{} of {words} words below WCAG AA:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// R1027 (the photo, 2026-12-23: in Classic the top right's drop-down
/// opened behind the widgets, their words over it): the shade comes after
/// the desktop's home in the frame, in both looks: every word the home
/// draws on the sheet's rows is drawn before the sheet's glass.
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

/// R1146: the timer widget's Start, tapped, rings at its minute through
/// the one reminder path (so from standby too), as an alarm does.
#[test]
fn a_timer_started_on_the_desktop_rings_through_the_shell() {
    let mut s = classic();
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.set_year(2024);
    let at = |h, m| crate::Time {
        hour: h,
        minute: m,
        weekday: 0,
        day: 1,
        month: 1,
    };
    s.set_time(at(8, 0));
    s.pim().unwrap().load_start(None);
    s.pim_loaded();
    // A page with the timer alone, at its top left.
    let mut kept = std::vec![2u8, 0, 0, 3, 2, 12, 5, 9];
    kept.extend([0; 13]);
    kept.extend([1, 1, 0x40 | 9, 2 << 5, 0]);
    s.restore_desk(&kept);
    drawn(&mut s);
    tap(&mut s, Rect::new(20, 163, 200, 44));
    drawn(&mut s);
    let day = rp_pim::date::days_from(rp_pim::date::Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    let now = rp_pim::date::start_of(day) + 8 * 60;
    let set = rp_pim::alarm::timer(s.pim().unwrap(), now);
    assert_eq!(set, Some(now + 10));
    s.set_time(at(8, 9));
    assert!(!s.reminder_shown());
    s.set_time(at(8, 10));
    assert!(s.reminder_shown(), "it rings");
    assert!(s.take_chime().is_some());
}

/// A battery widget follows the charge as the shell reads it.
#[test]
fn the_desktop_is_told_the_battery_s_charge() {
    let mut s = classic();
    drawn(&mut s);
    let b = |level, docked| crate::Battery {
        mv: 3900,
        docked,
        level,
    };
    s.set_battery(b(82, false));
    drawn(&mut s);
    s.set_battery(b(81, false));
    let f = drawn(&mut s);
    assert!(!f.overflowed());
    assert_eq!(s.system().charge, Some((81, false)));
}

/// R1146: the desktop's Wireless widget asks the radios through the
/// shell's one queue, and shows them as the OS then reports them.
#[test]
fn the_desktop_s_wireless_widget_switches_the_radio() {
    use rp_app::radio::{Ask, BtNow, Now, WifiNow};
    let mut s = classic();
    let mut kept = std::vec![2u8, 0, 0, 3, 2, 12, 5, 9];
    kept.extend([0; 13]);
    kept.extend([1, 1, 0x40 | 13, 2 << 5, 0]);
    s.restore_desk(&kept);
    drawn(&mut s);
    tap(&mut s, Rect::new(20, 60, 200, 50));
    assert_eq!(s.take_radio_ask(), Some(Ask::WifiPower(true)));
    assert_eq!(s.take_radio_ask(), None);
    s.set_radios(Now {
        wifi: WifiNow::Looking,
        bt: BtNow::Off,
    });
    let f = drawn(&mut s);
    assert!(f.cmds().any(|c| matches!(*c, rp_app::Cmd::Text { text, .. }
        if f.text_of(text) == b"Not connected")));
}

/// A running stopwatch goes on for as long as its page is lit, touched or
/// not, and asks for nothing under Start, an app or the standby clock, nor
/// with the light held out or once stopped.
#[test]
fn a_stopwatch_moves_only_on_a_lit_page_with_nothing_over_it() {
    let mut s = classic();
    let mut kept = std::vec![2u8, 0, 0, 3, 2, 12, 5, 9];
    kept.extend([0; 13]);
    kept.extend([1, 1, 0x40 | 16, 2 << 5, 0]);
    s.restore_desk(&kept);
    s.tick(100);
    drawn(&mut s);
    assert_eq!(s.desk_due_in(100), None, "it stands");
    let key = Rect::new(20, 180, 60, 30);
    tap(&mut s, key);
    let mut now = 100;
    let mut due = |s: &mut Shell, on: u32| {
        now += on;
        s.tick(now);
        drawn(s);
        s.desk_due_in(now)
    };
    assert!(due(&mut s, 10).is_some_and(|d| d <= 1000));
    let rest = crate::skyrest::REST_MS;
    assert!(due(&mut s, rest + 1_000).is_some_and(|d| d <= 1000));
    assert!(!s.desk_looked, "long untouched, and it goes on");
    s.toggle_light();
    assert_eq!(due(&mut s, 10), None, "the light held out");
    s.toggle_light();
    assert!(due(&mut s, 10).is_some());
    s.enter_standby();
    assert_eq!(due(&mut s, 10), None, "the standby clock");
    s.leave_standby();
    assert!(due(&mut s, 10).is_some());
    s.desk_start = true;
    assert_eq!(s.desk_due_in(100), None, "under Start");
    s.desk_start = false;
    s.open_program(Box::leak(Box::new(crate::tests::Plain)));
    assert_eq!(due(&mut s, 10), None, "under an app");
    s.go_today();
    assert!(due(&mut s, 2_000).is_some());
    tap(&mut s, key);
    assert_eq!(due(&mut s, 10), None, "stopped");
}

/// The desktop learns when no one is there to see it: the sky's rest gone
/// by with no touch, an app over it, the standby clock; and at the next
/// touch that someone is.
#[test]
fn the_desktop_is_told_when_no_one_looks_at_it() {
    let rest = crate::skyrest::REST_MS;
    let mut s = classic();
    s.tick(100);
    assert!(s.desk_looked);
    s.tick(rest + 1_000);
    assert!(!s.desk_looked, "at rest");
    tap(&mut s, cell(0));
    s.open_program(Box::leak(Box::new(crate::tests::Plain)));
    assert!(!s.desk_home());
    // (the app's own questions come first; then the desktop is told, and
    // only then asked)
    while s.card_ask().is_some() && !s.desk_asking {}
    assert!(!s.desk_looked, "under an app");
    s.go_today();
    let _ = s.card_ask();
    assert!(s.desk_looked, "back, and just touched");
    s.enter_standby();
    let _ = s.card_ask();
    assert!(!s.desk_looked, "under the standby clock");
    s.leave_standby();
    let _ = s.card_ask();
    assert!(s.desk_looked);
}

/// A file File Explorer sent to the desktop (ADR-0045 rule 20): its icon
/// tapped, the shell asked for it, and its app opened by the answer, once;
/// one that is there no more says so.
#[test]
fn a_file_s_icon_opens_its_app_by_the_answer() {
    use rp_app::system::{GONE, NOTES};
    let mut s = classic();
    // Calendar's icon deleted, so the main page has room.
    let c = cell(0);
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
    // What the desktop asks, answered; how often for the file.
    let asks = |s: &mut Shell, file: &[u8], ok: bool| {
        for _ in 0..30 {
            let now = s.now;
            s.tick(now + 50);
            drawn(s);
            let Some((what, arg, _)) = s.card_ask() else {
                continue;
            };
            let word = arg.get();
            if what == b"CARDGAMESNEW" && word.ends_with(b" all") {
                s.card_answer(true, b"0 1\n000000a1 D My words|My words.txt\n");
            } else if word == b"=000000a1" {
                s.card_answer(ok, file);
                return 1;
            } else {
                s.card_answer(false, b"no");
            }
        }
        0
    };
    assert_eq!(asks(&mut s, b"", true), 0);
    for (ok, body, want) in [
        (true, [NOTES], Action::OpenProgram(NOTES)),
        (false, [GONE], Action::Redraw),
    ] {
        tap(&mut s, cell(0));
        assert_eq!(asks(&mut s, &body, ok), 1);
        let now = s.now;
        assert_eq!(s.tick(now + 1), want);
        assert_ne!(s.tick(now + 2), Action::OpenProgram(NOTES), "once");
        s.go_today();
    }
}
