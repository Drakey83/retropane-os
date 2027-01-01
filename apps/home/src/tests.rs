//! The ring's pages driven as the D-pad, the stylus and a finger drive
//! them (the rule of 2026-12-03: every screen by both), turned by swipe,
//! softkey and D-pad, their card questions asked and answered, and the
//! agenda read from the one store.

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
    blank: &ART,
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
        motion: rp_app::system::Motion::Full,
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

/// The Games card with Half-Life played, so it is the large one.
fn played() -> Box<Pages> {
    let mut p = on(GAMES);
    p.shelf.played_at(0, 19_722 * 1440);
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
        Pages::opened(
            System::DEFAULT,
            rp_app::INTENT_EMPTY + rp_app::system::APPS.len() as u8
        )
        .page(),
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

/// R1146: the cards in the user's own order: the softkeys name the cards
/// beside, turn to them, and the dots open the card in their place.
#[test]
fn the_pages_turn_in_the_user_s_own_order() {
    use rp_app::system::RingOrder;
    let mut p = on(MUSIC);
    // Today, Music, System, Games, Applications, Videos, Pictures, Agenda.
    let sys = System {
        ring: RingOrder::of_cards(&[0, 3, 7, 1, 2, 4, 5, 6]).unwrap(),
        ..System::DEFAULT
    };
    p.system(&sys);
    assert_eq!(p.softkeys(), ("Today", "System"));
    assert_eq!(p.key(Key::SoftRight), Reply::Redraw);
    assert_eq!(p.page(), SYSTEM);
    assert_eq!(p.softkeys(), ("Music", "Games"));
    assert_eq!(p.key(Key::SoftRight), Reply::Redraw);
    assert_eq!(p.page(), GAMES);
    p.go(AGENDA);
    assert_eq!(p.softkeys(), ("Pictures", "Today"));
    assert_eq!(p.key(Key::SoftRight), Reply::Close);
}

/// R701 (kit os-0018: a swipe on a page): a swipe lifts the carousel
/// with the page beside in the glow, Today's way; a short one does
/// nothing.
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
        // (clear of the volume, which a drag along sets)
        swipe_at(&mut p, 400, 200, 330),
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
    let mut p = played();
    assert_eq!(key(&mut p, Key::Down), Reply::Redraw);
    assert_eq!(p.focus(), Some(Hit::Play));
    // Nothing right of Play: straight to the card on the right (R730,
    // 2026-12-11; the stylus's swipe keeps the carousel, R701).
    assert_eq!(
        key(&mut p, Key::Right),
        Reply::Open(Place::Turn(APPLICATIONS + 1))
    );
    // Past the first card's left: Today.
    let mut p = played();
    assert_eq!(key(&mut p, Key::Down), Reply::Redraw);
    assert_eq!(key(&mut p, Key::Left), Reply::Open(Place::Turn(0)));
    let mut p = played();
    // The softkeys still turn straight to the page they name.
    assert_eq!(key(&mut p, Key::SoftRight), Reply::Redraw);
    assert_eq!(p.page(), APPLICATIONS);
}

#[test]
fn play_starts_the_game_and_its_tile_too() {
    let mut p = played();
    key(&mut p, Key::Down);
    assert_eq!(key(&mut p, Key::Enter), Reply::Open(Place::Game(0)));
    let mut p = on(GAMES);
    assert_eq!(tap_on(&mut p, Hit::Game(0)), Reply::Open(Place::Game(0)));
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

/// R940: LegacySync is on Applications with its own icon.
#[test]
fn legacysync_is_on_applications() {
    let k = PROGRAMS.iter().position(|p| p.1 == b"LegacySync").unwrap();
    assert_eq!(PROGRAMS[k].0, I_LEGACYSYNC);
    let mut p = on(APPLICATIONS);
    let to = Place::App(rp_app::system::LEGACYSYNC);
    assert_eq!(tap_on(&mut p, Hit::Program(k as u8)), Reply::Open(to));
}

/// R809 (2026-12-15): the programs ran 52 px off the bottom.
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
    // (every page fits since R682: twenty games shown are seven rows)
    let many = || {
        let mut p = on(GAMES);
        p.with_games(&["A game"; 20], &[0; 20]);
        tap_on(&mut p, Hit::AllGames);
        land(&mut p);
        assert!(p.s.tall > p.s.view.h);
        p
    };
    let mut p = many();
    for _ in 0..12 {
        key(&mut p, Key::Down);
    }
    assert!(p.s.list.offset() > 0);
    // The pen drags the page 1:1.
    let mut p = many();
    p.event(Event::PenDown { x: 240, y: 500 }, &ctx(0));
    p.event(Event::PenMove { x: 240, y: 440 }, &ctx(30));
    p.event(Event::PenMove { x: 240, y: 400 }, &ctx(60));
    assert!(p.s.list.offset() > 0);
    // Let go moving, it goes on at the screen's rate, not every 30 ms.
    assert!(!p.quick(), "still under the finger");
    p.event(Event::PenUp { x: 240, y: 400 }, &ctx(65));
    assert!(p.s.list.moving() && p.quick());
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
    assert!(t.contains(&b"Playing".to_vec()) && t.contains(&b"PAUSE".to_vec()));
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
    assert!(t.contains(&b"PLAY".to_vec()), "{t:?}");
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

/// R1059 (2026-12-24, kit 11): Today's music card with a station and no
/// cover: from one moment to the next its label's pixels change and its
/// eight bars follow the sound, and the page has room left for the
/// shell's own commands.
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

/// R931 (2026-12-21: the Music card's played lately albums had no covers
/// until the music stopped): with a song playing and the deck moving, the
/// card's album covers are asked for.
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
    assert_eq!(p.card_ask().unwrap().arg.get(), b"vid");
    p.net_answer(false, b"no card", &cx);
    while let Some(a) = p.card_ask() {
        assert_ne!(a.what, b"CARDFILES");
        p.net_answer(false, b"no card", &cx);
    }
    let f = draw_in(&mut p, &cx);
    assert!(texts(&f).contains(&b"The card can't be read".to_vec()));
}

#[test]
fn a_picture_chosen_becomes_the_wallpaper() {
    let mut p = on(PICTURES);
    p.lib.take_list(1, b"0|a.jpg\n1|b.jpg\n2|c.jpg\n");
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
    p.lib.take_list(1, b"0|a.jpg\n1|b.jpg\n");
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
    p.lib.take_list(1, b"0|a.jpg\n1|b.jpg\n");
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
    p.lib.take_list(1, b"0|a.jpg\n1|b.jpg\n");
    // One seen before is on the card, finished (ADR-0044): one question.
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDART"[..], &b"96 p0"[..]));
    p.net_answer(true, &vec![0x5A; 96 * 96 * 2], &cx);
    assert!(matches!(p.lib.thumbs[0], Thumb::Made(t) if (t.w, t.h) == (48, 96)));
    // A new one: its key comes, then its file is read.
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDART"[..], &b"96 p1"[..]));
    p.net_answer(true, &7u64.to_le_bytes(), &cx);
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDFILE"[..], &b"1 pic 0"[..]));
    // Not a JPEG: that picture fails and is not asked again.
    let mut body = 8u32.to_le_bytes().to_vec();
    body.extend_from_slice(b"notjpeg!");
    p.net_answer(true, &body, &cx);
    assert!(p.card_ask().is_none());
    assert_eq!(p.lib.thumbs[1], Thumb::Failed);
}

/// Finding 37: a photo's thumbnail once made is kept, by the photo's key.
#[test]
fn a_photo_s_thumbnail_is_made_once_and_kept() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = on(PICTURES);
    p.lib.icons_got = Got::Yes;
    p.lib.take_list(1, b"0|a.jpg\n");
    let mut jpeg = vec![0u8; 64 * 1024];
    let n = rp_pim::jpeg_out::encode_side(
        96,
        &|x, y| (x as u8 * 2, y as u8 * 2, 90),
        80,
        &mut jpeg[..],
    )
    .unwrap();
    let mut asked = vec![];
    while let Some(a) = p.card_ask() {
        assert!(asked.len() < 200, "never ends");
        let words = std::string::String::from_utf8(a.arg.get().to_vec()).unwrap();
        match a.what {
            b"CARDART" => p.net_answer(true, &0xBEEFu64.to_le_bytes(), &cx),
            b"CARDFILE" => {
                let at: usize = words.rsplit(' ').next().unwrap().parse().unwrap();
                let mut body = (n as u32).to_le_bytes().to_vec();
                body.extend_from_slice(&jpeg[at..n.min(at + 4096)]);
                p.net_answer(true, &body, &cx)
            }
            _ => p.net_answer(true, b"", &cx),
        };
        asked.push((
            std::string::String::from_utf8(a.what.to_vec()).unwrap(),
            words,
        ));
    }
    assert!(matches!(p.lib.thumbs[0], Thumb::Made(_)), "{asked:?}");
    assert_eq!(
        asked.last().map(|a| (&a.0[..], &a.1[..])),
        Some(("CARDARTPUT", "96 x000000000000beef"))
    );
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

/// R682 (System A): every dial and key opens where it changes, by the
/// stylus and by the D-pad.
#[test]
fn every_part_of_system_opens_its_place_by_pen_and_d_pad() {
    use rp_app::system::WIRELESS;
    let settings = Reply::Open(Place::App(5));
    for (h, to) in [
        (Hit::Status(0), settings),
        (Hit::Status(1), Reply::Open(Place::App(WIRELESS))),
        (Hit::Status(2), Reply::Open(Place::Bluetooth)),
        (Hit::Status(3), settings),
        (Hit::Status(4), settings),
        (Hit::Screen(0), settings),
        (Hit::Screen(1), settings),
        (Hit::Screen(2), settings),
    ] {
        assert_eq!(tap_on(&mut on(SYSTEM), h), to, "{h:?}");
        // the D-pad: down, then along the row it is in
        let reached = (0..5).any(|downs| {
            (0..4).any(|rights| {
                let mut p = on(SYSTEM);
                for _ in 0..downs {
                    key(&mut p, Key::Down);
                }
                for _ in 0..rights {
                    if matches!(p.s.fsel, Some(Hit::Music(_))) {
                        return false;
                    }
                    key(&mut p, Key::Right);
                }
                p.page() == SYSTEM
                    && p.s.fsel == Some(h)
                    && p.event(Event::Key(Key::Enter), &ctx(0)) == to
            })
        });
        assert!(reached, "{h:?} by the D-pad");
    }
}

/// R682: the dials say what the OS answers, the card counted a piece a
/// question until it is whole; no card in says so; asked again only once
/// ten minutes have passed.
#[test]
fn system_s_dials_say_the_memory_and_the_card() {
    let cx = ctx(0);
    let mut p = on(SYSTEM);
    let answer = |size: u64, free: u64, whole: bool| {
        let mut b = std::vec::Vec::new();
        b.extend(size.to_le_bytes());
        b.extend(free.to_le_bytes());
        b.push(u8::from(whole));
        b.extend((33u32 << 20).to_le_bytes());
        b.extend((64u32 << 20).to_le_bytes());
        b
    };
    let ask = |p: &mut Pages, body: &[u8]| -> std::vec::Vec<u8> {
        for _ in 0..8 {
            let Some(a) = p.card_ask() else { break };
            if a.what == b"CARDSPACE" {
                p.net_answer(true, body, &cx);
                return a.arg.get().to_vec();
            }
            p.net_answer(false, b"", &cx);
        }
        std::vec::Vec::new()
    };
    let gb = |t: u64| (t << 30) / 10;
    assert!(texts(&draw(&mut p)).contains(&b"Reading".to_vec()));
    assert_eq!(ask(&mut p, &answer(gb(316), 0, false)), b"0");
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"33 MB free".to_vec()), "{t:?}");
    assert!(t.contains(&b"48%".to_vec()), "{t:?}");
    assert!(t.contains(&b"Counting".to_vec()), "{t:?}");
    assert_eq!(ask(&mut p, &answer(gb(316), gb(120) + 1, true)), b"1");
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"12.0 GB free".to_vec()), "{t:?}");
    assert!(t.contains(&b"62%".to_vec()), "{t:?}");
    assert!(ask(&mut p, b"").is_empty(), "asked once");
    let mut p = on(SYSTEM);
    ask(&mut p, &answer(0, 0, true));
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"No card in".to_vec()), "{t:?}");
}

