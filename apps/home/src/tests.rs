//! The ring's pages driven as the D-pad, the stylus and a finger drive
//! them (the owner's rule of 2026-12-03: every screen by both), turned by
//! swipe, softkey and D-pad, their card questions asked and answered, and
//! the agenda read from the one store.

extern crate std;

use super::*;
use rp_app::{Fonts, Look, Now, PanelArt, Pics, Shapes};
use rp_draw::{Font, Image};
use std::boxed::Box;
use std::format;
use std::string::ToString;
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
    // The black-glass art not on this test's card (its own test reads it).
    p.m.art = [Thumb::Failed; super::ART.len()];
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
        // the list settled (a fling or the spring back past an end), as
        // a user's eye waits before the tap
        for t in 1..200 {
            if p.event(Event::Tick, &ctx(90 + t * 16)) != Reply::Animate {
                break;
            }
        }
    }
    draw(p);
    let r = p
        .spot(h)
        .unwrap_or_else(|| panic!("{h:?} not on the screen"));
    tap(p, r.x + r.w / 2, r.y + r.h / 2)
}

fn swipe(p: &mut Pages, x0: u16, x1: u16) -> Reply {
    swipe_at(p, x0, x1, 300)
}

/// A swipe along row `y` (System's row 300 is its volume slider, which a
/// sideways drag moves: R764).
fn swipe_at(p: &mut Pages, x0: u16, x1: u16, y: u16) -> Reply {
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
        swipe_at(&mut p, 400, 200, 450),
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
        let mut v: Vec<Hit> =
            p.s.spots
                .rects()
                .filter_map(|r| p.s.spots.at(r.x + r.w / 2, r.y + r.h / 2))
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
            q.s.fsel = from;
            if let Some(h) = from
                && let Some(r) = q.s.spots.find(h)
            {
                q.s.list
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
        let r = p.s.spots.find(h).unwrap();
        p.s.list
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
    assert!(p.s.tall > VIEW.h, "Applications is taller than its window");
    let last = Hit::Program(PROGRAMS.len() as u8 - 1);
    assert!(
        p.spot(last).is_none_or(|r| r.h < 92),
        "the last row starts cut by the window"
    );
    for _ in 0..8 {
        key(&mut p, Key::Down);
    }
    assert!(p.s.list.offset() > 0);
    // The pen drags the page 1:1.
    let mut p = on(APPLICATIONS);
    p.event(Event::PenDown { x: 240, y: 500 }, &ctx(0));
    p.event(Event::PenMove { x: 240, y: 440 }, &ctx(30));
    p.event(Event::PenMove { x: 240, y: 400 }, &ctx(60));
    assert!(p.s.list.offset() > 0);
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
    // then the Music app's library (R756), a page at a time; past the
    // deck's art, which this test's frame has no picture store for
    while let Some(a) = p.card_ask() {
        if a.what == b"CARDPACK" {
            p.net_answer(false, b"", &cx);
            continue;
        }
        assert_eq!((a.what, a.arg.get()), (&b"CARDLIB"[..], &b"0"[..]));
        p.net_answer(true, b"0|First|A|B|1|60\n1|Second|C|D|1|61\n", &cx);
    }
    assert_eq!(p.m.lib.n, 2);
    let f = draw_in(&mut p, &cx);
    assert!(
        texts(&f).contains(&b"Ready: tap Play".to_vec()),
        "the first song cued, never \"Nothing playing\" with songs on the card (R755)"
    );
    // A song tapped is the player's word; its answer names the song and
    // turns Play into Pause. The song is then asked what it says of
    // itself (R749): nothing here, so the file's name stands.
    assert!(matches!(tap_on(&mut p, Hit::File(1)), Reply::Redraw));
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"1"[..]));
    p.net_answer(true, b"P 1 0 0\n", &cx);
    let says_nothing = |p: &mut Pages, n: &[u8]| {
        let a = p.card_ask().unwrap();
        assert_eq!((a.what, a.arg.get()), (&b"CARDSONG"[..], n));
        p.net_answer(true, b"\n\n\n0 - -\n", &cx);
    };
    says_nothing(&mut p, b"1");
    assert!(p.card_ask().is_none(), "no cover to read");
    let f = draw_in(&mut p, &cx);
    let t = texts(&f);
    assert!(t.contains(&b"Playing".to_vec()) && t.contains(&b"Pause".to_vec()));
    assert_eq!(
        t.iter().filter(|w| *w == b"Violator.mp3").count(),
        2,
        "the card and the list"
    );
    // Pause; Back and Next are the OS's queue's words (R756): the queue
    // knows the order (the app's list, shuffled or not, repeat as set) and
    // the OS restarts a song past its first three seconds (rp_today::queue).
    tap_on(&mut p, Hit::Music(Target::Player(1)));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"pause");
    p.net_answer(true, b"H 1 12 80\n", &cx);
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"Paused".to_vec()));
    tap_on(&mut p, Hit::Music(Target::Player(0)));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"back");
    p.net_answer(true, b"P 0 0 0\n", &cx);
    says_nothing(&mut p, b"0");
    tap_on(&mut p, Hit::Music(Target::Player(2)));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"next");
    p.net_answer(true, b"P 0 0 0\n", &cx);
    // The player gone: nothing plays; the first song shown cued for Play.
    tap_on(&mut p, Hit::File(0));
    p.card_ask().unwrap();
    p.net_answer(false, b"", &cx);
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"Ready: tap Play".to_vec()));
}

/// The Music page with its list read and song `n` playing.
fn music_playing(cx: &Ctx, n: u8) -> Box<Pages> {
    let mut p = on(MUSIC);
    p.card_ask();
    p.net_answer(false, b"", cx);
    p.card_ask();
    p.net_answer(true, b"0|one.mp3\n1|two.mp3\n", cx);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDPLAY");
    let state = format!("P {n} 3 10\n");
    p.net_answer(true, state.as_bytes(), cx);
    // the Music app's library, as read (R756)
    p.m.lib.add(0, b"0|one|A|B|1|60\n1|two|A|B|2|60\n");
    p
}

/// The deck's baked pieces given, as the card gives them (blank layers of
/// the right sizes).
fn give_art(p: &mut Pages, cx: &Ctx) {
    p.m.art = [Thumb::No; super::ART.len()];
    for k in 0..super::ART.len() {
        let (_, w, h, _) = super::ART[k];
        let body = vec![0u8; usize::from(w) * usize::from(h) * 4];
        p.asking = Some(Ask::Art(k as u8));
        p.net_answer(true, &body, cx);
        assert!(matches!(p.m.art[k], Thumb::Made(_)), "piece {k} kept");
    }
    give_arm(p, cx);
}

/// The tonearm's next place read ahead (both layers) answered, as the card
/// would: the page asks nothing more of it.
fn give_arm(p: &mut Pages, cx: &Ctx) {
    if p.m.arm_in_at == super::ARM_NONE {
        return;
    }
    let (_, w, h, _) = super::ART[4];
    for k in 0..2u8 {
        if p.m.arm_in[usize::from(k)] == Thumb::No {
            p.asking = Some(Ask::ArmIn(k, p.m.arm_in_at));
            p.net_answer(true, &vec![0u8; usize::from(w) * usize::from(h) * 4], cx);
        }
    }
}

/// The card's pieces of `file` answered until the page asks no more of
/// `what`: how many pieces.
fn feed(p: &mut Pages, cx: &Ctx, what: &[u8], file: &[u8], piece: usize) -> usize {
    let mut pieces = 0;
    while let Some(a) = p.card_ask() {
        assert_eq!(a.what, what);
        let arg = a.arg.get();
        let at: usize = core::str::from_utf8(arg.rsplit(|c| *c == b' ').next().unwrap())
            .unwrap()
            .parse()
            .unwrap();
        let mut body = (file.len() as u32).to_le_bytes().to_vec();
        body.extend_from_slice(&file[at..(at + piece).min(file.len())]);
        p.net_answer(true, &body, cx);
        pieces += 1;
        assert!(pieces < 500, "the reader never ends");
    }
    pieces
}

const COVER_JPEG: &[u8] = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");

