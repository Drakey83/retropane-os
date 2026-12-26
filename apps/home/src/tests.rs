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
};

type Pim = core::cell::RefCell<Option<rp_pim::store::Store<'static>>>;

fn ctx_full(
    ms: u32,
    pics: Option<&'static Pics<'static>>,
    pim: Option<&'static Pim>,
) -> Ctx<'static, 'static> {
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
        levels: None,
    }
}

fn ctx(ms: u32) -> Ctx<'static, 'static> {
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
    p.lib.m.art = [Thumb::Failed; super::ART.len()];
    draw(&mut p);
    p
}

fn draw<P: Spots + ?Sized>(p: &mut P) -> Box<Frame> {
    draw_in(p, &ctx(0))
}

fn draw_in<P: Spots + ?Sized>(p: &mut P, cx: &Ctx) -> Box<Frame> {
    let mut f = Box::new(Frame::new());
    p.drw(&mut f, cx);
    f
}

fn key<P: Spots + ?Sized>(p: &mut P, k: Key) -> Reply {
    let r = p.ev(Event::Key(k), &ctx(0));
    draw(p);
    r
}

fn tap<P: Spots + ?Sized>(p: &mut P, x: u16, y: u16) -> Reply {
    draw(p);
    p.ev(Event::PenDown { x, y }, &ctx(0));
    let r = p.ev(Event::PenUp { x, y }, &ctx(10));
    draw(p);
    r
}

/// A program whose targets the tests tap: the ring's pages and the Music
/// app (R787c step 6: its own type).
trait Spots {
    type H: Copy + core::fmt::Debug;
    fn spot_of(&self, h: Self::H) -> Option<Rect>;
    /// Under the list's last whole row: not shown (R809).
    fn under(&self, y: u16) -> bool;
    fn ev(&mut self, e: Event, cx: &Ctx) -> Reply;
    fn drw(&mut self, f: &mut Frame, cx: &Ctx);
}

macro_rules! spots {
    ($t:ty, $h:ty) => {
        impl Spots for $t {
            type H = $h;
            fn spot_of(&self, h: $h) -> Option<Rect> {
                self.spot(h)
            }
            fn under(&self, y: u16) -> bool {
                self.s.list.under(y)
            }
            fn ev(&mut self, e: Event, cx: &Ctx) -> Reply {
                self.event(e, cx)
            }
            fn drw(&mut self, f: &mut Frame, cx: &Ctx) {
                rp_app::guard::draw_through(self, f, cx);
            }
        }
    };
}

spots!(Pages, Hit);

impl<T: Spots + ?Sized> Spots for Box<T> {
    type H = T::H;
    fn spot_of(&self, h: T::H) -> Option<Rect> {
        (**self).spot_of(h)
    }
    fn under(&self, y: u16) -> bool {
        (**self).under(y)
    }
    fn ev(&mut self, e: Event, cx: &Ctx) -> Reply {
        (**self).ev(e, cx)
    }
    fn drw(&mut self, f: &mut Frame, cx: &Ctx) {
        (**self).drw(f, cx);
    }
}

fn tap_on<P: Spots + ?Sized>(p: &mut P, h: P::H) -> Reply {
    // Below the screen: the list dragged up, as a user does.
    for _ in 0..6 {
        draw(p);
        if p.spot_of(h).is_some_and(|r| !p.under(r.y + r.h / 2)) {
            break;
        }
        if p.spot_of(h).is_some() {
            // just under the cue: a small slow drag
            p.ev(Event::PenDown { x: 240, y: 400 }, &ctx(0));
            p.ev(Event::PenMove { x: 240, y: 320 }, &ctx(300));
            p.ev(Event::PenUp { x: 240, y: 320 }, &ctx(600));
            continue;
        }
        p.ev(Event::PenDown { x: 240, y: 500 }, &ctx(0));
        p.ev(Event::PenMove { x: 240, y: 400 }, &ctx(30));
        p.ev(Event::PenMove { x: 240, y: 300 }, &ctx(60));
        p.ev(Event::PenUp { x: 240, y: 300 }, &ctx(90));
        // the list settled (a fling or the spring back past an end), as
        // a user's eye waits before the tap
        for t in 1..200 {
            if p.ev(Event::Tick, &ctx(90 + t * 16)) != Reply::Animate {
                break;
            }
        }
    }
    draw(p);
    let r = p
        .spot_of(h)
        .unwrap_or_else(|| panic!("{h:?} not on the screen"));
    tap(p, r.x + r.w / 2, r.y + r.h / 2)
}