/// R682: every dial has its arc once the page is at rest, whether what it
/// shows was known at first or came later. A step comes only where the
/// page asked for one, as the shell gives them: a new charge asked for
/// none, and the battery's arc was missing in its picture (2026-12-26).
#[test]
fn system_s_dials_have_their_arcs_when_a_share_comes_later() {
    let store = pics();
    let mut p = on(SYSTEM);
    let mut ms = 1_000;
    for shares in [[0u8, 0, 0], [0, 48, 62], [82, 48, 62], [81, 48, 62]] {
        let [b, m, c] = shares.map(u64::from);
        let was = p.space.replace(Space {
            card: (100 << 20, (100 - c) << 20),
            whole: true,
            free: ((100 - m as u32) << 20, 100 << 20),
        });
        let mut sys = p.sys;
        sys.charge = Some((b as u8, false));
        // (the card's figures come as an answer, which asks for its steps)
        let news = was != p.space;
        let mut r = p.system(&sys);
        if news {
            r = Reply::Animate;
        }
        let mut covers = Vec::new();
        for _ in 0..80 {
            ms += 30;
            let cx = ctx_full(ms, Some(store), None);
            if matches!(r, Reply::Animate | Reply::Wait) {
                r = p.event(Event::Tick, &cx);
            }
            let mut f = Frame::new();
            p.draw(&mut f, &cx);
            covers = f
                .cmds()
                .filter_map(|c| match *c {
                    rp_app::Cmd::Cover { x, pic, .. } => {
                        let on = store.read(pic, |px| px.iter().any(|&w| w != 0));
                        Some((x, on))
                    }
                    _ => None,
                })
                .collect();
        }
        assert_eq!(covers.len(), 6, "{shares:?}: {covers:?}");
        for (k, pair) in covers.chunks(2).enumerate() {
            assert_eq!(pair[0].1, Some(shares[k] > 0), "{shares:?}: {covers:?}");
        }
    }
}

/// System's gauges are up with every slot another program's, as the X51v
/// asks: by the pages' own owner, which nothing is lent to (kit 22 showed
/// the numbers alone, every time), the app just left and a film's spared.
/// Left, the page keeps them until another picture of the pages' finds no
/// slot. With no slot at all it says so, and they come once there is one.
#[test]
fn system_s_gauges_are_up_with_the_pictures_memory_full() {
    let me = 16 + rp_app::system::PAGES;
    let gauges = |p: &mut Pages, store: &'static Pics<'static>, from: u32| {
        let mut n = 0;
        for k in 0..60 {
            let cx = ctx_full(from + 30 * k, Some(store), None);
            p.event(Event::Tick, &cx);
            let mut f = Frame::new();
            p.draw(&mut f, &cx);
            n = f
                .cmds()
                .filter(|c| matches!(c, rp_app::Cmd::Pic { pic, .. } if pic.h == 132))
                .count();
        }
        n
    };
    // (a film's pictures, and the app's just left; then the shell's side,
    // which gives none up)
    for (other, up) in [(16 + rp_app::system::VIDEOS, 6), (1, 0)] {
        let store = pics();
        store.set_owner(other);
        while store.alloc(1, 1).is_some() {}
        store.spare(1 << other);
        store.set_owner(me);
        let mut p = on(SYSTEM);
        let mut said = [0u8; 96];
        p.log(&mut said);
        assert_eq!(gauges(&mut p, store, 1_000), up);
        let n = p.log(&mut said);
        assert_eq!(said[..n].starts_with(b"no picture slot"), up == 0);
        if up == 0 {
            store.free_owned(other);
            assert_eq!(gauges(&mut p, store, 9_000), 6, "once there is room");
        }
        assert!(store.owned(me) > 0);
        p.event(
            Event::Key(Key::SoftLeft),
            &ctx_full(20_000, Some(store), None),
        );
        assert_ne!(p.page(), SYSTEM);
        p.draw(&mut Frame::new(), &ctx_full(20_100, Some(store), None));
        assert!(store.owned(me) > 0, "kept");
        while store.alloc(1, 1).is_some() {}
        let had = store.owned(me);
        for ms in [20_200, 20_300] {
            let cx = ctx_full(ms, Some(store), None);
            p.draw(&mut Frame::new(), &cx);
            p.event(Event::Tick, &cx);
        }
        assert!(store.owned(me) < had, "given up for a picture shown");
    }
}

/// Finding 50: the gauges are painted while a page beside System's is shown,
/// so its first frame has them whole; away and back, nothing is painted.
#[test]
fn system_s_gauges_are_whole_in_the_first_frame() {
    let store = pics();
    store.set_owner(16 + rp_app::system::PAGES);
    let mut p = on(SYSTEM - 1);
    let sys = p.sys;
    p.system(&rp_app::system::System {
        charge: Some((64, false)),
        ..sys
    });
    p.space = Some(Space {
        card: (100 << 20, 38 << 20),
        whole: true,
        free: (52 << 20, 100 << 20),
    });
    let mut ms = 1_000;
    let mut frame = |p: &mut Pages, tick: bool| {
        ms += 30;
        let cx = ctx_full(ms, Some(store), None);
        if tick {
            p.event(Event::Tick, &cx);
        }
        let mut f = Frame::new();
        p.draw(&mut f, &cx);
        f.cmds()
            .filter_map(|c| match *c {
                rp_app::Cmd::Pic { pic, .. } if pic.h == 132 => Some(pic),
                rp_app::Cmd::Cover { pic, .. } => Some(pic),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for _ in 0..40 {
        frame(&mut p, true);
    }
    let mut seen = Vec::new();
    for _ in 0..2 {
        p.event(Event::Key(Key::SoftRight), &ctx(0));
        assert_eq!(p.page(), SYSTEM);
        let now = frame(&mut p, false);
        assert_eq!(now.len(), 12, "two for a face, an arc and its shine");
        if !seen.is_empty() {
            assert_eq!(now, seen, "the same pictures");
        }
        seen = now;
        p.event(Event::Key(Key::SoftLeft), &ctx(0));
        assert_ne!(p.page(), SYSTEM);
        for _ in 0..20 {
            frame(&mut p, true);
        }
    }
}

/// The Games card with ten games, played in another order than theirs.
fn ten() -> Box<Pages> {
    const TEN: [&str; 10] = [
        "Half-Life",
        "Quake III",
        "DOOM",
        "Enigmo",
        "Tony Hawk 2",
        "Heretic",
        "Virtual Pool",
        "Quake",
        "DOOM II",
        "Call of Duty 2",
    ];
    let mut p = on(GAMES);
    let today = 19_723 * 1440;
    p.with_games(&TEN, &[today - 1440, today + 60, 0, 5, 4, 3, 2, 1, 0, 0]);
    draw(&mut p);
    p
}

/// The ticks until nothing moves, a frame drawn each; how many.
fn land(p: &mut Pages) -> u32 {
    let mut n = 0;
    while p.shelf.moves() {
        n += 1;
        assert!(n < 100, "it never lands");
        p.event(Event::Tick, &ctx(n * 16));
        assert!(!draw_in(p, &ctx(n * 16)).overflowed());
    }
    n
}

/// R682, Games A with ten games: the one played last is the large one, All
/// 10 lists them last played first, a letter leaves the matches, and a
/// tapped one starts, that very game (the pick D).
#[test]
fn ten_games_are_last_played_first_found_by_a_letter_and_started() {
    let mut p = ten();
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"Quake III".to_vec()), "{t:?}");
    assert!(t.contains(&b"Played today".to_vec()), "{t:?}");
    assert!(t.contains(&b"Quake III, played today".to_vec()), "{t:?}");
    assert!(t.contains(&b"All 10  >".to_vec()), "{t:?}");
    assert_eq!(p.softkeys(), ("Today", "Applications"));
    assert_eq!(tap_on(&mut p, Hit::AllGames), Reply::Animate);
    assert_eq!(p.softkeys(), ("Back", "Find"));
    assert!(land(&mut p) > 4);
    let t = texts(&draw(&mut p));
    let at = |n: &[u8]| t.iter().position(|s| s == n);
    assert!(at(b"Quake III") < at(b"Half-Life") && at(b"Half-Life") < at(b"Enigmo"));
    assert!(t.contains(&b"Add a game".to_vec()));
    assert!(p.keyboard().is_none());
    key(&mut p, Key::SoftRight);
    assert!(p.keyboard().is_some());
    assert_eq!(p.event(Event::Char('Q'), &ctx(0)), Reply::Animate);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"2 found".to_vec()), "{t:?}");
    assert!(!t.contains(&b"DOOM".to_vec()), "{t:?}");
    // a tapped one is the large one, and Play starts that very game
    assert_eq!(tap_on(&mut p, Hit::Game(7)), Reply::Animate);
    assert!(land(&mut p) > 4);
    assert_eq!(p.softkeys(), ("Today", "Applications"));
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"Quake, played last month".to_vec()) || t.contains(&b"Quake".to_vec()));
    assert_eq!(p.shelf.hero(), Some(7));
    // the one that was large is first among the four at the foot
    assert_eq!(p.shelf.four()[0], Some(1));
    assert_eq!(tap_on(&mut p, Hit::Play), Reply::Open(Place::Game(7)));
    // (come back to later, it is the one played last again)
    p.shelf.come();
    assert_eq!(p.shelf.hero(), Some(1));
}

/// Every key of the Games card and every game by the D-pad, in both its
/// places; Back leaves the games for the card, not the card for Today.
#[test]
fn the_games_card_is_the_d_pads_too() {
    let mut p = ten();
    for h in [Hit::Play, Hit::Ready(0)] {
        key(&mut p, Key::Down);
        assert_eq!(p.s.fsel, Some(h));
    }
    key(&mut p, Key::Down);
    for _ in 0..4 {
        assert!(matches!(p.s.fsel, Some(Hit::Game(_))), "{:?}", p.s.fsel);
        key(&mut p, Key::Right);
    }
    assert_eq!(p.s.fsel, Some(Hit::AllGames));
    assert_eq!(key(&mut p, Key::Enter), Reply::Animate);
    let mut p = ten();
    tap_on(&mut p, Hit::AllGames);
    land(&mut p);
    let mut seen = std::vec::Vec::new();
    for _ in 0..4 {
        key(&mut p, Key::Down);
        for _ in 0..3 {
            seen.extend(p.s.fsel);
            key(&mut p, Key::Right);
        }
        key(&mut p, Key::Left);
        key(&mut p, Key::Left);
    }
    for g in 0..10 {
        assert!(seen.contains(&Hit::Game(g)), "game {g} of {seen:?}");
    }
    assert_eq!(p.page(), GAMES);
    assert_eq!(key(&mut p, Key::SoftLeft), Reply::Animate);
    land(&mut p);
    assert_eq!((p.page(), p.softkeys().0), (GAMES, "Today"));
}

/// The frame counter's switch: in a Windows Mobile game's menu, not a port's,
/// kept, and the row then says the other word.
#[test]
fn the_frame_rate_is_switched_in_a_games_menu() {
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut store = rp_pim::store::Store::new(mem);
    store.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(store))));
    let cx = ctx_full(0, None, Some(pim));
    NEW.replace((false, his().iter().map(|p| p.0).collect()));
    let mut p = on(GAMES);
    p.shelf.come();
    cards(&mut p, &cx, 1, &his());
    tap_on(&mut p, Hit::AllGames);
    land(&mut p);
    let of = |p: &Pages, n: &[u8]| (0..8).find(|&g| p.shelf.name(g) == n).unwrap();
    let port = of(&p, b"Half-Life");
    let old = of(&p, b"Quake 3");
    let row = rp_app::menu::Menu::row(2, 1);
    for (game, on, now, next) in [
        (old, 1, "off", "right"),
        (port, 2, "right", "left"),
        (old, 0, "left", "off"),
    ] {
        p.games_menu_of(game, false);
        assert!(has(
            &texts(&draw_in(&mut p, &cx)),
            &std::format!("Frame rate: {now}")
        ));
        let (x, y) = (row.x + 20, row.y + 20);
        p.event(Event::PenDown { x, y }, &cx);
        p.event(Event::PenUp { x, y }, &cx);
        let mut b = [9];
        assert!(rp_app::menu::load(
            &cx,
            rp_app::system::OLD_GAMES_FPS,
            &mut b
        ));
        assert_eq!(b, [on]);
        // (the menu is still there, saying what it is now)
        assert!(has(
            &texts(&draw_in(&mut p, &cx)),
            &std::format!("Frame rate: {next}")
        ));
        p.game_menu.event(Event::Key(Key::SoftLeft));
    }
    NEW.take();
}