/// R749: the playing song's own words and its cover, read from the card
/// in pieces and drawn on the player's card.
#[test]
fn the_playing_song_shows_its_words_and_its_cover() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 1);
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDSONG"[..], &b"1"[..]));
    let says = format!("Halo\nDepeche Mode\nViolator\n{} J S\n", COVER_JPEG.len());
    p.net_answer(true, says.as_bytes(), &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(
        t.contains(&b"Halo".to_vec()),
        "the title, not the file's name"
    );
    assert!(t.contains(&b"Depeche Mode, Violator".to_vec()));
    assert!(
        !t.contains(&b"Album cover".to_vec()),
        "it has one: no search row"
    );
    // The cover comes in pieces through the one JPEG reader.
    assert!(feed(&mut p, &cx, b"CARDCOVER", COVER_JPEG, 700) > 1);
    assert!(matches!(p.m.cover, Thumb::Made(_)));
    let Thumb::Made(first) = p.m.cover else {
        unreachable!()
    };
    assert_eq!(
        (first.w, first.h),
        (kit::MUSIC_SLEEVE / 2, kit::MUSIC_SLEEVE),
        "the sleeve's size"
    );
    // The deck's pieces read (as from the card): the deck drawn, the
    // cover on its sleeve, the record's layers, the turned label, the orbs.
    give_art(&mut p, &cx);
    p.m.playing = p.m.playing.map(|mut q| {
        q.held = false;
        q
    });
    let f = draw_in(&mut p, &cx);
    let has = |pred: &dyn Fn(&Cmd) -> bool| f.cmds().any(pred);
    assert!(
        has(&|c| matches!(c, Cmd::Pic16 { pic, .. } if *pic == first)),
        "the cover on the sleeve"
    );
    let Thumb::Made(rb) = p.m.art[0] else {
        unreachable!()
    };
    assert!(has(
        &|c| matches!(c, Cmd::Cover { pic, color: 0xFF00_0000, .. } if *pic == rb)
    ));
    let (label, turn) = p.m.label.expect("the label turned");
    assert!(has(&|c| matches!(c, Cmd::Pic { pic, .. } if *pic == label)));
    assert!(
        has(&|c| matches!(c, Cmd::Pic { pic, .. } if Thumb::Made(*pic) == p.m.art[7])),
        "Pause, as it plays"
    );
    // it turns with the clock, and the deck keeps moving while it plays
    let mut later = ctx_full(0, cx.pics, None);
    later.ms = cx.ms + 900;
    draw_in(&mut p, &later);
    assert_eq!(
        p.m.label.unwrap().1,
        turn.wrapping_add(128),
        "half a turn in 0.9 s"
    );
    assert!(matches!(p.event(Event::Tick, &cx), Reply::Animate));
    // the plain card again (as with an old card): its 96-pixel spot shows
    // the page's picture, never the sleeve's cover stretched
    p.m.art = [Thumb::Failed; super::ART.len()];
    // Paused, the line says so and keeps who it is.
    tap_on(&mut p, Hit::Music(Target::Player(1)));
    p.card_ask();
    p.net_answer(true, b"H 1 9 30\n", &cx);
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"Paused: Depeche Mode, Violator".to_vec()));
    assert!(p.card_ask().is_none(), "the same song: nothing asked again");
    // The next song: its words asked, the old cover let go, and a cover
    // that is not a picture fails quietly (the page's own picture stays).
    tap_on(&mut p, Hit::Music(Target::Player(0)));
    p.card_ask();
    p.net_answer(true, b"P 0 0 0\n", &cx);
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDSONG"[..], &b"0"[..]));
    p.net_answer(true, b"\nSomeone\n\n64 J S\n", &cx);
    assert_eq!(p.m.cover, Thumb::No);
    feed(&mut p, &cx, b"CARDCOVER", &[0x55; 64], 64);
    assert_eq!(p.m.cover, Thumb::Failed);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"one.mp3".to_vec()) && t.contains(&b"Someone".to_vec()));
    assert!(
        p.card_ask().is_none(),
        "a failed cover is not asked for again"
    );
}

/// R749: no cover in the song or on the card: found online on the user's
/// own key only, kept on the card, then shown from the card.
#[test]
fn a_missing_cover_is_found_online_on_the_users_key_and_kept() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    p.card_ask();
    p.net_answer(
        true,
        "Hyperballad\nBj\u{f6}rk\nPost\n0 - -\n".as_bytes(),
        &cx,
    );
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Album cover".to_vec()) && t.contains(&b"FIND ONLINE".to_vec()));
    // Nothing goes out unasked.
    assert!(p.net_ask().is_none() && p.card_ask().is_none());
    assert!(matches!(tap_on(&mut p, Hit::FindCover), Reply::Redraw));
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"Looking it up".to_vec()));
    // The question: its length on the line, the names as its body, whole.
    let a = p.net_ask().unwrap();
    let names = "Bj\u{f6}rk\nPost\n".as_bytes();
    assert_eq!(a.what, b"COVER");
    assert_eq!(a.arg.get(), names.len().to_string().as_bytes());
    let mut body = Vec::new();
    let mut piece = [0u8; 5];
    loop {
        let n = p.net_body(body.len(), &mut piece, &cx);
        if n == 0 {
            break;
        }
        body.extend_from_slice(&piece[..n]);
    }
    assert_eq!(body, names);
    assert!(
        p.net_ask().is_none() && p.card_ask().is_none(),
        "one question at a time"
    );
    // The picture comes: kept on the card under the song's number, its
    // bytes given back exactly.
    p.net_answer(true, COVER_JPEG, &cx);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDKEEP");
    assert_eq!(a.arg.get(), format!("{} 0", COVER_JPEG.len()).as_bytes());
    let mut kept = Vec::new();
    let mut piece = [0u8; 777];
    loop {
        let n = p.net_body(kept.len(), &mut piece, &cx);
        if n == 0 {
            break;
        }
        kept.extend_from_slice(&piece[..n]);
    }
    assert!(kept == COVER_JPEG);
    p.net_answer(true, b"", &cx);
    // The card is asked about the song again: it has the kept cover now.
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDSONG");
    let says = format!("Hyperballad\nBj\u{f6}rk\nPost\n{} J K\n", COVER_JPEG.len());
    p.net_answer(true, says.as_bytes(), &cx);
    feed(&mut p, &cx, b"CARDCOVER", COVER_JPEG, 4096);
    assert!(matches!(p.m.cover, Thumb::Made(_)));
    assert!(!texts(&draw_in(&mut p, &cx)).contains(&b"Album cover".to_vec()));
}

/// R749: "Find all missing covers" goes through every song on the user's
/// key only: a song with a cover, or naming no album, is passed by; one
/// without is looked up and the find kept; the row says how it stands.
#[test]
fn every_missing_cover_is_found_on_one_key() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    // the playing song covered, so only the sweep asks anything
    p.card_ask();
    p.net_answer(true, b"One\nA\nAlbum A\n64 J S\n", &cx);
    p.m.cover = Thumb::Failed;
    p.m.art = [Thumb::Failed; super::ART.len()];
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Album covers".to_vec()) && t.contains(&b"FIND ALL".to_vec()));
    assert!(
        p.card_ask().is_none() && p.net_ask().is_none(),
        "nothing unasked"
    );
    assert!(matches!(tap_on(&mut p, Hit::FindAll), Reply::Redraw));
    // song 0 has its cover: passed by
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDSONG"[..], &b"0"[..]));
    p.net_answer(true, b"One\nA\nAlbum A\n64 J S\n", &cx);
    // song 1 has none: looked up by its own names
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDSONG"[..], &b"1"[..]));
    p.net_answer(true, b"Two\nB\nAlbum B\n0 - -\n", &cx);
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"Song 2 of 2: 0 found".to_vec()));
    let a = p.net_ask().unwrap();
    assert_eq!(a.what, b"COVER");
    let mut body = [0u8; 64];
    let n = p.net_body(0, &mut body, &cx);
    assert_eq!(&body[..n], b"B\nAlbum B\n");
    p.net_answer(true, COVER_JPEG, &cx);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDKEEP");
    assert_eq!(a.arg.get(), format!("{} 1", COVER_JPEG.len()).as_bytes());
    p.net_answer(true, b"", &cx);
    assert!(p.fetched.is_none(), "the waiting picture let go");
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"All looked up: 1 found".to_vec()) && t.contains(&b"AGAIN".to_vec()));
    assert!(p.card_ask().is_none() && p.net_ask().is_none(), "done");
    // no connection: said, and it can be tried again
    tap_on(&mut p, Hit::FindAll);
    p.card_ask();
    p.net_answer(true, b"One\nA\nAlbum A\n0 - -\n", &cx);
    p.net_ask().unwrap();
    p.net_answer(false, rp_app::NO_LINK, &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"No connection: dock the X51v".to_vec()));
    assert!(p.card_ask().is_none() && p.net_ask().is_none(), "stopped");
}

/// R749: every way the search can end is said on the row, and what the
/// network sends is never taken on trust.
#[test]
fn a_cover_search_that_fails_says_why() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    p.card_ask();
    p.net_answer(true, b"Song\nArtist\nAlbum\n0 - -\n", &cx);
    let ask = |p: &mut Pages, ok: bool, body: &[u8]| {
        tap_on(p, Hit::FindCover);
        assert!(p.net_ask().is_some());
        p.net_answer(ok, body, &cx);
        texts(&draw_in(p, &cx))
    };
    let t = ask(&mut p, false, rp_app::NO_LINK);
    assert!(
        t.contains(&b"No connection: dock the X51v".to_vec()) && t.contains(&b"TRY AGAIN".to_vec())
    );
    let t = ask(&mut p, false, b"");
    assert!(t.contains(&b"None found online for this album".to_vec()));
    // a web page, and a "picture" bigger than the slot it waits in
    let t = ask(&mut p, true, b"<html>503</html>");
    assert!(t.contains(&b"None found online for this album".to_vec()));
    let mut huge = vec![0xFF, 0xD8, 0xFF];
    huge.resize(200_000, 0);
    let t = ask(&mut p, true, &huge);
    assert!(t.contains(&b"None found online for this album".to_vec()));
    assert!(p.card_ask().is_none(), "nothing is kept");
    // found, but the card refuses it
    ask(&mut p, true, COVER_JPEG);
    assert_eq!(p.card_ask().unwrap().what, b"CARDKEEP");
    p.net_answer(false, b"the card is full", &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Found, but the card did not keep it".to_vec()));
    assert!(p.fetched.is_none(), "the waiting picture is let go");
    // A song that names no album has nothing to look up: no key.
    let mut p = music_playing(&cx, 1);
    p.card_ask();
    p.net_answer(true, b"Song\nArtist\n\n0 - -\n", &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"The song names no album to look up".to_vec()));
    assert!(!t.contains(&b"FIND ONLINE".to_vec()));
    assert!(p.spot(Hit::FindCover).is_none(), "no key to press");
    assert!(p.net_ask().is_none());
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

/// R749: with a song playing, a chosen picture is made its album's cover
/// on the user's key, copied on the card (`CARDPICK picture song`); with
/// nothing playing there is no such key.
#[test]
fn a_chosen_picture_becomes_the_playing_album_s_cover() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = on(PICTURES);
    p.take_list(2, b"0|a.jpg\n1|b.jpg\n");
    tap_on(&mut p, Hit::Picture(1));
    draw_in(&mut p, &cx);
    assert!(p.spot(Hit::MakeCover).is_none(), "nothing plays: no key");
    p.m.playing = super::playing_of(b"P 3 10 100\n");
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"MAKE IT THE SONG'S ALBUM COVER".to_vec()));
    while p.card_ask().is_some() {
        p.net_answer(false, b"", &cx);
    }
    assert!(matches!(tap_on(&mut p, Hit::MakeCover), Reply::Redraw));
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPICK"[..], &b"1 3"[..]));
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"KEEPING IT AS THE COVER".to_vec()));
    p.net_answer(true, b"", &cx);
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"KEPT AS THE ALBUM COVER".to_vec()));
    // a refusal is said, and it can be tried again
    tap_on(&mut p, Hit::MakeCover);
    p.card_ask().unwrap();
    p.net_answer(false, b"too big for a cover", &cx);
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"THE CARD DID NOT KEEP IT".to_vec()));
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
        if p.s.fsel == Some(Hit::Settings) {
            break;
        }
    }
    assert_eq!(p.s.fsel, Some(Hit::Settings));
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
            p.s.list.show(i32::from(p.s.tall), 0, i32::from(VIEW.h));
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