fn swipe<P: Spots + ?Sized>(p: &mut P, x0: u16, x1: u16) -> Reply {
    swipe_at(p, x0, x1, 300)
}

/// A swipe along row `y` (System's row 300 is its volume slider, which a
/// sideways drag moves: R764).
fn swipe_at<P: Spots + ?Sized>(p: &mut P, x0: u16, x1: u16, y: u16) -> Reply {
    p.ev(Event::PenDown { x: x0, y }, &ctx(0));
    let mid = (x0 + x1) / 2;
    p.ev(Event::PenMove { x: mid, y: y + 3 }, &ctx(20));
    p.ev(Event::PenMove { x: x1, y: y + 5 }, &ctx(40));
    let r = p.ev(Event::PenUp { x: x1, y: y + 5 }, &ctx(60));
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

/// R809 (the owner, 2026-12-15: "everything should fit on the page"): the
/// programs ran 52 px off the bottom.
#[test]
fn every_program_fits_the_applications_page_whole() {
    let p = on(APPLICATIONS);
    assert!(p.s.tall <= VIEW.h, "{} of {}", p.s.tall, VIEW.h);
    for k in 0..PROGRAMS.len() as u8 {
        let r = p.spot(Hit::Program(k)).expect("on the page");
        assert!(r.h >= 70 && r.w >= 48, "{k} is cut: {r:?}");
        assert!(
            r.y >= VIEW.y && r.bottom() <= VIEW.bottom(),
            "{k} runs off: {r:?}"
        );
    }
}

#[test]
fn a_page_taller_than_its_window_scrolls_by_d_pad_and_pen() {
    let page = (0..PAGES.len() as u8)
        .find(|&k| on(k).s.tall > VIEW.h)
        .expect("a page that scrolls");
    let mut p = on(page);
    for _ in 0..12 {
        key(&mut p, Key::Down);
    }
    assert!(p.s.list.offset() > 0);
    // The pen drags the page 1:1.
    let mut p = on(page);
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
        p.lib
            .icons
            .iter()
            .enumerate()
            .all(|(i, pic)| pic.is_some() == wanted(i as u8))
    );
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDFILES"[..], &b"mus"[..]));
    p.net_answer(true, b"0|Blue Monday.mp3\n1|Violator.mp3\n", &cx);
    draw_in(&mut p, &cx);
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
    assert_eq!(p.lib.m.lib.n, 2);
    let f = draw_in(&mut p, &cx);
    assert!(
        texts(&f).contains(&b"Ready: tap Play".to_vec()),
        "the first song cued, never \"Nothing playing\" with songs on the card (R755)"
    );
    // A song tapped is the player's word; its answer names the song and
    // turns Play into Pause. The song is then asked what it says of
    // itself (R749): nothing here, so the file's name stands.
    p.lib.m.want = Some(Want::Song(1));
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"1"[..]));
    p.net_answer(true, b"P 1 0 0\n", &cx);
    let says_nothing = |p: &mut Pages, n: &[u8]| {
        let a = p.card_ask().unwrap();
        assert_eq!((a.what, a.arg.get()), (&b"CARDSONG"[..], n));
        p.net_answer(true, b"\n\n\n0 - -\n", &cx);
    };
    says_nothing(&mut p, b"1");
    // (then the card's other album's cover, K1: none here)
    while let Some(a) = p.card_ask() {
        assert_eq!(a.what, b"CARDART");
        p.net_answer(false, b"", &cx);
    }
    let f = draw_in(&mut p, &cx);
    let t = texts(&f);
    assert!(t.contains(&b"Playing".to_vec()) && t.contains(&b"Pause".to_vec()));
    assert!(t.contains(&b"Violator.mp3".to_vec()));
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
    // The player gone: nothing plays; the first song shown cued for Play,
    // and why the one asked for didn't (R805: here too, not only the app).
    p.lib.m.want = Some(Want::Song(0));
    p.card_ask().unwrap();
    p.net_answer(false, b"", &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(
        t.iter().any(|l| l.starts_with(b"Couldn't play: the card")),
        "{t:?}"
    );
    assert!(t.contains(&b"Play".to_vec()), "{t:?}");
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
    p.lib.m.lib.add(0, b"0|one|A|B|1|60\n1|two|A|B|2|60\n");
    p
}