/// The Games page with as many games as it shows, each with its name and
/// its picture, stays far inside the frame's room at every place of its
/// list, the menu up or not (games5 on the X51v: 18 names' strips filled it,
/// and the rest of the page wasn't drawn).
#[test]
fn a_page_full_of_games_is_drawn_whole() {
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut store = rp_pim::store::Store::new(mem);
    store.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(store))));
    let cx = ctx_full(0, Some(pics()), Some(pim));
    let many: Vec<_> = (0..24u32)
        .map(|n| (0x6000 + n, (n % 2) as u8, std::format!("Game number {n}")))
        .collect();
    NEW.replace((false, many.iter().map(|p| p.0).collect()));
    let mut p = on(GAMES);
    p.shelf.come();
    cards(&mut p, &cx, 1, &many);
    p.shelf.played_at(0, 5);
    let mut b = [0u8; rp_app::system::OLD_GAMES_KEPT * 8];
    for (e, g) in b.as_chunks_mut::<8>().0.iter_mut().zip(&many) {
        e[..4].copy_from_slice(&g.0.to_le_bytes());
        e[4..].copy_from_slice(&29_000_000u32.to_le_bytes());
    }
    rp_app::menu::save(&cx, rp_app::system::OLD_GAMES_PLAYED, &b);
    p.shelf.come();
    let mut worst = (0, "");
    let mut look = |p: &mut Pages, at| {
        SCENES.set(true);
        cards(p, &cx, 1, &many);
        SCENES.set(false);
        let f = draw_in(p, &cx);
        let n = f.cmds().count();
        assert!(!f.overflowed(), "{at}");
        if n > worst.0 {
            worst = (n, at);
        }
    };
    look(&mut p, "the large one");
    tap_on(&mut p, Hit::AllGames);
    land(&mut p);
    look(&mut p, "all");
    for _ in 0..8 {
        key(&mut p, Key::Down);
        look(&mut p, "all, scrolled");
    }
    p.games_menu_of(0, false);
    look(&mut p, "all, a menu up");
    // (the shell's own 40 before it, and some spare; 271 as names were drawn)
    assert!(worst.0 <= rp_draw::MAX_CMDS - 40 - 24, "{worst:?}");
    NEW.take();
}

/// A game on both cards is one tile, the copy played last; a folder's name
/// run together is shown as words.
#[test]
fn a_game_on_both_cards_is_shown_once_by_a_good_name() {
    let mut p = on(GAMES);
    for (n, card, t) in [
        (0x51, 0, "HereticGLES"),
        (0x52, 1, "HereticGLES"),
        (0x53, 1, "Warcraft2"),
        (0x54, 1, "WOLF3D"),
        (0x55, 0, "thps2"),
        (0x56, 0, "Quake 3"),
    ] {
        p.shelf
            .add_for_test(super::games::Shelf::a_prog(n, card, t.as_bytes()));
    }
    let names: Vec<_> = p
        .shelf
        .shown_for_test()
        .map(|n| std::string::String::from_utf8(n.to_vec()).unwrap())
        .collect();
    let told = |w: &str| names.iter().filter(|n| *n == w).count();
    for w in ["Heretic GLES", "Warcraft 2", "WOLF3D", "thps2", "Quake 3"] {
        assert_eq!(told(w), 1, "{w}: {names:?}");
    }
}

/// The page back from a game has every picture it had: only the game just
/// played is read again (games5 on the X51v: each small one was read up to 20
/// times, all of them after every game).
#[test]
fn the_pictures_stay_through_a_game() {
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut store = rp_pim::store::Store::new(mem);
    store.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(store))));
    let cx = ctx_full(0, Some(pics()), Some(pim));
    let many: Vec<_> = (0..8u32)
        .map(|n| (0x7000 + n, 0, std::format!("Game number {n}")))
        .collect();
    NEW.replace((false, many.iter().map(|p| p.0).collect()));
    let started = |last: u32| {
        let mut b = [0u8; rp_app::system::OLD_GAMES_KEPT * 8];
        for (e, g) in b.as_chunks_mut::<8>().0.iter_mut().zip(&many) {
            let when = 29_000_000 + u32::from(g.0 == last);
            e[..4].copy_from_slice(&g.0.to_le_bytes());
            e[4..].copy_from_slice(&when.to_le_bytes());
        }
        rp_app::menu::save(&cx, rp_app::system::OLD_GAMES_PLAYED, &b);
    };
    rp_app::menu::save(&cx, rp_app::system::GAMES_PLAYED, &5u32.to_le_bytes());
    started(0);
    let mut p = on(GAMES);
    SCENES.set(true);
    let reads = |p: &mut Pages| {
        READS.set(0);
        cards(p, &cx, 1, &many);
        READS.get()
    };
    p.shelf.come();
    reads(&mut p);
    p.shelf.come();
    tap_on(&mut p, Hit::AllGames);
    land(&mut p);
    reads(&mut p);
    let back = |p: &mut Pages| {
        p.shelf.come();
        reads(p) + {
            tap_on(p, Hit::AllGames);
            land(p);
            reads(p)
        }
    };
    let none = back(&mut p);
    started(0x7003);
    let one = back(&mut p);
    SCENES.set(false);
    NEW.take();
    assert_eq!(none, 0, "nothing played: nothing read");
    // (its small one, and the large one's five pieces)
    assert!((1..=6).contains(&one), "{one} pieces for one game played");
}

/// R682: a game's picture is asked for once, in pieces, and one the card
/// hasn't is not asked for again.
#[test]
fn a_games_picture_is_read_once() {
    let store = pics();
    let cx = ctx_full(0, Some(store), None);
    let mut p = played();
    draw_in(&mut p, &cx);
    let mut bytes = 0;
    let file = vec![0x5A; super::GAME_PICTURE_BYTES];
    for _ in 0..40 {
        let Some(a) = p.card_ask() else { break };
        if a.what != b"CARDGAMEPIC" {
            p.net_answer(a.what == b"CARDGAMES", b"0 0 1\n", &cx);
            continue;
        }
        let words = std::string::String::from_utf8(a.arg.get().to_vec()).unwrap();
        let w: std::vec::Vec<usize> = words.split(' ').map(|w| w.parse().unwrap()).collect();
        assert!(
            p.shelf.fed && p.quick(),
            "the next piece is asked for a frame later"
        );
        p.net_answer(true, &file[w[1]..w[1] + w[2]], &cx);
        bytes += w[2];
    }
    p.card_ask();
    assert!(!p.shelf.fed, "all here: at rest");
    // (the large one, and one game's small one at the foot)
    assert_eq!(bytes, super::GAME_PICTURE_BYTES);
    let f = draw_in(&mut p, &cx);
    let middle = f.cmds().filter(|c| matches!(c, Cmd::Pic16 { .. })).count();
    let sides = f
        .cmds()
        .filter(|c| matches!(c, Cmd::Pic { pic, .. } if (pic.w, pic.h) == (8, 280)));
    assert_eq!((middle, sides.count()), (1, 2), "the large picture");
    let mut p = ten();
    let mut asks = 0;
    for _ in 0..60 {
        let Some(a) = p.card_ask() else { break };
        asks += u32::from(a.what == b"CARDGAMEPIC");
        p.net_answer(false, b"", &cx);
        draw(&mut p);
    }
    assert_eq!(asks, 5, "the large one's and the foot's four, once each");
}

/// A game with its small picture here is large in the frame it is tapped,
/// never dark first; the card's rows then sharpen it, and a letter typed
/// glides the tiles to their places, unless motion is off.
#[test]
fn a_tapped_game_is_large_at_once_and_a_letter_glides_the_rest() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = ten();
    tap_on(&mut p, Hit::AllGames);
    land(&mut p);
    let file = vec![0x5A; super::GAME_PICTURE_BYTES];
    let feed = |p: &mut Pages, most: usize| {
        for _ in 0..most {
            draw_in(p, &cx);
            let Some(a) = p.card_ask() else { return };
            let words = std::string::String::from_utf8(a.arg.get().to_vec()).unwrap();
            let w: Vec<usize> = words.split(' ').filter_map(|w| w.parse().ok()).collect();
            if a.what == b"CARDGAMEPIC" {
                p.net_answer(true, &file[w[1]..w[1] + w[2]], &cx);
            } else {
                p.net_answer(false, b"", &cx);
            }
        }
    };
    feed(&mut p, 80);
    let small = |f: &Frame| {
        let mid = |c: &&Cmd| matches!(c, Cmd::Pic16 { pic, .. } if pic.h == 84);
        f.cmds().filter(mid).count()
    };
    assert_eq!(small(&draw_in(&mut p, &cx)), 10, "a picture each");
    tap_on(&mut p, Hit::Game(7));
    let big = |f: &Frame| {
        f.cmds()
            .any(|c| matches!(c, Cmd::Pic16 { pic, .. } if pic.h == 280))
    };
    assert!(big(&draw_in(&mut p, &cx)), "large before the card is asked");
    land(&mut p);
    feed(&mut p, 3);
    assert!(big(&draw_in(&mut p, &cx)), "and while it sharpens");
    feed(&mut p, 20);
    assert!(big(&draw_in(&mut p, &cx)));
    assert!(p.card_ask().is_none(), "read once");
    for still in [false, true] {
        p.shelf.come();
        tap_on(&mut p, Hit::AllGames);
        land(&mut p);
        if still {
            p.sys.motion = rp_app::system::Motion::None;
        }
        key(&mut p, Key::SoftRight);
        for n in 1..40 {
            p.event(Event::Tick, &ctx(5_000 + n * 16));
        }
        let r = p.event(Event::Char('Q'), &ctx(6_000));
        assert_eq!(r, if still { Reply::Redraw } else { Reply::Animate });
        assert_eq!(p.shelf.quick(), !still);
        p.event(Event::Tick, &ctx(6_400));
        assert!(!p.shelf.quick(), "it lands");
    }
}

/// The programs on two cards: number, card, title.
type Cards = [(u32, u8, std::string::String)];

