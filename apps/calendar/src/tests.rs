//! Calendar driven as the stylus drives it, against a real store.

extern crate std;

use super::*;
use rp_app::{Argb, Fonts, Frame, Look, Now, Shapes};
use rp_draw::{Font, Image};
use rp_pim::store::Store;
use std::boxed::Box;
use std::vec;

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

fn draw(c: &mut Calendar, cx: &Ctx) {
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *c, &mut f, cx);
}

/// A motion's frames drawn to its landing (the shell's ticks), then the
/// still frame after: how many frames moved.
fn land(c: &mut Calendar, cx: &Ctx) -> u8 {
    let mut n = 0;
    draw(c, cx);
    while c.event(Event::Tick, cx) == Reply::Animate {
        n += 1;
        draw(c, cx);
        assert!(n < 20, "a motion that never lands");
    }
    draw(c, cx);
    n
}

#[test]
fn the_us_week_starts_on_sunday_and_others_on_monday() {
    // 7 January 2024 was a Sunday, 8 a Monday.
    assert_eq!(in_week(19_729, true), 0);
    assert_eq!(in_week(19_730, true), 1);
    assert_eq!(in_week(19_730, false), 0);
    assert_eq!(column_name(0, true), b"SUN");
    assert_eq!(column_name(0, false), b"MON");
}

#[test]
fn tasks_due_show_on_their_days_and_hidden_calendars_stay_out() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let one = 1u32.to_le_bytes();
        let hid = s
            .put(
                Kind::Calendar,
                None,
                &[(tag::NAME, b"Old work"), (tag::HIDDEN, &one)],
            )
            .unwrap();
        let shown = s
            .put(Kind::Calendar, None, &[(tag::NAME, b"Home")])
            .unwrap();
        let at = (date::start_of(19_723) + 600).to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Secret"),
                (tag::START, &at),
                (tag::CAL, &hid.to_le_bytes()),
            ],
        )
        .unwrap();
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Dentist"),
                (tag::START, &at),
                (tag::CAL, &shown.to_le_bytes()),
            ],
        )
        .unwrap();
        let due = 19_723u32.to_le_bytes();
        s.put(
            Kind::Task,
            None,
            &[(tag::TITLE, b"Pay rent"), (tag::DUE, &due)],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    let (list, n) = c.on(19_723);
    let titles: std::vec::Vec<&[u8]> = list[..n].iter().map(|a| a.title.get()).collect();
    assert!(titles.contains(&&b"Dentist"[..]));
    assert!(!titles.contains(&&b"Secret"[..]));
    assert!(
        list[..n]
            .iter()
            .any(|a| a.task && a.title.get() == b"Pay rent")
    );
}

#[test]
fn the_editor_changes_start_repeat_and_alert_then_deletes_on_the_second_tap() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let at = (date::start_of(19_723) + 15 * 60).to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[(tag::TITLE, b"Dentist"), (tag::START, &at)],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.show(View::Agenda);
    draw(&mut c, &cx);
    let (r, ..) = c.rows_at[0];
    c.event(
        Event::PenUp {
            x: r.x + 100,
            y: r.y + 20,
        },
        &cx,
    );
    assert!(matches!(c.view, View::Edit));
    // Start a quarter later (the right key), weekly, an hour's alert.
    c.event(
        Event::PenUp {
            x: W - 40,
            y: E_START + 20,
        },
        &cx,
    );
    c.event(
        Event::PenUp {
            x: MARGIN + WIDE * 2 / 5 + 10,
            y: E_REPEAT + 24,
        },
        &cx,
    );
    c.event(
        Event::PenUp {
            x: MARGIN + WIDE * 3 / 5 + 10,
            y: E_ALERT + 24,
        },
        &cx,
    );
    c.event(Event::Key(Key::SoftRight), &cx);
    assert!(matches!(c.view, View::Agenda));
    {
        let g = pim.borrow();
        let s = g.as_ref().unwrap();
        let r = s.all(Kind::Appointment).next().unwrap();
        assert_eq!(
            r.num(tag::START),
            Some(date::start_of(19_723) + 15 * 60 + 5)
        );
        let rule = rp_pim::repeat::Rule::unpack(r.num(tag::REPEAT).unwrap(), 19_723).unwrap();
        assert_eq!(rule.every, rp_pim::repeat::Every::Week);
        assert_eq!(r.num(tag::REMIND), Some(60));
    }
    // Delete asks in place: the first tap only asks.
    draw(&mut c, &cx);
    let (r, ..) = c.rows_at[0];
    c.event(
        Event::PenUp {
            x: r.x + 100,
            y: r.y + 20,
        },
        &cx,
    );
    // Make a task (tasks-rule0.md, the tie-in): one task in Tasks with
    // the appointment's title, due on its day, its time and place in the
    // note; a second tap makes no second one.
    for _ in 0..2 {
        c.event(
            Event::PenUp {
                x: 100,
                y: E_DELETE + 20,
            },
            &cx,
        );
    }
    assert!(c.edit.unwrap().task_made);
    {
        let g = pim.borrow();
        let s = g.as_ref().unwrap();
        let tasks: std::vec::Vec<_> = s.all(Kind::Task).collect();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].text(tag::TITLE), b"Dentist");
        // Weekly from Monday 1 January 2024: the next one from today is today.
        assert_eq!(tasks[0].num(tag::DUE), Some(19_723));
        assert_eq!(
            tasks[0].text(tag::NOTE),
            b"From Calendar: Mon Jan 1, 3:05 PM"
        );
    }
    c.event(
        Event::PenUp {
            x: 360,
            y: E_DELETE + 20,
        },
        &cx,
    );
    assert_eq!(
        pim.borrow()
            .as_ref()
            .unwrap()
            .all(Kind::Appointment)
            .count(),
        1
    );
    c.event(
        Event::PenUp {
            x: 360,
            y: E_DELETE + 20,
        },
        &cx,
    );
    assert_eq!(
        pim.borrow()
            .as_ref()
            .unwrap()
            .all(Kind::Appointment)
            .count(),
        0
    );
}

#[test]
fn every_tab_day_and_column_answers_the_stylus() {
    // 2026-11-14.
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    let tap = |c: &mut Calendar, h: Hit| {
        let r = c.hits.find(h).expect("drawn");
        c.event(
            Event::PenUp {
                x: r.x + r.w / 2,
                y: r.y + r.h / 2,
            },
            &cx,
        )
    };
    // (Between day, week and month the change is a zoom: its frames run
    // to the end before the next tap.)
    for (v, want) in [
        (View::Day, Reply::Redraw),
        (View::Week, Reply::Animate),
        (View::Month, Reply::Animate),
        (View::Agenda, Reply::Redraw),
    ] {
        assert_eq!(tap(&mut c, Hit::View(v)), want);
        assert_eq!(c.view, v);
        land(&mut c, &cx);
    }
    // A day in the week strip.
    tap(&mut c, Hit::Day(19_725));
    assert_eq!(c.day, 19_725);
    // A slim column in Week moves the lens to its day; the wide one
    // opens its day.
    c.view = View::Week;
    draw(&mut c, &cx);
    tap(&mut c, Hit::Day(19_724));
    assert_eq!((c.view, c.day), (View::Week, 19_724));
    draw(&mut c, &cx);
    let lens = c.hits.find(Hit::OpenDay(19_724)).expect("the lens");
    assert!(lens.w > 150, "{lens:?}");
    assert_eq!(tap(&mut c, Hit::OpenDay(19_724)), Reply::Animate);
    assert_eq!((c.view, c.day), (View::Day, 19_724));
    land(&mut c, &cx);
    // A day in Month.
    c.view = View::Month;
    draw(&mut c, &cx);
    tap(&mut c, Hit::Day(19_740));
    assert_eq!((c.view, c.day), (View::Month, 19_740));
    // Room for the busiest screen.
    assert!(c.hits.len() < 96);
}

#[test]
fn the_board_shows_what_is_next_and_everything_on_it_opens() {
    // Design language version 3: Calendar opens on the day's board.
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let st = g.as_mut().unwrap();
        // 3:00 PM on the day the context calls today.
        let at = (date::start_of(19_723) + 15 * 60).to_le_bytes();
        st.put(
            Kind::Appointment,
            None,
            &[(tag::TITLE, b"Dentist"), (tag::START, &at)],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    assert_eq!(c.view, View::Home);
    draw(&mut c, &cx);
    // The ribbon's block, the card and its key all open the appointment.
    let id = match c.hits.find(Hit::View(View::Day)) {
        Some(_) => c.on(19_723).0[0].id,
        None => panic!("the board's DAY VIEW key isn't drawn"),
    };
    let r = c
        .hits
        .find_by(|h| matches!(h, Hit::Appt(i, _) if i == id))
        .expect("the next appointment is a target");
    c.event(
        Event::PenUp {
            x: r.x + r.w / 2,
            y: r.y + r.h / 2,
        },
        &cx,
    );
    assert_eq!(c.view, View::Edit);
    // The D-pad: with nothing focused the centre opens what is next, and
    // left and right change the day.
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    assert_eq!(c.event(Event::Key(Key::Enter), &cx), Reply::Redraw);
    assert_eq!(c.view, View::Edit);
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    c.event(Event::Key(Key::Right), &cx);
    assert_eq!(c.day, 19_724);
    c.event(Event::Key(Key::Left), &cx);
    // Up goes to the views' tabs; there left and right choose the view.
    c.event(Event::Key(Key::Up), &cx);
    assert_eq!(
        c.focus.point(),
        kit::Focus::at(kit::foot_tab(TABS.len(), 0))
    );
    for want in [View::Agenda, View::Day, View::Week, View::Month] {
        c.event(Event::Key(Key::Right), &cx);
        draw(&mut c, &cx);
        assert_eq!(c.view, want);
    }
    assert_eq!(c.day, 19_723);
    // In Month the arrows walk the days: up from the tabs (past the
    // chosen day's list) to a day of the last week, up again a week
    // earlier, left the day before, each chosen as it is reached.
    for _ in 0..6 {
        c.event(Event::Key(Key::Up), &cx);
        draw(&mut c, &cx);
        if c.day != 19_723 {
            break;
        }
    }
    let last = c.day;
    assert_ne!(last, 19_723, "no day reached");
    c.event(Event::Key(Key::Up), &cx);
    draw(&mut c, &cx);
    assert_eq!(c.day, last - 7);
    c.event(Event::Key(Key::Left), &cx);
    draw(&mut c, &cx);
    assert_eq!(c.day, last - 8);
    // Every target of every view is within the arrows' reach of its tab
    // (the class: nothing a stylus can tap is out of the D-pad's).
    for (i, v) in TABS.into_iter().enumerate() {
        let mut c = opened(19_723);
        c.view = v;
        draw(&mut c, &cx);
        let all: std::vec::Vec<Rect> = c.targets().collect();
        let mut seen = std::vec![kit::foot_tab(TABS.len(), i)];
        let mut k0 = 0;
        while k0 < seen.len() {
            for k in [Key::Up, Key::Down, Key::Left, Key::Right] {
                let mut f = kit::Focus::default();
                f.set(seen[k0]);
                if f.step(k, all.iter().copied())
                    && let Some(r) = f.rect()
                    && !seen.contains(&r)
                {
                    seen.push(r);
                }
            }
            k0 += 1;
        }
        for r in &all {
            assert!(seen.contains(r), "{v:?}: no way to {r:?}");
        }
    }
    // The centre taps the focused appointment (Agenda's first, down from
    // whatever leads the screen).
    let mut c = opened(19_723);
    c.view = View::Agenda;
    draw(&mut c, &cx);
    for _ in 0..12 {
        c.event(Event::Key(Key::Down), &cx);
        draw(&mut c, &cx);
        let on = c.focus.point().and_then(|(x, y)| c.hits.at(x, y));
        if matches!(on, Some(Hit::Appt(..))) {
            break;
        }
    }
    assert_eq!(c.view, View::Agenda);
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(c.view, View::Edit);
    // A day of the week strip shows that day's board; New rises over it.
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    let r = c
        .hits
        .find(Hit::Day(19_725))
        .expect("the week's days are targets");
    c.event(
        Event::PenUp {
            x: r.x + 4,
            y: r.y + 4,
        },
        &cx,
    );
    assert_eq!((c.view, c.day), (View::Home, 19_725));
    draw(&mut c, &cx);
    assert!(c.hits.len() < 96);
}

#[test]
fn the_dpad_works_the_editor_the_calendars_and_the_quick_add_sheet() {
    // R203, the screens the views' walk left out.
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let st = g.as_mut().unwrap();
        // 3:00 PM on the day the context calls today, an hour long.
        let at = (date::start_of(19_723) + 15 * 60).to_le_bytes();
        st.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Dentist"),
                (tag::START, &at),
                (tag::MINUTES, &60u32.to_le_bytes()),
            ],
        )
        .unwrap();
        st.put(Kind::Calendar, None, &[(tag::NAME, b"Home")])
            .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    // The editor on what is next: down to the day, right a day later;
    // the start a step later; the repeat to the chip beside; up to the
    // title, the centre types in it.
    assert_eq!(c.event(Event::Key(Key::Enter), &cx), Reply::Redraw);
    assert_eq!(c.view, View::Edit);
    let was = c.edit.unwrap();
    for _ in 0..3 {
        c.event(Event::Key(Key::Down), &cx);
    }
    c.event(Event::Key(Key::Right), &cx);
    c.event(Event::Key(Key::Down), &cx);
    c.event(Event::Key(Key::Right), &cx);
    c.event(Event::Key(Key::Down), &cx);
    c.event(Event::Key(Key::Left), &cx);
    c.event(Event::Key(Key::Down), &cx);
    c.event(Event::Key(Key::Right), &cx);
    c.event(Event::Key(Key::Right), &cx);
    c.event(Event::Key(Key::Left), &cx);
    let now = c.edit.unwrap();
    assert_eq!(now.day, was.day + 1);
    assert_eq!(now.start, was.start + 5);
    assert!(now.len < was.len);
    assert_eq!(now.repeat, was.repeat + 1);
    for _ in 0..9 {
        c.event(Event::Key(Key::Up), &cx);
    }
    assert_eq!(c.edit.unwrap().row, Some(0));
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(c.edit.unwrap().typing, Some(EditText::Title));
    draw(&mut c, &cx);
    // Down to Delete: asked once (a move away takes it back), then gone.
    let id = now.id.expect("a kept appointment");
    for _ in 0..9 {
        c.event(Event::Key(Key::Down), &cx);
    }
    assert_eq!(c.edit.unwrap().row, Some(9));
    // Right is Delete, left Make a task, the centre More... between.
    c.event(Event::Key(Key::Right), &cx);
    assert!(c.edit.unwrap().confirm_delete);
    c.event(Event::Key(Key::Up), &cx);
    c.event(Event::Key(Key::Down), &cx);
    assert!(!c.edit.unwrap().confirm_delete);
    c.event(Event::Key(Key::Left), &cx);
    assert!(c.edit.unwrap().task_made && !c.edit.unwrap().confirm_delete);
    c.event(Event::Key(Key::Enter), &cx);
    assert!(c.edit.unwrap().more, "the centre opens More");
    c.event(Event::Key(Key::SoftLeft), &cx);
    assert!(
        !c.edit.unwrap().more && c.view == View::Edit,
        "Back to the first page"
    );
    for _ in 0..10 {
        c.event(Event::Key(Key::Down), &cx);
    }
    c.event(Event::Key(Key::Right), &cx);
    c.event(Event::Key(Key::Right), &cx);
    assert!(pim.borrow().as_ref().unwrap().get(id).is_none());
    // The calendars' list: its rows and the key that asks the PC are in
    // reach; the centre hides a calendar as a tap does.
    let mut c = opened(19_723);
    c.view = View::Calendars;
    draw(&mut c, &cx);
    assert!(c.n_cal_rows > 0);
    let hidden = |c: &Calendar| c.cals[..c.n_cals].iter().filter(|k| k.hidden).count();
    c.event(Event::Key(Key::Down), &cx);
    assert_eq!(c.focus.rect(), Some(c.cal_rows[0].0));
    let before = hidden(&c);
    c.event(Event::Key(Key::Enter), &cx);
    draw(&mut c, &cx);
    assert_eq!(hidden(&c), before + 1);
    for _ in 0..8 {
        c.event(Event::Key(Key::Down), &cx);
    }
    assert_eq!(c.focus.rect(), Some(GET_KEY));
    let day = c.day;
    c.event(Event::Key(Key::Left), &cx);
    assert_eq!(c.day, day, "no days to step in the calendars' list");
    // The quick-add sheet: down to its way into the full editor.
    let mut c = opened(19_723);
    c.view = View::New;
    draw(&mut c, &cx);
    c.event(Event::Key(Key::Down), &cx);
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(c.view, View::Edit);
}