/// R708: the black-glass page's baked layers are read once, each into a
/// slot of exactly its size, after the player's and the song's asks; one
/// of the wrong size (an old card's) is not taken.
#[test]
fn the_music_page_reads_its_baked_art_once() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    p.m.art = [Thumb::No; super::ART.len()];
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDSONG", "the song before the art");
    p.net_answer(true, b"\n\n\n0 - -\n", &cx);
    for (k, (stem, w, h, _)) in super::ART.iter().enumerate() {
        let a = p.card_ask().unwrap();
        assert_eq!((a.what, a.arg.get()), (&b"CARDPACK"[..], &stem[..]));
        let words = usize::from(*w) * usize::from(*h);
        let body: Vec<u8> = (0..words as u32).flat_map(u32::to_le_bytes).collect();
        // the fourth a word short
        let body = if k == 3 { &body[4..] } else { &body[..] };
        p.net_answer(true, body, &cx);
    }
    // then only the tonearm's next place, read ahead (both layers)
    for stem in [&b"MUS1B"[..], b"MUS1W"] {
        let a = p.card_ask().unwrap();
        assert_eq!((a.what, a.arg.get()), (&b"CARDPACK"[..], stem));
        let (_, w, h, _) = super::ART[4];
        p.net_answer(true, &vec![0u8; usize::from(w) * usize::from(h) * 4], &cx);
    }
    assert!(p.card_ask().is_none(), "read once");
    let Thumb::Made(rb) = p.m.art[0] else {
        panic!("the record's black not taken")
    };
    assert_eq!((rb.w, rb.h), (super::ART[0].1, super::ART[0].2));
    let pics = cx.pics.unwrap();
    assert_eq!(
        pics.read(rb, |px| (px[0], px[5])),
        Some((0, 5)),
        "its words as sent"
    );
    assert!(matches!(p.m.art[2], Thumb::Made(_)));
    assert_eq!(p.m.art[3], Thumb::Failed, "the wrong size is not taken");
}

/// R708: the tonearm follows the song, a sixteenth at a time, its layers
/// at a place read from the card; os-0030 (the owner: "is the animation
/// for the song playing supposed to have the needle and needle arm
/// dissapear?"): the arm drawn never leaves the deck: the next place is
/// read ahead into its own pair and swapped in whole, a seek's place read
/// while the old arm stays drawn.
#[test]
fn the_tonearm_follows_the_song_and_never_leaves_the_deck() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    p.card_ask();
    p.net_answer(true, b"\n\n\n0 - -\n", &cx);
    give_art(&mut p, &cx);
    let arm = |p: &Pages| {
        super::ARM
            .iter()
            .all(|&k| matches!(p.m.art[k], Thumb::Made(_)))
    };
    // place 0 drawn, place 1 already read ahead
    assert_eq!((p.m.arm_at, p.m.arm_in_at), (0, 1));
    assert!(arm(&p) && p.card_ask().is_none());
    // the song reaches the second sixteenth: swapped in that answer, and
    // the third read ahead
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 16 70\n", &cx);
    assert_eq!((p.m.arm_at, p.m.arm_in_at), (1, 2));
    assert!(arm(&p), "the arm drawn through the step");
    // a seek half way: the old arm stays drawn while place 7 is read
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 120 500\n", &cx);
    assert_eq!((p.m.arm_at, p.m.arm_in_at), (1, 7));
    assert!(arm(&p), "the old arm drawn while the seek's place comes");
    let (_, w, h, _) = super::ART[4];
    let layer = vec![0u8; usize::from(w) * usize::from(h) * 4];
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPACK"[..], &b"MUS7B"[..]));
    p.net_answer(true, &layer, &cx);
    assert_eq!(p.m.arm_at, 1, "half a pair is not swapped in");
    assert_eq!(p.card_ask().unwrap().arg.get(), b"MUS7W");
    p.net_answer(true, &layer, &cx);
    assert_eq!(
        (p.m.arm_at, p.m.arm_in_at),
        (7, 8),
        "in as it lands, the next read ahead"
    );
    assert!(arm(&p));
    // the last sixteenth is the last place, nothing read past it
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 239 1000\n", &cx);
    give_arm(&mut p, &cx);
    assert_eq!(p.m.arm_at, 15);
    assert_eq!(p.m.arm_in_at, super::ARM_NONE);
    assert!(arm(&p) && p.card_ask().is_none());
}

/// R708: the deck moves with the sound. The player's meters are read from
/// its answer and drawn as bars that rise at once and fall smoothly with
/// their peak caps; the needle lowers once the record is out and lifts
/// when the song is held; the glass floor mirrors the record.
#[test]
fn the_deck_moves_with_the_sound() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    p.card_ask();
    p.net_answer(true, b"\n\n\n0 - -\n", &cx);
    give_art(&mut p, &cx);
    // the player's meters, as eight hex digits
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 30 100 f0804c21\n", &cx);
    assert_eq!(p.m.playing.unwrap().meters, [15, 0, 8, 0, 4, 12, 2, 1]);
    // an older player's answer has none: silent bars, not an error
    assert_eq!(super::playing_of(b"P 0 30 100\n").unwrap().meters, [0; 8]);
    // a tick: bars up at once, the needle on its way down
    p.event(Event::Tick, &cx);
    assert_eq!(p.m.bars[0], 15 * 16);
    let peak = p.m.peaks[0];
    for _ in 0..40 {
        p.event(Event::Tick, &cx);
    }
    assert_eq!(p.m.out, 100, "the record out");
    assert_eq!(p.m.land, 100, "the needle down on it");
    // quiet now: the bar falls in steps, its cap slower behind it
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 31 101 00000000\n", &cx);
    p.event(Event::Tick, &cx);
    assert!(p.m.bars[0] < 15 * 16 && p.m.bars[0] > 0, "falls, not drops");
    assert!(
        p.m.peaks[0] > p.m.bars[0] && p.m.peaks[0] <= peak,
        "the cap behind it"
    );
    // the meters and the record's reflection drawn
    let f = draw_in(&mut p, &cx);
    let fills = f
        .cmds()
        .filter(|c| matches!(c, Cmd::Fill { .. } | Cmd::Tint { .. }))
        .count();
    assert!(fills >= 32, "eight bars, four parts each: {fills}");
    let (mb, _, _, _) = super::ART[10];
    assert_eq!(mb, b"MUSMB");
    // held: the needle lifts, the bars settle to nothing
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"H 0 31 101 00000000\n", &cx);
    for _ in 0..90 {
        p.event(Event::Tick, &cx);
    }
    assert_eq!(p.m.land, 0, "the needle lifted");
    assert_eq!(p.m.bars, [0; 8]);
    assert_eq!(p.m.peaks, [0; 8]);
}

/// R755 (the owner, kit os-0025: "the old version of the music player
/// just poped up for a second before switching back to the new one"):
/// while the deck's pieces are on their way the page is the deck's own
/// glass, empty, never the plain card; only an old card without them
/// gives the plain card. And the pieces are read ahead from any page.
#[test]
fn the_music_page_never_shows_the_plain_card_while_its_deck_arrives() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    p.m.art = [Thumb::No; super::ART.len()];
    let t = texts(&draw_in(&mut p, &cx));
    assert!(
        !t.contains(&b"Nothing playing".to_vec())
            && !t.contains(&b"Tap a song to play it".to_vec()),
        "no plain card's words while the deck arrives"
    );
    // an old card: the plain card, for good
    p.m.art[0] = Thumb::Failed;
    assert!(p.view().deck_failed());
    // read ahead: from another page the first ask past the icons is a piece
    let mut q = on(super::VIDEOS);
    q.m.art = [Thumb::No; super::ART.len()];
    q.icons_got = super::Got::Yes;
    q.files[1].got = super::Got::Yes;
    assert!(matches!(q.next_ask(), Some(Ask::Art(0))));
}

/// R755 (the owner, kit os-0025: "the top half of the buttons were
/// transparent"): the transport is the mock-up's painted pill of black
/// glass, one picture; no translucent fill lies over the bar (a fill shows
/// the wallpaper under its color, whatever was drawn, `Cmd::Fill`).
#[test]
fn the_transport_is_the_painted_glass_and_nothing_translucent_fills_over_it() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    give_art(&mut p, &cx);
    let f = draw_in(&mut p, &cx);
    let pic = f.cmds().any(
        |c| matches!(*c, Cmd::Pic { pic: q, .. } if q.w == super::BAR_W && q.h == super::BAR_H),
    );
    assert!(pic, "the bar's painted picture drawn");
    // the class: no translucent fill on the deck (inside its glass card,
    // below the card's own panel) over anything drawn before it
    let deck = rp_app::Rect::new(16, 0, 448, super::DECK);
    let mut drawn: Vec<rp_app::Rect> = Vec::new();
    for c in f.cmds() {
        if let Cmd::Fill { r, color } = *c
            && color >> 24 != 0xFF
            && !r.intersect(&deck).is_empty()
        {
            let under = drawn.iter().find(|d| !d.intersect(&r).is_empty());
            assert!(under.is_none(), "a translucent fill {r:?} over {under:?}");
        }
        if !matches!(*c, Cmd::Panel { .. } | Cmd::Clip { .. }) {
            drawn.push(c.bounds(&f));
        }
    }
}

