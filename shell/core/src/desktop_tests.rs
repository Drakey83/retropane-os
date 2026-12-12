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
/// widget: Classic's default).
fn cell(k: u16) -> Rect {
    Rect::new((k % 4) * 120, 36 + 222 + (k / 4) * 94, 120, 94)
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
        s.kb_event(rp_app::Event::Char(c));
    }
    assert_eq!(s.kb_event(rp_app::Event::Done), Action::OpenProgram(4));
    assert!(!s.desk_start, "closed as the app opens");
}

#[test]
fn classic_asks_the_card_for_its_icons_only_when_no_app_asks() {
    let mut s = classic();
    let mut asked = std::vec::Vec::new();
    while let Some((what, arg, _)) = s.card_ask() {
        assert_eq!(what, b"CARDPACK");
        asked.push(arg.get().to_vec());
        s.card_answer(false, b"not on the card");
        assert!(asked.len() < 8);
    }
    assert_eq!(asked, [&b"DKI48"[..], b"DKI32", b"DKI24", b"DKIWX"]);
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