#[test]
fn the_calendar_button_steps_through_the_views() {
    let cx = ctx(store());
    let mut c = opened(19_723);
    for (want, reply) in [
        (View::Agenda, Reply::Redraw),
        (View::Day, Reply::Redraw),
        (View::Week, Reply::Animate),
        (View::Month, Reply::Animate),
        (View::Year, Reply::Redraw),
        (View::Home, Reply::Redraw),
    ] {
        assert_eq!(c.event(Event::Key(Key::App), &cx), reply);
        assert_eq!(c.view, want);
        land(&mut c, &cx);
    }
    // From a screen that is no view: the first.
    c.view = View::Calendars;
    c.event(Event::Key(Key::App), &cx);
    assert_eq!(c.view, View::Home);
}

#[test]
fn search_finds_appointments_of_any_day_by_title_or_place() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let st = g.as_mut().unwrap();
        // Far from the days the views hold: a year back, a year on.
        for (title, place, day) in [
            (&b"Dentist"[..], &b"Dr. Lee, 410 Pine St"[..], 19_723 - 365),
            (b"Lunch with Sam", b"Cafe Vita", 19_723),
            (b"Book club", b"Pine Street Library", 19_723 + 365),
            (b"Stand-up", b"Zoom", 19_724),
        ] {
            let at = (date::start_of(day) + 9 * 60).to_le_bytes();
            st.put(
                Kind::Appointment,
                None,
                &[(tag::TITLE, title), (tag::PLACE, place), (tag::START, &at)],
            )
            .unwrap();
        }
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.view = View::Agenda;
    draw(&mut c, &cx);
    // Agenda's search field opens the search, the keyboard up; the D-pad
    // reaches it as it does every target.
    let field = c
        .hits
        .rects()
        .find(|r| c.hits.at(r.x + 5, r.y + 5) == Some(Hit::Find))
        .expect("a search field");
    c.event(
        Event::PenDown {
            x: field.x + 5,
            y: field.y + 5,
        },
        &cx,
    );
    c.event(
        Event::PenUp {
            x: field.x + 5,
            y: field.y + 5,
        },
        &cx,
    );
    assert_eq!(c.view, View::Find);
    assert_eq!(c.keyboard(), Some(Field::Line));
    for &ch in b"pine" {
        c.event(Event::Char(char::from(ch)), &cx);
    }
    draw(&mut c, &cx);
    // A year back and a year on, the sooner first; by the place.
    assert_eq!(c.n_find, 2);
    let title = |id: u32| {
        let g = pim.borrow();
        g.as_ref()
            .unwrap()
            .get(id)
            .unwrap()
            .text(tag::TITLE)
            .to_vec()
    };
    assert_eq!(title(c.find_rows[0].1), b"Dentist");
    assert_eq!(title(c.find_rows[1].1), b"Book club");
    // The D-pad: down to the field, then the rows; the centre opens one.
    c.event(Event::Done, &cx);
    assert_eq!(c.keyboard(), None);
    c.event(Event::Key(Key::Down), &cx);
    c.event(Event::Key(Key::Down), &cx);
    c.event(Event::Key(Key::Down), &cx);
    assert_eq!(c.focus.rect(), Some(c.find_rows[1].0));
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(c.view, View::Edit);
    assert_eq!(c.edit.unwrap().id, Some(c.find_rows[1].1));
    // Nothing typed, or nothing found: no rows.
    let mut c = opened(19_723);
    c.view = View::Find;
    draw(&mut c, &cx);
    assert_eq!(c.n_find, 0);
    for &ch in b"zzz" {
        c.event(Event::Char(char::from(ch)), &cx);
    }
    draw(&mut c, &cx);
    assert_eq!((c.n_find, c.find_total), (0, 0));
    c.event(Event::Key(Key::SoftLeft), &cx);
    assert_eq!(c.view, View::Agenda);
}

#[test]
fn a_start_and_an_alert_are_set_to_the_minute() {
    // The user on the X51v, 2026-11-15. A touch on the start's time
    // brings the pad; the sixth alert chip brings it for a lead of
    // any length.
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let at = (date::start_of(19_723) + 15 * 60).to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[(tag::TITLE, b"Dentist"), (tag::START, &at)],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.show(View::Agenda);
    draw(&mut c, &cx);
    let (r, ..) = c.rows_at[0];
    c.event(
        Event::PenUp {
            x: r.x + 100,
            y: r.y + 20,
        },
        &cx,
    );
    assert!(matches!(c.view, View::Edit));
    draw(&mut c, &cx);
    c.event(
        Event::PenUp {
            x: W / 2 + 40,
            y: E_START + 20,
        },
        &cx,
    );
    assert!(c.pad.is_some(), "the start's pad");
    assert_eq!(c.softkeys(), ("Back", "Done"));
    for ch in *b"307" {
        c.event(Event::Char(char::from(ch)), &cx);
    }
    c.event(Event::Key(Key::SoftRight), &cx);
    assert!(c.pad.is_none());
    let e = c.edit.unwrap();
    assert_eq!(e.start % 60, 7, "to the minute");
    assert_eq!(e.start % 720, 3 * 60 + 7);
    // The alert: 7 minutes before, by the sixth chip.
    draw(&mut c, &cx);
    c.event(
        Event::PenUp {
            x: W - MARGIN - 20,
            y: E_ALERT + 24,
        },
        &cx,
    );
    assert!(c.pad.is_some(), "the alert's pad");
    c.event(Event::Char('7'), &cx);
    c.event(Event::Key(Key::SoftRight), &cx);
    let e = c.edit.unwrap();
    assert_eq!((e.alerts, e.alert_other), (1 << 5, 7));
    draw(&mut c, &cx);
    // A lead that is a quick one lights its own chip.
    c.event(
        Event::PenUp {
            x: W - MARGIN - 20,
            y: E_ALERT + 24,
        },
        &cx,
    );
    c.event(Event::Char('1'), &cx);
    c.event(Event::Char('5'), &cx);
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(c.edit.unwrap().alerts, 1 << 2);
    c.event(
        Event::PenUp {
            x: W - MARGIN - 20,
            y: E_ALERT + 24,
        },
        &cx,
    );
    c.event(Event::Char('7'), &cx);
    c.event(Event::Key(Key::SoftRight), &cx);
    // Kept, and read back as it was set.
    c.event(Event::Key(Key::SoftRight), &cx);
    {
        let g = pim.borrow();
        let s = g.as_ref().unwrap();
        let r = s.all(Kind::Appointment).next().unwrap();
        // Both alerts kept (several per appointment), latest first.
        let leads: std::vec::Vec<u32> = rp_pim::remind::leads(&r).collect();
        assert_eq!(leads, [15, 7]);
        assert_eq!(r.num(tag::START).unwrap() % 60, 7);
    }
    draw(&mut c, &cx);
    let (r, ..) = c.rows_at[0];
    c.event(
        Event::PenUp {
            x: r.x + 100,
            y: r.y + 20,
        },
        &cx,
    );
    let e = c.edit.unwrap();
    assert_eq!((e.alerts, e.alert_other), (1 << 2 | 1 << 5, 7));
}

#[test]
fn several_alerts_are_chips_turned_on_and_off_and_kept() {
    // calendar-rule0.md: "Reminders as a banner over any screen, several
    // per appointment". The alert row's chips turn on and off (NONE takes
    // all off); the D-pad walks the chips and the centre presses one; an
    // imported appointment's leads the chips can't show are kept when
    // its alerts aren't touched.
    let pim = store();
    let leads_of = |pim: &core::cell::RefCell<Option<Store<'static>>>| {
        let g = pim.borrow();
        let r = g.as_ref().unwrap().all(Kind::Appointment).next().unwrap();
        rp_pim::remind::leads(&r).collect::<std::vec::Vec<u32>>()
    };
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let at = (date::start_of(19_723) + 15 * 60).to_le_bytes();
        let mut b = [0u8; 4 * rp_pim::remind::LEADS_MAX];
        let n = rp_pim::remind::pack(&[7, 2880], &mut b);
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Dentist"),
                (tag::START, &at),
                (tag::REMIND, &b[..n]),
            ],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.show(View::Agenda);
    draw(&mut c, &cx);
    let open = |c: &mut Calendar| {
        let (r, ..) = c.rows_at[0];
        c.event(
            Event::PenUp {
                x: r.x + 100,
                y: r.y + 20,
            },
            &cx,
        );
        draw(c, &cx);
    };
    // Untouched: both own leads kept (the chips show one).
    open(&mut c);
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(leads_of(pim), [2880, 7]);
    draw(&mut c, &cx);
    open(&mut c);
    let row = Rect::new(MARGIN, E_ALERT + 14, WIDE, 30);
    let tap = |c: &mut Calendar, k: usize| {
        let r = kit::chip(row, 6, k);
        c.event(
            Event::PenUp {
                x: r.x + r.w / 2,
                y: r.y + 10,
            },
            &cx,
        );
        draw(c, &cx);
    };
    // NONE, then AT START, 1 HOUR and 1 DAY on, 1 HOUR off again.
    tap(&mut c, 0);
    assert_eq!(c.edit.unwrap().alerts, 0);
    for k in [1, 3, 4, 3] {
        tap(&mut c, k);
    }
    assert_eq!(c.edit.unwrap().alerts, 1 << 1 | 1 << 4);
    // The D-pad: down to the alert row, right to 15 MIN, the centre.
    for _ in 0..8 {
        c.event(Event::Key(Key::Down), &cx);
        if c.edit.unwrap().row == Some(7) {
            break;
        }
    }
    assert_eq!(c.edit.unwrap().row, Some(7));
    c.event(Event::Key(Key::Left), &cx);
    c.event(Event::Key(Key::Left), &cx);
    c.event(Event::Key(Key::Left), &cx);
    c.event(Event::Key(Key::Left), &cx);
    c.event(Event::Key(Key::Right), &cx);
    c.event(Event::Key(Key::Right), &cx);
    assert_eq!(c.edit.unwrap().alert_at, 2);
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(c.edit.unwrap().alerts, 1 << 1 | 1 << 2 | 1 << 4);
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(leads_of(pim), [1440, 15, 0]);
}

const FILE: &[u8] = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nDTSTART;TZID=America/New_York:20240101T150000\r\nDTEND;TZID=America/New_York:20240101T160000\r\nSUMMARY:Call New York\r\nDESCRIPTION:Bring the numbers\r\nBEGIN:VALARM\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20240102\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

fn tap(c: &mut Calendar, cx: &Ctx, r: Rect) -> Reply {
    c.event(
        Event::PenUp {
            x: r.x + r.w / 2,
            y: r.y + r.h / 2,
        },
        cx,
    )
}

/// The device in Los Angeles (its zone chosen).
fn in_los_angeles(c: &mut Calendar, cx: &Ctx) {
    c.keep_zone_for_test(cx, rp_pim::zone::find(b"America/Los_Angeles"));
    draw(c, cx);
}

#[test]
fn a_card_file_is_imported_once_into_its_own_calendar_and_shown_in_the_device_zone() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    in_los_angeles(&mut c, &cx);
    c.view = View::Calendars;
    draw(&mut c, &cx);
    tap(&mut c, &cx, files::IMPORT_KEY);
    assert_eq!(c.view, View::Files);
    // The card and the PC are both asked for their files.
    let ask = c.card_ask().expect("the card asked");
    assert_eq!((ask.what, ask.arg.get()), (&b"CARDFILES"[..], &b"ics"[..]));
    c.net_answer(true, b"0|WORK.ICS\n1|old.ics\n", &cx);
    let ask = c.net_ask().expect("the PC asked");
    assert_eq!((ask.what, ask.arg.get()), (&b"FILES"[..], &b"ics"[..]));
    c.net_answer(false, b"", &cx);
    draw(&mut c, &cx);
    // The card's first file chosen and read.
    let row = c.io_row(0).expect("a row");
    tap(&mut c, &cx, row);
    let ask = c.card_ask().expect("the file asked");
    assert_eq!((ask.what, ask.arg.get()), (&b"CARDFILE"[..], &b"0 ics"[..]));
    c.net_answer(true, FILE, &cx);
    assert_eq!(c.view, View::Calendars);
    assert_eq!(c.status_text.get(), b"Imported 2 appointments");
    {
        let g = pim.borrow();
        let s = g.as_ref().unwrap();
        let cal = s
            .all(Kind::Calendar)
            .find(|r| r.text(tag::NAME) == b"WORK")
            .expect("its own calendar");
        let ny = s
            .all(Kind::Appointment)
            .find(|r| r.text(tag::TITLE) == b"Call New York")
            .unwrap();
        assert_eq!(ny.num(tag::CAL), Some(cal.id));
        assert_eq!(ny.text(tag::ZONE), b"America/New_York");
        assert_eq!(ny.text(tag::NOTE), b"Bring the numbers");
        assert_eq!(ny.num(tag::REMIND), Some(10));
        // Kept as 3 PM New York time.
        assert_eq!(ny.num(tag::START), Some(date::start_of(19_723) + 15 * 60));
    }
    // Shown at noon in Los Angeles.
    c.view = View::Agenda;
    draw(&mut c, &cx);
    let (list, n) = c.on(19_723);
    let a = list[..n]
        .iter()
        .find(|a| a.title.get() == b"Call New York")
        .unwrap();
    assert_eq!(a.start, 12 * 60);
    // The same file again: nothing doubled, and no empty calendar left.
    c.view = View::Calendars;
    draw(&mut c, &cx);
    tap(&mut c, &cx, files::IMPORT_KEY);
    let _ = c.card_ask();
    c.net_answer(true, b"0|WORK.ICS\n", &cx);
    let _ = c.net_ask();
    c.net_answer(false, b"", &cx);
    draw(&mut c, &cx);
    let row = c.io_row(0).unwrap();
    tap(&mut c, &cx, row);
    let _ = c.card_ask();
    c.net_answer(true, FILE, &cx);
    assert_eq!(c.status_text.get(), b"Imported 0 (2 already here)");
    let g = pim.borrow();
    let s = g.as_ref().unwrap();
    assert_eq!(s.all(Kind::Appointment).count(), 2);
    assert_eq!(
        s.all(Kind::Calendar)
            .filter(|r| r.text(tag::NAME) == b"WORK")
            .count(),
        1
    );
}