// ---- the full-screen Music app (R756) ----

/// A library of `n` songs, titled by letters round the alphabet, two
/// albums each of two artists.
fn library(n: u8) -> Vec<u8> {
    let mut b = Vec::new();
    for k in 0..n {
        let letter = (b'A' + k % 26) as char;
        b.extend_from_slice(
            format!(
                "{k}|{letter} song {k}|Artist {}|Album {}|{}|{}\n",
                k % 2,
                k % 4,
                k / 4 + 1,
                60 + u32::from(k)
            )
            .as_bytes(),
        );
    }
    b
}

/// Music playing song 0, its library read, the app opened from the record
/// and settled.
fn music_app(cx: &Ctx) -> Box<Pages> {
    let mut p = music_playing(cx, 0);
    p.m.lib.add(0, &library(40));
    // (in place, as the previews show it: on the device the record's tap
    // opens the app's own program, `music_program`)
    p.view().open_app(0);
    p.event(Event::Tick, &ctx(1000));
    draw(&mut p);
    assert!(p.m.opening.is_none());
    p
}

#[test]
fn the_record_opens_the_app_by_a_growing_window_and_back_closes_it() {
    let cx = ctx(0);
    let mut p = music_playing(&cx, 0);
    p.m.lib.add(0, &library(40));
    p.view().open_app(0);
    assert_eq!(p.music_app(), Some(Tab::Now));
    // half-way: the app drawn through a window between the deck and the
    // screen, the page round it
    let f = draw_in(&mut p, &ctx(170));
    let windows: Vec<Rect> = f
        .cmds()
        .filter_map(|c| match c {
            Cmd::Clip { r } => Some(*r),
            _ => None,
        })
        .filter(|r| r.w > 448 && r.w < W && r.h > 300 && r.h < 600)
        .collect();
    assert!(!windows.is_empty(), "no window part-way");
    assert!(matches!(p.event(Event::Tick, &ctx(170)), Reply::Animate));
    p.event(Event::Tick, &ctx(1000));
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"UP NEXT".to_vec()), "{t:?}");
    assert!(t.contains(&b"Now Playing".to_vec()));
    assert_eq!(p.softkeys(), ("Back", "Songs"));
    // Back on Now Playing closes it, by the window shrinking
    key(&mut p, Key::SoftLeft);
    assert!(p.m.opening.is_some_and(|o| o.1));
    p.event(Event::Tick, &ctx(5000));
    assert_eq!(p.music_app(), None);
    assert_eq!(p.page(), MUSIC);
}

#[test]
fn the_app_s_tabs_by_softkey_swipe_foot_and_d_pad() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    key(&mut p, Key::SoftRight);
    assert_eq!(p.music_app(), Some(Tab::Songs));
    // the right softkey round the library's tabs
    assert_eq!(p.softkeys(), ("Now Playing", "Albums"));
    key(&mut p, Key::SoftRight);
    assert_eq!(p.music_app(), Some(Tab::Albums));
    key(&mut p, Key::SoftRight);
    assert_eq!(p.music_app(), Some(Tab::Artists));
    key(&mut p, Key::SoftRight);
    assert_eq!(p.music_app(), Some(Tab::Genres));
    key(&mut p, Key::SoftRight);
    assert_eq!(p.music_app(), Some(Tab::Songs));
    swipe(&mut p, 400, 100);
    assert_eq!(p.music_app(), Some(Tab::Albums));
    swipe(&mut p, 100, 400);
    assert_eq!(p.music_app(), Some(Tab::Songs));
    let r = p.spot(Hit::Music(Target::Tab(3))).expect("the foot tab");
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    assert_eq!(p.music_app(), Some(Tab::Artists));
    // Back from a library tab: Now Playing, never out of the app
    key(&mut p, Key::SoftLeft);
    assert_eq!(p.music_app(), Some(Tab::Now));
    // the D-pad past the last target on the right: the tab beside
    for _ in 0..40 {
        if p.music_app() != Some(Tab::Now) {
            break;
        }
        key(&mut p, Key::Right);
    }
    assert_eq!(p.music_app(), Some(Tab::Songs));
}

#[test]
fn a_song_tapped_in_songs_sends_the_list_as_the_queue() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    key(&mut p, Key::SoftRight);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"40 songs".to_vec()), "{t:?}");
    // songs in letter groups by title: "A song 0" and "A song 26" first
    let s = p.m.lib.by_title[1];
    tap_on(&mut p, Hit::Music(Target::Song(s)));
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDQUEUE");
    assert_eq!(a.arg.get(), format!("{s} 80").as_bytes());
    let mut body = vec![0u8; 100];
    let n = p.net_body(0, &mut body, &cx);
    assert_eq!(n, 80);
    let order: Vec<u8> = body[..n].chunks(2).map(|c| c[0]).collect();
    assert_eq!(order, p.m.lib.by_title[..40].to_vec());
    // each song's artist beside it, for the shuffle's spread
    assert!(
        body[..n]
            .chunks(2)
            .all(|c| c[1] == p.m.lib.songs[usize::from(c[0])].artist)
    );
}

#[test]
fn the_letters_jump_to_their_group_by_pen_and_d_pad() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    key(&mut p, Key::SoftRight);
    let r = p.m.rail.find(Target::Letter(b'M')).expect("the rail");
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    let y = p.view().letter_y(b'M').unwrap();
    assert_eq!(
        p.s.list.offset(),
        i32::from(y).min(p.s.list.offset().max(0))
    );
    assert!(p.s.list.offset() > 0);
    // the D-pad's right: the next letter's group
    let before = p.s.list.offset();
    key(&mut p, Key::Right);
    assert!(
        p.s.list.offset() > before,
        "{} after {before}",
        p.s.list.offset()
    );
    key(&mut p, Key::Left);
    assert_eq!(p.s.list.offset(), before);
    // no title under '#': nowhere to jump
    assert_eq!(p.view().letter_y(b'#'), None);
}

#[test]
fn the_needle_seeks_by_tap_drag_and_d_pad() {
    let mut p = music_app(&ctx(0));
    // the black-glass deck (its seek bar is the deck's)
    let cx = ctx_full(0, Some(pics()), None);
    give_art(&mut p, &cx);
    draw_in(&mut p, &cx);
    let g = super::seek_groove();
    let r = p.spot(Hit::Music(Target::Seek)).expect("the seek bar");
    let y = r.y + r.h / 2;
    p.event(
        Event::PenDown {
            x: g.x + g.w / 2,
            y,
        },
        &ctx(0),
    );
    assert_eq!(p.card_ask().unwrap().arg.get(), b"seek 500");
    p.net_answer(true, b"P 0 30 500\n", &cx);
    p.event(
        Event::PenMove {
            x: g.x + g.w / 4,
            y,
        },
        &ctx(20),
    );
    p.event(
        Event::PenUp {
            x: g.x + g.w / 4,
            y,
        },
        &ctx(40),
    );
    assert_eq!(p.card_ask().unwrap().arg.get(), b"seek 250");
    p.net_answer(true, b"P 0 15 250\n", &cx);
    // focused, the D-pad steps it 5%
    p.s.fsel = Some(Hit::Music(Target::Seek));
    key(&mut p, Key::Right);
    assert_eq!(p.card_ask().unwrap().arg.get(), b"seek 300");
}

#[test]
fn up_next_shows_the_os_s_queue_and_the_modes_its_keys() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 2 3 10 00000000 1 2 70\nQ 1 000203\n", &cx);
    assert_eq!((p.m.qlen, p.m.qat, p.m.modes), (3, 1, (true, 2)));
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"D song 3".to_vec()), "{t:?}");
    assert!(!t.contains(&b"A song 0".to_vec()), "played already");
    assert!(t.contains(&b"SHUFFLE ON".to_vec()) && t.contains(&b"REPEAT ONE".to_vec()));
    tap_on(&mut p, Hit::Music(Target::Repeat));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"repeat off");
    p.net_answer(true, b"P 2 3 10 00000000 1 0 70\nQ 1 000203\n", &cx);
    tap_on(&mut p, Hit::Music(Target::Shuffle));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"shuffle off");
    p.net_answer(true, b"P 2 3 10 00000000 0 0 70\nQ 1 000203\n", &cx);
    tap_on(&mut p, Hit::Music(Target::Queue(3)));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"3");
}

#[test]
fn an_album_plays_by_track_and_its_shuffle_turns_shuffle_on() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    let r = p.spot(Hit::Music(Target::Tab(2))).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"4 albums".to_vec()), "{t:?}");
    let al = p.m.lib.album_order[0];
    tap_on(&mut p, Hit::Music(Target::Album(al)));
    assert_eq!(p.softkeys().0, "Albums");
    tap_on(&mut p, Hit::Music(Target::ShuffleAll));
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDQUEUE");
    let mut body = vec![0u8; 100];
    let n = p.net_body(0, &mut body, &cx);
    let order: Vec<u8> = body[..n].chunks(2).map(|c| c[0]).collect();
    let tracks: Vec<u8> = order
        .iter()
        .map(|&s| p.m.lib.songs[usize::from(s)].track)
        .collect();
    assert!(tracks.windows(2).all(|w| w[0] <= w[1]), "{tracks:?}");
    p.net_answer(true, b"P 0 0 0\n", &cx);
    assert_eq!(p.card_ask().unwrap().arg.get(), b"shuffle on");
    p.net_answer(true, b"P 0 0 0 00000000 1 0 60\n", &cx);
    assert!(p.m.modes.0);
    // Back: the albums again
    key(&mut p, Key::SoftLeft);
    assert_eq!((p.music_app(), p.m.detail), (Some(Tab::Albums), None));
}

