//! The calculator's tape driven as the stylus drives it.

extern crate std;

use super::*;
use rp_app::{Argb, Fonts, Look, Now, PanelArt, Shapes};
use rp_draw::{Font, Image};
use std::boxed::Box;

static FONT: Font = Font {
    line: 20,
    ascent: 16,
    first: 32,
    glyphs: &[],
    glow: None,
    glows: false,
    more: None,
};
static CORNER: Image = Image {
    w: 0,
    h: 0,
    px: &[],
};
static ROWS: [Argb; 64] = [0xFF20_2020; 64];
static ART: PanelArt = PanelArt {
    radius: 0,
    rows: &ROWS,
    top: [0, 0],
    bottom: [0, 0],
    side: 0,
    corners: [&CORNER, &CORNER, &CORNER, &CORNER],
    frost: false,
    xf: rp_draw::Xf::NONE,
};
static FONTS: Fonts = Fonts {
    ui: &FONT,
    label: &FONT,
    big: &FONT,
    num: &FONT,
    title: &FONT,
};
static LOOK: Look = Look {
    light: false,
    panel: &ART,
    pressed: &ART,
    key: &ART,
    key_down: &ART,
    on: &ART,
    blank: &ART,
};

fn ctx() -> Ctx<'static, 'static> {
    Ctx {
        fonts: &FONTS,
        look: &LOOK,
        now: Now {
            day: 19_723,
            minute: 720,
        },
        pics: None,
        forecast: &[],
        us: true,
        clock12: true,
        utc_offset: 0,
        shapes: Box::leak(Box::new(Shapes::new())),
        clip: Box::leak(Box::new(core::cell::RefCell::new(Text::EMPTY))),
        pim: None,
        ms: 0,
        levels: None,
        motion: rp_app::system::Motion::Full,
    }
}

/// The keyboard up over a page: what it covers scrolls up past it, the
/// edge there fades and has its key, from the first such frame; gone,
/// the page is as before. And the edges' fades: as many rows as have
/// gone past, none at either end of the list.
#[test]
fn a_list_s_edges_fade_by_what_is_past_them_and_know_the_keyboard() {
    use rp_app::scroll::List;
    use rp_app::{Cmd, Event, Frame, Rect};
    let view = Rect::new(0, 100, 480, 320);
    let cx = ctx();
    let fades = |l: &mut List, kb: Option<u16>| {
        let mut f = std::boxed::Box::new(Frame::new());
        l.fit(400, view.h);
        f.clip(kb.map(|y| Rect::new(0, 0, 480, y)));
        let outer = l.window(&mut f, view);
        for k in 0..8 {
            let y = 100 + 50 * k - l.offset();
            if y > 0 {
                f.push(Cmd::Fill {
                    r: Rect::new(16, y as u16, 448, 46),
                    color: 0xFF40_5060,
                });
            }
        }
        l.close(&mut f, &cx, view, outer);
        let (mut top, mut foot) = (0, 0);
        for c in f.cmds() {
            if let Cmd::Fade { r, up, .. } = *c {
                *if up { &mut top } else { &mut foot } = r.h;
                assert!(up && r.y == view.y || !up && r.bottom() == kb.unwrap_or(420));
            }
        }
        (top, foot, l.under(kb.unwrap_or(420) - 1))
    };
    let mut l = List::new();
    // a finger on it, dragging
    l.event(Event::PenDown { x: 99, y: 300 }, view, 0);
    // (past the measured slop, R841)
    l.event(Event::PenMove { x: 99, y: 340 }, view, 50);
    l.scroll.set(0);
    assert_eq!(fades(&mut l, None), (0, 32, false));
    l.scroll.set(5);
    assert_eq!(fades(&mut l, None), (5, 32, false));
    l.scroll.set(70);
    assert_eq!(fades(&mut l, None), (32, 10, false));
    l.scroll.set(80);
    assert_eq!(fades(&mut l, None), (32, 0, false));
    // the keyboard's top at 360: 60 rows more to come, at once
    assert_eq!(fades(&mut l, Some(360)), (32, 32, false));
    assert_eq!(l.scroll.max(), 140);
    l.event(Event::PenUp { x: 99, y: 320 }, view, 900);
    l.scroll.set(80);
    assert!(fades(&mut l, Some(360)).2, "its key over the keyboard");
    l.scroll.set(140);
    assert_eq!(fades(&mut l, Some(360)), (32, 0, false));
    // gone: the list's own end again
    fades(&mut l, None);
    assert_eq!((l.offset(), l.scroll.max()), (80, 80));
}

