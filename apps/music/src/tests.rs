//! The Music app driven as the D-pad, the stylus and a finger drive it
//! (the owner's rule of 2026-12-03: every screen by both), its card and
//! player questions asked and answered as the OS answers them (R787c step
//! 6: moved with the app from the ring's tests).

extern crate std;

use super::*;
use rp_app::Program;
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
};

/// The small font, its own as on the device (a list's rows are told by it).
static LABEL: Font = Font {
    line: 16,
    ascent: 12,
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
    label: &LABEL,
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
                self.draw(f, cx);
            }
        }
    };
}

spots!(MusicApp, Spot);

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

const COVER_JPEG: &[u8] = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");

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

/// The menu opened as the page shows it: Now Playing's right softkey
/// (R805), the band's three dots elsewhere.
fn open_menu(p: &mut MusicApp) {
    draw(p);
    if p.softkeys().1 == "Menu" {
        key(p, Key::SoftRight);
    } else {
        tap(p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    }
    assert!(p.lib.m.menu.is_open());
}

/// The Music app playing song 0, its library read.
fn music_app(cx: &Ctx) -> Box<MusicApp> {
    let mut p = music_program(cx, 0);
    draw(&mut p);
    p
}

#[test]
fn the_app_s_tabs_by_softkey_swipe_foot_and_d_pad() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    // Now Playing's right softkey is the menu (R805)
    assert_eq!(p.softkeys(), ("Back", "Menu"));
    key(&mut p, Key::SoftRight);
    assert!(p.lib.m.menu.is_open());
    key(&mut p, Key::SoftLeft);
    assert!(!p.lib.m.menu.is_open());
    tap_on(&mut p, Spot::Music(Target::Tab(1)));
    assert_eq!(p.tab(), Some(Tab::Songs));
    // the right softkey round the library's tabs
    assert_eq!(p.softkeys(), ("Now Playing", "Albums"));
    key(&mut p, Key::SoftRight);
    assert_eq!(p.tab(), Some(Tab::Albums));
    key(&mut p, Key::SoftRight);
    assert_eq!(p.tab(), Some(Tab::Artists));
    key(&mut p, Key::SoftRight);
    assert_eq!(p.tab(), Some(Tab::Genres));
    key(&mut p, Key::SoftRight);
    assert_eq!(p.tab(), Some(Tab::Songs));
    swipe(&mut p, 400, 100);
    assert_eq!(p.tab(), Some(Tab::Albums));
    swipe(&mut p, 100, 400);
    assert_eq!(p.tab(), Some(Tab::Songs));
    let r = p.spot(Spot::Music(Target::Tab(3))).expect("the foot tab");
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    assert_eq!(p.tab(), Some(Tab::Artists));
    // Back from a library tab: Now Playing, never out of the app
    key(&mut p, Key::SoftLeft);
    assert_eq!(p.tab(), Some(Tab::Now));
    // the D-pad past the last target on the right: the tab beside
    for _ in 0..40 {
        if p.tab() != Some(Tab::Now) {
            break;
        }
        key(&mut p, Key::Right);
    }
    assert_eq!(p.tab(), Some(Tab::Songs));
}

#[test]
fn a_song_tapped_in_songs_sends_the_list_as_the_queue() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    tap_on(&mut p, Spot::Music(Target::Tab(1)));
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"40 songs".to_vec()), "{t:?}");
    // songs in letter groups by title: "A song 0" and "A song 26" first
    let s = p.lib.m.lib.by_title[1];
    tap_on(&mut p, Spot::Music(Target::Song(s)));
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDQUEUE");
    assert_eq!(a.arg.get(), format!("{s} 80").as_bytes());
    let mut body = vec![0u8; 100];
    let n = p.net_body(0, &mut body, &cx);
    assert_eq!(n, 80);
    let order: Vec<u8> = body[..n].chunks(2).map(|c| c[0]).collect();
    assert_eq!(order, p.lib.m.lib.by_title[..40].to_vec());
    // each song's artist beside it, for the shuffle's spread
    assert!(
        body[..n]
            .chunks(2)
            .all(|c| c[1] == p.lib.m.lib.songs[usize::from(c[0])].artist)
    );
}