/// The deck's baked pieces given, as the card gives them (blank layers of
/// the right sizes).
fn give_art(p: &mut super::media::Media, cx: &Ctx) {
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
fn give_arm(p: &mut super::media::Media, cx: &Ctx) {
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
        // R1067: none kept finished yet; then this one is
        if matches!(a.what, b"CARDART" | b"CARDARTPUT") {
            p.net_answer(true, if a.what == b"CARDART" { &[7; 8] } else { b"" }, cx);
            continue;
        }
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
    assert!(matches!(p.lib.m.cover, Thumb::Made(_)));
    let Thumb::Made(first) = p.lib.m.cover else {
        unreachable!()
    };
    assert_eq!(
        (first.w, first.h),
        (kit::MUSIC_SLEEVE / 2, kit::MUSIC_SLEEVE),
        "the sleeve's size"
    );
    // The deck's pieces read (as from the card): the deck drawn, the
    // cover on its sleeve, the record's layers, the turned label, the orbs.
    give_art(&mut p.lib, &cx);
    p.lib.m.playing = p.lib.m.playing.map(|mut q| {
        q.held = false;
        q
    });
    let f = draw_in(&mut p, &cx);
    let has = |pred: &dyn Fn(&Cmd) -> bool| f.cmds().any(pred);
    assert!(
        has(&|c| matches!(c, Cmd::Pic16 { pic, .. } if *pic == first)),
        "the cover on the sleeve"
    );
    let Thumb::Made(rb) = p.lib.m.art[0] else {
        unreachable!()
    };
    assert!(has(&|c| matches!(c, Cmd::Cover { pic, color, .. }
            if *pic == rb && *color == rp_app::kit::keep(0xFF00_0000))));
    let (label, turn) = p.lib.m.label.expect("the label turned");
    assert!(has(&|c| matches!(c, Cmd::Pic { pic, .. } if *pic == label)));
    assert!(
        has(&|c| matches!(c, Cmd::Pic { pic, .. } if Thumb::Made(*pic) == p.lib.m.art[7])),
        "Pause, as it plays"
    );
    // it turns with the clock, and the deck keeps moving while it plays
    let mut later = ctx_full(0, cx.pics, None);
    later.ms = cx.ms + 900;
    draw_in(&mut p, &later);
    assert_eq!(
        p.lib.m.label.unwrap().1,
        turn.wrapping_add(128),
        "half a turn in 0.9 s"
    );
    assert!(matches!(p.event(Event::Tick, &cx), Reply::Animate));
    // the plain card again (as with an old card): its 96-pixel spot shows
    // the page's picture, never the sleeve's cover stretched
    p.lib.m.art = [Thumb::Failed; super::ART.len()];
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
    assert_eq!(p.lib.m.cover, Thumb::No);
    feed(&mut p, &cx, b"CARDCOVER", &[0x55; 64], 64);
    assert_eq!(p.lib.m.cover, Thumb::Failed);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"one.mp3".to_vec()) && t.contains(&b"Someone".to_vec()));
    assert!(
        p.card_ask().is_none(),
        "a failed cover is not asked for again"
    );
}

/// R1059 (found on the preview, 2026-12-24: the hero drawn at two moments was
/// the same picture): stepped as the shell steps a program, only while it
/// answers Animate or Wait. A station playing as Today's card opens, its deck's
/// pictures not in yet at the first tick: the record comes out, its bars
/// follow the sound, and it goes on by itself.
#[test]
fn a_station_keeps_its_hero_moving_by_itself() {
    let pool = pics();
    let lev = |ms| Ctx {
        levels: Some(0x5555_5555),
        ..ctx_full(ms, Some(pool), None)
    };
    let mut p = on(super::MUSIC);
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(
        true,
        b"P 255 12 0 00000000 0 0 0\nQ 0 \nR p Groove FM\tThe Artist - The Song\nV 40\n",
        &lev(900),
    );
    p.lib.m.art = [Thumb::No; super::ART.len()];
    let (mut ms, mut ticks) = (1_000, 0);
    let mut next = true;
    for k in 0..60 {
        if k == 3 {
            give_art(&mut p.lib, &lev(ms));
        }
        ms += 30;
        if next {
            ticks += 1;
            next = matches!(p.event(Event::Tick, &lev(ms)), Reply::Animate | Reply::Wait);
        }
    }
    assert_eq!(ticks, 60, "stepped to the end");
    assert_eq!(p.lib.m.out, 100, "the record out");
    assert!(p.lib.m.bars.iter().all(|&b| b > 0), "{:?}", p.lib.m.bars);
}