/// A calculator whose tape holds 1 + 0 = 1 up to n + 0 = n.
fn with_tape(n: usize) -> Calculator {
    let mut c = Calculator::new(Mode::Basic, 19_723);
    for k in 1..=n {
        let d = std::format!("{k}");
        c.push(d.as_bytes());
        c.push(b"+0");
        c.press(b"=");
        c.n = 0;
    }
    c
}

/// The tape lines' answers shown, top to bottom.
fn shown(c: &Calculator) -> std::vec::Vec<std::string::String> {
    let (first, n) = c.tape_window();
    c.tape[first..first + n]
        .iter()
        .map(|(_, a)| std::string::String::from_utf8_lossy(a.get()).into_owned())
        .collect()
}

fn line_y(k: u16) -> u16 {
    TOP + k * TAPE_LINE + 20
}

const X: u16 = W - MARGIN - 40;

#[test]
fn the_tape_keeps_24_lines_and_shows_the_newest() {
    // R469: the display shows the newest line, the band's live line the
    // one before it (the frame's content is 430 px; three lines left the
    // keys 27 px tall).
    let c = with_tape(30);
    assert_eq!(c.n_tape, TAPE_MAX);
    assert_eq!(shown(&c), ["30"]);
}

#[test]
fn a_drag_down_scrolls_back_and_stops_at_the_oldest() {
    let cx = ctx();
    let mut c = with_tape(10);
    c.event(Event::PenDown { x: X, y: line_y(0) }, &cx);
    c.event(
        Event::PenMove {
            x: X,
            y: line_y(0) + 2 * TAPE_LINE,
        },
        &cx,
    );
    assert_eq!(shown(&c), ["8"]);
    // The drag ends without reusing the line it started on.
    let before = c.n;
    c.event(Event::PenUp { x: X, y: line_y(2) }, &cx);
    assert_eq!(c.n, before);
    // Far past the oldest: it stops there; and back up to the newest.
    c.event(Event::PenDown { x: X, y: TOP + 2 }, &cx);
    c.event(Event::PenMove { x: X, y: 600 }, &cx);
    assert_eq!(shown(&c), ["1"]);
    c.event(Event::PenUp { x: X, y: 600 }, &cx);
    c.event(Event::PenDown { x: X, y: line_y(0) }, &cx);
    // Up 140 pixels: three lines newer (a drag moves as far as the
    // stylus).
    c.event(Event::PenMove { x: X, y: 0 }, &cx);
    assert_eq!(shown(&c), ["4"]);
    c.event(Event::PenUp { x: X, y: 0 }, &cx);
    // A new answer brings it back to the newest.
    c.event(Event::PenDown { x: X, y: line_y(0) }, &cx);
    c.event(
        Event::PenMove {
            x: X,
            y: line_y(0) + TAPE_LINE,
        },
        &cx,
    );
    c.event(Event::PenUp { x: X, y: line_y(1) }, &cx);
    c.push(b"5");
    c.press(b"=");
    assert_eq!(shown(&c), ["5"]);
}