#[test]
fn the_letters_jump_to_their_group_by_pen_and_d_pad() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    tap_on(&mut p, Spot::Music(Target::Tab(1)));
    let r = p.lib.m.rail.find(Target::Letter(b'M')).expect("the rail");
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
    give_art(&mut p.lib, &cx);
    draw_in(&mut p, &cx);
    let g = super::seek_groove();
    let r = p.spot(Spot::Music(Target::Seek)).expect("the seek bar");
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
    p.s.fsel = Some(Spot::Music(Target::Seek));
    key(&mut p, Key::Right);
    assert_eq!(p.card_ask().unwrap().arg.get(), b"seek 300");
}

#[test]
fn up_next_shows_the_os_s_queue_and_the_modes_its_keys() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 2 3 10 00000000 1 2 70\nQ 1 000203\n", &cx);
    assert_eq!(
        (p.lib.m.qlen, p.lib.m.qat, p.lib.m.modes),
        (3, 1, (true, 2))
    );
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"D song 3".to_vec()), "{t:?}");
    assert!(!t.contains(&b"A song 0".to_vec()), "played already");
    assert!(t.contains(&b"REPEAT 1".to_vec()), "{t:?}");
    tap_on(&mut p, Spot::Music(Target::Repeat));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"repeat off");
    p.net_answer(true, b"P 2 3 10 00000000 1 0 70\nQ 1 000203\n", &cx);
    tap_on(&mut p, Spot::Music(Target::Shuffle));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"shuffle off");
    p.net_answer(true, b"P 2 3 10 00000000 0 0 70\nQ 1 000203\n", &cx);
    tap_on(&mut p, Spot::Music(Target::Queue(3)));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"3");
}

#[test]
fn an_album_plays_by_track_and_its_shuffle_turns_shuffle_on() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    let r = p.spot(Spot::Music(Target::Tab(2))).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"4 albums".to_vec()), "{t:?}");
    let al = p.lib.m.lib.album_order[0];
    tap_on(&mut p, Spot::Music(Target::Album(al)));
    assert_eq!(p.softkeys().0, "Albums");
    tap_on(&mut p, Spot::Music(Target::ShuffleAll));
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDQUEUE");
    let mut body = vec![0u8; 100];
    let n = p.net_body(0, &mut body, &cx);
    let order: Vec<u8> = body[..n].chunks(2).map(|c| c[0]).collect();
    let tracks: Vec<u8> = order
        .iter()
        .map(|&s| p.lib.m.lib.songs[usize::from(s)].track)
        .collect();
    assert!(tracks.windows(2).all(|w| w[0] <= w[1]), "{tracks:?}");
    p.net_answer(true, b"P 0 0 0\n", &cx);
    assert_eq!(p.card_ask().unwrap().arg.get(), b"shuffle on");
    p.net_answer(true, b"P 0 0 0 00000000 1 0 60\n", &cx);
    assert!(p.lib.m.modes.0);
    // Back: the albums again
    key(&mut p, Key::SoftLeft);
    assert_eq!((p.tab(), p.lib.m.detail), (Some(Tab::Albums), None));
}

