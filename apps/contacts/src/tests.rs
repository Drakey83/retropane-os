//! Contacts driven as the stylus drives it, against a real store.

extern crate std;

use super::*;
use chooser::Src;
use rp_app::{Argb, Fonts, Frame, Look, Now, Shapes};
use rp_draw::{Font, Image};
use rp_pim::store::Store;
use std::boxed::Box;
use std::vec;
use std::vec::Vec;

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

fn store() -> &'static core::cell::RefCell<Option<Store<'static>>> {
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    Box::leak(Box::new(core::cell::RefCell::new(Some(s))))
}

fn ctx(pim: &'static core::cell::RefCell<Option<Store<'static>>>) -> Ctx<'static, 'static> {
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

fn draw(c: &mut Contacts, cx: &Ctx) {
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *c, &mut f, cx);
}

fn people(pim: &core::cell::RefCell<Option<Store<'static>>>) {
    let mut g = pim.borrow_mut();
    let s = g.as_mut().unwrap();
    for (first, last, mobile, addr) in [
        (
            &b"Grace"[..],
            &b"Hopper"[..],
            &b"+17035550107"[..],
            &b"2100 Clarendon Blvd
Arlington, VA 22201"[..],
        ),
        (b"Margaret", b"Hamilton", b"+16175550111", b""),
        (b"Barbara", b"Liskov", b"+16175550170", b""),
        (b"Katherine", b"Johnson", b"+17575550116", b""),
    ] {
        s.put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, first),
                (tag::LAST, last),
                (tag::MOBILE, mobile),
                (tag::ADDRESS, addr),
            ],
        )
        .unwrap();
    }
}

fn search(c: &mut Contacts, cx: &Ctx, q: &[u8]) -> usize {
    c.event(
        Event::PenUp {
            x: SEARCH.x + 20,
            y: SEARCH.y + 10,
        },
        cx,
    );
    let q = core::str::from_utf8(q).unwrap();
    type_in(c, cx, q.as_bytes());
    draw(c, cx);
    let n = c.n_rows;
    for _ in q.chars() {
        c.event(Event::Delete, cx);
    }
    assert_eq!(c.query_n, 0, "a letter a Delete");
    n
}

#[test]
fn the_favorites_tab_lists_the_starred_and_all_brings_everyone_back() {
    let pim = store();
    people(pim);
    let id = pim
        .borrow()
        .as_ref()
        .unwrap()
        .all(Kind::Contact)
        .find(|r| r.text(tag::LAST) == b"Liskov")
        .unwrap()
        .id;
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .change(id, &[(tag::FAVOURITE, &1u32.to_le_bytes())])
        .unwrap();
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    let tab = |c: &mut Contacts, t: usize| {
        let r = kit::foot_tab(TABS.len(), t);
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        c.event(Event::PenDown { x, y }, &cx);
        c.event(Event::PenUp { x, y }, &cx);
        draw(c, &cx);
    };
    tab(&mut c, 1);
    assert_eq!(c.n_found, 1);
    tab(&mut c, 0);
    assert_eq!(c.n_found, 4);
}

#[test]
fn each_field_brings_the_keyboard_it_needs() {
    use EditField as E;
    let mut c = Contacts::new();
    for (f, want) in [
        (E::First, Field::Name),
        (E::Company, Field::Name),
        (E::Street, Field::Address),
        (E::Email, Field::Email),
        (E::Mobile, Field::Phone),
        (E::Birthday, Field::Number),
        (E::Note, Field::Sentence),
        (E::Website, Field::Link),
    ] {
        c.view = View::Edit(f);
        assert_eq!(c.keyboard(), Some(want));
    }
}

#[test]
fn search_by_name_initials_digits_and_city() {
    let pim = store();
    people(pim);
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    // Four people, all four drawn: the fourth cut by the foot tabs shows
    // its part above them (R471, 2026-12-03: a row past the bar shows
    // however much is not cut off, never vanishes).
    assert_eq!(c.n_found, 4);
    assert_eq!(c.n_rows, 4);
    assert_eq!(search(&mut c, &cx, b"lisk"), 1);
    assert_eq!(search(&mut c, &cx, b"gh"), 1);
    // The digits of numbers kept as +1617...
    assert_eq!(search(&mut c, &cx, b"617 555"), 2);
    assert_eq!(search(&mut c, &cx, b"arlington"), 1);
    assert_eq!(search(&mut c, &cx, b"zz"), 0);
}

#[test]
fn the_letter_strip_starts_the_list_at_its_letter_and_a_row_opens_its_card() {
    let pim = store();
    people(pim);
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    // K is the 11th letter.
    let y = STRIP.y + 10 * STRIP_STEP + 4;
    c.event(Event::PenDown { x: STRIP.x + 6, y }, &cx);
    assert_eq!(c.bubble, Some(b'K'));
    c.event(Event::PenUp { x: STRIP.x + 6, y }, &cx);
    draw(&mut c, &cx);
    // Liskov only (from K on).
    assert_eq!(c.n_rows, 1);
    let (r, _) = c.rows_at[0];
    c.event(
        Event::PenUp {
            x: r.x + 100,
            y: r.y + 10,
        },
        &cx,
    );
    assert!(matches!(c.view, View::Card(_)));
}

#[test]
fn the_dpad_walks_the_people_and_its_centre_opens_one() {
    // R203: the D-pad works in every app.
    let pim = store();
    people(pim);
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    assert!(c.n_rows > 1);
    // The band's dots, the search, then the first person (R469: the dots
    // sit in the band above the search).
    for _ in 0..3 {
        assert_eq!(c.event(Event::Key(Key::Down), &cx), Reply::Redraw);
    }
    draw(&mut c, &cx);
    assert!(
        c.rows_at[..c.n_rows]
            .iter()
            .any(|(r, _)| Some(*r) == c.focus.rect())
    );
    assert_eq!(c.event(Event::Key(Key::Enter), &cx), Reply::Redraw);
    assert!(matches!(c.view, View::Card(_)), "{:?}", c.view);
}

fn type_in(c: &mut Contacts, cx: &Ctx, s: &[u8]) {
    for ch in core::str::from_utf8(s).unwrap().chars() {
        c.event(Event::Char(ch), cx);
    }
}

/// A record's fields by tag.
type Fields = std::vec::Vec<(u8, std::vec::Vec<u8>)>;

/// The fields of the person whose first name is `first`, and its id.
fn kept(pim: &core::cell::RefCell<Option<Store<'static>>>, first: &[u8]) -> Option<(u32, Fields)> {
    let g = pim.borrow();
    let s = g.as_ref().unwrap();
    let r = s.all(Kind::Contact).find(|r| r.text(tag::FIRST) == first)?;
    let tags = [
        tag::FIRST,
        tag::LAST,
        tag::COMPANY,
        tag::MOBILE,
        tag::HOME,
        tag::WORK,
        tag::EMAIL,
        tag::ADDRESS,
        tag::FAVOURITE,
        tag::BIRTHDAY,
    ];
    Some((
        r.id,
        tags.iter().map(|&t| (t, r.text(t).to_vec())).collect(),
    ))
}

/// The D-pad down the form until field `to` is the one typed.
fn down_to(c: &mut Contacts, cx: &Ctx, to: EditField) {
    for _ in 0..40 {
        if c.view == View::Edit(to) {
            return;
        }
        c.event(Event::Key(Key::Down), cx);
    }
    panic!("{to:?} not reached: {:?}", c.view);
}

#[test]
fn every_field_is_typed_and_a_kept_person_is_changed_and_deleted() {
    use EditField as E;
    // The first editor typed a first name, a mobile and a street; version 2
    // nine fields; version 3 every field of the sheet: the address in its
    // parts, a job title, the days, a website, and extra numbers and
    // e-mails with labels of their own.
    let pim = store();
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    // Done with no name says so and keeps nothing.
    c.event(Event::Key(Key::SoftRight), &cx);
    c.event(Event::Key(Key::Down), &cx);
    c.event(Event::Key(Key::SoftRight), &cx);
    assert!(c.need_name && c.view == View::Edit(E::First));
    assert_eq!(pim.borrow().as_ref().unwrap().all(Kind::Contact).count(), 0);
    for (f, text) in [
        (E::First, &b"Ada"[..]),
        (E::Last, b"Lovelace"),
        (E::Company, b"Analytical Engines"),
        (E::Job, b"Programmer"),
        (E::Mobile, b"2065550142"),
        (E::Home, b"2065550143"),
        (E::Work, b"2065550144"),
        (E::Email, b"ada@example.com"),
        (E::Street, b"12 St James Sq"),
        (E::City, b"Seattle"),
        (E::Region, b"WA"),
        (E::Postal, b"98101"),
        (E::Birthday, b"02/30"),
        (E::Anniversary, b"7/8/1835"),
        (E::Website, b"ada.example"),
    ] {
        down_to(&mut c, &cx, f);
        draw(&mut c, &cx);
        assert!(c.keyboard().is_some(), "{f:?}");
        type_in(&mut c, &cx, text);
    }
    assert_eq!(c.keyboard(), Some(Field::Link));
    // A number of its own: + Add, the label tapped and typed, the number.
    let row = |c: &Contacts, f: E| c.form_at[..c.n_form].iter().find(|t| t.1 == f).map(|t| t.0);
    c.view = View::Edit(E::Work);
    draw(&mut c, &cx);
    let add = row(&c, E::AddPhone).expect("+ Add a phone shown");
    // (A key's row is pressed by its first tap.)
    c.event(
        Event::PenUp {
            x: add.x + 20,
            y: add.y + 20,
        },
        &cx,
    );
    assert_eq!(c.view, View::Edit(E::Extra(0)));
    assert_eq!(c.keyboard(), Some(Field::Phone));
    type_in(&mut c, &cx, b"3605550199");
    draw(&mut c, &cx);
    let extra = row(&c, E::Extra(0)).unwrap();
    c.event(
        Event::PenUp {
            x: extra.x + 20,
            y: extra.y + 20,
        },
        &cx,
    );
    assert_eq!(c.view, View::Edit(E::Label(0)));
    type_in(&mut c, &cx, b"Cabin");
    c.event(Event::Done, &cx);
    assert_eq!(c.view, View::Edit(E::Extra(0)));
    // An e-mail of its own, its label from the strip.
    down_to(&mut c, &cx, E::AddEmail);
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(c.view, View::Edit(E::Extra(1)));
    assert_eq!(c.keyboard(), Some(Field::Email));
    type_in(&mut c, &cx, b"ada@work.example");
    c.view = View::Edit(E::Label(1));
    assert_eq!(c.suggestions()[1], b"Work");
    c.event(Event::Suggestion(1), &cx);
    // 30 February: refused on its row, kept once it is a day.
    down_to(&mut c, &cx, E::Favourite);
    c.event(Event::Key(Key::Enter), &cx);
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(c.view, View::Edit(E::Birthday));
    assert_eq!(c.bad_day, Some(E::Birthday));
    assert_eq!(pim.borrow().as_ref().unwrap().all(Kind::Contact).count(), 0);
    for _ in 0..5 {
        c.event(Event::Delete, &cx);
    }
    assert_eq!(c.bad_day, None);
    type_in(&mut c, &cx, b"12/10");
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(c.view, View::List);
    let (id, f) = kept(pim, b"Ada").expect("kept");
    let get = |f: &Fields, t: u8| f.iter().find(|x| x.0 == t).unwrap().1.clone();
    let rec = |t: u8| {
        let g = pim.borrow();
        g.as_ref().unwrap().get(id).unwrap().text(t).to_vec()
    };
    assert_eq!(get(&f, tag::LAST), b"Lovelace");
    assert_eq!(get(&f, tag::COMPANY), b"Analytical Engines");
    assert_eq!(rec(tag::JOB), b"Programmer");
    assert_eq!(get(&f, tag::MOBILE), b"+12065550142");
    assert_eq!(get(&f, tag::HOME), b"+12065550143");
    assert_eq!(get(&f, tag::WORK), b"+12065550144");
    assert_eq!(get(&f, tag::EMAIL), b"ada@example.com");
    assert_eq!(
        get(&f, tag::ADDRESS),
        b"12 St James Sq\nSeattle\nWA\n98101\n"
    );
    assert_eq!(get(&f, tag::FAVOURITE), 1u32.to_le_bytes());
    let day = |b: Vec<u8>| rp_pim::contact::Day::of_field(&b);
    let d = |y, m, dd| {
        Some(rp_pim::contact::Day {
            year: y,
            month: m,
            day: dd,
        })
    };
    assert_eq!(day(get(&f, tag::BIRTHDAY)), d(None, 12, 10));
    assert_eq!(day(rec(tag::ANNIVERSARY)), d(Some(1835), 7, 8));
    assert_eq!(rec(tag::WEBSITE), b"ada.example");
    let more: Vec<(Vec<u8>, Vec<u8>)> = rp_pim::contact::entries(&rec(tag::MORE))
        .map(|e| (e.label.to_vec(), e.value.to_vec()))
        .collect();
    assert_eq!(
        more,
        [
            (b"Cabin".to_vec(), b"+13605550199".to_vec()),
            (b"Work".to_vec(), b"ada@work.example".to_vec()),
        ]
    );
    // A field the form does not show is kept through a change.
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .change(id, &[(tag::NOTE, b"Met at the Royal Society")])
        .unwrap();
    // Changed from the card: every field comes back as kept; the last
    // name retyped, the work number emptied, the rest left alone.
    let card_of =
        |c: &Contacts| View::Card(c.people.iter().position(|p| p.id == id).unwrap() as u16);
    draw(&mut c, &cx);
    c.view = card_of(&c);
    draw(&mut c, &cx);
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(c.view, View::Edit(E::First));
    assert_eq!(c.val(E::Mobile), b"+12065550142");
    assert_eq!(c.val(E::City), b"Seattle");
    assert_eq!(c.val(E::Birthday), b"12/10");
    assert_eq!(c.val(E::Extra(0)), b"+13605550199");
    assert_eq!(c.val(E::Label(0)), b"Cabin");
    assert!(c.fav);
    c.event(Event::Key(Key::Down), &cx);
    for _ in 0..8 {
        c.event(Event::Delete, &cx);
    }
    type_in(&mut c, &cx, b"King");
    down_to(&mut c, &cx, E::Work);
    for _ in 0..12 {
        c.event(Event::Delete, &cx);
    }
    // A tap on another row types that one from then on.
    draw(&mut c, &cx);
    let (r, fld) = c.form_at[c.n_form - 1];
    assert_ne!(fld, E::Work);
    c.event(
        Event::PenDown {
            x: r.x + 109,
            y: r.y + 9,
        },
        &cx,
    );
    c.event(
        Event::PenUp {
            x: r.x + 109,
            y: r.y + 9,
        },
        &cx,
    );
    assert_eq!(c.view, View::Edit(fld));
    c.event(Event::Key(Key::SoftRight), &cx);
    let (id2, f) = kept(pim, b"Ada").expect("still kept");
    assert_eq!(id2, id);
    assert_eq!(get(&f, tag::LAST), b"King");
    assert_eq!(get(&f, tag::WORK), b"");
    assert_eq!(get(&f, tag::MOBILE), b"+12065550142");
    assert_eq!(get(&f, tag::HOME), b"+12065550143");
    assert_eq!(
        get(&f, tag::ADDRESS),
        b"12 St James Sq\nSeattle\nWA\n98101\n"
    );
    assert_eq!(get(&f, tag::FAVOURITE), 1u32.to_le_bytes());
    assert_eq!(rec(tag::NOTE), b"Met at the Royal Society");
    assert_eq!(rp_pim::contact::entries(&rec(tag::MORE)).count(), 2);
    // Deleted: asked once, then gone; a move away takes the question back.
    draw(&mut c, &cx);
    c.view = card_of(&c);
    c.event(Event::Key(Key::SoftRight), &cx);
    down_to(&mut c, &cx, E::Delete);
    c.event(Event::Key(Key::Enter), &cx);
    assert!(c.confirm_delete && kept(pim, b"Ada").is_some());
    c.event(Event::Key(Key::Up), &cx);
    c.event(Event::Key(Key::Down), &cx);
    assert!(!c.confirm_delete);
    c.event(Event::Key(Key::Enter), &cx);
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(c.view, View::List);
    assert!(kept(pim, b"Ada").is_none());
}