std::thread_local! {
    /// The games on the page, as the OS was last told.
    static ON: core::cell::RefCell<Vec<u32>> = const { core::cell::RefCell::new(Vec::new()) };
    /// Whether they are still being told apart, and the games among them.
    static NEW: core::cell::RefCell<(bool, Vec<u32>)> =
        const { core::cell::RefCell::new((false, Vec::new())) };
    /// Each game's last scene is on the card.
    static SCENES: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    /// The scenes' pieces read so far.
    static READS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// Every question of the Games card answered, as the OS would with `progs`
/// on the cards and Half-Life's folder on `port` (1 the SD card, 2 the CF
/// card, 3 both); the words then on it.
fn cards(p: &mut Pages, cx: &Ctx, port: u8, progs: &Cards) -> Vec<Vec<u8>> {
    use std::fmt::Write as _;
    for _ in 0..200 {
        draw_in(p, cx);
        let Some(a) = p.card_ask() else {
            return texts(&draw_in(p, cx));
        };
        let words = std::string::String::from_utf8(a.arg.get().to_vec()).unwrap();
        match a.what {
            b"CARDGAMES" => {
                let mut w = words.splitn(3, ' ');
                let from: usize = w.next().unwrap().parse().unwrap();
                let only: u8 = w.next().unwrap().parse().unwrap();
                let typed = w.next().unwrap_or("").to_lowercase();
                let life = (
                    1,
                    u8::from(port == 2),
                    std::string::String::from("Half-Life"),
                );
                let these: Vec<_> = (port != 0)
                    .then_some(&life)
                    .into_iter()
                    .chain(progs)
                    .filter(|p| !ON.with_borrow(|on| on.contains(&p.0)))
                    .filter(|p| only == 0 || p.1 + 1 == only)
                    .filter(|p| p.2.to_lowercase().starts_with(&typed))
                    .collect();
                let mut b = std::format!("0 {} {port}\n", these.len());
                for (n, card, title) in these.iter().skip(from).take(24) {
                    writeln!(b, "{n:08x} {card} {title}|GAME.EXE").unwrap();
                }
                p.net_answer(true, b.as_bytes(), cx);
            }
            b"CARDGAMESON" => {
                if words.starts_with('=') {
                    ON.take();
                }
                let on: Vec<u8> = words
                    .trim_start_matches('=')
                    .split(' ')
                    .filter(|w| !w.is_empty())
                    .map(|w| u32::from_str_radix(w, 16).unwrap())
                    .inspect(|&w| ON.with_borrow_mut(|on| on.push(w)))
                    .map(|w| b'0' + u8::from(progs.iter().any(|p| p.0 == w)))
                    .collect();
                p.net_answer(true, &on, cx);
            }
            b"CARDGAMESNEW" => {
                // (a moment to tell them apart; no more than three at once)
                let from: usize = words.parse().unwrap();
                let tell = NEW.with_borrow_mut(|n| core::mem::replace(&mut n.0, false));
                if tell {
                    p.net_answer(true, b"1\n", cx);
                    continue;
                }
                let new = NEW.with_borrow(|n| n.1.clone());
                let games: Vec<_> = progs.iter().filter(|p| new.contains(&p.0)).collect();
                let mut b = std::format!("0 {}\n", games.len());
                for (n, card, title) in games.iter().skip(from).take(3) {
                    writeln!(b, "{n:08x} {card} {title}|GAME.EXE").unwrap();
                }
                p.net_answer(true, b.as_bytes(), cx);
            }
            b"CARDGAMESCENE" if SCENES.get() => {
                READS.set(READS.get() + 1);
                let mut w = words.rsplit(' ');
                let len: usize = w.next().unwrap().parse().unwrap();
                p.net_answer(true, &vec![0x5A; len], cx);
            }
            _ => {
                p.net_answer(false, b"", cx);
            }
        }
    }
    panic!("it asks for ever");
}

fn has(t: &[Vec<u8>], w: &str) -> bool {
    t.iter().any(|t| t == w.as_bytes())
}

/// His own old games, two of them on the CF card.
fn his() -> Vec<(u32, u8, std::string::String)> {
    [
        "Pocket Doom",
        "Pocket Doom 2",
        "HereticGLES",
        "Quake 3",
        "thps2",
        "cod2",
        "vpgles",
    ]
    .iter()
    .zip([0, 0, 0, 1, 0, 0, 1])
    .zip(0x1000..)
    .map(|((t, card), n)| (n, card, (*t).into()))
    .collect()
}

/// 2026-12-26: with none on either card the page says which show up and how
/// one is added, on its own glass; Half-Life shows from either card, and
/// from the CF card a tap says what to do instead of starting it.
#[test]
fn games_show_from_either_card() {
    let cx = ctx(0);
    let mut p = on(GAMES);
    let t = cards(&mut p, &cx, 0, &[]);
    assert!(has(&t, "No games yet") && has(&t, "Games on your SD or CF card show up here"));
    assert!(
        has(&t, "Add one yourself") && has(&t, "Add a game"),
        "{t:?}"
    );
    assert!(!has(&t, "Half-Life") && !has(&t, "Play") && p.spot(Hit::Play).is_none());
    let ports = |w: &Vec<u8>| w.windows(5).any(|w| w == b"Ports");
    assert!(!t.iter().any(ports), "{t:?}");
    assert!(
        draw(&mut p)
            .cmds()
            .any(|c| matches!(c, Cmd::Panel { r, .. } if r.w == 448 && r.h == 280)),
        "glass where a game's picture goes"
    );
    for port in [1, 3] {
        p.shelf.cards_moved();
        let t = cards(&mut p, &cx, port, &[]);
        assert!(
            has(&t, "Half-Life") && has(&t, "Nothing played yet"),
            "{t:?}"
        );
        assert!(p.spot(Hit::Play).is_none(), "nothing to go on with");
        assert_eq!(tap_on(&mut p, Hit::Game(0)), Reply::Open(Place::Game(0)));
    }
    // on the CF card it looks the same, until it is tapped
    p.shelf.cards_moved();
    let before = texts(&draw(&mut p));
    assert_eq!(cards(&mut p, &cx, 2, &[]), before);
    assert_eq!(tap_on(&mut p, Hit::Game(0)), Reply::Redraw);
    let t = texts(&draw(&mut p));
    assert!(
        has(&t, "Half-Life can't start from the CF card yet.")
            && has(&t, "Put it on the SD card to play it."),
        "{t:?}"
    );
    key(&mut p, Key::Enter);
    assert_eq!(texts(&draw(&mut p)), before);
    // (played, it is the large one, and only where it can start)
    p.shelf.played_at(0, 5);
    assert!(p.shelf.hero().is_none());
    p.shelf.cards_moved();
    assert!(has(&cards(&mut p, &cx, 1, &[]), "Play"));
    assert_eq!(tap_on(&mut p, Hit::Play), Reply::Open(Place::Game(0)));
    // the card out: its game goes with it
    p.shelf.cards_moved();
    assert!(!has(&cards(&mut p, &cx, 0, &[]), "Half-Life"));
}

/// "Add a game" (the pick B, tiles) and the word on it (2026-12-26): it
/// has only what is not on the page yet, every tile plain; a tap puts one
/// on the page, where it is as any other; its menu takes it off, by the
/// pen and by the D-pad, and it can be added again.
#[test]
fn a_game_is_added_and_taken_off_and_looks_like_any_other() {
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut store = rp_pim::store::Store::new(mem);
    store.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(store))));
    let cx = ctx_full(0, None, Some(pim));
    let page = |cx: &Ctx, progs: &Cards| {
        let mut p = on(GAMES);
        p.shelf.come();
        let t = cards(&mut p, cx, 1, progs);
        (p, t)
    };
    let (mut p, _) = page(&cx, &his());
    assert_eq!(tap_on(&mut p, Hit::AddGame), Reply::Redraw);
    assert_eq!(p.softkeys(), ("Back", "Find"));
    let t = cards(&mut p, &cx, 1, &his());
    assert!(
        has(&t, "7 to add from the SD card and the CF card"),
        "{t:?}"
    );
    assert!(his().iter().all(|g| has(&t, &g.2)));
    assert!(!has(&t, "Half-Life"), "on the page already");
    for (k, says, n) in [(1, "SD card", 5), (2, "CF card", 2), (3, "Internal", 0)] {
        assert_eq!(tap_on(&mut p, Hit::GamesOn(k)), Reply::Redraw);
        let t = cards(&mut p, &cx, 1, &his());
        assert!(has(&t, says));
        assert_eq!(his().iter().filter(|g| has(&t, &g.2)).count(), n, "{says}");
        assert_eq!(has(&t, "Nothing to add here"), n == 0);
    }
    // Quake 3 tapped: it leaves the list
    tap_on(&mut p, Hit::GamesOn(2));
    cards(&mut p, &cx, 1, &his());
    assert_eq!(tap_on(&mut p, Hit::Tile(0)), Reply::Redraw);
    let t = cards(&mut p, &cx, 1, &his());
    assert!(!has(&t, "Quake 3") && has(&t, "vpgles"), "{t:?}");
    // found by its letters; DONE with one left adds it
    key(&mut p, Key::SoftRight);
    assert!(p.keyboard().is_some());
    p.shelf.tab = 0;
    for c in "th".chars() {
        p.event(Event::Char(c), &cx);
    }
    let t = cards(&mut p, &cx, 1, &his());
    assert!(
        has(&t, "1 found") && has(&t, "thps2") && !has(&t, "cod2"),
        "{t:?}"
    );
    p.event(Event::Done, &cx);
    let t = cards(&mut p, &cx, 1, &his());
    assert!(has(&t, "cod2") && !has(&t, "thps2"), "{t:?}");
    // on the page, there again after a restart
    let (mut p, t) = page(&cx, &his());
    assert!(has(&t, "All 3  >"), "{t:?}");
    // the CF card out: Quake 3 with it, and back when it is
    let sd: Vec<_> = his().into_iter().filter(|g| g.1 == 0).collect();
    p.shelf.cards_moved();
    assert!(has(&cards(&mut p, &cx, 1, &sd), "All 2  >"));
    p.shelf.cards_moved();
    assert!(has(&cards(&mut p, &cx, 1, &his()), "All 3  >"));
    p.shelf.played_at(0, 5);
    draw_in(&mut p, &cx);
    // Half-Life, the large one, taken off by the D-pad: up to its menu's
    // key, and the one row
    for _ in 0..12 {
        key(&mut p, Key::Up);
    }
    assert_eq!(p.focus(), Some(Hit::Menu));
    key(&mut p, Key::Enter);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(has(&t, "Hide Half-Life") && has(&t, "Add a game shows it again"));
    assert!(!has(&t, "About"));
    assert_eq!(p.event(Event::Key(Key::Enter), &cx), Reply::Redraw);
    let t = cards(&mut p, &cx, 1, &his());
    assert!(has(&t, "All 2  >") && !has(&t, "Half-Life"), "{t:?}");
    // (none left that was ever started: no large one)
    assert!(p.spot(Hit::Play).is_none() && has(&t, "Nothing played yet"));
    let g = p.shelf.order[..2]
        .iter()
        .copied()
        .find(|&g| p.shelf.name(g) == b"Quake 3")
        .unwrap();
    // held by the pen: the menu, still up as the pen lifts; a tap elsewhere
    // closes it, its row takes the game off
    let r = p.spot_of(Hit::Game(g)).unwrap();
    let (x, y) = (r.x + 40, r.y + 30);
    let hold = |p: &mut Pages| {
        p.event(Event::PenDown { x, y }, &cx);
        let later = ctx_full(super::music_app::HOLD_MS + 10, None, Some(pim));
        assert_eq!(p.event(Event::Tick, &later), Reply::Redraw);
        p.event(Event::PenUp { x, y }, &cx);
        has(&texts(&draw_in(p, &cx)), "Hide Quake 3")
    };
    assert!(hold(&mut p));
    p.event(Event::PenDown { x: 20, y: 560 }, &cx);
    p.event(Event::PenUp { x: 20, y: 560 }, &cx);
    assert!(!has(&texts(&draw_in(&mut p, &cx)), "Hide Quake 3"));
    assert!(hold(&mut p));
    let row = rp_app::menu::Menu::row(1, 0);
    let (x, y) = (row.x + 20, row.y + 20);
    p.event(Event::PenDown { x, y }, &cx);
    p.event(Event::PenUp { x, y }, &cx);
    // both off after a restart, and both to add again
    let (mut p, t) = page(&cx, &his());
    assert!(has(&t, "thps2") && !has(&t, "All 2  >"), "{t:?}");
    p.with_picker();
    let t = cards(&mut p, &cx, 1, &his());
    assert!(has(&t, "Half-Life") && has(&t, "Quake 3") && !has(&t, "thps2"));
    // the first tile is Half-Life's
    tap_on(&mut p, Hit::Tile(0));
    assert!(!has(&cards(&mut p, &cx, 1, &his()), "Half-Life"));
    // every one added: said so
    for _ in 0..6 {
        tap_on(&mut p, Hit::Tile(0));
        cards(&mut p, &cx, 1, &his());
    }
    let t = texts(&draw_in(&mut p, &cx));
    assert!(has(&t, "Every game is on your Games page"), "{t:?}");
}