#[test]
fn a_tap_reuses_a_line_and_a_hold_copies_it_without_reusing() {
    let cx = ctx();
    let mut c = with_tape(4);
    // Scrolled back one: the line shown is 3.
    c.back = 1;
    c.event(Event::PenDown { x: X, y: line_y(0) }, &cx);
    c.event(Event::PenUp { x: X, y: line_y(0) }, &cx);
    assert_eq!(&c.expr[..c.n], b"3");
    c.n = 0;
    // Held half a second: copied, marked, not typed.
    c.event(Event::PenDown { x: X, y: line_y(0) }, &cx);
    for _ in 0..HOLD_TICKS - 1 {
        assert_eq!(c.event(Event::Tick, &cx), Reply::Animate);
    }
    assert!(
        cx.clip.borrow().get().is_empty(),
        "not before the hold is long enough"
    );
    c.event(Event::Tick, &cx);
    assert_eq!(cx.clip.borrow().get(), b"3");
    assert_eq!(c.copied.map(|(l, _)| l), Some(2));
    c.event(Event::PenUp { x: X, y: line_y(0) }, &cx);
    assert_eq!(c.n, 0, "a hold doesn't also type the answer");
    // The mark goes after about a second, and the ticks stop.
    let mut ticks = 0;
    while c.event(Event::Tick, &cx) == Reply::Animate {
        ticks += 1;
        assert!(ticks < 100);
    }
    assert!(c.copied.is_none());
    assert_eq!(ticks, usize::from(COPIED_TICKS) - 1);
}

/// A landing's slide on the line still on it (the recorded presses wander
/// a median 4 px, p90 12: R841).
const WOBBLE: u16 = 10;

#[test]
fn a_shaky_tap_still_reuses_and_a_long_answer_copies_without_grouping() {
    let cx = ctx();
    let mut c = Calculator::new(Mode::Basic, 19_723);
    c.push(b"1234567");
    c.press(b"=");
    c.n = 0;
    c.event(Event::PenDown { x: X, y: line_y(0) }, &cx);
    c.event(
        Event::PenMove {
            x: X,
            y: line_y(0) + WOBBLE,
        },
        &cx,
    );
    c.event(
        Event::PenUp {
            x: X,
            y: line_y(0) + WOBBLE,
        },
        &cx,
    );
    assert_eq!(&c.expr[..c.n], b"1234567");
    c.n = 0;
    c.event(Event::PenDown { x: X, y: line_y(0) }, &cx);
    for _ in 0..HOLD_TICKS {
        c.event(Event::Tick, &cx);
    }
    assert_eq!(cx.clip.borrow().get(), b"1234567");
}

#[test]
fn the_tape_draws_its_scroll_mark_only_when_it_scrolls() {
    let cx = ctx();
    let fills = |c: &mut Calculator| {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *c, &mut f, &cx);
        f.cmds()
            .filter(|k| matches!(k, rp_app::Cmd::Fill { r, .. } if r.x == MARGIN + 132 && r.w == 4))
            .count()
    };
    assert_eq!(fills(&mut with_tape(TAPE_SHOWN)), 0);
    assert_eq!(fills(&mut with_tape(TAPE_SHOWN + 2)), 2);
}

/// The arrows that take the focus from `from` to `to` among `t` (breadth
/// first), `None` where no arrows do.
fn way(t: &[Rect], from: Rect, to: Rect) -> Option<std::vec::Vec<Key>> {
    let mut seen = std::vec![from];
    let mut queue = std::collections::VecDeque::from([(from, std::vec::Vec::new())]);
    while let Some((at, path)) = queue.pop_front() {
        if at == to {
            return Some(path);
        }
        for k in [Key::Up, Key::Down, Key::Left, Key::Right] {
            let mut f = kit::Focus::default();
            f.set(at);
            if f.step(k, t.iter().copied()) {
                let next = t.iter().copied().find(|&r| kit::Focus::at(r) == f.point());
                if let Some(next) = next.filter(|n| !seen.contains(n)) {
                    seen.push(next);
                    let mut p = path.clone();
                    p.push(k);
                    queue.push_back((next, p));
                }
            }
        }
    }
    None
}