#[test]
fn the_calendar_is_exported_a_piece_at_a_time_and_reads_back_whole() {
    let pim = store();
    let cx = ctx(pim);
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for k in 0..40u32 {
            let at = (date::start_of(19_723 + k as i32) + 540).to_le_bytes();
            let title = std::format!("Meeting number {k}, with a title long enough to fold");
            s.put(
                Kind::Appointment,
                None,
                &[
                    (tag::TITLE, title.as_bytes()),
                    (tag::START, &at),
                    (tag::MINUTES, &45u32.to_le_bytes()),
                    (
                        tag::ZONE,
                        if k % 2 == 0 {
                            &b"Europe/London"[..]
                        } else {
                            b""
                        },
                    ),
                ],
            )
            .unwrap();
        }
    }
    let mut c = opened(19_723);
    in_los_angeles(&mut c, &cx);
    c.view = View::Calendars;
    draw(&mut c, &cx);
    tap(&mut c, &cx, files::EXPORT_KEY);
    draw(&mut c, &cx);
    tap(&mut c, &cx, files::TO_CARD_FOR_TEST);
    let ask = c.card_ask().expect("the card asked to keep it");
    assert_eq!(ask.what, b"CARDPUT");
    let arg = ask.arg.get();
    let sp = arg.iter().position(|&b| b == b' ').unwrap();
    let len: usize = std::str::from_utf8(&arg[..sp]).unwrap().parse().unwrap();
    assert_eq!(&arg[sp + 1..], b"Calendar 2024-01-01.ics");
    // In pieces of 700 bytes, as the device asks.
    let mut file = std::vec::Vec::new();
    let mut piece = [0u8; 700];
    loop {
        let n = c.net_body(file.len(), &mut piece, &cx);
        if n == 0 {
            break;
        }
        file.extend_from_slice(&piece[..n]);
    }
    assert_eq!(file.len(), len);
    // Asked whole (the card's way): the same bytes.
    let mut whole = vec![0u8; len];
    let mut at = 0;
    while at < len {
        let n = c.net_body(at, &mut whole[at..], &cx);
        assert!(n > 0);
        at += n;
    }
    assert_eq!(file, whole, "pieces and one read agree");
    let mut back = std::vec::Vec::new();
    rp_pim::ics::ics_each(&file, |e| {
        back.push(*e);
        true
    });
    assert_eq!(back.len(), 40);
    assert_eq!(back[0].zone.get(), b"Europe/London");
    // A floating time is written in the device's zone.
    assert_eq!(back[1].zone.get(), b"America/Los_Angeles");
    assert_eq!(back[1].minutes, 45);
    assert!(
        std::str::from_utf8(&file)
            .unwrap()
            .contains("BEGIN:VTIMEZONE\r\nTZID:Europe/London")
    );
    c.net_answer(true, b"", &cx);
    assert_eq!(c.status_text.get(), b"Saved in the card's RetroPane folder");
}

#[test]
fn the_time_zone_is_guessed_from_the_pc_chosen_from_the_list_and_moves_times() {
    let pim = store();
    let mut cx = ctx(pim);
    // The PC says UTC-5 in January: New York.
    cx.utc_offset = -300;
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let at = (date::start_of(19_723) + 9 * 60).to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Tokyo stand-up"),
                (tag::START, &at),
                (tag::ZONE, b"Asia/Tokyo"),
            ],
        )
        .unwrap();
    }
    let mut c = opened(19_723);
    c.day = 19_722;
    draw(&mut c, &cx);
    let mut name = [0u8; 40];
    let n = c.io.device.unwrap().name(&mut name);
    assert_eq!(&name[..n], b"America/New_York");
    assert!(c.io.guessed);
    // 9 AM in Tokyo is 7 PM the day before in New York.
    let (list, k) = c.on(19_722);
    assert!(
        list[..k]
            .iter()
            .any(|a| a.title.get() == b"Tokyo stand-up" && a.start == 19 * 60)
    );
    // Chosen from the list by typing.
    c.view = View::Calendars;
    draw(&mut c, &cx);
    tap(&mut c, &cx, files::ZONE_ROW);
    assert_eq!(c.view, View::Zones);
    draw(&mut c, &cx);
    c.event(
        Event::PenUp {
            x: 100,
            y: 36 + kit::TITLE_BAND + 20,
        },
        &cx,
    );
    assert_eq!(c.keyboard(), Some(Field::Line));
    for ch in b"tokyo" {
        c.event(Event::Char(char::from(*ch)), &cx);
    }
    draw(&mut c, &cx);
    let row = c.zone_row(1).expect("Tokyo listed");
    tap(&mut c, &cx, row);
    assert_eq!(c.view, View::Calendars);
    c.day = 19_723;
    draw(&mut c, &cx);
    assert!(!c.io.guessed);
    let (list, k) = c.on(19_723);
    assert!(
        list[..k]
            .iter()
            .any(|a| a.title.get() == b"Tokyo stand-up" && a.start == 9 * 60)
    );
    // A new appointment is kept in the device's zone.
    c.open_edit(&cx, None);
    assert_eq!(c.edit.unwrap().zone.get(), b"Asia/Tokyo");
}

#[test]
fn made_in_its_slot_it_is_the_same_app() {
    let pim = store();
    let cx = ctx(pim);
    let mut slot = Box::new(core::mem::MaybeUninit::<Calendar>::uninit());
    let c = opened_in(&mut slot, 19_723);
    draw(c, &cx);
    assert_eq!(c.day, 19_723);
    assert_eq!(c.view, View::Home);
}

/// A repeating task shows on each of its days to come in the agenda; an
/// after-done one on its due day only.
#[test]
fn repeating_tasks_show_on_each_of_their_days() {
    use rp_pim::repeat::{Every, Rule};
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let rule = |after| {
            Rule {
                every: Every::Day,
                n: 2,
                days: 0,
                until: None,
                after,
            }
            .pack(19_723)
            .to_le_bytes()
        };
        let due = 19_723u32.to_le_bytes();
        let (fixed, after) = (rule(false), rule(true));
        s.put(
            Kind::Task,
            None,
            &[
                (tag::TITLE, b"Run"),
                (tag::DUE, &due),
                (tag::REPEAT, &fixed),
            ],
        )
        .unwrap();
        s.put(
            Kind::Task,
            None,
            &[
                (tag::TITLE, b"Water"),
                (tag::DUE, &due),
                (tag::REPEAT, &after),
            ],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    let titles = |c: &Calendar, day| {
        let (list, n) = c.on(day);
        list[..n]
            .iter()
            .filter(|a| a.task)
            .map(|a| a.title.get().to_vec())
            .collect::<std::vec::Vec<_>>()
    };
    assert_eq!(titles(&c, 19_723), [b"Run".to_vec(), b"Water".to_vec()]);
    assert!(titles(&c, 19_724).is_empty());
    assert_eq!(titles(&c, 19_725), [b"Run".to_vec()]);
    assert_eq!(titles(&c, 19_727), [b"Run".to_vec()]);
}

/// R525: a day a repeating appointment leaves out (its file's EXDATE)
/// shows no occurrence; the days either side do.
#[test]
fn a_repeat_shows_on_none_of_the_days_it_leaves_out() {
    use rp_pim::repeat::{Every, Rule};
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let rule = Rule {
            every: Every::Day,
            n: 1,
            days: 0,
            until: None,
            after: false,
        }
        .pack(19_723)
        .to_le_bytes();
        let start = (rp_pim::date::start_of(19_723) + 9 * 60).to_le_bytes();
        let mut wm = rp_pim::left_out::LeftOut::new();
        assert!(wm.leave_out(19_724) && wm.leave_out(19_726));
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Standup"),
                (tag::START, &start),
                (tag::MINUTES, &30u32.to_le_bytes()),
                (tag::REPEAT, &rule),
                (tag::LEFT_OUT, wm.bytes()),
            ],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    let shown = |c: &Calendar, day| {
        let (list, n) = c.on(day);
        list[..n].iter().filter(|a| !a.task).count()
    };
    assert_eq!(
        [19_723, 19_724, 19_725, 19_726, 19_727].map(|d| shown(&c, d)),
        [1, 0, 1, 0, 1]
    );
}

/// The Birthdays calendar (calendar-rule0.md, contacts-rule0.md): made the
/// first time a contact has a birthday, after this device's own calendar;
/// the contacts' days on it, gone when hidden or when the contact goes;
/// its rows open no editor, and no appointment can be put in it.
#[test]
fn contacts_birthdays_make_the_birthdays_calendar() {
    use rp_pim::contact::Day;
    let pim = store();
    let born = Day {
        year: Some(1983),
        month: 1,
        day: 3,
    }
    .field()
    .unwrap();
    let sam = pim
        .borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, b"Sam"),
                (tag::LAST, b"Lee"),
                (tag::BIRTHDAY, &born),
            ],
        )
        .unwrap();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.show(View::Agenda);
    draw(&mut c, &cx);
    {
        let g = pim.borrow();
        let s = g.as_ref().unwrap();
        let cals: std::vec::Vec<_> = s
            .all(Kind::Calendar)
            .map(|r| r.text(tag::NAME).to_vec())
            .collect();
        assert_eq!(cals, [b"Calendar".to_vec(), b"Birthdays".to_vec()]);
        assert!(rp_pim::birthdays::calendar(s).is_some());
    }
    draw(&mut c, &cx);
    // Wednesday 3 January 2024.
    let (list, n) = c.on(19_725);
    let b = list[..n]
        .iter()
        .find(|a| a.id == sam)
        .expect("the birthday");
    assert_eq!(b.title.get(), b"Sam Lee's 41st birthday");
    assert_eq!(b.len, 0);
    assert_eq!(c.cals[usize::from(b.cal)].name.get(), b"Birthdays");
    // Its row opens no editor.
    c.open_edit(&cx, Some(sam));
    assert!(c.edit.is_none());
    assert_ne!(c.view, View::Edit);
    // The editor's calendars leave it out.
    let (ix, k) = c.chip_cals();
    assert_eq!(k, 1);
    assert_eq!(c.cals[ix[0]].name.get(), b"Calendar");
    // Hidden, its days go; shown again, back.
    let bid = c.cals[usize::from(b.cal)].id;
    c.toggle_hidden(&cx, bid);
    draw(&mut c, &cx);
    assert!(!c.on(19_725).0[..c.on(19_725).1].iter().any(|a| a.id == sam));
    c.toggle_hidden(&cx, bid);
    draw(&mut c, &cx);
    assert!(c.on(19_725).0[..c.on(19_725).1].iter().any(|a| a.id == sam));
    // The contact gone: its birthday too, no record left behind.
    pim.borrow_mut().as_mut().unwrap().remove(sam).unwrap();
    draw(&mut c, &cx);
    assert!(!c.on(19_725).0[..c.on(19_725).1].iter().any(|a| a.id == sam));
    assert_eq!(
        pim.borrow()
            .as_ref()
            .unwrap()
            .all(Kind::Appointment)
            .count(),
        0
    );
}

/// R375: the editor's chips say only "WEEKLY" or "MONTHLY"; a rule they
/// say in part (an iCal import, every 2 weeks on Mon and Wed to an end
/// day) is kept whole through an edit, and through a chip tapped away and
/// back; another chip chosen and kept is the plain rule it names.
#[test]
fn an_edit_keeps_a_repeat_the_chips_show_only_in_part() {
    use rp_pim::repeat::{Every, Rule};
    let pim = store();
    // Monday 1 January 2024.
    let day = 19_723;
    let rule = Rule {
        every: Every::Week,
        n: 2,
        days: 1 | 1 << 2,
        until: Some(day + 60),
        after: false,
    };
    let id = {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let at = (date::start_of(day) + 15 * 60).to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Standup"),
                (tag::START, &at),
                (tag::REPEAT, &rule.pack(day).to_le_bytes()),
            ],
        )
        .unwrap()
    };
    let cx = ctx(pim);
    let kept = |want: Rule| {
        let g = pim.borrow();
        let r = g.as_ref().unwrap().get(id).unwrap();
        let got = Rule::unpack(r.num(tag::REPEAT).unwrap(), day).unwrap();
        assert_eq!(got, want);
    };
    let tap = |c: &mut Calendar, chip: u16, y: u16| {
        c.event(
            Event::PenUp {
                x: MARGIN + WIDE * chip / 5 + 10,
                y: y + 24,
            },
            &cx,
        );
    };
    let mut c = opened(day);
    // A change elsewhere (a quarter later), saved: the rule is the same.
    c.open_edit(&cx, Some(id));
    assert_eq!(c.edit.unwrap().repeat, 2);
    draw(&mut c, &cx);
    c.event(
        Event::PenUp {
            x: W - 40,
            y: E_START + 20,
        },
        &cx,
    );
    c.event(Event::Key(Key::SoftRight), &cx);
    kept(rule);
    // DAILY and back to WEEKLY: still its own.
    c.open_edit(&cx, Some(id));
    tap(&mut c, 1, E_REPEAT);
    tap(&mut c, 2, E_REPEAT);
    c.event(Event::Key(Key::SoftRight), &cx);
    kept(rule);
    // DAILY kept: plain daily.
    c.open_edit(&cx, Some(id));
    tap(&mut c, 1, E_REPEAT);
    c.event(Event::Key(Key::SoftRight), &cx);
    kept(Rule {
        every: Every::Day,
        n: 1,
        days: 0,
        until: None,
        after: false,
    });
    // The 2nd Tuesday of the month shows as MONTHLY and stays the 2nd
    // Tuesday (it became the 9th of each month before).
    let tue = day + 8;
    let nth = Rule {
        every: Every::MonthWeekday,
        n: 1,
        days: 0,
        until: None,
        after: false,
    };
    let id = {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let at = date::start_of(tue).to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Club"),
                (tag::START, &at),
                (tag::REPEAT, &nth.pack(tue).to_le_bytes()),
            ],
        )
        .unwrap()
    };
    c.open_edit(&cx, Some(id));
    assert_eq!(c.edit.unwrap().repeat, 3);
    c.event(Event::Key(Key::SoftRight), &cx);
    let g = pim.borrow();
    let r = g.as_ref().unwrap().get(id).unwrap();
    assert_eq!(Rule::unpack(r.num(tag::REPEAT).unwrap(), tue), Some(nth));
}

