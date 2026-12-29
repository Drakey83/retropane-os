//! Notes driven as the stylus drives it, against a real store.

extern crate std;

use super::*;
use rp_app::{Fonts, Frame, Look, Now, Shapes};
use rp_draw::{Font, Image};
use rp_pim::store::Store;
use std::boxed::Box;
use std::vec;

/// Room for the tests' own unpacking ([`decode_ink`]).
const POINTS: usize = 900;
const STROKES: usize = 48;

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

use rp_app::PanelArt;

pub(super) fn store() -> &'static core::cell::RefCell<Option<Store<'static>>> {
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    Box::leak(Box::new(core::cell::RefCell::new(Some(s))))
}

pub(super) fn ctx(
    pim: &'static core::cell::RefCell<Option<Store<'static>>>,
) -> Ctx<'static, 'static> {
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
        clip: Box::leak(Box::new(core::cell::RefCell::new(rp_app::Text::EMPTY))),
        pim: Some(pim),
        ms: 0,
        levels: None,
        motion: rp_app::system::Motion::Full,
    }
}

pub(super) fn draw(n: &mut Notes, cx: &Ctx) {
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *n, &mut f, cx);
}

fn note_text(pim: &core::cell::RefCell<Option<Store<'static>>>) -> (std::vec::Vec<u8>, usize) {
    let g = pim.borrow();
    let s = g.as_ref().unwrap();
    let r = s.all(Kind::Note).next().unwrap();
    (r.text(tag::TEXT).to_vec(), r.text(tag::INK).len())
}

#[test]
fn new_then_write_a_stroke_then_undo_it() {
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    // New: a note opens, its ink panel ready.
    assert_eq!(soft_right(&mut n, &cx), Reply::Redraw);
    assert!(matches!(n.view, View::Note(0)));
    draw(&mut n, &cx);
    let (ix, iy) = n.ink_at.expect("an ink panel on screen");
    // A stroke across the panel.
    n.event(
        Event::PenDown {
            x: ix + 20,
            y: iy + 40,
        },
        &cx,
    );
    for k in 1..20u16 {
        n.event(
            Event::PenMove {
                x: ix + 20 + k * 6,
                y: iy + 40 + k % 5,
            },
            &cx,
        );
    }
    n.event(
        Event::PenUp {
            x: ix + 140,
            y: iy + 44,
        },
        &cx,
    );
    let (_, ink) = note_text(pim);
    assert!(ink > 6, "the stroke kept ({ink} bytes)");
    // UNDO: the stroke goes.
    draw(&mut n, &cx);
    n.event(
        Event::PenUp {
            x: tool_key(5).x + 10,
            y: STRIP.y + 20,
        },
        &cx,
    );
    let (_, ink) = note_text(pim);
    assert_eq!(ink, 0);
}

#[test]
fn a_checklist_item_ticks_and_unticks() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        s.put(
            Kind::Note,
            None,
            &[
                (tag::TITLE, b"Shopping"),
                (tag::TEXT, b"[ ] Milk\n[ ] Stamps"),
            ],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut n = opened(19_723);
    n.show(View::Note(0));
    draw(&mut n, &cx);
    let (r, _) = n.checks[1];
    n.event(
        Event::PenUp {
            x: r.x + 10,
            y: r.y + 10,
        },
        &cx,
    );
    assert_eq!(note_text(pim).0, b"[ ] Milk\n[x] Stamps");
    draw(&mut n, &cx);
    let (r, _) = n.checks[1];
    n.event(
        Event::PenUp {
            x: r.x + 10,
            y: r.y + 10,
        },
        &cx,
    );
    assert_eq!(note_text(pim).0, b"[ ] Milk\n[ ] Stamps");
}

#[test]
fn typing_a_list_adds_items_and_return_starts_the_next() {
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    soft_right(&mut n, &cx);
    draw(&mut n, &cx);
    // LIST, then "Eggs", Return, "Tea".
    n.event(
        Event::PenUp {
            x: tool_key(4).x + 10,
            y: STRIP.y + 20,
        },
        &cx,
    );
    assert_eq!(n.keyboard(), Some(Field::Sentence));
    for &c in b"Eggs" {
        n.event(Event::Char(char::from(c)), &cx);
    }
    n.event(Event::Done, &cx);
    for c in "Théé".chars() {
        n.event(Event::Char(c), &cx);
    }
    // (a letter past ASCII goes whole, R1128)
    n.event(Event::Delete, &cx);
    assert_eq!(note_text(pim).0, "\x01\n[ ] Eggs\n[ ] Thé".as_bytes());
}

#[test]
fn ink_round_trips_with_each_stroke_s_style() {
    let a: &[(i16, i16)] = &[(0, 0), (10, 5), (300, 5), (300, 190)];
    let b: &[(i16, i16)] = &[(40, 40)];
    let mut out = [0u8; 256];
    let n = encode_styled(&[a, b], &[3, MARKER], &mut out).unwrap();
    let mut pts = [(0i16, 0i16); 64];
    let mut ends = [0u16; 8];
    let mut styles = [0u8; 8];
    let ns = decode_ink(&out[..n], &mut pts, &mut ends, &mut styles);
    assert_eq!(ns, 2);
    assert_eq!(&styles[..2], &[3, MARKER]);
    // The long steps were split but every point given is there.
    let first = &pts[..usize::from(ends[0])];
    for p in a {
        assert!(first.contains(p), "{p:?}");
    }
    assert_eq!(&pts[usize::from(ends[0])..usize::from(ends[1])], b);
    // Every cut of the field reads without a panic.
    for cut in 0..n {
        let _ = decode_ink(&out[..cut], &mut pts, &mut ends, &mut styles);
    }
}