/// R203, the class: in every mode, everything a stylus can tap is within
/// the arrows' reach from the mode's chip.
#[test]
fn the_dpad_reaches_every_key_chip_and_tape_line_in_every_mode() {
    for (m, &mode) in MODE_LIST.iter().enumerate() {
        let mut c = with_tape(5);
        c.mode = mode;
        c.n_rates = 2;
        let (t, n) = c.targets();
        assert!(n > 6, "{mode:?}");
        for &r in &t[..n] {
            assert!(way(&t[..n], t[m], r).is_some(), "{mode:?}: no way to {r:?}");
        }
    }
}

#[test]
fn the_dpad_steps_the_modes_types_on_the_keys_and_walks_the_tape() {
    let cx = ctx();
    // Left and right step the modes, as they always did.
    let mut c = Calculator::new(Mode::Basic, 19_723);
    c.event(Event::Key(Key::Right), &cx);
    assert_eq!(c.mode, Mode::Scientific);
    c.event(Event::Key(Key::Left), &cx);
    assert_eq!(c.mode, Mode::Basic);
    // To the 7 key and the centre: it types, twice, and = works the sum.
    let (t, _) = c.targets();
    let seven = Calculator::key_rect(c.keypad_top(), 2, 0, 4);
    for k in way(&t, t[0], seven).unwrap() {
        c.event(Event::Key(k), &cx);
    }
    assert_eq!(c.mode, Mode::Basic);
    c.event(Event::Key(Key::Enter), &cx);
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(&c.expr[..c.n], b"77");
    let (t, n) = c.targets();
    let equals = (0..6)
        .flat_map(|r| (0..BASIC[r].len()).map(move |col| (r, col)))
        .find(|&(r, col)| BASIC[r][col].1 == b"=")
        .map(|(r, col)| Calculator::key_rect(c.keypad_top(), r, col, BASIC[r].len()))
        .unwrap();
    for k in way(&t[..n], seven, equals).unwrap() {
        c.event(Event::Key(k), &cx);
    }
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(shown(&c), ["77"]);
    // The focus is on = still, where the new tape line moved it.
    let moved = (0..6)
        .flat_map(|r| (0..BASIC[r].len()).map(move |col| (r, col)))
        .find(|&(r, col)| BASIC[r][col].1 == b"=")
        .map(|(r, col)| Calculator::key_rect(c.keypad_top(), r, col, BASIC[r].len()))
        .unwrap();
    assert_ne!(moved, equals);
    assert_eq!(c.focus.point(), kit::Focus::at(moved));
    // On the tape's top line, up brings older lines in before leaving it.
    let mut c = with_tape(6);
    let (t, n) = c.targets();
    // (Put on its top line: the walk there along the chips changes the
    // mode, and the reach of every target is checked by the class test.)
    let _ = (t, n);
    c.focus.set(c.tape_rect(0));
    assert_eq!(shown(&c), ["6"]);
    c.event(Event::Key(Key::Up), &cx);
    assert_eq!(shown(&c), ["5"]);
    assert_eq!(c.focus.point(), kit::Focus::at(c.tape_rect(0)));
    // The centre on a line reuses its answer, as a tap does.
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(&c.expr[..c.n], b"5");
    // A tap takes over: no ring left behind.
    c.event(Event::PenDown { x: 5, y: 5 }, &cx);
    assert_eq!(c.focus.point(), None);
}

#[test]
fn a_number_alone_is_shown_once_and_equals_adds_no_line() {
    // The photo, 2026-11-15: "25" small over "25" large, and the tape
    // filling with 25s.
    let mut c = Calculator::new(Mode::Basic, 19_723);
    c.push(b"5x5");
    assert!(c.is_sum());
    c.press(b"=");
    assert_eq!(shown(&c), ["25"]);
    assert!(!c.is_sum(), "the answer alone");
    for _ in 0..3 {
        c.press(b"=");
    }
    assert_eq!(shown(&c), ["25"], "no line for a number alone");
    // A sum on the answer is a sum again.
    c.push(b"+1");
    c.press(b"=");
    assert_eq!(shown(&c), ["26"]);
    // A negative number alone is still a number.
    let mut c = Calculator::new(Mode::Basic, 19_723);
    c.push(b"~7");
    assert!(!c.is_sum());
}

