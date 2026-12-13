//! The ring's pages driven as the D-pad, the stylus and a finger drive
//! them (the owner's rule of 2026-12-03: every screen by both), turned by
//! swipe, softkey and D-pad, their card questions asked and answered, and
//! the agenda read from the one store.

extern crate std;

use super::*;
use rp_app::{Fonts, Look, Now, PanelArt, Pics, Shapes};
use rp_draw::{Font, Image};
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
};

type Pim = core::cell::RefCell<Option<rp_pim::store::Store<'static>>>;

fn ctx_full(
    ms: u32,
    pics: Option<&'static Pics<'static>>,
    pim: Option<&'static Pim>,
) -> Ctx<'static> {
    Ctx {
        fonts: &FONTS,
        look: &LOOK,
        now: Now {
            day: 19_723,
            minute: 9 * 60,
        },
        pics,
        forecast: &[],
        us: true,
        clock12: true,
        utc_offset: 0,
        shapes: Box::leak(Box::new(Shapes::new())),
        clip: Box::leak(Box::new(core::cell::RefCell::new(Text::EMPTY))),
        pim,
        ms,
    }
}

fn ctx(ms: u32) -> Ctx<'static> {
    ctx_full(ms, None, None)
}

fn pics() -> &'static Pics<'static> {
    let words = Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
    Box::leak(Box::new(Pics::new(block, &rp_app::kit::PIC_CLASSES)))
}

fn on(page: u8) -> Box<Pages> {
    let mut p = Box::new(Pages::opened(System::DEFAULT, rp_app::INTENT_PAGE + page));
    draw(&mut p);
    p
}

fn draw(p: &mut Pages) -> Box<Frame> {
    draw_in(p, &ctx(0))
}

fn draw_in(p: &mut Pages, cx: &Ctx) -> Box<Frame> {
    let mut f = Box::new(Frame::new());
    p.draw(&mut f, cx);
    f
}

fn key(p: &mut Pages, k: Key) -> Reply {
    let r = p.event(Event::Key(k), &ctx(0));
    draw(p);
    r
}

fn tap(p: &mut Pages, x: u16, y: u16) -> Reply {
    draw(p);
    p.event(Event::PenDown { x, y }, &ctx(0));
    let r = p.event(Event::PenUp { x, y }, &ctx(10));
    draw(p);
    r
}

fn tap_on(p: &mut Pages, h: Hit) -> Reply {
    // Below the screen: the list dragged up, as a user does.
    for _ in 0..6 {
        draw(p);
        if p.spot(h).is_some() {
            break;
        }
        p.event(Event::PenDown { x: 240, y: 500 }, &ctx(0));
        p.event(Event::PenMove { x: 240, y: 400 }, &ctx(30));
        p.event(Event::PenMove { x: 240, y: 300 }, &ctx(60));
        p.event(Event::PenUp { x: 240, y: 300 }, &ctx(90));
    }
    draw(p);
    let r = p
        .spot(h)
        .unwrap_or_else(|| panic!("{h:?} not on the screen"));
    tap(p, r.x + r.w / 2, r.y + r.h / 2)
}

fn swipe(p: &mut Pages, x0: u16, x1: u16) -> Reply {
    let y = 300;
    p.event(Event::PenDown { x: x0, y }, &ctx(0));
    let mid = (x0 + x1) / 2;
    p.event(Event::PenMove { x: mid, y: y + 3 }, &ctx(20));
    p.event(Event::PenMove { x: x1, y: y + 5 }, &ctx(40));
    let r = p.event(Event::PenUp { x: x1, y: y + 5 }, &ctx(60));
    draw(p);
    r
}

fn texts(f: &Frame) -> Vec<Vec<u8>> {
    f.cmds()
        .filter_map(|c| match c {
            Cmd::Text { text, .. } => Some(f.text_of(*text).to_vec()),
            _ => None,
        })
        .collect()
}