#[test]
fn search_finds_by_title_and_text_and_the_menu_pins_papers_and_deletes() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        s.put(
            Kind::Note,
            None,
            &[(tag::TITLE, b"Garden"), (tag::TEXT, b"Plant tomatoes")],
        )
        .unwrap();
        s.put(
            Kind::Note,
            None,
            &[(tag::TITLE, b"Shopping"), (tag::TEXT, b"[ ] Milk")],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    assert_eq!(n.n_cards, 2);
    n.event(
        Event::PenUp {
            x: SEARCH.x + 10,
            y: SEARCH.y + 10,
        },
        &cx,
    );
    for &c in b"toma" {
        n.event(Event::Char(char::from(c)), &cx);
    }
    draw(&mut n, &cx);
    assert_eq!(n.n_cards, 1);
    // Open it: Menu, then PIN and PAPER (ruled to plain).
    let (r, _) = n.cards[0];
    n.event(
        Event::PenUp {
            x: r.x + 20,
            y: r.y + 20,
        },
        &cx,
    );
    draw(&mut n, &cx);
    soft_right(&mut n, &cx);
    n.event(
        Event::PenUp {
            x: STRIP.x + 20,
            y: STRIP.y + 20,
        },
        &cx,
    );
    n.event(
        Event::PenUp {
            x: menu_key(2, 6).x + 20,
            y: STRIP.y + 20,
        },
        &cx,
    );
    {
        let g = pim.borrow();
        let r = g.as_ref().unwrap().all(Kind::Note).next().unwrap();
        assert_eq!(r.num(tag::PINNED), Some(1));
        assert_eq!(r.num(tag::PAPER), Some(1));
        assert_eq!(r.text(tag::TEXT), b"Plant tomatoes");
    }
    // DELETE asks once, then deletes.
    let del = menu_key(5, 6).x + 20;
    draw(&mut n, &cx);
    n.event(
        Event::PenUp {
            x: del,
            y: STRIP.y + 20,
        },
        &cx,
    );
    assert_eq!(pim.borrow().as_ref().unwrap().all(Kind::Note).count(), 2);
    n.event(
        Event::PenUp {
            x: del,
            y: STRIP.y + 20,
        },
        &cx,
    );
    assert_eq!(pim.borrow().as_ref().unwrap().all(Kind::Note).count(), 1);
}

/// The class of 2026-11-14: an edit that rewrote the note whole dropped
/// the fields it didn't list (the paper was lost on the next stroke).
#[test]
fn typing_and_ink_keep_the_paper_colour_pin_and_unknown_fields() {
    let pim = store();
    let cx = ctx(pim);
    let paper = 1u32.to_le_bytes();
    let colour = 4u32.to_le_bytes();
    let one = 1u32.to_le_bytes();
    let id = pim
        .borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Note,
            None,
            &[
                (tag::TITLE, b"Kept"),
                (tag::TEXT, b"a"),
                (tag::PAPER, &paper),
                (tag::COLOUR, &colour),
                (tag::PINNED, &one),
                (99, b"later"),
            ],
        )
        .unwrap();
    let n = opened(19_723);
    assert!(append(&cx, id, 0, b"b"));
    n.set_num(&cx, id, tag::COLOUR, Some(2));
    let s = pim.borrow();
    let r = s.as_ref().unwrap().get(id).unwrap();
    assert_eq!(r.text(tag::TEXT), b"ab");
    assert_eq!(r.text(tag::TITLE), b"Kept");
    assert_eq!(r.num(tag::PAPER), Some(1));
    assert_eq!(r.num(tag::COLOUR), Some(2));
    assert_eq!(r.num(tag::PINNED), Some(1));
    assert_eq!(r.text(99), b"later");
}

/// A stroke from (`x0`, `y0`) going right `n` samples, `dy(k)` its rise.
pub(super) fn stroke(
    n: &mut Notes,
    cx: &Ctx,
    x0: u16,
    y0: u16,
    samples: u16,
    dy: impl Fn(u16) -> u16,
) {
    n.event(Event::PenDown { x: x0, y: y0 }, cx);
    for k in 1..samples {
        n.event(
            Event::PenMove {
                x: x0 + k * 6,
                y: y0 + dy(k),
            },
            cx,
        );
    }
    n.event(
        Event::PenUp {
            x: x0 + samples * 6,
            y: y0,
        },
        cx,
    );
}

#[test]
fn the_palette_picks_colour_and_size_and_a_stroke_keeps_both() {
    // 2026-11-14.
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    soft_right(&mut n, &cx);
    draw(&mut n, &cx);
    // The third well (red), the bold size: one tap each.
    let (w, k) = (well(2), size_key(2));
    n.event(
        Event::PenUp {
            x: w.x + 20,
            y: w.y + 20,
        },
        &cx,
    );
    n.event(
        Event::PenUp {
            x: k.x + 20,
            y: k.y + 20,
        },
        &cx,
    );
    assert_eq!((n.pen, n.size, n.tool), (2, 2, Tool::Pen));
    let (ix, iy) = n.ink_at.expect("an ink panel on screen");
    // A straight stroke of 30 samples: kept as its ends (thinned), in the
    // colour and size chosen.
    stroke(&mut n, &cx, ix + 20, iy + 40, 30, |_| 0);
    let g = pim.borrow();
    let rec = g
        .as_ref()
        .unwrap()
        .all(Kind::Note)
        .next()
        .expect("the note");
    let mut pts = [(0i16, 0i16); POINTS];
    let mut ends = [0u16; STROKES];
    let mut styles = [0u8; STROKES];
    let ns = decode_ink(rec.text(tag::INK), &mut pts, &mut ends, &mut styles);
    assert_eq!(ns, 1);
    assert_eq!(styles[0], 2 | SIZE_BOLD);
    assert!(ends[0] <= 4, "a line is its ends, not {} points", ends[0]);
    assert_eq!(pts[0], (20, 40));
}

#[test]
fn a_curve_keeps_its_shape_when_thinned() {
    let mut pts = [(0i16, 0i16); LIVE];
    // A wave: 60 samples, 6 px apart, 12 px high.
    for (k, p) in pts.iter_mut().enumerate().take(60) {
        let up = [0, 6, 10, 12, 10, 6, 0, -6, -10, -12, -10, -6];
        *p = (k as i16 * 6, up[k % 12]);
    }
    let before = pts;
    let n = simplify(&mut pts, &mut [8; LIVE], 60);
    assert!(n < 45, "{n}");
    // Every point left out lies within a pixel and a half of the kept line.
    for q in &before[..60] {
        let near = pts[..n].windows(2).any(|w| {
            let (ax, ay) = (i32::from(w[0].0), i32::from(w[0].1));
            let (dx, dy) = (i32::from(w[1].0) - ax, i32::from(w[1].1) - ay);
            let (px, py) = (i32::from(q.0) - ax, i32::from(q.1) - ay);
            let t = ((px * dx + py * dy) * 256 / (dx * dx + dy * dy).max(1)).clamp(0, 256);
            let (ex, ey) = (px - dx * t / 256, py - dy * t / 256);
            ex * ex + ey * ey <= 3
        });
        assert!(near, "{q:?} is off the thinned stroke");
    }
}

/// How many strokes the note and its ink pages hold, and how many pages;
/// every field whole strokes.
fn strokes_kept(pim: &core::cell::RefCell<Option<Store<'static>>>) -> (usize, usize) {
    let g = pim.borrow();
    let s = g.as_ref().unwrap();
    let mut count = 0;
    let note = s.all(Kind::Note).next().unwrap();
    for r in core::iter::once(note).chain(s.all(Kind::Ink)) {
        for field in [r.text(tag::INK), r.text(tag::INK_MORE)] {
            assert_eq!(split(field), field.len(), "a field ends mid-stroke");
            let mut at = 0;
            while let Some(n) = stroke_len(&field[at..]) {
                at += n;
                count += 1;
            }
        }
    }
    (count, s.all(Kind::Ink).count())
}