/// R1059 (the owner, 2026-12-24, kit 11: "the radio hero is NOT
/// animating"): Today's music card with a station and no cover: from one
/// moment to the next its label's pixels change and its eight bars follow
/// the sound, and the page has room left for the shell's own commands.
#[test]
fn a_station_on_todays_card_is_seen_to_move() {
    let pool = pics();
    let lev = |ms, levels| Ctx {
        levels: Some(levels),
        ..ctx_full(ms, Some(pool), None)
    };
    let mut p = on(super::MUSIC);
    give_art(&mut p.lib, &lev(0, 0));
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(
        true,
        b"P 255 12 0 00000000 0 0 0\nQ 0 \nR p Groove FM\tThe Artist - The Song\nV 40\n",
        &lev(900, 0),
    );
    let mut ms = 1_000;
    let mut seen: std::vec::Vec<(std::vec::Vec<u32>, std::vec::Vec<u16>)> = std::vec::Vec::new();
    for (k, levels) in [0x1111_1111, 0xCCCC_CCCC, 0x4444_4444]
        .into_iter()
        .enumerate()
    {
        for _ in 0..(if k == 0 { 60 } else { 9 }) {
            ms += 50;
            assert_eq!(p.event(Event::Tick, &lev(ms, levels)), Reply::Animate);
        }
        let f = draw_in(&mut *p, &lev(ms, levels));
        let n = f.cmds().count();
        assert!(!f.overflowed() && n <= 216, "{n} commands");
        let label = p.lib.m.label.expect("the label").0;
        assert!(
            f.cmds()
                .any(|c| matches!(c, Cmd::Pic { pic, .. } if *pic == label))
        );
        let bars = f
            .cmds()
            .filter_map(|c| match c {
                Cmd::Fill { r, .. } if r.w == 10 && r.x > 300 => Some(r.h),
                _ => None,
            })
            .collect();
        seen.push((pool.read(label, <[u32]>::to_vec).unwrap(), bars));
    }
    for w in seen.windows(2) {
        let moved = w[0].0.iter().zip(&w[1].0).filter(|(a, b)| a != b).count();
        assert!(moved > 800, "{moved} of the label's pixels moved");
        assert_eq!((w[0].1.len(), w[1].1.len()), (8, 8), "eight bars");
        assert_ne!(w[0].1, w[1].1, "the bars follow the sound");
    }
}

/// K1 (R813): the deck and four albums whole on one page: those played
/// lately but the one playing, then the library's; a tap plays one, LIBRARY
/// opens the app on its albums; kept for the next opening.
#[test]
fn the_music_card_is_the_deck_and_four_albums_whole() {
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = rp_pim::store::Store::new(mem);
    s.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, Some(pics()), Some(pim));
    let mut p = music_playing(&cx, 0);
    let lib: std::string::String = (0..12)
        .map(|k| format!("{k}|Song {k}|Who|Album {}|1|60\n", k / 2))
        .collect();
    p.lib.m.lib.add(0, lib.as_bytes());
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"YOUR ALBUMS".to_vec()), "{t:?}");
    assert!(p.s.tall <= p.s.view.h, "whole: {} {}", p.s.tall, p.s.view.h);
    for song in [2, 4, 6, 8, 10] {
        p.lib.m.playing.as_mut().unwrap().n = song;
        draw_in(&mut p, &cx);
    }
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"PLAYED LATELY".to_vec()), "{t:?}");
    let name = |p: &Pages, al: u8| p.lib.m.lib.albums[usize::from(al)].name.get().to_vec();
    let (albums, n, _) = p.view().card_albums();
    let names: Vec<_> = albums[..n].iter().map(|&al| name(&p, al)).collect();
    assert_eq!(names, [b"Album 4", b"Album 3", b"Album 2", b"Album 1"]);
    // the covers asked for one at a time, the first shown first
    tap_on(&mut p, Hit::Music(Target::Album(albums[1])));
    let m = &p.lib.m;
    assert_eq!((m.qn, m.qsend[0][0], m.detail), (2, 6, None));
    assert!(matches!(
        tap_on(&mut p, Hit::Music(Target::Library)),
        Reply::Open(Place::MusicLibrary)
    ));
    // opened again: the same albums, from the store
    let mut q = music_playing(&cx, 10);
    q.lib.m.lib.add(0, lib.as_bytes());
    assert!(q.reopen(0));
    draw_in(&mut q, &cx);
    assert_eq!(q.lib.m.lately, p.lib.m.lately);
    assert_eq!(q.view().card_albums().0, albums);
}

