//! Lists, as a program fills and asks them.

use std::cell::RefCell;
use std::rc::Rc;

use super::super::desk::Input;
use super::super::pretend::Pretend;

const PROC: u32 = 0x5000;
const NOTES: u32 = 0x111;

type Told = Rc<RefCell<Vec<(u32, u32)>>>;

/// A window with one control of `class` in it, `h` high; what it is told.
fn with_one(class: &str, style: u32, h: u32) -> (Pretend, u32, Told) {
    let told = Told::default();
    let t = told.clone();
    let mut p = Pretend::new();
    p.script = Box::new(move |p, _, [h, m, w, l]| {
        if m == NOTES {
            t.borrow_mut().push((w & 0xFFFF, w >> 16));
            return 0;
        }
        p.core("DefWindowProcW", &[h, m, w, l])
    });
    let name = p.wide("Pool");
    let wc: Vec<u8> = [0, PROC, 0, 0, 1, 0, 0, 0, 0, name]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    p.core("RegisterClassW", &[p.put(&wc)]);
    let make = |class: &str, style: u32, at: [u32; 4], parent, id| {
        let [x, y, w, h] = at;
        let c = p.wide(class);
        let a = [0, c, 0, style, x, y, w, h, parent, id, 1, 0];
        p.core("CreateWindowExW", &a)
    };
    let top = make("pool", 0x1000_0000, [0, 0, 240, 320], 0, 0);
    let c = make(class, 0x5000_0000 | style, [10, 20, 100, h], top, 7);
    assert_ne!(c, 0);
    (p, c, told)
}

fn say(p: &Pretend, h: u32, m: u32, w: u32, l: u32) -> u32 {
    p.core("SendMessageW", &[h, m, w, l])
}

/// All the messages that wait are handed out.
fn run(p: &Pretend) {
    let m = p.room(28);
    while p.core("PeekMessageW", &[m, 0, 0, 0, 1]) != 0 {
        p.core("DispatchMessageW", &[m]);
    }
}

fn tap(p: &Pretend, x: i32, y: i32) {
    p.input.borrow_mut().extend([Input::Pen(x, y), Input::Up]);
    run(p);
}

fn text(p: &Pretend, h: u32) -> String {
    let at = p.room(80);
    let n = p.core("GetWindowTextW", &[h, at, 40]);
    let half = |k: u32| (p.word(at + (k & !1) * 2) >> (16 * (k & 1))) as u8;
    (0..n).map(|k| char::from(half(k))).collect()
}

#[test]
fn a_combo_box_is_filled_dropped_and_chosen_from() {
    let (p, c, told) = with_one("COMBOBOX", 3, 100);
    for (k, s) in ["heretic.wad", "hexen.wad", "doom.wad"].iter().enumerate() {
        assert_eq!(say(&p, c, 0x143, 0, p.wide(s)), k as u32);
    }
    assert_eq!(say(&p, c, 0x147, 0, 0), u32::MAX, "none yet");
    assert_eq!(say(&p, c, 0x14E, 0, 0), 0);
    assert_eq!(text(&p, c), "heretic.wad");
    assert_eq!(say(&p, c, 0x158, u32::MAX, p.wide("DOOM.WAD")), 2);
    let r = p.room(16);
    p.core("GetWindowRect", &[c, r]);
    let [x, top, foot] = [r, r + 4, r + 12].map(|a| p.word(a) as i32);
    assert!(foot - top < 40, "one line high: {}", foot - top);
    run(&p);
    tap(&p, x + 5, top + 5);
    assert_eq!(say(&p, c, 0x157, 0, 0), 1, "it is down");
    let line = say(&p, c, 0x154, 0, 0) as i32;
    tap(&p, x + 5, foot + 2 + line + line / 2);
    assert_eq!(say(&p, c, 0x157, 0, 0), 0, "and up again");
    assert_eq!(say(&p, c, 0x147, 0, 0), 1);
    assert_eq!(text(&p, c), "hexen.wad");
    assert!(told.borrow().contains(&(7, 1)), "{:?}", told.borrow());
    // a tap beside it chooses nothing
    told.borrow_mut().clear();
    tap(&p, x + 5, top + 5);
    tap(&p, 200, 300);
    assert_eq!(say(&p, c, 0x157, 0, 0), 0);
    assert_eq!(text(&p, c), "hexen.wad");
    assert!(!told.borrow().contains(&(7, 1)));
    // the keys: right to the next, Return to drop, up, Return
    p.core("SetFocus", &[c]);
    for k in [0x27, 0x0D, 0x26, 0x26, 0x0D] {
        p.input
            .borrow_mut()
            .extend([Input::Key(k, true), Input::Key(k, false)]);
        run(&p);
    }
    assert_eq!(text(&p, c), "heretic.wad");
}

#[test]
fn a_list_box_sorts_scrolls_and_says_what_was_tapped() {
    let (p, c, told) = with_one("listbox", 1 | 2, 60);
    for s in [
        "Cherry", "apple", "Banana", "fig", "elder", "date", "grape", "kiwi",
    ] {
        say(&p, c, 0x180, 0, p.wide(s));
    }
    let to = p.room(40);
    assert_eq!(say(&p, c, 0x189, 1, to), 6);
    assert_eq!(p.word(to), 0x61_0042, "Banana is the second");
    assert_eq!(say(&p, c, 0x18F, u32::MAX, p.wide("ch")), 2);
    let line = say(&p, c, 0x1A1, 0, 0) as i32;
    run(&p);
    tap(&p, 15, 20 + 1 + line + 2);
    assert_eq!(say(&p, c, 0x188, 0, 0), 1);
    assert_eq!(*told.borrow(), [(7, 4), (7, 1)]);
    // the last is brought in sight; the bar goes back to the top
    say(&p, c, 0x186, 7, 0);
    assert!(say(&p, c, 0x18E, 0, 0) > 0);
    tap(&p, 10 + 98, 22);
    assert_eq!(say(&p, c, 0x18E, 0, 0), 0);
    assert_eq!(say(&p, c, 0x182, 0, 0), 7);
    assert_eq!(say(&p, c, 0x188, 0, 0), 6, "the same line is chosen");
    assert_eq!(say(&p, c, 0x189, 50, to), u32::MAX);
    say(&p, c, 0x184, 0, 0);
    assert_eq!(say(&p, c, 0x18B, 0, 0), 0);
    tap(&p, 15, 30);
}