#[test]
fn ink_goes_on_past_one_record_and_a_full_note_says_so() {
    // 2026-11-14 (the first version held 48 strokes, the second a record's
    // room; now the ink goes on to pages of its own, R206).
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    soft_right(&mut n, &cx);
    draw(&mut n, &cx);
    let (ix, iy) = n.ink_at.expect("an ink panel on screen");
    // Zigzags: nothing for the thinning to drop, some 60 bytes a stroke.
    let zig = |n: &mut Notes, k: u16| {
        stroke(
            n,
            &cx,
            ix + 10 + (k % 5) * 30,
            iy + 40 + (k % 30) * 4,
            28,
            |s| {
                if s % 2 == 0 { 0 } else { 30 }
            },
        );
    };
    // Past one record: no notice, a page begun, every stroke kept.
    let mut kept = 0u16;
    while strokes_kept(pim).1 < 2 {
        zig(&mut n, kept);
        kept += 1;
        assert!(!n.ink_full && kept < 400, "stroke {kept}");
    }
    assert!(kept > 60, "a second page at {kept} strokes");
    assert_eq!(strokes_kept(pim).0, usize::from(kept));
    // Undo takes the last stroke (the last page's; the page with it once
    // it is empty), the eraser one of the note's own.
    n.undo(&cx, n.open_id().unwrap());
    assert_eq!(strokes_kept(pim), (usize::from(kept) - 1, 1));
    n.tool = Tool::Erase;
    stroke(&mut n, &cx, ix + 10, iy + 40, 4, |_| 0);
    assert_eq!(strokes_kept(pim).0, usize::from(kept) - 2);
    n.tool = Tool::Pen;
    // To the last page's end: then it says so, and drops nothing kept.
    let mut more = 0u16;
    while !n.ink_full {
        zig(&mut n, more);
        more += 1;
        assert!(more < 4000);
    }
    let (count, pages) = strokes_kept(pim);
    assert_eq!(pages, PAGES);
    assert_eq!(count, usize::from(kept) - 2 + usize::from(more) - 1);
    // The eraser makes room: the notice goes.
    n.tool = Tool::Erase;
    stroke(&mut n, &cx, ix + 10, iy + 40, 4, |_| 0);
    assert!(!n.ink_full);
    assert_eq!(strokes_kept(pim).0, count - 1);
    // Deleted, its pages go with it.
    soft_right(&mut n, &cx);
    for _ in 0..2 {
        n.event(
            Event::PenUp {
                x: menu_key(5, 6).x + 20,
                y: STRIP.y + 20,
            },
            &cx,
        );
    }
    let g = pim.borrow();
    let s = g.as_ref().unwrap();
    assert_eq!(s.all(Kind::Note).count() + s.all(Kind::Ink).count(), 0);
}

/// `n` notes "Note 00".., the third pinned, the second a checklist.
fn many(pim: &core::cell::RefCell<Option<Store<'static>>>, n: u8) {
    let mut g = pim.borrow_mut();
    let s = g.as_mut().unwrap();
    let one = 1u32.to_le_bytes();
    for k in 0..n {
        let title = [b'N', b'o', b't', b'e', b' ', b'0' + k / 10, b'0' + k % 10];
        let text: &[u8] = if k == 1 {
            b"[ ] Milk\n[x] Stamps"
        } else {
            b"A line\nAnother"
        };
        let mut fields = vec![(tag::TITLE, &title[..]), (tag::TEXT, text)];
        if k == 2 {
            fields.push((tag::PINNED, &one));
        }
        s.put(Kind::Note, None, &fields).unwrap();
    }
}

#[test]
fn the_home_leads_with_the_pinned_sheet_and_its_tabs_filter() {
    let pim = store();
    many(pim, 4);
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    // The pinned note first, the whole width; the rest two columns.
    assert_eq!(n.n_cards, 4);
    let (sheet, place) = n.cards[0];
    assert_eq!((sheet.w, place), (WIDE, 2));
    assert!(
        n.cards[1..4]
            .iter()
            .all(|(r, _)| r.w < WIDE / 2 && r.y > sheet.y + sheet.h)
    );
    // The foot's tabs: Pinned shows it alone, Lists the checklist, Ink none.
    for (tab, cards) in [(1, 1), (2, 1), (3, 0), (0, 4)] {
        let r = kit::foot_tab(FILTERS.len(), tab);
        n.event(
            Event::PenDown {
                x: r.x + 20,
                y: r.y + 10,
            },
            &cx,
        );
        n.event(
            Event::PenUp {
                x: r.x + 20,
                y: r.y + 10,
            },
            &cx,
        );
        draw(&mut n, &cx);
        assert_eq!(n.n_cards, cards, "tab {tab}");
    }
    // The D-pad: down shows the first note chosen, down again the next,
    // the centre opens it; left and right step the tabs.
    n.event(Event::Key(Key::Down), &cx);
    n.event(Event::Key(Key::Down), &cx);
    n.event(Event::Key(Key::Enter), &cx);
    assert_eq!(n.view, View::Note(0));
    n.event(Event::Key(Key::SoftLeft), &cx);
    n.event(Event::Key(Key::Right), &cx);
    assert_eq!(n.filter, 1);
}

#[test]
fn every_note_is_within_reach_a_page_at_a_time() {
    // The grid left out what did not fit, with no way to it but search;
    // then it turned pages. R414: one list the stylus moves, every sheet
    // reached by dragging it up; the D-pad keeps its sheet in view.
    let pim = store();
    many(pim, 23);
    let cx = ctx(pim);
    let mut n = opened(19_723);
    let mut seen = [false; 23];
    for _ in 0..40 {
        draw(&mut n, &cx);
        assert!(n.n_cards > 0);
        for &(_, place) in &n.cards[..n.n_cards] {
            seen[usize::from(place)] = true;
        }
        let before = n.home_scroll.offset();
        n.event(Event::PenDown { x: 240, y: 400 }, &cx);
        n.event(Event::PenMove { x: 240, y: 350 }, &cx);
        n.event(Event::PenMove { x: 240, y: 300 }, &cx);
        n.event(Event::PenUp { x: 240, y: 300 }, &cx);
        if n.home_scroll.offset() == before {
            break;
        }
    }
    assert!(seen.iter().all(|&s| s), "{seen:?}");
    assert!(n.home_scroll.offset() > 0);
    // Back to the top by dragging down.
    for _ in 0..40 {
        n.event(Event::PenDown { x: 240, y: 200 }, &cx);
        n.event(Event::PenMove { x: 240, y: 300 }, &cx);
        n.event(Event::PenMove { x: 240, y: 400 }, &cx);
        n.event(Event::PenUp { x: 240, y: 400 }, &cx);
        if n.home_scroll.offset() <= 0 {
            break;
        }
    }
    assert!(n.home_scroll.offset() <= 0);
    // The D-pad to the last sheet: it is brought into view.
    draw(&mut n, &cx);
    for _ in 0..30 {
        n.event(Event::Key(Key::Down), &cx);
        draw(&mut n, &cx);
    }
    assert_eq!(usize::from(n.sel), usize::from(n.next) - 1);
    let (t, h) = n.home_at[usize::from(n.sel)];
    let off = n.home_scroll.offset();
    assert!(
        t >= off && t + i32::from(h) <= off + i32::from(n.home_view.h),
        "in view"
    );
}