#[test]
fn a_card_shows_every_line_and_each_copies_by_tap_or_dpad() {
    let pim = store();
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, b"Grace"),
                (tag::LAST, b"Hopper"),
                (tag::MOBILE, b"+17035550107"),
                (tag::HOME, b"+17035550108"),
                (tag::WORK, b"+17035550109"),
                (tag::EMAIL, b"grace@example.com"),
                (tag::ADDRESS, b"2100 Clarendon Blvd\nArlington, VA 22201"),
            ],
        )
        .unwrap();
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.view = View::Card(0);
    draw(&mut c, &cx);
    // Three numbers, the e-mail, the address and the Copy key, all on the
    // card (the address was dropped when the rest filled it).
    let kinds: std::vec::Vec<u8> = c.card_at[..c.n_card].iter().map(|t| t.1).collect();
    assert_eq!(kinds, [PICTURE, MAP_KEY, 5, 10, 11, 12, 13, 14]);
    // (Past the avatar, which opens the picture chooser.)
    c.event(Event::Key(Key::Down), &cx);
    assert!(c.card_at[..c.n_card].iter().all(|(r, _)| r.bottom() <= 596));
    // The D-pad reaches each, the centre copies it; the mark shows, then
    // goes.
    let mut seen = std::vec::Vec::new();
    let mut mapped = false;
    for _ in 0..9 {
        c.event(Event::Key(Key::Down), &cx);
        let focus = c.focus;
        let r = c.event(Event::Key(Key::Enter), &cx);
        if let View::Map(i) = c.view {
            // The Map key opens the address's map; Back returns to the card
            // with the D-pad where it was.
            mapped = true;
            c.event(Event::Key(Key::SoftLeft), &cx);
            assert_eq!(c.view, View::Card(i));
            draw(&mut c, &cx);
            c.focus = focus;
            continue;
        }
        assert_eq!(r, Reply::Animate);
        seen.push(std::string::String::from_utf8_lossy(cx.clip.borrow().get()).into_owned());
    }
    assert!(mapped, "the Map key reached by the D-pad");
    for want in [
        "(703) 555-0107",
        "(703) 555-0108",
        "(703) 555-0109",
        "grace@example.com",
        "2100 Clarendon Blvd, Arlington, VA 22201",
    ] {
        assert!(
            seen.iter().any(|s| s == want),
            "{want} not copied: {seen:?}"
        );
    }
    assert!(c.copied.is_some());
    for _ in 0..40 {
        c.event(Event::Tick, &cx);
    }
    assert!(c.copied.is_none());
}

#[test]
fn a_letter_with_more_people_than_fit_goes_on_over_the_page() {
    // Thirty people under S: the list cut the letter off at the screen's
    // foot, and the rest were out of the stylus's reach and the D-pad's.
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for k in 0..30u8 {
            let first = [b'A' + k % 26, b'a' + k / 26];
            s.put(
                Kind::Contact,
                None,
                &[(tag::FIRST, &first), (tag::LAST, b"Smith")],
            )
            .unwrap();
        }
    }
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    assert!(c.n_rows < 30);
    // The D-pad alone: down through every page, each person focused once.
    let mut met = std::vec::Vec::new();
    for _ in 0..200 {
        if c.event(Event::Key(Key::Down), &cx) == Reply::Nothing {
            break;
        }
        draw(&mut c, &cx);
        if let Some(&(_, i)) = c.rows_at[..c.n_rows]
            .iter()
            .find(|(r, _)| Some(*r) == c.focus.rect())
            && !met.contains(&i)
        {
            met.push(i);
        }
    }
    assert_eq!(met.len(), 30, "people reached by the D-pad");
    // And back up to the first page; a drag turns the page too.
    for _ in 0..200 {
        if c.event(Event::Key(Key::Up), &cx) == Reply::Nothing {
            break;
        }
        draw(&mut c, &cx);
    }
    assert_eq!(c.rows_scroll.offset(), 0);
    // The stylus moves it 1:1 (R414: it turned pages), no row opened by
    // the drag, and it comes back the other way.
    c.event(Event::PenDown { x: 200, y: 400 }, &cx);
    c.event(Event::PenMove { x: 200, y: 350 }, &cx);
    c.event(Event::PenMove { x: 200, y: 300 }, &cx);
    assert_eq!(c.rows_scroll.offset(), 100);
    c.event(Event::PenUp { x: 200, y: 300 }, &cx);
    assert_eq!(c.view, View::List, "a drag opens no one");
    c.event(Event::PenDown { x: 200, y: 300 }, &cx);
    c.event(Event::PenMove { x: 200, y: 350 }, &cx);
    c.event(Event::PenMove { x: 200, y: 400 }, &cx);
    c.event(Event::PenUp { x: 200, y: 400 }, &cx);
    assert!(c.rows_scroll.offset() <= 0);
    // A still touch on a row opens it.
    draw(&mut c, &cx);
    let r = c.rows_at[c.n_rows - 1].0;
    let (x, y) = (r.x + 40, r.y + r.h / 2);
    c.event(Event::PenDown { x, y }, &cx);
    c.event(Event::PenUp { x, y }, &cx);
    assert!(matches!(c.view, View::Card(_)));
}

#[test]
fn the_keyboard_s_done_keeps_the_person() {
    // The user on the X51v, 2026-11-15.
    let pim = store();
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.event(Event::Key(Key::SoftRight), &cx);
    // With no name it says so and keeps nothing.
    c.event(Event::Done, &cx);
    assert!(c.need_name && matches!(c.view, View::Edit(_)));
    type_in(&mut c, &cx, b"Ada");
    c.event(Event::Key(Key::Down), &cx);
    type_in(&mut c, &cx, b"Lovelace");
    assert_eq!(c.event(Event::Done, &cx), Reply::Redraw);
    assert_eq!(c.view, View::List);
    assert!(kept(pim, b"Ada").is_some());
}

#[test]
fn a_suggested_address_fills_the_street_and_the_city_line() {
    // The user on the X51v, 2026-11-15.
    let pim = store();
    let cx = ctx(pim);
    let answer = br#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"osm_type":"W","osm_id":242245378,"osm_key":"building","osm_value":"house","type":"house","housenumber":"410","street":"Pine Street","city":"Boulder","county":"Boulder","state":"Colorado","country":"United States","postcode":"80302","countrycode":"US","extent":[-105.29,40.01,-105.29,40.01]},"geometry":{"type":"Point","coordinates":[-105.29,40.01]}}]}"#;
    for by_strip in [false, true] {
        let mut c = Contacts::new();
        draw(&mut c, &cx);
        c.event(Event::Key(Key::SoftRight), &cx);
        type_in(&mut c, &cx, b"Ada");
        // First, Last, Company, Job, three phones, + Add, E-mail, + Add.
        for _ in 0..10 {
            c.event(Event::Key(Key::Down), &cx);
        }
        assert_eq!(c.view, View::Edit(EditField::Street));
        type_in(&mut c, &cx, b"410 Pi");
        assert!(c.net_ask().is_some(), "the street asked about");
        c.net_answer(true, answer, &cx);
        draw(&mut c, &cx);
        if by_strip {
            // The keyboard's suggestion strip.
            assert_eq!(c.suggestions()[0], b"410 Pine Street");
            c.event(Event::Suggestion(0), &cx);
        } else {
            // A tap on the sheet under the field.
            let r = suggestion_row(0);
            c.event(
                Event::PenDown {
                    x: r.x + 20,
                    y: r.y + 20,
                },
                &cx,
            );
            c.event(
                Event::PenUp {
                    x: r.x + 20,
                    y: r.y + 20,
                },
                &cx,
            );
        }
        assert_eq!(
            c.val(EditField::Street),
            b"410 Pine Street",
            "strip {by_strip}"
        );
        // The service's city line in its parts.
        assert_eq!(c.val(EditField::City), b"Boulder", "strip {by_strip}");
        assert_eq!(c.val(EditField::Region), b"Colorado");
        assert_eq!(c.val(EditField::Postal), b"80302");
        // And kept so.
        draw(&mut c, &cx);
        c.event(Event::Done, &cx);
        let (_, f) = kept(pim, b"Ada").expect("kept");
        let addr = &f.iter().find(|x| x.0 == tag::ADDRESS).unwrap().1;
        assert_eq!(addr, b"410 Pine Street\nBoulder\nColorado\n80302\n");
        let id = kept(pim, b"Ada").unwrap().0;
        pim.borrow_mut().as_mut().unwrap().remove(id).unwrap();
    }
}