/// Every target of every tab of the app is reached by the D-pad.
#[test]
fn every_app_target_is_reached_by_the_d_pad() {
    let cx = ctx(0);
    for tab in 0..4u8 {
        let mut base = music_app(&cx);
        let r = base.spot(Hit::Music(Target::Tab(tab))).unwrap();
        tap(&mut base, r.x + r.w / 2, r.y + r.h / 2);
        let all: Vec<Hit> = base
            .s
            .spots
            .rects()
            .filter(|r| base.s.screen(*r).is_some_and(|s| s.h == r.h))
            .filter_map(|r| base.s.spots.at(r.x + r.w / 2, r.y + r.h / 2))
            .collect();
        let mut seen = vec![];
        let mut todo = vec![None::<Hit>];
        while let Some(from) = todo.pop() {
            for k in [Key::Down, Key::Up, Key::Left, Key::Right] {
                let mut q = music_app(&cx);
                let r = q.spot(Hit::Music(Target::Tab(tab))).unwrap();
                tap(&mut q, r.x + r.w / 2, r.y + r.h / 2);
                q.s.fsel = from;
                if let Some(h) = from
                    && let Some(r) = q.s.spots.find(h)
                {
                    q.s.list
                        .show(i32::from(r.y), i32::from(r.h), i32::from(VIEW.h));
                }
                draw(&mut q);
                key(&mut q, k);
                if q.music_app() != base.music_app() {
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
            assert!(seen.contains(&h), "tab {tab}: {h:?} not reached");
        }
    }
}

/// R756: Albums reads the covers on the screen, each from its album's
/// first song by track, into slots of its own; an album with none keeps
/// its made sleeve and is not asked again; off the screen, a slot is
/// given back for the ones that come on.
#[test]
fn albums_read_their_covers_from_their_first_songs() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_app(&ctx(0));
    while p.card_ask().is_some() {
        p.net_answer(false, b"", &cx);
    }
    let r = p.spot(Hit::Music(Target::Tab(2))).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    draw_in(&mut p, &cx);
    // the first album on the screen: its cover from its track 1
    let al = p.m.lib.album_order[0];
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDCOVER");
    let first = p.m.lib.album_first(al);
    assert_eq!(p.m.lib.songs[usize::from(first)].track, 1);
    assert_eq!(a.arg.get(), format!("{first} 0").as_bytes());
    // it has none: the made sleeve stays, and it is not asked again
    p.net_answer(false, b"", &cx);
    draw_in(&mut p, &cx);
    let a = p.card_ask().unwrap();
    assert_ne!(a.arg.get(), format!("{first} 0").as_bytes());
    // the next has one: read whole, drawn as its picture
    let al2 = p.asking.map(|a| match a {
        Ask::Sleeve(_, al) => al,
        _ => panic!("{a:?}"),
    });
    feed_answer(&mut p, &cx, COVER_JPEG);
    let f = draw_in(&mut p, &cx);
    let pic = p.view().sleeve_pic_for(al2.unwrap()).expect("kept");
    assert_eq!((pic.w, pic.h), (kit::MUSIC_ALBUM / 2, kit::MUSIC_ALBUM));
    assert!(
        f.cmds()
            .any(|c| matches!(c, Cmd::Pic16 { pic: q, .. } if *q == pic))
    );
}

/// The pieces of `file` answered for the cover ask in flight, from the
/// offsets the page asks, until it is read.
fn feed_answer(p: &mut Pages, cx: &Ctx, file: &[u8]) {
    let mut at = 0usize;
    loop {
        let end = (at + 4096).min(file.len());
        let mut body = (file.len() as u32).to_le_bytes().to_vec();
        body.extend_from_slice(&file[at..end]);
        p.net_answer(true, &body, cx);
        if !p.started {
            break;
        }
        let a = p.card_ask().expect("the read goes on");
        assert_eq!(a.what, b"CARDCOVER");
        let arg = a.arg.get();
        at = core::str::from_utf8(arg.rsplit(|c| *c == b' ').next().unwrap())
            .unwrap()
            .parse()
            .unwrap();
    }
}

/// R767 (the owner, kit os-0028: "the animation didnt start until i went
/// into a different view in the app and then went back"): the app's
/// opening ends on a reply that keeps a playing record turning.
#[test]
fn the_record_keeps_turning_as_the_app_finishes_opening() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    give_art(&mut p, &cx);
    p.m.playing = p.m.playing.map(|mut q| {
        q.held = false;
        q
    });
    p.m.lib.add(0, &library(40));
    p.view().open_app(0);
    let done = p.event(Event::Tick, &ctx(1000));
    assert!(p.m.opening.is_none());
    assert!(
        matches!(done, Reply::Animate),
        "the opening's last reply: {done:?}"
    );
}

/// R767 (the owner, kit os-0028: "the album cover didnt pop up until i
/// went to Albums"): a tick's state refresh never comes before the
/// playing song's own words and cover.
#[test]
fn the_song_s_cover_is_asked_before_the_state_s_refresh() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 1);
    // a tick between every answer, as on a busy screen
    p.event(Event::Tick, &cx);
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDSONG"[..], &b"1"[..]));
    let says = format!("Halo\nDepeche Mode\nViolator\n{} J S\n", COVER_JPEG.len());
    p.net_answer(true, says.as_bytes(), &cx);
    p.event(Event::Tick, &cx);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDCOVER", "the cover before the refresh");
}

/// The Music app's own program (R763) playing song `n` with its library
/// read, as the shell opens it.
fn music_program(cx: &Ctx, n: u8) -> Box<Pages> {
    let mut p = Box::new(Pages::music(System::DEFAULT));
    p.m.art = [Thumb::Failed; super::ART.len()];
    draw_in(&mut p, cx);
    for _ in 0..8 {
        let Some(a) = p.card_ask() else { break };
        match a.what {
            b"CARDPLAY" => {
                let state = format!("P {n} 3 10\n");
                p.net_answer(true, state.as_bytes(), cx)
            }
            b"CARDFILES" => p.net_answer(true, b"0|one.mp3\n1|two.mp3\n", cx),
            b"CARDLIB" => p.net_answer(true, &library(40), cx),
            _ => p.net_answer(false, b"", cx),
        };
    }
    p
}

/// R763 (the owner, kit os-0028: "the music app is not launching into our
/// agreed apon full screen app design"): the page's record opens the Music
/// app's own program, which the shell opens in depth as every app.
#[test]
fn the_record_on_the_page_opens_the_music_program() {
    let cx = ctx(0);
    let mut p = music_playing(&cx, 0);
    assert!(
        matches!(
            tap_on(&mut p, Hit::Music(Target::Full)),
            Reply::Open(Place::App(rp_app::system::MUSIC))
        ),
        "the record opens the program"
    );
    assert!(p.music_app().is_none(), "nothing opened inside the page");
}

/// R763 ("also the setting menu, and not transparent background"): the
/// program is a full-screen app: the opaque window, its own title, the
/// apps' menu key, and Back on Now Playing to the Music page as an app
/// closes.
#[test]
fn the_music_program_is_a_full_screen_app_with_the_menu() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    assert!(
        !p.over_wallpaper(),
        "the calm gradient, never the wallpaper"
    );
    assert_eq!(p.title(), "Music");
    assert_eq!(p.music_app(), Some(Tab::Now));
    let f = draw_in(&mut p, &cx);
    assert!(texts(&f).contains(&b"UP NEXT".to_vec()));
    // the menu's key, as in every app; its sheet with the actions,
    // Settings and About
    tap(&mut p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    let t = texts(&draw(&mut p));
    for w in [
        &b"Stop"[..],
        b"Read the card again",
        b"Song details",
        b"Settings",
        b"About",
    ] {
        assert!(
            t.contains(&w.to_vec()),
            "{:?} in the menu: {t:?}",
            core::str::from_utf8(w)
        );
    }
    key(&mut p, Key::SoftLeft);
    // Back on Now Playing: to the page, closing
    assert!(matches!(
        key(&mut p, Key::SoftLeft),
        Reply::Open(Place::PageBack(MUSIC))
    ));
}

/// R767 for the program: a playing record turns from the app's first
/// answer, never waiting for a touch.
#[test]
fn the_music_program_s_record_turns_from_its_first_answer() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = Box::new(Pages::music(System::DEFAULT));
    give_art(&mut p, &cx);
    draw_in(&mut p, &cx);
    let mut turned = false;
    for _ in 0..8 {
        let Some(a) = p.card_ask() else { break };
        let r = match a.what {
            b"CARDPLAY" => p.net_answer(true, b"P 0 3 10\n", &cx),
            b"CARDLIB" => p.net_answer(true, &library(4), &cx),
            _ => p.net_answer(false, b"", &cx),
        };
        turned |= matches!(r, Reply::Animate);
    }
    assert!(turned, "no answer started the record turning");
}

/// R763: the menu's Stop stops the OS's player; Settings' Shuffle and
/// Repeat are the queue's own, told at once; Time shown Left puts the
/// time left under the needle.
#[test]
fn the_music_program_s_menu_stops_and_its_settings_act() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    let pick = |p: &mut Pages, row: u8| {
        tap(p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
        let r = rp_app::menu::Menu::row(6, row);
        tap(p, r.x + 20, r.y + 20);
    };
    pick(&mut p, 0);
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"stop"[..]));
    p.net_answer(true, b"P 0 3 10\n", &cx);
    // Settings: the row after the four actions
    pick(&mut p, 6);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"Time shown".to_vec()), "{t:?}");
    assert_eq!(p.softkeys(), ("Back", ""));
    let rows = p.m.mrows;
    tap(&mut p, rows[2].x + 10, rows[2].y + 10);
    let a = p.card_ask().unwrap();
    assert_eq!(
        (a.what, a.arg.get()),
        (&b"CARDPLAY"[..], &b"shuffle on"[..])
    );
    p.net_answer(true, b"P 0 3 10\n", &cx);
    tap(&mut p, rows[0].x + 10, rows[0].y + 10);
    key(&mut p, Key::SoftLeft);
    assert!(p.m.mpage.is_none(), "Back to the app");
    // the deck (its art given) shows the time under the needle
    let full = ctx_full(0, Some(pics()), None);
    give_art(&mut p, &full);
    let t = texts(&draw_in(&mut p, &full));
    // song 0 is 60 s, 3 s played
    assert!(t.contains(&b"-0:57".to_vec()), "the time left: {t:?}");
}