#[test]
fn the_dpad_reaches_an_open_note_s_tools_colours_sizes_and_menu() {
    // R203: the D-pad in every screen of every app.
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    soft_right(&mut n, &cx);
    draw(&mut n, &cx);
    assert!(matches!(n.view, View::Note(_)));
    // Every target is within the arrows' reach of the first.
    let reach = |n: &Notes| {
        let (t, k) = n.note_targets();
        let mut seen = std::vec![t[0]];
        let mut at = 0;
        while at < seen.len() {
            for key in [Key::Up, Key::Down, Key::Left, Key::Right] {
                let mut f = kit::Focus::default();
                f.set(seen[at]);
                if f.step(key, t[..k].iter().copied())
                    && let Some(r) = f.rect()
                    && !seen.contains(&r)
                {
                    seen.push(r);
                }
            }
            at += 1;
        }
        (seen.len(), k)
    };
    let (seen, all) = reach(&n);
    // The tools (EDIT too), wells and sizes, the three-dot key (R412), ZOOM, the title
    // and the folder key.
    assert_eq!((seen, all), (21, 21));
    // The first arrow lands on the first colour well; right, and the
    // centre: the pen takes the second colour.
    n.event(Event::Key(Key::Down), &cx);
    assert_eq!(n.focus.rect(), Some(well(0)));
    n.event(Event::Key(Key::Right), &cx);
    n.event(Event::Key(Key::Enter), &cx);
    assert_eq!(n.pen, 1);
    // Down to the tools; the eraser by the centre.
    n.event(Event::Key(Key::Down), &cx);
    n.event(Event::Key(Key::Right), &cx);
    n.event(Event::Key(Key::Enter), &cx);
    assert!(
        n.tool == Tool::Erase || n.tool == Tool::Marker,
        "{:?}",
        n.tool
    );
    // The menu's keys take the arrows while it is up: PIN by the centre.
    soft_right(&mut n, &cx);
    assert_eq!(reach(&n), (7, 7), "the strip and the three-dot key");
    n.event(Event::Key(Key::Down), &cx);
    n.event(Event::Key(Key::Enter), &cx);
    let g = pim.borrow();
    let r = g.as_ref().unwrap().all(Kind::Note).next().unwrap();
    assert_eq!(r.num(tag::PINNED), Some(1));
}

#[test]
fn a_search_s_match_is_found_for_the_highlighter() {
    assert_eq!(rp_app::words::find(b"Plant tomatoes", b"TOMA"), Some(6..10));
    assert_eq!(rp_app::words::find(b"Plant tomatoes", b"plant"), Some(0..5));
    assert_eq!(rp_app::words::find(b"Plant", b"plants"), None);
    assert_eq!(rp_app::words::find(b"Plant", b""), None);
}

#[test]
fn redo_puts_back_what_undo_took_strokes_and_typing() {
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    soft_right(&mut n, &cx);
    draw(&mut n, &cx);
    let id = n.open_id().unwrap();
    let (ix, iy) = n.ink_at.expect("an ink panel on screen");
    let tap = |n: &mut Notes, k: usize| {
        let r = tool_key(k);
        n.event(
            Event::PenDown {
                x: r.x + 9,
                y: r.y + 9,
            },
            &cx,
        );
        n.event(
            Event::PenUp {
                x: r.x + 9,
                y: r.y + 9,
            },
            &cx,
        );
    };
    // The eight keys lie inside the strip, apart.
    for k in 0..TOOLS.len() {
        let r = tool_key(k);
        assert!(r.x >= STRIP.x && r.right() <= STRIP.right(), "{k}");
        assert!(k == 0 || tool_key(k - 1).right() < r.x);
    }
    // Three strokes; two undone, one put back, in order.
    for k in 0..3 {
        stroke(&mut n, &cx, ix + 10, iy + 20 + k * 30, 12, |s| {
            if s % 2 == 0 { 0 } else { 9 }
        });
    }
    let ink = |pim: &core::cell::RefCell<Option<Store<'static>>>| {
        let g = pim.borrow();
        g.as_ref().unwrap().get(id).unwrap().text(tag::INK).to_vec()
    };
    let three = ink(pim);
    tap(&mut n, 5);
    let two = ink(pim);
    tap(&mut n, 5);
    assert!(ink(pim).len() < two.len() && two.len() < three.len());
    tap(&mut n, 6);
    assert_eq!(ink(pim), two);
    tap(&mut n, 6);
    assert_eq!(ink(pim), three);
    // Nothing more to put back: REDO does nothing.
    tap(&mut n, 6);
    assert_eq!(ink(pim), three);
    // A new stroke forgets what was undone.
    tap(&mut n, 5);
    stroke(&mut n, &cx, ix + 200, iy + 20, 12, |_| 0);
    let now = ink(pim);
    tap(&mut n, 6);
    assert_eq!(ink(pim), now);
    // Typing: letters undone and put back.
    tap(&mut n, 3);
    for &c in b"Milk" {
        n.event(Event::Char(char::from(c)), &cx);
    }
    let text = |pim: &core::cell::RefCell<Option<Store<'static>>>| {
        let g = pim.borrow();
        g.as_ref()
            .unwrap()
            .get(id)
            .unwrap()
            .text(tag::TEXT)
            .to_vec()
    };
    let typed = text(pim);
    assert!(typed.ends_with(b"Milk"));
    n.event(Event::Delete, &cx);
    n.event(Event::Delete, &cx);
    assert!(text(pim).ends_with(b"Mi"));
    assert_eq!(ink(pim), now, "backspace takes letters, not strokes");
    tap(&mut n, 6);
    tap(&mut n, 6);
    assert_eq!(text(pim), typed);
}