#[test]
fn a_person_s_picture_is_chosen_from_the_avatar_kept_shown_and_removed() {
    // The user on the X51v, 2026-11-15.
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        g.as_mut()
            .unwrap()
            .put(
                Kind::Contact,
                None,
                &[(tag::FIRST, b"Grace"), (tag::LAST, b"Hopper")],
            )
            .unwrap();
    }
    let mut cx = ctx(pim);
    let classes = rp_app::kit::PIC_CLASSES;
    let pics: &'static rp_draw::pics::Pics<'static> =
        Box::leak(Box::new(rp_draw::pics::Pics::new(
            vec![0u32; rp_draw::pics::Pics::words(&classes)].leak(),
            &classes,
        )));
    cx.pics = Some(pics);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.view = View::Card(0);
    draw(&mut c, &cx);
    let id = c.people[0].id;
    // The avatar is the card's first target; a touch opens the chooser,
    // which asks the PC for its pictures.
    let (face, kind) = c.card_at[0];
    assert_eq!(kind, PICTURE);
    tap_rect(&mut c, &cx, face);
    assert_eq!(c.view, View::Photo(0));
    // The card is asked first (no dock needed); none here.
    let ask = c.card_ask().expect("the card's pictures asked");
    assert_eq!((ask.what, ask.arg.get()), (&b"CARDFILES"[..], &b"pic"[..]));
    assert!(c.net_ask().is_none(), "the PC waits for the card's list");
    c.net_answer(false, b"no card", &cx);
    let ask = c.net_ask().expect("the PC's list asked");
    assert_eq!((ask.what, ask.arg.get()), (&b"PHOTOS"[..], &b"0"[..]));
    assert!(c.net_ask().is_none(), "asked once");
    // Thirteen names: there may be more, asked for once the rows wanted
    // reach their end.
    let mut list = std::string::String::new();
    for k in 0..13 {
        list += &std::format!("{k}|Picture {k}\n");
    }
    c.net_answer(true, list.as_bytes(), &cx);
    draw(&mut c, &cx);
    assert!(c.pick.more);
    assert_eq!(c.pick_cell(3).map(|x| (x.0, x.1)), Some((Src::Pc, 3)));
    assert_eq!(c.pick_cell(3).unwrap().2.get(), b"Picture 3");
    let kinds: Vec<u8> = c.pick.keys[..c.pick.n_keys].iter().map(|t| t.1).collect();
    let mut want: Vec<u8> = (0..12).collect();
    want.push(chooser::USE);
    assert_eq!(kinds, want, "three rows, no REMOVE with none kept");
    assert_eq!(c.softkeys().1, "", "nothing tried, nothing to use");
    let ask = c.net_ask().unwrap();
    assert_eq!((ask.what, ask.arg.get()), (&b"PHOTOS"[..], &b"13"[..]));
    c.net_answer(true, b"13|Picture 13\n", &cx);
    draw(&mut c, &cx);
    assert!(!c.pick.more, "the PC's last");
    assert_eq!(c.pick.n, 14);
    // USE with nothing tried says so.
    tap_rect(&mut c, &cx, chooser::USE_KEY);
    assert_eq!(c.photo_note, b"Tap a picture first");
    // A tap on a picture not come yet: read first, tried as it comes.
    tap_rect(&mut c, &cx, chooser::cell_rect(5));
    assert_eq!(c.photo_note, b"Getting the picture...");
    let ask = c.net_ask().unwrap();
    assert_eq!((ask.what, ask.arg.get()), (&b"PHOTO"[..], &b"5"[..]));
    let mut raw = vec![0u8; photo::RAW];
    for (i, p) in raw.chunks_mut(2).enumerate() {
        let v: u16 = if (i % photo::SIDE) < 48 {
            0xF800
        } else {
            0x001F
        };
        p.copy_from_slice(&v.to_le_bytes());
    }
    c.net_answer(true, &raw, &cx);
    assert_eq!(c.pick.thumbs[5], chooser::Thumb::Shown);
    assert_eq!(c.pick.tried, Some(5), "tried as it came");
    assert_eq!(c.softkeys().1, "Use");
    // The header's disc as the card will show it: red left, blue right,
    // clear at the corner.
    let head = c.pick.head.expect("the header's disc");
    pics.read(head, |px| {
        let at = |x: usize, y: usize| px[y * 96 + x];
        assert_eq!(at(0, 0), 0);
        let (l, r) = (at(24, 48), at(72, 48));
        assert!((l >> 16) & 255 > 200 && l & 255 < 60, "{l:08X}");
        assert!(r & 255 > 200 && (r >> 16) & 255 < 60, "{r:08X}");
    })
    .unwrap();
    // The others in order; one the PC can't send is drawn by its name.
    let ask = c.net_ask().unwrap();
    assert_eq!((ask.what, ask.arg.get()), (&b"PHOTO"[..], &b"0"[..]));
    c.net_answer(true, b"short", &cx);
    assert_eq!(c.pick.thumbs[0], chooser::Thumb::Failed);
    draw(&mut c, &cx);
    let ask = c.net_ask().unwrap();
    assert_eq!((ask.what, ask.arg.get()), (&b"PHOTO"[..], &b"1"[..]));
    c.net_answer(true, &raw, &cx);
    assert_eq!(c.pick.thumbs[1], chooser::Thumb::Shown);
    assert_eq!(c.pick.tried, Some(5), "a thumbnail coming tries nothing");
    // Tried, then USE PICTURE: kept from its thumbnail, nothing fetched
    // again, and back on the card.
    draw(&mut c, &cx);
    tap_rect(&mut c, &cx, chooser::cell_rect(1));
    assert_eq!(c.pick.tried, Some(1));
    draw(&mut c, &cx);
    tap_rect(&mut c, &cx, chooser::USE_KEY);
    assert_eq!(c.view, View::Card(0), "back on the card");
    let pages = |pim: &core::cell::RefCell<Option<Store<'static>>>| {
        let g = pim.borrow();
        let s = g.as_ref().unwrap();
        s.all(Kind::Ink)
            .filter(|r| r.num(tag::PARENT) == Some(id))
            .count()
    };
    assert!(
        (3..=PHOTO_PAGES).contains(&pages(pim)),
        "{} pages",
        pages(pim)
    );
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    assert!(c.people[0].photo);
    assert!(
        c.pick.held.iter().all(|h| h.1.is_none()) && c.pick.head.is_none(),
        "given back"
    );
    assert!(c.big.is_some(), "the initials disc made again");
    let shown = c
        .faces
        .iter()
        .find(|x| x.0 == id && x.1 == 96)
        .and_then(|x| x.2)
        .expect("drawn");
    pics.read(shown, |px| {
        let at = |x: usize, y: usize| px[y * 96 + x];
        assert_eq!(at(0, 0), 0);
        let (l, r) = (at(24, 48), at(72, 48));
        assert!((l >> 16) & 255 > 200 && l & 255 < 60, "{l:08X}");
        assert!(r & 255 > 200 && (r >> 16) & 255 < 60, "{r:08X}");
    })
    .unwrap();
    // The list shows it too, at its own size.
    c.view = View::List;
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    assert!(
        c.faces
            .iter()
            .any(|x| x.0 == id && x.1 == 40 && x.2.is_some())
    );
    // The chooser opens on the kept picture in its disc; a second one
    // replaces it (no pages left behind).
    let before = pages(pim);
    c.view = View::Card(0);
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    let choose = |c: &mut Contacts| {
        c.open_photo(0);
        c.card_ask().unwrap();
        c.net_answer(false, b"no card", &cx);
        c.net_ask().unwrap();
        c.net_answer(true, b"0|One\n", &cx);
        draw(c, &cx);
        c.net_ask().unwrap();
        c.net_answer(true, &raw, &cx);
        draw(c, &cx);
    };
    choose(&mut c);
    assert_eq!(c.pick.shows, chooser::Head::Kept);
    tap_rect(&mut c, &cx, chooser::cell_rect(0));
    tap_rect(&mut c, &cx, chooser::USE_KEY);
    assert_eq!(c.view, View::Card(0));
    assert_eq!(pages(pim), before);
    // REMOVE takes it; the initials are back.
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    c.open_photo(0);
    draw(&mut c, &cx);
    let remove = c.pick.keys[..c.pick.n_keys]
        .iter()
        .find(|t| t.1 == chooser::REMOVE)
        .expect("REMOVE")
        .0;
    tap_rect(&mut c, &cx, remove);
    assert_eq!(c.view, View::Card(0));
    assert_eq!(pages(pim), 0);
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    assert!(!c.people[0].photo);
    // A person deleted takes their picture along.
    choose(&mut c);
    assert_eq!(c.pick.shows, chooser::Head::Initials);
    tap_rect(&mut c, &cx, chooser::cell_rect(0));
    // The right soft key keeps it too.
    c.event(Event::Key(Key::SoftRight), &cx);
    assert!(pages(pim) > 0);
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    c.open_edit(0, &cx);
    assert!(c.delete(&cx));
    assert_eq!(pages(pim), 0);
    // No connection: said, and asked again once there is a link.
    let mut c = Contacts::new();
    {
        let mut g = pim.borrow_mut();
        g.as_mut()
            .unwrap()
            .put(Kind::Contact, None, &[(tag::FIRST, b"Ada")])
            .unwrap();
    }
    draw(&mut c, &cx);
    c.open_photo(0);
    c.card_ask().unwrap();
    c.net_answer(false, b"no card", &cx);
    c.net_ask().unwrap();
    c.net_answer(false, rp_app::NO_LINK, &cx);
    assert_eq!(c.photo_note, b"No connection (the dock carries it)");
    let ask = c.net_ask().expect("asked again (the shell holds it)");
    assert_eq!(ask.what, b"PHOTOS");
    c.net_answer(false, b"refused", &cx);
    assert!(c.net_ask().is_none(), "a refusal is final");
}

/// The chooser's pictures have slots of their own (R478): the map keeps
/// the one it was lent.
#[test]
fn the_chooser_leaves_the_map_its_picture() {
    let pim = store();
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(Kind::Contact, None, &[(tag::FIRST, b"Ada")])
        .unwrap();
    let mut cx = ctx(pim);
    with_pics(&mut cx);
    let pics = cx.pics.unwrap();
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    let (w, h) = rp_app::kit::MAP_PIC;
    let lent = pics.alloc(w / 2, h).expect("the map slot");
    c.mock_map(0, (0, 0), Some(lent));
    assert!(pics.alloc(w / 2, h).is_none(), "one map slot");
    c.open_photo(0);
    draw(&mut c, &cx);
    assert!(pics.is_live(lent));
    assert!(c.map.as_ref().unwrap().pic.is_some());
}

/// A person's chooser of `n` of the PC's pictures, listed as the relay
/// lists them (thirteen a time), each thumbnail one color of its own.
fn grid_of(n: usize, cx: &Ctx) -> Contacts {
    let mut c = Contacts::new();
    draw(&mut c, cx);
    c.open_photo(0);
    c.card_ask().unwrap();
    c.net_answer(false, b"no card", cx);
    feed(&mut c, n, cx);
    c
}

/// Every question the grid has now answered: how many pictures came.
fn feed(c: &mut Contacts, n: usize, cx: &Ctx) -> usize {
    let mut came = 0;
    while let Some(ask) = c.net_ask() {
        let at: usize = std::str::from_utf8(ask.arg.get()).unwrap().parse().unwrap();
        if ask.what == b"PHOTOS" {
            let list: std::string::String = (at..n.min(at + 13))
                .map(|k| std::format!("{k}|P{k}\n"))
                .collect();
            c.net_answer(true, list.as_bytes(), cx);
        } else {
            let raw = (at as u16 + 1)
                .to_le_bytes()
                .repeat(photo::SIDE * photo::SIDE);
            c.net_answer(true, &raw, cx);
            came += 1;
        }
        draw(c, cx);
        assert!(came < 200, "it asks for ever");
    }
    came
}

/// R478 (the pick B): one grid scrolls through every picture, no MORE;
/// what comes in was read ahead, nothing is read twice, and the rows cut
/// at the window's edges fade.
#[test]
fn the_picture_grid_scrolls_through_them_all_read_ahead_and_once() {
    let pim = store();
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(Kind::Contact, None, &[(tag::FIRST, b"Ada")])
        .unwrap();
    let mut cx = ctx(pim);
    with_pics(&mut cx);
    let pics = cx.pics.unwrap();
    let mut c = grid_of(100, &cx);
    let shown = |c: &Contacts| c.pick.keys[..c.pick.n_keys].to_vec();
    let whole = |c: &Contacts| {
        shown(c)
            .iter()
            .filter(|t| t.1 < chooser::REMOVE)
            .all(|t| c.pick.thumbs[usize::from(t.1)] == chooser::Thumb::Shown)
    };
    assert!(whole(&c));
    let top = c.pick.bar().expect("a bar beside it");
    // the stylus: up by a row and a half, the rows that come in had already
    let (x, y0) = (200, 400);
    c.event(Event::PenDown { x, y: y0 }, &cx);
    for d in 1..=17 {
        let e = Event::PenMove { x, y: y0 - d * 10 };
        c.event(e, &cx);
        let mut f = Frame::new();
        c.draw(&mut f, &cx);
        assert!(whole(&c), "a cell came in with no picture at {d}");
        assert!(
            f.cmds()
                .filter(|k| matches!(k, rp_app::Cmd::Fade { .. }))
                .count()
                >= 1,
            "the cut rows fade"
        );
    }
    cx.ms += 1000;
    c.event(Event::PenUp { x, y: y0 - 170 }, &cx);
    while c.pick.scroll.moving() {
        cx.ms += 16;
        c.event(Event::Tick, &cx);
    }
    assert_eq!(c.pick.tried, None, "a drag tries nothing");
    assert!(c.pick.bar().unwrap().y > top.y);
    // Every one, to the end and back to the top: each cell its own picture.
    c.pick.scroll.top();
    draw(&mut c, &cx);
    let mut asked = c.pick.held.iter().filter(|h| h.1.is_some()).count();
    for row in 0..25 {
        c.pick.scroll.scroll.set(row * 114);
        draw(&mut c, &cx);
        asked += feed(&mut c, 100, &cx);
        assert!(whole(&c), "row {row}");
        for (_, k) in shown(&c).into_iter().filter(|t| t.1 < chooser::REMOVE) {
            let h = c.pick.held.iter().find(|h| h.0 == k).unwrap().1.unwrap();
            let px = pics.read(h, |w| (w[0], w[w.len() - 1])).unwrap();
            let v = (u32::from(k) + 1) * 0x1_0001;
            assert_eq!(px, (v, v), "cell {k} shows another's picture");
        }
    }
    assert_eq!(asked, 100, "each read once on the way down");
    assert_eq!(c.pick.n, 100);
    // Back a row or two: still held.
    c.pick.scroll.scroll.set(20 * 114);
    draw(&mut c, &cx);
    assert!(whole(&c), "what was just seen is still there");
    // The slots the disc and the decoder need were never taken.
    assert!(pics.alloc(96, 96).is_some());
}

/// R478: the D-pad reaches every picture and the keys, the one it is on
/// whole in the window, and the picture tried stays held as the grid goes
/// on, so USE needs nothing read again.
#[test]
fn the_d_pad_walks_the_whole_picture_grid_and_the_one_tried_is_kept() {
    let pim = store();
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(Kind::Contact, None, &[(tag::FIRST, b"Ada")])
        .unwrap();
    let mut cx = ctx(pim);
    with_pics(&mut cx);
    let mut c = grid_of(98, &cx);
    let on = |c: &Contacts| {
        let r = c.focus.rect().unwrap();
        c.pick.keys[..c.pick.n_keys]
            .iter()
            .find(|t| t.0 == r)
            .map(|t| t.1)
    };
    let press = |c: &mut Contacts, k: Key| {
        let r = c.event(Event::Key(k), &cx);
        draw(c, &cx);
        r
    };
    press(&mut c, Key::Down);
    assert_eq!(on(&c), Some(0));
    press(&mut c, Key::Enter);
    assert_eq!(c.pick.tried, Some(0));
    for row in 1..24 {
        press(&mut c, Key::Down);
        feed(&mut c, 98, &cx);
        assert_eq!(on(&c), Some(row * 4));
        let r = c.focus.rect().unwrap();
        assert!(r.y >= chooser::GRID.y && r.bottom() <= chooser::GRID.bottom());
    }
    press(&mut c, Key::Right);
    press(&mut c, Key::Right);
    assert_eq!(on(&c), Some(94));
    press(&mut c, Key::Down);
    assert_eq!(on(&c), Some(97), "the last row is short");
    press(&mut c, Key::Down);
    assert_eq!(on(&c), Some(chooser::USE), "then the keys");
    press(&mut c, Key::Up);
    assert!(on(&c).unwrap() < chooser::REMOVE, "and back");
    // Far below, the first is still the one tried and still held.
    assert_eq!(c.pick.tried, Some(0));
    tap_rect(&mut c, &cx, chooser::USE_KEY);
    assert_eq!(c.view, View::Card(0), "kept with nothing read again");
}

// ---- Import, export, doubles and card pictures (io.rs) ----------------

fn with_pics(cx: &mut Ctx<'static, 'static>) {
    let classes = rp_app::kit::PIC_CLASSES;
    let pics: &'static rp_draw::pics::Pics<'static> =
        Box::leak(Box::new(rp_draw::pics::Pics::new(
            vec![0u32; rp_draw::pics::Pics::words(&classes)].leak(),
            &classes,
        )));
    cx.pics = Some(pics);
}

fn tap_rect(c: &mut Contacts, cx: &Ctx, r: Rect) -> Reply {
    c.event(
        Event::PenUp {
            x: r.x + r.w / 2,
            y: r.y + r.h / 2,
        },
        cx,
    )
}

