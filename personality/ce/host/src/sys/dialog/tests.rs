//! Dialogs, as a program asks for them.

use std::cell::RefCell;
use std::rc::Rc;

use super::super::desk::Input;
use super::super::pretend::Pretend;
use super::*;

const PROC: u32 = 0x5000;
const SHOWN: u32 = WS_VISIBLE | WS_CHILD;

type Log = Rc<RefCell<Vec<[u32; 4]>>>;

/// A template, half by half.
#[derive(Default)]
struct Template(Vec<u16>);

impl Template {
    fn word(&mut self, v: u32) {
        self.0.extend([v as u16, (v >> 16) as u16]);
    }
    fn text(&mut self, s: &str) {
        self.0.extend(s.encode_utf16().chain([0]));
    }
    fn new(style: u32, count: u16, [x, y, w, h]: [u16; 4], title: &str) -> Self {
        let mut t = Self::default();
        t.word(style | DS_SETFONT);
        t.word(0);
        t.0.extend([count, x, y, w, h, 0, 0]);
        t.text(title);
        t.0.push(8);
        t.text("Tahoma");
        t
    }
    fn item(mut self, class: u16, style: u32, at: [u16; 4], id: u16, title: &str) -> Self {
        if !self.0.len().is_multiple_of(2) {
            self.0.push(0);
        }
        self.word(style | SHOWN);
        self.word(0);
        self.0.extend(at);
        self.0.extend([id, 0xFFFF, class]);
        self.text(title);
        self.0.push(0);
        self
    }
    fn put(&self, p: &Pretend) -> u32 {
        let b: Vec<u8> = self.0.iter().flat_map(|h| h.to_le_bytes()).collect();
        p.put(&b)
    }
}

/// A question with a name to type, a box to tick, two to choose between in a
/// group's box, and OK and Cancel.
fn question() -> Template {
    const TAB: u32 = WS_TABSTOP;
    Template::new(
        WS_CAPTION | WS_VISIBLE | DS_CENTER,
        7,
        [0, 0, 120, 110],
        "New &game",
    )
    .item(0x82, 0, [4, 4, 40, 10], 0xFFFF, "Name:")
    .item(0x81, TAB | WS_BORDER, [44, 4, 70, 12], 10, "")
    .item(0x80, TAB | AUTO_CHECK, [4, 20, 80, 12], 11, "&Sound")
    .item(
        0x80,
        TAB | WS_GROUP | AUTO_RADIO,
        [8, 44, 80, 12],
        12,
        "Easy",
    )
    .item(0x80, AUTO_RADIO, [8, 58, 80, 12], 13, "Hard")
    .item(0x80, WS_GROUP | GROUP, [4, 34, 110, 40], 0xFFFF, "Level")
    .item(0x80, TAB | WS_GROUP | 1, [4, 90, 50, 14], OK as u16, "OK")
}

/// A program whose dialog's function does what a game's does, `more` first.
fn program(more: impl Fn(&Pretend, [u32; 4]) -> Option<u32> + 'static) -> (Pretend, Log) {
    let log = Log::default();
    let l = log.clone();
    let mut p = Pretend::new();
    p.script = Box::new(move |p, f, what @ [h, m, w, _]| {
        assert_eq!(f, PROC);
        l.borrow_mut().push(what);
        if let Some(said) = more(p, what) {
            return said;
        }
        match (m, w & 0xFFFF) {
            (WM_INITDIALOG, _) => 1,
            (WM_COMMAND, OK | CANCEL) if w >> 16 == 0 => p.core("EndDialog", &[h, w + 40]),
            _ => 0,
        }
    });
    (p, log)
}

fn ask(p: &Pretend, t: &Template) -> u32 {
    p.core(
        "DialogBoxIndirectParamW",
        &[0x1_0000, t.put(p), 0, PROC, 77],
    )
}

fn middle(p: &Pretend, h: u32) -> (i32, i32) {
    let r = p.room(16);
    p.core("GetWindowRect", &[h, r]);
    let at = |k: u32| p.word(r + 4 * k).cast_signed();
    ((at(0) + at(2)) / 2, (at(1) + at(3)) / 2)
}

fn tap(p: &Pretend, h: u32) {
    let (x, y) = middle(p, h);
    p.input.borrow_mut().extend([Input::Pen(x, y), Input::Up]);
}