#[test]
fn the_marker_takes_a_colour_and_stays_the_marker() {
    // The user on the X51v, 2026-11-15.
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    soft_right(&mut n, &cx);
    draw(&mut n, &cx);
    let tap = |n: &mut Notes, r: Rect| {
        n.event(
            Event::PenDown {
                x: r.x + 9,
                y: r.y + 9,
            },
            &cx,
        );
        n.event(
            Event::PenUp {
                x: r.x + 9,
                y: r.y + 9,
            },
            &cx,
        );
    };
    tap(&mut n, tool_key(1));
    assert_eq!(n.style(), MARKER, "its own yellow until a colour is chosen");
    tap(&mut n, well(2));
    assert_eq!(n.tool, Tool::Marker);
    assert_eq!(n.style(), MARKER | MARKER_HUE | 2);
    assert_eq!(n.pen, 0, "the pen keeps its own colour");
    // The stroke is painted in that colour, see-through.
    let mut px = std::vec![0u32; 448 * 352];
    paint_over(
        &mut px,
        448,
        352,
        &[&[(40, 40), (120, 40)]],
        &[n.style()],
        None,
    );
    let c = px[40 * 448 + 80];
    assert_eq!(c & 0x00FF_FFFF, PEN[2] & 0x00FF_FFFF);
    assert!((c >> 24) < 0x80 && (c >> 24) > 0x40);
    // The pen's key, then a well: the pen in that colour, as before.
    tap(&mut n, tool_key(0));
    tap(&mut n, well(4));
    assert_eq!((n.tool, n.pen), (Tool::Pen, 4));
}

#[test]
fn a_note_full_of_ink_still_takes_typing() {
    // The user on the X51v, 2026-11-15 (the note's record was full of its
    // ink, and the typing was refused without a word).
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    soft_right(&mut n, &cx);
    draw(&mut n, &cx);
    let id = n.open_id().unwrap();
    let (ix, iy) = n.ink_at.expect("an ink panel on screen");
    // Ink well past the note's own record, onto a page.
    let mut k = 0u16;
    while strokes_kept(pim).1 < 1 {
        stroke(
            &mut n,
            &cx,
            ix + 10 + (k % 5) * 30,
            iy + 40 + (k % 30) * 4,
            28,
            |s| {
                if s % 2 == 0 { 0 } else { 30 }
            },
        );
        k += 1;
        assert!(k < 400);
    }
    {
        let g = pim.borrow();
        let r = g.as_ref().unwrap().get(id).unwrap();
        assert!(r.text(tag::INK).len() <= OWN_INK && r.text(tag::INK_MORE).is_empty());
    }
    // LIST: an item typed and kept, a long one too.
    let r = tool_key(4);
    n.event(
        Event::PenDown {
            x: r.x + 9,
            y: r.y + 9,
        },
        &cx,
    );
    n.event(
        Event::PenUp {
            x: r.x + 9,
            y: r.y + 9,
        },
        &cx,
    );
    for _ in 0..40 {
        for &c in b"Bread and butter, milk, eggs. " {
            n.event(Event::Char(char::from(c)), &cx);
        }
    }
    assert!(!n.text_full);
    let g = pim.borrow();
    let text = g
        .as_ref()
        .unwrap()
        .get(id)
        .unwrap()
        .text(tag::TEXT)
        .to_vec();
    assert!(text.len() > 1200 && text.windows(4).any(|w| w == b"[ ] "));
    drop(g);
    // A note of the first pages' kind (ink in both its fields, the record
    // full): the typing moves the second field to a page and is kept.
    let old = {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let mut field = std::vec::Vec::new();
        let mut one = [0u8; 600];
        let len = encode_styled(&[&[(5, 5), (60, 9), (90, 40)]], &[0], &mut one).unwrap();
        while field.len() + len <= rp_pim::store::TEXT_MAX {
            field.extend_from_slice(&one[..len]);
        }
        s.put(
            Kind::Note,
            None,
            &[
                (tag::TEXT, &[INK_LINE]),
                (tag::INK, &field),
                (tag::INK_MORE, &field),
            ],
        )
        .unwrap()
    };
    let before = strokes_kept_of(pim, old);
    // (Enough text that the record cannot hold it beside both fields.)
    assert!(text_op(&cx, old, &doc::Edit::Push(&b"hello".repeat(60))).is_ok());
    assert_eq!(strokes_kept_of(pim, old), before, "no stroke lost");
    let g = pim.borrow();
    let r = g.as_ref().unwrap().get(old).unwrap();
    assert!(r.text(tag::TEXT).ends_with(b"hello") && r.text(tag::INK_MORE).is_empty());
}

/// The strokes of note `id` and of its pages.
fn strokes_kept_of(pim: &core::cell::RefCell<Option<Store<'static>>>, id: u32) -> usize {
    let g = pim.borrow();
    let s = g.as_ref().unwrap();
    let mut count = 0;
    let own = s.get(id).unwrap();
    let pages = s.all(Kind::Ink).filter(|r| r.num(tag::PARENT) == Some(id));
    for r in core::iter::once(own).chain(pages) {
        for field in [r.text(tag::INK), r.text(tag::INK_MORE)] {
            let mut at = 0;
            while let Some(n) = stroke_len(&field[at..]) {
                at += n;
                count += 1;
            }
        }
    }
    count
}

#[test]
fn a_long_press_on_a_sheet_offers_delete() {
    // 2026-11-15.
    let pim = store();
    many(pim, 4);
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    let (r, place) = n.cards[1];
    let id = n.rows[usize::from(place)].unwrap().id;
    let (x, y) = (r.x + 30, r.y + 12);
    // A short tap opens the note, as before.
    n.event(Event::PenDown { x, y }, &cx);
    n.event(Event::Tick, &cx);
    n.event(Event::PenUp { x, y }, &cx);
    assert!(matches!(n.view, View::Note(_)));
    n.event(Event::Key(Key::SoftLeft), &cx);
    draw(&mut n, &cx);
    // Held: Delete offered on the sheet; the lift leaves it; a tap
    // elsewhere keeps the note.
    assert_eq!(n.event(Event::PenDown { x, y }, &cx), Reply::Animate);
    let mut ticks = 0;
    while n.event(Event::Tick, &cx) == Reply::Animate {
        ticks += 1;
        assert!(ticks < 40);
    }
    assert_eq!(n.ask, Some(place));
    n.event(Event::PenUp { x, y }, &cx);
    assert_eq!((n.view, n.ask), (View::Home, Some(place)));
    draw(&mut n, &cx);
    n.event(Event::PenDown { x: 5, y: 300 }, &cx);
    n.event(Event::PenUp { x: 5, y: 300 }, &cx);
    assert_eq!(n.ask, None);
    assert_eq!(pim.borrow().as_ref().unwrap().all(Kind::Note).count(), 4);
    // Held again, and its key: the note goes.
    draw(&mut n, &cx);
    n.event(Event::PenDown { x, y }, &cx);
    while n.event(Event::Tick, &cx) == Reply::Animate {}
    n.event(Event::PenUp { x, y }, &cx);
    draw(&mut n, &cx);
    let key = n.ask_key;
    n.event(
        Event::PenDown {
            x: key.x + 9,
            y: key.y + 9,
        },
        &cx,
    );
    n.event(
        Event::PenUp {
            x: key.x + 9,
            y: key.y + 9,
        },
        &cx,
    );
    let g = pim.borrow();
    assert!(g.as_ref().unwrap().get(id).is_none());
    assert_eq!(g.as_ref().unwrap().all(Kind::Note).count(), 3);
    // A drag is no hold.
    drop(g);
    draw(&mut n, &cx);
    let (r, _) = n.cards[0];
    n.event(
        Event::PenDown {
            x: r.x + 30,
            y: r.y + 12,
        },
        &cx,
    );
    n.event(
        Event::PenMove {
            x: r.x + 30,
            y: r.y + 40,
        },
        &cx,
    );
    for _ in 0..40 {
        n.event(Event::Tick, &cx);
    }
    assert_eq!(n.ask, None);
}