/// R764 (the owner, kit os-0028: "there is no volume slider for bt sound or
/// sound at all"): Now Playing shows the player's volume and a tap on the
/// slider sets it, told to the player; the D-pad steps it.
#[test]
fn now_playing_s_volume_slider_shows_and_sets_the_volume() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 3 10\nQ 0 0001\nV 22\n", &cx);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"VOLUME".to_vec()), "{t:?}");
    assert!(t.contains(&b"22%".to_vec()), "{t:?}");
    let r = p
        .spot(Hit::Music(Target::Volume))
        .expect("the slider is a target");
    // the slider's far right: full volume
    tap(&mut p, r.x + r.w - 2, r.y + r.h / 2);
    let a = p.card_ask().unwrap();
    assert_eq!(
        (a.what, a.arg.get()),
        (&b"CARDPLAY"[..], &b"volume 100"[..])
    );
    p.net_answer(true, b"P 0 3 10\nV 100\n", &cx);
    // the D-pad on the slider steps it down
    p.s.fsel = Some(Hit::Music(Target::Volume));
    key(&mut p, Key::Left);
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"volume 96");
}

/// R764: System's Sound key reads the volume and its slider, under the
/// keys, sets it as Now Playing's does.
#[test]
fn system_s_sound_row_shows_and_sets_the_volume() {
    let cx = ctx(0);
    let mut p = on(SYSTEM);
    let mut asked = false;
    for _ in 0..8 {
        let Some(a) = p.card_ask() else { break };
        if a.what == b"CARDPLAY" {
            assert_eq!(a.arg.get(), b"state");
            asked = true;
            p.net_answer(true, b"S 0 0\nV 40\n", &cx);
            break;
        }
        p.net_answer(false, b"", &cx);
        draw(&mut p);
    }
    assert!(asked, "the page asks the player's volume");
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"SOUND".to_vec()), "{t:?}");
    assert!(t.contains(&b"40%".to_vec()), "{t:?}");
    let r = p
        .spot(Hit::Music(Target::Volume))
        .expect("the slider is a target");
    tap(&mut p, r.x + 2, r.y + r.h / 2);
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"volume 0");
    p.net_answer(true, b"S 0 0\nV 0\n", &cx);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"MUTED".to_vec()), "{t:?}");
}

/// R764: the volume is kept across a restart: set once, a fresh Music
/// program (the player back at its default) tells the player the kept one.
#[test]
fn the_volume_is_kept_across_a_restart() {
    use rp_pim::store::Store;
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(pim));
    let mut p = music_program(&cx, 0);
    p.view().set_volume(64);
    let _ = p.card_ask();
    p.net_answer(true, b"P 0 3 10\nV 64\n", &cx);
    draw_in(&mut p, &cx);
    // the restart: a new program, the player at its default 22
    let mut q = Box::new(Pages::music(System::DEFAULT));
    q.m.art = [Thumb::Failed; super::ART.len()];
    draw_in(&mut q, &cx);
    let mut told = false;
    for _ in 0..10 {
        let Some(a) = q.card_ask() else { break };
        if a.arg.get() == b"volume 64" {
            told = true;
            q.net_answer(true, b"P 0 3 10\nV 64\n", &cx);
            continue;
        }
        match a.what {
            b"CARDPLAY" => q.net_answer(true, b"P 0 3 10\nV 22\n", &cx),
            b"CARDFILES" => q.net_answer(true, b"0|one.mp3\n", &cx),
            b"CARDLIB" => q.net_answer(true, &library(4), &cx),
            _ => q.net_answer(false, b"", &cx),
        };
        draw_in(&mut q, &cx);
    }
    assert!(told, "the kept volume was told to the player");
    assert_eq!(q.m.volume, Some(64));
}

/// R763: a song row held half a second opens its menu: Play next and Add
/// to queue told to the OS's queue; an Up Next row's menu removes it; the
/// app's menu clears the queue.
#[test]
fn a_held_song_s_menu_queues_it_up() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.view().app_tab(Tab::Songs);
    draw_in(&mut p, &cx);
    let h = (0..40u8)
        .map(|n| Hit::Music(Target::Song(n)))
        .find(|&h| p.spot(h).is_some())
        .expect("a song row");
    let r = p.spot(h).unwrap();
    let Hit::Music(Target::Song(s)) = h else {
        unreachable!()
    };
    let hold = |p: &mut Pages, r: rp_draw::Rect| {
        let (x, y) = (r.x + 30, r.y + r.h / 2);
        assert_eq!(p.event(Event::PenDown { x, y }, &ctx(1000)), Reply::Animate);
        assert_eq!(p.event(Event::Tick, &ctx(1300)), Reply::Animate);
        assert_eq!(p.event(Event::Tick, &ctx(1520)), Reply::Redraw);
        p.event(Event::PenUp { x, y }, &ctx(1600));
    };
    hold(&mut p, r);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"Play next".to_vec()), "{t:?}");
    let row = rp_app::menu::Menu::row(5, 1);
    tap(&mut p, row.x + 20, row.y + 20);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDPLAY");
    assert!(
        a.arg.get().starts_with(format!("after {s} ").as_bytes()),
        "{:?}",
        a.arg.get()
    );
    p.net_answer(true, b"P 0 3 10\n", &cx);
    hold(&mut p, r);
    let row = rp_app::menu::Menu::row(5, 2);
    tap(&mut p, row.x + 20, row.y + 20);
    let a = p.card_ask().unwrap();
    assert!(
        a.arg.get().starts_with(format!("add {s} ").as_bytes()),
        "{:?}",
        a.arg.get()
    );
    p.net_answer(true, b"P 0 3 10\n", &cx);
    // a short tap still plays (no menu)
    let mut q = music_program(&cx, 0);
    q.view().app_tab(Tab::Songs);
    draw_in(&mut q, &cx);
    tap(&mut q, r.x + 30, r.y + r.h / 2);
    let a = q.card_ask().unwrap();
    assert_eq!(a.what, b"CARDQUEUE");
    // the app's menu: Clear the queue
    tap(&mut p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    let row = rp_app::menu::Menu::row(5, 3);
    tap(&mut p, row.x + 20, row.y + 20);
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"clear");
}

/// R763: Next held scrubs the song ahead 5 s a step and Back behind, no
/// skip when it lifts; a tap still skips.
#[test]
fn next_held_scrubs_and_a_tap_still_skips() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    // a 100 s song at 10 s played
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 10 100\n", &cx);
    draw_in(&mut p, &cx);
    let r = p.spot(Hit::Music(Target::Player(2))).expect("the Next orb");
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    assert_eq!(p.event(Event::PenDown { x, y }, &ctx(1000)), Reply::Animate);
    assert_eq!(p.event(Event::Tick, &ctx(1510)), Reply::Animate);
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"seek 150", "10 s + 5 s of 100 s");
    p.net_answer(true, b"P 0 15 150\n", &cx);
    p.event(Event::Tick, &ctx(1770));
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"seek 200");
    p.net_answer(true, b"P 0 20 200\n", &cx);
    assert_eq!(p.event(Event::PenUp { x, y }, &ctx(1800)), Reply::Redraw);
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"state", "no skip on the lift");
    p.net_answer(true, b"P 0 20 200\n", &cx);
    // Back held: behind
    let r = p.spot(Hit::Music(Target::Player(0))).unwrap();
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    p.event(Event::PenDown { x, y }, &ctx(3000));
    p.event(Event::Tick, &ctx(3510));
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"seek 150");
    p.net_answer(true, b"P 0 15 150\n", &cx);
    p.event(Event::PenUp { x, y }, &ctx(3600));
    let _ = p.card_ask();
    p.net_answer(true, b"P 0 15 150\n", &cx);
    // a tap: Next
    let r = p.spot(Hit::Music(Target::Player(2))).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    assert_eq!(p.card_ask().unwrap().arg.get(), b"next");
}

/// R763: a song the player refuses shows why on Now Playing (Windows Media
/// Player's Error details), until a song plays.
#[test]
fn a_refused_song_shows_why() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.asking = Some(Ask::Player(Want::Song(3)));
    p.net_answer(false, b"not a song file", &cx);
    let t = texts(&draw(&mut p));
    assert!(
        t.iter()
            .any(|l| l.starts_with(b"Couldn't play: not a song file")),
        "{t:?}"
    );
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 1 3 10\n", &cx);
    let t = texts(&draw(&mut p));
    assert!(!t.iter().any(|l| l.starts_with(b"Couldn't play")), "{t:?}");
}

/// R763: Settings' Sleep timer tells the OS's player, and shows the
/// player's own: Off once the player's answer has no timer.
#[test]
fn the_sleep_timer_is_the_player_s() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    tap(&mut p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    let r = rp_app::menu::Menu::row(6, 6);
    tap(&mut p, r.x + 20, r.y + 20);
    draw(&mut p);
    let rows = p.m.mrows;
    // a tap on the row steps it: Off to 15 min
    tap(&mut p, rows[4].x + 10, rows[4].y + 10);
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"sleep 15");
    p.net_answer(true, b"P 0 3 10\nZ 15\n", &cx);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"15 min".to_vec()), "{t:?}");
    // run out: Off again
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"S 0 0\n", &cx);
    let t = texts(&draw(&mut p));
    assert!(!t.contains(&b"15 min".to_vec()), "{t:?}");
}