#[test]
fn a_zoom_grows_out_of_the_very_cell_drawn() {
    // The cell each zoom starts from is where the view drew that day (one
    // geometry: a moved grid would zoom out of the wrong place).
    let cx = ctx(store());
    let mut c = opened(19_723);
    for day in [19_723, 19_740, 19_752, 19_754] {
        c.day = day;
        c.view = View::Month;
        draw(&mut c, &cx);
        let cell = c.hits.find(Hit::Day(day)).expect("the day drawn");
        assert_eq!(c.zoom_cell(View::Month, View::Day, true), cell, "{day}");
        c.view = View::Week;
        draw(&mut c, &cx);
        let lens = c.hits.find(Hit::OpenDay(day)).expect("the lens");
        assert_eq!(c.zoom_cell(View::Day, View::Week, true), lens, "{day}");
    }
}

#[test]
fn zooms_run_their_frames_and_land_on_the_view() {
    // The pick D (2026-11-23): frame 0 captures the arriving view into the
    // renderer's layer B; frames 1-6 show it scaled into a card growing
    // out of the chosen day's cell, the last the whole page; every frame
    // also holds the arriving view whole (a renderer without layers makes
    // the change at once) and the arriving view's targets.
    let cx = ctx(store());
    let mut c = opened(19_723);
    c.view = View::Month;
    draw(&mut c, &cx);
    let cell = c.hits.find(Hit::Day(19_723)).unwrap();
    let tap = Event::PenUp {
        x: cell.x + 5,
        y: cell.y + 5,
    };
    assert_eq!(c.event(tap, &cx), Reply::Animate);
    assert_eq!(c.view, View::Day);
    let op = |c: &mut Calendar| {
        let mut f = Box::new(Frame::new());
        f.clip(Some(rp_app::CONTENT));
        rp_app::guard::draw_through(&mut *c, &mut f, &cx);
        assert!(!f.overflowed(), "a zoom frame fits the frame");
        assert_eq!(f.clip_now(), rp_app::CONTENT, "the window's clip kept");
        assert!(
            c.hits.find(Hit::View(View::Month)).is_some(),
            "the day's targets"
        );
        f.cmds().find_map(|m| match m {
            rp_app::Cmd::Layers { op } => Some(*op),
            _ => None,
        })
    };
    assert_eq!(
        op(&mut c),
        Some(rp_app::LayerOp::Capture { part: 0, of: 2 })
    );
    assert_eq!(c.event(Event::Tick, &cx), Reply::Animate);
    assert_eq!(
        op(&mut c),
        Some(rp_app::LayerOp::Capture { part: 1, of: 2 })
    );
    let mut last = cell;
    for k in 1..=motion::FRAMES {
        assert_eq!(c.event(Event::Tick, &cx), Reply::Animate, "frame {k}");
        let Some(rp_app::LayerOp::Show {
            card,
            from,
            arriving_in_card,
            ..
        }) = op(&mut c)
        else {
            panic!("frame {k} shows the layers");
        };
        assert!(arriving_in_card && from == rp_app::CONTENT);
        assert!(card.intersect(&last) == last, "frame {k} shrank");
        last = card;
    }
    assert_eq!(last, rp_app::CONTENT, "the last frame is the whole page");
    // One frame more lands the captured view as the screen's.
    assert_eq!(c.event(Event::Tick, &cx), Reply::Animate);
    assert_eq!(op(&mut c), Some(rp_app::LayerOp::Land));
    assert_eq!(c.event(Event::Tick, &cx), Reply::Redraw);
    assert_eq!(c.motion, None);
    assert_eq!(op(&mut c), None, "an ordinary frame after");
    // And out again: Month's tab shrinks the day back into its cell (A, the
    // day as left, in the card over B, the month).
    let r = c.hits.find(Hit::View(View::Month)).unwrap();
    let up = Event::PenUp {
        x: r.x + 4,
        y: r.y + 4,
    };
    assert_eq!(c.event(up, &cx), Reply::Animate);
    assert_eq!(
        op(&mut c),
        Some(rp_app::LayerOp::Capture { part: 0, of: 2 })
    );
    for _ in 0..motion::FRAMES {
        c.event(Event::Tick, &cx);
    }
    c.event(Event::Tick, &cx);
    let Some(rp_app::LayerOp::Show {
        card,
        arriving_in_card,
        ..
    }) = op(&mut c)
    else {
        panic!("the last frame shows the layers");
    };
    assert!(!arriving_in_card);
    assert_eq!(
        card,
        c.zoom_cell(View::Day, View::Month, true),
        "into its cell"
    );
    c.event(Event::Tick, &cx);
    assert_eq!(op(&mut c), Some(rp_app::LayerOp::Land));
    assert_eq!(c.event(Event::Tick, &cx), Reply::Redraw);
    assert_eq!(c.view, View::Month);
    // A tap mid-zoom lands it at once (the pen never waits).
    c.view = View::Day;
    c.event(Event::Key(Key::App), &cx);
    assert!(c.motion.is_some());
    draw(&mut c, &cx);
    c.event(Event::PenDown { x: 10, y: 300 }, &cx);
    assert_eq!(c.motion, None);
}

#[test]
fn the_strip_follows_the_pen_and_pages_a_week() {
    let cx = ctx(store());
    let mut c = opened(19_723);
    c.view = View::Day;
    draw(&mut c, &cx);
    let band = c.strip_at.expect("the strip drawn");
    let y = band.y + 30;
    // A drag left past a quarter: the strip follows by the pixel, then
    // settles on the next week, the chosen weekday kept.
    c.event(Event::PenDown { x: 300, y }, &cx);
    assert_eq!(c.event(Event::PenMove { x: 296, y }, &cx), Reply::Nothing);
    assert_eq!(c.event(Event::PenMove { x: 250, y }, &cx), Reply::Redraw);
    assert_eq!(c.slide, -50);
    draw(&mut c, &cx);
    c.event(Event::PenMove { x: 160, y }, &cx);
    assert_eq!(c.event(Event::PenUp { x: 160, y }, &cx), Reply::Animate);
    assert_eq!(land(&mut c, &cx), motion::FRAMES - 1);
    assert_eq!(c.day, 19_730);
    // A short slow drag goes back.
    c.event(Event::PenDown { x: 100, y }, &cx);
    c.event(Event::PenMove { x: 120, y }, &cx);
    c.event(Event::PenMove { x: 140, y }, &cx);
    c.event(Event::PenUp { x: 141, y }, &cx);
    land(&mut c, &cx);
    assert_eq!(c.day, 19_730);
    // A flick right, short as it is, goes back a week.
    c.event(Event::PenDown { x: 100, y }, &cx);
    c.event(Event::PenMove { x: 110, y }, &cx);
    c.event(Event::PenMove { x: 130, y }, &cx);
    c.event(Event::PenUp { x: 150, y }, &cx);
    land(&mut c, &cx);
    assert_eq!(c.day, 19_723);
    // A tap is still a tap: the day under it chosen.
    draw(&mut c, &cx);
    let cell = c.hits.find(Hit::Day(19_725)).unwrap();
    c.event(Event::PenDown { x: cell.x + 30, y }, &cx);
    c.event(Event::PenMove { x: cell.x + 33, y }, &cx);
    c.event(Event::PenUp { x: cell.x + 33, y }, &cx);
    assert_eq!((c.day, c.motion), (19_725, None));
}

#[test]
fn a_sliding_strip_draws_nothing_off_screen_and_nothing_wrong() {
    // Every frame of a slide: each command's rectangle inside the screen
    // (u16 can't hold a negative edge: a part left of the screen is cut
    // or left out, never wrapped to the right), the band clipped and the
    // clip ended.
    let cx = ctx(store());
    let mut c = opened(19_723);
    c.view = View::Agenda;
    draw(&mut c, &cx);
    let band = c.strip_at.unwrap();
    for dx in [-448i16, -301, -40, -1, 1, 13, 200, 447, 448] {
        c.slide = dx;
        // (As the shell draws it: inside its window's clip, which the strip
        // must put back, never end.)
        let window = Rect::new(0, 36, W, 564);
        let mut f = Box::new(Frame::new());
        f.clip(Some(window));
        rp_app::guard::draw_through(&mut c, &mut f, &cx);
        assert_eq!(f.clip_now(), window, "{dx}: the window's clip put back");
        let mut clipped = false;
        for m in f.cmds() {
            match m {
                rp_app::Cmd::Clip { r } if *r == band => clipped = true,
                rp_app::Cmd::Clip { .. } => clipped = false,
                rp_app::Cmd::Fill { r, .. } | rp_app::Cmd::Panel { r, .. } if clipped => {
                    assert!(r.x < W && r.right() <= W + 64, "{dx}: {r:?}");
                }
                _ => {}
            }
        }
        assert!(!clipped, "{dx}: the band's clip left on");
    }
}

#[test]
fn the_dpad_across_a_week_slides_the_strip_in_from_its_side() {
    let cx = ctx(store());
    let mut c = opened(19_723);
    c.view = View::Day;
    // 19 723 is a Monday: Saturday is five days on, then Sunday starts
    // the next (US) week.
    for _ in 0..5 {
        assert_eq!(c.event(Event::Key(Key::Right), &cx), Reply::Redraw);
    }
    assert_eq!(c.event(Event::Key(Key::Right), &cx), Reply::Animate);
    assert_eq!(c.day, 19_729);
    assert_eq!(c.strip_offset(), {
        let k = 1;
        motion::lerp(i32::from(motion::STRIP_W), 0, k) as i16
    });
    land(&mut c, &cx);
    assert_eq!(c.day, 19_729);
    assert_eq!(c.event(Event::Key(Key::Left), &cx), Reply::Animate);
    assert!(c.strip_offset() < 0);
}

/// R377: every date the calendar writes is in the region's order, "Jan 1"
/// in the US and "1 Jan" elsewhere (the editor's DAY row was "MON 1 Jan"
/// on a US device; the title and search were "Jan 1" everywhere).
#[test]
fn dates_are_written_in_the_regions_order() {
    // Monday 1 January 2024; Sunday 31 December 2023 the day before.
    for (day, us, want) in [
        (19_723, true, "Jan 1"),
        (19_723, false, "1 Jan"),
        (19_722, true, "Dec 31"),
        (19_722, false, "31 Dec"),
    ] {
        let mut b = Buf::<16>::new();
        b.date(day, us);
        assert_eq!(b.get(), want.as_bytes());
    }
    // The task made from an appointment, outside the US.
    let pim = store();
    let at = (date::start_of(19_723) + 9 * 60).to_le_bytes();
    let id = pim
        .borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Appointment,
            None,
            &[(tag::TITLE, b"Dentist"), (tag::START, &at)],
        )
        .unwrap();
    let cx = Ctx {
        us: false,
        ..ctx(pim)
    };
    let mut c = opened(19_723);
    c.open_edit(&cx, Some(id));
    draw(&mut c, &cx);
    c.event(
        Event::PenUp {
            x: 100,
            y: E_DELETE + 20,
        },
        &cx,
    );
    let g = pim.borrow();
    let t = g.as_ref().unwrap().all(Kind::Task).next().unwrap();
    assert_eq!(t.text(tag::NOTE), b"From Calendar: Mon 1 Jan, 9:00 AM");
}

/// R383: on the 24-hour clock every time Calendar writes is "15:00", and
/// the start's pad types the hour whole.
#[test]
fn the_24_hour_clock_reaches_every_time_calendar_writes() {
    let pim = store();
    let at = (date::start_of(19_723) + 15 * 60).to_le_bytes();
    let id = pim
        .borrow_mut()
        .as_mut()
        .unwrap()
        .put(
            Kind::Appointment,
            None,
            &[(tag::TITLE, b"Dentist"), (tag::START, &at)],
        )
        .unwrap();
    let cx = Ctx {
        clock12: false,
        ..ctx(pim)
    };
    let texts = |c: &mut Calendar| {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *c, &mut f, &cx);
        f.cmds()
            .filter_map(|c| match *c {
                rp_app::Cmd::Text { text, .. } => Some(f.text_of(text).to_vec()),
                _ => None,
            })
            .collect::<std::vec::Vec<_>>()
    };
    let mut c = opened(19_723);
    for v in [View::Agenda, View::Day] {
        c.show(v);
        let t = texts(&mut c);
        let all = t.concat();
        assert!(
            all.windows(5).any(|w| w == b"15:00"),
            "{v:?}: {:?}",
            t.iter()
                .map(|x| std::string::String::from_utf8_lossy(x))
                .collect::<std::vec::Vec<_>>()
        );
        assert!(!all.windows(3).any(|w| w == b" PM" || w == b" AM"), "{v:?}");
    }
    c.open_edit(&cx, Some(id));
    assert!(texts(&mut c).iter().any(|t| t == b"15:00"));
    // Make a task: its note in the 24-hour clock.
    c.event(
        Event::PenUp {
            x: 100,
            y: E_DELETE + 20,
        },
        &cx,
    );
    let g = pim.borrow();
    let t = g.as_ref().unwrap().all(Kind::Task).next().unwrap();
    assert_eq!(t.text(tag::NOTE), b"From Calendar: Mon Jan 1, 15:00");
}

/// R383 with group E's week strip: its dates chip in the region's order,
/// and the Week view's hour labels as the clock chosen counts them.
#[test]
fn the_week_chip_and_hour_labels_follow_the_region_and_clock() {
    let pim = store();
    let texts = |c: &mut Calendar, cx: &Ctx| {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *c, &mut f, cx);
        f.cmds()
            .filter_map(|x| match *x {
                rp_app::Cmd::Text { text, .. } => Some(f.text_of(text).to_vec()),
                _ => None,
            })
            .collect::<std::vec::Vec<_>>()
    };
    let us = ctx(pim);
    let world = Ctx {
        us: false,
        clock12: false,
        ..ctx(pim)
    };
    for (cx, chip, hour, not) in [
        // Sunday 31 December to Saturday 6 January in the US.
        (&us, &b"Dec 31 - Jan 6"[..], &b"3"[..], &b"15"[..]),
        // Monday 1 to Sunday 7 January elsewhere.
        (&world, b"1 - 7 Jan", b"15", b"3 PM"),
    ] {
        // The chip shows on the agenda's strip while it slides.
        let mut c = opened(19_723);
        c.show(View::Agenda);
        c.slide = 20;
        let t = texts(&mut c, cx);
        assert!(t.contains(&chip.to_vec()), "{t:?}");
        let mut c = opened(19_723);
        c.show(View::Week);
        let t = texts(&mut c, cx);
        assert!(
            t.contains(&hour.to_vec()) && !t.contains(&not.to_vec()),
            "{t:?}"
        );
    }
}