#[test]
fn the_answer_is_large_and_the_sum_s_line_stays_clear_of_it() {
    // The user on the X51v, 2026-11-15: first the small and the large
    // number ran into each other, then the large one was gone.
    use rp_app::Cmd;
    static WIDE_FONT: Font = Font {
        line: 101,
        ascent: 80,
        first: 32,
        glyphs: &[],
        glow: None,
        glows: false,
        more: None,
    };
    let mut cx = ctx();
    let fonts = Fonts {
        big: &WIDE_FONT,
        ..FONTS
    };
    cx.fonts = Box::leak(Box::new(fonts));
    let mut c = Calculator::new(Mode::Basic, 19_723);
    c.push(b"5x5");
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    let lines: std::vec::Vec<(u16, bool)> = f
        .cmds()
        .filter_map(|c| match *c {
            Cmd::Text { baseline, font, .. } => Some((baseline, core::ptr::eq(font, &WIDE_FONT))),
            _ => None,
        })
        .collect();
    let big = lines
        .iter()
        .find(|l| l.1)
        .expect("the answer in the large numerals")
        .0;
    // The sum's line: the last text above the answer's digits (53 px
    // tall), with its own descent to spare.
    let above = lines
        .iter()
        .filter(|l| !l.1 && l.0 < big)
        .map(|l| l.0)
        .max()
        .unwrap();
    assert!(above + 6 <= big - 53, "sum at {above}, answer at {big}");
}