/// Every target of every tab of the app is reached by the D-pad.
#[test]
fn every_app_target_is_reached_by_the_d_pad() {
    let cx = ctx(0);
    for tab in 0..4u8 {
        let mut base = music_app(&cx);
        let r = base.spot(Spot::Music(Target::Tab(tab))).unwrap();
        tap(&mut base, r.x + r.w / 2, r.y + r.h / 2);
        let all: Vec<Spot> = base
            .s
            .spots
            .rects()
            .filter(|r| base.s.screen(*r).is_some_and(|s| s.h == r.h))
            .filter_map(|r| base.s.spots.at(r.x + r.w / 2, r.y + r.h / 2))
            .collect();
        let mut seen = vec![];
        let mut todo = vec![None::<Spot>];
        while let Some(from) = todo.pop() {
            for k in [Key::Down, Key::Up, Key::Left, Key::Right] {
                let mut q = music_app(&cx);
                let r = q.spot(Spot::Music(Target::Tab(tab))).unwrap();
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
                if q.tab() != base.tab() {
                    continue;
                }
                if let Some(h) = q.s.fsel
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
    let r = p.spot(Spot::Music(Target::Tab(2))).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    draw_in(&mut p, &cx);
    // the first album on the screen: its cover from its track 1
    let al = p.lib.m.lib.album_order[0];
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDCOVER");
    let first = p.lib.m.lib.album_first(al);
    assert_eq!(p.lib.m.lib.songs[usize::from(first)].track, 1);
    assert_eq!(a.arg.get(), format!("{first} 0").as_bytes());
    // it has none: the made sleeve stays, and it is not asked again
    p.net_answer(false, b"", &cx);
    draw_in(&mut p, &cx);
    let a = p.card_ask().unwrap();
    assert_ne!(a.arg.get(), format!("{first} 0").as_bytes());
    // the next has one: read whole, drawn as its picture
    let al2 = p.lib.asking.map(|a| match a {
        Ask::Sleeve(_, al) => al,
        _ => panic!("{a:?}"),
    });
    feed_answer(&mut p.lib, &cx, COVER_JPEG);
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
fn feed_answer(p: &mut super::media::Media, cx: &Ctx, file: &[u8]) {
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
/// into a different view in the app and then went back"): the app open on
/// a playing record keeps it turning from its first tick.
#[test]
fn the_record_keeps_turning_once_the_app_is_open() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_program(&cx, 0);
    give_art(&mut p.lib, &cx);
    p.lib.m.playing = p.lib.m.playing.map(|mut q| {
        q.held = false;
        q
    });
    let done = p.event(Event::Tick, &ctx(1000));
    assert!(
        matches!(done, Reply::Animate),
        "the first tick's reply: {done:?}"
    );
}

/// The Music app's own program (R763) playing song `n` with its library
/// read, as the shell opens it.
fn music_program(cx: &Ctx, n: u8) -> Box<MusicApp> {
    let mut p = Box::new(MusicApp::new(System::DEFAULT));
    p.lib.m.art = [Thumb::Failed; super::ART.len()];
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
    assert_eq!(p.tab(), Some(Tab::Now));
    let f = draw_in(&mut p, &cx);
    assert!(texts(&f).contains(&b"UP NEXT".to_vec()));
    // the menu's key, as in every app; its sheet with the actions,
    // Settings and About
    open_menu(&mut p);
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
    let mut p = Box::new(MusicApp::new(System::DEFAULT));
    give_art(&mut p.lib, &cx);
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
    let pick = |p: &mut MusicApp, row: u8| {
        open_menu(p);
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
    let rows = p.lib.m.mrows;
    tap(&mut p, rows[2].x + 10, rows[2].y + 10);
    let a = p.card_ask().unwrap();
    assert_eq!(
        (a.what, a.arg.get()),
        (&b"CARDPLAY"[..], &b"shuffle on"[..])
    );
    p.net_answer(true, b"P 0 3 10\n", &cx);
    tap(&mut p, rows[0].x + 10, rows[0].y + 10);
    key(&mut p, Key::SoftLeft);
    assert!(p.lib.m.mpage.is_none(), "Back to the app");
    // the deck (its art given) shows the time under the needle
    let full = ctx_full(0, Some(pics()), None);
    give_art(&mut p.lib, &full);
    let t = texts(&draw_in(&mut p, &full));
    // song 0 is 60 s, 3 s played
    assert!(t.contains(&b"-0:57".to_vec()), "the time left: {t:?}");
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
    let mut q = Box::new(MusicApp::new(System::DEFAULT));
    q.lib.m.art = [Thumb::Failed; super::ART.len()];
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
    assert_eq!(q.lib.m.volume, Some(64));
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
        .map(|n| Spot::Music(Target::Song(n)))
        .find(|&h| p.spot(h).is_some())
        .expect("a song row");
    let r = p.spot(h).unwrap();
    let Spot::Music(Target::Song(s)) = h else {
        unreachable!()
    };
    let hold = |p: &mut MusicApp, r: rp_draw::Rect| {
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
    open_menu(&mut p);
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
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 10 100\n", &cx);
    draw_in(&mut p, &cx);
    let r = p
        .spot(Spot::Music(Target::Player(2)))
        .expect("the Next orb");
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
    let r = p.spot(Spot::Music(Target::Player(0))).unwrap();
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
    let r = p.spot(Spot::Music(Target::Player(2))).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    assert_eq!(p.card_ask().unwrap().arg.get(), b"next");
}

/// R763: a song the player refuses shows why on Now Playing (Windows Media
/// Player's Error details), until a song plays.
#[test]
fn a_refused_song_shows_why() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.lib.asking = Some(Ask::Player(Want::Song(3)));
    p.net_answer(false, b"not a song file", &cx);
    let t = texts(&draw(&mut p));
    assert!(
        t.iter()
            .any(|l| l.starts_with(b"Couldn't play: not a song file")),
        "{t:?}"
    );
    p.lib.asking = Some(Ask::Player(Want::State));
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
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(6, 6);
    tap(&mut p, r.x + 20, r.y + 20);
    draw(&mut p);
    let rows = p.lib.m.mrows;
    // a tap on the row steps it: Off to 15 min
    tap(&mut p, rows[4].x + 10, rows[4].y + 10);
    let a = p.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"sleep 15");
    p.net_answer(true, b"P 0 3 10\nZ 15\n", &cx);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"15 min".to_vec()), "{t:?}");
    // run out: Off again
    p.lib.asking = Some(Ask::Player(Want::State));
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
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 1 30 491\n", &cx);
    draw_in(&mut p, &cx);
    // the restart: nothing playing
    let mut q = Box::new(MusicApp::new(System::DEFAULT));
    q.lib.m.art = [Thumb::Failed; super::ART.len()];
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
    let r = q.spot(Spot::Music(Target::Player(1))).expect("Play");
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
    p.lib.m.lib.take(
        b"0|One|A|X|1|60|(17)\n1|Two|B|X|2|61|Rock\n2|Three|A|Y|1|62|Synthpop\n3|Four|C|Y|2|63|\n",
    );
    p.view().app_tab(Tab::Genres);
    let t = texts(&draw(&mut p));
    for g in ["Rock", "Synthpop", "Unknown genre"] {
        assert!(t.contains(&g.as_bytes().to_vec()), "{g}: {t:?}");
    }
    assert_eq!(p.lib.m.lib.ng, 3, "(17) is Rock");
    let rock = (0..3)
        .find(|&g| p.lib.m.lib.genres[g].name.get() == b"Rock")
        .unwrap() as u8;
    assert_eq!(
        p.lib.m.lib.genres[usize::from(rock)].other,
        2,
        "two artists"
    );
    let r = p.spot(Spot::Music(Target::Genre(rock))).unwrap();
    tap(&mut p, r.x + 30, r.y + r.h / 2);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"2 artists, 2 songs".to_vec()), "{t:?}");
    let r = p.spot(Spot::Music(Target::PlayAll)).unwrap();
    tap(&mut p, r.x + 10, r.y + 10);
    // the queue is the genre's two songs
    let mut asked = None;
    for _ in 0..4 {
        let Some(a) = p.card_ask() else { break };
        if a.what == b"CARDQUEUE" {
            asked = Some(p.lib.m.qn);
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
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(6, 2);
    tap(&mut p, r.x + 20, r.y + 20);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Not rated".to_vec()), "{t:?}");
    for _ in 0..4 {
        let (row, _) = p.lib.m.rating_row.unwrap();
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
    p.lib.m.lib.take(b"0|Enjoy the Silence|Depeche|Violator|1|60|Synthpop\n1|Blue Monday|New Order|Power|2|61|Dance\n2|Halo|Depeche|Violator|3|62|Synthpop\n");
    p.view().app_tab(Tab::Songs);
    draw(&mut p);
    assert!(p.keyboard().is_none());
    let r = p.spot(Spot::Music(Target::Search)).expect("the field");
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
    let r = p.spot(Spot::Music(Target::Song(2))).unwrap();
    tap(&mut p, r.x + 30, r.y + r.h / 2);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDQUEUE");
    assert_eq!(p.lib.m.qn, 2, "the two matches");
    // typed again: nothing matches
    let r = p.spot(Spot::Music(Target::Search)).unwrap();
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
    p.lib
        .m
        .lib
        .take(b"0|One|A|X|1|60|\n1|Two|B|X|2|61|\n2|Three|A|Y|1|62|\n");
    p.view().app_tab(Tab::Songs);
    // the helper's generic answer stood for the list: asked afresh
    p.lib.m.pls_got = Got::No;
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
    let r = p.spot(Spot::Music(Target::Playlist(1))).unwrap();
    tap(&mut p, r.x + 30, r.y + r.h / 2);
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLS"[..], &b"1"[..]));
    p.net_answer(true, b"2\n0\n9\n", &cx);
    let t = texts(&draw(&mut p));
    assert!(
        t.contains(&b"2 songs".to_vec()),
        "a song past the library left out: {t:?}"
    );
    let r = p.spot(Spot::Music(Target::PlayAll)).unwrap();
    tap(&mut p, r.x + 10, r.y + 10);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDQUEUE");
    assert_eq!(p.lib.m.qn, 2);
    assert_eq!(p.lib.m.qsend[0][0], 2);
    // the queue as the player has it, then kept by name
    p.net_answer(true, b"P 2 3 10\nQ 0 2 0\n", &cx);
    p.lib.m.queue[..2].copy_from_slice(&[2, 0]);
    p.lib.m.qlen = 2;
    p.lib.m.detail = None;
    open_menu(&mut p);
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
    let r = p.spot(Spot::Music(Target::Playlist(0))).or_else(|| {
        draw(&mut p);
        p.spot(Spot::Music(Target::Playlist(0)))
    });
    p.lib.m.detail = Some(music_app::Detail::Playlist(0));
    p.lib.m.pls_for = Some(0);
    let _ = r;
    open_menu(&mut p);
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"Delete this playlist".to_vec()), "{t:?}");
    let r = rp_app::menu::Menu::row(5, 4);
    tap(&mut p, r.x + 20, r.y + 20);
    assert_eq!(p.lib.m.detail, None);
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
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 1 3 10 00000000 0 0 70\nQ 0 01020304\n", &cx);
    p.view().app_tab(Tab::Now);
    draw_in(&mut p, &cx);
    let r = p
        .spot(Spot::Music(Target::Queue(3)))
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
        .map(|n| Spot::Music(Target::Song(n)))
        .find(|&h| p.spot(h).is_some())
        .expect("a song row");
    let r = p.spot(h).unwrap();
    let Spot::Music(Target::Song(s)) = h else {
        unreachable!()
    };
    let held = |p: &mut MusicApp| {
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
    p.lib.asking = None;
    held(&mut p);
    key(&mut p, Key::SoftRight);
    let mut a = p.card_ask().unwrap();
    while a.what != b"CARDDEL" {
        p.net_answer(true, b"P 0 3 10\n", &cx);
        a = p.card_ask().unwrap();
    }
    assert_eq!(a.arg.get(), format!("{s}").as_bytes());
    p.net_answer(true, b"", &cx);
    assert_eq!(p.lib.m.lib.got, Got::No, "the library read again");
    // refused (the song playing): the player's words shown
    p.lib.m.lib.got = Got::Yes;
    p.lib.files[0].got = Got::Yes;
    held(&mut p);
    key(&mut p, Key::SoftRight);
    let mut a = p.card_ask().unwrap();
    while a.what != b"CARDDEL" {
        p.net_answer(true, b"P 0 3 10\n", &cx);
        a = p.card_ask().unwrap();
    }
    p.net_answer(false, b"it is playing: stop it first", &cx);
    assert_eq!(
        p.lib.m.failed.map(|f| f.get().to_vec()),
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
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(6, 6);
    tap(&mut p, r.x + 20, r.y + 20);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Calendar button".to_vec()), "{t:?}");
    // by the D-pad: the list follows the focus down to each, and Enter
    // steps it; the last row brought on screen
    for (k, steps) in [(5usize, 1), (6, 2), (7, 4)] {
        for _ in 0..20 {
            if p.lib.m.mfocus == Some(k) {
                break;
            }
            key(&mut p, Key::Down);
        }
        assert_eq!(p.lib.m.mfocus, Some(k));
        draw_in(&mut p, &cx);
        let r = p.lib.m.mrows[k];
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
    let (x, y) = (200, 200);
    p.event(Event::PenDown { x, y }, &cx);
    for k in 1..=20u16 {
        p.event(Event::PenMove { x, y: y + k * 20 }, &cx);
    }
    p.event(Event::PenUp { x, y: 600 }, &cx);
    for t in 0..80 {
        p.event(Event::Tick, &ctx(5000 + t * 20));
    }
    draw_in(&mut p, &cx);
    let r = p.lib.m.mrows[0];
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
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(6, 6);
    tap(&mut p, r.x + 20, r.y + 20);
    draw(&mut p);
    for _ in 0..20 {
        if p.lib.m.mfocus == Some(8) {
            break;
        }
        key(&mut p, Key::Down);
    }
    assert_eq!(p.lib.m.mfocus, Some(8));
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
    open_menu(&mut p);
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
    assert!(p.lib.m.playing.is_none(), "a station is no card song");
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Connecting".to_vec()), "{t:?}");
    p.lib.asking = Some(Ask::Player(Want::State));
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
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"S 0 0\nR f 5 404\nQ 0 \n", &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"The station refused".to_vec()), "{t:?}");
    assert!(t.contains(&b"HTTP 404".to_vec()), "{t:?}");
    // kept: a second program reads the history from the store
    p.event(Event::Tick, &cx);
    let mut q = music_program(&cx, 0);
    q.view().read_stations(&cx);
    assert_eq!(q.lib.m.stations[0].get(), url);
    // a card song clears the station
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 1 3 10\nQ 0 01\n", &cx);
    assert!(p.lib.m.station.is_none());
}

/// os-0038 (the owner: the Music app "very slow and unresponsive"): every
/// tick while a song played asked the OS for the player's state again, at
/// the frame rate while anything moved, 5,821 round trips in a 38-minute
/// run. Once a second now, as Windows Mobile's player moves its progress.
#[test]
fn a_playing_song_s_state_is_asked_once_a_second_not_every_tick() {
    let mut p = music_app(&ctx(0));
    let mut states = 0;
    let answer = |p: &mut MusicApp, ms: u32, states: &mut u32| {
        while let Some(a) = p.card_ask() {
            if a.what == "CARDPLAY".as_bytes() && a.arg.get() == b"state" {
                *states += 1;
                p.net_answer(true, b"P 0 15 250\n", &ctx(ms));
            } else {
                p.net_answer(false, b"", &ctx(ms));
            }
        }
    };
    answer(&mut p, 0, &mut states);
    assert!(p.lib.m.playing.is_some(), "a song playing");
    states = 0;
    // three seconds of ticks at 60 frames a second
    for k in 1..=187u32 {
        let ms = k * 16;
        p.event(Event::Tick, &ctx(ms));
        answer(&mut p, ms, &mut states);
    }
    assert!((2..=4).contains(&states), "{states} state asks in 3 s");
}

/// R805 (the owner, kit os-0038: "in "Now playing" the buttons are halfway
/// off the screen"; his rule: everything fits its page): the page is whole
/// on the screen, at rest, with nothing to scroll to, whatever plays.
#[test]
fn now_playing_is_whole_on_its_page() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_app(&cx);
    give_art(&mut p.lib, &cx);
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 2 3 10 00000000 1 2 70\nQ 0 02000305070901\n", &cx);
    for failed in [false, true] {
        p.lib.m.failed = failed.then(|| rp_app::Text::of(b"not a song this player knows"));
        let f = draw_in(&mut p, &cx);
        assert!(!f.overflowed());
        let view = super::shared::NOW_VIEW;
        assert!(p.s.tall <= view.h, "{} of {}", p.s.tall, view.h);
        for r in p.s.spots.rects() {
            let s = p.s.screen(r).expect("on the screen");
            assert!(
                s.h == r.h && s.y >= view.y && s.bottom() <= view.bottom(),
                "{r:?}"
            );
        }
        for (t, b) in f.cmds().filter_map(|c| match c {
            Cmd::Text { text, .. } => Some((f.text_of(*text).to_vec(), c.bounds(&f))),
            _ => None,
        }) {
            assert!(b.right() <= 480 && b.bottom() <= 640, "{t:?} {b:?}");
        }
    }
    // the two next whole, and the way to the rest
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.iter().any(|s| s.starts_with(b"6 SONGS, ")), "{t:?}");
    for k in [0u8, 3] {
        assert!(p.spot(Spot::Music(Target::Queue(k))).is_some(), "{k}");
    }
    assert!(p.spot(Spot::Music(Target::Queue(5))).is_none());
    tap_on(&mut p, Spot::Music(Target::UpNext));
    assert_eq!(p.lib.m.detail, Some(super::music_app::Detail::Queue));
    draw_in(&mut p, &cx);
    assert!(
        p.spot(Spot::Music(Target::Queue(5))).is_some(),
        "all of them"
    );
    tap_on(&mut p, Spot::Music(Target::Queue(5)));
    assert_eq!(p.card_ask().unwrap().arg.get(), b"5");
    key(&mut p, Key::SoftLeft);
    assert_eq!((p.tab(), p.lib.m.detail), (Some(Tab::Now), None));
}

