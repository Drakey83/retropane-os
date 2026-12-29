use super::super::pretend::Pretend;
use super::*;

/// A box asked with what the person does; the answer, and the program.
fn asked(text: &str, style: u32, does: &[Input]) -> (u32, Pretend) {
    let p = Pretend::new();
    // (bands, bright and dark, on the program's picture)
    for (k, px) in p.glass.borrow_mut().iter_mut().enumerate() {
        *px = if k / (480 * 80) % 2 == 0 {
            0xFFFF
        } else {
            0xF800
        };
    }
    p.input.borrow_mut().extend(does);
    let (text, name) = (p.wide(text), p.wide("Pocket Doom"));
    let got = p.core("MessageBoxW", &[0, text, name, style]);
    (got, p)
}

const ASKS: &str = "Quit the game?\nAnything not saved will be lost.";
const PRESS: Input = Input::Key(ENTER, true);

#[test]
fn the_d_pad_and_the_stylus_answer() {
    let down = Input::Key(DOWN, true);
    let let_go = Input::Key(DOWN, false);
    assert_eq!(asked(ASKS, 4, &[PRESS]).0, 6, "Yes is lit first");
    assert_eq!(asked(ASKS, 4, &[down, let_go, PRESS]).0, 7);
    assert_eq!(asked(ASKS, 4, &[down, down, down, PRESS]).0, 7);
    assert_eq!(asked(ASKS, 4 | 0x100, &[PRESS]).0, 7, "the second lit");
    assert_eq!(asked(ASKS, 3 | 0x200, &[PRESS]).0, 2, "the third");
    // (on a 240 by 320 program's screen: No is at 422 to 472 of the glass)
    let no = Input::Pen(120, 223);
    let away = Input::Pen(10, 10);
    assert_eq!(asked(ASKS, 4, &[no, Input::Up]).0, 7);
    // slid off, it chooses nothing
    assert_eq!(asked(ASKS, 4, &[no, away, Input::Up, PRESS]).0, 7);
    assert_eq!(asked(ASKS, 0, &[away, Input::Up, PRESS]).0, 1);
}

#[test]
fn the_programs_own_picture_is_never_touched() {
    let (_, p) = asked(ASKS, 4, &[Input::Key(DOWN, true), PRESS]);
    assert_eq!(*p.fronts.borrow(), [true, false]);
    assert!(p.shown.borrow().is_empty(), "nothing painted again");
    // the program hears of none of it
    assert_eq!(p.core("GetAsyncKeyState", &[u32::from(ENTER)]), 0);
    // darkened: nowhere but the letters and the keys is over half as bright
    let over = p.over.borrow();
    assert!(over[..480 * 150].iter().all(|v| v >> 11 <= 16));
    assert!(over[..480 * 150].iter().any(|v| v >> 11 >= 12));
}

#[test]
fn a_key_held_as_it_came_up_is_let_go() {
    let p = Pretend::new();
    let enter = u32::from(ENTER);
    p.input.borrow_mut().push_back(PRESS);
    let at = p.room(32);
    p.core("PeekMessageW", &[at, 0, 0, 0, 1]);
    assert_ne!(p.core("GetAsyncKeyState", &[enter]) & 0x8000, 0);
    let text = p.wide("Again?");
    p.input
        .borrow_mut()
        .extend([Input::Key(ENTER, false), Input::Pen(120, 190), Input::Up]);
    // (one key: it is under the stylus or this sleeps for ever)
    assert_eq!(p.core("MessageBoxW", &[0, text, 0, 0]), 1);
    assert_eq!(p.core("GetAsyncKeyState", &[enter]) & 0x8000, 0);
}

#[test]
fn all_of_a_long_one_is_on_the_glass() {
    let long = "A sentence that a program's maker wrote. ".repeat(60);
    let path = "\\Storage Card\\Program Files\\".repeat(8);
    for text in [&long, &path, &String::new()] {
        for style in 0..6 {
            let p = Pretend::new();
            let cx = Cx::new(&p, 0);
            let text: Vec<u16> = text.encode_utf16().collect();
            let name = "A very long name of a program, longer than the glass is wide";
            let page = page(&cx, name.encode_utf16().collect(), &text, keys(style));
            for l in &page.letters {
                assert!(l.x >= 0 && l.x + l.letter.w <= W as i32, "{}", l.x);
                assert!(l.y >= 0 && l.y + l.letter.h <= H as i32, "{}", l.y);
            }
            let end = page.top + page.count as i32 * APART - (APART - KEY.1);
            assert!(end <= H as i32 - EDGE + 1, "{end}");
        }
    }
}

/// The picture, to look at: `RP_BOX=<folder>` writes it.
#[test]
fn its_picture() {
    let Some(to) = std::env::var_os("RP_BOX") else {
        return;
    };
    let to = std::path::PathBuf::from(to);
    let p = Pretend::new();
    if let Ok(b) = std::fs::read(to.join("behind.565")) {
        for (px, v) in p.glass.borrow_mut().iter_mut().zip(b.as_chunks::<2>().0) {
            *px = u16::from_le_bytes(*v);
        }
    }
    p.input.borrow_mut().push_back(PRESS);
    let (text, name) = (p.wide(ASKS), p.wide("Pocket Doom"));
    p.core("MessageBoxW", &[0, text, name, 4]);
    let b: Vec<u8> = p
        .over
        .borrow()
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    std::fs::write(to.join("box.565"), b).expect("written");
}