/// R1236: the games found on the cards go on the page by themselves, one of
/// each name; one taken off stays off, after a restart too, until it is
/// added by hand; R1283: all of it kept in the one record the page may keep.
#[test]
fn the_games_on_the_cards_go_on_the_page_by_themselves() {
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut store = rp_pim::store::Store::new(mem);
    store.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(store))));
    let cx = ctx_full(0, None, Some(pim));
    let mut progs = his();
    // a second copy of one, and one named as a port is
    progs.push((0x2000, 1, "THPS2".into()));
    progs.push((0x2001, 0, "half-life".into()));
    // (cod2 is found to be none)
    let games = progs.iter().map(|p| p.0).filter(|&n| n != 0x1005).collect();
    NEW.replace((true, games));
    let page = |progs: &Cards| {
        let mut p = on(GAMES);
        p.shelf.come();
        let t = cards(&mut p, &cx, 1, progs);
        (p, t)
    };
    let names = |p: &Pages| {
        let n = p.shelf.count();
        let mut v: Vec<_> = p.shelf.order[..n]
            .iter()
            .map(|&g| std::string::String::from_utf8(p.shelf.name(g).to_vec()).unwrap())
            .collect();
        v.sort();
        v
    };
    let (mut p, _) = page(&progs);
    let all = [
        "Half-Life",
        "Heretic GLES",
        "Pocket Doom",
        "Pocket Doom 2",
        "Quake 3",
        "thps2",
        "vpgles",
    ];
    assert_eq!(names(&p), all);
    // taken off, it stays off, and its other copy with it
    let g = p.shelf.order[..7]
        .iter()
        .copied()
        .find(|&g| p.shelf.name(g) == b"thps2")
        .unwrap();
    p.shelf.take_off(g, &cx);
    cards(&mut p, &cx, 1, &progs);
    let less: Vec<_> = all.iter().filter(|n| **n != "thps2").copied().collect();
    assert_eq!(names(&p), less);
    p.shelf.come();
    cards(&mut p, &cx, 1, &progs);
    assert_eq!(names(&p), less);
    let (mut p, _) = page(&progs);
    assert_eq!(names(&p), less, "after a restart");
    // by hand it goes on again, and stays
    let back = super::games::Shelf::a_prog(0x1004, 0, b"thps2");
    p.shelf.add(back, &cx);
    cards(&mut p, &cx, 1, &progs);
    assert_eq!(names(&page(&progs).0), all);
    // one record, and no larger than the wall takes
    let s = pim.borrow();
    let kept: Vec<_> = s
        .as_ref()
        .unwrap()
        .all(rp_pim::store::Kind::Data)
        .map(|r| r.text(rp_pim::store::tag::NAME).to_vec())
        .filter(|n| n.starts_with(b"settings:Games"))
        .collect();
    assert_eq!(kept, [b"settings:Games page".to_vec()]);
    NEW.take();
}

/// A card with more programs than are held at once: the D-pad goes across
/// and down through every one, each asked for as it comes into view, and a
/// long name keeps to its tile.
#[test]
fn the_d_pad_reaches_every_program() {
    let cx = ctx(0);
    let many: Vec<_> = (0..70u32)
        .map(|n| {
            (
                n + 100,
                (n % 2) as u8,
                std::format!("GAME WITH A VERY WIDE NAME {n:02}"),
            )
        })
        .collect();
    let mut p = on(GAMES);
    p.with_picker();
    cards(&mut p, &cx, 0, &many);
    let mut seen = std::collections::BTreeSet::new();
    key(&mut p, Key::Down);
    for _ in 0..30 {
        for k in [Key::Right, Key::Right, Key::Left, Key::Left] {
            if let Some(Hit::Tile(n)) = p.focus() {
                assert_eq!(p.shelf.prog(n).map(|p| p.number), Some(u32::from(n) + 100));
                seen.insert(n);
            }
            key(&mut p, k);
        }
        key(&mut p, Key::Down);
        cards(&mut p, &cx, 0, &many);
    }
    assert_eq!(seen.len(), 70, "{seen:?}");
    // (in letters as wide as the ui font's)
    static WIDE: Font = Font {
        glyphs: &[rp_draw::Glyph {
            w: 0,
            h: 0,
            left: 0,
            top: 0,
            advance: 9,
            cover: &[],
            sub: 0,
        }; 95],
        ..FONT
    };
    static WIDES: Fonts = Fonts { ui: &WIDE, ..FONTS };
    let t = texts(&draw_in(
        &mut p,
        &Ctx {
            fonts: &WIDES,
            ..cx
        },
    ));
    assert!(t.iter().any(|t| t.starts_with(b"GAME WITH")), "{t:?}");
    assert!(
        !many.iter().any(|g| has(&t, &g.2)),
        "cut to the tile: {t:?}"
    );
}

/// "Where you left off" only of a game really left (its picture is its own
/// last frame: the OS sends a byte more); one not played yet, with its own
/// picture or none, is ready to play.
#[test]
fn only_a_game_that_was_left_says_where_you_left_off() {
    let has =
        |p: &mut Pages, cx: &Ctx, w: &str| texts(&draw_in(p, cx)).iter().any(|t| t == w.as_bytes());
    for (more, card, says) in [
        (1, true, "WHERE YOU LEFT OFF"),
        (0, true, "READY TO PLAY"),
        (0, false, "READY TO PLAY"),
    ] {
        let store = pics();
        let cx = ctx_full(0, Some(store), None);
        let mut p = played();
        for w in ["WHERE YOU LEFT OFF", "READY TO PLAY"] {
            assert!(!has(&mut p, &cx, w), "nothing said before it is known");
        }
        let file = vec![0x5A; super::GAME_PICTURE_BYTES + more];
        for _ in 0..40 {
            draw_in(&mut p, &cx);
            let Some(a) = p.card_ask() else { break };
            let words = std::string::String::from_utf8(a.arg.get().to_vec()).unwrap();
            let w: Vec<usize> = words.split(' ').filter_map(|w| w.parse().ok()).collect();
            match a.what {
                b"CARDGAMEPIC" if card => p.net_answer(true, &file[..w[2] + more], &cx),
                b"CARDGAMES" => p.net_answer(true, b"0 0 1\n", &cx),
                _ => p.net_answer(false, b"", &cx),
            };
        }
        assert!(has(&mut p, &cx, says), "{says}");
        let other = ["WHERE YOU LEFT OFF", "READY TO PLAY"][usize::from(more == 1)];
        assert!(!has(&mut p, &cx, other), "{says} alone");
    }
}

/// The pick D (2026-12-28): every game found is on the page, all alike,
/// alike, none marked; a port on the CF card, which can't start there, says
/// so in one message, by the stylus or the D-pad, and leaves the page as it
/// was; nothing of it opens.
#[test]
fn a_game_that_cant_start_says_so_only_when_tapped() {
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut store = rp_pim::store::Store::new(mem);
    store.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(store))));
    let cx = ctx_full(0, None, Some(pim));
    NEW.replace((false, his().iter().map(|p| p.0).collect()));
    let mut p = on(GAMES);
    p.shelf.come();
    cards(&mut p, &cx, 2, &his());
    let mark = |t: &[Vec<u8>]| {
        let t = std::string::String::from_utf8_lossy(&t.concat()).to_lowercase();
        ["can't", "yet.", "cf card", "ready to play"]
            .iter()
            .any(|w| t.contains(w))
    };
    for all in [false, true] {
        if all {
            tap_on(&mut p, Hit::AllGames);
            land(&mut p);
        }
        let before = cards(&mut p, &cx, 2, &his());
        assert!(!mark(&before), "{before:?}");
        // each looks as the next: a key and the icon on it
        let g = p.shelf.order[..8]
            .iter()
            .copied()
            .find(|&g| p.shelf.name(g) == b"Half-Life")
            .unwrap();
        if p.spot(Hit::Game(g)).is_none() {
            assert!(!all, "all of them are among all");
            continue;
        }
        let words = "Half-Life can't start from the CF card yet.";
        for by_keys in [false, true] {
            if all && p.shelf.scene != super::games::Scene::All {
                tap_on(&mut p, Hit::AllGames);
                land(&mut p);
            }
            if all || p.shelf.hero() != Some(g) {
                if by_keys {
                    p.s.fsel = Some(Hit::Game(g));
                    assert_eq!(p.event(Event::Key(Key::Enter), &cx), Reply::Animate);
                } else {
                    assert_eq!(tap_on(&mut p, Hit::Game(g)), Reply::Animate);
                }
                land(&mut p);
            }
            let before = texts(&draw_in(&mut p, &cx));
            assert!(!mark(&before), "{before:?}");
            if by_keys {
                p.s.fsel = Some(Hit::Play);
                assert_eq!(p.event(Event::Key(Key::Enter), &cx), Reply::Redraw);
            } else {
                assert_eq!(tap_on(&mut p, Hit::Play), Reply::Redraw);
            }
            let t = texts(&draw_in(&mut p, &cx));
            assert!(has(&t, words) && has(&t, "OK"), "{t:?}");
            assert_eq!(p.softkeys(), ("Back", "OK"));
            // nothing under it takes a key or a touch
            assert_eq!(p.event(Event::Key(Key::Down), &cx), Reply::Nothing);
            let r = super::games::SAYS_OK;
            let (x, y) = (r.x + 9, r.y + 9);
            if by_keys {
                assert_eq!(p.event(Event::Key(Key::SoftLeft), &cx), Reply::Redraw);
            } else {
                p.event(Event::PenDown { x, y }, &cx);
                assert_eq!(p.event(Event::PenUp { x, y }, &cx), Reply::Redraw);
                assert_eq!(texts(&draw_in(&mut p, &cx)), before);
            }
            assert!(!has(&texts(&draw_in(&mut p, &cx)), words));
            assert_eq!(p.page(), GAMES);
        }
    }
    // its card pulled while the message is up: it goes too
    let g = p.shelf.order[..8]
        .iter()
        .copied()
        .find(|&g| p.shelf.name(g) == b"Half-Life");
    p.games_pick(g.unwrap());
    assert!(p.shelf.says());
    p.shelf.cards_moved();
    assert!(!p.shelf.says());
    NEW.take();
}

/// A Windows Mobile game starts by a tap or the D-pad's middle, from either
/// card, by its number in the cards' list; once the OS has said when, it is
/// the large one, and the picture asked for is its own last scene, by that
/// number. Another taken off before it, it is still the same game.
#[test]
fn an_old_game_starts_and_its_last_scene_is_asked_for() {
    use rp_app::system::{OLD_GAMES_KEPT, OLD_GAMES_PLAYED};
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut store = rp_pim::store::Store::new(mem);
    store.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(store))));
    let cx = ctx_full(0, Some(pics()), Some(pim));
    NEW.replace((false, his().iter().map(|p| p.0).collect()));
    let mut p = on(GAMES);
    p.shelf.come();
    cards(&mut p, &cx, 1, &his());
    tap_on(&mut p, Hit::AllGames);
    land(&mut p);
    cards(&mut p, &cx, 1, &his());
    let named = |p: &Pages, n: &[u8]| {
        let mut all = p.shelf.order[..p.shelf.count()].iter().copied();
        all.find(|&g| p.shelf.name(g) == n).unwrap()
    };
    for (name, number) in [(&b"Pocket Doom"[..], 0x1000), (b"Quake 3", 0x1003)] {
        let g = named(&p, name);
        assert_eq!(p.games_pick(g), Reply::Open(Place::OldGame(number)));
        p.s.fsel = Some(Hit::Game(g));
        assert_eq!(p.event(Event::Key(Key::Enter), &cx), Reply::Animate);
        land(&mut p);
        p.s.fsel = Some(Hit::Play);
        let by_key = p.event(Event::Key(Key::Enter), &cx);
        assert_eq!(by_key, Reply::Open(Place::OldGame(number)));
        tap_on(&mut p, Hit::AllGames);
        land(&mut p);
    }
    let mut b = [0u8; OLD_GAMES_KEPT * 8];
    b[..4].copy_from_slice(&0x1003u32.to_le_bytes());
    b[4..8].copy_from_slice(&29_000_000u32.to_le_bytes());
    rp_app::menu::save(&cx, OLD_GAMES_PLAYED, &b);
    for off in [false, true] {
        if off {
            let g = named(&p, b"Pocket Doom");
            p.shelf.take_off(g, &cx);
        }
        p.shelf.come();
        let mut scenes = 0;
        for _ in 0..80 {
            draw_in(&mut p, &cx);
            let Some(a) = p.card_ask() else { break };
            assert_ne!(a.what, b"CARDGAMEPIC", "a port's");
            if a.what == b"CARDGAMESCENE" {
                assert!(a.arg.get().starts_with(b"00001003 "), "{:?}", a.arg);
                scenes += 1;
                let len = a.arg.get().rsplit(|&c| c == b' ').next().unwrap();
                let len: usize = core::str::from_utf8(len).unwrap().parse().unwrap();
                p.net_answer(true, &vec![0x5A; len + 1], &cx);
            } else {
                p.net_answer(false, b"", &cx);
            }
        }
        let hero = p.shelf.hero().unwrap();
        assert_eq!(p.shelf.name(hero), b"Quake 3");
        // (and its small one, once, for its place among the others)
        assert!(scenes == 5 || scenes == 6, "{scenes} asks, off {off}");
        assert!(has(&texts(&draw_in(&mut p, &cx)), "WHERE YOU LEFT OFF"));
        assert_eq!(
            tap_on(&mut p, Hit::Play),
            Reply::Open(Place::OldGame(0x1003))
        );
    }
    NEW.take();
}