/// R763: the song playing and its place are kept; after a restart (a new
/// program, the player stopped) Play starts that song and moves the needle
/// back to where it was. The menu's Stop forgets it.
#[test]
fn play_after_a_restart_resumes_the_last_song() {
    use rp_pim::store::Store;
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(pim));
    let mut p = music_program(&cx, 1);
    // song 1 (61 s long) at 30 s
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 1 30 491\n", &cx);
    draw_in(&mut p, &cx);
    // the restart: nothing playing
    let mut q = Box::new(Pages::music(System::DEFAULT));
    q.m.art = [Thumb::Failed; super::ART.len()];
    draw_in(&mut q, &cx);
    for _ in 0..10 {
        let Some(a) = q.card_ask() else { break };
        match a.what {
            b"CARDPLAY" => q.net_answer(true, b"S 0 0\n", &cx),
            b"CARDFILES" => q.net_answer(true, b"0|one.mp3\n1|two.mp3\n", &cx),
            b"CARDLIB" => q.net_answer(true, &library(40), &cx),
            _ => q.net_answer(false, b"", &cx),
        };
        draw_in(&mut q, &cx);
    }
    let r = q.spot(Hit::Music(Target::Player(1))).expect("Play");
    tap(&mut q, r.x + r.w / 2, r.y + r.h / 2);
    let a = q.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"1", "the last song");
    q.net_answer(true, b"P 1 0 0\n", &cx);
    let a = q.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"seek 491", "where it was");
}

/// R763: Genres lists every genre named (ID3's numbers too), and a genre's
/// list plays its songs as the queue.
#[test]
fn genres_name_the_numbers_and_play_a_genre() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.m.lib.take(
        b"0|One|A|X|1|60|(17)\n1|Two|B|X|2|61|Rock\n2|Three|A|Y|1|62|Synthpop\n3|Four|C|Y|2|63|\n",
    );
    p.view().app_tab(Tab::Genres);
    let t = texts(&draw(&mut p));
    for g in ["Rock", "Synthpop", "Unknown genre"] {
        assert!(t.contains(&g.as_bytes().to_vec()), "{g}: {t:?}");
    }
    assert_eq!(p.m.lib.ng, 3, "(17) is Rock");
    let rock = (0..3)
        .find(|&g| p.m.lib.genres[g].name.get() == b"Rock")
        .unwrap() as u8;
    assert_eq!(p.m.lib.genres[usize::from(rock)].other, 2, "two artists");
    let r = p.spot(Hit::Music(Target::Genre(rock))).unwrap();
    tap(&mut p, r.x + 30, r.y + r.h / 2);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"2 artists, 2 songs".to_vec()), "{t:?}");
    let r = p.spot(Hit::Music(Target::PlayAll)).unwrap();
    tap(&mut p, r.x + 10, r.y + 10);
    // the queue is the genre's two songs
    let mut asked = None;
    for _ in 0..4 {
        let Some(a) = p.card_ask() else { break };
        if a.what == b"CARDQUEUE" {
            asked = Some(p.m.qn);
            break;
        }
        p.net_answer(true, b"P 0 3 10\n", &cx);
    }
    assert_eq!(asked, Some(2));
}

/// R763: Song details' Rating row steps a song's stars by tap, kept in the
/// store by the song's title and length, so a new program reads them back.
#[test]
fn a_song_s_rating_is_set_and_kept() {
    use rp_pim::store::Store;
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(pim));
    let mut p = music_program(&cx, 1);
    // the menu's Song details for the song playing
    tap(&mut p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    let r = rp_app::menu::Menu::row(6, 2);
    tap(&mut p, r.x + 20, r.y + 20);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Not rated".to_vec()), "{t:?}");
    for _ in 0..4 {
        let (row, _) = p.m.rating_row.unwrap();
        let (x, y) = (row.x + 10, row.y + 10);
        p.event(Event::PenDown { x, y }, &cx);
        p.event(Event::PenUp { x, y }, &cx);
        draw_in(&mut p, &cx);
    }
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"4 stars".to_vec()), "{t:?}");
    let mut q = music_program(&cx, 1);
    q.view().read_ratings(&cx);
    assert_eq!(q.view().rating(1), 4);
    assert_eq!(q.view().rating(0), 0);
}

/// R763: Songs' search: a tap on its field brings the keyboard; what is
/// typed keeps the songs whose title, artist, album or genre hold it; a
/// match tapped plays the matches as the queue; Done puts the keyboard
/// away with the matches kept.
#[test]
fn songs_search_finds_by_any_word() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.m.lib.take(b"0|Enjoy the Silence|Depeche|Violator|1|60|Synthpop\n1|Blue Monday|New Order|Power|2|61|Dance\n2|Halo|Depeche|Violator|3|62|Synthpop\n");
    p.view().app_tab(Tab::Songs);
    draw(&mut p);
    assert!(p.keyboard().is_none());
    let r = p.spot(Hit::Music(Target::Search)).expect("the field");
    tap(&mut p, r.x + 20, r.y + 20);
    assert_eq!(p.keyboard(), Some(rp_app::Field::Line));
    for c in b"depe" {
        p.event(Event::Char(*c), &cx);
    }
    let t = texts(&draw(&mut p));
    assert!(
        t.contains(&b"Enjoy the Silence".to_vec()) && t.contains(&b"Halo".to_vec()),
        "{t:?}"
    );
    assert!(!t.contains(&b"Blue Monday".to_vec()), "{t:?}");
    assert!(
        !t.contains(&b"Z".to_vec()),
        "no letter rail over the matches: {t:?}"
    );
    p.event(Event::Done, &cx);
    assert!(p.keyboard().is_none());
    let r = p.spot(Hit::Music(Target::Song(2))).unwrap();
    tap(&mut p, r.x + 30, r.y + r.h / 2);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDQUEUE");
    assert_eq!(p.m.qn, 2, "the two matches");
    // typed again: nothing matches
    let r = p.spot(Hit::Music(Target::Search)).unwrap();
    tap(&mut p, r.x + 20, r.y + 20);
    for _ in 0..4 {
        p.event(Event::Delete, &cx);
    }
    for c in b"zzz" {
        p.event(Event::Char(*c), &cx);
    }
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"No songs match".to_vec()), "{t:?}");
}

/// R763: playlists: the card's listed at Songs' top once the library is;
/// one opened reads its songs and plays them; the queue kept as one by a
/// typed name; a playlist's menu deletes it.
#[test]
fn playlists_listed_opened_saved_and_deleted() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.m.lib
        .take(b"0|One|A|X|1|60|\n1|Two|B|X|2|61|\n2|Three|A|Y|1|62|\n");
    p.view().app_tab(Tab::Songs);
    // the helper's generic answer stood for the list: asked afresh
    p.m.pls_got = Got::No;
    // the card's list asked once the library is whole
    let mut asked = false;
    for _ in 0..60 {
        let Some(a) = p.card_ask() else { break };
        if a.what == b"CARDFILES" && a.arg.get() == b"pls" {
            asked = true;
            p.net_answer(true, b"0|Road trip.m3u8\n1|Mix.m3u\n", &cx);
            break;
        }
        p.net_answer(false, b"", &cx);
    }
    assert!(asked);
    let t = texts(&draw(&mut p));
    assert!(
        t.contains(&b"Road trip".to_vec()) && t.contains(&b"Mix".to_vec()),
        "{t:?}"
    );
    let r = p.spot(Hit::Music(Target::Playlist(1))).unwrap();
    tap(&mut p, r.x + 30, r.y + r.h / 2);
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLS"[..], &b"1"[..]));
    p.net_answer(true, b"2\n0\n9\n", &cx);
    let t = texts(&draw(&mut p));
    assert!(
        t.contains(&b"2 songs".to_vec()),
        "a song past the library left out: {t:?}"
    );
    let r = p.spot(Hit::Music(Target::PlayAll)).unwrap();
    tap(&mut p, r.x + 10, r.y + 10);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDQUEUE");
    assert_eq!(p.m.qn, 2);
    assert_eq!(p.m.qsend[0][0], 2);
    // the queue as the player has it, then kept by name
    p.net_answer(true, b"P 2 3 10\nQ 0 2 0\n", &cx);
    p.m.queue[..2].copy_from_slice(&[2, 0]);
    p.m.qlen = 2;
    p.m.detail = None;
    tap(&mut p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    let r = rp_app::menu::Menu::row(6, 4);
    tap(&mut p, r.x + 20, r.y + 20);
    assert_eq!(p.keyboard(), Some(rp_app::Field::Name));
    assert_eq!(p.softkeys(), ("Cancel", ""));
    for _ in 0..12 {
        p.event(Event::Delete, &cx);
    }
    for c in b"Gym/" {
        p.event(Event::Char(*c), &cx);
    }
    p.event(Event::Done, &cx);
    assert!(p.keyboard().is_none());
    let mut saved = None;
    for _ in 0..8 {
        let Some(a) = p.card_ask() else { break };
        if a.what == b"CARDPLSSAVE" {
            saved = Some(a.arg.get().to_vec());
            let mut b = [0u8; 8];
            let n = p.net_body(0, &mut b, &cx);
            assert_eq!(&b[..n], &[2, 0]);
            p.net_answer(true, b"", &cx);
            break;
        }
        p.net_answer(false, b"", &cx);
    }
    assert_eq!(
        saved.as_deref(),
        Some(&b"2 Gym.m3u8"[..]),
        "the slash dropped"
    );
    // a playlist's menu: its last action deletes it
    let r = p.spot(Hit::Music(Target::Playlist(0))).or_else(|| {
        draw(&mut p);
        p.spot(Hit::Music(Target::Playlist(0)))
    });
    p.m.detail = Some(music_app::Detail::Playlist(0));
    p.m.pls_for = Some(0);
    let _ = r;
    tap(&mut p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"Delete this playlist".to_vec()), "{t:?}");
    let r = rp_app::menu::Menu::row(5, 4);
    tap(&mut p, r.x + 20, r.y + 20);
    assert_eq!(p.m.detail, None);
    let mut dropped = false;
    for _ in 0..8 {
        let Some(a) = p.card_ask() else { break };
        if a.what == b"CARDPLSDROP" {
            dropped = a.arg.get() == b"0";
            break;
        }
        p.net_answer(false, b"", &cx);
    }
    assert!(dropped);
}