/// The coverage at pixel (x, y) of a sheet's layer (0-15).
fn cover_at(words: &[u32], x: usize, y: usize) -> u32 {
    let i = y * 448 + x;
    let shift = 8 * ((i / 2) % 4) as u32 + if i.is_multiple_of(2) { 4 } else { 0 };
    (words[i / 8] >> shift) & 15
}

#[test]
fn the_whole_sheet_takes_ink_a_layer_a_colour() {
    // The user on the X51v, 2026-11-15 (twice). The brush into a layer:
    // full coverage along the stroke, none away from it, only for the
    // layer's own colour, down to the last rows.
    let mut words = std::vec![0u32; 56 * 352];
    let black = stroke_colour(0);
    let blue = stroke_colour(1);
    paint_cover(&mut words, &[&[(40, 340), (400, 340)]], &[0], black);
    assert!(cover_at(&words, 200, 340) >= 12, "the stroke: nearly full");
    assert_eq!(cover_at(&words, 200, 300), 0);
    paint_cover(&mut words, &[&[(40, 20), (400, 20)]], &[1], black);
    assert_eq!(cover_at(&words, 200, 20), 0, "another colour's stroke");
    // The marker's is see-through: its opacity is in the coverage.
    let mut m = std::vec![0u32; 56 * 352];
    paint_cover(
        &mut m,
        &[&[(40, 100), (400, 100)]],
        &[MARKER],
        stroke_colour(MARKER),
    );
    let c = cover_at(&m, 200, 100);
    assert!((5..=8).contains(&c), "{c}");
    assert_ne!(black, blue);
    // In the app: strokes at the sheet's foot are kept where they were
    // written, and a touch on a list's tick box ticks it, no stroke.
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    soft_right(&mut n, &cx);
    draw(&mut n, &cx);
    let id = n.open_id().unwrap();
    let (ix, iy) = n.ink_at.expect("the sheet");
    assert_eq!(n.ink_at, Some(INK_AT));
    // The sheet runs from under the title to the tray.
    assert!(iy + INK_H <= TRAY.y && iy + INK_H >= TRAY.y - 8);
    stroke(&mut n, &cx, ix + 20, iy + 330, 20, |_| 0);
    let g = pim.borrow();
    let ink = g.as_ref().unwrap().get(id).unwrap().text(tag::INK).to_vec();
    drop(g);
    let mut pts = [(0i16, 0i16); 255];
    let len = stroke_len(&ink).expect("a stroke kept");
    let (_, k) = unpack(&ink[..len], &mut pts);
    assert!(pts[..k].iter().all(|p| p.1 == 330), "{:?}", &pts[..k]);
    // A list item; its box takes the touch.
    let r = tool_key(4);
    n.event(
        Event::PenDown {
            x: r.x + 9,
            y: r.y + 9,
        },
        &cx,
    );
    n.event(
        Event::PenUp {
            x: r.x + 9,
            y: r.y + 9,
        },
        &cx,
    );
    for &c in b"Milk" {
        n.event(Event::Char(char::from(c)), &cx);
    }
    n.event(Event::Done, &cx);
    let r = tool_key(0);
    n.event(
        Event::PenDown {
            x: r.x + 9,
            y: r.y + 9,
        },
        &cx,
    );
    n.event(
        Event::PenUp {
            x: r.x + 9,
            y: r.y + 9,
        },
        &cx,
    );
    draw(&mut n, &cx);
    assert!(n.n_checks > 0);
    let (b, _) = n.checks[0];
    let before = strokes_kept(pim).0;
    n.event(
        Event::PenDown {
            x: b.x + 6,
            y: b.y + 6,
        },
        &cx,
    );
    n.event(
        Event::PenUp {
            x: b.x + 6,
            y: b.y + 6,
        },
        &cx,
    );
    assert_eq!(strokes_kept(pim).0, before, "no stroke from a tick");
    let g = pim.borrow();
    let text = g
        .as_ref()
        .unwrap()
        .get(id)
        .unwrap()
        .text(tag::TEXT)
        .to_vec();
    assert!(
        text.windows(4).any(|w| w == b"[x] "),
        "{:?}",
        std::string::String::from_utf8_lossy(&text)
    );
}

/// The right softkey as the tests knew it: in a note, its actions' strip
/// (since R412 reached by the three-dot menu, whose picks open the same
/// strip; [`the_three_dot_menu_opens_a_notes_actions`] checks that road).
pub(crate) fn soft_right(n: &mut Notes, cx: &Ctx) -> Reply {
    if matches!(n.view, View::Note(_)) {
        n.menu = !n.menu;
        n.menu_row = 0;
        n.confirm_delete = false;
        n.focus.clear();
        return Reply::Redraw;
    }
    n.event(Event::Key(Key::SoftRight), cx)
}

#[test]
fn the_three_dot_menu_opens_a_notes_actions() {
    // R412: Notes' Menu softkey moved onto the kit's three-dot key; its
    // picks do what the strip's keys did.
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    n.event(Event::Key(Key::SoftRight), &cx);
    draw(&mut n, &cx);
    assert!(matches!(n.view, View::Note(_)));
    let tap = |n: &mut Notes, r: Rect| {
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        n.event(Event::PenDown { x, y }, &cx);
        n.event(Event::PenUp { x, y }, &cx)
    };
    tap(&mut n, rp_app::menu::MORE);
    assert!(n.more.is_open());
    draw(&mut n, &cx);
    // Pin, the first action.
    tap(&mut n, rp_app::menu::Menu::row(7, 0));
    draw(&mut n, &cx);
    let pinned = pim
        .borrow()
        .as_ref()
        .unwrap()
        .all(Kind::Note)
        .next()
        .unwrap()
        .num(tag::PINNED);
    assert_eq!(pinned, Some(1));
    assert!(!n.menu, "the strip stays closed for a pin");
    // Export goes on to the strip's formats.
    tap(&mut n, rp_app::menu::MORE);
    draw(&mut n, &cx);
    tap(&mut n, rp_app::menu::Menu::row(7, 3));
    assert!(n.menu && n.menu_row == 1);
    // Settings: the paper of new notes, kept.
    soft_right(&mut n, &cx);
    tap(&mut n, rp_app::menu::MORE);
    draw(&mut n, &cx);
    tap(&mut n, rp_app::menu::Menu::row(7, 7));
    assert_eq!(n.page, Some(rp_app::menu::Pick::Settings));
    draw(&mut n, &cx);
    let r = n.set_rows[0];
    tap(&mut n, r);
    assert_eq!(n.prefs[0], 1);
    n.event(Event::Key(Key::SoftLeft), &cx);
    assert_eq!(n.page, None);
}