#[test]
fn an_opening_names_its_page_and_anything_else_is_games() {
    for k in 0..PAGES.len() as u8 {
        assert_eq!(on(k).page(), k);
    }
    assert_eq!(Pages::opened(System::DEFAULT, 0).page(), GAMES);
    assert_eq!(
        Pages::opened(System::DEFAULT, rp_app::INTENT_PAGE + 9).page(),
        GAMES
    );
}

#[test]
fn the_softkeys_name_the_pages_beside_and_turn_to_them_today_past_the_ends() {
    let mut p = on(GAMES);
    assert_eq!(p.softkeys(), ("Today", "Applications"));
    assert_eq!(key(&mut p, Key::SoftRight), Reply::Redraw);
    assert_eq!(p.page(), APPLICATIONS);
    assert_eq!(p.title(), "Applications");
    assert_eq!(key(&mut p, Key::SoftLeft), Reply::Redraw);
    assert_eq!(key(&mut p, Key::SoftLeft), Reply::Close);
    let mut p = on(SYSTEM);
    assert_eq!(p.softkeys(), ("Agenda", "Today"));
    assert_eq!(key(&mut p, Key::SoftRight), Reply::Close);
}

/// R701 (the owner, kit os-0018: a swipe on a page "doesnt bring you to
/// carousel view, it just goes to the next page"): a swipe lifts the
/// carousel with the page beside in the glow, Today's way; a short one
/// does nothing.
#[test]
fn a_swipe_lifts_the_carousel_on_the_page_beside_and_a_short_one_does_nothing() {
    let card = |page: u8| Reply::Open(Place::Ring(page + 1));
    let mut p = on(MUSIC);
    assert_eq!(
        swipe(&mut p, 400, 200),
        card(VIDEOS),
        "a swipe left: the page on the right"
    );
    assert_eq!(swipe(&mut p, 100, 300), card(MUSIC - 1));
    assert_eq!(p.page(), MUSIC, "the page itself unturned");
    assert_eq!(
        swipe(&mut p, 300, 260),
        Reply::Redraw,
        "under the swipe's distance"
    );
    let mut p = on(GAMES);
    assert_eq!(
        swipe(&mut p, 100, 300),
        Reply::Open(Place::Ring(0)),
        "Today is left of Games"
    );
    let mut p = on(SYSTEM);
    assert_eq!(
        swipe(&mut p, 400, 200),
        Reply::Open(Place::Ring(0)),
        "Today is right of System"
    );
}

#[test]
fn a_swipe_is_never_a_tap_on_what_it_started_on() {
    let mut p = on(APPLICATIONS);
    let r = p.spot(Hit::Program(0)).unwrap();
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    p.event(Event::PenDown { x, y }, &ctx(0));
    p.event(Event::PenMove { x: x + 40, y }, &ctx(20));
    let out = p.event(Event::PenUp { x: x + 40, y }, &ctx(40));
    assert_eq!(out, Reply::Redraw);
    assert_eq!(p.page(), APPLICATIONS);
}

/// Every target a page draws, walked by the D-pad from nothing focused:
/// each must be reached (no dead control), and the page must stay put
/// except at a side's last.
fn reached_by_d_pad(page: u8) {
    let p = on(page);
    let all: Vec<Hit> = {
        let mut v: Vec<Hit> = p
            .spots
            .rects()
            .filter_map(|r| p.spots.at(r.x + r.w / 2, r.y + r.h / 2))
            .collect();
        v.dedup();
        v
    };
    let mut seen = Vec::new();
    // Breadth first over the focus states, the D-pad's four ways.
    let mut todo = vec![None::<Hit>];
    while let Some(from) = todo.pop() {
        for k in [Key::Down, Key::Right, Key::Up, Key::Left] {
            let mut q = on(page);
            q.fsel = from;
            if let Some(h) = from
                && let Some(r) = q.spots.find(h)
            {
                q.list
                    .show(i32::from(r.y), i32::from(r.h), i32::from(VIEW.h));
            }
            draw(&mut q);
            let _ = key(&mut q, k);
            if q.page() != page {
                continue;
            }
            if let Some(h) = q.focus()
                && !seen.contains(&h)
            {
                seen.push(h);
                todo.push(Some(h));
            }
        }
    }
    for h in all {
        assert!(
            seen.contains(&h),
            "page {page}: {h:?} not reached by the D-pad"
        );
    }
}