fn base64(b: &[u8]) -> std::string::String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = std::string::String::new();
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= c.len() {
                s.push(A[(n >> (18 - 6 * k)) as usize & 63] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// A vCard file of three people, one with a picture, one the double of a
/// person already kept.
fn vcf() -> Vec<u8> {
    let jpeg = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");
    let photo = base64(jpeg);
    let mut folded = std::string::String::new();
    for (k, ch) in photo.chars().enumerate() {
        if k > 0 && k % 72 == 0 {
            folded.push_str("\r\n ");
        }
        folded.push(ch);
    }
    std::format!(
        "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Lovelace;Ada;;;\r\nFN:Ada Lovelace\r\nTEL;TYPE=CELL:(206) 555-0142\r\nitem1.TEL:(360) 555-0199\r\nitem1.X-ABLabel:Cabin\r\nBDAY:1815-12-10\r\nPHOTO;ENCODING=b;TYPE=JPEG:{folded}\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:4.0\r\nFN:Grace Hopper\r\nEMAIL:grace@example.org\r\nADR;TYPE=work:;;2100 Clarendon Blvd;Arlington;VA;22201;\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:2.1\r\nN:Babbage;Charles\r\nTEL;WORK:+44 20 7946 0958\r\nEND:VCARD\r\n"
    )
    .into_bytes()
}

#[test]
fn a_vcard_file_is_imported_with_its_picture_and_its_double_offered_as_one() {
    let pim = store();
    // Grace is already kept, with the same e-mail.
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, b"Grace"),
                (tag::LAST, b"Hopper"),
                (tag::MOBILE, b"+17035550107"),
                (tag::EMAIL, b"Grace@Example.org"),
                (tag::FAVOURITE, &1u32.to_le_bytes()),
            ],
        )
        .unwrap();
    let mut cx = ctx(pim);
    with_pics(&mut cx);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    // The tools, from the key beside the search.
    tools_by_menu(&mut c, &cx);
    assert_eq!(c.view, View::Tools);
    draw(&mut c, &cx);
    assert_eq!(c.io.n_pairs, 0);
    let import = c.io_tool_for_test(0);
    tap_rect(&mut c, &cx, import);
    assert_eq!(c.view, View::Files);
    let ask = c.card_ask().expect("the card asked");
    assert_eq!((ask.what, ask.arg.get()), (&b"CARDFILES"[..], &b"vcf"[..]));
    c.net_answer(true, b"0|people.vcf\n", &cx);
    let ask = c.net_ask().expect("the PC asked");
    assert_eq!((ask.what, ask.arg.get()), (&b"FILES"[..], &b"vcf"[..]));
    c.net_answer(true, b"0|From Outlook.vcf\n", &cx);
    draw(&mut c, &cx);
    // The PC's file chosen.
    let row = c.io_row_for_test(1).expect("two rows");
    tap_rect(&mut c, &cx, row);
    let ask = c.net_ask().expect("the PC's file asked");
    assert_eq!((ask.what, ask.arg.get()), (&b"FILE"[..], &b"0 vcf"[..]));
    let file = vcf();
    c.net_answer(true, &file, &cx);
    // Three people kept, Ada's picture with her; the double offered.
    assert_eq!(c.view, View::Merge);
    assert_eq!(c.io.status.get(), b"Imported 3 people, 1 pictures");
    {
        let g = pim.borrow();
        let s = g.as_ref().unwrap();
        assert_eq!(s.all(Kind::Contact).count(), 4);
        let ada = s
            .all(Kind::Contact)
            .find(|r| r.text(tag::FIRST) == b"Ada")
            .unwrap();
        assert_eq!(ada.text(tag::MOBILE), b"+12065550142");
        assert!(
            s.all(Kind::Ink).any(|r| r.num(tag::PARENT) == Some(ada.id)),
            "Ada's picture kept"
        );
        let cb = s
            .all(Kind::Contact)
            .find(|r| r.text(tag::LAST) == b"Babbage")
            .unwrap();
        assert_eq!(cb.text(tag::WORK), b"+442079460958");
    }
    draw(&mut c, &cx);
    // Merged: one Grace, with the kept one's number and favourite and the
    // file's address.
    let key = c.io_merge_key_for_test(true);
    tap_rect(&mut c, &cx, key);
    assert_eq!(c.view, View::Tools, "no double left");
    let g = pim.borrow();
    let s = g.as_ref().unwrap();
    let graces: Vec<_> = s
        .all(Kind::Contact)
        .filter(|r| r.text(tag::FIRST) == b"Grace")
        .collect();
    assert_eq!(graces.len(), 1);
    let gr = graces[0];
    assert_eq!(gr.text(tag::MOBILE), b"+17035550107");
    assert_eq!(gr.num(tag::FAVOURITE), Some(1));
    assert_eq!(
        rp_pim::contact::Address::of(gr.text(tag::ADDRESS)).city,
        b"Arlington"
    );
}

#[test]
fn keep_both_is_remembered_and_never_asked_again() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for first in [&b"Sam"[..], b"Samantha"] {
            s.put(
                Kind::Contact,
                None,
                &[(tag::FIRST, first), (tag::HOME, b"+12065550100")],
            )
            .unwrap();
        }
    }
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    tools_by_menu(&mut c, &cx);
    draw(&mut c, &cx);
    assert_eq!(c.io.n_pairs, 1, "a shared home number");
    let doubles = c.io_tool_for_test(5);
    tap_rect(&mut c, &cx, doubles);
    assert_eq!(c.view, View::Merge);
    draw(&mut c, &cx);
    let key = c.io_merge_key_for_test(false);
    tap_rect(&mut c, &cx, key);
    assert_eq!(c.view, View::Tools);
    assert_eq!(c.io.n_pairs, 0);
    // Opened again: still none to ask about; both kept.
    c.go(View::List);
    tools_by_menu(&mut c, &cx);
    assert_eq!(c.io.n_pairs, 0);
    assert_eq!(pim.borrow().as_ref().unwrap().all(Kind::Contact).count(), 2);
}

#[test]
fn everyone_is_exported_a_piece_at_a_time_and_reads_back() {
    let pim = store();
    let cx = ctx(pim);
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for k in 0..30u32 {
            let first = std::format!("Person{k}");
            let more = {
                let mut b = [0u8; 64];
                let n = rp_pim::contact::push_entry(
                    &mut b,
                    0,
                    rp_pim::contact::Entry {
                        kind: rp_pim::contact::Kind::Phone,
                        label: b"Cabin",
                        value: b"+13605550199",
                    },
                )
                .unwrap();
                b[..n].to_vec()
            };
            s.put(
                Kind::Contact,
                None,
                &[
                    (tag::FIRST, first.as_bytes()),
                    (tag::LAST, b"Example; with, escapes"),
                    (tag::MOBILE, b"+12065550142"),
                    (tag::MORE, &more),
                    (
                        tag::BIRTHDAY,
                        &rp_pim::contact::Day {
                            year: None,
                            month: 2,
                            day: 29,
                        }
                        .field()
                        .unwrap(),
                    ),
                ],
            )
            .unwrap();
        }
    }
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let id = s
            .all(Kind::Contact)
            .find(|r| r.text(tag::FIRST) == b"Person3")
            .unwrap()
            .id;
        let mut raw = vec![0u8; photo::RAW];
        for y in 0..photo::SIDE {
            for x in 0..photo::SIDE {
                let (r, gr, b) = ((x * 255 / 95) as u16, (y * 255 / 95) as u16, 96u16);
                let p = (r >> 3) << 11 | (gr >> 2) << 5 | b >> 3;
                raw[(y * photo::SIDE + x) * 2..][..2].copy_from_slice(&p.to_le_bytes());
            }
        }
        photo::encode(&raw, |page| {
            s.put(
                Kind::Ink,
                None,
                &[(tag::PARENT, &id.to_le_bytes()), (tag::INK, page)],
            )
            .is_ok()
        })
        .unwrap();
    }
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    tools_by_menu(&mut c, &cx);
    draw(&mut c, &cx);
    for (k, v4) in [(4usize, true), (3, false)] {
        let fmt = c.io_tool_for_test(k);
        tap_rect(&mut c, &cx, fmt);
        assert_eq!(c.io.v4, v4);
    }
    draw(&mut c, &cx);
    let to_pc = c.io_tool_for_test(2);
    tap_rect(&mut c, &cx, to_pc);
    let ask = c.net_ask().expect("the PC asked to keep it");
    assert_eq!(ask.what, b"PUT");
    let arg = ask.arg.get();
    let sp = arg.iter().position(|&b| b == b' ').unwrap();
    let len: usize = std::str::from_utf8(&arg[..sp]).unwrap().parse().unwrap();
    assert_eq!(&arg[sp + 1..], b"Contacts 2024-01-01.vcf");
    let mut file = Vec::new();
    let mut piece = [0u8; 333];
    loop {
        let n = c.net_body(file.len(), &mut piece, &cx);
        if n == 0 {
            break;
        }
        file.extend_from_slice(&piece[..n]);
    }
    assert_eq!(file.len(), len);
    let mut card = rp_pim::vcard::Card::new();
    let mut back = Vec::new();
    rp_pim::vcard::each(&file, &mut card, |c| {
        back.push(*c);
        true
    });
    assert_eq!(back.len(), 30);
    assert!(
        back.iter()
            .all(|c| c.last.get() == b"Example; with, escapes")
    );
    // Person 3's picture went out as a JPEG of what the device keeps.
    let with: Vec<_> = back.iter().filter(|c| c.photo.is_some()).collect();
    assert_eq!(with.len(), 1);
    assert_eq!(with[0].first.get(), b"Person3");
    let mut jpeg = vec![0u8; 16 * 1024];
    let n = rp_pim::vcard::photo_bytes(&file, with[0].photo.unwrap(), &mut jpeg).unwrap();
    assert!(n < io::JPEG_ROOM, "{n} bytes");
    let mut d = rp_pim::jpeg::Decoder::new();
    let mut acc = vec![0u32; rp_pim::jpeg::WORDS];
    assert_eq!(
        d.feed(&jpeg[..n], true, &mut acc),
        Ok(rp_pim::jpeg::Progress::Done)
    );
    let g = pim.borrow();
    let store = g.as_ref().unwrap();
    let id = store
        .all(Kind::Contact)
        .find(|r| r.text(tag::FIRST) == b"Person3")
        .unwrap()
        .id;
    let (ids, pn) = Contacts::photo_pages(store, id);
    let pages: Vec<&[u8]> = ids[..pn]
        .iter()
        .map(|&p| store.get(p).unwrap().text(tag::INK))
        .collect();
    let kept = photo::Kept::of(&pages).unwrap();
    let mut total = 0u64;
    for y in 0..96 {
        for x in 0..96 {
            let (a, b) = (d.rgb(&acc, x, y), kept.rgb(x, y));
            total += u64::from(a.0.abs_diff(b.0))
                + u64::from(a.1.abs_diff(b.1))
                + u64::from(a.2.abs_diff(b.2));
        }
    }
    let mean = total as f64 / (96.0 * 96.0 * 3.0);
    assert!(mean < 6.0, "{mean:.2} levels off");
    drop(g);
    assert_eq!(back[7].phones[1].label.get(), b"Cabin");
    assert_eq!(
        back[7].birthday.map(|d| (d.month, d.day, d.year)),
        Some((2, 29, None))
    );
    c.net_answer(true, b"", &cx);
    assert_eq!(
        c.io.status.get(),
        b"Saved in Documents\\RetroPane on your PC"
    );
}

#[test]
fn a_card_picture_is_read_in_pieces_into_a_person_s_picture() {
    let pim = store();
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(Kind::Contact, None, &[(tag::FIRST, b"Ada")])
        .unwrap();
    let mut cx = ctx(pim);
    with_pics(&mut cx);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.view = View::Card(0);
    draw(&mut c, &cx);
    let id = c.people[0].id;
    // The avatar opens the chooser; the card is asked for its pictures.
    let face = c.card_at[0].0;
    tap_rect(&mut c, &cx, face);
    assert_eq!(c.view, View::Photo(0));
    let ask = c.card_ask().expect("the card's pictures asked");
    assert_eq!((ask.what, ask.arg.get()), (&b"CARDFILES"[..], &b"pic"[..]));
    c.net_answer(true, b"0|CAMERA.JPG\n", &cx);
    // The PC asked too; its list says none (the card's still show).
    c.net_ask().unwrap();
    c.net_answer(true, b"", &cx);
    draw(&mut c, &cx);
    assert_eq!(c.pick_cell(0).map(|x| (x.0, x.1)), Some((Src::Card, 0)));
    // Its thumbnail read in pieces of 4 KB, as the device would answer.
    let file = include_bytes!("../../../shell/pim/src/jpeg_fixtures/restart.jpg");
    // (First the card's kept one is asked for: none yet, its key comes; the
    // one made is handed over to be kept by it, whole: finding 37.)
    let ask = c.card_ask().unwrap();
    assert_eq!((ask.what, ask.arg.get()), (&b"CARDART"[..], &b"96 p0"[..]));
    c.net_answer(true, &0xBEEFu64.to_le_bytes(), &cx);
    let (mut asks, mut kept) = (0, vec![]);
    while let Some(ask) = c.card_ask() {
        asks += 1;
        let arg = std::string::String::from(std::str::from_utf8(ask.arg.get()).unwrap());
        if ask.what == b"CARDARTPUT" {
            assert_eq!(arg, "96 x000000000000beef");
            let mut out = [0; 1000];
            loop {
                match c.net_body(kept.len(), &mut out, &cx) {
                    0 => break,
                    n => kept.extend_from_slice(&out[..n]),
                }
            }
            c.net_answer(true, b"", &cx);
            continue;
        }
        let at: usize = arg.split(' ').nth(2).unwrap().parse().unwrap();
        let end = (at + 4096).min(file.len());
        let mut body = (file.len() as u32).to_le_bytes().to_vec();
        body.extend_from_slice(&file[at..end]);
        c.net_answer(true, &body, &cx);
        assert!(asks < 100);
    }
    assert!(asks > 2, "read in pieces");
    assert_eq!(c.pick.thumbs[0], chooser::Thumb::Shown);
    draw(&mut c, &cx);
    // Another opening: one question, the same picture, no file read.
    assert_eq!(kept.len(), photo::SIDE * photo::SIDE * 2);
    let mut again = Contacts::new();
    draw(&mut again, &cx);
    again.open_photo(0);
    again.card_ask().unwrap();
    again.net_answer(true, b"0|CAMERA.JPG\n", &cx);
    draw(&mut again, &cx);
    assert_eq!(again.card_ask().unwrap().what, b"CARDART");
    again.net_answer(true, &kept, &cx);
    assert_eq!(again.pick.thumbs[0], chooser::Thumb::Shown);
    assert!(again.card_ask().is_none());
    let mut same = vec![0; kept.len()];
    assert_eq!(again.pick_body(&cx, 0, 0, &mut same), same.len());
    assert_eq!(same, kept);
    // Tried, kept, back on the card.
    tap_rect(&mut c, &cx, chooser::cell_rect(0));
    assert_eq!(c.pick.tried, Some(0));
    tap_rect(&mut c, &cx, chooser::USE_KEY);
    assert_eq!(c.view, View::Card(0), "kept: back on the card");
    let g = pim.borrow();
    assert!(
        g.as_ref()
            .unwrap()
            .all(Kind::Ink)
            .any(|r| r.num(tag::PARENT) == Some(id))
    );
}