/// Zoomed in, the band that slides the sheet lies under the three-dot
/// menu's Delete row: the menu has the tap, and the note goes (R689).
#[test]
fn zoomed_in_the_menus_every_row_still_answers() {
    let pim = store();
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    n.event(Event::Key(Key::SoftRight), &cx);
    draw(&mut n, &cx);
    let tap = |n: &mut Notes, r: Rect| {
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        n.event(Event::PenDown { x, y }, &cx);
        n.event(Event::PenUp { x, y }, &cx)
    };
    tap(&mut n, ZOOM_KEY);
    draw(&mut n, &cx);
    let row = rp_app::menu::Menu::row(7, 5);
    let (x, y) = (row.x + row.w / 2, row.y + row.h / 2);
    assert!(n.zoom && n.pan_band().contains_point(x, y));
    tap(&mut n, rp_app::menu::MORE);
    draw(&mut n, &cx);
    tap(&mut n, row);
    assert!(n.confirm_delete, "Delete asks");
    draw(&mut n, &cx);
    tap(&mut n, menu_key(5, 6));
    assert_eq!(pim.borrow().as_ref().unwrap().all(Kind::Note).count(), 0);
}

/// R697 (the recording, kits os-0022 and os-0023): no app's band draws
/// over the title bar, whatever clip the app has set. The band's glass
/// was tucked 14 rows above its top "under" the bar, but the bar is drawn
/// first, so the glass covered the Start key's lower part in every app.
/// Every command the band draws is checked with its clip.
#[test]
fn no_apps_band_draws_over_the_title_bar() {
    let pim = Box::leak(Box::new(core::cell::RefCell::new(None)));
    let cx = ctx(pim);
    for clip in [None, Some(rp_draw::Rect::new(0, 0, 480, 640))] {
        let mut f = Box::new(Frame::new());
        f.clip(clip);
        // Weather's summary is live (the sky now), a variable as in the app:
        // a fixed line there would be a tagline (R663's guard).
        let sky: &[u8] = b"Sunny";
        let y = rp_app::kit::large_title(
            &mut f,
            &cx,
            rp_app::kit::BAND_TOP,
            b"Weather",
            sky,
            0xFF33_99FF,
        );
        assert_eq!(y, rp_app::kit::BAND_TOP + rp_app::kit::TITLE_BAND);
        let mut drawn = 0;
        for (c, clip) in f.cmds_clipped() {
            let r = match *c {
                rp_draw::Cmd::Fill { r, .. } | rp_draw::Cmd::Panel { r, .. } => r,
                _ => continue,
            };
            let seen = r.intersect(&clip);
            if seen.w == 0 || seen.h == 0 {
                continue;
            }
            drawn += 1;
            assert!(
                seen.y >= rp_app::kit::BAND_TOP,
                "{c:?} shows from row {} in the title bar (clip {clip:?})",
                seen.y
            );
        }
        assert!(drawn > 0, "the band drew");
        // and the app's own clip is given back after the band
        assert_eq!(f.clip_now(), clip.unwrap_or(rp_draw::NO_CLIP));
    }
}

/// Notes' home at rest is sheets down to the page's foot, the ones cut there
/// drawn and faded (finding 23: from f131f37de on they were left out whole, so
/// a sheet that didn't fit vanished). The D-pad reaches every sheet.
#[test]
fn the_sheets_under_a_pinned_one_show_at_rest() {
    let pim = store();
    let one = 1u32.to_le_bytes();
    for k in 0..12u8 {
        let title = [b'N', b'o', b't', b'e', b' ', b'A' + k];
        // (of all heights, so the two columns' ends never meet)
        let text = &b"one\ntwo\nthree"[..[3, 7, 13, 7, 13][usize::from(k) % 5]];
        let mut fields = std::vec![(tag::TITLE, &title[..]), (tag::TEXT, text)];
        if k == 0 {
            fields.push((tag::PINNED, &one[..]));
        }
        pim.borrow_mut()
            .as_mut()
            .unwrap()
            .put(Kind::Note, None, &fields)
            .unwrap();
    }
    let cx = ctx(pim);
    let mut n = opened(19_723);
    // (the very first frame too: a still page isn't drawn again)
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut n, &mut f, &cx);
    let (win, _) = f.moving().expect("the sheets' window");
    let foot = win.bottom();
    assert!(foot + 16 > n.home_view.bottom(), "{win:?} ends early");
    let (order, no) = n.order();
    let sheets = std::vec::Vec::from(&n.cards[..n.n_cards]);
    assert!(sheets.len() >= 3, "{sheets:?}");
    // One is cut by the foot, and it is drawn there, then faded over.
    let cut = (0..no).any(|k| {
        let (y, h) = n.home_at[k];
        let y = i32::from(n.home_view.y) + y;
        y < i32::from(foot) && y + i32::from(h) > i32::from(foot)
    });
    assert!(cut, "no sheet to cut: the test shows nothing");
    let faded = f.cmds().any(
        |c| matches!(c, rp_app::Cmd::Fade { r, up: false, .. } if r.bottom() == foot && r.h > 0),
    );
    assert!(faded, "the cut sheet doesn't fade");
    for k in 0..no {
        let y = i32::from(n.home_view.y) + n.home_at[k].0;
        let there = sheets.iter().any(|s| s.1 == order[k]);
        assert_eq!(there, y < i32::from(foot), "sheet {k}: left out");
    }
    // The D-pad down through all of them.
    n.home_scroll.top();
    draw(&mut n, &cx);
    for k in 0..no {
        n.event(Event::Key(Key::Down), &cx);
        draw(&mut n, &cx);
        let sel = order[usize::from(n.sel)];
        assert!(
            n.cards[..n.n_cards]
                .iter()
                .any(|(r, p)| *p == sel && r.h >= 64),
            "press {k}: the sheet in focus, {sel}, isn't shown"
        );
    }
    assert_eq!(usize::from(n.sel) + 1, no, "the last one reached");
}