#[test]
fn every_page_s_every_target_is_reached_by_the_d_pad() {
    for page in 0..PAGES.len() as u8 {
        reached_by_d_pad(page);
    }
}

#[test]
fn the_d_pad_past_a_side_turns_straight_to_the_card_beside() {
    let mut p = on(GAMES);
    assert_eq!(key(&mut p, Key::Down), Reply::Redraw);
    assert_eq!(p.focus(), Some(Hit::Play));
    // Nothing right of Play: straight to the card on the right (R730, the
    // owner 2026-12-11; the stylus's swipe keeps the carousel, R701).
    assert_eq!(key(&mut p, Key::Right), Reply::Redraw);
    assert_eq!(p.page(), APPLICATIONS);
    // Past the first card's left: Today.
    let mut p = on(GAMES);
    assert_eq!(key(&mut p, Key::Down), Reply::Redraw);
    assert_eq!(key(&mut p, Key::Left), Reply::Close);
    let mut p = on(GAMES);
    // The softkeys still turn straight to the page they name.
    assert_eq!(key(&mut p, Key::SoftRight), Reply::Redraw);
    assert_eq!(p.page(), APPLICATIONS);
}

#[test]
fn play_starts_the_game_and_its_tile_too() {
    let mut p = on(GAMES);
    key(&mut p, Key::Down);
    assert_eq!(key(&mut p, Key::Enter), Reply::Open(Place::Game(0)));
    let mut p = on(GAMES);
    assert_eq!(tap_on(&mut p, Hit::Game(0)), Reply::Open(Place::Game(0)));
    assert!(matches!(
        tap_on(&mut p, Hit::AddGame),
        Reply::Open(Place::NotYet(_))
    ));
}

#[test]
fn every_program_opens_where_it_says() {
    let mut p = on(APPLICATIONS);
    assert_eq!(tap_on(&mut p, Hit::Program(0)), Reply::Open(Place::App(0)));
    assert_eq!(tap_on(&mut p, Hit::Program(3)), Reply::Open(Place::Weather));
    // A page's program turns to its page.
    for (k, (_, _, go)) in PROGRAMS.iter().enumerate() {
        let mut p = on(APPLICATIONS);
        let h = Hit::Program(k as u8);
        let r = p.spots.find(h).unwrap();
        p.list
            .show(i32::from(r.y), i32::from(r.h), i32::from(VIEW.h));
        draw(&mut p);
        let out = tap_on(&mut p, h);
        match go {
            Go::Place(pl) => assert_eq!(out, Reply::Open(*pl)),
            Go::Page(pg) => {
                assert_eq!(out, Reply::Redraw);
                assert_eq!(p.page(), *pg);
            }
        }
    }
}

#[test]
fn a_page_taller_than_its_window_scrolls_and_the_d_pad_brings_its_last_in() {
    let mut p = on(APPLICATIONS);
    assert!(p.tall > VIEW.h, "Applications is taller than its window");
    let last = Hit::Program(PROGRAMS.len() as u8 - 1);
    assert!(
        p.spot(last).is_none_or(|r| r.h < 92),
        "the last row starts cut by the window"
    );
    for _ in 0..8 {
        key(&mut p, Key::Down);
    }
    assert!(p.list.offset() > 0);
    // The pen drags the page 1:1.
    let mut p = on(APPLICATIONS);
    p.event(Event::PenDown { x: 240, y: 500 }, &ctx(0));
    p.event(Event::PenMove { x: 240, y: 440 }, &ctx(30));
    p.event(Event::PenMove { x: 240, y: 400 }, &ctx(60));
    assert!(p.list.offset() > 0);
}