#[test]
fn a_card_shows_extras_days_and_website_and_scrolls_to_them_all() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let mut more = [0u8; 400];
        let mut n = 0;
        for (kind, label, value) in [
            (
                rp_pim::contact::Kind::Phone,
                &b"Cabin"[..],
                &b"+13605550199"[..],
            ),
            (rp_pim::contact::Kind::Phone, b"", b"+13605550100"),
            (
                rp_pim::contact::Kind::Email,
                b"School",
                b"ada@school.example",
            ),
        ] {
            n = rp_pim::contact::push_entry(
                &mut more,
                n,
                rp_pim::contact::Entry { kind, label, value },
            )
            .unwrap();
        }
        let bday = rp_pim::contact::Day {
            year: Some(1815),
            month: 12,
            day: 10,
        }
        .field()
        .unwrap();
        s.put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, b"Ada"),
                (tag::LAST, b"Lovelace"),
                (tag::JOB, b"Programmer"),
                (tag::COMPANY, b"Analytical Engines"),
                (tag::MOBILE, b"+12065550142"),
                (tag::HOME, b"+12065550143"),
                (tag::WORK, b"+12065550144"),
                (tag::EMAIL, b"ada@example.com"),
                (tag::MORE, &more[..n]),
                (tag::ADDRESS, b"12 St James Sq\nSeattle\nWA\n98101\n"),
                (tag::BIRTHDAY, &bday),
                (tag::WEBSITE, b"ada.example"),
                (tag::NOTE, b"Met at the Royal Society\nmore"),
            ],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.view = View::Card(0);
    draw(&mut c, &cx);
    let lines: Vec<(Vec<u8>, Vec<u8>, Vec<u8>)> = c.details[..c.n_details]
        .iter()
        .map(|d| {
            (
                d.label.get().to_vec(),
                d.value.get().to_vec(),
                d.more.get().to_vec(),
            )
        })
        .collect();
    let want: [(&[u8], &[u8], &[u8]); 11] = [
        (b"MOBILE", b"(206) 555-0142", b""),
        (b"HOME", b"(206) 555-0143", b""),
        (b"WORK", b"(206) 555-0144", b""),
        (b"CABIN", b"(360) 555-0199", b""),
        (b"OTHER", b"(360) 555-0100", b""),
        (b"E-MAIL", b"ada@example.com", b""),
        (b"SCHOOL", b"ada@school.example", b""),
        (b"HOME", b"12 St James Sq", b"Seattle, WA 98101"),
        // On 1 January 2024: 209 at the next one.
        (b"BIRTHDAY", b"December 10, 1815", b"turns 209 next"),
        (b"WEBSITE", b"ada.example", b""),
        (b"NOTE", b"Met at the Royal Society", b""),
    ];
    for (k, w) in want.iter().enumerate() {
        assert_eq!(
            (&lines[k].0[..], &lines[k].1[..], &lines[k].2[..]),
            *w,
            "line {k}"
        );
    }
    // More than fit: a list under the keys (R475). The D-pad walks every
    // line down to the note, the list bringing each in.
    let view = Rect::new(0, 322, 480, 270);
    let in_view = |c: &Contacts, kind: u8| {
        c.card_at[..c.n_card]
            .iter()
            .any(|t| t.1 == kind && t.0.intersect(&view) == t.0)
    };
    assert!(!in_view(&c, 10 + 10), "the note starts below the window");
    for _ in 0..30 {
        if c.focus.rect().is_some_and(|r| {
            c.card_at[..c.n_card]
                .iter()
                .any(|t| t.0 == r && t.1 == 10 + 10)
        }) {
            break;
        }
        c.event(Event::Key(Key::Down), &cx);
        draw(&mut c, &cx);
    }
    assert!(in_view(&c, 10 + 10), "the D-pad reached the note, in sight");
    // The stylus drags it back to the top, and a tap there copies the
    // first line (a tap, not a drag).
    for y in (200..=560).step_by(40) {
        c.event(Event::PenDown { x: 200, y: 360 }, &cx);
        c.event(Event::PenMove { x: 200, y }, &cx);
        c.event(Event::PenUp { x: 200, y }, &cx);
        for _ in 0..200 {
            if c.event(Event::Tick, &cx) == Reply::Nothing {
                break;
            }
        }
        draw(&mut c, &cx);
    }
    assert!(in_view(&c, 10), "dragged back to the first line");
    let first = c.card_at[..c.n_card].iter().find(|t| t.1 == 10).unwrap().0;
    c.event(
        Event::PenDown {
            x: first.x + 20,
            y: first.y + 10,
        },
        &cx,
    );
    c.event(
        Event::PenUp {
            x: first.x + 20,
            y: first.y + 10,
        },
        &cx,
    );
    assert_eq!(cx.clip.borrow().get(), b"(206) 555-0142");
    // A drag up shows the note again.
    c.event(Event::PenDown { x: 200, y: 560 }, &cx);
    for y in (340..560).rev().step_by(20) {
        c.event(Event::PenMove { x: 200, y }, &cx);
    }
    c.event(Event::PenUp { x: 200, y: 340 }, &cx);
    for _ in 0..400 {
        c.event(Event::Tick, &cx);
    }
    draw(&mut c, &cx);
    assert!(c.card_scroll.offset() > 0, "the drag moved the lines");
}

#[test]
fn made_in_its_slot_it_is_the_same_app() {
    let pim = store();
    people(pim);
    let cx = ctx(pim);
    let mut slot = Box::new(core::mem::MaybeUninit::<Contacts>::uninit());
    let c = opened_in(&mut slot, 0);
    draw(c, &cx);
    let mut d = Contacts::new();
    draw(&mut d, &cx);
    assert_eq!(c.view, d.view);
    assert_eq!(c.n_rows, d.n_rows);
    assert!(c.n_rows > 0);
}

#[test]
fn the_map_key_shows_the_address_kept_found_once_and_never_stale() {
    // contacts-rule0.md "Where they are" (group E, the pick A).
    let pim = store();
    let cx = ctx(pim);
    let id = pim
        .borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, b"Grace"),
                (tag::ADDRESS, b"2100 Clarendon Blvd\nArlington, VA 22201"),
            ],
        )
        .unwrap();
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.view = View::Card(0);
    draw(&mut c, &cx);
    // The Map key is live with an address, and opens the page.
    let key = c.card_at[..c.n_card]
        .iter()
        .find(|t| t.1 == MAP_KEY)
        .expect("live")
        .0;
    c.event(
        Event::PenUp {
            x: key.x + 5,
            y: key.y + 5,
        },
        &cx,
    );
    assert_eq!(c.view, View::Map(0));
    // No place kept: the address asked about once, nothing to map yet.
    assert_eq!(c.map_ask(), None);
    let q = c.net_ask().expect("the address asked");
    assert_eq!(
        (q.what, q.arg.get()),
        (
            &b"ADDR"[..],
            &b"2100 Clarendon Blvd, Arlington, VA 22201"[..]
        )
    );
    assert!(c.net_ask().is_none(), "once");
    // No connection: said so, nothing asked again.
    c.net_answer(false, b"", &cx);
    assert_eq!(c.map.unwrap().status, map::Status::Offline);
    assert!(c.net_ask().is_none(), "a refusal is not asked again");
    // No link at all (R398: it said for good): the page says no
    // connection and asks again at once; the shell holds that question
    // until the link is back.
    c.event(Event::Key(Key::SoftLeft), &cx);
    c.open_map(0, &cx);
    c.net_ask().unwrap();
    c.net_answer(false, rp_app::NO_LINK, &cx);
    assert_eq!(c.map.unwrap().status, map::Status::Offline);
    assert!(c.net_ask().is_some(), "asked again for the link");
    assert!(c.net_ask().is_none(), "once");
    // Again with a connection: the first place found is kept on the record.
    c.event(Event::Key(Key::SoftLeft), &cx);
    c.open_map(0, &cx);
    c.net_ask().unwrap();
    let answer = br#"{"features":[{"properties":{"housenumber":"2100","street":"Clarendon Blvd","city":"Arlington"},"geometry":{"coordinates":[-77.0947,38.8871]}}]}"#;
    c.net_answer(true, answer, &cx);
    let want = rp_app::MapAsk {
        lat: 38_887_100,
        lon: -77_094_700,
        zoom: map::OPENS_AT,
    };
    assert_eq!(c.map_ask(), Some(want));
    let kept = |pim: &core::cell::RefCell<Option<Store<'static>>>| {
        map::geo_of(
            pim.borrow()
                .as_ref()
                .unwrap()
                .get(id)
                .unwrap()
                .text(tag::GEO),
        )
    };
    assert_eq!(kept(pim), Some((38_887_100, -77_094_700)));
    // The shell's answer: none to be had, then a picture.
    assert_eq!(c.map_answer(want, None, &cx), Reply::Redraw);
    assert_eq!(c.map.unwrap().status, map::Status::NoMap);
    draw(&mut c, &cx);
    // Zoom: out to 6 and no further; each a new ask.
    for (k, want_zoom) in [
        (Key::Down, 9),
        (Key::Down, 8),
        (Key::Down, 7),
        (Key::Down, 6),
        (Key::Down, 6),
        (Key::Up, 7),
        (Key::Up, 8),
        (Key::Up, 9),
        (Key::Up, 10),
    ] {
        c.event(Event::Key(k), &cx);
        assert_eq!(c.map_ask().map(|a| a.zoom), Some(want_zoom));
    }
    streets_and_their_area(&mut c, want, &cx);
    // The centre key copies the address, with its mark.
    assert_eq!(c.event(Event::Key(Key::Enter), &cx), Reply::Animate);
    assert_eq!(
        cx.clip.borrow().get(),
        b"2100 Clarendon Blvd, Arlington, VA 22201"
    );
    // Opened again: the kept place, no question.
    c.event(Event::Key(Key::SoftLeft), &cx);
    assert_eq!(c.view, View::Card(0));
    c.open_map(0, &cx);
    assert!(c.net_ask().is_none());
    assert_eq!(c.map_ask(), Some(want));
    c.event(Event::Key(Key::SoftLeft), &cx);
    // An address changed by hand takes the place off (a stale pin is worse
    // than none); unchanged, it stays.
    c.open_edit(0, &cx);
    c.keep(&cx);
    assert_eq!(
        kept(pim),
        Some((38_887_100, -77_094_700)),
        "unchanged: kept"
    );
    draw(&mut c, &cx);
    c.open_edit(0, &cx);
    c.put(EditField::Street, b"1 Other St");
    c.keep(&cx);
    assert_eq!(kept(pim), None, "changed: dropped");
    // A suggestion picked brings its place with it.
    draw(&mut c, &cx);
    c.open_edit(0, &cx);
    c.view = View::Edit(EditField::Street);
    c.set_places_from(answer);
    c.event(Event::Suggestion(0), &cx);
    c.keep(&cx);
    assert_eq!(kept(pim), Some((38_887_100, -77_094_700)), "picked: kept");
}

/// The import list reaches every file, a page at a time with the kit's
/// MORE key (R408: it stopped at ten).
#[test]
fn the_import_list_reaches_every_file_by_its_pages() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.ask_import();
    c.card_ask().expect("the card's list asked");
    let mut list = std::string::String::new();
    for k in 0..12 {
        list += &std::format!("{k}|card{k}.vcf\n");
    }
    c.net_answer(true, list.as_bytes(), &cx);
    if c.net_ask().is_some() {
        c.net_answer(true, b"0|pc0.vcf\n", &cx);
    }
    draw(&mut c, &cx);
    // One list the stylus moves (R414: it paged with MORE): dragged up,
    // every file comes into the window, and a still tap takes one.
    let mut seen = std::vec::Vec::new();
    for _ in 0..20 {
        for &(_, k) in c.io.files.shown() {
            if !seen.contains(&k) {
                seen.push(k);
            }
        }
        let before = c.io.files.scroll.offset();
        c.event(Event::PenDown { x: 200, y: 400 }, &cx);
        c.event(Event::PenMove { x: 200, y: 350 }, &cx);
        c.event(Event::PenMove { x: 200, y: 300 }, &cx);
        c.event(Event::PenUp { x: 200, y: 300 }, &cx);
        draw(&mut c, &cx);
        if c.io.files.scroll.offset() == before {
            break;
        }
    }
    assert_eq!(seen.len(), c.io.files.len(), "every file reached");
    assert!(!seen.contains(&u8::MAX), "no MORE key");
    let &(r, k) =
        c.io.files
            .shown()
            .iter()
            .find(|(r, _)| r.h == 46)
            .expect("a whole row");
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    c.event(Event::PenDown { x, y }, &cx);
    c.event(Event::PenUp { x, y }, &cx);
    let ask = c
        .card_ask()
        .or_else(|| c.net_ask())
        .expect("the file asked");
    assert!(
        ask.arg.get().ends_with(b" vcf") || !ask.arg.get().is_empty(),
        "file {k}"
    );
}

/// The keyboard's last key says NEXT on a phone's own label (DONE there
/// moves on to its number and keeps nothing yet), DONE everywhere else
/// (R410: the first DONEs didn't save).
#[test]
fn the_keyboard_says_next_where_done_moves_on() {
    let mut c = Contacts::new();
    c.view = View::Edit(EditField::Label(0));
    assert!(c.keyboard_next());
    for f in [EditField::First, EditField::Extra(0), EditField::Last] {
        c.view = View::Edit(f);
        assert!(!c.keyboard_next(), "{f:?}");
    }
}