/// R931 (the owner, 2026-12-21: the Music card's "played lately" albums had
/// no covers until the music stopped, "they should be able to do it at the
/// same time"): with a song playing and the deck moving, the card's album
/// covers are asked for.
#[test]
fn the_cards_covers_come_while_a_song_plays() {
    let store = pics();
    let cx0 = ctx_full(0, Some(store), None);
    let mut p = music_playing(&cx0, 0);
    let lib: std::string::String = (0..12)
        .map(|k| format!("{k}|Song {k}|Who|Album {}|1|60\n", k / 2))
        .collect();
    p.lib.m.lib.add(0, lib.as_bytes());
    give_art(&mut p.lib, &cx0);
    let mut ms = 0;
    let mut asked: Vec<std::string::String> = Vec::new();
    let mut covers = 0;
    for _ in 0..300 {
        ms += 16;
        let cx = ctx_full(ms, Some(store), None);
        draw_in(&mut p, &cx);
        p.event(Event::Tick, &cx);
        for _ in 0..4 {
            let Some(a) = p.card_ask() else { break };
            let what = std::string::String::from_utf8_lossy(a.what).into_owned();
            let arg = std::string::String::from_utf8_lossy(a.arg.get()).into_owned();
            asked.push(format!("{what} {arg}"));
            match a.what {
                b"CARDPLAY" => p.net_answer(true, b"P 0 30 100 f0804c21\n", &cx),
                b"CARDSONG" => p.net_answer(true, b"\n\n\n0 - -\n", &cx),
                b"CARDART" => p.net_answer(true, &[7; 8], &cx),
                b"CARDARTPUT" => p.net_answer(true, b"", &cx),
                b"CARDCOVER" => {
                    // a piece of the album's cover at the place asked
                    covers += 1;
                    let at: usize = arg.rsplit(' ').next().unwrap().parse().unwrap_or(0);
                    let mut body = (COVER_JPEG.len() as u32).to_le_bytes().to_vec();
                    body.extend_from_slice(
                        &COVER_JPEG[at.min(COVER_JPEG.len())..(at + 700).min(COVER_JPEG.len())],
                    );
                    p.net_answer(true, &body, &cx)
                }
                _ => p.net_answer(false, b"", &cx),
            };
        }
    }
    assert!(p.lib.m.playing.is_some_and(|q| !q.held), "still playing");
    assert!(covers > 0, "no cover asked while it played: {asked:?}");
    let (albums, n, _) = p.view().card_albums();
    let shown = albums[..n]
        .iter()
        .filter(|&&al| {
            let m = &p.lib.m;
            (0..m.sleeves.len())
                .any(|k| m.sleeve_of[k] == al && matches!(m.sleeves[k], Thumb::Made(_)))
        })
        .count();
    assert_eq!(
        shown, n,
        "every card album's cover in while it played: {asked:?}"
    );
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
    p.lib.take_list(2, b"0|a.jpg\n1|b.jpg\n2|c.jpg\n");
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
    p.lib.take_list(2, b"0|a.jpg\n1|b.jpg\n");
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
    p.lib.take_list(2, b"0|a.jpg\n1|b.jpg\n");
    tap_on(&mut p, Hit::Picture(1));
    draw_in(&mut p, &cx);
    assert!(p.spot(Hit::MakeCover).is_none(), "nothing plays: no key");
    p.lib.m.playing = super::playing_of(b"P 3 10 100\n");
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
    p.lib.icons_got = Got::Yes;
    p.lib.take_list(2, b"0|a.jpg\n");
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDFILE"[..], &b"0 pic 0"[..]));
    // Not a JPEG: that picture fails and is not asked again.
    let mut body = 8u32.to_le_bytes().to_vec();
    body.extend_from_slice(b"notjpeg!");
    p.net_answer(true, &body, &cx);
    assert!(p.card_ask().is_none());
    assert_eq!(p.lib.thumbs[0], Thumb::Failed);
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
    assert_eq!(tap_on(&mut p, Hit::Status(0)), Reply::Open(Place::App(5)));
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
        p.lib.take_list(0, b"0|x.mp3\n");
        p.lib.take_list(1, b"0|y.mp4\n");
        p.lib.take_list(2, b"0|z.jpg\n1|w.jpg\n");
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
    p.lib.m.art = [Thumb::No; super::ART.len()];
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDSONG", "the song before the art");
    p.net_answer(true, b"\n\n\n0 - -\n", &cx);
    for (k, (stem, w, h, _)) in super::ART[..super::DOCK_GO].iter().enumerate() {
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
    let Thumb::Made(rb) = p.lib.m.art[0] else {
        panic!("the record's black not taken")
    };
    assert_eq!((rb.w, rb.h), (super::ART[0].1, super::ART[0].2));
    let pics = cx.pics.unwrap();
    assert_eq!(
        pics.read(rb, |px| (px[0], px[5])),
        Some((0, 5)),
        "its words as sent"
    );
    assert!(matches!(p.lib.m.art[2], Thumb::Made(_)));
    assert_eq!(p.lib.m.art[3], Thumb::Failed, "the wrong size is not taken");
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
    give_art(&mut p.lib, &cx);
    let arm = |p: &Pages| {
        super::ARM
            .iter()
            .all(|&k| matches!(p.lib.m.art[k], Thumb::Made(_)))
    };
    // place 0 drawn, place 1 already read ahead
    assert_eq!((p.lib.m.arm_at, p.lib.m.arm_in_at), (0, 1));
    assert!(arm(&p) && p.card_ask().is_none());
    // the song reaches the second sixteenth: swapped in that answer, and
    // the third read ahead
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 16 70\n", &cx);
    assert_eq!((p.lib.m.arm_at, p.lib.m.arm_in_at), (1, 2));
    assert!(arm(&p), "the arm drawn through the step");
    // a seek half way: the old arm stays drawn while place 7 is read
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 120 500\n", &cx);
    assert_eq!((p.lib.m.arm_at, p.lib.m.arm_in_at), (1, 7));
    assert!(arm(&p), "the old arm drawn while the seek's place comes");
    let (_, w, h, _) = super::ART[4];
    let layer = vec![0u8; usize::from(w) * usize::from(h) * 4];
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPACK"[..], &b"MUS7B"[..]));
    p.net_answer(true, &layer, &cx);
    assert_eq!(p.lib.m.arm_at, 1, "half a pair is not swapped in");
    assert_eq!(p.card_ask().unwrap().arg.get(), b"MUS7W");
    p.net_answer(true, &layer, &cx);
    assert_eq!(
        (p.lib.m.arm_at, p.lib.m.arm_in_at),
        (7, 8),
        "in as it lands, the next read ahead"
    );
    assert!(arm(&p));
    // the last sixteenth is the last place, nothing read past it
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 239 1000\n", &cx);
    give_arm(&mut p.lib, &cx);
    assert_eq!(p.lib.m.arm_at, 15);
    assert_eq!(p.lib.m.arm_in_at, super::ARM_NONE);
    assert!(arm(&p) && p.card_ask().is_none());
}

/// R708: the deck moves with the sound. The player's meters are read from
/// its answer and drawn as bars that rise at once and fall smoothly with
/// their peak caps; the needle lowers once the record is out and lifts
/// when the song is held; the glass floor mirrors the record.
#[test]
fn the_deck_moves_with_the_sound() {
    let store = pics();
    let cx = ctx_full(0, Some(store), None);
    let mut ms = 0;
    let mut tick = |p: &mut Pages, gone: u32, levels: Option<u32>| {
        ms += gone;
        let mut cx = ctx_full(ms, Some(store), None);
        cx.levels = levels;
        p.event(Event::Tick, &cx);
    };
    let mut p = music_playing(&cx, 0);
    p.card_ask();
    p.net_answer(true, b"\n\n\n0 - -\n", &cx);
    give_art(&mut p.lib, &cx);
    // the player's meters, as eight hex digits
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 30 100 f0804c21\n", &cx);
    assert_eq!(p.lib.m.playing.unwrap().meters, [15, 0, 8, 0, 4, 12, 2, 1]);
    // an older player's answer has none: silent bars, not an error
    assert_eq!(super::playing_of(b"P 0 30 100\n").unwrap().meters, [0; 8]);
    // a tick: bars up at once, the needle on its way down
    tick(&mut p, 16, None);
    assert_eq!(p.lib.m.bars[0], 15 * 16);
    let peak = p.lib.m.peaks[0];
    for _ in 0..40 {
        tick(&mut p, 16, None);
    }
    assert_eq!(p.lib.m.out, 100, "the record out");
    assert_eq!(p.lib.m.land, 100, "the needle down on it");
    // quiet now: the bar falls in steps, its cap slower behind it
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 31 101 00000000\n", &cx);
    tick(&mut p, 16, None);
    assert!(
        p.lib.m.bars[0] < 15 * 16 && p.lib.m.bars[0] > 0,
        "falls, not drops"
    );
    assert!(
        p.lib.m.peaks[0] > p.lib.m.bars[0] && p.lib.m.peaks[0] <= peak,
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
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"H 0 31 101 00000000\n", &cx);
    for _ in 0..90 {
        tick(&mut p, 16, None);
    }
    assert_eq!(p.lib.m.land, 0, "the needle lifted");
    assert_eq!(p.lib.m.bars, [0; 8]);
    assert_eq!(p.lib.m.peaks, [0; 8]);
    // R813: by the clock. A frame 160 ms late moves the motion as far as
    // ten on time, and a frame sooner than a step moves it nothing
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 31 101 00000000\n", &cx);
    // (from rest it starts with one step, however long it rested)
    tick(&mut p, 200, None);
    assert!((1..=16).contains(&p.lib.m.land), "{}", p.lib.m.land);
    let from = (p.lib.m.land, p.lib.m.bars);
    tick(&mut p, 5, None);
    assert_eq!((p.lib.m.land, p.lib.m.bars), from);
    for _ in 0..10 {
        tick(&mut p, 16, None);
    }
    let on_time = p.lib.m.land;
    (p.lib.m.land, p.lib.m.bars) = from;
    tick(&mut p, 160, None);
    assert_eq!(p.lib.m.land, on_time);
    assert!(on_time > 0);
    // the levels the shell tells of move the meters with no question asked
    tick(&mut p, 16, Some(0x1000_000f));
    assert_eq!((p.lib.m.bars[0], p.lib.m.bars[7]), (15 * 16, 16));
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
    p.lib.m.art = [Thumb::No; super::ART.len()];
    let t = texts(&draw_in(&mut p, &cx));
    assert!(
        !t.contains(&b"Nothing playing".to_vec())
            && !t.contains(&b"Tap a song to play it".to_vec()),
        "no plain card's words while the deck arrives"
    );
    // an old card: the plain card, for good
    p.lib.m.art[0] = Thumb::Failed;
    assert!(p.view().deck_failed());
    // read ahead: from another page the first ask past the icons is a piece
    let mut q = on(super::VIDEOS);
    q.lib.m.art = [Thumb::No; super::ART.len()];
    q.lib.icons_got = super::Got::Yes;
    q.lib.files[1].got = super::Got::Yes;
    assert!(matches!(q.lib.next_ask(), Some(Ask::Art(0))));
}

/// R755 (the owner, kit os-0025: "the top half of the buttons were
/// transparent"): the transport is the mock-up's painted pill of black
/// glass, one picture; no translucent fill lies over the bar (a fill shows
/// the wallpaper under its color, whatever was drawn, `Cmd::Fill`).
#[test]
fn the_transport_is_the_painted_glass_and_nothing_translucent_fills_over_it() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    give_art(&mut p.lib, &cx);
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
    assert_eq!(a.what, b"CARDART", "the cover before the refresh");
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

/// The battery's key on System (R707's reading, Windows Mobile's Power
/// page as one word): "..." unread, its level off the dock, CHARGING on
/// the dock until full, then FULL.
#[test]
fn system_shows_the_batterys_charge() {
    let mut p = on(SYSTEM);
    assert!(texts(&draw(&mut p)).contains(&b"...".to_vec()));
    for (charge, word) in [
        ((84, false), &b"84%"[..]),
        ((40, true), b"CHARGING"),
        ((100, true), b"FULL"),
    ] {
        let mut sys = p.sys;
        sys.charge = Some(charge);
        let _ = rp_app::Program::system(&mut *p, &sys);
        assert!(texts(&draw(&mut p)).contains(&word.to_vec()), "{charge:?}");
    }
}

/// R1109 (run 4 of 2026-12-25: the Music page at 26.5 fps as it came up): each
/// thing asked of the card draws the page again, so all it asks before its
/// covers is read ahead (`rp_today::askcache::AHEAD` and `LIST`; one added
/// here belongs there too), and its covers come in one go.
#[test]
fn the_music_page_asks_only_for_what_is_read_ahead_then_all_its_covers() {
    let store = pics();
    let cx = ctx_full(0, Some(store), None);
    let mut p = on(MUSIC);
    let lib: std::string::String = (0..12)
        .map(|k| format!("{k}|Song {k}|Who|Album {}|1|60\n", k / 2))
        .collect();
    p.lib.m.lib.add(0, lib.as_bytes());
    p.lib.m.lib.got = super::Got::Yes;
    p.lib.icons_got = super::Got::Yes;
    give_art(&mut p.lib, &cx);
    let (mut before, mut covers) = (Vec::new(), Vec::new());
    for frame in 1..12 {
        let cx = ctx_full(30 * frame, Some(store), None);
        draw_in(&mut p, &cx);
        p.event(Event::Tick, &cx);
        let mut here = 0;
        while let Some(a) = p.card_ask() {
            let arg = std::string::String::from_utf8_lossy(a.arg.get()).into_owned();
            let ask = format!("{} {arg}", std::string::String::from_utf8_lossy(a.what));
            if a.what == b"CARDART" {
                here += 1;
                let side: usize = arg.split(' ').next().unwrap().parse().unwrap();
                p.net_answer(true, &vec![5; side * side * 2], &cx);
                continue;
            }
            before.push(ask);
            match a.what {
                b"CARDPLAY" => p.net_answer(true, b"S\n", &cx),
                b"CARDFILES" => p.net_answer(true, b"0|a.mp3\n", &cx),
                _ => p.net_answer(false, b"", &cx),
            };
            break;
        }
        if here > 0 {
            covers.push(here);
        }
    }
    let read_ahead = [
        "CARDFILES mus",
        "CARDPLAY state",
        "CARDPACK MUS1B",
        "CARDPACK MUS1W",
    ];
    assert_eq!(before, read_ahead);
    assert_eq!(covers, [4], "its four covers in one frame");
}

/// R1143 (the owner, 2026-12-25, kit 19: "backing out of the fulscreen
/// music app, while the radio is playing", the card said "01 Test
/// tones.mp3, Ready: tap Play"): a station tuned in the app while the card
/// waited behind it is on the card once it is back, with no key pressed.
#[test]
fn a_station_started_in_the_app_is_on_the_card_when_it_comes_back() {
    // on the deck, and on the plain card of a card without its pieces
    for deck in [true, false] {
        station_from_the_app(deck);
    }
}

fn station_from_the_app(deck: bool) {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_playing(&cx, 0);
    p.lib.m.playing = None;
    if deck {
        give_art(&mut p.lib, &cx);
    }
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Ready: tap Play".to_vec()), "{t:?}");
    // the app over it, a station tuned there; the card on the same page
    let music = rp_app::INTENT_PAGE + MUSIC;
    for intent in [0, music] {
        p.lib.m.asked_player = true;
        assert!(p.reopen(intent), "{intent}");
        assert!(!p.lib.m.asked_player, "the player asked again");
    }
    for ms in (0..4_000).step_by(16) {
        let cx = ctx_full(ms, cx.pics, None);
        p.event(Event::Tick, &cx);
        draw_in(&mut p, &cx);
        while let Some(a) = p.card_ask() {
            if a.what == b"CARDPLAY" {
                p.net_answer(
                    true,
                    b"P 255 12 0 35a7c2e1 0 0 0\nQ 0 \nR p Groove FM\tOne Band - First\nV 40\n",
                    &cx,
                );
            } else {
                p.net_answer(false, b"", &cx);
            }
        }
    }
    let t = texts(&draw_in(&mut p, &cx));
    assert!(!t.contains(&b"Ready: tap Play".to_vec()), "{t:?}");
    assert!(
        t.iter().any(|t| t.windows(9).any(|w| w == b"Groove FM")),
        "the station on the card: {t:?}"
    );
}