#[test]
fn an_appointment_s_alert_picker_keeps_its_ring_and_tone() {
    // R411 (the pick r411-alarm-pick): the editor's RINGS line opens the
    // picker; As an alarm and a tone are kept with the record, the tone
    // played as it is tapped.
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    c.line[..7].copy_from_slice(b"Dentist");
    c.line_n = 7;
    c.open_edit(&cx, None);
    c.view = View::Edit;
    draw(&mut c, &cx);
    tap(&mut c, &cx, super::RING_LINE);
    assert!(c.alert_pick);
    draw(&mut c, &cx);
    let rings = c.pick_at.rings;
    tap(
        &mut c,
        &cx,
        Rect::new(rings.x + rings.w / 2, rings.y, rings.w / 2, rings.h),
    );
    let tone = c.pick_at.tones[3];
    tap(&mut c, &cx, tone);
    assert_eq!(rp_app::Program::sound(&mut c), Some(3), "tap to hear");
    let e = c.edit.unwrap();
    assert_eq!((e.ring, e.tone), (1, 3));
    // and the D-pad opens it from the editor's RINGS line
    c.event(Event::Key(Key::SoftRight), &cx);
    for _ in 0..7 {
        c.event(Event::Key(Key::Down), &cx);
    }
    c.event(Event::Key(Key::Enter), &cx);
    assert!(c.alert_pick, "the RINGS line by the D-pad");
    // (R689) the D-pad alone reaches every key of it and presses them.
    draw(&mut c, &cx);
    let keys: std::vec::Vec<Rect> = c.pick_at.targets().collect();
    for r in keys {
        for _ in 0..24 {
            if c.focus.rect() == Some(r) {
                break;
            }
            let at = c.focus.rect().unwrap_or(Rect::new(0, 0, 0, 0));
            let k = if at.y < r.y {
                Key::Down
            } else if at.y > r.y {
                Key::Up
            } else if at.x < r.x {
                Key::Right
            } else {
                Key::Left
            };
            c.event(Event::Key(k), &cx);
        }
        assert_eq!(c.focus.rect(), Some(r), "the D-pad reaches {r:?}");
    }
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(
        rp_app::Program::sound(&mut c),
        Some(5),
        "the last tone, heard"
    );
    let e = c.edit.as_mut().unwrap();
    (e.ring, e.tone) = (1, 3);
    c.event(Event::Key(Key::SoftRight), &cx);
    assert!(!c.alert_pick, "Done: back to the editor");
    c.event(Event::Key(Key::SoftRight), &cx);
    let g = pim.borrow();
    let r = g
        .as_ref()
        .unwrap()
        .all(rp_pim::store::Kind::Appointment)
        .find(|r| r.text(rp_pim::store::tag::TITLE) == b"Dentist")
        .expect("kept");
    assert_eq!(r.text(rp_pim::store::tag::RING), [1]);
    assert_eq!(r.text(rp_pim::store::tag::TONE), [3]);
}

#[test]
fn the_agenda_is_one_list_the_stylus_moves_and_a_still_tap_opens() {
    // R414: the agenda stopped at the screen's foot; now its 30 days are
    // one list dragged 1:1.
    use rp_pim::store::{Kind, tag};
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for d in 0..12i32 {
            let at = (rp_pim::date::start_of(19_723 + d) + 9 * 60).to_le_bytes();
            s.put(
                Kind::Appointment,
                None,
                &[
                    (tag::TITLE, b"Stand-up"),
                    (tag::START, &at),
                    (tag::MINUTES, &30u32.to_le_bytes()),
                ],
            )
            .unwrap();
        }
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.view = View::Agenda;
    draw(&mut c, &cx);
    assert!(c.agenda_scroll.scroll.max() > 0, "more than a screen");
    let drag = |c: &mut Calendar, y0: u16, y1: u16| {
        c.event(Event::PenDown { x: 200, y: y0 }, &cx);
        c.event(
            Event::PenMove {
                x: 200,
                y: (y0 + y1) / 2,
            },
            &cx,
        );
        c.event(Event::PenMove { x: 200, y: y1 }, &cx);
        c.event(Event::PenUp { x: 200, y: y1 }, &cx);
    };
    drag(&mut c, 450, 250);
    assert_eq!(c.agenda_scroll.offset(), 200);
    assert_eq!(c.view, View::Agenda, "a drag opens nothing");
    draw(&mut c, &cx);
    let r = c.rows_at[0].0;
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    c.event(Event::PenDown { x, y }, &cx);
    c.event(Event::PenUp { x, y }, &cx);
    assert_eq!(c.view, View::Edit, "a still tap opens the appointment");
}

#[test]
fn eight_calendars_scroll_with_the_stylus_and_the_d_pad_walks_them_all() {
    // R475, 2026-12-03: every screen by the D-pad and the stylus alike; the
    // calendars' list showed four of eight and dropped the rest.
    static EIGHT: [Cal; 8] = [
        Cal {
            name: b"Home",
            colour: 0xFF33_66CC,
        },
        Cal {
            name: b"Work",
            colour: 0xFFCC_3333,
        },
        Cal {
            name: b"School",
            colour: 0xFF33_AA55,
        },
        Cal {
            name: b"Club",
            colour: 0xFFAA_7733,
        },
        Cal {
            name: b"Trips",
            colour: 0xFF77_33AA,
        },
        Cal {
            name: b"Birthdays",
            colour: 0xFF33_AAAA,
        },
        Cal {
            name: b"Team",
            colour: 0xFF88_8833,
        },
        Cal {
            name: b"Last one",
            colour: 0xFF55_5555,
        },
    ];
    let pim = store();
    let cx = ctx(pim);
    let mut c = Calendar::new(&EIGHT, 19_723);
    c.view = View::Calendars;
    draw(&mut c, &cx);
    assert_eq!(c.n_cals, 8);
    // (Rows are kept in the calendars' order, from the first not above
    // the screen: with none scrolled off, row k is calendar k.)
    let shown = |c: &Calendar, k: usize| {
        k < c.n_cal_rows && c.cal_view.intersect(&c.cal_rows[k].0) == c.cal_rows[k].0
    };
    assert!(!shown(&c, 7), "the eighth below the window at first");
    // The stylus drags the list up to its end.
    let v = c.cal_view;
    c.event(
        Event::PenDown {
            x: 240,
            y: v.y + v.h - 10,
        },
        &cx,
    );
    for k in 1..=20u16 {
        c.event(
            Event::PenMove {
                x: 240,
                y: v.y + v.h - 10 - 12 * k,
            },
            &cx,
        );
    }
    c.event(
        Event::PenUp {
            x: 240,
            y: v.y + v.h - 250,
        },
        &cx,
    );
    draw(&mut c, &cx);
    let r = c.cal_rows[c.n_cal_rows - 1].0;
    assert!(
        c.cal_view.intersect(&r) == r,
        "the eighth dragged into the window"
    );
    // Its row takes a tap (a tap, not a drag: the list stays put).
    let off = c.cal_scroll.offset();
    assert_eq!(tap(&mut c, &cx, r), Reply::Redraw);
    assert_eq!(c.cal_scroll.offset(), off);
    // From the top again, the D-pad walks every calendar, the list
    // following it, then on to the time zone's row.
    let mut c = Calendar::new(&EIGHT, 19_723);
    c.view = View::Calendars;
    draw(&mut c, &cx);
    c.event(Event::Key(Key::Down), &cx);
    for k in 0..8 {
        draw(&mut c, &cx);
        let r = c.focus.rect().expect("a row focused");
        let first = 8 - c.n_cal_rows;
        let at = c.cal_rows[..c.n_cal_rows]
            .iter()
            .position(|x| x.0 == r)
            .map(|i| i + first);
        assert_eq!(at, Some(k), "row {k}");
        assert!(c.cal_view.intersect(&r) == r, "row {k} inside the window");
        c.event(Event::Key(Key::Down), &cx);
    }
    assert_eq!(c.focus.rect(), Some(files::ZONE_ROW), "on past the list");
}

#[test]
fn month_s_day_list_scrolls_with_the_stylus_and_the_d_pad_walks_it_all() {
    // R475, 2026-12-03: every screen by the D-pad and the stylus alike;
    // Month's list of the chosen day dropped the rows past the bottom.
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let st = g.as_mut().unwrap();
        let home = st
            .put(Kind::Calendar, None, &[(tag::NAME, b"Home")])
            .unwrap();
        let titles: [&[u8]; 10] = [
            b"One", b"Two", b"Three", b"Four", b"Five", b"Six", b"Seven", b"Eight", b"Nine", b"Ten",
        ];
        for (k, t) in titles.iter().enumerate() {
            let at = (date::start_of(19_723) + 8 * 60 + k as u32 * 60).to_le_bytes();
            st.put(
                Kind::Appointment,
                None,
                &[
                    (tag::TITLE, t),
                    (tag::START, &at),
                    (tag::CAL, &home.to_le_bytes()),
                ],
            )
            .unwrap();
        }
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.view = View::Month;
    draw(&mut c, &cx);
    let v = c.month_view;
    assert!(v.h > 0 && (v.h as usize) < 10 * 42, "more than fit: {v:?}");
    let shown = |c: &Calendar, id: u32| {
        c.hits
            .find_by(|h| matches!(h, Hit::Appt(i, _) if i == id))
            .is_some_and(|r| r.intersect(&c.month_view) == r)
    };
    let (list, n) = c.on(c.day);
    assert_eq!(n, 10);
    let (one, ten) = (list[0].id, list[9].id);
    assert!(shown(&c, one) && !shown(&c, ten));
    // The D-pad: onto the first row, then down every one to the last.
    let first = c
        .hits
        .find_by(|h| matches!(h, Hit::Appt(i, _) if i == one))
        .unwrap();
    c.focus.set(first);
    for _ in 0..9 {
        c.event(Event::Key(Key::Down), &cx);
        draw(&mut c, &cx);
    }
    assert!(shown(&c, ten), "the D-pad reached the last, in sight");
    assert_eq!(
        c.focus.rect(),
        c.hits.find_by(|h| matches!(h, Hit::Appt(i, _) if i == ten))
    );
    // The stylus drags it back to the first; a tap is still a tap.
    for _ in 0..4 {
        c.event(Event::PenDown { x: 200, y: v.y + 4 }, &cx);
        c.event(
            Event::PenMove {
                x: 200,
                y: v.y + v.h - 4,
            },
            &cx,
        );
        c.event(
            Event::PenUp {
                x: 200,
                y: v.y + v.h - 4,
            },
            &cx,
        );
        for _ in 0..300 {
            if c.event(Event::Tick, &cx) == Reply::Nothing {
                break;
            }
        }
        draw(&mut c, &cx);
    }
    assert!(shown(&c, one), "dragged back to the first");
    assert_eq!(c.month_scroll.offset(), 0);
}

#[test]
fn fifteen_matches_scroll_with_the_stylus_and_the_d_pad_walks_them_all() {
    // R475, 2026-12-03: every screen by the D-pad and the stylus alike;
    // the search's matches were pages turned by the D-pad.
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let st = g.as_mut().unwrap();
        let home = st
            .put(Kind::Calendar, None, &[(tag::NAME, b"Home")])
            .unwrap();
        for k in 0..15u32 {
            let at = (date::start_of(19_723 + k as i32) + 9 * 60).to_le_bytes();
            st.put(
                Kind::Appointment,
                None,
                &[
                    (tag::TITLE, b"Choir practice"),
                    (tag::START, &at),
                    (tag::CAL, &home.to_le_bytes()),
                ],
            )
            .unwrap();
        }
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.view = View::Find;
    for ch in b"choir" {
        c.event(Event::Char(char::from(*ch)), &cx);
    }
    c.event(Event::Done, &cx);
    draw(&mut c, &cx);
    assert_eq!(c.find_total, 15);
    let v = Calendar::matches_view();
    let last_in = |c: &Calendar| c.find_k[..c.n_find].contains(&14);
    assert!(!last_in(&c), "the last match below the window");
    // The D-pad: onto the first match, then down all of them.
    c.focus.set(c.find_rows[0].0);
    for _ in 0..14 {
        c.event(Event::Key(Key::Down), &cx);
        draw(&mut c, &cx);
    }
    let j = c.find_k[..c.n_find]
        .iter()
        .position(|&k| k == 14)
        .expect("the last shown");
    assert_eq!(c.focus.rect(), Some(c.find_rows[j].0));
    // The stylus drags back to the first.
    for _ in 0..4 {
        c.event(Event::PenDown { x: 200, y: v.y + 4 }, &cx);
        c.event(
            Event::PenMove {
                x: 200,
                y: v.y + v.h - 4,
            },
            &cx,
        );
        c.event(
            Event::PenUp {
                x: 200,
                y: v.y + v.h - 4,
            },
            &cx,
        );
        for _ in 0..300 {
            if c.event(Event::Tick, &cx) == Reply::Nothing {
                break;
            }
        }
        draw(&mut c, &cx);
    }
    assert_eq!(c.find_scroll.offset(), 0);
    assert!(c.find_k[..c.n_find].contains(&0));
}

#[test]
fn the_zones_scroll_with_the_stylus_and_the_d_pad_walks_them_all() {
    // R475, 2026-12-03: every screen by the D-pad and the stylus alike;
    // the time zones were pages turned by the D-pad.
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.view = View::Calendars;
    draw(&mut c, &cx);
    tap(&mut c, &cx, files::ZONE_ROW);
    assert_eq!(c.view, View::Zones);
    draw(&mut c, &cx);
    let total = c.io_zone_total();
    assert!(total > 10, "more than fit: {total}");
    // The D-pad: onto the first row (the PC's guess), then down them all.
    let first = c.zone_row(0).unwrap();
    c.focus.set(first);
    for _ in 1..total {
        c.event(Event::Key(Key::Down), &cx);
        draw(&mut c, &cx);
    }
    assert_eq!(
        c.focus.rect(),
        c.zone_row(total - 1),
        "the last row, in sight"
    );
    // Up again to the first.
    for _ in 1..total {
        c.event(Event::Key(Key::Up), &cx);
        draw(&mut c, &cx);
    }
    assert_eq!(c.focus.rect(), c.zone_row(0));
    // The stylus drags it up, and a tap is still a tap.
    let v = c.zone_row(0).unwrap();
    c.event(
        Event::PenDown {
            x: 200,
            y: v.y + 300,
        },
        &cx,
    );
    for y in (v.y + 10..v.y + 300).rev().step_by(20) {
        c.event(Event::PenMove { x: 200, y }, &cx);
    }
    c.event(
        Event::PenUp {
            x: 200,
            y: v.y + 10,
        },
        &cx,
    );
    for _ in 0..300 {
        if c.event(Event::Tick, &cx) == Reply::Nothing {
            break;
        }
    }
    draw(&mut c, &cx);
    assert!(c.zone_row(0).is_none(), "the first row scrolled away");
    assert_eq!(c.view, View::Zones);
}