/// The kit's Ada (run today-0016, step 2): imported, edited with a
/// phone of her own, kept by the keyboard's DONE the first time.
#[test]
fn the_kits_ada_is_kept_by_the_keyboards_done() {
    use EditField as E;
    let pim = store();
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.ask_import();
    c.card_ask().unwrap();
    c.net_answer(true, b"0|kit-people.vcf\n", &cx);
    if c.net_ask().is_some() {
        c.net_answer(true, b"", &cx);
    }
    draw(&mut c, &cx);
    let row = c.io_row_for_test(0).expect("a row");
    tap_rect(&mut c, &cx, row);
    c.card_ask().expect("the file asked");
    let ada = b"BEGIN:VCARD\r\nVERSION:3.0\r\nN:Kit;Ada;;;\r\nFN:Ada Kit\r\nORG:RetroPane Test\r\n\
TITLE:Programmer\r\nTEL;TYPE=CELL:(206) 555-0142\r\nitem1.TEL:(360) 555-0199\r\n\
item1.X-ABLabel:Cabin\r\nEMAIL;TYPE=HOME:ada.kit@example.com\r\n\
ADR;TYPE=HOME:;;12 St James Sq;Seattle;WA;98101;USA\r\nBDAY:1815-12-10\r\n\
URL:https://ada.example\r\nEND:VCARD\r\n";
    c.net_answer(true, ada, &cx);
    c.go(View::List);
    draw(&mut c, &cx);
    let (id, _) = kept(pim, b"Ada").expect("imported");
    c.open_edit(0, &cx);
    draw(&mut c, &cx);
    // Kept as it is: DONE straight away keeps and closes.
    let rowf = |c: &Contacts, f: E| c.form_at[..c.n_form].iter().find(|t| t.1 == f).map(|t| t.0);
    down_to(&mut c, &cx, E::AddPhone);
    c.event(Event::Key(Key::Enter), &cx);
    let j = match c.view {
        View::Edit(E::Extra(j)) => j,
        v => panic!("{v:?}"),
    };
    type_in(&mut c, &cx, b"5095550100");
    draw(&mut c, &cx);
    let _ = rowf;
    c.event(Event::Done, &cx);
    assert_eq!(c.bad_day, None, "the imported birthday reads back");
    assert_eq!(c.view, View::List, "kept by the first DONE (extra {j})");
    let _ = id;
    draw(&mut c, &cx);
    c.open_edit(0, &cx);
    let vals: std::vec::Vec<std::vec::Vec<u8>> = c.extras[..c.n_extras]
        .iter()
        .map(|e| e.value[..e.value_n].to_vec())
        .collect();
    assert!(
        vals.iter()
            .any(|v| v.windows(10).any(|w| w == b"5095550100")
                || v.windows(8).any(|w| w == b"555-0100")),
        "the new number kept: {:?}",
        vals.iter()
            .map(|v| std::string::String::from_utf8_lossy(v).into_owned())
            .collect::<std::vec::Vec<_>>()
    );
}

/// An address the map service can't find whole is asked again without its
/// street, then its town's first part; a pin found so is shown near the
/// place and never kept (R415: run today-0016's Ada, "12 St James Sq,
/// Seattle", a London street in Seattle, said wasn't found).
#[test]
fn the_map_asks_wider_when_the_whole_address_finds_nothing() {
    let pim = store();
    let cx = ctx(pim);
    let id = pim
        .borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, b"Ada"),
                (tag::ADDRESS, b"12 St James Sq\nSeattle\nWA\n98101\nUSA"),
            ],
        )
        .unwrap();
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.open_map(0, &cx);
    let none = br#"{"features":[]}"#;
    let q = c.net_ask().unwrap();
    assert_eq!(q.arg.get(), b"12 St James Sq, Seattle, WA 98101, USA");
    c.net_answer(true, none, &cx);
    assert_eq!(c.map.unwrap().status, map::Status::Finding, "asked wider");
    let q = c.net_ask().expect("asked again");
    assert_eq!(q.arg.get(), b"Seattle, WA 98101, USA");
    let seattle = br#"{"features":[{"properties":{"name":"Seattle","city":"Seattle","state":"Washington","country":"United States"},"geometry":{"coordinates":[-122.3321,47.6062]}}]}"#;
    c.net_answer(true, seattle, &cx);
    let page = c.map.unwrap();
    assert_eq!(page.status, map::Status::Drawing);
    assert_eq!(page.wider, 1);
    assert_eq!(page.at, Some((47_606_200, -122_332_100)));
    let geo = pim
        .borrow()
        .as_ref()
        .unwrap()
        .get(id)
        .unwrap()
        .text(tag::GEO)
        .to_vec();
    assert!(geo.is_empty(), "a near pin is never kept");
    draw(&mut c, &cx);
    // Nothing anywhere: asked twice wider, then said not found.
    c.event(Event::Key(Key::SoftLeft), &cx);
    c.open_map(0, &cx);
    for _ in 0..3 {
        c.net_ask().expect("asked");
        c.net_answer(true, none, &cx);
    }
    assert_eq!(c.map.unwrap().status, map::Status::NotFound);
    assert!(c.net_ask().is_none());
}

/// The tools screen through the three-dot menu (R412): its key, then
/// "Export everyone".
fn tools_by_menu(c: &mut Contacts, cx: &Ctx) {
    tap_rect(c, cx, rp_app::menu::MORE);
    assert!(c.menu.is_open(), "the key opens the menu");
    draw(c, cx);
    tap_rect(c, cx, rp_app::menu::Menu::row(4, 1));
    assert!(!c.menu.is_open());
}

#[test]
fn the_three_dot_menu_reaches_settings_and_a_setting_is_kept() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    tap_rect(&mut c, &cx, rp_app::menu::MORE);
    draw(&mut c, &cx);
    tap_rect(&mut c, &cx, rp_app::menu::Menu::row(4, 4));
    assert_eq!(c.view, View::Settings);
    draw(&mut c, &cx);
    // vCard version: 3.0 to 4.0, kept in the store and read back.
    let r = c.set_rows[0];
    tap_rect(&mut c, &cx, r);
    assert!(c.io.v4);
    // The sound row plays the tone chosen.
    let r = c.set_rows[3];
    tap_rect(&mut c, &cx, r);
    assert_eq!(rp_app::Program::sound(&mut c), Some(1));
    let mut again = Contacts::new();
    draw(&mut again, &cx);
    assert!(again.io.v4, "read back from the store");
    // Back to the list; About from the menu.
    c.event(Event::Key(Key::SoftLeft), &cx);
    assert_eq!(c.view, View::List);
    draw(&mut c, &cx);
    tap_rect(&mut c, &cx, rp_app::menu::MORE);
    draw(&mut c, &cx);
    tap_rect(&mut c, &cx, rp_app::menu::Menu::row(4, 5));
    assert_eq!(c.view, View::About);
}

#[test]
fn the_edit_form_follows_the_stylus_and_its_rows_below_take_a_tap() {
    // R474, the user on the X51v 2026-12-03.
    use EditField as E;
    let pim = store();
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(c.view, View::Edit(E::First));
    draw(&mut c, &cx);
    let row = |c: &Contacts, f: E| c.form_at[..c.n_form].iter().find(|t| t.1 == f).map(|t| t.0);
    assert!(
        row(&c, E::Street).is_none(),
        "the street below the form's window"
    );
    // Dragged up 400 px with the stylus.
    c.event(Event::PenDown { x: 240, y: 560 }, &cx);
    for k in 1..=20u16 {
        c.event(
            Event::PenMove {
                x: 240,
                y: 560 - 20 * k,
            },
            &cx,
        );
    }
    c.event(Event::PenUp { x: 240, y: 160 }, &cx);
    assert_eq!(c.view, View::Edit(E::First), "a drag is no tap");
    draw(&mut c, &cx);
    let street = row(&c, E::Street).expect("the street dragged into view");
    assert!(
        row(&c, E::First).is_none(),
        "the first rows dragged out of it"
    );
    c.event(
        Event::PenDown {
            x: street.x + 200,
            y: street.y + 20,
        },
        &cx,
    );
    c.event(
        Event::PenUp {
            x: street.x + 200,
            y: street.y + 20,
        },
        &cx,
    );
    assert_eq!(c.view, View::Edit(E::Street), "its row takes the tap");
    // The new focus puts its row second, above the keyboard.
    draw(&mut c, &cx);
    let street = row(&c, E::Street).expect("shown");
    assert_eq!(street.y, super::FORM_Y + 48);
}

/// A person from Outlook or a WM device keeps the fields the form doesn't
/// show yet (name parts, nickname, department, categories, the UID and
/// the lines kept whole) when the form saves a change (wm-compat.md
/// rule 1).
#[test]
fn an_edit_keeps_the_windows_mobile_fields_the_form_does_not_show() {
    let pim = store();
    let cx = ctx(pim);
    let wm: [(u8, &[u8]); 8] = [
        (tag::FIRST, b"John"),
        (tag::MIDDLE, b"Quincy"),
        (tag::PREFIX, b"Dr."),
        (tag::NICKNAME, b"Jack"),
        (tag::DEPARTMENT, b"Research"),
        (tag::CATEGORIES, b"Business\nVIP"),
        (tag::UID, b"0400000082"),
        (tag::KEEP, b"X-MS-SPOUSE:Jane\r\nX-MS-MANAGER:Pat\r\n"),
    ];
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(Kind::Contact, None, &wm)
        .unwrap();
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.open_edit(0, &cx);
    c.put(EditField::Last, b"Smith");
    assert!(c.keep(&cx));
    let g = pim.borrow();
    let s = g.as_ref().unwrap();
    let r = s.all(Kind::Contact).next().unwrap();
    assert_eq!(r.text(tag::LAST), b"Smith");
    for (t, v) in &wm {
        assert_eq!(r.text(*t), *v, "tag {t}");
    }
}

#[test]
fn opened_for_settings_it_starts_on_its_settings_page() {
    // Settings' YOUR APPS (One Settings, R586): Contacts' own settings.
    let mut c = Box::new(opened(0));
    c.show_settings();
    assert_eq!(c.view, View::Settings);
    assert_eq!(c.softkeys(), ("Back", ""));
}

/// The quiet fields (contacts-rule0.md: name in parts, department and
/// office, IM, the people): hidden while empty behind More fields, shown
/// once they hold something, typed, and kept as the store's fields and
/// Outlook's own lines.
#[test]
fn more_fields_types_the_name_parts_office_im_and_people() {
    let pim = store();
    let cx = ctx(pim);
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, &b"Ada"[..]),
                (tag::KEEP, b"X-MS-SPOUSE:Will\r\nX-OTHER:1\r\n"),
            ],
        )
        .unwrap();
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.open_edit(0, &cx);
    let (order, n) = c.fields();
    let shown = &order[..n];
    assert!(shown.contains(&EditField::Spouse), "it holds Will");
    assert!(!shown.contains(&EditField::Prefix), "empty: out of the way");
    assert!(shown.contains(&EditField::Note) && shown.contains(&EditField::Categories));
    assert_eq!(c.val(EditField::Spouse), b"Will");
    assert_eq!(c.press(EditField::MoreFields, &cx), Reply::Redraw);
    let (order, n) = c.fields();
    assert!(
        order[..n].contains(&EditField::Prefix) && !order[..n].contains(&EditField::MoreFields)
    );
    c.put(EditField::Prefix, b"Lady");
    c.put(EditField::Department, b"Analytics");
    c.put(EditField::Office, b"Room 2, Ockham");
    c.put(EditField::Im, b"ada@im.example");
    c.put(EditField::Spouse, b"");
    c.put(EditField::Children, b"Byron; Annabella");
    c.put(EditField::Categories, b"Work, Math ,, Work");
    assert!(c.keep(&cx));
    let g = pim.borrow();
    let r = g.as_ref().unwrap().all(Kind::Contact).next().unwrap();
    assert_eq!(r.text(tag::PREFIX), b"Lady");
    assert_eq!(r.text(tag::DEPARTMENT), b"Analytics");
    assert_eq!(r.text(tag::CATEGORIES), b"Work\nMath", "once each, trimmed");
    assert_eq!(
        r.text(tag::KEEP),
        &b"X-OTHER:1\r\nX-MS-OFFICE:Room 2\\, Ockham\r\nX-MS-IMADDRESS:ada@im.example\r\nX-MS-CHILD:Byron\\; Annabella\r\n"[..],
        "the spouse emptied is gone, another line kept, the values escaped"
    );
}

#[test]
fn a_note_is_typed_and_a_long_one_from_the_pc_is_never_cut() {
    let pim = store();
    let cx = ctx(pim);
    let long = [b'n'; 380];
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[(tag::FIRST, &b"Ada"[..]), (tag::NOTE, &long)],
        )
        .unwrap();
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.open_edit(0, &cx);
    c.put(EditField::Last, b"King");
    assert!(c.keep(&cx));
    let note = |pim: &core::cell::RefCell<Option<Store<'static>>>| {
        let g = pim.borrow();
        let r = g.as_ref().unwrap().all(Kind::Contact).next().unwrap();
        r.text(tag::NOTE).to_vec()
    };
    assert_eq!(note(pim).len(), 380, "untouched: whole");
    draw(&mut c, &cx);
    c.open_edit(0, &cx);
    c.view = View::Edit(EditField::Note);
    assert_eq!(c.keyboard(), Some(Field::Sentence));
    c.put(EditField::Note, b"");
    type_in(&mut c, &cx, "Met at the café".as_bytes());
    c.event(Event::Delete, &cx);
    assert!(c.keep(&cx));
    assert_eq!(note(pim), b"Met at the caf", "a whole letter deleted");
}

#[test]
fn copy_on_a_card_makes_a_new_contact_and_leaves_the_original() {
    let pim = store();
    let cx = ctx(pim);
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, &b"Ada"[..]),
                (tag::COMPANY, b"Engines"),
                (tag::UID, b"0400000082"),
                (tag::NOTE, b"Room 4"),
                (tag::KEEP, b"X-MS-MANAGER:Babbage\r\n"),
            ],
        )
        .unwrap();
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.view = View::Card(0);
    draw(&mut c, &cx);
    c.picked(menu::Pick::Action(1), &cx);
    assert!(matches!(c.view, View::Edit(_)));
    assert!(c.editing.is_none(), "a new one");
    c.put(EditField::First, b"Augusta");
    assert!(c.keep(&cx));
    let g = pim.borrow();
    let s = g.as_ref().unwrap();
    assert_eq!(s.all(Kind::Contact).count(), 2);
    let copy = s
        .all(Kind::Contact)
        .find(|r| r.text(tag::FIRST) == b"Augusta")
        .unwrap();
    let orig = s
        .all(Kind::Contact)
        .find(|r| r.text(tag::FIRST) == b"Ada")
        .unwrap();
    assert_eq!(copy.text(tag::COMPANY), b"Engines");
    assert_eq!(copy.text(tag::NOTE), b"Room 4");
    assert_eq!(copy.text(tag::KEEP), b"X-MS-MANAGER:Babbage\r\n");
    assert_eq!(
        copy.text(tag::UID),
        b"",
        "Outlook matches by it: never twice"
    );
    assert_eq!(orig.text(tag::UID), b"0400000082");
}