#[test]
fn the_icons_come_from_the_card_s_48s_first_then_the_page_s_files() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = on(MUSIC);
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPACK"[..], &b"DKI48"[..]));
    assert!(p.card_ask().is_none(), "one question at a time");
    let mut file = Vec::new();
    for i in 0..ICONS {
        for _ in 0..48 * 48 {
            file.extend_from_slice(&(0xFF00_0000u32 | i as u32).to_le_bytes());
        }
    }
    p.net_answer(true, &file, &cx);
    assert!(
        p.icons
            .iter()
            .enumerate()
            .all(|(i, pic)| pic.is_some() == wanted(i as u8))
    );
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDFILES"[..], &b"mus"[..]));
    p.net_answer(true, b"0|Blue Monday.mp3\n1|Violator.mp3\n", &cx);
    let f = draw_in(&mut p, &cx);
    assert!(texts(&f).contains(&b"Blue Monday.mp3".to_vec()));
    // The OS's player is asked how it is (R708): nothing plays yet.
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"state"[..]));
    p.net_answer(true, b"S\n", &cx);
    assert!(p.card_ask().is_none(), "nothing more on Music");
    let f = draw_in(&mut p, &cx);
    assert!(texts(&f).contains(&b"Nothing playing".to_vec()));
    // A song tapped is the player's word; its answer names the song and
    // turns Play into Pause.
    assert!(matches!(tap_on(&mut p, Hit::File(1)), Reply::Redraw));
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"1"[..]));
    p.net_answer(true, b"P 1 0 0\n", &cx);
    let f = draw_in(&mut p, &cx);
    let t = texts(&f);
    assert!(t.contains(&b"Playing".to_vec()) && t.contains(&b"Pause".to_vec()));
    assert_eq!(
        t.iter().filter(|w| *w == b"Violator.mp3").count(),
        2,
        "the card and the list"
    );
    // Pause, then back to the first song; back again stays in the list.
    tap_on(&mut p, Hit::Player(1));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"pause");
    p.net_answer(true, b"H 1 12 80\n", &cx);
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"Paused".to_vec()));
    tap_on(&mut p, Hit::Player(0));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"0");
    p.net_answer(true, b"P 0 0 0\n", &cx);
    tap_on(&mut p, Hit::Player(0));
    assert!(p.card_ask().is_none(), "no song before the first");
    tap_on(&mut p, Hit::Player(2));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"1");
    p.net_answer(true, b"P 1 0 0\n", &cx);
    tap_on(&mut p, Hit::Player(2));
    assert!(p.card_ask().is_none(), "no song after the last");
    // The player gone (no card): nothing plays, said plainly.
    tap_on(&mut p, Hit::File(0));
    p.card_ask().unwrap();
    p.net_answer(false, b"", &cx);
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"Nothing playing".to_vec()));
}

#[test]
fn a_card_that_cant_be_read_says_so_and_is_not_asked_again() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = on(VIDEOS);
    p.card_ask();
    p.net_answer(false, b"no card", &cx);
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"vid");
    p.net_answer(false, b"no card", &cx);
    assert!(p.card_ask().is_none());
    let f = draw_in(&mut p, &cx);
    assert!(texts(&f).contains(&b"The card can't be read".to_vec()));
}

#[test]
fn a_picture_chosen_becomes_the_wallpaper() {
    let mut p = on(PICTURES);
    p.take_list(2, b"0|a.jpg\n1|b.jpg\n2|c.jpg\n");
    draw(&mut p);
    assert_eq!(
        tap_on(&mut p, Hit::MakeWallpaper),
        Reply::Nothing,
        "none chosen yet"
    );
    assert_eq!(p.change(), None);
    tap_on(&mut p, Hit::Picture(2));
    tap_on(&mut p, Hit::MakeWallpaper);
    assert_eq!(p.change(), Some(Change::OwnWallpaper(2)));
    // By the D-pad: a picture, Enter, up to the key, Enter.
    let mut p = on(PICTURES);
    p.take_list(2, b"0|a.jpg\n1|b.jpg\n");
    draw(&mut p);
    key(&mut p, Key::Down);
    key(&mut p, Key::Down);
    assert_eq!(p.focus(), Some(Hit::Picture(0)));
    key(&mut p, Key::Enter);
    key(&mut p, Key::Up);
    assert_eq!(p.focus(), Some(Hit::MakeWallpaper));
    key(&mut p, Key::Enter);
    assert_eq!(p.change(), Some(Change::OwnWallpaper(0)));
}