/// A full page: every game's icon is asked for once, those in view first,
/// and kept: the list gone down and back up asks nothing again.
#[test]
fn a_long_list_reads_each_icon_once() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = on(GAMES);
    p.shelf.come();
    let many: Vec<_> = (0..43u32)
        .map(|n| (0x3000 + n, 0, std::format!("Game {n}")))
        .collect();
    NEW.replace((false, many.iter().map(|m| m.0).collect()));
    cards(&mut p, &cx, 1, &many);
    tap_on(&mut p, Hit::AllGames);
    land(&mut p);
    p.shelf.forget_faces(&cx);
    let icon = vec![0xA5; 48 * 48 * 4];
    let mut asked = Vec::new();
    let (mut questions, mut none) = (0, 0);
    for down in [0, 700, 1400, 0] {
        for _ in 0..60 {
            draw_in(&mut p, &cx);
            let Some(a) = p.shelf.ask_cards(down, 9_999) else {
                break;
            };
            if a.what == b"CARDGAMEICON" {
                // (every third question is out of time after two of them, and
                // each answer's second program has no icon of its own)
                questions += 1;
                let all = a.arg.get().split(|&c| c == b' ').filter(|n| !n.is_empty());
                let time = if questions % 3 == 0 { 2 } else { 5 };
                let now: Vec<_> = all.take(time).map(<[u8]>::to_vec).collect();
                let have = ((1u8 << now.len()) - 1) & !2;
                let mut body = vec![now.len() as u8, have, 0, 0];
                for _ in 0..have.count_ones() {
                    body.extend(&icon);
                }
                none += usize::from(now.len() > 1);
                asked.extend(now);
                p.net_answer(true, &body, &cx);
            } else {
                p.net_answer(false, b"", &cx);
            }
        }
    }
    assert_eq!(asked.len(), 43);
    asked.sort();
    asked.dedup();
    assert_eq!(asked.len(), 43, "each once");
    assert_eq!(p.shelf.pictures(), 43 - none, "and each kept");
    assert!(questions <= 12, "a handful a question: {questions}");
    NEW.take();
}

/// R1459, his pick F: a game made for RetroPane has its light, an old
/// program has none, and no word says which is which.
#[test]
fn only_a_native_game_has_a_sunrise_under_it() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = on(GAMES);
    p.shelf.come();
    let old = [(0x4001, 0, "Quake 3".into()), (0x4002, 1, "thps2".into())];
    NEW.replace((false, vec![0x4001, 0x4002]));
    cards(&mut p, &cx, 1, &old);
    tap_on(&mut p, Hit::AllGames);
    land(&mut p);
    let f = draw_in(&mut p, &cx);
    let lights: Vec<_> = f
        .cmds()
        .filter_map(|c| match *c {
            Cmd::Pic { x, y, pic } if (pic.w, pic.h) == (144, 34) => Some((x, y)),
            _ => None,
        })
        .collect();
    assert_eq!(p.shelf.count(), 3);
    assert_eq!(lights.len(), 1, "{lights:?}");
    let under = p.spot_of(Hit::Game(0)).unwrap();
    assert_eq!(lights[0].0, under.x, "as wide as its card");
    assert_eq!(i32::from(lights[0].1) + 20, i32::from(under.bottom()));
    NEW.take();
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
        p.lib.take_list(1, b"0|z.jpg\n1|w.jpg\n");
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
    assert!(t.iter().any(|s| s.as_slice() == b"HOME"), "{t:?}");
    assert!(t.iter().any(|s| s.as_slice() == b"2 DEVICES"), "{t:?}");
    let line = b"on Home, 2 devices connected";
    assert!(t.iter().any(|s| s.as_slice() == line), "{t:?}");
    let mut g = on(GAMES);
    g.air = p.air;
    let t = texts(&draw(&mut g));
    assert!(t.iter().any(|s| s.as_slice() == b"CONNECTED"), "{t:?}");
    assert!(t.iter().any(|s| s.as_slice() == b"HEADSET"), "{t:?}");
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
/// at a place read from the card; os-0030: the arm drawn never leaves the
/// deck: the next place is read ahead into its own pair and swapped in
/// whole, a seek's place read while the old arm stays drawn.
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

/// R755 (kit os-0025): while the deck's pieces are on their way the
/// page is the deck's own glass, empty; with none to be had, the deck
/// without them, every word and key in its place. And the pieces are
/// read ahead from any page.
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
    // none to be had: plainer, and whole
    p.lib.m.art = [Thumb::Failed; super::ART.len()];
    let t = texts(&draw_in(&mut p, &cx));
    for w in ["BACK", "PAUSE", "NEXT", "SHUFFLE", "REPEAT", "SPEAKER"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    // read ahead: from another page the first ask past the icons is a piece
    let mut q = on(super::VIDEOS);
    q.lib.m.art = [Thumb::No; super::ART.len()];
    q.lib.icons_got = super::Got::Yes;
    q.reel.answer(true, b"0 0 1", &cx);
    assert!(matches!(q.lib.next_ask(), Some(Ask::Art(0))));
}

/// R755 (kit os-0025): the transport is the mock-up's painted pill of
/// black glass, one picture; no translucent fill lies over the bar (a fill
/// shows the wallpaper under its color, whatever was drawn, `Cmd::Fill`).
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

/// R767 (kit os-0028): a tick's state refresh never comes before the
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

/// R763 (kit os-0028): the page's record opens the Music app's own
/// program, which the shell opens in depth as every app.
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

/// R1194 (2026-12-26, kit 21): every sixth pixel of the card tapped is the
/// key drawn there or a hair off, or opens the Music app; as it plays,
/// paused, with a station, with nothing in the player, and on the deck
/// before its pieces are in, and with none to be had. Enter opens it from
/// the one stop it has.
#[test]
fn all_of_the_music_card_opens_the_app() {
    const STATION: &[u8] = b"P 255 12 0 00000000 0 0 0\nQ 0 \nR p Groove FM\tArtist - Song\nV 40\n";
    let full = Hit::Music(Target::Full);
    for deck in [Some(true), Some(false), None] {
        for state in ["playing", "paused", "station", "nothing"] {
            // (a store of its own: the deck's pieces fill one)
            let cx = ctx_full(0, Some(pics()), None);
            let mut p = music_playing(&cx, 0);
            match deck {
                Some(true) => give_art(&mut p.lib, &cx),
                Some(false) => p.lib.m.art = [Thumb::No; super::ART.len()],
                None => {}
            }
            match state {
                "paused" => p.lib.m.playing.as_mut().unwrap().held = true,
                "station" => {
                    p.lib.asking = Some(Ask::Player(Want::State));
                    p.net_answer(true, STATION, &cx);
                }
                "nothing" => p.lib.m.playing = None,
                _ => {}
            }
            draw_in(&mut *p, &cx);
            let tall = super::DECK;
            assert_eq!(p.card, tall, "{deck:?} {state}");
            let keys: Vec<_> = p.s.spots.each().collect();
            let mut opened = 0;
            for y in (0..tall).step_by(6).chain([tall - 1]) {
                for x in (super::MARGIN..super::MARGIN + super::WIDE).step_by(6) {
                    let at = p.s.view.y + y;
                    if p.s.list.under(at) {
                        continue;
                    }
                    let h = p
                        .hit_at(x, at)
                        .unwrap_or_else(|| panic!("{state}: ({x}, {y})"));
                    let far = |r: &Rect| {
                        let off = |a: u16, lo: u16, len: u16| {
                            lo.saturating_sub(a).max((a + 1).saturating_sub(lo + len))
                        };
                        off(x, r.x, r.w).max(off(y, r.y, r.h))
                    };
                    let on = keys.iter().rev().find(|(r, _)| far(r) == 0);
                    match on {
                        Some(&(_, k)) => assert_eq!(h, k, "{state}: ({x}, {y})"),
                        None if h == full => opened += 1,
                        None => assert!(
                            keys.iter()
                                .any(|(r, k)| *k == h && far(r) <= rp_app::kit::TAP_SLOP),
                            "{state}: ({x}, {y}) is {h:?}, not near"
                        ),
                    }
                }
            }
            assert!(opened > 100, "{deck:?} {state}: {opened} open the app");
            // the song's words, down and up in two places
            let (y, to) = if deck.is_some() { (262, 236) } else { (60, 50) };
            p.event(
                Event::PenDown {
                    x: 200,
                    y: p.s.view.y + y,
                },
                &cx,
            );
            let up = p.event(
                Event::PenUp {
                    x: 196,
                    y: p.s.view.y + to,
                },
                &cx,
            );
            let open = Reply::Open(Place::App(rp_app::system::MUSIC));
            assert_eq!(up, open, "{deck:?} {state}: the words");
            let stops = p.s.spots.each().filter(|(_, h)| *h == full).count();
            assert_eq!(stops, 1, "one stop of the D-pad's");
            p.s.fsel = Some(full);
            assert_eq!(p.event(Event::Key(Key::Enter), &cx), open, "Enter");
        }
    }
    // no other page's card opens it
    for page in [super::VIDEOS, SYSTEM] {
        assert_eq!(on(page).card, 0);
    }
}

/// R764: System reads the volume, and its slider sets it.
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
    assert!(t.contains(&b"Volume".to_vec()), "{t:?}");
    assert!(t.contains(&b"40%".to_vec()), "{t:?}");
    let r = p
        .spot(Hit::Music(Target::Volume))
        .expect("the slider is a target");
    tap(&mut p, r.x + 2, r.y + r.h / 2);
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"volume 0");
    p.net_answer(true, b"S 0 0\nV 0\n", &cx);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"Muted".to_vec()), "{t:?}");
}