fn press(p: &Pretend, k: u32) {
    let k = k as u8;
    p.input
        .borrow_mut()
        .extend([Input::Key(k, true), Input::Key(k, false)]);
}

#[test]
fn it_is_filled_in_with_the_stylus_and_ends_with_its_answer() {
    let (p, log) = program(|p, [h, m, w, l]| {
        let item = |id| p.core("GetDlgItem", &[h, id]);
        if m == WM_INITDIALOG {
            assert_eq!(
                (w, l),
                (item(10), 77),
                "the first that takes keys, and its word"
            );
            for id in [11, 13, 12] {
                tap(p, item(id));
            }
            // (a tap on the edit box, two letters, then OK)
            tap(p, item(10));
            press(p, 0x41);
            press(p, 0x42);
            tap(p, item(OK));
        }
        if m == WM_COMMAND && w == OK {
            let ticked = |id| p.core("SendDlgItemMessageW", &[h, id, 0xF0, 0, 0]);
            assert_eq!([ticked(11), ticked(12), ticked(13)], [1, 1, 0]);
            let to = p.room(40);
            assert_eq!(p.core("GetDlgItemTextW", &[h, 10, to, 20]), 2);
            assert_eq!(p.word(to), 0x62_0061);
        }
        None
    });
    assert_eq!(ask(&p, &question()), 41);
    let told: Vec<u32> = log
        .borrow()
        .iter()
        .filter(|m| m[1] == WM_COMMAND && m[2] >> 16 == 0)
        .map(|m| m[2])
        .collect();
    assert_eq!(told, [11, 13, 12, OK]);
    let h = log.borrow()[0][0];
    assert_eq!(p.core("IsWindow", &[h]), 0, "it is gone");
}

#[test]
fn the_pad_goes_round_it_and_the_action_button_presses() {
    let (p, log) = program(|p, [_, m, ..]| {
        if m == WM_INITDIALOG {
            press(p, DOWN); // from the name to the tick
            press(p, RETURN);
            press(p, 0x26); // and back
            press(p, RETURN); // (in an edit box: the default button)
        }
        None
    });
    assert_eq!(ask(&p, &question()), 41);
    let told: Vec<u32> = log
        .borrow()
        .iter()
        .filter(|m| m[1] == WM_COMMAND && m[2] >> 16 == 0)
        .map(|m| m[2])
        .collect();
    assert_eq!(told, [11, OK]);
}

#[test]
fn it_is_drawn_and_its_owner_cant_be_touched() {
    let (p, _) = program(|p, [h, m, ..]| {
        if m == WM_INITDIALOG {
            let owner = p.core("GetParent", &[h]);
            assert_ne!(owner, 0);
            p.core("SetTimer", &[h, 5, 50, 0]);
            p.input.borrow_mut().extend([Input::Pen(1, 1), Input::Up]);
        }
        if m == 0x0113 {
            let owner = p.core("GetParent", &[h]);
            assert_eq!(p.core("IsWindowEnabled", &[owner]), 0);
            assert_eq!(p.core("GetActiveWindow", &[]), h, "it stays in front");
            let r = p.room(16);
            p.core("GetWindowRect", &[h, r]);
            let [l, t, right, b] = [0, 4, 8, 12].map(|k| p.word(r + k));
            let dc = p.core("GetDC", &[0]);
            let at = |x, y| p.core("GetPixel", &[dc, x, y]);
            assert_eq!(at(l, t), 0, "its edge");
            assert_eq!(at(right - 3, t + 3), 0x84_0000, "its bar");
            assert_eq!(at(right - 3, b - 3), 0xFF_FFFF, "its inside");
            // the button has a face, and the group's box didn't cover the rest
            let (x, y) = middle(p, p.core("GetDlgItem", &[h, OK]));
            assert_ne!(at(x.cast_unsigned(), y.cast_unsigned() - 7), 0xFF_FFFF);
            let easy = p.core("GetDlgItem", &[h, 12]);
            let q = p.room(16);
            p.core("GetWindowRect", &[easy, q]);
            let (l, t, b) = (p.word(q), p.word(q + 4), p.word(q + 12));
            let dark = (l..l + 20).filter(|&x| at(x, (t + b) / 2) == 0).count();
            assert!(dark >= 2, "the round one's edge is seen: {dark}");
            // (`RP_CE_PICTURE=a.ppm`: the same as a picture, to look at)
            if let Some(to) = std::env::var_os("RP_CE_PICTURE") {
                let mut all = b"P6 240 320 255\n".to_vec();
                for k in 0..240 * 320 {
                    all.extend(&at(k % 240, k / 240).to_le_bytes()[..3]);
                }
                std::fs::write(to, all).expect("a picture");
            }
            p.core("EndDialog", &[h, 9]);
        }
        None
    });
    let class = p.wide("static");
    let made = |a: [u32; 12]| p.core("CreateWindowExW", &a);
    let owner = made([0, class, 0, WS_VISIBLE, 0, 0, 240, 320, 0, 0, 1, 0]);
    assert_ne!(owner, 0, "a control may stand alone");
    let at = question().put(&p);
    let a = [0x1_0000, at, owner, PROC, 0];
    assert_eq!(p.core("DialogBoxIndirectParamW", &a), 9);
    assert_eq!(p.core("IsWindowEnabled", &[owner]), 1);
    assert_eq!(p.core("GetActiveWindow", &[]), owner);
}