#[test]
fn the_pictures_are_read_a_piece_at_a_time_into_thumbnails() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = on(PICTURES);
    p.icons_got = Got::Yes;
    p.take_list(2, b"0|a.jpg\n");
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDFILE"[..], &b"0 pic 0"[..]));
    // Not a JPEG: that picture fails and is not asked again.
    let mut body = 8u32.to_le_bytes().to_vec();
    body.extend_from_slice(b"notjpeg!");
    p.net_answer(true, &body, &cx);
    assert!(p.card_ask().is_none());
    assert_eq!(p.thumbs[0], Thumb::Failed);
}

#[test]
fn the_agenda_reads_today_and_the_tasks_due_from_the_store() {
    use rp_pim::store::{Kind, Store, tag};
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let day = 19_723;
    let at = |m: u32| (rp_pim::date::start_of(day) + m).to_le_bytes();
    let (a, b) = (at(10 * 60 + 30), at(13 * 60));
    let len = 60u32.to_le_bytes();
    s.put(
        Kind::Appointment,
        None,
        &[
            (tag::TITLE, b"Dentist"),
            (tag::START, &a),
            (tag::MINUTES, &len),
        ],
    )
    .unwrap();
    s.put(
        Kind::Appointment,
        None,
        &[
            (tag::TITLE, b"Lunch with Sam"),
            (tag::START, &b),
            (tag::MINUTES, &len),
        ],
    )
    .unwrap();
    let due = (day as u32).to_le_bytes();
    s.put(
        Kind::Task,
        None,
        &[(tag::TITLE, b"Renew library books"), (tag::DUE, &due)],
    )
    .unwrap();
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(pim));
    let mut p = on(AGENDA);
    let f = draw_in(&mut p, &cx);
    let t = texts(&f);
    for w in [
        &b"Dentist"[..],
        b"Lunch with Sam",
        b"Renew library books",
        b"Next: Dentist at 10:30 AM",
    ] {
        assert!(
            t.contains(&w.to_vec()),
            "{:?} missing",
            core::str::from_utf8(w)
        );
    }
    for (h, to) in [
        (Hit::Event(0), Place::App(0)),
        (Hit::Task(0), Place::App(2)),
    ] {
        let r = p.spot(h).unwrap();
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        p.event(Event::PenDown { x, y }, &cx);
        assert_eq!(p.event(Event::PenUp { x, y }, &cx), Reply::Open(to));
        draw_in(&mut p, &cx);
    }
}

#[test]
fn the_agenda_without_a_store_says_it_is_coming() {
    let mut p = on(AGENDA);
    let f = draw(&mut p);
    assert!(texts(&f).contains(&b"Calendar loading".to_vec()));
}

#[test]
fn system_keeps_its_status_keys_and_one_key_into_settings() {
    // One Settings (the owner's pick A for R586, 2026-12-07): the look,
    // motion, glass and desktop live in Settings' home; System keeps its
    // status keys and All settings.
    let mut p = on(SYSTEM);
    assert!(matches!(
        tap_on(&mut p, Hit::Status(0)),
        Reply::Open(Place::NotYet(_))
    ));
    let mut p = on(SYSTEM);
    assert_eq!(tap_on(&mut p, Hit::Settings), Reply::Open(Place::App(5)));
    // Wi-Fi and Bluetooth open Wireless (its Bluetooth page for the
    // second); the SCREEN rows open Settings, where they change.
    let mut p = on(SYSTEM);
    assert_eq!(
        tap_on(&mut p, Hit::Status(1)),
        Reply::Open(Place::App(rp_app::system::WIRELESS))
    );
    let mut p = on(SYSTEM);
    assert_eq!(
        tap_on(&mut p, Hit::Status(2)),
        Reply::Open(Place::Bluetooth)
    );
    for k in 0..3 {
        let mut p = on(SYSTEM);
        assert_eq!(tap_on(&mut p, Hit::Screen(k)), Reply::Open(Place::App(5)));
    }
    // By the D-pad too: Down from the status keys, Enter.
    let mut p = on(SYSTEM);
    for _ in 0..12 {
        p.event(Event::Key(Key::Down), &ctx(0));
        draw(&mut p);
        if p.fsel == Some(Hit::Settings) {
            break;
        }
    }
    assert_eq!(p.fsel, Some(Hit::Settings));
    assert_eq!(
        p.event(Event::Key(Key::Enter), &ctx(0)),
        Reply::Open(Place::App(5))
    );
}