#[test]
fn month_and_week_unfold_into_one_another() {
    // R532 (2026-12-05): Month to Week and back is drawn part by part
    // between the two views' own places, from the first frame: no
    // capture, no layers, nothing scaled; every frame fits the frame,
    // differs from the last, and answers as the arriving view does.
    let cx = ctx(store());
    let mut c = opened(19_723);
    c.view = View::Month;
    let frame = |c: &mut Calendar| {
        let mut f = Box::new(Frame::new());
        f.clip(Some(rp_app::CONTENT));
        rp_app::guard::draw_through(&mut *c, &mut f, &cx);
        assert!(!f.overflowed(), "an unfolding frame fits the frame");
        assert_eq!(f.clip_now(), rp_app::CONTENT, "the window's clip kept");
        assert!(
            !f.cmds().any(|m| matches!(m, rp_app::Cmd::Layers { .. })),
            "no layers: drawn, not captured"
        );
        f.cmds()
            .map(|m| std::format!("{m:?}"))
            .collect::<std::vec::Vec<_>>()
    };
    let month = frame(&mut c);
    let r = c.hits.find(Hit::View(View::Week)).unwrap();
    assert_eq!(tap(&mut c, &cx, r), Reply::Animate);
    assert_eq!(c.view, View::Week);
    assert_eq!(c.motion, Some(Motion::Unfold { deeper: true, k: 1 }));
    let mut last = month.clone();
    for k in 1..=motion::FRAMES {
        let now = frame(&mut c);
        // (its last soft steps are under a pixel or two)
        assert!(now != last || k + 2 > motion::FRAMES, "frame {k} moved");
        assert!(
            c.hits.find(Hit::OpenDay(19_723)).is_some(),
            "frame {k}: the week's targets"
        );
        last = now;
        let more = c.event(Event::Tick, &cx);
        if k < motion::FRAMES {
            assert_eq!(more, Reply::Animate, "frame {k}");
        } else {
            assert_eq!(more, Reply::Redraw, "the landing");
        }
    }
    assert_eq!(c.motion, None);
    let week = frame(&mut c);
    assert_eq!(last, week, "the last frame is Week's own");
    // And back: the week folds into its row, Month's targets from the
    // first frame.
    let r = c.hits.find(Hit::View(View::Month)).unwrap();
    assert_eq!(tap(&mut c, &cx, r), Reply::Animate);
    assert_eq!(
        c.motion,
        Some(Motion::Unfold {
            deeper: false,
            k: 1
        })
    );
    let first = frame(&mut c);
    assert_ne!(first, week);
    assert_ne!(first, month);
    assert!(c.hits.find(Hit::Day(19_724)).is_some(), "Month's targets");
    // A tap mid-motion lands it and is answered by Month (the pen never
    // waits): the day tapped is chosen.
    let cell = c.hits.find(Hit::Day(19_724)).unwrap();
    let _ = tap(&mut c, &cx, cell);
    assert!(!matches!(c.motion, Some(Motion::Unfold { .. })));
    assert_eq!(c.day, 19_724);
    // The ends are the views themselves: nothing pops on landing.
    c.motion = None;
    c.view = View::Month;
    c.day = 19_723;
    c.mock_unfold(false, motion::FRAMES);
    assert_eq!(frame(&mut c), month, "the last frame back is Month's own");
}

/// R566: a repeat's Delete asks "This day" or "All of them" in Delete's own
/// second tap, the kit's two keys of its last row; This day leaves out only
/// the day the editor was opened on, the repeat and its other days kept.
/// Opened from the search (no day), it asks as before.
#[test]
fn a_repeats_delete_leaves_out_only_the_day_it_was_opened_on() {
    use rp_pim::repeat::{Every, Rule};
    let pim = store();
    let id = {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let rule = Rule {
            every: Every::Day,
            n: 1,
            days: 0,
            until: None,
            after: false,
        }
        .pack(19_723)
        .to_le_bytes();
        let start = (date::start_of(19_723) + 9 * 60).to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Standup"),
                (tag::START, &start),
                (tag::MINUTES, &30u32.to_le_bytes()),
                (tag::REPEAT, &rule),
            ],
        )
        .unwrap()
    };
    let cx = ctx(pim);
    let mut c = opened(19_723);
    let tap = |c: &mut Calendar, x: u16| {
        c.event(
            Event::PenUp {
                x,
                y: E_DELETE + 20,
            },
            &cx,
        );
    };
    c.open_edit(&cx, Some(id));
    tap(&mut c, 360);
    assert!(c.edit.unwrap().confirm_delete && !c.edit.unwrap().asks_day());
    c.open_on(&cx, id, 19_725);
    draw(&mut c, &cx);
    tap(&mut c, 360);
    assert!(c.edit.unwrap().confirm_delete && c.edit.unwrap().asks_day());
    tap(&mut c, 100);
    assert!(c.edit.is_none(), "This day closes the editor");
    draw(&mut c, &cx);
    let shown = |c: &Calendar, day| {
        let (list, n) = c.on(day);
        list[..n].iter().filter(|a| !a.task).count()
    };
    assert_eq!([19_724, 19_725, 19_726].map(|d| shown(&c, d)), [1, 0, 1]);
    let g = pim.borrow();
    let r = g.as_ref().unwrap().get(id).expect("the repeat kept");
    assert_eq!(
        rp_pim::left_out::days(r.text(tag::LEFT_OUT)).collect::<std::vec::Vec<_>>(),
        [19_725]
    );
}

#[test]
fn opened_for_settings_it_starts_on_its_settings_page() {
    // Settings' YOUR APPS (One Settings, R586): Calendar's own settings.
    let mut c = Box::new(opened(19_723));
    c.show_settings();
    assert_eq!(c.view, View::Settings);
    assert_eq!(c.softkeys(), ("Back", ""));
}

/// K9 (os-0037-paging-35: Calendar's drag composed ~6 frames a second,
/// ~160 ring rows drawn a frame): the agenda's rows keep their content
/// keys as the list moves, so the 3D compose draws only the rows scrolled
/// in.
#[test]
fn the_agenda_s_rows_keep_their_keys_as_the_list_moves() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for d in 0..12i32 {
            let at = (date::start_of(19_723 + d) + 15 * 60).to_le_bytes();
            s.put(
                Kind::Appointment,
                None,
                &[
                    (tag::TITLE, b"Dentist"),
                    (tag::START, &at),
                    (tag::PLACE, b"Main St"),
                ],
            )
            .unwrap();
        }
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.show(View::Agenda);
    let keys = |c: &mut Calendar| {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *c, &mut f, &cx);
        let mut out = vec![0u32; 2 * 900];
        let (_, off) = rp_draw::changes::content_keys(&f, 0, &mut out).expect("a moving list");
        (out, off)
    };
    let (a, off_a) = keys(&mut c);
    let v = c.agenda_view;
    let (x, y0) = (v.x + v.w / 2, v.y + v.h - 20);
    c.event(Event::PenDown { x, y: y0 }, &cx);
    for k in 1..=6u16 {
        c.event(Event::PenMove { x, y: y0 - 6 * k }, &cx);
    }
    let (b, off_b) = keys(&mut c);
    assert!(off_b > off_a, "the list moved ({off_a} -> {off_b})");
    // rows shown in both frames (content rows off_b .. off_a + h)
    let (lo, hi) = (off_b as usize, (off_a + i32::from(v.h)) as usize);
    let changed: std::vec::Vec<usize> = (lo..hi)
        .filter(|&r| a[2 * r..2 * r + 2] != b[2 * r..2 * r + 2])
        .collect();
    std::println!(
        "moved {} px; {} of {} rows shown in both changed their key: {:?}",
        off_b - off_a,
        changed.len(),
        hi - lo,
        &changed[..changed.len().min(12)]
    );
    assert!(changed.is_empty());
}

/// Every text a draw of `c` makes.
fn all_texts(c: &mut Calendar, cx: &Ctx) -> std::vec::Vec<std::vec::Vec<u8>> {
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *c, &mut f, cx);
    f.cmds()
        .filter_map(|c| match *c {
            rp_app::Cmd::Text { text, .. } => Some(f.text_of(text).to_vec()),
            _ => None,
        })
        .collect()
}

#[test]
fn iso_week_numbers_follow_the_thursday() {
    let d = |y, m, day| {
        date::days_from(date::Date {
            year: y,
            month: m,
            day,
        })
    };
    assert_eq!(iso_week(d(2026, 1, 1)), 1, "a Thursday: week 1");
    assert_eq!(iso_week(d(2024, 12, 30)), 1, "the Monday of 2025's week 1");
    assert_eq!(iso_week(d(2021, 1, 3)), 53, "a Sunday in 2020's week 53");
    assert_eq!(iso_week(d(2026, 12, 17)), 51);
}

#[test]
fn the_views_options_are_kept_and_followed() {
    // Opens on Week, weeks from Monday in the US region, half hours and
    // week numbers shown.
    let pim = store();
    let cx = ctx(pim);
    assert!(menu::save(&cx, b"Calendar", &[0, 0, 0, 3, 2, 1, 1]));
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    assert_eq!(c.view, View::Week, "opens on the view chosen");
    assert!(!c.sunday(&cx), "Monday chosen over the region's Sunday");
    c.show(View::Month);
    let t = all_texts(&mut c, &cx);
    let mon = t.iter().position(|w| w == b"MON").expect("MON drawn");
    let sun = t.iter().position(|w| w == b"SUN").expect("SUN drawn");
    assert!(mon < sun, "MON the first column");
    // A number a row (January 2024: five rows, weeks 1 to 5).
    let shown = t.len();
    c.prefs[P_NUMBERS] = 0;
    let without = all_texts(&mut c, &cx).len();
    assert_eq!(shown - without, 5, "a week number a row");
    c.prefs[P_NUMBERS] = 1;
    // Day: a half-hour line between each hour's.
    c.show(View::Day);
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    let faint = f
        .cmds()
        .filter(|c| matches!(c, rp_app::Cmd::Tint { r, color } if r.h == 1 && *color == kit::alpha(TEXT, 0x18)))
        .count();
    assert!(faint >= 4, "half-hour lines: {faint}");
    // The region's own again: Sunday first, no half hours.
    assert!(menu::save(&cx, b"Calendar", &[0, 0, 0, 0, 0, 0, 0]));
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    assert_eq!(c.view, View::Home);
    assert!(c.sunday(&cx));
}

/// An appointment kept today at 3 PM with `more` fields, the editor open
/// on it: its id.
fn editing(
    c: &mut Calendar,
    cx: &Ctx,
    pim: &'static core::cell::RefCell<Option<Store<'static>>>,
    more: &[(u8, &[u8])],
) -> u32 {
    let st = (date::start_of(19_723) + 15 * 60).to_le_bytes();
    let ln = 60u32.to_le_bytes();
    let mut f = vec![
        (tag::TITLE, &b"Design review"[..]),
        (tag::START, &st[..]),
        (tag::MINUTES, &ln[..]),
    ];
    f.extend_from_slice(more);
    let id = pim
        .borrow_mut()
        .as_mut()
        .unwrap()
        .put(Kind::Appointment, None, &f)
        .unwrap();
    draw(c, cx);
    c.open_edit(cx, Some(id));
    draw(c, cx);
    id
}

fn pen(c: &mut Calendar, cx: &Ctx, r: Rect) {
    c.event(
        Event::PenUp {
            x: r.x + 4,
            y: r.y + r.h / 2,
        },
        cx,
    );
    draw(c, cx);
}

#[test]
fn the_more_page_keeps_a_note_categories_status_and_private() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    let id = editing(
        &mut c,
        &cx,
        pim,
        &[(tag::CATEGORIES, b"Business\nRed Category")],
    );
    pen(&mut c, &cx, more_key(true, false));
    assert!(c.edit.unwrap().more);
    assert_eq!(c.softkeys(), ("Back", "Done"));
    assert_eq!(
        &c.edit.unwrap().cats[..c.edit.unwrap().cats_n],
        b"Business, Red Category",
        "one name a line, shown as a typed line"
    );
    // The note, typed in sentences.
    pen(&mut c, &cx, M_NOTE);
    assert_eq!(c.keyboard(), Some(Field::Sentence));
    for &ch in b"Bring the slides" {
        c.event(Event::Char(char::from(ch)), &cx);
    }
    c.event(Event::Done, &cx);
    // A category added.
    pen(&mut c, &cx, M_CATS);
    for &ch in b", Q4 " {
        c.event(Event::Char(char::from(ch)), &cx);
    }
    c.event(Event::Done, &cx);
    // Tentative, private.
    pen(&mut c, &cx, kit::chip(M_STATUS, 4, 1));
    pen(&mut c, &cx, M_PRIVATE);
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(c.view, View::Agenda, "Done kept it");
    let g = pim.borrow();
    let r = g.as_ref().unwrap().get(id).unwrap();
    assert_eq!(r.text(tag::NOTE), b"Bring the slides");
    assert_eq!(r.text(tag::CATEGORIES), b"Business\nRed Category\nQ4");
    assert_eq!(r.num(tag::BUSY), Some(1));
    assert!(r.num(tag::PRIVATE).is_some());
    assert_eq!(r.title_shown(), b"Private appointment");
}

#[test]
fn a_long_note_from_the_pc_is_never_cut_by_an_edit() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    let long = [b'n'; 600];
    let id = editing(&mut c, &cx, pim, &[(tag::NOTE, &long)]);
    // The title changed on the first page, the note untouched: kept whole.
    pen(&mut c, &cx, Rect::new(MARGIN, E_TITLE, WIDE, 40));
    c.event(Event::Char('!'), &cx);
    c.event(Event::Key(Key::SoftRight), &cx);
    let g = pim.borrow();
    let r = g.as_ref().unwrap().get(id).unwrap();
    assert_eq!(r.text(tag::TITLE), b"Design review!");
    assert_eq!(r.text(tag::NOTE).len(), 600, "the note whole");
    assert_eq!(r.num(tag::BUSY), None, "busy: the store's absent value");
}

#[test]
fn copy_makes_a_new_appointment_with_everything_and_leaves_the_original() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    let id = editing(
        &mut c,
        &cx,
        pim,
        &[
            (tag::NOTE, b"Room 4"),
            (tag::PRIVATE, &1u32.to_le_bytes()),
            (tag::BUSY, &3u32.to_le_bytes()),
        ],
    );
    pen(&mut c, &cx, more_key(true, false));
    pen(&mut c, &cx, M_COPY);
    let e = c.edit.unwrap();
    assert!(e.id.is_none() && !e.more, "a new one, on the first page");
    // A day later, then Done.
    pen(&mut c, &cx, Rect::new(W - MARGIN - 40, E_DAY, 30, 40));
    c.event(Event::Key(Key::SoftRight), &cx);
    let g = pim.borrow();
    let s = g.as_ref().unwrap();
    assert_eq!(s.all(Kind::Appointment).count(), 2);
    let copy = s.all(Kind::Appointment).find(|r| r.id != id).unwrap();
    let orig = s.get(id).unwrap();
    assert_eq!(copy.text(tag::TITLE), b"Design review");
    assert_eq!(copy.text(tag::NOTE), b"Room 4");
    assert!(copy.num(tag::PRIVATE).is_some());
    assert_eq!(copy.num(tag::BUSY), Some(3));
    assert_eq!(copy.num(tag::START), Some(date::start_of(19_724) + 15 * 60));
    assert_eq!(
        orig.num(tag::START),
        Some(date::start_of(19_723) + 15 * 60),
        "the original stays"
    );
}

#[test]
fn the_more_page_by_the_dpad() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    editing(&mut c, &cx, pim, &[]);
    for _ in 0..10 {
        c.event(Event::Key(Key::Down), &cx);
    }
    c.event(Event::Key(Key::Enter), &cx);
    assert!(c.edit.unwrap().more);
    // Down to the status, right to Away, down to Private and on.
    for _ in 0..3 {
        c.event(Event::Key(Key::Down), &cx);
    }
    c.event(Event::Key(Key::Right), &cx);
    assert_eq!(c.edit.unwrap().busy, 3);
    c.event(Event::Key(Key::Down), &cx);
    c.event(Event::Key(Key::Enter), &cx);
    assert!(c.edit.unwrap().private);
    c.event(Event::Key(Key::Down), &cx);
    assert_eq!(c.edit.unwrap().row, Some(4), "Copy reached");
}