/// The owner's rule (everything fits its page): wherever Songs comes to
/// rest, the last song shown has its artist with it (the cut fell between
/// the two, R805's previews).
#[test]
fn a_song_is_never_shown_without_its_artist() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    tap_on(&mut p, Spot::Music(Target::Tab(1)));
    for step in 0..60 {
        let f = draw(&mut p);
        let (win, _) = f.moving().expect("the list's window");
        let words: Vec<(u16, u16, u16, Vec<u8>)> = f
            .cmds()
            .filter_map(|c| match c {
                Cmd::Text {
                    x, baseline, text, ..
                } => Some((
                    *x,
                    *baseline,
                    c.bounds(&f).bottom(),
                    f.text_of(*text).to_vec(),
                )),
                _ => None,
            })
            .collect();
        for (x, b, _, t) in words
            .iter()
            .filter(|w| w.3.windows(5).any(|s| s == b"song "))
        {
            if *b > win.y + 20 && *b < win.bottom() {
                let artist = words
                    .iter()
                    .find(|w| w.0 == *x && w.1 > *b && w.1 <= b + 24)
                    .expect("drawn");
                assert!(
                    artist.1 <= win.bottom(),
                    "step {step}: {:?} cut from its artist at {}",
                    core::str::from_utf8(t),
                    win.bottom()
                );
            }
        }
        p.s.list.show(
            i32::from(p.s.list.offset() as u16) + i32::from(VIEW.h) + 7,
            0,
            i32::from(VIEW.h),
        );
    }
}