#[test]
fn the_page_dots_go_to_any_page_and_the_first_to_today() {
    let mut p = on(GAMES);
    assert_eq!(tap_on(&mut p, Hit::Dot(5)), Reply::Redraw);
    assert_eq!(p.page(), PICTURES);
    assert_eq!(tap_on(&mut p, Hit::Dot(0)), Reply::Close);
}

#[test]
fn nothing_drawn_leaves_the_window() {
    // Every page at rest and scrolled to its end: no command outside the
    // screen, the title band and the window's rows drawn where they are.
    for page in 0..PAGES.len() as u8 {
        let mut p = on(page);
        p.take_list(0, b"0|x.mp3\n");
        p.take_list(1, b"0|y.mp4\n");
        p.take_list(2, b"0|z.jpg\n1|w.jpg\n");
        for _ in 0..2 {
            let f = draw(&mut p);
            assert!(!f.overflowed(), "page {page}: the frame overflowed");
            p.list.show(i32::from(p.tall), 0, i32::from(VIEW.h));
        }
    }
}

/// R682: System's Wi-Fi and Bluetooth tiles and Games' ready card read
/// the radios live: the network joined, the devices connected, the
/// controller and the headset by name; a row opens Bluetooth.
#[test]
fn system_and_games_show_the_radios_as_they_are() {
    use rp_app::radio::{Kind, Note};
    let name = |s: &[u8]| {
        let mut n = [0u8; 32];
        n[..s.len()].copy_from_slice(s);
        (n, s.len() as u8)
    };
    let mut p = on(SYSTEM);
    let t = texts(&draw(&mut p));
    assert!(
        t.iter().filter(|s| s.as_slice() == b"OFF").count() >= 2,
        "both off at first"
    );
    let cx = ctx(0);
    p.radio(
        Note::Radios {
            wifi: true,
            bt: true,
        },
        &cx,
    );
    let (n, len) = name(b"Home");
    assert_eq!(
        p.radio(
            Note::WifiJoined {
                name: n,
                len,
                addr: [192, 168, 1, 9]
            },
            &cx
        ),
        Reply::Redraw
    );
    for (id, s, kind) in [
        (0x80, &b"Pad"[..], Kind::Controller),
        (0x81, b"A50", Kind::Headset),
    ] {
        let (n, len) = name(s);
        p.radio(
            Note::Found {
                id,
                name: n,
                len,
                kind,
                paired: true,
                connected: true,
            },
            &cx,
        );
    }
    let t = texts(&draw(&mut p));
    assert!(t.iter().any(|s| s.as_slice() == b"Home"), "{t:?}");
    assert!(t.iter().any(|s| s.as_slice() == b"2 DEVICES"), "{t:?}");
    let mut g = on(GAMES);
    g.air = p.air;
    let t = texts(&draw(&mut g));
    assert!(t.iter().any(|s| s.as_slice() == b"Pad"), "{t:?}");
    assert!(t.iter().any(|s| s.as_slice() == b"A50"), "{t:?}");
    assert!(matches!(
        tap_on(&mut g, Hit::Ready(0)),
        Reply::Open(Place::Bluetooth)
    ));
}