/// R763: a held Up Next row's Move up and Move down (Windows Media Player's
/// Now Playing list) are the player's `up n` and `down n`.
#[test]
fn up_next_rows_move_up_and_down() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 1 3 10 00000000 0 0 70\nQ 0 01020304\n", &cx);
    p.view().app_tab(Tab::Now);
    draw_in(&mut p, &cx);
    let r = p
        .spot(Hit::Music(Target::Queue(3)))
        .expect("an Up Next row");
    for (k, word) in [(4u8, &b"up 3"[..]), (5, b"down 3")] {
        let (x, y) = (r.x + 30, r.y + r.h / 2);
        p.event(Event::PenDown { x, y }, &ctx(1000));
        p.event(Event::Tick, &ctx(1300));
        p.event(Event::Tick, &ctx(1520));
        p.event(Event::PenUp { x, y }, &ctx(1600));
        let t = texts(&draw(&mut p));
        assert!(t.contains(&b"Move up".to_vec()), "{t:?}");
        let row = rp_app::menu::Menu::row(6, k);
        tap(&mut p, row.x + 20, row.y + 20);
        let a = p.card_ask().unwrap();
        assert_eq!(a.arg.get(), word);
        p.net_answer(true, b"P 1 3 10 00000000 0 0 70\nQ 0 01020304\n", &cx);
        draw_in(&mut p, &cx);
    }
}

/// R763: a held song's Delete from card asks first: Cancel keeps it;
/// Delete sends `CARDDEL n`, and once done the library and the player's
/// queue are read again (the card's list renumbered).
#[test]
fn a_song_is_deleted_from_the_card_only_when_confirmed() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.view().app_tab(Tab::Songs);
    draw_in(&mut p, &cx);
    let h = (0..40u8)
        .map(|n| Hit::Music(Target::Song(n)))
        .find(|&h| p.spot(h).is_some())
        .expect("a song row");
    let r = p.spot(h).unwrap();
    let Hit::Music(Target::Song(s)) = h else {
        unreachable!()
    };
    let held = |p: &mut Pages| {
        let (x, y) = (r.x + 30, r.y + r.h / 2);
        p.event(Event::PenDown { x, y }, &ctx(1000));
        p.event(Event::Tick, &ctx(1300));
        p.event(Event::Tick, &ctx(1520));
        p.event(Event::PenUp { x, y }, &ctx(1600));
        let row = rp_app::menu::Menu::row(5, 4);
        tap(p, row.x + 20, row.y + 20);
    };
    held(&mut p);
    assert_eq!(p.softkeys(), ("Cancel", "Delete"));
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"DELETE FROM THE SD CARD".to_vec()), "{t:?}");
    // Cancel: nothing asked
    let c = super::music_app::confirm_key(false);
    tap(&mut p, c.x + 10, c.y + 10);
    assert!(p.card_ask().is_none_or(|a| a.what != b"CARDDEL"));
    p.asking = None;
    held(&mut p);
    key(&mut p, Key::SoftRight);
    let mut a = p.card_ask().unwrap();
    while a.what != b"CARDDEL" {
        p.net_answer(true, b"P 0 3 10\n", &cx);
        a = p.card_ask().unwrap();
    }
    assert_eq!(a.arg.get(), format!("{s}").as_bytes());
    p.net_answer(true, b"", &cx);
    assert_eq!(p.m.lib.got, Got::No, "the library read again");
    // refused (the song playing): the player's words shown
    p.m.lib.got = Got::Yes;
    p.files[0].got = Got::Yes;
    held(&mut p);
    key(&mut p, Key::SoftRight);
    let mut a = p.card_ask().unwrap();
    while a.what != b"CARDDEL" {
        p.net_answer(true, b"P 0 3 10\n", &cx);
        a = p.card_ask().unwrap();
    }
    p.net_answer(false, b"it is playing: stop it first", &cx);
    assert_eq!(
        p.m.failed.map(|f| f.get().to_vec()),
        Some(b"it is playing: stop it first".to_vec())
    );
}

/// R763: Settings' buttons (Windows Media Player's Buttons): each program
/// button's job stepped and kept in the apps' store at the place the OS's
/// loop reads (5 Calendar, 6 Contacts, 7 Record) as the button is pressed.
#[test]
fn the_music_buttons_are_kept_where_the_os_reads_them() {
    use rp_pim::store::Store;
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(pim));
    let mut p = music_program(&cx, 0);
    tap(&mut p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    let r = rp_app::menu::Menu::row(6, 6);
    tap(&mut p, r.x + 20, r.y + 20);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Calendar button".to_vec()), "{t:?}");
    // by the D-pad: the list follows the focus down to each, and Enter
    // steps it; the last row brought on screen
    for (k, steps) in [(5usize, 1), (6, 2), (7, 4)] {
        while p.m.mfocus != Some(k) {
            key(&mut p, Key::Down);
        }
        draw_in(&mut p, &cx);
        let r = p.m.mrows[k];
        assert!(
            r.h > 0 && r.y + r.h <= kit::FOOT.y + kit::FOOT.h,
            "row {k} on screen: {r:?}"
        );
        for _ in 0..steps {
            p.event(Event::Key(Key::Enter), &cx);
            draw_in(&mut p, &cx);
        }
    }
    // and by the stylus: a drag back up, a tap on the first row steps it
    let (x, y) = (200, 400);
    p.event(Event::PenDown { x, y }, &cx);
    for k in 1..=20u16 {
        p.event(Event::PenMove { x, y: y + k * 10 }, &cx);
    }
    p.event(Event::PenUp { x, y: 600 }, &cx);
    for t in 0..80 {
        p.event(Event::Tick, &ctx(5000 + t * 20));
    }
    draw_in(&mut p, &cx);
    let r = p.m.mrows[0];
    assert!(r.h > 0, "the first row back in view: {r:?}");
    let mut b = [0u8; 8];
    let guard = pim.borrow();
    assert!(rp_app::menu::load_from(
        guard.as_ref().unwrap(),
        b"Music",
        &mut b
    ));
    assert_eq!(&b[5..], &[1, 2, 4], "Play/Pause, Next song, Stop");
}

/// R763: Settings' Volume leveling (ReplayGain) tells the player at once:
/// by song, then by album, then off.
#[test]
fn volume_leveling_is_the_player_s() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    tap(&mut p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    let r = rp_app::menu::Menu::row(6, 6);
    tap(&mut p, r.x + 20, r.y + 20);
    draw(&mut p);
    while p.m.mfocus != Some(8) {
        key(&mut p, Key::Down);
    }
    draw(&mut p);
    for word in [&b"sound 1"[..], b"sound 2", b"sound 0"] {
        key(&mut p, Key::Enter);
        let a = p.card_ask().unwrap();
        assert_eq!(a.arg.get(), word);
        p.net_answer(true, b"P 0 3 10\n", &cx);
        draw(&mut p);
    }
    // the equalizer (bass: 3 x 1) and the speaker's tuning (3 x 4) ride
    // the same word, leveling kept
    key(&mut p, Key::Down);
    draw(&mut p);
    for word in [&b"sound 3"[..], b"sound 6", b"sound 9", b"sound 0"] {
        key(&mut p, Key::Enter);
        assert_eq!(p.card_ask().unwrap().arg.get(), word);
        p.net_answer(true, b"P 0 3 10\n", &cx);
        draw(&mut p);
    }
    key(&mut p, Key::Down);
    draw(&mut p);
    key(&mut p, Key::Enter);
    assert_eq!(p.card_ask().unwrap().arg.get(), b"sound 12");
}

/// R763's Open URL: the address typed and played (`CARDRADIO length`, the
/// URL as the body), the station shown in the deck's place as it connects
/// and plays (its name and the song it names), Stop the player's, and the
/// station kept first in a history the store holds.
#[test]
fn open_url_plays_a_station_and_keeps_it() {
    use rp_pim::store::Store;
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(pim));
    let mut p = music_program(&cx, 0);
    tap(&mut p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    let r = rp_app::menu::Menu::row(6, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    assert_eq!(p.keyboard(), Some(rp_app::Field::Line));
    let t = texts(&draw_in(&mut p, &cx));
    assert!(
        t.contains(&b"Stations you play are kept here".to_vec()),
        "{t:?}"
    );
    let url = b"http://ice.example.org:8000/groove";
    for &c in url {
        p.event(Event::Char(c), &cx);
    }
    p.event(Event::Done, &cx);
    assert_eq!(p.keyboard(), None);
    // the ask: the URL's length, its bytes the body
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDRADIO"[..], &b"34"[..]));
    let mut body = [0u8; 64];
    assert_eq!(p.net_body(0, &mut body, &cx), url.len());
    assert_eq!(&body[..url.len()], url);
    p.net_answer(true, b"P 255 0 0\nR c\nQ 0 \nV 40\n", &cx);
    assert!(p.m.playing.is_none(), "a station is no card song");
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Connecting".to_vec()), "{t:?}");
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(
        true,
        b"P 255 9 0\nR p Groove Radio\tSome Artist - A Song\nQ 0 \n",
        &cx,
    );
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Groove Radio".to_vec()), "{t:?}");
    assert!(t.contains(&b"Some Artist - A Song".to_vec()), "{t:?}");
    assert!(t.contains(&b"STOP".to_vec()), "{t:?}");
    // a refusal said in words
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"S 0 0\nR f 5 404\nQ 0 \n", &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"The station refused".to_vec()), "{t:?}");
    assert!(t.contains(&b"HTTP 404".to_vec()), "{t:?}");
    // kept: a second program reads the history from the store
    p.event(Event::Tick, &cx);
    let mut q = music_program(&cx, 0);
    q.view().read_stations(&cx);
    assert_eq!(q.m.stations[0].get(), url);
    // a card song clears the station
    p.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 1 3 10\nQ 0 01\n", &cx);
    assert!(p.m.station.is_none());
}