/// The battery's dial on System (R707's reading): its share, and whether
/// it is on battery, charging on the dock, or full.
#[test]
fn system_shows_the_batterys_charge() {
    let mut p = on(SYSTEM);
    assert!(texts(&draw(&mut p)).contains(&b"Not read".to_vec()));
    for (charge, word) in [
        ((84, false), &b"84%"[..]),
        ((84, false), b"On battery"),
        ((40, true), b"Charging"),
        ((100, true), b"Full"),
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

/// R1143 (2026-12-25, kit 19, the card said): a station tuned in the app
/// while the card waited behind it is on the card once it is back, with no
/// key pressed.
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

/// The ring takes only [`rp_app::RADIO_PAGES`]' faces again when a radio or
/// a device changes: every other page must be drawn the same whatever they
/// say, and those must not. (An open one is drawn again by the same list:
/// Music and Videos were not, their headset's line left as it was.)
#[test]
fn only_the_radio_pages_are_drawn_otherwise_when_the_radios_change() {
    use rp_app::radio::{Kind, Note};
    let name = |b: &[u8]| {
        let mut n = [0u8; 32];
        n[..b.len()].copy_from_slice(b);
        n
    };
    let dev = |id, kind, connected| Note::Found {
        id,
        name: name(b"A50"),
        len: 3,
        kind,
        paired: true,
        connected,
    };
    let radios = |wifi, bt| Note::Radios { wifi, bt };
    let says: [&[Note]; 6] = [
        &[radios(true, false)],
        &[radios(false, true)],
        &[radios(true, true), dev(1, Kind::Headset, false)],
        &[radios(true, true), dev(1, Kind::Headset, true)],
        &[radios(true, true), dev(2, Kind::Controller, true)],
        &[
            radios(true, true),
            Note::WifiJoined {
                name: name(b"Axim"),
                len: 4,
                addr: [10, 0, 0, 2],
            },
            Note::BtSignal { percent: 40 },
        ],
    ];
    let mut shows = 0u8;
    for page in 0..PAGES.len() as u8 {
        let quiet = draw(&mut on(page));
        let mut keys = vec![0u32; 16 * 1024];
        let n = rp_draw::changes::cmd_keys(&quiet, &mut keys).expect("room for the keys");
        let keys = &keys[..n * rp_draw::changes::KEY_WORDS];
        assert!(n > 0, "page {page} draws something");
        let again = draw(&mut on(page));
        assert!(rp_draw::changes::same_keys(&again, keys), "page {page}");
        for told in says {
            let mut p = on(page);
            for &n in told {
                let _ = rp_app::Program::radio(&mut *p, n, &ctx(0));
            }
            if !rp_draw::changes::same_keys(&draw(&mut p), keys) {
                shows |= 1 << page;
            }
        }
    }
    assert_eq!(shows, rp_app::RADIO_PAGES, "{shows:#09b}");
}

/// The faces drawn behind Today come from one program turned from page to
/// page: each is drawn as one opened there would be, whichever came before.
#[test]
fn a_page_turned_to_is_drawn_as_one_opened_there() {
    use rp_app::Program as _;
    let pages = PAGES.len() as u8;
    for from in 0..pages {
        let mut p = on(from);
        for to in (0..pages).chain((0..pages).rev()) {
            assert!(p.reopen(rp_app::INTENT_PAGE + to));
            draw(&mut p);
            let mut keys = vec![0u32; 16 * 1024];
            let n = rp_draw::changes::cmd_keys(&draw(&mut on(to)), &mut keys).expect("room");
            let keys = &keys[..n * rp_draw::changes::KEY_WORDS];
            assert!(
                rp_draw::changes::same_keys(&draw(&mut p), keys),
                "{from}, then {to}"
            );
        }
    }
}

/// Four of nine films as the player says them, the second one not playable,
/// the third not looked at; every picture there but the last one's.
const REEL: &[u8] = b"9 0 4\n6|2|+|p|63488|600|4200|Morning Light\n1|0|+|n|31|0|0|Old Tape\n8|7|+|?|2016|0|0|Orbit\n3|4|-|p|0|0|3480|Glacier Lake";

/// The Videos page with `list`, its pictures answered as it asks: what it
/// asked for them.
fn reel(p: &mut Pages, list: &[u8], cx: &Ctx) -> Vec<Vec<u8>> {
    let mut asked = Vec::new();
    let mut late = 0;
    loop {
        let Some(a) = p.card_ask() else {
            // (the picture before goes into the dark first)
            if late > 500 {
                break;
            }
            late += 100;
            p.reel.tick(cx.ms + late, true);
            continue;
        };
        match a.what {
            b"CARDFILES" => p.net_answer(true, list, cx),
            b"CARDFILMPIC" => {
                asked.push(a.arg.get().to_vec());
                p.net_answer(true, &[0x55; 96 * 54 * 2], cx)
            }
            _ => p.net_answer(false, b"", cx),
        };
    }
    asked
}

fn tints(f: &Frame) -> Vec<(Rect, Argb)> {
    let of = |c: &Cmd| match *c {
        Cmd::Tint { r, color } => Some((r, color)),
        _ => None,
    };
    f.cmds().filter_map(of).collect()
}

#[test]
fn the_videos_card_shows_four_films_with_their_words_and_asks_each_picture_once() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = on(VIDEOS);
    assert_eq!(
        reel(&mut p, REEL, &cx),
        [b"0".to_vec(), b"7".to_vec(), b"2".to_vec()]
    );
    let f = draw_in(&mut p, &cx);
    let said = texts(&f);
    for t in [
        &b"Morning Light"[..],
        b"1 h 0 min left",
        b"Old Tape",
        b"Not played yet",
        b"Orbit",
        b"New",
        b"Glacier Lake",
        b"58 min",
        b"ALL 9 FILMS  >",
        b"PLAYS TO",
    ] {
        assert!(said.contains(&t.to_vec()), "{:?}", std::str::from_utf8(t));
    }
    // Come back to, the same films: the list again, no picture again.
    p.reopen(0);
    assert_eq!(reel(&mut p, REEL, &cx), Vec::<Vec<u8>>::new());
    // The first watched on: its picture carries its place, so once more.
    let on = std::str::from_utf8(REEL).unwrap().replace("600", "900");
    p.reopen(0);
    assert_eq!(reel(&mut p, on.as_bytes(), &cx), [b"2".to_vec()]);
}

#[test]
fn every_film_of_the_videos_card_plays_there_by_stylus_and_by_d_pad() {
    let cx = ctx_full(0, Some(pics()), None);
    // What each place asks of the player, or opens: a film that can't be
    // played opens in the app, which says why.
    type Want<'a> = Result<&'a [u8], Place>;
    let want: [(u16, u16, Want); 5] = [
        (200, 100, Ok(b"open 2")),
        (200, 330, Err(Place::Film(1))),
        (200, 390, Ok(b"open 7")),
        (420, 460, Ok(b"open 4")),
        (240, 507, Err(Place::App(rp_app::system::VIDEOS))),
    ];
    let check = |p: &mut Pages, r: Reply, want: &Want, at: &str| match want {
        Ok(word) => {
            assert_eq!(r, Reply::Animate, "{at}");
            let a = p.card_ask().expect("a word to the player");
            assert_eq!((a.what, a.arg.get()), (&b"CARDFILM"[..], *word), "{at}");
        }
        Err(place) => assert_eq!(r, Reply::Open(*place), "{at}"),
    };
    let fresh = || {
        let mut p = on(VIDEOS);
        reel(&mut p, REEL, &cx);
        let _ = draw_in(&mut p, &cx);
        p
    };
    for (x, y, does) in &want {
        let mut p = fresh();
        let r = tap(&mut p, *x, *y);
        check(&mut p, r, does, "stylus");
    }
    for (k, (.., does)) in want.iter().enumerate() {
        let mut p = fresh();
        for _ in 0..=k {
            p.event(Event::Key(Key::Down), &cx);
            let _ = draw_in(&mut p, &cx);
        }
        let r = p.event(Event::Key(Key::Enter), &cx);
        check(&mut p, r, does, "D-pad");
    }
}

/// Findings 12 and 21: a film tapped plays on the card. The page says where
/// its picture may lie only while it plays, the page still and the picture
/// whole; its words are "Opening..." till then; a tap holds it; a row's film
/// becomes the large one; and one heard already is seen when the page is
/// come to.
#[test]
fn a_film_plays_on_the_card_and_a_tap_holds_it() {
    let at = |ms| ctx_full(ms, Some(pics()), None);
    // The clock on by `n` steps, what is asked of the player answered `said`.
    let run = |p: &mut Pages, ms: &mut u32, n: u32, said: &[u8]| {
        let mut words = Vec::new();
        for _ in 0..n {
            *ms += 16;
            p.event(Event::Tick, &at(*ms));
            if let Some(a) = p.card_ask() {
                match a.what {
                    b"CARDFILM" => {
                        words.push(a.arg.get().to_vec());
                        p.net_answer(true, said, &at(*ms));
                    }
                    b"CARDFILES" => _ = p.net_answer(true, REEL, &at(*ms)),
                    _ => _ = p.net_answer(true, &[0x55; 96 * 54 * 2], &at(*ms)),
                }
            }
            let _ = draw_in(p, &at(*ms));
        }
        words
    };
    let mut p = on(VIDEOS);
    let mut ms = 1000;
    run(&mut p, &mut ms, 60, b"- 0 0 0 0 4");
    assert_eq!(p.film_at(), None);
    let still = run(&mut p, &mut ms, 60, b"- 0 0 0 0 4");
    assert!(still.is_empty(), "nothing up, nothing asked: {still:?}");
    tap(&mut p, 200, 100);
    let words = run(&mut p, &mut ms, 20, b"o 2 0 0 0 4");
    assert_eq!(words[0], b"open 2");
    assert!(words[1..].iter().all(|w| w == b"card") && words.len() > 2);
    assert_eq!(p.film_at(), None, "not before its picture");
    assert!(texts(&draw_in(&mut p, &at(ms))).contains(&b"Opening...".to_vec()));
    run(&mut p, &mut ms, 20, b"p 2 600000 4200000 0 4");
    let y = p.film_at().expect("it lies on the card");
    assert_eq!(y, CARD_VIEW.y + super::films::LARGE.y);
    assert_eq!(
        (
            super::films::LARGE.x,
            super::films::LARGE.w,
            super::films::LARGE.h
        ),
        rp_app::system::FILM_CARD
    );
    // The page moved: not while it does, nor cut by the page's edge.
    p.s.list.show(700, 40, i32::from(CARD_VIEW.h));
    run(&mut p, &mut ms, 2, b"p 2 600000 4200000 0 4");
    assert_eq!(p.film_at(), None);
    run(&mut p, &mut ms, 60, b"p 2 600000 4200000 0 4");
    assert_eq!(p.film_at(), None, "cut");
    p.s.list.top();
    run(&mut p, &mut ms, 60, b"p 2 600000 4200000 0 4");
    assert_eq!(p.film_at(), Some(y));
    // Held: put away, then its new picture and place asked for.
    tap(&mut p, 200, 100);
    let words = run(&mut p, &mut ms, 4, b"h 2 610000 4200000 0 4");
    assert_eq!(words[0], b"go 0");
    assert_eq!(p.film_at(), None);
    let was = p.reel.asked_at();
    run(&mut p, &mut ms, 60, b"- 0 0 0 0 5");
    assert!(p.reel.asked_at() > was, "the list asked for again");
    // Another from its row: the large one from now on.
    tap(&mut p, 200, 390);
    run(&mut p, &mut ms, 80, b"p 7 0 60000 0 5");
    assert_eq!(p.film_at(), Some(y));
    assert_eq!(p.reel.row(0), Some(8));
    // One that can't be played after all: the app says why.
    p.event(Event::Key(Key::SoftLeft), &at(ms));
    let mut p = on(VIDEOS);
    run(&mut p, &mut ms, 60, b"- 0 0 0 0 4");
    tap(&mut p, 200, 100);
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"open 2");
    assert_eq!(
        p.net_answer(true, b"x 2 0 0 0 4\nThe file is damaged", &at(ms)),
        Reply::Open(Place::Film(6))
    );
    // Heard already as the page is come to: seen on it.
    let mut p = on(VIDEOS);
    run(&mut p, &mut ms, 90, b"p 2 600000 4200000 0 4");
    assert_eq!(p.film_at(), Some(y));
}

#[test]
fn the_glass_takes_the_film_s_color_and_fades_to_the_next_one_s() {
    let at = |ms| ctx_full(ms, Some(pics()), None);
    let mut p = on(VIDEOS);
    let glass = |p: &mut Pages, ms| {
        let f = draw_in(p, &at(ms));
        // The card's middle, all its width but the rim.
        tints(&f)
            .into_iter()
            .find(|t| t.0.w == WIDE - 2)
            .map(|t| t.1)
    };
    reel(&mut p, REEL, &at(1000));
    let red = glass(&mut p, 1000).unwrap();
    assert_eq!(red & 0x00FF_FFFF, 0x00FF_0000, "there with the card");
    assert_eq!(glass(&mut p, 5000), Some(red));
    // Another film seen last: green. A frame every 16 ms, a question each.
    p.reopen(0);
    let next = b"1 0 5\n6|2|+|p|2016|0|4200|Orbit";
    let mut was = Vec::new();
    let (mut steps, mut asked) = (0, 0);
    for ms in (10_000..12_000).step_by(16) {
        if let Some(a) = p.card_ask() {
            // (how the player stands is no question of the pictures')
            asked += i32::from(a.what != b"CARDFILM");
            let small = [0x55; 96 * 54 * 2];
            if a.what == b"CARDFILM" {
                p.net_answer(true, b"- 0 0 0 0 5", &at(ms));
                continue;
            }
            let said: &[u8] = if a.what == b"CARDFILES" { next } else { &small };
            p.net_answer(true, said, &at(ms));
        }
        p.reel.tick(ms, true);
        // The bands down the card, and how dark the picture is.
        let all = tints(&draw_in(&mut p, &at(ms)));
        let dark = all.iter().find(|t| t.0.w == 424).map(|t| t.1);
        let now: Vec<Argb> = all
            .iter()
            .filter(|t| t.0.w == WIDE - 2)
            .map(|t| t.1)
            .collect();
        if let Some((before, was_dark)) = was.pop() {
            let before: Vec<Argb> = before;
            if before.len() == now.len() && before != now {
                steps += 1;
                assert_eq!(dark, was_dark, "the picture moves at {ms} too");
                for (a, b) in before.iter().zip(&now) {
                    let (red, green) = (|c: u32| c >> 16 & 255, |c: u32| c >> 8 & 255);
                    assert!(red(*b) <= red(*a) && green(*b) >= green(*a));
                    // (a fifth strong: under a shade of the panel's 32)
                    assert!((red(*a) - red(*b)) / 5 < 8, "a jump at {ms}");
                }
            }
        }
        was.push((now, dark));
    }
    assert_eq!(asked, 2);
    assert!(steps >= 30, "{steps} steps");
    assert_eq!(was[0].0.len(), 4);
    for c in &was[0].0 {
        assert_eq!(c & 0x00FF_FFFF, 0x0000_FF00);
    }
    // It asks to be drawn until it is there, then rests.
    assert_eq!(p.reel.tick(12_000, true), (false, false));
    // No film, no color: the plain glass.
    p.reopen(0);
    reel(&mut p, b"0 0 6", &at(20_000));
    assert_eq!(glass(&mut p, 20_500), None);
}