#[test]
fn numbers_go_in_and_out() {
    let (p, _) = program(|p, [h, m, ..]| {
        if m == WM_INITDIALOG {
            let (fits, v) = (p.room(4), (-25i32).cast_unsigned());
            p.core("SetDlgItemInt", &[h, 10, v, 1]);
            assert_eq!(p.core("GetDlgItemInt", &[h, 10, fits, 1]), v);
            assert_eq!(p.word(fits), 1);
            assert_eq!(p.core("GetDlgItemInt", &[h, 10, fits, 0]), 0);
            assert_eq!(p.word(fits), 0, "no number without its sign");
            p.core("SetDlgItemTextW", &[h, 10, p.wide("12x")]);
            assert_eq!(p.core("GetDlgItemInt", &[h, 10, fits, 0]), 0);
            assert_eq!(p.word(fits), 0);
            p.core("EndDialog", &[h, 3]);
        }
        None
    });
    assert_eq!(ask(&p, &question()), 3, "ended before it was shown");
}

#[test]
fn one_over_the_whole_screen_has_an_ok_in_its_bar() {
    let (p, _) = program(|p, [h, m, ..]| {
        if m == WM_INITDIALOG {
            let a = p.room(12);
            p.write_words(a, &[1, h, 1 | 4]);
            p.ask(Dll::Aygshell, "SHInitDialog", &[a]);
            p.input.borrow_mut().extend([Input::Pen(232, 6), Input::Up]);
        }
        None
    });
    assert_eq!(ask(&p, &question()), 41);
}

#[test]
fn a_template_that_isnt_one_is_refused() {
    let (p, _) = program(|_, _| None);
    let none = p.put(&0xFFFF_0001u32.to_le_bytes().repeat(8));
    let a = [0x1_0000, none, 0, PROC, 0];
    assert_eq!(p.core("DialogBoxIndirectParamW", &a), u32::MAX);
}

#[test]
fn a_static_shows_its_picture() {
    const RED: u16 = 0xF800;
    let (p, _) = program(|p, [h, m, ..]| {
        if m == WM_INITDIALOG {
            let bits: Vec<u8> = [RED; 16].iter().flat_map(|c| c.to_le_bytes()).collect();
            let b = p.core("CreateBitmap", &[4, 4, 1, 16, p.put(&bits)]);
            let at = |what, l| p.core("SendDlgItemMessageW", &[h, 20, what, 0, l]);
            assert_eq!(at(0x172, b), 0, "it had none");
            assert_eq!(at(0x173, 0), b);
            p.core("SetTimer", &[h, 5, 50, 0]);
        }
        if m == 0x0113 {
            let item = p.core("GetDlgItem", &[h, 20]);
            let dc = p.core("GetDC", &[item]);
            let at = |x, y| p.core("GetPixel", &[dc, x, y]);
            assert_eq!(at(1, 1) & 0xFF, 0xFF);
            assert_ne!(at(1, 1), at(8, 8), "and no more of it than there is");
            p.core("EndDialog", &[h, 7]);
        }
        None
    });
    let t = Template::new(WS_CAPTION | WS_VISIBLE, 1, [0, 0, 80, 60], "Picture");
    assert_eq!(ask(&p, &t.item(0x82, OF_BITMAP, [4, 4, 40, 40], 20, "")), 7);
}