#[test]
fn settings_your_apps_opens_notes_on_its_settings_page() {
    // R775 (full-screen-apps.md F6): Settings > YOUR APPS opens Notes
    // straight on its settings page; Back leaves it for the notes.
    let pim = store();
    let cx = ctx(pim);
    let mut slot = Box::new(core::mem::MaybeUninit::<Notes>::uninit());
    let n = opened_in(&mut slot, 19_723, rp_app::INTENT_SETTINGS);
    assert_eq!(n.page, Some(rp_app::menu::Pick::Settings));
    draw(n, &cx);
    n.event(Event::Key(Key::SoftLeft), &cx);
    assert_eq!(n.page, None);
}

/// R692: a chosen note shows its check whichever sheet it is on: the large
/// one that leads the page had none (seen in a preview, before it went to
/// the user, 2026-12-26).
#[test]
fn a_chosen_note_shows_its_check_on_the_large_sheet_too() {
    let pim = store();
    let one = 1u32.to_le_bytes();
    for title in [&b"First"[..], b"Second"] {
        let fields = [(tag::TITLE, title), (tag::PINNED, &one[..])];
        pim.borrow_mut()
            .as_mut()
            .unwrap()
            .put(Kind::Note, None, &fields)
            .unwrap();
    }
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    n.picked(menu::Pick::Action(3), &cx);
    let keys = |n: &mut Notes| {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *n, &mut f, &cx);
        // (with no picture's slot the check is a lit key)
        f.cmds()
            .filter(|c| matches!(c, rp_app::Cmd::Panel { .. } | rp_app::Cmd::Pic { .. }))
            .count()
    };
    let none = keys(&mut n);
    let sheets = [n.cards[0].0, n.cards[1].0];
    assert!(
        sheets[0].w > sheets[1].w,
        "the large sheet, then a small one"
    );
    for (k, r) in sheets.into_iter().enumerate() {
        let (x, y) = (r.x + 9, r.y + 9);
        n.event(Event::PenDown { x, y }, &cx);
        n.event(Event::PenUp { x, y }, &cx);
        assert_eq!(keys(&mut n), none + k + 1, "sheet {k}'s check");
    }
}

/// R692 (design pick A): a note held offers "Select several" beside
/// Delete; then taps choose, the check in each one's corner, and the
/// softkey deletes them together once it has asked.
#[test]
fn a_note_held_chooses_several_and_deletes_them_together() {
    let pim = store();
    many(pim, 5);
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    let count = || {
        let g = pim.borrow();
        g.as_ref().unwrap().all(Kind::Note).count()
    };
    let tap = |n: &mut Notes, r: Rect| {
        let (x, y) = (r.x + 9, r.y + 9);
        n.event(Event::PenDown { x, y }, &cx);
        n.event(Event::PenUp { x, y }, &cx);
        draw(n, &cx);
    };
    let (r, place) = n.cards[1];
    let (x, y) = (r.x + 30, r.y + 12);
    n.event(Event::PenDown { x, y }, &cx);
    while n.event(Event::Tick, &cx) == Reply::Animate {}
    n.event(Event::PenUp { x, y }, &cx);
    draw(&mut n, &cx);
    assert_eq!(n.ask, Some(place));
    assert!(n.several_key.bottom() < n.ask_key.y, "two keys, apart");
    let key = n.several_key;
    tap(&mut n, key);
    assert_eq!(n.softkeys(), ("Cancel", "Delete 1"));
    let other = n.cards[0].0;
    tap(&mut n, other);
    assert_eq!((n.view, n.softkeys().1), (View::Home, "Delete 2"));
    n.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!((n.softkeys().1, count()), ("Tap again", 5));
    n.event(Event::Key(Key::SoftRight), &cx);
    draw(&mut n, &cx);
    assert_eq!((n.softkeys(), count()), (("Back", "New"), 3));
    // The menu's row begins it for the D-pad, whose centre key chooses.
    n.picked(menu::Pick::Action(3), &cx);
    n.event(Event::Key(Key::Down), &cx);
    n.event(Event::Key(Key::Enter), &cx);
    assert_eq!((n.view, n.softkeys()), (View::Home, ("Cancel", "Delete 1")));
    n.event(Event::Key(Key::SoftLeft), &cx);
    assert_eq!((n.softkeys(), count()), (("Back", "New"), 3));
}

/// Every note is on the home, found and opened (24 were, and the rest in
/// no list), and a checklist is one wherever in the note it starts.
#[test]
fn two_hundred_notes_are_all_on_the_home() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for k in 0..200u32 {
            let title = std::format!("Note {k:03}");
            let when = (1000 + k).to_le_bytes();
            let text: &[u8] = if k == 7 {
                b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n[ ] milk"
            } else {
                b"Words"
            };
            s.put(
                Kind::Note,
                None,
                &[
                    (tag::TITLE, title.as_bytes()),
                    (tag::TEXT, text),
                    (tag::CHANGED, &when),
                ],
            )
            .unwrap();
        }
    }
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    let (order, no) = n.order();
    assert_eq!((no, n.n_more), (200, 0));
    let title = |n: &Notes, k: u8| n.rows[usize::from(k)].unwrap().title;
    assert_eq!(title(&n, order[0]).get(), b"Note 199", "last changed first");
    assert_eq!(title(&n, order[199]).get(), b"Note 000");
    // The D-pad walks to the last of them and opens it.
    for _ in 0..200 {
        n.event(Event::Key(Key::Down), &cx);
        draw(&mut n, &cx);
    }
    n.event(Event::Key(Key::Enter), &cx);
    let View::Note(i) = n.view else {
        panic!("{:?}", n.view)
    };
    assert_eq!(title(&n, i).get(), b"Note 000");
    n.event(Event::Key(Key::SoftLeft), &cx);
    n.filter = 2;
    assert_eq!(n.order().1, 1, "the checklist, on its 14th line");
}

/// Done on a title left as it was keeps all of it.
#[test]
fn a_long_title_survives_its_naming_line() {
    let pim = store();
    let long = b"The long title of a note about the summer trip to the lake";
    let id = {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        s.put(Kind::Note, None, &[(tag::TITLE, long), (tag::TEXT, b"x")])
            .unwrap()
    };
    let cx = ctx(pim);
    let mut n = opened(19_723);
    draw(&mut n, &cx);
    n.view = View::Note(0);
    n.opened();
    draw(&mut n, &cx);
    let _ = n.start_naming(Naming::Title, &cx);
    n.keep_name(&cx);
    assert_eq!(
        pim.borrow()
            .as_ref()
            .unwrap()
            .get(id)
            .unwrap()
            .text(tag::TITLE),
        long
    );
}