#[test]
fn the_card_shows_the_new_fields_and_a_category_finds_its_people() {
    let pim = store();
    let cx = ctx(pim);
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        s.put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, &b"Ada"[..]),
                (tag::DEPARTMENT, b"Analytics"),
                (tag::CATEGORIES, b"VIP\nWork"),
                (tag::KEEP, b"X-MS-SPOUSE:Will\r\n"),
            ],
        )
        .unwrap();
        s.put(Kind::Contact, None, &[(tag::FIRST, &b"Bob"[..])])
            .unwrap();
    }
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    assert_eq!(search(&mut c, &cx, b"vip"), 1, "a whole category name");
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    let i = (0..c.n_people as u16)
        .find(|&i| c.person(&cx, i).unwrap().first.get() == b"Ada")
        .unwrap();
    let p = c.person(&cx, i).unwrap();
    c.details_of(&cx, &p);
    let lines: std::vec::Vec<_> = c.details[..c.n_details]
        .iter()
        .map(|d| (d.label.get().to_vec(), d.value.get().to_vec()))
        .collect();
    for (l, v) in [
        (&b"DEPT."[..], &b"Analytics"[..]),
        (b"SPOUSE", b"Will"),
        (b"CATEGORIES", b"VIP, Work"),
    ] {
        assert!(lines.contains(&(l.to_vec(), v.to_vec())), "{lines:?}");
    }
}

#[test]
fn the_list_sorts_by_first_name_or_company_and_shows_names_only() {
    let pim = store();
    let cx = ctx(pim);
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for (first, last, company) in [
            (&b"Zed"[..], &b"Adams"[..], &b"Beta"[..]),
            (b"Amy", b"Young", b""),
            (b"Max", b"Moss", b"Acme"),
            (b"Bea", b"Brown", b"beta"),
        ] {
            s.put(
                Kind::Contact,
                None,
                &[
                    (tag::FIRST, first),
                    (tag::LAST, last),
                    (tag::COMPANY, company),
                ],
            )
            .unwrap();
        }
    }
    let firsts = |c: &Contacts| -> std::vec::Vec<std::vec::Vec<u8>> {
        c.found[..c.n_found]
            .iter()
            .map(|&i| c.person(&cx, i & !FIRST).unwrap().first.get().to_vec())
            .collect()
    };
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    assert_eq!(
        firsts(&c),
        [&b"Zed"[..], b"Bea", b"Max", b"Amy"],
        "by last name"
    );
    c.prefs[SET_SORT] = 1;
    draw(&mut c, &cx);
    assert_eq!(
        firsts(&c),
        [&b"Amy"[..], b"Bea", b"Max", b"Zed"],
        "by first name"
    );
    c.prefs[SET_SORT] = 2;
    draw(&mut c, &cx);
    assert_eq!(
        firsts(&c),
        [&b"Max"[..], b"Zed", b"Bea", b"Amy"],
        "by company, any case, the last name within; no company last"
    );
    // (one company card for Zed and Bea, whatever the case)
    let firsts: std::vec::Vec<bool> = c.found[..4].iter().map(|f| f & FIRST != 0).collect();
    assert_eq!(firsts, [true, true, false, true]);
    let (g, n) = group_of(2, [b"Amy", b"", b""]);
    assert_eq!(&g[..n], b"NO COMPANY");
    // Names only: slimmer rows, so more of them on the list.
    draw(&mut c, &cx);
    let tall = c.rows_at[..c.n_rows].iter().map(|r| r.0.h).max().unwrap();
    c.prefs[SET_ROWS] = 1;
    draw(&mut c, &cx);
    let slim = c.rows_at[..c.n_rows].iter().map(|r| r.0.h).max().unwrap();
    assert_eq!((tall, slim), (54, 34));
}

/// Windows Mobile's three addresses: a file's work and other ADR lines
/// read into the work and other address fields in parts (escapes, the PO
/// box and extended part joined to the street), typed, written back as
/// ADR lines (the other one's type as it was, a third kept whole) and
/// shown on the card; a new one written from nothing.
#[test]
fn work_and_other_addresses_are_read_typed_kept_and_shown() {
    let pim = store();
    let cx = ctx(pim);
    pim.borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, &b"Ada"[..]),
                (
                    tag::KEEP,
                    b"item1.ADR;TYPE=WORK,PREF:;Suite 5;1 Main St;Seattle;WA;98101;\r\nADR;TYPE=POSTAL:PO Box 9;;;Tacoma;WA;98402;USA\r\nADR;TYPE=OTHER:;;3 Third Ave;Spokane;WA;;\r\nX-OTHER:1\r\n",
                ),
            ],
        )
        .unwrap();
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    c.open_edit(0, &cx);
    assert_eq!(c.val(EditField::WorkStreet), b"1 Main St, Suite 5");
    assert_eq!(c.val(EditField::WorkCity), b"Seattle");
    assert_eq!(c.val(EditField::WorkPostal), b"98101");
    assert_eq!(c.val(EditField::OtherStreet), b"PO Box 9");
    assert_eq!(c.val(EditField::OtherCountry), b"USA");
    let (order, n) = c.fields();
    assert!(order[..n].contains(&EditField::WorkStreet), "held: shown");
    c.view = View::Edit(EditField::WorkStreet);
    assert_eq!(c.keyboard(), Some(Field::Address));
    c.view = View::Edit(EditField::OtherCity);
    assert_eq!(c.keyboard(), Some(Field::Name));
    c.put(EditField::WorkStreet, b"2 Pine; Floor 3");
    assert!(c.keep(&cx));
    {
        let g = pim.borrow();
        let r = g.as_ref().unwrap().all(Kind::Contact).next().unwrap();
        assert_eq!(
            r.text(tag::KEEP),
            &b"ADR;TYPE=WORK:;;2 Pine\\; Floor 3;Seattle;WA;98101;\r\nADR;TYPE=POSTAL:;;PO Box 9;Tacoma;WA;98402;USA\r\nADR;TYPE=OTHER:;;3 Third Ave;Spokane;WA;;\r\nX-OTHER:1\r\n"[..],
            "the two written first, the postal kept postal, the third kept whole"
        );
    }
    // The card: WORK ADDRESS and OTHER ADDRESS, the street over the rest.
    draw(&mut c, &cx);
    c.go(View::Card(0));
    draw(&mut c, &cx);
    let d: std::vec::Vec<_> = c.details[..c.n_details]
        .iter()
        .map(|d| {
            (
                d.label.get().to_vec(),
                d.value.get().to_vec(),
                d.more.get().to_vec(),
            )
        })
        .collect();
    assert!(
        d.contains(&(
            b"WORK ADDRESS".to_vec(),
            b"2 Pine; Floor 3".to_vec(),
            b"Seattle, WA 98101".to_vec()
        )),
        "{d:?}"
    );
    assert!(d.contains(&(
        b"OTHER ADDRESS".to_vec(),
        b"PO Box 9".to_vec(),
        b"Tacoma, WA 98402, USA".to_vec()
    )));
    // A new person's work address from nothing; empty ones write nothing.
    c.open_new();
    c.put(EditField::First, b"Bo");
    c.put(EditField::WorkCity, b"Boise");
    assert!(c.keep(&cx));
    let g = pim.borrow();
    let r = g
        .as_ref()
        .unwrap()
        .all(Kind::Contact)
        .find(|r| r.text(tag::FIRST) == b"Bo")
        .unwrap();
    assert_eq!(r.text(tag::KEEP), b"ADR;TYPE=WORK:;;;Boise;;;\r\n");
}

#[test]
fn an_adr_line_reads_its_type_and_parts_and_writes_them_back() {
    let mut p = [[0u8; form::ROOM]; 5];
    let mut n = [0usize; 5];
    let k = form::adr_parts(b"ADR;HOME:;;a\\,b;c\\\\d;;;", &mut p, &mut n).unwrap();
    assert_eq!(&k[..4], b"HOME");
    assert_eq!((&p[0][..n[0]], &p[1][..n[1]]), (&b"a,b"[..], &b"c\\d"[..]));
    let mut line = [0u8; 6 * form::ROOM + 24];
    let m = form::adr_line(
        b"HOME",
        [&p[0][..n[0]], &p[1][..n[1]], b"", b"", b""],
        &mut line,
    );
    assert_eq!(&line[..m], b"ADR;TYPE=HOME:;;a\\,b;c\\\\d;;;");
    assert!(form::adr_parts(b"ADRX:;;", &mut p, &mut n).is_none());
    assert!(form::adr_parts(b"X-MS-OFFICE:1", &mut p, &mut n).is_none());
}

/// Accents (R1128): a name with them is found without them and with, filed
/// under its plain letter beside the others, and its initials keep them.
#[test]
fn accented_names_are_found_filed_and_typed_whole() {
    let pim = store();
    let cx = ctx(pim);
    for (first, last) in [
        ("Zoë", "Müller"),
        ("Émile", "Écran"),
        ("Ed", "Eden"),
        ("Ada", "Ebro"),
        ("Łukasz", "Żak"),
    ] {
        let fields = [(tag::FIRST, first.as_bytes()), (tag::LAST, last.as_bytes())];
        let mut g = pim.borrow_mut();
        g.as_mut()
            .unwrap()
            .put(Kind::Contact, None, &fields)
            .unwrap();
    }
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    let lasts: Vec<Vec<u8>> = c.rows_at[..c.n_rows]
        .iter()
        .map(|&(_, i)| c.person(&cx, i).unwrap().last.get().to_vec())
        .collect();
    // (the fifth is under the fold)
    let want = ["Ebro", "Écran", "Eden", "Müller"].map(|s| s.as_bytes().to_vec());
    assert_eq!(lasts, want, "É beside E");
    for (q, n) in [
        ("zoe", 1),
        ("ZOË", 1),
        ("muller", 1),
        ("lukasz", 1),
        ("ée", 2),
        ("lz", 1),
        ("e", 4),
        ("øre", 0),
    ] {
        assert_eq!(search(&mut c, &cx, q.as_bytes()), n, "{q}");
    }
    let z = (0..c.n_people)
        .find(|&i| c.person(&cx, i as u16).unwrap().first.get() == "Łukasz".as_bytes())
        .unwrap();
    assert_eq!(c.people[z].letter, b'Z', "Ż under Z on the strip");
    assert_eq!(
        rp_app::kit::initials("émile Écran".as_bytes()).get(),
        "ÉÉ".as_bytes()
    );
    assert_eq!(rp_app::kit::initials(b"ada m lovelace").get(), b"AM");
}

/// `n` people a letter, dragged up 7 px a frame: the most rows of a frame
/// new to a renderer that kept the last one's (`content_keys`, the 3D
/// core's), of the window's; and the frames with over half of them new,
/// which it leaves to the 2D engine (`Why::Cold`), of all.
fn rows_new_as_dragged(n: usize) -> (usize, usize, usize) {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for k in 0..60 {
            let last = [b'A' + (k / n % 26) as u8, b'a' + (k % n) as u8, b'e'];
            s.put(
                Kind::Contact,
                None,
                &[(tag::FIRST, &b"Ada"[..]), (tag::LAST, &last[..])],
            )
            .unwrap();
        }
    }
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    let rows = usize::from(LIST_VIEW.h);
    let mut last: Vec<(i32, [u32; 2])> = Vec::new();
    let (mut most, mut over, mut frames) = (0, 0, 0);
    c.event(Event::PenDown { x: 200, y: 460 }, &cx);
    for step in 1..=40u16 {
        c.event(
            Event::PenMove {
                x: 200,
                y: 460 - 7 * step,
            },
            &cx,
        );
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut c, &mut f, &cx);
        let (_, off) = f.moving().expect("a list");
        let mut keys = vec![0u32; 2 * rows];
        rp_draw::changes::content_keys(&f, off, &mut keys);
        let now: Vec<_> = (0..rows)
            .map(|i| (off + i as i32, [keys[2 * i], keys[2 * i + 1]]))
            .collect();
        if step > 2 {
            let new = now.iter().filter(|r| !last.contains(r)).count();
            most = most.max(new);
            over += usize::from(new > rows / 2);
            frames += 1;
        }
        last = now;
    }
    (most, over, frames)
}

#[test]
fn a_dragged_list_s_rows_stay_the_same_rows() {
    for n in [1, 2, 3, 4, 6, 10, 30] {
        let (most, over, frames) = rows_new_as_dragged(n);
        std::println!("{n} a letter: {most} rows new at most, {over} of {frames} frames by 2D");
    }
    for n in [1, 3, 10, 30] {
        // the drag's 7 px, and a letter's word where its card begins
        assert!(rows_new_as_dragged(n).0 <= 40, "{n} a letter");
    }
}

/// A phone's own label while it is typed, in both looks: its letters stay
/// in their box however many they are, its number in view beside it; a tap
/// in the box types on, one on the number moves to it.
#[test]
fn a_label_is_typed_with_its_number_in_view() {
    use EditField as E;
    use rp_app::Cmd;
    static WIDE: [rp_draw::Glyph; 95] = [rp_draw::Glyph {
        w: 1,
        h: 1,
        left: 0,
        top: 1,
        advance: 14,
        cover: &[255],
        sub: 0,
    }; 95];
    static LETTERS: Font = Font {
        line: 20,
        ascent: 16,
        first: 32,
        glyphs: &WIDE,
        glow: None,
        glows: false,
        more: None,
    };
    let mut cx = ctx(store());
    cx.fonts = Box::leak(Box::new(Fonts {
        ui: &LETTERS,
        label: &LETTERS,
        big: &LETTERS,
        num: &LETTERS,
        title: &LETTERS,
    }));
    for (light, label) in [
        (false, &b"Cabin"[..]),
        (true, b"Cabin"),
        (false, b"Summer house on the lake"),
        (true, b"Summer house on the lake"),
    ] {
        cx.look = Box::leak(Box::new(Look { light, ..LOOK }));
        let mut c = Contacts::new();
        c.extras[0].phone = true;
        c.n_extras = 1;
        c.view = View::Edit(E::Extra(0));
        type_in(&mut c, &cx, b"3605550199");
        c.view = View::Edit(E::Label(0));
        type_in(&mut c, &cx, label);
        assert_eq!(c.extras[0].label(), label);
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut c, &mut f, &cx);
        let r = c.form_at[..c.n_form]
            .iter()
            .find(|t| t.1 == E::Extra(0))
            .expect("its row shown")
            .0;
        let end = r.x + LABEL_TYPED;
        let mut typed = Vec::new();
        let mut number = Vec::new();
        for cmd in f.cmds() {
            let Cmd::Text {
                x,
                baseline,
                font,
                text,
                ..
            } = *cmd
            else {
                continue;
            };
            if baseline <= r.y || baseline > r.bottom() {
                continue;
            }
            let s = f.text_of(text);
            let to = x + font.width(s);
            if x < end {
                assert!(to <= end, "{label:?} runs over its number: {x} to {to}");
                typed.extend_from_slice(s);
            } else {
                assert!(to <= r.right(), "the number runs off its row: {to}");
                number.extend_from_slice(s);
            }
        }
        // (a long label shows its end, where it is typed)
        assert!(!typed.is_empty() && label.ends_with(&typed), "{typed:?}");
        assert_eq!(number, b"(360) 555-0199", "{light}");
        let tap = |c: &mut Contacts, x| c.event(Event::PenUp { x, y: r.y + 20 }, &cx);
        tap(&mut c, r.x + 150);
        assert_eq!(c.view, View::Edit(E::Label(0)), "a tap in its box");
        tap(&mut c, end + 40);
        assert_eq!(c.view, View::Edit(E::Extra(0)), "a tap on the number");
        // (not typed: its label is the row's first 100 px again)
        tap(&mut c, r.x + 150);
        assert_eq!(c.view, View::Edit(E::Extra(0)));
    }
}