/// The film shown goes into the dark whole, its words with its picture,
/// and the next comes out of it whole; the rows change in the dark. Never
/// one film's words over another's picture (the tracker's call,
/// 2026-12-26, on the recording). Back to the first one halfway: from
/// where it is, no jump.
#[test]
fn a_film_s_words_go_and_come_with_its_picture() {
    let store = pics();
    let at = |ms| ctx_full(ms, Some(store), None);
    let list =
        |a: &str, b: &str| format!("2 0 5\n6|2|+|p|63488|600|4200|{a}\n7|3|+|p|2016|60|4200|{b}");
    let lake = list("Lake", "Orbit");
    let orbit = list("Orbit", "Lake");
    let mut p = on(VIDEOS);
    reel(&mut p, lake.as_bytes(), &at(0));
    p.reel.tick(5_000, true);
    p.reel.tick(5_300, true);
    let f = draw_in(&mut p, &at(5_300));
    let title = f.cmds().find_map(|c| match *c {
        Cmd::Text { baseline, text, .. } if f.text_of(text) == b"Lake" => Some(baseline),
        _ => None,
    });
    let text_at = |y| Some(y) == title;
    // Frames from `from` on, `said` the list: the picture's key, how dark,
    // whether the large film's words are under the dark, and whose.
    let mut moved = Vec::new();
    let mut run = |from: u32, to: u32, said: &str| {
        p.reopen(0);
        let mut seen = Vec::new();
        for ms in (from..to).step_by(16) {
            if let Some(a) = p.card_ask() {
                let small = [0x55; 96 * 54 * 2];
                let said: &[u8] = if a.what == b"CARDFILES" {
                    said.as_bytes()
                } else {
                    &small
                };
                p.net_answer(true, said, &at(ms));
            }
            p.reel.tick(ms, true);
            let f = draw_in(&mut p, &at(ms));
            moved.push(p.quick());
            let (mut key, mut dark, mut words) = (None, 0, Vec::new());
            for c in f.cmds() {
                match *c {
                    Cmd::Pic16 { pic, .. } => key = Some(pic.key()),
                    Cmd::Tint { r, color } if r.w == 424 => dark = color >> 24,
                    Cmd::Text { baseline, text, .. } if text_at(baseline) => {
                        words.push((dark == 0, f.text_of(text).to_vec()));
                    }
                    _ => {}
                }
            }
            assert!(words.len() < 2, "{words:?}");
            seen.push((key, dark, words.pop()));
        }
        seen
    };
    let seen = run(10_000, 12_000, &orbit);
    let first = seen[0].0.expect("the lake's picture");
    let (mut dark, mut lit) = (0, 0);
    for (k, (key, _, words)) in seen.iter().enumerate() {
        match (key, words) {
            (Some(key), Some((under, name))) => {
                assert!(under, "words over the dark in frame {k}");
                let whose: &[u8] = if *key == first { b"Lake" } else { b"Orbit" };
                assert_eq!(name, whose, "frame {k}");
                lit += 1;
            }
            (None, None) => dark += 1,
            _ => panic!("frame {k}: {key:?} {words:?}"),
        }
    }
    assert!(dark > 0 && lit > 60, "{dark} dark, {lit} lit");
    assert_ne!(seen.last().unwrap().0, Some(first));
    // Back to the lake, and halfway there Orbit was the last after all.
    let half = run(20_000, 20_120, &lake);
    let back = run(20_120, 21_000, &orbit);
    let darks: Vec<u32> = half.iter().chain(&back).map(|s| s.1).collect();
    assert!(darks.iter().any(|&d| d > 80) && darks.iter().all(|&d| d < 200));
    assert!(
        darks.windows(2).all(|w| w[0].abs_diff(w[1]) < 40),
        "a jump: {darks:?}"
    );
    assert_eq!(darks.last(), Some(&0));
    // It says it moves by the clock while it does (stepped as often as the
    // screen shows, and graded), then no more.
    let n = moved[..125].iter().filter(|&&m| m).count();
    // (down and up, 250 ms each; both films one color, so no glass)
    assert!((30..=36).contains(&n), "{n} frames");
    assert!(!moved[124] && !moved.last().unwrap());
}

/// Another film's picture replaces the one shown, large and small: a
/// picture the renderer has read is final, so what was written into it was
/// lost and the new film's words stood over the old one's picture (seen in
/// the recording of the card's movements, 2026-12-26). The page looked for
/// halfway, too, which reads what is there of the large one.
#[test]
fn a_changed_film_s_picture_is_never_the_one_before() {
    let store = pics();
    let at = |ms| ctx_full(ms, Some(store), None);
    let mut p = on(VIDEOS);
    let mut show = |list: &str, px: u8, ms: u32| {
        p.reopen(0);
        let mut late = 0;
        while late < 1500 {
            let Some(a) = p.card_ask() else {
                late += 100;
                p.reel.tick(ms + late, true);
                continue;
            };
            match a.what {
                b"CARDFILES" => p.net_answer(true, list.as_bytes(), &at(ms)),
                b"CARDFILMPIC" => {
                    p.reel.heal(&at(ms + 2000));
                    let n = if a.arg.get().contains(&b' ') {
                        424 * 12
                    } else {
                        96 * 54
                    };
                    p.net_answer(true, &vec![px; n * 2], &at(ms))
                }
                _ => p.net_answer(false, b"", &at(ms)),
            };
        }
        // Shown: every picture read, as the renderer does.
        let f = draw_in(&mut p, &at(ms + 1000));
        f.cmds()
            .filter_map(|c| match *c {
                Cmd::Pic {
                    x: 28 | 32 | 440..,
                    pic,
                    ..
                }
                | Cmd::Pic16 { pic, .. } => Some(store.read(pic, <[u32]>::to_vec).expect("there")),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let two = |shot: &str, a: &str, b: &str| {
        format!("2 0 5\n6|2|{shot}|p|63488|600|4200|{a}\n7|3|+|p|63488|600|4200|{b}")
    };
    let was = show(&two("*7", "Morning Light", "Orbit"), 0x11, 1_000);
    for (shot, px, ms) in [("*8", 0xEE, 9_000), ("+", 0x55, 18_000)] {
        let (a, b) = if px == 0xEE {
            ("Orbit", "Morning Light")
        } else {
            ("Morning Light", "Orbit")
        };
        let now = show(&two(shot, a, b), px, ms);
        assert!(
            now.len() >= 6 && now.len() == was.len(),
            "{} {}",
            was.len(),
            now.len()
        );
        for (k, (w, n)) in was.iter().zip(&now).enumerate() {
            // From the first row to the last: no strip of the old one left.
            let same = w.iter().zip(n).filter(|(w, n)| w == n).count();
            assert!(same * 4 < w.len(), "picture {k}: {same} of {}", w.len());
        }
    }
}

/// The picture the large film was left at comes in strips, each asked once,
/// and is seen only when all of it is there; failing, the small one is
/// stretched; on its way to the card, it is waited for.
#[test]
fn the_kept_picture_comes_whole_out_of_the_dark() {
    let store = pics();
    let at = |ms| ctx_full(ms, Some(store), None);
    let list = |shot: &str| format!("1 0 5\n6|2|{shot}|p|63488|600|4200|Morning Light");
    let strip = vec![0xFF; 424 * 12 * 2];
    let pictures = |p: &mut Pages, ms| {
        let f = draw_in(p, &at(ms));
        f.cmds().filter(|c| matches!(c, Cmd::Pic16 { .. })).count()
    };
    let mut p = on(VIDEOS);
    let take = |p: &mut Pages, shot: &str, fail: Option<usize>| {
        p.reopen(0);
        let mut asked = Vec::new();
        let mut late = 0;
        loop {
            let Some(a) = p.card_ask() else {
                if late > 500 {
                    break;
                }
                late += 100;
                p.reel.tick(1000 + late, true);
                continue;
            };
            match a.what {
                b"CARDFILES" => p.net_answer(true, list(shot).as_bytes(), &at(1000)),
                b"CARDFILMPIC" if a.arg.get().contains(&b' ') => {
                    assert_eq!(pictures(p, 1000), 0, "half a picture seen");
                    asked.push(std::str::from_utf8(a.arg.get()).unwrap().into());
                    p.net_answer(fail != Some(asked.len()), &strip, &at(1000))
                }
                b"CARDFILMPIC" => {
                    asked.push(std::string::String::from("small"));
                    p.net_answer(true, &[0x55; 96 * 54 * 2], &at(1000))
                }
                _ => p.net_answer(false, b"", &at(1000)),
            };
        }
        asked
    };
    assert_eq!(take(&mut p, "~", None).len(), 0);
    let all: Vec<_> = (0..20).map(|k| format!("2 {k}")).collect();
    assert_eq!(take(&mut p, "*7", None), all);
    assert_eq!(pictures(&mut p, 1000), 3);
    // It rises, then rests.
    let dark = |p: &mut Pages, ms| {
        tints(&draw_in(p, &at(ms)))
            .into_iter()
            .find(|t| t.0.w == 424)
            .map_or(0, |t| t.1 >> 24)
    };
    assert!(dark(&mut p, 1000) > 0xF0);
    let half = dark(&mut p, 1125);
    assert!((0x60..0xA0).contains(&half), "{half:x}");
    assert_eq!(dark(&mut p, 1250), 0);
    assert!(!p.reel.tick(1300, true).0);
    // The same again: nothing asked. Another picture: all of it.
    assert_eq!(take(&mut p, "*7", None).len(), 0);
    assert_eq!(take(&mut p, "*8", None), all);
    // The card out in the middle: the small one instead.
    let asked = take(&mut p, "*9", Some(3));
    assert_eq!(asked, ["2 0", "2 1", "2 2", "small"]);
    assert_eq!(pictures(&mut p, 5000), 3);
}

/// Finding 20: past the ring's pages the program is an app's empty window:
/// its name in the head, the same foot for every app, nothing asked but the
/// icons; and the ring's page again when one is named.
#[test]
fn past_the_ring_s_pages_it_is_an_app_s_empty_window() {
    use rp_app::system::{APPS, PAGE_SYSTEM};
    let head = rp_app::CONTENT.y + rp_app::EMPTY_HEAD;
    let mut p = Pages::opened(System::DEFAULT, rp_app::INTENT_EMPTY);
    let mut foot = None;
    for (n, name) in (0..).zip(APPS) {
        assert!(p.reopen(rp_app::INTENT_EMPTY + n));
        let f = draw_in(&mut p, &ctx_full(1000, None, None));
        assert!(texts(&f).contains(&name.as_bytes().to_vec()), "{name}");
        assert!(!p.over_wallpaper(), "an app's own window");
        let panels: Vec<Rect> = f
            .cmds()
            .filter_map(|c| match c {
                Cmd::Panel { r, .. } if r.y > rp_app::CONTENT.y => Some(*r),
                _ => None,
            })
            .collect();
        assert_eq!(panels.len(), 2);
        assert!(
            panels.iter().all(|r| r.y >= head),
            "nothing shared in the head"
        );
        assert_eq!(*foot.get_or_insert(panels.clone()), panels);
        assert!(!p.quick());
    }
    assert!(!p.reopen(rp_app::INTENT_EMPTY + APPS.len() as u8));
    assert!(p.reopen(rp_app::INTENT_PAGE + PAGE_SYSTEM));
    assert_eq!((p.page(), p.over_wallpaper()), (PAGE_SYSTEM, true));
}