/// The display's texts as drawn, top to bottom.
fn drawn(c: &mut Calculator) -> std::vec::Vec<std::string::String> {
    use rp_app::Cmd;
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *c, &mut f, &ctx());
    let d = c.display_rect();
    f.cmds()
        .filter_map(|k| match *k {
            Cmd::Text { baseline, text, .. } if baseline > d.y && baseline <= d.bottom() => {
                Some(std::string::String::from_utf8_lossy(f.text_of(text)).into_owned())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_display_shows_what_was_typed_a_trailing_point_and_zeros_included() {
    // The user on the X51v, 2026-11-24 (run today-0014, kit step 14):
    // the "." key clears the number field. The large
    // line showed the live answer, and "12." alone is no whole number,
    // so it went blank; "12.50" lost its zero and "0.0" read "0" the
    // same way. A number being typed is shown as typed.
    for (keys, want) in [
        (&[&b"1"[..], b"2", b"."][..], "12."),
        (&[b"1", b"2", b".", b"5", b"0"], "12.50"),
        (&[b"0", b".", b"0"], "0.0"),
        (&[b"."], "."),
        (&[b"1", b"2", b"3", b"4", b"."], "1,234."),
    ] {
        let mut c = Calculator::new(Mode::Basic, 19_723);
        for k in keys {
            c.press(k);
        }
        let t = drawn(&mut c);
        assert!(t.iter().any(|s| s == want), "{want}: drew {t:?}");
    }
    // In a sum the number being typed shows on the sum's line as typed,
    // and the large line keeps the answer of the sum so far ("12.5 x 4."
    // still reads 50, never blank).
    let mut c = Calculator::new(Mode::Basic, 19_723);
    for k in [&b"1"[..], b"2", b".", b"5", b"x", b"4", b"."] {
        c.press(k);
    }
    let t = drawn(&mut c);
    assert!(t.iter().any(|s| s == "12.5 x 4."), "the sum: {t:?}");
    assert!(t.iter().any(|s| s == "50"), "the answer so far: {t:?}");
    // An operator just pressed: the large line keeps 12.5.
    let mut c = Calculator::new(Mode::Basic, 19_723);
    for k in [&b"1"[..], b"2", b".", b"5", b"x"] {
        c.press(k);
    }
    assert!(drawn(&mut c).iter().any(|s| s == "12.5"), "12.5");
}

/// WM's MS: the number shown stored in memory, replacing what it held
/// (M+ adds to it, MS doesn't), its key five across in the memory row and
/// reached by stylus and D-pad alike.
#[test]
fn ms_stores_the_number_shown_replacing_what_memory_held() {
    let cx = ctx();
    let mut c = Calculator::new(Mode::Basic, 19_723);
    let tap = |c: &mut Calculator, act: &[u8]| {
        let (r, col) = (0..6)
            .flat_map(|r| (0..BASIC[r].len()).map(move |col| (r, col)))
            .find(|&(r, col)| BASIC[r][col].1 == act)
            .unwrap();
        let k = Calculator::key_rect(c.keypad_top(), r, col, BASIC[r].len());
        let (x, y) = (k.x + k.w / 2, k.y + k.h / 2);
        c.event(Event::PenDown { x, y }, &cx);
        c.event(Event::PenUp { x, y }, &cx);
    };
    for k in [b"5" as &[u8], b"M+", b"C", b"7", b"MS", b"C", b"MR"] {
        tap(&mut c, k);
    }
    assert_eq!(&c.expr[..c.n], b"7", "MS replaced the 5, never added to it");
    // the memory row fits the keypad: five keys, none past the fourth
    // key's right edge, none overlapping
    let top = c.keypad_top();
    let right = Calculator::key_rect(top, 1, 3, 4);
    for col in 0..5 {
        let k = Calculator::key_rect(top, 0, col, 5);
        assert!(
            k.x + k.w <= right.x + right.w,
            "MS row key {col} past the pad"
        );
        if col > 0 {
            let l = Calculator::key_rect(top, 0, col - 1, 5);
            assert!(l.x + l.w < k.x, "keys {col} and {} overlap", col - 1);
        }
    }
    // the D-pad reaches MS
    let (t, n) = c.targets();
    assert!(t[..n].contains(&Calculator::key_rect(top, 0, 4, 5)));
}

#[test]
fn settings_your_apps_opens_the_calculator_on_its_settings_page() {
    // R775 (full-screen-apps.md F6).
    let cx = ctx();
    let mut c = opened(19_723);
    c.show_settings();
    assert_eq!(c.page, Some(menu::Pick::Settings));
    let mut f = Box::new(rp_app::Frame::new());
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    c.event(Event::Key(Key::SoftLeft), &cx);
    assert_eq!(c.page, None);
}

/// WM's calculator took the input panel's numbers; ours a keyboard's: the
/// sheet said so with nothing in the code that took one (R689).
#[test]
fn a_keyboard_types_a_sum_and_return_works_it_out() {
    let cx = ctx();
    let mut c = Calculator::new(Mode::Basic, 19_723);
    for k in b"12*(3+4)z" {
        c.event(Event::Char(char::from(*k)), &cx);
    }
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(&c.expr[..c.n], b"84");
    c.event(Event::Delete, &cx);
    assert_eq!(&c.expr[..c.n], b"8");
    c.mode = Mode::Tip;
    let was = c.entry_n;
    c.event(Event::Char('5'), &cx);
    assert_eq!((c.entry_n, c.entry[was]), (was + 1, b'5'));
}

/// Every text the page draws, the display's included.
fn words(c: &mut Calculator, cx: &Ctx) -> std::vec::Vec<std::string::String> {
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *c, &mut f, cx);
    f.cmds()
        .filter_map(|k| match *k {
            rp_app::Cmd::Text { text, .. } => {
                Some(std::string::String::from_utf8_lossy(f.text_of(text)).into_owned())
            }
            _ => None,
        })
        .collect()
}

/// WM's reciprocal, percent, root and sign, each worked by its own key
/// (R689: marked built with no test).
#[test]
fn reciprocal_percent_root_and_sign_give_their_answers() {
    for (mode, keys, want) in [
        (Mode::Scientific, &[&b"4"[..], b"^~1"][..], "0.25"),
        (
            Mode::Basic,
            &[b"2", b"0", b"0", b"x", b"1", b"0", b"%"],
            "20",
        ),
        (Mode::Scientific, &[b"q(", b"8", b"1", b")"], "9"),
        (Mode::Basic, &[b"7", b"NEG", b"+", b"2"], "-5"),
    ] {
        let mut c = Calculator::new(mode, 19_723);
        for k in keys {
            c.press(k);
        }
        c.press(b"=");
        let sum = std::string::String::from_utf8_lossy(&c.expr[..c.n]).into_owned();
        assert_eq!(c.n_tape, 1, "{want}: \"{sum}\" not worked out");
        let v = c.tape[0].1;
        assert_eq!(std::str::from_utf8(v.get()).unwrap(), want);
    }
}

/// The answer copied by the right softkey, pasted by a tap on the display,
/// by the stylus and by the D-pad's centre.
#[test]
fn the_answer_is_copied_and_a_number_pasted_into_the_sum() {
    let cx = ctx();
    let mut c = Calculator::new(Mode::Basic, 19_723);
    for k in [&b"6"[..], b"x", b"7", b"="] {
        c.press(k);
    }
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(cx.clip.borrow().get(), b"42");
    for by_key in [false, true] {
        c.press(b"C");
        for k in [&b"1"[..], b"+"] {
            c.press(k);
        }
        let d = c.display_rect();
        if by_key {
            c.focus.set(d);
            c.event(Event::Key(Key::Enter), &cx);
        } else {
            let (x, y) = (d.x + d.w / 2, d.y + d.h / 2);
            c.event(Event::PenDown { x, y }, &cx);
            c.event(Event::PenUp { x, y }, &cx);
        }
        assert_eq!(&c.expr[..c.n], b"1+42", "by the D-pad: {by_key}");
    }
}

/// Tip and split, a unit conversion and the days between two dates, worked
/// on their pads by the stylus and read off the page.
#[test]
fn tip_units_and_dates_show_their_answers() {
    let cx = ctx();
    let at = |c: &mut Calculator, x: u16, y: u16| {
        c.event(Event::PenDown { x, y }, &cx);
        c.event(Event::PenUp { x, y }, &cx);
    };
    let pad = |c: &mut Calculator, w: &[u8]| {
        for ch in w {
            let (r, k) = (0..4)
                .flat_map(|r| (0..Calculator::PAD[r].len()).map(move |k| (r, k)))
                .find(|&(r, k)| Calculator::PAD[r][k] == [*ch])
                .unwrap();
            let p = Calculator::pad_rect(r, k);
            at(c, p.x + p.w / 2, p.y + p.h / 2);
        }
    };
    let mut c = Calculator::new(Mode::Tip, 19_723);
    pad(&mut c, b"60");
    // 20%, one person more: three
    at(&mut c, MARGIN + WIDE * 5 / 8, TOP + 80);
    at(&mut c, W - 60, TOP + 130);
    let w = words(&mut c, &cx).join(" | ");
    assert!(
        w.contains("72.00") && w.contains("24.00"),
        "60 and 20% between three: {w}"
    );
    let mut c = Calculator::new(Mode::Units, 19_723);
    let one = words(&mut c, &cx);
    pad(&mut c, b"10");
    assert_ne!(words(&mut c, &cx), one, "ten of a unit shown converted");
    let mut c = Calculator::new(Mode::Dates, 19_723);
    c.d1 = c.d0;
    for _ in 0..3 {
        at(&mut c, W - 30, TOP + 90);
    }
    let w = words(&mut c, &cx).join(" | ");
    assert!(w.contains('3'), "three days on: {w}");
    assert_eq!(c.d1 - c.d0, 3);
}