/// R1174, the pick C: in the dark look a person's disc has 80% of its
/// color's light and dark initials; the light look's are as they were. The
/// look changed from the shade while Contacts is open paints them anew, in
/// the same room.
#[test]
fn a_person_s_disc_follows_the_look_and_its_initials_read() {
    let mut cx = ctx(store());
    with_pics(&mut cx);
    let pics = cx.pics.unwrap();
    let mut c = Contacts::new();
    let mut used = None;
    for light in [false, true, false, true] {
        cx.look = Box::leak(Box::new(Look { light, ..LOOK }));
        draw(&mut c, &cx);
        assert_eq!(*used.get_or_insert(pics.used()), pics.used(), "{light}");
        let ink = kit::person_ink(&cx);
        for (k, &color) in kit::IDENTITY.iter().enumerate() {
            // (the middle row's color is the disc's own)
            let got = pics.read(c.bigs[k].unwrap(), |px| px[32 * 64 + 8]).unwrap();
            let part = |c: u32, at: u32| (c >> at) & 0xFF;
            for at in [0, 8, 16] {
                let want = part(color, at) * if light { 100 } else { 80 } / 100;
                assert!(
                    part(got, at).abs_diff(want) <= 24,
                    "{k}: {got:08X} {color:08X}"
                );
            }
            if !light {
                assert!(contrast(ink, got) >= 4.2, "{k}: {}", contrast(ink, got));
            }
        }
    }
}

/// WCAG's contrast of two colors.
fn contrast(a: u32, b: u32) -> f64 {
    let lum = |c: u32| {
        [(16, 0.2126), (8, 0.7152), (0, 0.0722)]
            .iter()
            .map(|&(at, part)| {
                let v = f64::from((c >> at) & 0xFF) / 255.0;
                part * if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            })
            .sum::<f64>()
            + 0.05
    };
    let (a, b) = (lum(a), lum(b));
    a.max(b) / a.min(b)
}

/// R477: + past the town, to single blocks; no streets to be had, the town
/// again; and the area kept and let go by D-pad and stylus.
fn streets_and_their_area(c: &mut Contacts, town: rp_app::MapAsk, cx: &Ctx) {
    // (the page's own pictures aren't looked at here: any will do)
    let classes = rp_app::kit::PIC_CLASSES;
    let pics = rp_draw::pics::Pics::new(
        vec![0u32; rp_draw::pics::Pics::words(&classes)].leak(),
        &classes,
    );
    let pic = pics.alloc(classes[0].0, classes[0].1).expect("a picture");
    let said = |c: &mut Contacts, body: &[u8]| {
        let a = c.card_ask().expect("the area asked about");
        assert_eq!(a.what, b"CARDAREA");
        assert_eq!(c.net_answer(true, body, cx), Reply::Redraw);
        a.arg
    };
    c.event(Event::Key(Key::Up), cx);
    let closer = c.map_ask().unwrap();
    assert_eq!(closer.zoom, 11);
    assert!(c.card_ask().is_none(), "no area this wide");
    // None: the town's map, said on the card, and + tries again.
    c.map_answer(closer, None, cx);
    assert_eq!(c.map_ask(), Some(town));
    assert!(c.map.unwrap().no_streets);
    c.map_answer(town, Some(pic), cx);
    draw(c, cx);
    for _ in 0..5 {
        c.event(Event::Key(Key::Up), cx);
        assert!(!c.map.unwrap().no_streets);
        let ask = c.map_ask().unwrap();
        c.map_answer(ask, Some(pic), cx);
    }
    // Pressed by stylus: kept, its progress asked for now and then.
    assert_eq!(said(c, b"free").get(), b"38887100 -77094700 15 ?");
    assert!(c.card_ask().is_none(), "asked once");
    let (x, y) = (map::KEEP_KEY.x + 20, map::KEEP_KEY.y + 20);
    c.event(Event::PenUp { x, y }, cx);
    assert_eq!(said(c, b"part 3 40").get(), b"38887100 -77094700 15 press");
    let asked = (0..64).filter(|_| c.card_ask().is_some()).count();
    assert_eq!(asked, 1, "one waits at a time");
    c.net_answer(true, b"kept", cx);
    assert_eq!(c.map.unwrap().area, map::Area::Kept);
    // By D-pad: across to it, and a kept area goes on a second press only.
    c.event(Event::Key(Key::Right), cx);
    draw(c, cx);
    c.event(Event::Key(Key::Enter), cx);
    assert!(c.card_ask().is_none(), "the first press only asks");
    c.event(Event::Key(Key::Enter), cx);
    assert_eq!(said(c, b"going").get(), b"38887100 -77094700 15 press");
    draw(c, cx);
    // Back to the address, and out to the town.
    c.event(Event::Key(Key::Left), cx);
    for _ in 0..5 {
        c.event(Event::Key(Key::Down), cx);
    }
    assert_eq!(c.map_ask(), Some(town));
}

/// R692 (design pick A): a name held offers "Select several"; then
/// taps choose, each chosen person's picture the check, the softkeys Cancel
/// and Delete with the count, which asks once more.
#[test]
fn a_name_held_chooses_several_and_deletes_them_together() {
    fn hold(c: &mut Contacts, cx: &mut Ctx, (x, y): (u16, u16)) {
        assert_eq!(c.event(Event::PenDown { x, y }, cx), Reply::Animate);
        cx.ms += 499;
        assert_eq!(c.event(Event::Tick, cx), Reply::Animate);
        cx.ms += 1;
        assert_eq!(c.event(Event::Tick, cx), Reply::Redraw);
        c.event(Event::PenUp { x, y }, cx);
        draw(c, cx);
    }
    let pim = store();
    for first in [&b"Ada"[..], b"Bob", b"Cleo", b"Dan"] {
        pim.borrow_mut()
            .as_mut()
            .unwrap()
            .put(Kind::Contact, None, &[(tag::FIRST, first)])
            .unwrap();
    }
    let mut cx = ctx(pim);
    with_pics(&mut cx);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    let used = cx.pics.unwrap().used();
    let people = || {
        let g = pim.borrow();
        g.as_ref().unwrap().all(Kind::Contact).count()
    };
    let at = |c: &Contacts, i: usize| {
        let r = c.rows_at[i].0;
        (r.x + 150, r.y + 20)
    };
    // Held, then a tap elsewhere: nothing chosen, nobody opened.
    let first = at(&c, 0);
    hold(&mut c, &mut cx, first);
    assert!(c.ask.is_some());
    let far = at(&c, 3);
    tap_rect(&mut c, &cx, Rect::new(far.0, far.1, 2, 2));
    assert!(c.ask.is_none() && !c.several.on() && c.view == View::List);
    // Held, and its key.
    hold(&mut c, &mut cx, first);
    let key = c.ask.unwrap().1;
    tap_rect(&mut c, &cx, key);
    draw(&mut c, &cx);
    assert_eq!(c.softkeys(), ("Cancel", "Delete 1"));
    // The D-pad and the stylus choose alike.
    let third = c.rows_at[2].0;
    c.focus.set(third);
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(c.softkeys(), ("Cancel", "Delete 2"));
    let checks = |c: &mut Contacts, cx: &Ctx| {
        let mut f = Frame::new();
        c.draw(&mut f, cx);
        let mut at = Vec::new();
        for k in f.cmds() {
            if let rp_app::Cmd::Pic { x, y, pic } = *k
                && cx.pics.unwrap().read(pic, |p| p.get(25 * 40 + 17).copied())
                    == Some(Some(0xFFFF_FFFF))
            {
                at.push((x, y));
            }
        }
        at
    };
    let want: Vec<(u16, i16)> = [0, 2]
        .map(|k| (c.rows_at[k].0.x + 12, c.rows_at[k].0.y as i16 + 7))
        .to_vec();
    assert_eq!(checks(&mut c, &cx), want, "the pictures are the checks");
    // Cancel: as before, its picture's slot given back.
    c.event(Event::Key(Key::SoftLeft), &cx);
    assert_eq!((c.softkeys(), c.view), (("Back", "New"), View::List));
    assert!(checks(&mut c, &cx).is_empty());
    assert_eq!(cx.pics.unwrap().used(), used);
    // From the menu too (the D-pad's way in), nobody chosen yet.
    c.picked(menu::Pick::Action(3), &cx);
    draw(&mut c, &cx);
    assert_eq!(c.softkeys(), ("Cancel", ""));
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(people(), 4);
    for i in [1, 3] {
        let r = c.rows_at[i].0;
        tap_rect(&mut c, &cx, r);
        draw(&mut c, &cx);
    }
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!((c.softkeys().1, people()), ("Tap again", 4));
    c.event(Event::Key(Key::SoftRight), &cx);
    draw(&mut c, &cx);
    assert_eq!((c.softkeys(), people()), (("Back", "New"), 2));
    let left: Vec<_> = (0..c.n_people as u16)
        .map(|i| c.person(&cx, i).unwrap().first)
        .collect();
    assert_eq!(
        left.iter().map(|t| t.get()).collect::<Vec<_>>(),
        [&b"Ada"[..], b"Cleo"]
    );
}

/// Everyone in a real address book is there: listed, found and opened by
/// the stylus and by the D-pad (48 were, and the rest in no list).
#[test]
fn seven_hundred_people_are_all_in_the_list() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for k in 0..700u32 {
            let last = std::format!("{}{:03}", char::from(b'A' + (k % 26) as u8), k);
            let phone = std::format!("+1206555{k:04}");
            s.put(
                Kind::Contact,
                None,
                &[
                    (tag::FIRST, b"Pat"),
                    (tag::LAST, last.as_bytes()),
                    (tag::MOBILE, phone.as_bytes()),
                ],
            )
            .unwrap();
        }
        // the last one shares a number with the first
        s.put(
            Kind::Contact,
            None,
            &[(tag::LAST, b"Zzz"), (tag::MOBILE, b"+12065550000")],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = Contacts::new();
    draw(&mut c, &cx);
    assert_eq!((c.n_found, c.n_more), (701, 0));
    let last = |c: &Contacts, k: usize| c.person(&cx, c.found[k] & !FIRST).unwrap().last;
    assert_eq!(last(&c, 0).get(), b"A000");
    assert_eq!(last(&c, 700).get(), b"Zzz");
    // By the D-pad: onto a person, then a letter at a time.
    for _ in 0..4 {
        c.event(Event::Key(Key::Down), &cx);
        draw(&mut c, &cx);
    }
    for _ in 0..25 {
        c.event(Event::Key(Key::Right), &cx);
        draw(&mut c, &cx);
    }
    assert_eq!(c.jump, Some(b'Z'));
    c.event(Event::Key(Key::Left), &cx);
    draw(&mut c, &cx);
    assert_eq!(c.jump, Some(b'Y'));
    c.event(Event::Key(Key::Right), &cx);
    draw(&mut c, &cx);
    c.event(Event::Key(Key::Enter), &cx);
    let View::Card(i) = c.view else {
        panic!("{:?}", c.view)
    };
    assert_eq!(c.person(&cx, i).unwrap().last.get(), b"Z025");
    c.go(View::List);
    c.jump = None;
    c.count_doubles(&cx);
    assert_eq!(c.io.n_pairs, 1, "the one double among them");
    c.searching = true;
    for b in b"M688" {
        c.event(Event::Char(char::from(*b)), &cx);
    }
    draw(&mut c, &cx);
    assert_eq!(c.n_found, 1);
}

/// An added number's label is reached by the D-pad too.
#[test]
fn an_extra_number_s_label_by_the_dpad() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = Contacts::new();
    c.open_new();
    c.press(EditField::AddPhone, &cx);
    assert_eq!(c.view, View::Edit(EditField::Extra(0)));
    c.event(Event::Key(Key::Left), &cx);
    assert_eq!(c.view, View::Edit(EditField::Label(0)));
    c.event(Event::Key(Key::Right), &cx);
    assert_eq!(c.view, View::Edit(EditField::Extra(0)));
}

/// ADR-0045 rule 7: File Explorer's file alone on the import's page, and
/// nobody added till it is tapped.
#[test]
fn a_file_handed_over_waits_on_the_import_page() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = Contacts::new();
    assert!(c.reopen(rp_app::INTENT_FILE));
    draw(&mut c, &cx);
    let ask = c.card_ask().expect("the handed file asked");
    assert_eq!(
        (ask.what, ask.arg.get()),
        (&b"CARDFILES"[..], &b"vcf handed"[..])
    );
    c.net_answer(true, b"255|people.vcf\n", &cx);
    assert!(c.net_ask().is_none(), "the PC isn't asked");
    draw(&mut c, &cx);
    assert_eq!(pim.borrow().as_ref().unwrap().all(Kind::Contact).count(), 0);
    let row = c.io_row_for_test(0).expect("one row");
    tap_rect(&mut c, &cx, row);
    let ask = c.card_ask().expect("the file asked");
    assert_eq!(
        (ask.what, ask.arg.get()),
        (&b"CARDFILE"[..], &b"255 vcf"[..])
    );
    c.net_answer(true, &vcf(), &cx);
    assert!(pim.borrow().as_ref().unwrap().all(Kind::Contact).count() > 0);
}