#[test]
fn categories_in_use_are_offered_as_the_line_is_typed() {
    let pim = store();
    let cx = ctx(pim);
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for c in [&b"Business\nRed Category"[..], b"birthday", b"Business"] {
            s.put(
                Kind::Appointment,
                None,
                &[(tag::TITLE, b"x"), (tag::CATEGORIES, c)],
            )
            .unwrap();
        }
    }
    let mut c = opened(19_723);
    editing(&mut c, &cx, pim, &[]);
    pen(&mut c, &cx, more_key(true, false));
    pen(&mut c, &cx, M_CATS);
    c.event(Event::Char('B'), &cx);
    draw(&mut c, &cx);
    assert_eq!(
        c.suggestions(),
        [&b"Business"[..], b"birthday", b""],
        "once each, any case"
    );
    c.event(Event::Suggestion(0), &cx);
    c.event(Event::Char('r'), &cx);
    draw(&mut c, &cx);
    let e = c.edit.unwrap();
    assert_eq!(&e.cats[..e.cats_n], b"Business, r");
    assert_eq!(
        c.suggestions(),
        [&b"Red Category"[..], b"", b""],
        "not Business again"
    );
    c.event(Event::Suggestion(0), &cx);
    let e = c.edit.unwrap();
    assert_eq!(&e.cats[..e.cats_n], b"Business, Red Category, ");
}

#[test]
fn a_date_typed_in_the_search_goes_there() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.picked(menu::Pick::Action(2), &cx);
    for &ch in b"jan 25" {
        c.event(Event::Char(char::from(ch)), &cx);
    }
    draw(&mut c, &cx);
    assert_eq!(c.goto_day, Some(19_747));
    assert!(
        all_texts(&mut c, &cx)
            .iter()
            .any(|t| t.starts_with(b"Go to Thu ")),
        "the key names the day"
    );
    // A word too: a search, no key.
    c.event(Event::Char('x'), &cx);
    draw(&mut c, &cx);
    assert_eq!(c.goto_day, None);
    c.event(Event::Delete, &cx);
    draw(&mut c, &cx);
    // The key by the D-pad, under the field.
    c.event(Event::Done, &cx);
    assert_eq!((c.view, c.day), (View::Day, 19_747));
    assert_eq!(c.find_n, 0, "the line cleared");
    // And by its tap.
    c.picked(menu::Pick::Action(2), &cx);
    for &ch in b"tomorrow" {
        c.event(Event::Char(char::from(ch)), &cx);
    }
    draw(&mut c, &cx);
    c.event(
        Event::PenUp {
            x: GO_KEY.x + 10,
            y: GO_KEY.y + 10,
        },
        &cx,
    );
    assert_eq!((c.view, c.day), (View::Day, 19_724));
}

/// Windows Mobile's icons on an appointment: an alert, a repeat, a note,
/// attendees and private each marked on its row, and a plain one none;
/// the title is cut short of the marks.
#[test]
fn an_appointment_s_row_shows_its_alert_repeat_note_people_and_privacy() {
    use rp_pim::repeat::{Every, Rule};
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let at = (date::start_of(19_723) + 9 * 60).to_le_bytes();
        let rule = Rule {
            every: Every::Day,
            n: 1,
            days: 0,
            until: None,
            after: false,
        }
        .pack(19_723)
        .to_le_bytes();
        let one = 1u32.to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Everything"),
                (tag::START, &at),
                (tag::REPEAT, &rule),
                (tag::REMIND, &15u32.to_le_bytes()),
                (tag::NOTE, b"bring the plan"),
                (tag::KEEP, b"ATTENDEE;CN=Pat:mailto:pat@example.com"),
                (tag::PRIVATE, &one),
            ],
        )
        .unwrap();
        let at2 = (date::start_of(19_723) + 11 * 60).to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[(tag::TITLE, b"Plain"), (tag::START, &at2)],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.show(View::Agenda);
    draw(&mut c, &cx);
    let (list, n) = c.on(19_723);
    let find = |t: &[u8]| *list[..n].iter().find(|a| a.title.get() == t).unwrap();
    let all = find(b"Everything");
    assert_eq!(
        all.marks,
        MARK_ALERT | MARK_NOTE | MARK_PEOPLE | MARK_PRIVATE
    );
    assert!(all.repeats);
    assert_eq!(find(b"Plain").marks, 0);
    let mut f = Box::new(Frame::new());
    let none = [None; 5];
    assert_eq!(marks_draw(&mut f, &none, &all, 400, 10, DIM), 5 * 14);
    assert_eq!(marks_draw(&mut f, &none, &find(b"Plain"), 400, 10, DIM), 0);
    // Without pictures: runs only, inside each mark's 11 x 11, laid over
    // (tints).
    let mut g = Box::new(Frame::new());
    mark(&mut g, 100, 50, (&MARK_BELL, None), DIM);
    assert!(g.cmds().all(|cmd| match cmd {
        rp_app::Cmd::Tint { r, .. } =>
            r.x >= 100 && !r.is_empty() && r.right() <= 111 && r.y >= 50 && r.y < 61,
        _ => false,
    }));
    // The next day's occurrence carries them too.
    assert_eq!(c.on(19_724).0[0].marks, all.marks);
}

/// Windows Mobile's 5-day week: Saturday and Sunday folded to strips
/// wherever the week's start puts them, their room given to the weekdays,
/// the wide column the same width; a weekend day chosen opens wide.
#[test]
fn the_five_day_week_folds_the_weekend_and_keeps_the_lens() {
    for (lens, fold) in [(2u16, 0b110_0000u8), (3, 0b100_0001), (5, 0b110_0000)] {
        let plain = week_col(lens, lens, 0).1;
        assert_eq!(
            week_col(lens, lens, fold).1,
            plain,
            "the lens keeps its width"
        );
        let mut x = WEEK_X0;
        for i in 0..7 {
            let (cx0, w) = week_col(lens, i, fold);
            assert_eq!(cx0, x, "columns meet");
            x += w;
            let folded = fold & (1 << i) != 0 && i != lens;
            assert_eq!(w == WEEK_FOLD, folded, "column {i}");
            if !folded && i != lens {
                assert!(w > WEEK_SLIM, "a weekday wider than seven days' {w}");
            }
        }
        assert_eq!(
            x,
            WEEK_X0 + WIDE - 36 - (WIDE - 36 - 6 * WEEK_SLIM) + plain,
            "the week fills its width"
        );
    }
    // A meeting of many lanes in a strip stays a sliver, never a wrap.
    let a = Appt {
        day: 19_723,
        start: 9 * 60,
        len: 60,
        title: Text::EMPTY,
        place: Text::EMPTY,
        cal: 0,
        repeats: false,
        marks: 0,
        task: false,
        id: 1,
    };
    let many = [a; 8];
    for k in 0..8 {
        let r = week_block(&many, k, (0, 6, 0b110_0000), VIEW_TOP).unwrap();
        assert!(r.w >= 1 && r.w < 20, "{r:?}");
    }
    // The setting: Saturday and Sunday by the week's start.
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    assert_eq!(c.fold_for(true), 0);
    c.prefs[P_FIVE] = 1;
    assert_eq!(
        c.fold_for(true),
        0b100_0001,
        "Sunday first: columns 0 and 6"
    );
    assert_eq!(
        c.fold_for(false),
        0b110_0000,
        "Monday first: columns 5 and 6"
    );
    c.show(View::Week);
    let t = all_texts(&mut c, &cx);
    assert!(
        !t.iter().any(|w| w == b"S"),
        "no folded day's letter: {t:?}"
    );
}

/// Windows Mobile's category filter: the categories in use as chips on
/// the calendars' screen; lit ones show only what holds one of them (any
/// case), tasks too; the band says so while one is on; let go, all again.
#[test]
fn chosen_categories_show_only_their_appointments_and_the_band_says_so() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for (t, cats, h) in [
            (&b"Standup"[..], &b"Work"[..], 9u32),
            (b"Gym", b"Health\nPersonal", 11),
            (b"Lunch", b"", 13),
        ] {
            let at = (date::start_of(19_723) + h * 60).to_le_bytes();
            s.put(
                Kind::Appointment,
                None,
                &[(tag::TITLE, t), (tag::START, &at), (tag::CATEGORIES, cats)],
            )
            .unwrap();
        }
        let due = 19_723u32.to_le_bytes();
        s.put(
            Kind::Task,
            None,
            &[
                (tag::TITLE, b"Report"),
                (tag::DUE, &due),
                (tag::CATEGORIES, b"WORK"),
            ],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.view = View::Calendars;
    draw(&mut c, &cx);
    let chips: std::vec::Vec<_> = c.cat_chips[..c.n_cat_chips]
        .iter()
        .map(|(_, t)| t.get().to_vec())
        .collect();
    assert_eq!(
        chips,
        [b"Work".to_vec(), b"Health".to_vec(), b"Personal".to_vec()]
    );
    // Every chip on the page, and a D-pad target.
    for (r, _) in &c.cat_chips[..c.n_cat_chips] {
        assert!(r.bottom() <= c.cal_view.bottom(), "{r:?}");
        assert!(c.targets().any(|t| t == *r));
    }
    let titles = |c: &Calendar| {
        let (l, n) = c.on(19_723);
        l[..n]
            .iter()
            .map(|a| a.title.get().to_vec())
            .collect::<std::vec::Vec<_>>()
    };
    assert_eq!(titles(&c).len(), 4);
    let (work, ..) = c.cat_chips[0];
    tap(&mut c, &cx, work);
    draw(&mut c, &cx);
    let mut t = titles(&c);
    t.sort();
    assert_eq!(
        t,
        [b"Report".to_vec(), b"Standup".to_vec()],
        "Work, any case, tasks too"
    );
    assert!(
        all_texts(&mut c, &cx)
            .iter()
            .any(|w| w.windows(9).any(|x| x == b"Only Work"))
    );
    // Two lit: either one.
    let (personal, ..) = c.cat_chips[2];
    tap(&mut c, &cx, personal);
    draw(&mut c, &cx);
    assert_eq!(titles(&c).len(), 3);
    // Let go of both: all again, and no cue.
    tap(&mut c, &cx, work);
    tap(&mut c, &cx, personal);
    draw(&mut c, &cx);
    assert_eq!(titles(&c).len(), 4);
    assert!(
        !all_texts(&mut c, &cx)
            .iter()
            .any(|w| w.windows(4).any(|x| x == b"Only"))
    );
}

/// Windows Mobile's Year view: twelve months on one page, the busy days
/// lit (repeats on each day, tasks due); a day tapped opens in Day, a
/// month's name opens it in Month; reached from Month's name, the menu
/// and the Calendar button; it fits the frame's commands and the page.
#[test]
fn the_year_shows_its_busy_days_and_opens_a_day_or_a_month() {
    use rp_pim::repeat::{Every, Rule};
    let pim = store();
    // Thursday, January 25, 2024 (19_747), and every Monday from it.
    let jan25 = 19_747;
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let at = (date::start_of(jan25) + 9 * 60).to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[(tag::TITLE, b"Once"), (tag::START, &at)],
        )
        .unwrap();
        let mon = 19_744; // Monday, January 22
        let at = (date::start_of(mon) + 10 * 60).to_le_bytes();
        let rule = Rule {
            every: Every::Week,
            n: 1,
            days: 0,
            until: None,
            after: false,
        }
        .pack(mon)
        .to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Weekly"),
                (tag::START, &at),
                (tag::REPEAT, &rule),
            ],
        )
        .unwrap();
        let due = 19_801u32.to_le_bytes();
        s.put(
            Kind::Task,
            None,
            &[(tag::TITLE, b"Taxes"), (tag::DUE, &due)],
        )
        .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.show(View::Month);
    draw(&mut c, &cx);
    // Month's name opens the year.
    tap(&mut c, &cx, Rect::new(MARGIN + 4, VIEW_TOP + 4, 40, 20));
    assert_eq!(c.view, View::Year);
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    assert!(f.len() < 256, "{} commands", f.len());
    let y0 = 19_723;
    assert!(c.busy_on(y0, jan25) && c.busy_on(y0, 19_744) && c.busy_on(y0, 19_751));
    assert!(c.busy_on(y0, 19_801), "the task's due day (a Tuesday)");
    assert!(!c.busy_on(y0, 19_745) && !c.busy_on(y0, 19_740));
    // Mondays from January 22 to December 30 (50), the 25th, the task.
    let total: u32 = c.busy.iter().map(|b| b.count_ones()).sum();
    assert_eq!(total, 52);
    // Every tile on the page and a D-pad target.
    for m in 0..12 {
        let t = year_tile(m);
        assert!(t.bottom() <= BOTTOM && t.right() <= MARGIN + WIDE, "{t:?}");
        assert!(c.targets().any(|r| r == t));
    }
    // January 25 tapped: Day on it. Its cell: Monday first in the region's
    // week? The test's region starts on Sunday: January 1 is a Monday,
    // column 1; the 25th is cell 25 (row 3, column 4).
    let us = c.sunday(&cx);
    let (_, lead, _) = c.year_month(2024, 0, us);
    let k = 24 + lead;
    let cell = year_cell(year_tile(0), k % 7, k / 7);
    assert_eq!(
        c.year_day_at(cell.x + 3, cell.y + 3, us),
        Some((0, Some(jan25)))
    );
    tap(&mut c, &cx, cell);
    assert_eq!((c.view, c.day), (View::Day, jan25));
    // From the menu; March's name opens March on the 25th.
    c.show(View::Agenda);
    c.picked(menu::Pick::Action(4), &cx);
    assert_eq!(c.view, View::Year);
    let march = year_tile(2);
    tap(&mut c, &cx, Rect::new(march.x + 8, march.y + 4, 20, 14));
    assert_eq!(c.view, View::Month);
    assert_eq!(date::date_of(c.day).month, 3);
    assert_eq!(date::date_of(c.day).day, 25);
    // The Calendar button: Month, then Year, then Today's board; Back from
    // the year to Month.
    c.event(Event::Key(Key::App), &cx);
    assert_eq!(c.view, View::Year);
    c.event(Event::Key(Key::SoftLeft), &cx);
    assert_eq!(c.view, View::Month);
    c.event(Event::Key(Key::App), &cx);
    c.event(Event::Key(Key::App), &cx);
    assert_eq!(c.view, View::Home);
    // The D-pad walks the months and the centre opens one.
    c.event(Event::Key(Key::App), &cx);
    c.event(Event::Key(Key::App), &cx);
    c.event(Event::Key(Key::App), &cx);
    c.event(Event::Key(Key::App), &cx);
    c.event(Event::Key(Key::App), &cx);
    assert_eq!(c.view, View::Year);
    draw(&mut c, &cx);
    c.event(Event::Key(Key::Down), &cx);
    assert!(c.focus.rect().is_some());
    c.event(Event::Key(Key::Enter), &cx);
    assert_eq!(c.view, View::Month);
}

/// A year busy every other day still draws in the frame's room: its
/// weeks' busy days become spans, none dropped.
#[test]
fn a_year_busy_every_other_day_fits_the_frame() {
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for d in (19_723..19_723 + 366).step_by(2) {
            let at = (date::start_of(d) + 9 * 60).to_le_bytes();
            s.put(
                Kind::Appointment,
                None,
                &[(tag::TITLE, b"x"), (tag::START, &at)],
            )
            .unwrap();
        }
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    c.view = View::Year;
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    let total: u32 = c.busy.iter().map(|b| b.count_ones()).sum();
    assert_eq!(total, 183);
    assert!(f.len() < 256, "{} commands", f.len());
    // Every week with a busy day has its tint drawn.
    let lit = f
        .cmds()
        .filter(|c| matches!(c, rp_app::Cmd::Fill { color, .. } if *color == tint::CALENDAR))
        .count();
    assert!(lit >= 52, "{lit} spans");
}

/// Lunar dates (the international rule): off by default; chosen, the
/// agenda's day headers carry them and Month marks each lunar month's
/// first day and full moon; the calendars differ where their clocks do.
#[test]
fn lunar_dates_show_beside_the_days_in_the_calendar_chosen() {
    let pim = store();
    // Friday, February 9, 2024: the Chinese New Year is the 10th.
    let feb9 = 19_762;
    {
        let mut g = pim.borrow_mut();
        let at = (date::start_of(feb9 + 1) + 12 * 60).to_le_bytes();
        g.as_mut()
            .unwrap()
            .put(
                Kind::Appointment,
                None,
                &[(tag::TITLE, b"Dinner"), (tag::START, &at)],
            )
            .unwrap();
    }
    let cx = ctx(pim);
    let mut c = opened(feb9);
    assert_eq!(c.lunar(feb9), None, "not shown by default");
    c.prefs[P_LUNAR] = 1;
    let ny = c.lunar(feb9 + 1).unwrap();
    assert_eq!((ny.year, ny.month, ny.day, ny.leap), (2024, 1, 1, false));
    assert_eq!(
        Calendar::lunar_words(c.lunar(feb9).unwrap()).get(),
        b"12/30"
    );
    c.show(View::Agenda);
    let t = all_texts(&mut c, &cx);
    assert!(
        t.iter().any(|w| w.ends_with(b"\x80 1/1")),
        "the New Year's header: {:?}",
        t.iter()
            .map(|w| std::string::String::from_utf8_lossy(w))
            .collect::<std::vec::Vec<_>>()
    );
    c.show(View::Month);
    let t = all_texts(&mut c, &cx);
    assert!(t.iter().any(|w| w == b"1/1"), "the first day marked");
    assert!(t.iter().any(|w| w == b"1/15"), "the full moon marked");
    // A leap month's words; and Hanoi's clock, a month apart in 1985.
    c.lunar_months = [None; 3];
    let leap = c.lunar(19_438).unwrap(); // March 22, 2023: leap 2nd month
    assert_eq!(Calendar::lunar_words(leap).get(), b"L2/1");
    let jan21_1985 = 5_499;
    assert_ne!(c.lunar(jan21_1985).map(|l| l.month), Some(1));
    c.prefs[P_LUNAR] = 3;
    assert_eq!(c.lunar(jan21_1985).map(|l| (l.month, l.day)), Some((1, 1)));
}

/// R1011 (2026-12-23, photo: Agenda's foot tabs and its last card gone;
/// run today-0240: "frame 9512: full (256 commands), the rest dropped on
/// Program "Calendar": the shell's first 69, the program's 187 from
/// there"): Agenda with weekly stand-ups (a place, an alert, a repeat)
/// fits the program's share of the frame, not the whole frame.
#[test]
fn agenda_full_of_weekly_standups_fits_the_programs_share() {
    use rp_pim::repeat::{Every, Rule};
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let mut b = [0u8; 4 * rp_pim::remind::LEADS_MAX];
        let n = rp_pim::remind::pack(&[15], &mut b);
        for d in [19_723i32, 19_725] {
            let at = (date::start_of(d) + 8 * 60).to_le_bytes();
            let mins = 30u32.to_le_bytes();
            let rule = Rule {
                every: Every::Week,
                n: 1,
                days: 0,
                until: None,
                after: false,
            }
            .pack(d)
            .to_le_bytes();
            s.put(
                Kind::Appointment,
                None,
                &[
                    (tag::TITLE, b"Kit stand-up (New York)"),
                    (tag::PLACE, b"Video call"),
                    (tag::START, &at),
                    (tag::MINUTES, &mins),
                    (tag::REPEAT, &rule),
                    (tag::REMIND, &b[..n]),
                ],
            )
            .unwrap();
        }
    }
    let words = rp_app::Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
    let pics = Box::leak(Box::new(rp_app::Pics::new(
        block,
        &rp_app::kit::PIC_CLASSES,
    )));
    let cx = Ctx {
        pics: Some(pics),
        ..ctx(pim)
    };
    let mut c = opened(19_723);
    c.show(View::Agenda);
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut c, &mut f, &cx);
    // each card's bell and repeat one picture each
    let covers = f
        .cmds()
        .filter(|k| matches!(k, rp_app::Cmd::Cover { .. }))
        .count();
    assert!(covers >= 6, "{covers} marks as pictures");
    for k in f.cmds() {
        std::eprintln!("{:.90}", std::format!("{k:?}"));
    }
    // the shell's own commands come first (69-71 on the X51v)
    assert!(f.len() <= rp_draw::MAX_CMDS - 72, "{} commands", f.len());
}

/// R1011: each mark's coverage picture holds exactly its runs' pixels,
/// fully covered, and nothing else; drawn, it is one command.
#[test]
fn a_marks_picture_is_its_runs() {
    let words = rp_app::Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
    let pics = Box::leak(Box::new(rp_app::Pics::new(
        block,
        &rp_app::kit::PIC_CLASSES,
    )));
    for rows in MARKS {
        let p = mark_pic(pics, rows).expect("room for a mark");
        assert_eq!((p.w, p.h), (2, 11));
        pics.read(p, |px| {
            for (k, &bits) in rows.iter().enumerate() {
                for col in 0..16usize {
                    let i = col % 8;
                    let shift = 8 * (i / 2) + if i % 2 == 0 { 4 } else { 0 };
                    let cover = (px[k * 2 + col / 8] >> shift) & 0xF;
                    let on = col < 11 && bits & (1 << (10 - col)) != 0;
                    assert_eq!(cover, if on { 0xF } else { 0 }, "row {k} col {col}");
                }
            }
        })
        .expect("readable");
        let mut f = Box::new(Frame::new());
        mark(&mut f, 100, 50, (rows, Some(p)), DIM);
        assert_eq!(f.len(), 1);
    }
}

/// Puts an appointment of `mins` minutes (0: all day) at `minute`.
fn put_at(s: &mut Store<'static>, day: i32, minute: u32, mins: u32, title: &[u8], rule: u32) {
    let at = (date::start_of(day) + minute).to_le_bytes();
    let mins = mins.to_le_bytes();
    let rule = rule.to_le_bytes();
    let one = 1u32.to_le_bytes();
    let mut t = std::vec![(tag::TITLE, title), (tag::START, &at[..])];
    if mins == [0; 4] {
        t.push((tag::ALL_DAY, &one));
    } else {
        t.push((tag::MINUTES, &mins));
    }
    if rule != [0; 4] {
        t.push((tag::REPEAT, &rule));
    }
    s.put(Kind::Appointment, None, &t).unwrap();
}

/// Appointments that repeat every day no longer push the rest out of the
/// views (two of them filled the window's 96 places; the dentist came
/// after them and was in no view).
#[test]
fn daily_appointments_leave_room_for_the_others() {
    use rp_pim::repeat::{Every, Rule};
    let pim = store();
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        let daily = Rule {
            every: Every::Day,
            n: 1,
            days: 0,
            until: None,
            after: false,
        }
        .pack(19_700);
        for m in [540, 600, 660, 720, 780] {
            put_at(s, 19_700, m, 30, b"Every day", daily);
        }
        put_at(s, 19_730, 900, 60, b"Dentist", 0);
    }
    let cx = ctx(pim);
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    let (list, n) = c.on(19_730);
    assert_eq!(n, 6);
    assert_eq!(list[5].title.get(), b"Dentist");
    assert_eq!((list[0].day, list[0].start), (19_730, 540));
}

/// Day view on a long, full day: everything is on the page and answers a
/// tap (an evening appointment was left out, "Free until later" in its
/// place, and all-day rows ran off the page).
#[test]
fn a_long_day_keeps_every_appointment_on_the_page() {
    let pim = store();
    let day = 19_723;
    {
        let mut g = pim.borrow_mut();
        let s = g.as_mut().unwrap();
        for _ in 0..9 {
            put_at(s, day, 0, 0, b"All day", 0);
        }
        for h in [5, 6, 9, 12, 17, 22] {
            put_at(s, day, h * 60, 60, b"One hour", 0);
        }
        put_at(s, day, 23 * 60 + 30, 90, b"Past midnight", 0);
    }
    let cx = ctx(pim);
    let mut c = opened(day);
    c.show(View::Day);
    draw(&mut c, &cx);
    let (list, n) = c.on(day);
    assert_eq!(n, 16);
    for a in &list[..n] {
        let r = c.hits.find(Hit::Appt(a.id, day)).expect("on the page");
        assert!(r.h >= 26 && r.w >= 60, "{r:?}");
        assert!(r.bottom() <= BOTTOM, "{r:?}");
    }
    // in the day's order, one under the other
    let tops: std::vec::Vec<u16> = list[9..15]
        .iter()
        .map(|a| c.hits.find(Hit::Appt(a.id, day)).unwrap().y)
        .collect();
    assert!(tops.is_sorted(), "{tops:?}");
}

/// Hours that fit keep the even rows they always had.
#[test]
fn the_day_s_hours_fold_only_when_they_must() {
    let even = HourRows::of(8, 18, 100, 600, |_| false);
    assert_eq!((even.y(8 * 60), even.y(18 * 60)), (100, 600));
    assert_eq!(even.y(8 * 60 + 30), 125);
    let long = HourRows::of(0, 24, 100, 500, |h| !(2..=21).contains(&h));
    assert_eq!(long.y(3 * 60) - long.y(2 * 60), 12);
    assert!(long.y(60) - long.y(0) >= 30);
    assert!(long.y(24 * 60) <= 500);
}

/// Below zero keeps its minus (-5 read as 5).
#[test]
fn a_temperature_below_zero_shows_its_minus() {
    let mut b = Buf::<16>::new();
    b.deg(-5).s(b"/").deg(12).s(b"/").deg(0);
    assert_eq!(b.get(), b"-5/12/0");
}

/// Every setting changes by the stylus and by the D-pad alone, and is
/// still so when Calendar opens again.
#[test]
fn every_setting_by_stylus_and_dpad_survives_a_new_opening() {
    for dpad in [false, true] {
        let pim = store();
        let cx = ctx(pim);
        let mut c = opened(19_723);
        draw(&mut c, &cx);
        c.show_settings();
        draw(&mut c, &cx);
        let before = c.prefs;
        for k in 0..SETTINGS.len() {
            if dpad {
                c.event(Event::Key(Key::Down), &cx);
                draw(&mut c, &cx);
                c.event(Event::Key(Key::Enter), &cx);
            } else {
                // (the D-pad brings the row into the window, the pen taps)
                while c.set_focus != Some(k) {
                    c.event(Event::Key(Key::Down), &cx);
                }
                draw(&mut c, &cx);
                let r = c.set_rows[k];
                let (x, y) = (r.x + 4, r.y + 4);
                c.event(Event::PenDown { x, y }, &cx);
                c.event(Event::PenUp { x, y }, &cx);
            }
            assert_ne!(c.prefs[k], before[k], "{k} (D-pad {dpad})");
            draw(&mut c, &cx);
        }
        let mut again = opened(19_723);
        draw(&mut again, &cx);
        assert_eq!(again.prefs, c.prefs);
    }
}

/// Quick add typed and kept: opened by its softkey, Done adds it, and it
/// is there for the next opening; the menu's Today brings the day back.
#[test]
fn a_typed_line_is_added_and_the_menu_goes_back_to_today() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    draw(&mut c, &cx);
    c.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(c.view, View::New);
    for b in b"Lunch tomorrow at noon" {
        c.event(Event::Char(char::from(*b)), &cx);
    }
    draw(&mut c, &cx);
    c.event(Event::Done, &cx);
    let mut again = opened(19_723);
    draw(&mut again, &cx);
    let (list, n) = again.on(19_724);
    assert_eq!((n, list[0].start), (1, 12 * 60));
    assert_eq!(list[0].title.get(), b"Lunch");
    again.day = 19_730;
    again.picked(menu::Pick::Action(0), &cx);
    assert_eq!(again.day, cx.now.day);
}

/// Notes until not one more goes in: then nothing does.
fn fill(pim: &core::cell::RefCell<Option<Store<'static>>>) -> u32 {
    let mut g = pim.borrow_mut();
    let s = g.as_mut().unwrap();
    let mut last = 0;
    for len in [2_000, 200, 1] {
        while let Ok(id) = s.put(Kind::Note, None, &[(tag::TEXT, &[b'x'; 2_000][..len])]) {
            last = if len == 2_000 { id } else { last };
        }
    }
    last
}

/// A full store said in the sheet, the words kept to add once there is room.
#[test]
fn a_full_store_says_so_and_keeps_the_line() {
    let pim = store();
    let cx = ctx(pim);
    let big = fill(pim);
    let mut c = opened(19_723);
    c.view = View::New;
    for &ch in b"Lunch at noon" {
        c.event(Event::Char(char::from(ch)), &cx);
    }
    assert!(!c.add_typed(&cx));
    assert_eq!(
        (c.line_n, c.refused),
        (13, (13, &b"Not added: no room, remove some first"[..]))
    );
    draw(&mut c, &cx);
    pim.borrow_mut().as_mut().unwrap().remove(big).unwrap();
    assert!(c.add_typed(&cx));
    assert_eq!((c.line_n, c.refused.1), (0, &b""[..]));
}

/// ADR-0045 rule 7: File Explorer's file alone on the import's page, and
/// nothing added till it is tapped.
#[test]
fn a_file_handed_over_waits_on_the_import_page() {
    let pim = store();
    let cx = ctx(pim);
    let mut c = opened(19_723);
    assert!(c.reopen(rp_app::INTENT_FILE));
    draw(&mut c, &cx);
    let ask = c.card_ask().expect("the handed file asked");
    assert_eq!(
        (ask.what, ask.arg.get()),
        (&b"CARDFILES"[..], &b"ics handed"[..])
    );
    c.net_answer(true, b"255|WORK.ICS\n", &cx);
    assert!(c.net_ask().is_none(), "the PC isn't asked");
    draw(&mut c, &cx);
    let row = c.io_row(0).expect("a row");
    tap(&mut c, &cx, row);
    let ask = c.card_ask().expect("the file asked");
    assert_eq!(
        (ask.what, ask.arg.get()),
        (&b"CARDFILE"[..], &b"255 ics"[..])
    );
    c.net_answer(true, FILE, &cx);
    assert_eq!(c.status_text.get(), b"Imported 2 appointments");
}
