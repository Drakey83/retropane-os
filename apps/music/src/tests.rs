//! The Music app driven as the D-pad, the stylus and a finger drive it
//! (the rule of 2026-12-03: every screen by both), its card and player
//! questions asked and answered as the OS answers them (R787c step 6:
//! moved with the app from the ring's tests).

extern crate std;

use super::*;
use rp_app::Program;
use rp_app::{Fonts, Look, Now, PanelArt, Pics, Shapes};
use rp_draw::{Font, Image};
use std::boxed::Box;
use std::format;
use std::string::{String, ToString};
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

/// The small font, its own as on the device (a list's rows are told by it).
static LABEL: Font = Font {
    line: 16,
    ascent: 12,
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
            // just under the cue: a small slow drag (from above the seek
            // bar, which a stroke on it moves)
            p.ev(Event::PenDown { x: 240, y: 340 }, &ctx(0));
            p.ev(Event::PenMove { x: 240, y: 260 }, &ctx(300));
            p.ev(Event::PenUp { x: 240, y: 260 }, &ctx(600));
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

/// R1102 (the card, 2026-12-24): an album whose name is longer than the
/// list keeps is one album, not one a song; two that differ only past what
/// is kept are two; artists the same.
#[test]
fn a_long_named_album_is_one_album() {
    let long = "The Magic of Christmas: Songs From Call Me Claus";
    let band = "The Philharmonic Orchestra of the Northern Isles";
    let mut b = std::string::String::new();
    for k in 0..14 {
        b += &format!("{k}|Song {k}|{band}|{long}|{}|60\n", k + 1);
    }
    for (k, disc) in [(14, 1), (15, 2), (16, 1)] {
        b += &format!("{k}|Song {k}|{band}|{long} (Live) Disc {disc}|{k}|60\n");
    }
    let mut lib = Box::new(core::mem::MaybeUninit::uninit());
    let lib = crate::music_app::Library::make(&mut lib);
    lib.take(b.as_bytes());
    assert_eq!((lib.n, lib.na, lib.nr), (17, 3, 1));
    let songs: Vec<u8> = lib.albums[..3].iter().map(|g| g.songs).collect();
    assert_eq!(songs, [14, 2, 1]);
    let mut out = [0; crate::FILES];
    assert_eq!(lib.album_songs(0, &mut out), 14);
    // one artist's albums, not "various artists"
    assert!(lib.albums[..3].iter().all(|g| g.other == 0));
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

/// Tab `t`'s key.
fn key_of(t: Tab) -> Spot {
    let k = music_app::TABS.iter().position(|&x| x == t).unwrap();
    Spot::Music(Target::Tab(k as u8))
}

/// The Music app playing song 0, its library read.
fn music_app(cx: &Ctx) -> Box<MusicApp> {
    let mut p = music_program(cx, 0);
    draw(&mut p);
    p
}

/// R1025 (2026-12-24): the search's line is its own, never the
/// station's address, and takes spaces.
#[test]
fn the_search_line_is_its_own_never_the_stations_address() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    p.lib.m.url = rp_app::Text::of(b"http://radio.example/stream");
    p.view().act(Spot::Music(Target::Url));
    assert!(p.lib.m.typing_url && !p.lib.m.address);
    for &c in b"smooth jazz" {
        p.event(Event::Char(char::from(c)), &cx);
    }
    assert_eq!(p.lib.m.find.get(), b"smooth jazz");
    assert_eq!(
        p.lib.m.url.get(),
        b"http://radio.example/stream",
        "the address kept"
    );
}

#[test]
fn a_touch_or_an_arrow_while_an_address_is_typed_puts_the_keyboard_away_and_acts() {
    let cx = ctx(0);
    let typing = || {
        let mut p = music_app(&cx);
        p.view().show_music_open_url(&[b"http://a.b/c"]);
        (p.lib.m.typing_url, p.lib.m.address) = (true, true);
        p.event(Event::Char('h'), &cx);
        draw(&mut p);
        p
    };
    let mut p = typing();
    tap(&mut p, rp_app::menu::MORE.x + 20, rp_app::menu::MORE.y + 20);
    assert!(p.lib.m.menu.is_open() && !p.lib.m.typing_url);
    assert_eq!(p.lib.m.url.get(), b"h", "the address stays");
    let mut p = typing();
    key(&mut p, Key::Up);
    assert!(!p.lib.m.typing_url);
    key(&mut p, Key::Up);
    key(&mut p, Key::Up);
    key(&mut p, Key::Enter);
    assert!(p.lib.m.menu.is_open(), "the D-pad to the three dots");
}

#[test]
fn the_app_s_tabs_by_softkey_swipe_foot_and_d_pad() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    // R867: Back left, play or pause right (a song plays); the menu is
    // the ⋯
    assert_eq!(p.softkeys(), ("Back", "Pause"));
    tap_on(&mut p, key_of(Tab::Songs));
    assert_eq!(p.tab(), Some(Tab::Songs));
    // the menu's softkey everywhere, the tabs along the top
    assert_eq!(p.softkeys(), ("Back", "Pause"));
    swipe(&mut p, 400, 100);
    assert_eq!(p.tab(), Some(Tab::Artists));
    // (Artists' row is turned by one there, as Albums' is: R1139)
    swipe(&mut p, 100, 400);
    assert_eq!(p.tab(), Some(Tab::Artists));
    for t in [Tab::Artists, Tab::Genres, Tab::Lists, Tab::Albums] {
        let r = p.spot(key_of(t)).expect("the tab");
        // at the very foot, under the dock, over the softkeys
        // (2026-12-18)
        assert!(
            r.y >= p.view().dock_rect().bottom() && r.bottom() <= 600,
            "under the dock: {r:?}"
        );
        tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
        assert_eq!(p.tab(), Some(t));
    }
    // the dock: what plays, a tap on it Now Playing
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"A song 0".to_vec()), "{t:?}");
    let r = p.spot(key_of(Tab::Now)).expect("the dock");
    tap(&mut p, r.x + 150, r.y + 30);
    assert_eq!(p.tab(), Some(Tab::Now));
    tap_on(&mut p, key_of(Tab::Artists));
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
    assert_eq!(p.tab(), Some(Tab::Albums));
}

/// R813: the dock's Play and Next on every library page and an opened
/// album, where the pen and the D-pad find them, the list never under it.
#[test]
fn the_dock_plays_from_every_list() {
    let cx = ctx(0);
    for t in &music_app::TABS[1..] {
        for open in [false, true] {
            let mut p = music_app(&cx);
            while p.card_ask().is_some() {
                p.net_answer(false, b"", &cx);
            }
            p.lib.m.lib.got = Got::Yes;
            p.view().app_tab(*t);
            if open {
                p.lib.m.detail = Some(music_app::Detail::Album(0));
            }
            draw(&mut p);
            let d = p.view().dock_rect();
            assert!(p.s.view.bottom() <= d.y, "{t:?}");
            let h = Spot::Music(Target::Player(2));
            let r = p.spot(h).expect("next");
            assert!(d.contains_point(r.x, r.y) && r.bottom() <= d.bottom());
            tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
            assert_eq!(p.lib.m.want, Some(Want::Next), "{t:?}");
            p.lib.m.want = None;
            // the D-pad: down past the list's end, then along the dock
            for _ in 0..200 {
                if p.s.fsel == Some(Spot::Music(Target::Player(1))) {
                    break;
                }
                key(&mut p, Key::Down);
                draw(&mut p);
            }
            assert_eq!(p.s.fsel, Some(Spot::Music(Target::Player(1))), "{t:?}");
            key(&mut p, Key::Right);
            assert_eq!(p.s.fsel, Some(h));
            key(&mut p, Key::Enter);
            assert_eq!(p.lib.m.want, Some(Want::Next), "{t:?}");
            // and up, into the list's end
            key(&mut p, Key::Up);
            assert_ne!(p.s.fsel, Some(h));
        }
    }
}

#[test]
fn a_song_tapped_in_songs_sends_the_list_as_the_queue() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    tap_on(&mut p, key_of(Tab::Songs));
    draw(&mut p);
    // the songs by title, as they are listed
    let mut all = [0u8; super::FILES];
    assert_eq!(p.view().songs_order(&mut all), 40);
    let mut each = all[..40].to_vec();
    each.sort_unstable();
    assert_eq!(each, (0..40).collect::<Vec<u8>>(), "every song once");
    assert_eq!(all[..40], p.lib.m.lib.by_title[..40]);
    let s = all[1];
    tap_on(&mut p, Spot::Music(Target::Song(s)));
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDQUEUE");
    assert_eq!(a.arg.get(), format!("{s} 80").as_bytes());
    let mut body = vec![0u8; 100];
    let n = p.net_body(0, &mut body, &cx);
    assert_eq!(n, 80);
    let order: Vec<u8> = body[..n].chunks(2).map(|c| c[0]).collect();
    assert_eq!(order, all[..40].to_vec());
    // each song's artist beside it, for the shuffle's spread
    assert!(
        body[..n]
            .chunks(2)
            .all(|c| c[1] == p.lib.m.lib.songs[usize::from(c[0])].artist)
    );
}

/// Ten songs for Songs' own tests: letters A (two), B, M (three), S, W, X
/// and `#`; two came long before the rest; each with its plays' key.
const TEN: &[u8] = b"0|Amber|Zed|One|1|60||23000|100
1|Apple|Yan|Two|1|61||23000|101
2|Bell|Zed|One|2|62||23000|102
3|Moss|Yan|Two|2|63||23000|103
4|Mist|Ann|Six|1|64||23000|104
5|The Moor|Ann|Six|2|65||23002|105
6|Sand|Bob|Ten|1|66||23002|106
7|Wind|Bob|Ten|2|67||23002|107
8|Xylo|Bob|Ten|3|68||20000|108
9|99 Nights|Bob|Ten|4|69||20000|109
";

fn ten(cx: &Ctx) -> Box<MusicApp> {
    let mut p = music_program(cx, 0);
    p.lib.m.lib.take(TEN);
    p.view().app_tab(Tab::Songs);
    draw_in(&mut p, cx);
    p
}

fn marks_of(p: &MusicApp) -> Vec<(String, u8, u8)> {
    let word = |m: &crate::songs::Mark| String::from_utf8(m.word().to_vec()).unwrap();
    let marks = p.lib.m.sl.marks().iter();
    marks.map(|m| (word(m), m.first, m.songs)).collect()
}

/// R1103: left and right a letter at a time, its first song in focus, so
/// the letters past where the list ends are reached too; the letters grow
/// as they move and go away by themselves.
#[test]
fn the_d_pad_steps_songs_a_letter_at_a_time() {
    let cx = ctx(0);
    let mut p = ten(&cx);
    let words: String = marks_of(&p).into_iter().map(|m| m.0).collect();
    assert_eq!(words, "ABMSWX#", "only letters with songs, # last");
    let mut at = Vec::new();
    for _ in 0..6 {
        assert_eq!(p.event(Event::Key(Key::Right), &ctx(100)), Reply::Animate);
        draw(&mut p);
        at.push(p.s.fsel.and_then(crate::music_app::Host::music));
    }
    let song = |n| Some(Target::Song(n));
    assert_eq!(at, [2, 4, 6, 7, 8, 9].map(song));
    assert_eq!(p.lib.m.sl.held, Some(6), "the letter grown");
    p.event(Event::Tick, &ctx(500));
    assert_eq!(p.lib.m.sl.held, Some(6));
    p.event(Event::Tick, &ctx(1001));
    assert_eq!(p.lib.m.sl.held, None, "gone by itself");
    key(&mut p, Key::Left);
    assert_eq!(p.s.fsel.and_then(crate::music_app::Host::music), song(8));
    // from inside a letter, first back to its own beginning
    p.s.fsel = Some(Spot::Music(Target::Song(5)));
    key(&mut p, Key::Left);
    assert_eq!(p.s.fsel.and_then(crate::music_app::Host::music), song(4));
}

/// R1103: a finger down the letters: the list follows, the five round it
/// drawn grown with the songs under the middle one, none left up after.
#[test]
fn a_finger_on_the_letters_moves_the_list_and_grows_them() {
    let cx = ctx(0);
    let mut p = ten(&cx);
    let view = p.s.view;
    let (x, top) = (450, view.y + 8);
    p.event(Event::PenDown { x, y: top }, &cx);
    assert_eq!((p.lib.m.sl.held, p.s.list.offset()), (Some(0), 0));
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"2 songs".to_vec()), "A's: {t:?}");
    // on down, past the strip's side and its foot: still the letters'
    let mut seen = vec![0];
    for y in (top..620).step_by(6) {
        p.event(Event::PenMove { x: 300, y }, &cx);
        draw(&mut p);
        seen.push(p.lib.m.sl.held.unwrap());
    }
    seen.dedup();
    assert_eq!(seen, [0, 1, 2, 3, 4, 5, 6], "every letter, none skipped");
    assert!(p.s.list.offset() > 0, "the list went along");
    p.event(Event::PenUp { x: 300, y: 610 }, &cx);
    assert_eq!(p.lib.m.sl.held, None);
    assert!(
        p.card_ask().is_none_or(|a| a.what != b"CARDQUEUE"),
        "no song played"
    );
}

/// The strip painted as one picture is the same letters drawn as words, dot
/// for dot, by the renderer: they were read a byte a dot from fonts that
/// keep two in one, and stood twice at half width with every test passing.
#[test]
fn the_strip_s_letters_are_the_font_s() {
    use rp_draw::Renderer;
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;
    // no two dots of a letter alike beside each other, an odd width: a dot
    // out of its place shows
    static UNEVEN: [rp_draw::Glyph; 95] = [rp_draw::Glyph {
        w: 7,
        h: 3,
        left: 1,
        top: 9,
        advance: 9,
        cover: &[
            0x1F, 0x28, 0xC4, 0x9E, 0x63, 0xB5, 0x7D, 0x2F, 0x81, 0xA6, 0xE0,
        ],
        sub: rp_draw::HALF,
    }; 95];
    static LETTERS: Font = Font {
        glyphs: &UNEVEN,
        ..FONT
    };
    static ALL: Fonts = Fonts {
        ui: &LETTERS,
        label: &LETTERS,
        ..FONTS
    };
    let store = pics();
    let mut cx = ctx_full(0, Some(store), None);
    cx.fonts = &ALL;
    let mut p = ten(&cx);
    let shown = |p: &mut MusicApp| {
        let mut f = Box::new(Frame::new());
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 480, 640),
            color: 0xFF00_0000,
        });
        p.view().songs_over(&mut f, &cx);
        f.damage(Rect::new(0, 0, 480, 640));
        let (mut px, mut plane) = (vec![0u32; 480 * 640], vec![0u8; 480 * 640 * 4]);
        let layer = Layer::new(&mut px, 480, 640, 480).unwrap();
        let mut cpu = CpuRenderer::new(layer, &mut plane, 480 * 4, PlaneFormat::Argb8888);
        cpu.set_pics(store);
        let _ = cpu.draw(&f);
        let words = f.cmds().filter(|c| matches!(c, Cmd::Text { .. })).count();
        (px, words)
    };
    assert!(p.lib.m.sl.letters.is_some() && p.lib.m.sl.marks().len() > 1);
    let (picture, words) = shown(&mut p);
    assert_eq!(words, 0, "one picture");
    p.lib.m.sl.letters = None;
    let (drawn, words) = shown(&mut p);
    assert!(words > 1);
    let lit = drawn.iter().filter(|&&p| p == TEXT).count();
    assert!(lit > 0, "the renderer drew them");
    let off = picture.iter().zip(&drawn).filter(|(a, b)| a != b).count();
    assert_eq!(off, 0, "dots unlike the words'");
}

/// R1103: the sorts' list picks how Songs is sorted, by the pen and by the
/// D-pad; the filters work together over any sort; all of it kept.
#[test]
fn songs_sorts_and_filters_work_together_and_are_kept() {
    use rp_pim::store::Store;
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    // songs 0, 3 and 6 played before
    let mut heard = [0u8; super::FILES * 4];
    for (k, key) in [106u32, 103, 100].into_iter().enumerate() {
        heard[k * 4..k * 4 + 4].copy_from_slice(&key.to_le_bytes());
    }
    assert!(rp_app::menu::save_to(&mut s, b"Music played", &heard));
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(pim));
    let mut p = ten(&cx);
    let shown = |p: &MusicApp| p.lib.m.sl.shown().to_vec();
    assert_eq!(shown(&p), [0, 1, 2, 4, 5, 3, 6, 7, 8, 9]);
    for (song, stars) in [(1, 5), (4, 4), (7, 2)] {
        p.view().rate(song, stars, &cx);
    }
    // the key, then "By artist" in its list
    let tap_it = |p: &mut MusicApp, t: Target| {
        let r = p.spot(Spot::Music(t)).expect("its key");
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        p.event(Event::PenDown { x, y }, &cx);
        p.event(Event::PenUp { x, y }, &cx);
        texts(&draw_in(p, &cx))
    };
    let t = tap_it(&mut p, Target::SongSort);
    assert!(t.contains(&b"Newest".to_vec()), "{t:?}");
    let (x, y) = (60, p.s.view.y + 48 + 20);
    p.event(Event::PenDown { x, y }, &cx);
    p.event(Event::PenUp { x, y }, &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"By artist".to_vec()) && !t.contains(&b"Newest".to_vec()));
    // Ann, Bob, Yan, Zed, each album by track
    assert_eq!(shown(&p), [4, 5, 6, 7, 8, 9, 1, 3, 0, 2]);
    let words: String = marks_of(&p).into_iter().map(|m| m.0).collect();
    assert_eq!(words, "ABYZ", "the letters follow the sort");
    // by stars, by the D-pad
    tap_it(&mut p, Target::SongSort);
    p.event(Event::Key(Key::Down), &cx);
    p.event(Event::Key(Key::Enter), &cx);
    draw_in(&mut p, &cx);
    assert_eq!(shown(&p), [1, 4, 7, 0, 2, 5, 3, 6, 8, 9]);
    let m = |w: &str, a, b| (w.to_string(), a, b);
    assert_eq!(
        marks_of(&p),
        [m("5", 0, 1), m("4", 1, 1), m("2", 2, 1), m("-", 3, 7)]
    );
    // newest, and what is New: all but the two that came long before
    tap_it(&mut p, Target::SongSort);
    p.event(Event::Key(Key::Down), &cx);
    p.event(Event::Key(Key::Enter), &cx);
    draw_in(&mut p, &cx);
    assert_eq!(shown(&p)[..3], [5, 6, 7]);
    let t = tap_it(&mut p, Target::SongOnly(2));
    assert_eq!(shown(&p).len(), 8);
    assert!(t.contains(&b"8 of 10 songs".to_vec()), "{t:?}");
    // and not played, and of those the ones with four stars
    tap_it(&mut p, Target::SongOnly(4));
    assert_eq!(shown(&p), [5, 7, 1, 2, 4]);
    tap_it(&mut p, Target::SongOnly(1));
    assert_eq!(shown(&p), [1, 4]);
    // a song tapped plays on into what is shown
    p.view().queue_from(1);
    assert_eq!(p.lib.m.qn, 2);
    // opened again: as it was left
    let q = ten(&cx);
    assert_eq!((q.lib.m.sl.sort, q.lib.m.sl.only), (3, 7));
    assert_eq!(shown(&q), [1, 4]);
}

/// R1103: the D-pad reaches the keys over the list, and nothing on the
/// page passes the frame's commands with the letters grown.
#[test]
fn songs_keys_by_the_d_pad_and_its_commands_fit() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.lib.m.lib.take(&library(120));
    p.view().app_tab(Tab::Songs);
    draw(&mut p);
    p.s.fsel = p.s.spots.at(200, 20);
    assert!(p.s.fsel.is_some());
    key(&mut p, Key::Up);
    assert_eq!(p.s.fsel, Some(Spot::Music(Target::SongSort)));
    key(&mut p, Key::Right);
    assert_eq!(p.s.fsel, Some(Spot::Music(Target::SongOnly(1))));
    key(&mut p, Key::Enter);
    assert_eq!(p.lib.m.sl.only, 1);
    let t = texts(&draw(&mut p));
    assert!(t.iter().any(|t| t.starts_with(b"No songs here")), "{t:?}");
    key(&mut p, Key::Enter);
    key(&mut p, Key::Up);
    assert_eq!(p.s.fsel, Some(Spot::Menu));
    key(&mut p, Key::Down);
    assert_eq!(p.s.fsel, Some(Spot::Music(Target::SongSort)));
    p.event(
        Event::PenDown {
            x: 450,
            y: p.s.view.y + 150,
        },
        &cx,
    );
    let mut most = 0;
    for off in (0..3000).step_by(37) {
        p.s.list.show(off, 300, 300);
        most = most.max(draw(&mut p).cmds().count());
    }
    assert!(most < 230, "{most} of a frame's 256 commands");
}

/// R1104: the playing screen's stars: a tap sets the song's, the same star
/// again takes them back; the D-pad reaches them too.
#[test]
fn a_star_tapped_on_the_playing_screen_rates_the_song() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_program(&cx, 1);
    give_art(&mut p.lib, &cx);
    draw_in(&mut p, &cx);
    let star = |k| Spot::Music(Target::Star(k));
    let tap_it = |p: &mut MusicApp, k| {
        let r = p.spot(star(k)).expect("the star");
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        p.event(Event::PenDown { x, y }, &cx);
        p.event(Event::PenUp { x, y }, &cx);
        draw_in(p, &cx);
    };
    tap_it(&mut p, 4);
    assert_eq!(p.view().rating(1), 4);
    tap_it(&mut p, 2);
    assert_eq!(p.view().rating(1), 2);
    tap_it(&mut p, 2);
    assert_eq!(p.view().rating(1), 0, "the same star again: not rated");
    p.s.fsel = Some(star(3));
    p.event(Event::Key(Key::Right), &cx);
    assert_eq!(p.s.fsel, Some(star(4)));
    p.event(Event::Key(Key::Enter), &cx);
    draw_in(&mut p, &cx);
    assert_eq!(p.view().rating(1), 4);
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
    let r = p.spot(key_of(Tab::Albums)).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    draw(&mut p);
    assert_eq!(p.lib.m.lib.na, 4);
    let al = p.lib.m.lib.album_order[0];
    tap_on(&mut p, Spot::Music(Target::Album(al)));
    assert_eq!(p.softkeys().0, "Back");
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
    for tab in 0..6u8 {
        let mut base = music_app(&cx);
        base.view().app_tab(music_app::TABS[usize::from(tab)]);
        draw(&mut base);
        let all: Vec<Spot> = base
            .s
            .spots
            .rects()
            .filter(|r| base.s.screen(*r).is_some_and(|s| s.h == r.h))
            .filter_map(|r| base.s.spots.at(r.x + r.w / 2, r.y + r.h / 2))
            .chain(
                base.s
                    .dots
                    .rects()
                    .filter_map(|r| base.s.dots.at(r.x + r.w / 2, r.y + r.h / 2)),
            )
            .collect();
        let mut seen = vec![];
        let mut todo = vec![(None::<Spot>, 0)];
        while let Some((from, off)) = todo.pop() {
            for k in [Key::Down, Key::Up, Key::Left, Key::Right] {
                let mut q = music_app(&cx);
                q.view().app_tab(music_app::TABS[usize::from(tab)]);
                draw(&mut q);
                // where the walk left the list
                let h = i32::from(q.s.view.h);
                q.s.list.show(off, h, h);
                q.s.fsel = from;
                draw(&mut q);
                key(&mut q, k);
                if q.tab() != base.tab() {
                    continue;
                }
                if let Some(h) = q.s.fsel
                    && !seen.contains(&h)
                {
                    seen.push(h);
                    todo.push((Some(h), q.s.list.offset()));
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
    let r = p.spot(key_of(Tab::Albums)).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    draw_in(&mut p, &cx);
    // the first album on the screen: its cover from its track 1
    let al = p.lib.m.lib.album_order[0];
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDART");
    let first = p.lib.m.lib.album_first(al);
    assert_eq!(p.lib.m.lib.songs[usize::from(first)].track, 1);
    assert_eq!(a.arg.get(), format!("128 {first}").as_bytes());
    // it has none: the made sleeve stays, and it is not asked again
    p.net_answer(false, b"", &cx);
    draw_in(&mut p, &cx);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDART");
    assert_ne!(a.arg.get(), format!("128 {first}").as_bytes());
    // (the next not kept finished yet)
    p.net_answer(true, &[7; 8], &cx);
    assert_eq!(p.card_ask().unwrap().what, b"CARDCOVER");
    // the next has one: read whole, drawn as its picture
    let al2 = p.lib.asking.map(|a| match a {
        Ask::Sleeve(_, al) => al,
        _ => panic!("{a:?}"),
    });
    feed_answer(&mut p.lib, &cx, COVER_JPEG);
    draw_in(&mut p, &cx);
    let pic = p.view().sleeve_pic_for(al2.unwrap()).expect("kept");
    assert_eq!((pic.w, pic.h), (kit::MUSIC_ALBUM / 2, kit::MUSIC_ALBUM));
    assert!(p.lib.m.flow.shows(pic), "a sleeve worked out from it");
}

/// R880 (kit 007fd9ba): a song's big cover is read once at the sleeve's
/// size and kept small for its album (`CARDKEEP`), its sleeve then read
/// again from the small one; an album is kept small once, and a small
/// cover never.
#[test]
fn a_big_cover_is_kept_small_for_its_album_and_read_from_that() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_app(&ctx(0));
    while p.card_ask().is_some() {
        p.net_answer(false, b"", &cx);
    }
    let r = p.spot(key_of(Tab::Albums)).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    draw_in(&mut p, &cx);
    // a camera-sized cover: 512 pixels of fine detail, well past 32 KB
    let noise = |x: usize, y: usize| {
        let h = ((x * 73_856_093) ^ (y * 19_349_663)) as u32;
        (h as u8, (h >> 8) as u8, (x + y) as u8)
    };
    let mut big = vec![0u8; 512 * 1024];
    let n = rp_pim::jpeg_out::encode_side(512, &noise, 98, &mut big[..]).unwrap();
    big.truncate(n);
    assert!(big.len() > 64 * 1024, "{}", big.len());
    let al = p.lib.m.lib.album_order[0];
    let first = p.lib.m.lib.album_first(al);
    let a = read_after_miss(&mut p, &cx);
    assert_eq!(
        (a.what, a.arg.get()),
        (&b"CARDCOVER"[..], format!("{first} 0").as_bytes())
    );
    feed_answer(&mut p.lib, &cx, &big);
    // its small copy written a slice a tick, no other picture read over the
    // pixels it is made of, then asked to be kept for the album, before any other cover
    let mut ticks = 0;
    while p.lib.writes() {
        assert_eq!(card(&mut p), None, "{ticks}");
        assert!(matches!(
            p.event(Event::Tick, &cx),
            Reply::Wait | Reply::Animate
        ));
        ticks += 1;
    }
    assert!((21..=63).contains(&ticks), "{ticks} ticks");
    let (what, arg) = card(&mut p).unwrap();
    assert_eq!(what, b"CARDKEEP");
    let words = std::string::String::from_utf8(arg).unwrap();
    let (len, song) = words.split_once(' ').unwrap();
    assert_eq!(song, format!("{first}"));
    let len: usize = len.parse().unwrap();
    let mut kept = Vec::new();
    let mut piece = [0u8; 777];
    loop {
        let k = p.net_body(kept.len(), &mut piece, &cx);
        if k == 0 {
            break;
        }
        kept.extend_from_slice(&piece[..k]);
    }
    assert_eq!(kept.len(), len);
    assert!(
        len < 20 * 1024 && len * 4 < big.len(),
        "{len} of {}",
        big.len()
    );
    // the kept copy is the sleeve's picture
    let mut d = rp_pim::jpeg::Decoder::sized(kit::MUSIC_SLEEVE, kit::MUSIC_SLEEVE);
    let mut acc = vec![0u32; d.words()];
    assert_eq!(
        d.feed(&kept, true, &mut acc),
        Ok(rp_pim::jpeg::Progress::Done)
    );
    assert_eq!(d.size(), (176, 176));
    assert!(p.lib.m.said.get().starts_with(b"a cover of "), "logged");
    p.net_answer(true, b"", &cx);
    assert_eq!(p.lib.small_len, 0, "the copy let go");
    // the sleeve read again, now from the small one; once read, it shows
    draw_in(&mut p, &cx);
    let a = read_after_miss(&mut p, &cx);
    assert_eq!(
        (a.what, a.arg.get()),
        (&b"CARDCOVER"[..], format!("{first} 0").as_bytes())
    );
    feed_answer(&mut p.lib, &cx, &kept);
    // (R1067: its finished picture kept by the small one's key, and by the
    // big one's, which the next start asks by: then neither is read again)
    for key in [&b"128 x0707070707070707"[..]; 2] {
        assert_eq!(card(&mut p), Some((b"CARDARTPUT".to_vec(), key.to_vec())));
        assert!(p.net_body(0, &mut [0; 64], &cx) > 0);
        p.net_answer(true, b"", &cx);
    }
    assert!(
        card(&mut p).is_none_or(|(w, _)| w != b"CARDKEEP"),
        "a small one is never kept again"
    );
    draw_in(&mut p, &cx);
    let pic = p.view().sleeve_pic_for(al).expect("kept");
    assert_eq!((pic.w, pic.h), (kit::MUSIC_ALBUM / 2, kit::MUSIC_ALBUM));
}

/// Albums opens on the playing song's album, the player's answer before the
/// page or after it; turned by hand first, it stays where it was put.
#[test]
fn albums_open_on_the_playing_album() {
    let cx = ctx_full(0, Some(pics()), None);
    for (late, turned) in [(false, false), (true, false), (true, true)] {
        let mut p = music_app(&ctx(0));
        let order = p.lib.m.lib.album_order;
        let far = order[usize::from(p.lib.m.lib.na) - 1];
        let n = (0..p.lib.m.lib.n)
            .find(|&n| p.lib.m.lib.songs[usize::from(n)].album == far)
            .unwrap();
        let mut now = p.lib.m.playing.take().expect("a song plays");
        now.n = n;
        p.view().app_tab(Tab::Albums);
        if late {
            draw_in(&mut p, &cx);
            assert_eq!(p.view().facing(), Some(order[0]));
        }
        if turned {
            key(&mut p, Key::Right);
        }
        p.lib.m.playing = Some(now);
        draw_in(&mut p, &cx);
        let faces = p.view().facing();
        assert_eq!(faces == Some(far), !turned, "{late} {turned} {faces:?}");
    }
}

/// R813: Albums' row turned by the pen and the D-pad, the facing album's
/// songs under it, a tap on the facing sleeve its page.
#[test]
fn albums_turn_by_pen_and_d_pad() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_app(&ctx(0));
    p.view().app_tab(Tab::Albums);
    draw_in(&mut p, &cx);
    let order = p.lib.m.lib.album_order;
    let mut ms = 1_000;
    let mut settle = |p: &mut MusicApp| {
        for _ in 0..200 {
            ms += 16;
            let c = ctx_full(ms, Some(pics()), None);
            p.event(Event::Tick, &c);
            draw_in(p, &c);
            if !p.lib.m.flow.moving() {
                return;
            }
        }
        panic!("never at rest");
    };
    assert_eq!(p.view().facing(), Some(order[0]));
    key(&mut p, Key::Right);
    settle(&mut p);
    assert_eq!(p.view().facing(), Some(order[1]));
    // a tap on a sleeve to the right brings it
    tap(&mut p, 400, 180);
    settle(&mut p);
    assert_eq!(p.view().facing(), Some(order[3]));
    // a drag right: back toward the first
    swipe_at(&mut p, 100, 300, 180);
    settle(&mut p);
    let al = p.view().facing().unwrap();
    assert_ne!(al, order[3]);
    let mut songs = [0u8; super::FILES];
    let n = p.lib.m.lib.album_songs(al, &mut songs);
    let t = texts(&draw_in(&mut p, &cx));
    let first = p.lib.m.lib.songs[usize::from(songs[0])].title;
    assert!(t.contains(&first.get().to_vec()), "{t:?}");
    tap_on(&mut p, Spot::Music(Target::Song(songs[1])));
    assert_eq!(usize::from(p.lib.m.qn), n, "the album plays on");
    assert_eq!(p.lib.m.qsend[0][0], songs[0]);
    // the D-pad: up from the songs to the sleeve, Enter its page
    draw_in(&mut p, &cx);
    for _ in 0..n + 2 {
        key(&mut p, Key::Up);
        if p.s.fsel == Some(Spot::Music(Target::Album(al))) {
            break;
        }
    }
    assert_eq!(p.s.fsel, Some(Spot::Music(Target::Album(al))));
    key(&mut p, Key::Enter);
    assert_eq!(p.lib.m.detail, Some(music_app::Detail::Album(al)));
}

/// The pieces of `file` answered for the cover ask in flight, from the
/// offsets the page asks, until it is read.
/// R1067: the next cover asked of the card's kept ones, not there: the ask
/// that reads it.
fn read_after_miss(p: &mut MusicApp, cx: &Ctx) -> rp_app::NetAsk {
    assert_eq!(p.card_ask().unwrap().what, b"CARDART");
    p.net_answer(true, &[7; 8], cx);
    p.card_ask().unwrap()
}

/// R1067 (2026-12-24): an album's cover is read and decoded once; its
/// finished pixels go to the card by the key the card gave, and the next
/// time, in a program just started, they are shown as they are.
#[test]
fn a_cover_is_decoded_once_and_shown_from_the_card_ever_after() {
    let open = |cx: &Ctx| {
        let mut p = music_app(cx);
        while p.card_ask().is_some() {
            p.net_answer(false, b"", cx);
        }
        let r = p.spot(key_of(Tab::Albums)).unwrap();
        tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
        draw_in(&mut p, cx);
        p
    };
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = open(&cx);
    let al = p.lib.m.lib.album_order[0];
    let a = read_after_miss(&mut p, &cx);
    assert_eq!(a.what, b"CARDCOVER");
    feed_answer(&mut p.lib, &cx, COVER_JPEG);
    // kept before the next is asked, by its key, whole
    let a = p.card_ask().unwrap();
    assert_eq!(
        (a.what, a.arg.get()),
        (&b"CARDARTPUT"[..], &b"128 x0707070707070707"[..])
    );
    let mut kept = Vec::new();
    let mut piece = [0u8; 777];
    loop {
        let k = p.net_body(kept.len(), &mut piece, &cx);
        if k == 0 {
            break;
        }
        kept.extend_from_slice(&piece[..k]);
    }
    assert_eq!(kept.len(), 128 * 128 * 2);
    p.net_answer(true, b"", &cx);
    // the page's next: never this one again
    draw_in(&mut p, &cx);
    assert_eq!(p.card_ask().unwrap().what, b"CARDART");
    // another start: its pixels shown, nothing read or decoded
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = open(&cx);
    assert_eq!(p.card_ask().unwrap().what, b"CARDART");
    p.net_answer(true, &kept, &cx);
    let pic = p.view().sleeve_pic_for(al).expect("shown");
    let same = cx.pics.unwrap().read(pic, |px| {
        px.iter()
            .flat_map(|w| w.to_le_bytes())
            .eq(kept.iter().copied())
    });
    assert_eq!(same, Some(true));
    draw_in(&mut p, &cx);
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDART", "the next album's, no decode");
    // a big cover the card keeps small: kept by both the keys it gave
    let mut both = [9u8; 16];
    both[8..].fill(8);
    p.net_answer(true, &both, &cx);
    assert_eq!(p.card_ask().unwrap().what, b"CARDCOVER");
    feed_answer(&mut p.lib, &cx, COVER_JPEG);
    for key in [&b"128 x0909090909090909"[..], b"128 x0808080808080808"] {
        let a = p.card_ask().unwrap();
        assert_eq!((a.what, a.arg.get()), (&b"CARDARTPUT"[..], key));
        p.net_answer(true, b"", &cx);
    }
    draw_in(&mut p, &cx);
    assert_eq!(p.card_ask().unwrap().what, b"CARDART");
    // a card with no room: this session offers it no more
    p.net_answer(true, &[9; 8], &cx);
    p.card_ask().unwrap();
    feed_answer(&mut p.lib, &cx, COVER_JPEG);
    assert_eq!(p.card_ask().unwrap().what, b"CARDARTPUT");
    p.net_answer(false, b"no room on the card for the kept covers", &cx);
    draw_in(&mut p, &cx);
    if p.card_ask().is_some_and(|a| a.what == b"CARDART") {
        p.net_answer(true, &[5; 8], &cx);
        p.card_ask().unwrap();
        feed_answer(&mut p.lib, &cx, COVER_JPEG);
        assert!(p.lib.art_put.is_none());
    }
}

/// R1067: a radio song's cover heard before is on the card by its title:
/// shown without the network, and one not kept still goes to the finder.
#[test]
fn a_radio_songs_cover_seen_before_comes_from_the_card() {
    use crate::cloud::Hub;
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_app(&cx);
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(
        true,
        b"P 255 9 0\nR p Yumi Co. Radio\tNeon Arcade - Lucid Dreams\nQ 0 \n",
        &cx,
    );
    let first = p.lib.next_ask();
    assert_eq!(first, Some(Ask::Kept(COVER, RADIO_SONG)), "the card first");
    let a = p.card_ask().unwrap();
    let word = a.arg.get().to_vec();
    assert!(word.starts_with(b"176 x") && word.len() == 21, "{word:?}");
    // not kept: the finder's, as before
    p.net_answer(true, &[7; 8], &cx);
    assert_eq!(p.lib.next_ask(), Some(Ask::Hub(Hub::Cover)));
    // another song: its own name asked; kept, so shown at once
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(
        true,
        b"P 255 9 0\nR p Yumi Co. Radio\tNeon Arcade - Night Drive\nQ 0 \n",
        &cx,
    );
    let a = p.card_ask().unwrap();
    assert_eq!(a.what, b"CARDART");
    assert_ne!(a.arg.get(), &word[..]);
    p.net_answer(true, &[0x11; 176 * 176 * 2], &cx);
    assert!(matches!(p.lib.m.cover, Thumb::Made(_)));
    assert!(
        p.lib.m.song_art,
        "the song's, so the tuned card shows it too"
    );
    assert_ne!(p.lib.next_ask(), Some(Ask::Hub(Hub::Cover)));
}

/// R1067 (today-0270: one album of six songs with no cover to be found
/// asked the network six times): "Find all missing covers" asks for an
/// album once.
#[test]
fn an_album_with_no_cover_to_be_found_is_looked_up_once() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = details(&cx);
    let songs = b"0|One|A|Album A|1|60\n1|Two|A|Album A|2|60\n2|Three|A|Album A|3|60\n3|Four|B|Album B|1|60\n";
    p.lib.m.lib.add(0, songs);
    let words = super::Song::of(0, b"One\nA\nAlbum A\n0 - -\n");
    p.lib.m.sweep = Some(crate::shared::Sweep {
        at: 0,
        of: 4,
        found: 0,
        words,
        find: Find::Asking,
        last: Find::Idle,
        one: None,
    });
    assert_eq!(p.net_ask().unwrap().what, b"COVER");
    p.net_answer(false, b"no cover for that album", &cx);
    assert_eq!(p.lib.m.sweep.unwrap().at, 3, "on to the next album");
}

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

/// R767 (kit os-0028): the app open on a playing record keeps it turning
/// from its first tick.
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

/// R1029 (2026-12-23 A50 kit): a song playing keeps the app ticked
/// wherever it is (a library tab under the dock, the plain card of an old
/// card), so its state is asked each second and its time moves. The shell
/// ticks a program only while it answers Animate or Wait: an answer of
/// Nothing stopped the ticks until a tap.
#[test]
fn a_playing_song_keeps_the_ticks_coming_on_every_page() {
    for (tab, art) in [(Tab::Songs, true), (Tab::Now, false), (Tab::Albums, true)] {
        let cx = ctx_full(0, Some(pics()), None);
        let mut p = music_program(&cx, 0);
        if art {
            give_art(&mut p.lib, &cx);
        }
        p.lib.m.playing = p.lib.m.playing.map(|mut q| {
            q.held = false;
            q
        });
        p.view().app_tab(tab);
        draw_in(&mut p, &cx);
        let mut ms = 1000;
        for _ in 0..40 {
            ms += 50;
            let r = p.event(Event::Tick, &ctx(ms));
            assert!(
                matches!(r, Reply::Animate | Reply::Wait),
                "{tab:?} (art {art}) at {ms} ms: {r:?}: the ticks would stop"
            );
            // the state asked again each second, answered a second on
            while let Some(a) = p.card_ask() {
                let body = if a.what == b"CARDPLAY" {
                    std::format!("P 0 {} 10\n", ms / 1000)
                } else {
                    std::string::String::new()
                };
                p.net_answer(a.what == b"CARDPLAY", body.as_bytes(), &ctx(ms));
            }
        }
        assert!(
            p.lib.m.playing.is_some_and(|q| q.secs >= 2),
            "{tab:?}: the time moved: {:?}",
            p.lib.m.playing
        );
    }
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

/// R763: the program is a full-screen app: the opaque window, its own
/// title, the apps' menu key, and Back on Now Playing to the Music
/// page as an app closes.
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

/// A headset that connects or drops while Music is open changes the name of
/// where it plays: the app asks to be drawn again, once, and for nothing
/// else the radios say.
#[test]
fn the_music_program_is_drawn_again_when_its_headset_changes() {
    use rp_app::radio::{Kind, Note};
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    let told = |id, kind, connected| Note::Found {
        id,
        name,
        len: 3,
        kind,
        paired: true,
        connected,
    };
    let radio = |bt| Note::Radios { wifi: false, bt };
    let on = radio(true);
    for (n, want, why) in [
        (on, Reply::Nothing, "the radio on"),
        (told(0x80, Kind::Headset, true), Reply::Redraw, "connected"),
        (told(0x80, Kind::Headset, true), Reply::Nothing, "the same"),
        (told(0x81, Kind::Controller, true), Reply::Nothing, "a pad"),
        (told(0x80, Kind::Headset, false), Reply::Redraw, "gone"),
        (told(0x80, Kind::Headset, true), Reply::Redraw, "back"),
        (radio(false), Reply::Redraw, "the radio off"),
        (on, Reply::Nothing, "on again, no device yet"),
        (told(0x80, Kind::Headset, true), Reply::Redraw, "back again"),
    ] {
        assert_eq!(p.radio(n, &cx), want, "{why}");
    }
}

/// What goes on moving once the finger is off it is stepped as often as the
/// screen shows, and at rest nothing is: Songs' flicked list and the albums'
/// row went at the slow 30 ms step, 33 fps at best (emu-lists, kit 21).
#[test]
fn what_a_flick_leaves_moving_is_stepped_at_the_screen_s_rate() {
    for (tab, xs, ys) in [
        (Tab::Songs, [240u16; 4], [440u16, 380, 320, 260]),
        (Tab::Albums, [300, 260, 220, 180], [200; 4]),
    ] {
        let mut p = music_program(&ctx(0), 0);
        p.view().app_tab(tab);
        draw(&mut p);
        assert!(!p.quick(), "{tab:?} at rest");
        let at = |k: usize| (xs[k], ys[k]);
        let (x, y) = at(0);
        p.ev(Event::PenDown { x, y }, &ctx(1000));
        for k in 1..4 {
            let (x, y) = at(k);
            p.ev(Event::PenMove { x, y }, &ctx(1000 + k as u32 * 12));
        }
        let (x, y) = at(3);
        p.ev(Event::PenUp { x, y }, &ctx(1040));
        let mut steps = 0;
        for t in 1..400 {
            let quick = p.quick();
            let r = p.ev(Event::Tick, &ctx(1040 + t * 16));
            if r != Reply::Animate {
                break;
            }
            assert!(quick || !moves(&p), "{tab:?}: step {t} at the slow rate");
            steps += 1;
        }
        assert!(steps > 5, "{tab:?}: it moved on, {steps} steps");
        assert!(!p.quick(), "{tab:?} at rest again");
    }
    fn moves(p: &MusicApp) -> bool {
        p.s.list.moving() || p.lib.m.flow.moving()
    }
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
        let r = rp_app::menu::Menu::row(7, row);
        tap(p, r.x + 20, r.y + 20);
    };
    pick(&mut p, 0);
    let a = p.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"stop"[..]));
    p.net_answer(true, b"P 0 3 10\n", &cx);
    // Settings: the row after the four actions
    pick(&mut p, 7);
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

/// R807 (kit os-0038): Music kept a level of its own and set it as it
/// opened, over the one the title bar had set. Opening it changes nothing,
/// whatever an older one left in the store.
#[test]
fn opening_music_never_changes_the_volume() {
    use rp_pim::store::Store;
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(pim));
    assert!(rp_app::menu::save(&cx, b"Music volume", &[43]));
    let mut q = Box::new(MusicApp::new(System::DEFAULT));
    q.lib.m.art = [Thumb::Failed; super::ART.len()];
    draw_in(&mut q, &cx);
    for _ in 0..10 {
        let Some(a) = q.card_ask() else { break };
        assert!(!a.arg.get().starts_with(b"volume"), "{:?}", a.arg.get());
        match a.what {
            b"CARDPLAY" => q.net_answer(true, b"P 0 3 10\nV 5\n", &cx),
            b"CARDFILES" => q.net_answer(true, b"0|one.mp3\n", &cx),
            b"CARDLIB" => q.net_answer(true, &library(4), &cx),
            _ => q.net_answer(false, b"", &cx),
        };
        draw_in(&mut q, &cx);
    }
    assert_eq!(q.lib.m.volume, Some(5), "the level as it is");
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
        // (drawn, and ticked on: a song plays, R1029)
        assert_eq!(p.event(Event::Tick, &ctx(1520)), Reply::Animate);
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
    // (drawn, and ticked on: a song plays, R1029)
    assert_eq!(p.event(Event::PenUp { x, y }, &ctx(1800)), Reply::Animate);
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
    let r = rp_app::menu::Menu::row(7, 7);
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
            b"CARDSONG" if a.arg.get() == b"1" => {
                q.net_answer(true, b"Second Song\nThe Band\nThe Album\n", &cx)
            }
            _ => q.net_answer(false, b"", &cx),
        };
        draw_in(&mut q, &cx);
    }
    // R1030 (the photo after a restart): the deck shows the last song
    // played, where it was, ready to play again, never the card's first
    // file
    let cx = ctx_full(0, Some(pics()), Some(pim));
    give_art(&mut q.lib, &cx);
    let t = texts(&draw_in(&mut q, &cx));
    for w in ["Second Song", "0:30", "1:01", "Ready where you left off"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    assert!(
        t.iter().any(|l| l.starts_with(b"Paused: The Band")),
        "{t:?}"
    );
    assert!(!t.contains(&b"one.mp3".to_vec()), "{t:?}");
    // and the library's dock the same (the song as the library names it)
    q.view().app_tab(Tab::Songs);
    let t = texts(&draw_in(&mut q, &cx));
    assert_eq!(t.last().map(Vec::as_slice), Some(&b"Artist 1"[..]), "{t:?}");
    assert!(t.contains(&b"B song 1".to_vec()), "{t:?}");
    q.view().app_tab(Tab::Now);
    draw_in(&mut q, &cx);
    let r = q.spot(Spot::Music(Target::Player(1))).expect("Play");
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    q.ev(Event::PenDown { x, y }, &cx);
    q.ev(Event::PenUp { x, y }, &cx);
    let a = q.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"1", "the last song");
    q.net_answer(true, b"P 1 0 0\n", &cx);
    let a = q.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"seek 491", "where it was");
}

/// R1060 (the photo, 2026-12-24: Best Of Rock.FM tuned and playing on
/// Radio, the bar at the foot still "The Dance, Garth Brooks" with
/// Play): the last card song, kept to play again, never stands in for a
/// station that plays; the bar and the deck show the station.
#[test]
fn a_playing_station_is_on_the_bar_not_the_last_card_song() {
    let mut ms = 1000;
    let pool = pics();
    let full = move |ms| ctx_full(ms, Some(pool), None);
    let mut p = music_program(&full(ms), 0);
    give_art(&mut p.lib, &full(ms));
    let mut pc = Pc {
        card: Some(6),
        ..Pc::default()
    };
    pc.run_in(&mut p, &mut ms, 20, &full, true);
    let card = p.lib.m.lib.songs[6].title.get().to_vec();
    let len = p.lib.m.lib.songs[6].secs;
    assert!(len > 20, "{len}");
    // the card song kept to play again, as after its pause
    p.lib.m.resume = Some((6, 10, len));
    pc.card = None;
    pc.radio_title = "Weezer - Buddy Holly".into();
    pc.run_in(&mut p, &mut ms, 40, &full, true);
    assert!(p.lib.m.cued().is_none(), "nothing cued over the station");
    let t = texts(&draw_in(&mut p, &full(ms)));
    assert!(
        t.contains(&b"Buddy Holly".to_vec()),
        "the station's song on the bar: {t:?}"
    );
    assert!(!t.contains(&card), "the card song gone from the bar: {t:?}");
    // the hero's cover of the station's song on the bar too, made small
    // (2026-12-24: the bar) (on Radio's page, as in the photo: the bar
    // is under every page but Now Playing)
    assert!(
        matches!(p.lib.m.cover, Thumb::Made(_)),
        "the station song's cover in"
    );
    p.lib.m.detail = Some(super::music_app::Detail::Radio);
    let f = draw_in(&mut p, &full(ms));
    let d = p.view().dock_rect();
    let (dx, dy) = (d.x + 8, d.y + 7);
    assert!(
        f.cmds()
            .any(|c| matches!(c, Cmd::Pic16 { x, y, .. } if *x == dx && *y == dy as i16)),
        "the station song's cover on the bar"
    );
    // the soft key the same: Pause, and it pauses the station
    assert_eq!(p.lib.m.app_softkeys().1, "Pause", "{:?}", p.lib.m.station);
    p.event(Event::Key(Key::SoftRight), &full(ms));
    assert_eq!(p.lib.m.want, Some(Want::Pause));
    // the station stopped: the card song is ready again
    pc.radio_title = "".into();
    p.lib.m.station = None;
    assert!(p.lib.m.cued().is_some(), "ready where it was left");
}

/// R1030: a station the last played is kept; after a restart the deck
/// shows it, ready, and Play tunes it again.
#[test]
fn a_station_last_played_waits_on_the_deck_after_a_restart() {
    use rp_pim::store::Store;
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(pim));
    let mut p = music_program(&cx, 1);
    // a station tuned and played
    p.lib.m.tune.pick =
        crate::tuner::Rec::of(b"https://groove.example/live\tGroove FM\tJazz, US\t128K MP3\t");
    p.lib.m.tune.go(crate::tuner::Step::Play, 0);
    p.event(Event::Tick, &cx);
    assert!(p.lib.m.radio_go, "it plays");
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
    let cx = ctx_full(0, Some(pics()), Some(pim));
    give_art(&mut q.lib, &cx);
    let t = texts(&draw_in(&mut q, &cx));
    for w in ["Groove FM", "Ready where you left off"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    assert!(!t.contains(&b"one.mp3".to_vec()), "{t:?}");
    let r = q.spot(Spot::Music(Target::Player(1))).expect("Play");
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    q.ev(Event::PenDown { x, y }, &cx);
    q.ev(Event::PenUp { x, y }, &cx);
    assert_eq!(q.lib.m.tune.step, crate::tuner::Step::Page, "tuned again");
    assert_eq!(
        crate::tuner::Station::read(q.lib.m.tune.pick.get()).name,
        b"Groove FM"
    );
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
    let r = rp_app::menu::Menu::row(7, 2);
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
        p.event(Event::Char(char::from(*c)), &cx);
    }
    let t = texts(&draw(&mut p));
    assert!(
        t.contains(&b"Enjoy the Silence".to_vec()) && t.contains(&b"Halo".to_vec()),
        "{t:?}"
    );
    assert!(!t.contains(&b"Blue Monday".to_vec()), "{t:?}");
    assert!(t.contains(&b"depe".to_vec()), "{t:?}");
    assert!(p.spot(key_of(Tab::Albums)).is_none(), "in the tabs' place");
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
        p.event(Event::Char(char::from(*c)), &cx);
    }
    let t = texts(&draw(&mut p));
    assert!(t.contains(&b"No songs match".to_vec()), "{t:?}");
    // the cross lets it go: the tabs back
    tap_on(&mut p, Spot::Music(Target::FindEnd));
    draw(&mut p);
    assert!(p.keyboard().is_none() && p.spot(key_of(Tab::Albums)).is_some());
    // and Back, from another search, before it leaves the library
    tap_on(&mut p, Spot::Music(Target::Search));
    p.event(Event::Char('h'), &cx);
    key(&mut p, Key::SoftLeft);
    assert_eq!((p.tab(), p.lib.m.query_n), (Some(Tab::Songs), 0));
}

/// R763: playlists: the card's listed in Lists once the library is;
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
    p.view().app_tab(Tab::Lists);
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
    let r = rp_app::menu::Menu::row(7, 4);
    tap(&mut p, r.x + 20, r.y + 20);
    assert_eq!(p.keyboard(), Some(rp_app::Field::Name));
    assert_eq!(p.softkeys(), ("Back", ""));
    for _ in 0..12 {
        p.event(Event::Delete, &cx);
    }
    for c in b"Gym/" {
        p.event(Event::Char(char::from(*c)), &cx);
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
    let row = (0..5u8).find(|&k| p.spot(Spot::Music(Target::Queue(k))).is_some());
    assert_eq!(row, Some(2), "the next song's row");
    let r = p
        .spot(Spot::Music(Target::Queue(2)))
        .expect("an Up Next row");
    for (k, word) in [(4u8, &b"up 2"[..]), (5, b"down 2")] {
        let (x, y) = (r.x + 30, r.y + r.h / 2);
        p.event(Event::PenDown { x, y }, &ctx(1000));
        p.event(Event::Tick, &ctx(1300));
        p.event(Event::Tick, &ctx(1520));
        p.event(Event::PenUp { x, y }, &ctx(1600));
        let t = texts(&draw(&mut p));
        assert!(t.contains(&b"Move up".to_vec()), "{t:?}");
        let row = rp_app::menu::Menu::row(7, k);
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
    assert_eq!(p.softkeys(), ("Back", "Delete"));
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
    let r = rp_app::menu::Menu::row(7, 7);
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
    let r = rp_app::menu::Menu::row(7, 7);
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
    let r = rp_app::menu::Menu::row(7, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    // R1014: the tuner; R1025: its URL key the address's own field, the
    // looking glass a search by name only (an address typed there is
    // searched for, never played)
    assert_eq!(p.keyboard(), None);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Popular".to_vec()), "{t:?}");
    assert!(t.contains(&b"URL".to_vec()), "{t:?}");
    let url = b"http://ice.example.org:8000/groove";
    let r = p.spot(Spot::Music(Target::Url)).expect("the search");
    tap(&mut p, r.x + 20, r.y + 20);
    assert_eq!(p.keyboard(), Some(rp_app::Field::Line));
    for &c in url {
        p.event(Event::Char(char::from(c)), &cx);
    }
    p.event(Event::Done, &cx);
    // (R1020: the dial's lists asked of the X51v's own directory, with no
    // LegacySync: answered here as not there, as nothing serves them)
    for _ in 0..8 {
        let Some(a) = p.card_ask() else { break };
        assert_ne!(a.what, b"CARDRADIO", "a search never plays");
        p.net_answer(false, b"", &cx);
    }
    assert!(p.lib.m.station.is_none() && !p.lib.m.radio_go);
    // (the search's line up with its X: the X lets it go, the bands and
    // the URL key back)
    draw_in(&mut p, &cx);
    let r = p
        .spot(Spot::Music(Target::Band(255)))
        .expect("the search's X");
    tap(&mut p, r.x + 10, r.y + 20);
    draw_in(&mut p, &cx);
    let r = p.spot(Spot::Music(Target::Address)).expect("the URL key");
    tap(&mut p, r.x + 10, r.y + 20);
    assert_eq!(p.keyboard(), Some(rp_app::Field::Line));
    assert!(p.lib.m.url.get().is_empty(), "its own line");
    for &c in url {
        p.event(Event::Char(char::from(c)), &cx);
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
    // (on the deck though none of its pictures could be had)
    for w in ["A Song", "Some Artist, Groove Radio", "LIVE", "PAUSE"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    // a refusal said in words
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"S 0 0\nR f 5 503\nQ 0 \n", &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"The station refused".to_vec()), "{t:?}");
    // R1055: a station gone said so, not as a refusal
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"S 0 0\nR f 5 404\nQ 0 \n", &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(
        t.iter()
            .any(|x| x.starts_with(b"This station has closed or moved")),
        "{t:?}"
    );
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

/// os-0038 (the user: the Music app): every tick while a song played
/// asked the OS for the player's state again, at the frame rate while
/// anything moved, 5,821 round trips in a 38-minute run. Once a second
/// now, as Windows Mobile's player moves its progress.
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

/// R805 (kit os-0038: the buttons ran off the screen;
/// the rule: everything fits its page): the page is whole on the
/// screen, at rest, with nothing to scroll to, whatever plays.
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
        // (whole tiles: what the list shows with no "more" key, R1065)
        let shows = rp_app::scroll::whole_tiles(view).h;
        assert!(p.s.tall <= shows, "{} of {shows}", p.s.tall);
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
    // the next whole, and the way to the rest (one since the band came,
    // 2026-12-18)
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.iter().any(|s| s == b"6 MORE  >"), "{t:?}");
    assert!(p.spot(Spot::Music(Target::Queue(0))).is_some());
    assert!(p.spot(Spot::Music(Target::Queue(3))).is_none());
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

/// R1065: the Up Next line's title, artist and length never touch, and none
/// leaves the card, however long the names are.
#[test]
fn the_up_next_line_holds_any_names() {
    let cx = ctx(0);
    let r = Rect::new(16, 500, 448, 30);
    let long = [b'M'; 60];
    for title in [&b""[..], b"Your Silent Face", &long[..30], &long] {
        for artist in [&b""[..], b"New Order", &long[..30], &long] {
            for time in [&b""[..], b"6:00", b"1:06:00"] {
                let mut f = Box::<rp_app::Frame>::default();
                f.clear();
                super::music_app::next_line(&mut f, &cx, r, title, artist, time);
                let mut at = r.x + 14;
                for c in f.cmds() {
                    let Cmd::Text { x, font, text, .. } = c else {
                        continue;
                    };
                    let w = font.width(f.text_of(*text));
                    if w == 0 {
                        continue;
                    }
                    assert!(*x >= at, "{} {} over", title.len(), artist.len());
                    at = x + w + 14;
                }
                assert!(at <= r.right(), "{} {}", title.len(), artist.len());
            }
        }
    }
}

/// The rule (everything fits its page): wherever Songs comes to rest, the
/// last song shown has its artist with it (the cut fell between the two,
/// R805's previews).
#[test]
fn a_song_is_never_shown_without_its_artist() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    // (a search's matches: Songs itself names the artist once an album)
    tap_on(&mut p, key_of(Tab::Songs));
    p.lib.m.query[..4].copy_from_slice(b"song");
    p.lib.m.query_n = 4;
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
            i32::from(p.s.list.offset() as u16) + i32::from(p.s.view.h) + 7,
            0,
            i32::from(p.s.view.h),
        );
    }
}

/// The app on the menu's Song details, its library of two read, song 0
/// playing with no cover in it or on the card, the deck's art gone by.
fn details(cx: &Ctx) -> Box<MusicApp> {
    let mut p = music_program(cx, 0);
    p.lib.m.lib.got = Got::No;
    p.lib
        .m
        .lib
        .add(0, b"0|One|A|Album A|1|60\n1|Two|B|Album B|1|60\n");
    p.lib.m.art = [Thumb::Failed; super::ART.len()];
    p.lib.m.song = super::Song::of(0, b"One\nA\nAlbum A\n0 - -\n");
    p.lib.m.mpage = Some(rp_app::menu::Pick::Action(2));
    (p.lib.m.pls_got, p.lib.asking) = (Got::Yes, None);
    p
}

/// What the next ask to the card is, the covers' own only.
fn card(p: &mut MusicApp) -> Option<(Vec<u8>, Vec<u8>)> {
    p.card_ask()
        .map(|a| (a.what.to_vec(), a.arg.get().to_vec()))
}

/// R749, R813: a song with no cover says so on its details; found online on
/// the user's own key only, kept on the card, then read from it.
#[test]
fn a_missing_cover_is_found_online_on_the_users_key_and_kept() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = details(&cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Album cover".to_vec()) && t.contains(&b"Find online".to_vec()));
    assert!(p.net_ask().is_none(), "nothing goes out unasked");
    // the D-pad to its row, Enter
    key(&mut p, Key::Up);
    draw_in(&mut p, &cx);
    key(&mut p, Key::Enter);
    assert!(texts(&draw_in(&mut p, &cx)).contains(&b"Looking it up".to_vec()));
    assert_eq!(card(&mut p), Some((b"CARDSONG".to_vec(), b"0".to_vec())));
    p.net_answer(true, b"One\nA\nAlbum A\n0 - -\n", &cx);
    let a = p.net_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"COVER"[..], &b"10"[..]));
    let mut body = [0u8; 64];
    let n = p.net_body(0, &mut body, &cx);
    assert_eq!(&body[..n], b"A\nAlbum A\n");
    p.lib.m.bare[0] = 1;
    p.net_answer(true, COVER_JPEG, &cx);
    let keep = format!("{} 0", COVER_JPEG.len()).into_bytes();
    assert_eq!(card(&mut p), Some((b"CARDKEEP".to_vec(), keep)));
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
    assert!(p.lib.fetched.is_none(), "the waiting picture let go");
    assert_eq!(p.lib.m.bare[0], 0, "its sleeve asked for again");
    assert_eq!(card(&mut p), Some((b"CARDSONG".to_vec(), b"0".to_vec())));
    let says = format!("One\nA\nAlbum A\n{} J K\n", COVER_JPEG.len());
    p.net_answer(true, says.as_bytes(), &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"In the song or on the card".to_vec()), "{t:?}");
    assert!(p.lib.m.cover_row.is_none(), "nothing left to find");
}

/// R749: every way the search can end is said on the row, and what the
/// network sends is never taken on trust.
#[test]
fn a_cover_search_that_fails_says_why() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = details(&cx);
    draw_in(&mut p, &cx);
    let ask = |p: &mut MusicApp, ok: bool, body: &[u8]| {
        let (r, _) = p.lib.m.cover_row.expect("a key to press");
        tap(p, r.x + 40, r.y + 20);
        assert_eq!(card(p).unwrap().0, b"CARDSONG");
        p.net_answer(true, b"One\nA\nAlbum A\n0 - -\n", &cx);
        assert!(p.net_ask().is_some());
        p.net_answer(ok, body, &cx);
        texts(&draw_in(p, &cx))
    };
    let t = ask(&mut p, false, rp_app::NO_LINK);
    assert!(t.contains(&b"No connection: dock the X51v".to_vec()));
    // a web page, a "picture" too big for its slot, nothing at all
    let mut huge = vec![0xFF, 0xD8, 0xFF];
    huge.resize(200_000, 0);
    for (ok, body) in [
        (false, &b""[..]),
        (true, b"<html>503</html>"),
        (true, &huge),
    ] {
        let t = ask(&mut p, ok, body);
        assert!(t.contains(&b"None found online".to_vec()), "{t:?}");
    }
    ask(&mut p, true, COVER_JPEG);
    assert_eq!(card(&mut p).unwrap().0, b"CARDKEEP");
    p.net_answer(false, b"the card is full", &cx);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"Found, the card did not keep it".to_vec()));
    assert!(p.lib.fetched.is_none(), "the waiting picture is let go");
    // a song that names no album has nothing to look up
    p.lib.m.song = super::Song::of(0, b"One\nA\n\n0 - -\n");
    p.lib.m.sweep = None;
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"The song names no album".to_vec()));
    assert!(p.lib.m.cover_row.is_none(), "no key to press");
}

/// R749: every song's missing cover looked up on one key of the menu, a
/// song at a time; one with its own, or naming no album, passed by; the
/// menu says how it stands.
#[test]
fn every_missing_cover_is_found_on_one_key() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = details(&cx);
    p.lib.m.mpage = None;
    let says = |p: &mut MusicApp| {
        p.lib.m.menu = rp_app::menu::Menu::new();
        open_menu(p);
        let t = texts(&draw_in(p, &cx));
        key(p, Key::SoftLeft);
        t
    };
    assert!(says(&mut p).contains(&b"looked up online".to_vec()));
    p.lib.m.sweep = Some(super::Sweep::over(p.lib.m.lib.n));
    assert_eq!(card(&mut p), Some((b"CARDSONG".to_vec(), b"0".to_vec())));
    p.net_answer(true, b"One\nA\nAlbum A\n64 J S\n", &cx);
    assert_eq!(card(&mut p), Some((b"CARDSONG".to_vec(), b"1".to_vec())));
    p.net_answer(true, b"Two\nB\nAlbum B\n0 - -\n", &cx);
    assert!(says(&mut p).contains(&b"song 2 of 2: 0 found".to_vec()));
    assert_eq!(p.net_ask().unwrap().what, b"COVER");
    p.net_answer(true, COVER_JPEG, &cx);
    assert_eq!(card(&mut p).unwrap().0, b"CARDKEEP");
    p.net_answer(true, b"", &cx);
    let t = says(&mut p);
    assert!(t.contains(&b"all looked up: 1 found".to_vec()), "{t:?}");
}

/// A playlist of fifty songs with covers (a whole page of LegacySync's).
static PLAYLIST50: std::sync::LazyLock<std::string::String> = std::sync::LazyLock::new(|| {
    let mut t = std::string::String::from("T\t50\t0\t\n");
    for k in 1..=50 {
        t += &std::format!(
            "S\tspotify:track:p{k}\tSong {k}\tBand\tA\t61000\thttps://i.scdn.co/image/r\n"
        );
    }
    t
});

/// A 250-pixel cover as a radio song's comes (our own drawing), the same one
/// blown up from 32 pixels, as a 60-pixel file, and stored in passes
/// (R1142: read at an eighth, the kit 19 radio's blocky cover).
const SHARP: &[u8] = include_bytes!("../data/cover-sharp.jpg");
const BLOWN_UP: &[u8] = include_bytes!("../data/cover-blown-up.jpg");
const TINY: &[u8] = include_bytes!("../data/cover-tiny.jpg");
const IN_PASSES: &[u8] = include_bytes!("../data/cover-in-passes.jpg");

/// LegacySync and the OS's player, as far as Music asks them.
#[derive(Default)]
struct Pc {
    open: bool,
    plays: std::string::String,
    page: std::vec::Vec<u8>,
    asked: std::vec::Vec<std::string::String>,
    wait: u8,
    /// A card song the OS's player plays (its number), none: nothing.
    card: Option<u8>,
    /// The radio's pages not read (R1033: the dial left empty).
    no_radio: bool,
    /// R1051: a station playing alone (no LegacySync), the song it says.
    radio_title: std::string::String,
    /// The picture its songs' covers are ([`SHARP`]).
    song_cover: Option<&'static [u8]>,
    /// R1090: addresses that give no answer, and why (the player's code).
    silent: std::vec::Vec<(&'static str, u8)>,
    /// The answer due to the station asked for last.
    radio: std::string::String,
    /// R1050: its logo as the X51v's own finder makes it (empty: none).
    logo: &'static [u8],
}

impl Pc {
    const LINK: &'static str = "https://pc.example.ts.net/link?k=0123";

    fn player(&self) -> std::string::String {
        if !self.radio_title.is_empty() {
            return std::format!(
                "P 255 12 0 35a7c2e1 0 0 0\nQ 0 \nR p Groove FM\t{}\nV 40\n",
                self.radio_title
            );
        }
        if let (true, Some(n)) = (self.plays.is_empty(), self.card) {
            return std::format!("P {n} 3 10\nQ 0 \nV 40\n");
        }
        if self.plays.is_empty() && !self.radio.is_empty() {
            return std::format!("S 0 0\nQ 0 \nR {}\nV 40\n", self.radio);
        }
        if self.plays.is_empty() {
            return "S 0 0\nQ 0 \nV 40\n".into();
        }
        std::format!(
            "P 255 3 0 12345678 0 0 0\nQ 0 0102\nR p Band\tOne\nV 40\n\
             L 1\t1\t30000\t120000\t1\t2\t{}\tOne\tBand\tNight Drive\thttps://i.scdn.co/image/1\n",
            self.plays
        )
    }

    /// The question's answer; `None`: refused.
    fn answer(&mut self, what: &[u8], words: &str) -> Option<std::vec::Vec<u8>> {
        let said = |t: &str| Some(t.as_bytes().to_vec());
        if what == b"CARDSONG" {
            // (looked for, not answered: the card's songs aren't here)
            self.asked.push(std::format!("CARDSONG {words}"));
        }
        if what == b"CARDART" {
            // (no picture kept)
            self.asked.push(std::format!("CARDART {words}"));
        }
        if !matches!(what, b"CARDPLAY" | b"CARDHUB" | b"HUB" | b"CARDRADIO") {
            return None;
        }
        self.asked.push(std::format!(
            "{} {words}",
            std::str::from_utf8(what).unwrap()
        ));
        match (what, words.split_once(' ').unwrap_or((words, ""))) {
            (b"HUB", _) => said(Self::LINK),
            (b"CARDRADIO", _) => {
                // (the station takes the player from a card song)
                self.card = None;
                if !self.silent.is_empty() {
                    let why = self.silent.iter().find(|s| words.contains(s.0));
                    self.radio =
                        why.map_or("p Some FM\tA Song".into(), |w| std::format!("f {} 0", w.1));
                }
                said("P 255 0 0 00000000 0 0 0\nQ 0 0102\nR c\nV 40\n")
            }
            // R1051: the X51v's one connection held by a station of its
            // own: LegacySync's open refused until it stops
            (b"CARDHUB", ("open", u)) if !u.is_empty() && !self.radio_title.is_empty() => said("0"),
            (b"CARDHUB", ("open", _)) => {
                self.open = true;
                said("1")
            }
            (b"CARDPLAY", ("stop", _)) => {
                self.radio_title.clear();
                self.card = None;
                Some(self.player().into_bytes())
            }
            (b"CARDHUB", ("ask", q)) => {
                if let Some(u) = q.strip_prefix("play ") {
                    self.plays = u.split(' ').next().unwrap().into();
                }
                let t = match q {
                    "page l=queue&from=0" => {
                        "T\t2\t0\t\nS\tspotify:track:q1\tNext up\tBand\tNight Drive\t61000\t\n\
                         S\tspotify:track:q2\tAfter it\tBand\tNight Drive\t62000\t\n"
                    }
                    "page l=mine&from=0" => {
                        "T\t1\t0\t\nP\tspotify:playlist:m\tRoad trip\tMe\t\t51\t\n"
                    }
                    "add spotify:track:q2 spotify:playlist:m" => {
                        "T\t52\t50\t\nS\tspotify:track:z\tOld\tBand\t\t61000\t\n\
                         S\tspotify:track:q2\tAfter it\tBand\t\t62000\t\n"
                    }
                    "add spotify:track:q2 liked" => {
                        "T\t9\t0\t\nS\tspotify:track:q2\tAfter it\tBand\t\t62000\t\n"
                    }
                    "page l=albums&from=0" => {
                        "T\t1\t0\nA\tspotify:album:aB1\tNight Drive\tBand\t\t2\t\n"
                    }
                    "page l=album&id=aB1&from=0" => {
                        "T\t2\t0\nS\tspotify:track:s1\tOne\tBand\tNight Drive\t120000\t\n\
                         S\tspotify:track:s2\tTwo\tBand\tNight Drive\t61000\t\n"
                    }
                    "page l=playlists&from=0" => {
                        "T\t1\t0\t\nP\tspotify:playlist:pL\tLong drive\tMe\t\t50\thttps://i.scdn.co/image/p\n"
                    }
                    "page l=playlist&id=pL&from=0" => PLAYLIST50.as_str(),
                    "page l=search&t=track&q=road&from=0" => "T\t0\t0\t\n",
                    // R1014: the radio's dial
                    q if q.starts_with("page r=popular") && !self.no_radio => RADIO_PAGE,
                    // R1093: a long search, a page of fifty at a time
                    q if q.starts_with("page r=find&q=long&from=") => {
                        let from: usize = q.rsplit('=').next().unwrap().parse().unwrap();
                        let from = from.min(119);
                        let mut t = std::format!("T\t121\t{from}\t\n");
                        for i in from..(from + 50).min(120) {
                            t += &std::format!("Z\thttp://s/{i}\tStation {i}\tPop\t\t0\t\n");
                        }
                        t += "Q\tr=genres&at=Pop\tPop\tGenre\t\t0\t\n";
                        (self.page, self.wait) = (t.into_bytes(), 1);
                        return said(if self.open { "1" } else { "0" });
                    }
                    q if q.starts_with("page r=find&q=jazz") => {
                        "T\t2\t0\t\nZ\thttp://j.example/live\tJazz Radio\tJazz, France\t128K MP3\t9\tradio:j\n\
                         Q\tr=genres&at=Jazz\tJazz\tGenre\t\t0\t\n"
                    }
                    "page l=search&t=playlist&q=road&from=0" => {
                        "T\t30\t0\t10\nP\tspotify:playlist:m\tRoad trip\tMe\t\t40\thttps://i.scdn.co/image/r\n\
                         p\tspotify:playlist:x\tRoad songs\tSomeone\t\t0\t\n"
                    }
                    _ => "",
                };
                (self.page, self.wait) = (t.into(), 1);
                if q == "cover https://i.scdn.co/image/r" || q.starts_with("cover radio:") {
                    self.page = COVER_JPEG.to_vec();
                }
                // R1051: a radio song's cover is the X51v's own finder's,
                // LegacySync or not
                if q.starts_with("cover song:") {
                    self.page = self.song_cover.unwrap_or(SHARP).to_vec();
                    return said("1");
                }
                // R1050: a station's logo too
                if q.starts_with("cover logo:") {
                    self.page = self.logo.to_vec();
                    return said("1");
                }
                said(if self.open { "1" } else { "0" })
            }
            // (not in at the first look)
            (b"CARDHUB", ("take", _)) if self.wait > 0 => {
                self.wait -= 1;
                said("-")
            }
            (b"CARDHUB", ("take", _)) if self.page.is_empty() => said("!no cover"),
            (b"CARDHUB", ("take", from)) => {
                // (the whole length, then the rest from the place asked)
                let from = from.parse::<usize>().unwrap_or(0).min(self.page.len());
                let mut v = std::vec![b'+'];
                v.extend((self.page.len() as u32).to_le_bytes());
                v.extend(&self.page[from..]);
                Some(v)
            }
            _ => Some(self.player().into_bytes()),
        }
    }

    /// The app run for `n` steps of 50 ms, its questions answered.
    fn run(&mut self, p: &mut MusicApp, ms: &mut u32, n: u32) {
        self.run_in(p, ms, n, &ctx, false);
    }

    /// [`Self::run`] with its context made by `with` (a picture store kept
    /// across the steps: the rows' covers are read as on the X51v).
    fn run_in(
        &mut self,
        p: &mut MusicApp,
        ms: &mut u32,
        n: u32,
        with: &dyn Fn(u32) -> Ctx<'static, 'static>,
        drawn: bool,
    ) {
        for _ in 0..n {
            *ms += 50;
            let cx = with(*ms);
            if drawn {
                draw_in(p, &cx);
            }
            p.event(Event::Tick, &cx);
            for _ in 0..6 {
                // (the player's words first, as the OS asks: R1049)
                let a = p.player_ask().or_else(|| p.card_ask());
                let Some(a) = a.or_else(|| p.net_ask()) else {
                    break;
                };
                let words: std::string::String = if matches!(a.what, b"CARDHUB" | b"CARDRADIO") {
                    let mut b = [0u8; 300];
                    let k = p.net_body(0, &mut b, &cx);
                    assert_eq!(a.arg.get(), std::format!("{k}").as_bytes());
                    std::str::from_utf8(&b[..k]).unwrap().into()
                } else {
                    std::str::from_utf8(a.arg.get()).unwrap().into()
                };
                let r = self.answer(a.what, &words);
                p.net_answer(r.is_some(), r.as_deref().unwrap_or(b""), &cx);
            }
        }
    }
}

/// R1014's dial's first page: three stations, two genres.
const RADIO_PAGE: &str = "T\t3\t0\t\t\n\
    Z\thttps://radio.plaza.one/ogg\tNightwave Plaza\tVaporwave, Russia\t96K OGG\t2\tradio:n1\n\
    Z\thttps://yumicoradio.net/stream\tYumi Co. Radio\tVaporwave, France\t256K MP3\t1\tradio:y2\n\
    Z\thttp://jazz.example:8000/live\tHarbor Jazz FM\tJazz, United States\t192K MP3\t9\tradio:h3\n";

/// R1020 (2026-12-24): with no LegacySync the dial's lists are asked of
/// the X51v's own directory (an open with no address) and shown as
/// LegacySync's are; its reason shown when they can't come.
#[test]
fn the_radio_finds_stations_without_legacysync() {
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc::default();
    assert!(!p.cloud.there(), "no LegacySync");
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(7, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    pc.run(&mut p, &mut ms, 10);
    let open = pc.asked.iter().position(|a| a == "CARDHUB open ");
    let page = pc
        .asked
        .iter()
        .position(|a| a == "CARDHUB ask page r=popular&from=0");
    assert!(open.is_some() && open < page, "{:?}", pc.asked);
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    assert!(t.contains(&b"Nightwave Plaza".to_vec()), "{t:?}");
    // the directory's own reason on the dial
    p.cloud.load = crate::cloud::Load::Failed;
    p.cloud.why = Text::of(b"Not connected: dock it or join Wi-Fi to find stations");
    p.cloud.list = crate::cloud::List::Popular;
    p.lib.m.tune.needle = 99;
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    assert!(t.iter().any(|l| l.starts_with(b"Not connected")), "{t:?}");
}

/// R1046 (2026-12-24, today-0263): LegacySync's address known, its pages
/// still never asked of it: the radio opens the X51v's own directory (no
/// address) and reads its stations there.
#[test]
fn the_radio_never_asks_legacysync_even_when_its_address_is_known() {
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc::default();
    p.cloud.dock(true, Pc::LINK.as_bytes());
    assert!(p.cloud.there(), "LegacySync known");
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(7, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    pc.run(&mut p, &mut ms, 10);
    let open = pc.asked.iter().position(|a| a == "CARDHUB open ");
    let page = pc
        .asked
        .iter()
        .position(|a| a == "CARDHUB ask page r=popular&from=0");
    assert!(open.is_some() && open < page, "{:?}", pc.asked);
    assert!(
        !pc.asked.iter().any(|a| a.starts_with("CARDHUB open http")),
        "{:?}",
        pc.asked
    );
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    assert!(t.contains(&b"Nightwave Plaza".to_vec()), "{t:?}");
}

/// R1033 (2026-12-23: the dial): a tap on the scale tunes the tick tapped,
/// a drag turns it a station a tick, Enter on it tunes the station under
/// the needle, and each plays once it rests.
#[test]
fn the_dial_tunes_where_it_is_tapped_dragged_or_entered() {
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc::default();
    p.cloud.dock(true, Pc::LINK.as_bytes());
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(7, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    pc.run(&mut p, &mut ms, 10);
    let g = p.spot(Spot::Music(Target::Dial)).expect("the dial");
    let mid = 8 + crate::dial_art::DIAL_W / 2;
    // a tap two ticks right of the needle: the third station, tuned
    pc.asked.clear();
    tap(&mut p, mid + 2 * crate::tuner::TICK + 1, g.y + 70);
    assert_eq!(p.lib.m.tune.needle, 2);
    pc.run(&mut p, &mut ms, 30);
    // R1046: the X51v plays it itself, LegacySync there or not
    assert!(
        pc.asked
            .iter()
            .any(|a| a == "CARDRADIO http://jazz.example:8000/live"),
        "{:?}",
        pc.asked
    );
    assert!(!pc.asked.iter().any(|a| a.starts_with("CARDHUB ask play")));
    // a drag a tick and a half to the right: the scale follows the pen,
    // the station to its left comes under the needle
    p.ev(
        Event::PenDown {
            x: mid,
            y: g.y + 70,
        },
        &ctx(0),
    );
    // (slow, and held before it lifts: a turn, not a flick, R1047)
    p.ev(
        Event::PenMove {
            x: mid + 9,
            y: g.y + 70,
        },
        &ctx(300),
    );
    p.ev(
        Event::PenUp {
            x: mid + 9,
            y: g.y + 70,
        },
        &ctx(500),
    );
    assert_eq!(p.lib.m.tune.needle, 1);
    assert!(p.lib.m.tune.spin.is_none());
    // Enter on the dial: the station under the needle, at once
    pc.asked.clear();
    p.view().act(Spot::Music(Target::Dial));
    pc.run(&mut p, &mut ms, 30);
    assert!(
        pc.asked
            .iter()
            .any(|a| a == "CARDRADIO https://yumicoradio.net/stream"),
        "{:?}",
        pc.asked
    );
}

/// R1047 (2026-12-24): a flick spins the dial on past where the pen lifted,
/// slower each frame, until it rests on a station; a finger on it catches
/// it.
#[test]
fn a_flicked_dial_spins_on_and_slows_to_a_station() {
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    // (no stations: the dial turns freely over its whole span, R1033)
    let mut pc = Pc {
        no_radio: true,
        ..Pc::default()
    };
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(7, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    pc.run(&mut p, &mut ms, 10);
    let g = p.spot(Spot::Music(Target::Dial)).expect("the dial");
    let y = g.y + 70;
    let x0 = g.x + 200;
    p.ev(Event::PenDown { x: x0, y }, &ctx(ms));
    for i in 1..=3u16 {
        p.ev(
            Event::PenMove { x: x0 - 12 * i, y },
            &ctx(ms + u32::from(i) * 10),
        );
    }
    p.ev(Event::PenUp { x: x0 - 36, y }, &ctx(ms + 35));
    let lifted = p.lib.m.tune.needle;
    assert!(p.lib.m.tune.spin.is_some(), "it spins on");
    assert!(p.quick(), "stepped as often as the screen shows");
    let mut t = ms + 35;
    let mut steps = std::vec::Vec::new();
    while p.lib.m.tune.spin.is_some() && steps.len() < 300 {
        t += 33;
        let before = p.lib.m.tune.needle;
        p.ev(Event::Tick, &ctx(t));
        steps.push(p.lib.m.tune.needle - before);
    }
    assert!(p.lib.m.tune.spin.is_none(), "it comes to rest");
    assert!(p.lib.m.tune.needle > lifted + 5, "it went on: {steps:?}");
    let first = steps[0];
    let last_moves: u32 = steps.iter().rev().take(5).sum();
    assert!(
        first > last_moves.min(first),
        "slower at the end: {steps:?}"
    );
    // a finger on it catches it
    p.ev(Event::PenDown { x: x0, y }, &ctx(t));
    p.ev(Event::PenUp { x: x0, y }, &ctx(t + 200));
    p.lib.m.tune.spin = Some((3000, t, 0));
    p.ev(Event::PenDown { x: x0, y }, &ctx(t + 210));
    assert!(p.lib.m.tune.spin.is_none(), "caught");
}

/// R1033 (today-0246: Music reopened straight on Radio asked LegacySync
/// nothing): with no address known, the radio asks the dock for it, then
/// its stations.
#[test]
fn the_radio_with_no_address_asks_the_dock_then_its_stations() {
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc::default();
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(7, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    pc.run(&mut p, &mut ms, 30);
    assert!(
        pc.asked
            .iter()
            .any(|a| a.starts_with("CARDHUB ask page r=popular")),
        "{:?}",
        pc.asked
    );
    assert!(p.view().dial_holds());
}

/// R896 (2026-12-24: album covers should work without LegacySync): with
/// a page of the PC's waiting to be asked, the card's own reads (the
/// library, the songs) still go first.
#[test]
fn the_cards_reads_go_before_the_pcs() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_app(&ctx(0));
    while p.card_ask().is_some() {
        p.net_answer(false, b"", &cx);
    }
    // a page of the PC's stations wanted, then the albums shown
    p.cloud.dock(true, Pc::LINK.as_bytes());
    p.view().show_band(crate::tuner::Band::Popular, 0);
    assert!(p.cloud.waiting(), "the PC's page waits");
    let r = p.spot(key_of(Tab::Albums)).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    draw_in(&mut p, &cx);
    let a = p.card_ask().expect("an ask");
    assert_eq!(
        a.what, b"CARDART",
        "the album's cover first, not the PC's page"
    );
}

/// R1033 (today-0244: tap and drag on the dial, with no stations come): an
/// empty dial touched asks the PC for its stations again, by the pen and
/// by Enter.
#[test]
fn an_empty_dial_touched_asks_for_its_stations_again() {
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc {
        no_radio: true,
        ..Pc::default()
    };
    p.cloud.dock(true, Pc::LINK.as_bytes());
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(7, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    pc.run(&mut p, &mut ms, 30);
    assert!(!p.view().dial_holds());
    let g = p.spot(Spot::Music(Target::Dial)).expect("the dial");
    let asked = |pc: &Pc| {
        pc.asked
            .iter()
            .filter(|a| a.starts_with("CARDHUB ask page r=popular"))
            .count()
    };
    pc.asked.clear();
    tap(&mut p, g.x + 40, g.y + 70);
    pc.run(&mut p, &mut ms, 30);
    assert_eq!(asked(&pc), 1, "{:?}", pc.asked);
    pc.asked.clear();
    p.view().act(Spot::Music(Target::Dial));
    pc.run(&mut p, &mut ms, 30);
    assert_eq!(asked(&pc), 1, "{:?}", pc.asked);
    // R1033: the empty dial still turns, by the D-pad and the pen,
    // tuning nothing
    let at = p.lib.m.tune.needle;
    key(&mut p, Key::Right);
    assert_eq!(p.lib.m.tune.needle, at + 1);
    assert!(p.lib.m.tune.turned.is_none(), "nothing to tune");
    let y = g.y + 70;
    p.ev(Event::PenDown { x: g.x + 200, y }, &ctx(0));
    p.ev(Event::PenMove { x: g.x + 140, y }, &ctx(5));
    p.ev(Event::PenUp { x: g.x + 140, y }, &ctx(10));
    assert!(p.lib.m.tune.needle > at + 1, "the pen turned it");
}

/// R1013, R1014 (the picks H3 + F3): the tuner reads its dial's page from
/// LegacySync, the D-pad turns it, and once it rests the station under the
/// needle plays with its sleeve asked for first, over the one connection
/// the station then takes; on the deck it is LIVE, the song it names over
/// the station's name; a search's stations and genres come on the dial; a
/// station saved is kept with its name and sleeve.
#[test]
fn the_tuner_turns_rests_and_plays_the_station_with_its_sleeve() {
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc::default();
    p.cloud.dock(true, Pc::LINK.as_bytes());
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(7, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    assert_eq!(p.lib.m.detail, Some(crate::music_app::Detail::Radio));
    pc.run(&mut p, &mut ms, 10);
    assert!(
        pc.asked
            .iter()
            .any(|a| a == "CARDHUB ask page r=popular&from=0"),
        "{:?}",
        pc.asked
    );
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    for w in [
        "Popular",
        "Nightwave Plaza",
        "VAPORWAVE",
        "JAZZ",
        "Yumi Co. Radio",
        "+ SAVE",
    ] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    // turned by a station, and let rest: the sleeve, then the station
    pc.asked.clear();
    // (pressed now: `key` presses at 0 ms, a dial long at rest)
    p.ev(Event::Key(Key::Right), &ctx(ms));
    pc.run(&mut p, &mut ms, 13);
    assert!(
        !pc.asked.iter().any(|a| a.starts_with("CARDRADIO")),
        "not before it rests"
    );
    pc.run(&mut p, &mut ms, 30);
    // R1046 (2026-12-24): LegacySync there or not, the dial's page is the
    // X51v's own directory's and the X51v plays the station itself, never
    // waiting on LegacySync (R1022's play down its link gone)
    let at = |w: &str| pc.asked.iter().position(|a| a == w);
    assert!(
        at("CARDRADIO https://yumicoradio.net/stream").is_some(),
        "{:?}",
        pc.asked
    );
    assert!(at("CARDHUB ask play radio:y2").is_none(), "{:?}", pc.asked);
    assert!(
        !pc.asked.iter().any(|a| a.starts_with("CARDHUB open http")),
        "LegacySync never opened for the radio: {:?}",
        pc.asked
    );
    // saved, with its name, line and sleeve's address
    let r = p.spot(Spot::Music(Target::TuneSave)).expect("save");
    tap(&mut p, r.x + 10, r.y + 10);
    let saved = crate::tuner::Station::read(p.lib.m.stations[0].get());
    assert_eq!(
        (saved.name, saved.cover),
        (&b"Yumi Co. Radio"[..], &b"radio:y2"[..])
    );
    // on the deck: LIVE, the song over the station
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(
        true,
        b"S 0 0\nR p Yumi\tLucid Dreams - Neon Arcade\nQ 0 \n",
        &ctx(ms),
    );
    p.lib.m.detail = None;
    p.view().app_tab(Tab::Now);
    let cx = ctx_full(ms, Some(pics()), None);
    give_art(&mut p.lib, &cx);
    let t = texts(&draw_in(&mut p, &cx));
    for w in ["Neon Arcade", "LIVE", "STATIONS", "SAVED", "YOUR STATIONS"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    // a search: its stations on the dial, its genre a jump
    assert!(
        p.spot(Spot::Music(Target::Tuner)).is_some(),
        "STATIONS on the deck"
    );
    // (its press, as the deck's pictures drawn it: the test's tap draws
    // without them)
    p.view().act(Spot::Music(Target::Tuner));
    assert_eq!(p.lib.m.detail, Some(crate::music_app::Detail::Radio));
    p.lib.m.typing_url = true;
    p.lib.m.find = rp_app::Text::of(b"jazz");
    p.event(Event::Done, &ctx(ms));
    pc.run(&mut p, &mut ms, 10);
    assert!(
        pc.asked
            .iter()
            .any(|a| a == "CARDHUB ask page r=find&q=jazz&from=0"),
        "{:?}",
        pc.asked
    );
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    for w in ["Jazz Radio", "GENRES AND PLACES", "Genre"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
}

/// The stations asked for since `pc.asked` was cleared.
fn stations_asked(pc: &Pc) -> std::vec::Vec<&str> {
    let all = pc.asked.iter();
    all.filter_map(|a| a.strip_prefix("CARDRADIO http://s/"))
        .collect()
}

/// A search's dial of a hundred and twenty, its needle at `at`.
fn a_long_dial(pc: &mut Pc, ms: &mut u32, at: i32) -> std::boxed::Box<MusicApp> {
    let mut p = music_program(&ctx(*ms), 0);
    p.show_radio();
    pc.run(&mut p, ms, 10);
    p.lib.m.typing_url = true;
    p.lib.m.find = rp_app::Text::of(b"long");
    p.event(Event::Done, &ctx(*ms));
    pc.run(&mut p, ms, 10);
    pc.asked.clear();
    p.view().tune_turn(at, *ms);
    p
}

/// R1090 (pick B): a station with no answer gives way to the next one the
/// way the dial was turned; the card names it, and it is passed over until
/// tomorrow.
#[test]
fn a_silent_station_gives_way_to_the_next_and_is_passed_over_today() {
    for (turn, silent, plays) in [
        (10, vec![("/s/10", 4)], "11"),
        (10, vec![("/s/10", 3), ("/s/11", 5)], "12"),
    ] {
        let mut ms = 1000;
        let mut pc = Pc {
            silent,
            ..Pc::default()
        };
        let mut p = a_long_dial(&mut pc, &mut ms, turn);
        pc.run(&mut p, &mut ms, 200);
        assert_eq!(stations_asked(&pc).last(), Some(&plays));
        assert_eq!(p.lib.m.tune.needle.to_string(), plays);
        let gone = pc.silent.len();
        let t = texts(&draw_in(&mut p, &ctx(ms)));
        assert!(t.iter().any(|w| w.starts_with(b"NO ANSWER: ")), "{t:?}");
        // turned back over it by hand: passed, never asked again
        pc.asked.clear();
        p.view().tune_turn(-1, ms);
        pc.run(&mut p, &mut ms, 200);
        assert_eq!(stations_asked(&pc), ["9"], "past {gone}");
        assert!(p.lib.m.tune.missed.is_empty(), "nothing was silent now");
        // tomorrow it is asked again
        pc.asked.clear();
        pc.silent = vec![("none", 4)];
        let day = |ms| {
            let mut c = ctx(ms);
            c.now.day += 1;
            c
        };
        p.view().tune_turn(1, ms);
        pc.run_in(&mut p, &mut ms, 200, &day, false);
        assert_eq!(stations_asked(&pc), ["10"]);
    }
}

/// R1090: with the X51v's own internet down nothing moves and nothing is
/// marked: known at once (code 0), or by three silent in a row.
#[test]
fn no_internet_marks_no_station_and_the_dial_is_where_it_was() {
    for (why, asked) in [(0, &["10"][..]), (4, &["10", "11", "12"])] {
        let mut ms = 1000;
        let mut pc = Pc {
            silent: vec![("/s/", why)],
            ..Pc::default()
        };
        let mut p = a_long_dial(&mut pc, &mut ms, 10);
        pc.run(&mut p, &mut ms, 300);
        assert_eq!(stations_asked(&pc), asked);
        assert_eq!(p.lib.m.tune.needle, 10);
        let t = texts(&draw_in(&mut p, &ctx(ms)));
        let says: &[u8] = if why == 0 {
            b"No internet from Wi-Fi or the dock"
        } else {
            b"Is the internet down?"
        };
        assert!(t.contains(&says.to_vec()), "{t:?}");
        // back: the same station plays, asked by the dial's own key
        pc.asked.clear();
        pc.silent = vec![("none", 4)];
        // (the card's TRY AGAIN, never a PAUSE with nothing to pause)
        assert!(t.contains(&b"TRY AGAIN".to_vec()), "{t:?}");
        assert!(!t.contains(&b"STOP".to_vec()), "{t:?}");
        // (by its key, or the buttons' and the softkey's Play)
        if why == 0 {
            p.view().act(Spot::Music(Target::Radio(0)));
        } else {
            p.view().play(Target::Player(1));
        }
        pc.run(&mut p, &mut ms, 100);
        assert_eq!(stations_asked(&pc), ["10"]);
        assert!(!p.lib.m.tune.gave_up);
    }
}

/// R1090: one that stops after it played stays; a saved one with no answer
/// is named, kept in Saved, and asked again when chosen.
#[test]
fn a_station_lost_stays_and_a_saved_one_is_kept() {
    let mut ms = 1000;
    let mut pc = Pc {
        silent: vec![("/s/10", 6)],
        ..Pc::default()
    };
    let mut p = a_long_dial(&mut pc, &mut ms, 10);
    pc.run(&mut p, &mut ms, 200);
    assert_eq!(stations_asked(&pc), ["10"]);
    for (k, s) in p.lib.m.stations.iter_mut().take(3).enumerate() {
        *s = Text::of(std::format!("http://s/{k}\tSaved {k}").as_bytes());
    }
    pc.silent = vec![("/s/1", 4)];
    p.view().show_band(crate::tuner::Band::Saved, 0);
    for _ in 0..2 {
        pc.asked.clear();
        p.view().show_band(crate::tuner::Band::Saved, 0);
        p.view().tune_turn(1, ms);
        pc.run(&mut p, &mut ms, 200);
        assert_eq!(stations_asked(&pc), ["1", "2"]);
        assert_eq!(p.lib.m.tune.missed.get(), b"Saved 1");
        assert_eq!(p.lib.m.stations.iter().filter(|s| !s.is_empty()).count(), 3);
    }
}

/// R1093 (2026-12-24): a search's dial past its first page plays the
/// station it rests on, each page asked for once; a genre under the needle
/// ends the wait at once.
#[test]
fn a_search_plays_past_its_first_fifty_and_asks_a_page_once() {
    for (needle, plays) in [(60, true), (100, true), (119, true), (120, false)] {
        let mut ms = 1000;
        let mut p = music_program(&ctx(ms), 0);
        let mut pc = Pc::default();
        p.show_radio();
        pc.run(&mut p, &mut ms, 10);
        p.lib.m.typing_url = true;
        p.lib.m.find = rp_app::Text::of(b"long");
        p.event(Event::Done, &ctx(ms));
        pc.run(&mut p, &mut ms, 10);
        pc.asked.clear();
        p.view().tune_turn(needle, ms);
        pc.run(&mut p, &mut ms, 60);
        let pages = pc.asked.iter().filter(|a| a.contains("ask page")).count();
        assert_eq!(pages, 1, "{needle}: {:?}", pc.asked);
        let want = std::format!("CARDRADIO http://s/{needle}");
        assert_eq!(pc.asked.contains(&want), plays, "{needle}: {:?}", pc.asked);
        assert_eq!(p.lib.m.tune.step, crate::tuner::Step::Idle, "{needle}");
    }
}

/// R1014 (the user, radio kit): a band chosen while a station plays is
/// read.
#[test]
fn genres_are_read_while_a_station_plays() {
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc::default();
    p.cloud.dock(true, Pc::LINK.as_bytes());
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(7, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    pc.run(&mut p, &mut ms, 10);
    key(&mut p, Key::Right);
    pc.run(&mut p, &mut ms, 30);
    // R1046: the X51v plays it itself, LegacySync there or not
    assert!(
        pc.asked
            .iter()
            .any(|a| a == "CARDRADIO https://yumicoradio.net/stream"),
        "{:?}",
        pc.asked
    );
    // the next station tuned the same way
    pc.asked.clear();
    key(&mut p, Key::Right);
    pc.run(&mut p, &mut ms, 30);
    assert!(
        pc.asked
            .iter()
            .any(|a| a == "CARDRADIO http://jazz.example:8000/live"),
        "{:?}",
        pc.asked
    );
    pc.asked.clear();
    draw_in(&mut p, &ctx(ms));
    let r = p.spot(Spot::Music(Target::Band(2))).expect("Genres");
    tap(&mut p, r.x + 10, r.y + 10);
    pc.run(&mut p, &mut ms, 40);
    assert!(
        pc.asked.iter().any(|a| a.contains("r=genres")),
        "{:?}",
        pc.asked
    );
}

/// K12: Spotify's lists stand in Lists once the dock gave the PC's address;
/// an album is opened and a song of it played over the PC, shown on the
/// deck's own page as a card's song is; Back goes the way the user came.
#[test]
fn spotifys_lists_open_and_its_songs_play_on_the_deck() {
    use crate::cloud::{List, Load};
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc::default();
    p.view().app_tab(Tab::Lists);
    let cx = ctx(ms);
    let t = texts(&draw_in(&mut p, &cx));
    assert!(!t.contains(&b"Liked Songs".to_vec()), "no PC was set up");
    pc.run(&mut p, &mut ms, 10);
    assert_eq!(pc.asked.iter().filter(|a| a.starts_with("HUB")).count(), 1);
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    for w in [
        "Liked Songs",
        "Albums",
        "Playlists",
        "RECENTLY PLAYED",
        "Spotify",
    ] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    // by the stylus: Albums, the album, its second song
    let press = |p: &mut MusicApp, t: Target, ms: u32| {
        draw_in(p, &ctx(ms));
        let r = p.spot(Spot::Music(t)).unwrap_or_else(|| panic!("{t:?}"));
        tap(p, r.x + 20, r.y + 10);
    };
    press(&mut p, Target::CloudList(1), ms);
    pc.run(&mut p, &mut ms, 20);
    assert_eq!((p.cloud.load, p.cloud.page.len()), (Load::Ready, 1));
    press(&mut p, Target::Cloud(0), ms);
    pc.run(&mut p, &mut ms, 20);
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    for w in ["Night Drive", "One", "Two", "1:01", "PLAY", "SHUFFLE"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    press(&mut p, Target::Cloud(1), ms);
    pc.run(&mut p, &mut ms, 60);
    let at = |w: &str| pc.asked.iter().position(|a| a == w);
    let sound = at(&std::format!("CARDRADIO {}", Pc::LINK)).unwrap();
    let play = at("CARDHUB ask play spotify:track:s2 spotify:album:aB1").unwrap();
    assert!(sound < play, "the sound is asked for first");
    // the song as a card's: its place, its modes, no queue of the card's
    let m = &p.lib.m;
    let q = m.playing.unwrap();
    assert_eq!((q.secs, q.part, q.held), (30, 250, false));
    assert_eq!((m.modes, m.qlen, m.station.is_none()), ((true, 2), 0, true));
    assert_eq!(m.song.title.get(), b"One");
    assert_eq!(m.cover, Thumb::Failed, "no cover: the made sleeve stays");
    assert!(at("CARDHUB ask cover https://i.scdn.co/image/1").is_some());
    // another song tapped while the PC plays: no second connection
    press(&mut p, Target::Cloud(0), ms);
    pc.run(&mut p, &mut ms, 20);
    let n = pc
        .asked
        .iter()
        .filter(|a| a.starts_with("CARDRADIO"))
        .count();
    assert_eq!((n, pc.plays.as_str()), (1, "spotify:track:s1"));
    // Back: the album's list, then Lists
    p.event(Event::Key(Key::SoftLeft), &ctx(ms));
    assert_eq!(p.cloud.list, List::Albums);
    p.event(Event::Key(Key::SoftLeft), &ctx(ms));
    assert_eq!((p.lib.m.detail, p.tab()), (None, Some(Tab::Lists)));
    // its name on the bar at the bottom, as a card song's
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    assert!(t.contains(&b"One".to_vec()), "{t:?}");
    // the keys go to the one player, as ever
    p.view().app_tab(Tab::Now);
    draw_in(&mut p, &ctx(ms));
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    assert!(
        t.contains(&b"Spotify on your PC picks the next song".to_vec()),
        "{t:?}"
    );
    // its next once it is read (one line since R1065)
    pc.run(&mut p, &mut ms, 10);
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    for w in ["Next up", "Band", "1:01", "ON SPOTIFY  >"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    assert!(!t.contains(&b"After it".to_vec()), "{t:?}");
    assert!(!t.iter().any(|w| w.starts_with(b"256")), "{t:?}");
    p.lib.m.want = Some(Want::Next);
    pc.run(&mut p, &mut ms, 1);
    assert!(pc.asked.iter().any(|a| a == "CARDPLAY next"));
}

/// 2026-12-21: every song of a playlist (its rows with their covers) plays when
/// tapped, not only the first.
#[test]
fn every_song_of_a_spotify_playlist_plays_when_tapped() {
    use crate::cloud::Load;
    let mut ms = 1000;
    let pool = pics();
    let full = move |ms| ctx_full(ms, Some(pool), None);
    let mut p = music_program(&full(ms), 0);
    let mut pc = Pc::default();
    p.view().app_tab(Tab::Lists);
    pc.run_in(&mut p, &mut ms, 10, &full, true);
    let press = |p: &mut MusicApp, t: Target, ms: u32| {
        draw_in(p, &full(ms));
        let r = p.spot(Spot::Music(t)).unwrap_or_else(|| panic!("{t:?}"));
        tap(p, r.x + 20, r.y + 10);
    };
    press(&mut p, Target::CloudList(2), ms);
    pc.run_in(&mut p, &mut ms, 20, &full, true);
    assert_eq!((p.cloud.load, p.cloud.page.len()), (Load::Ready, 1));
    press(&mut p, Target::Cloud(0), ms);
    pc.run_in(&mut p, &mut ms, 20, &full, true);
    let rows = p.cloud.page.len();
    assert_eq!(p.cloud.load, Load::Ready);
    assert!(rows >= 4, "{rows}");
    for (k, uri) in [(1u8, "p2"), (2, "p3"), (3, "p4"), (0, "p1")] {
        press(&mut p, Target::Cloud(k), ms);
        pc.run_in(&mut p, &mut ms, 30, &full, true);
        assert_eq!(
            pc.plays,
            std::format!("spotify:track:{uri}"),
            "row {k}: {:?}",
            pc.asked
        );
    }
    // and by the D-pad: down the list from its top (past PLAY and
    // SHUFFLE), each song chosen plays
    for (downs, uri) in [(3u8, "p2"), (4, "p3"), (5, "p4")] {
        draw_in(&mut p, &full(ms));
        p.s.fsel = None;
        for _ in 0..downs {
            p.event(Event::Key(Key::Down), &full(ms));
            draw_in(&mut p, &full(ms));
        }
        assert_eq!(p.s.fsel, Some(Spot::Music(Target::Cloud(downs - 2))));
        p.event(Event::Key(Key::Enter), &full(ms));
        pc.run_in(&mut p, &mut ms, 30, &full, true);
        assert_eq!(
            pc.plays,
            std::format!("spotify:track:{uri}"),
            "{downs} downs"
        );
    }
}

/// 2026-12-16, and its covers: Search Spotify in Lists, words typed on the
/// screen's keys, Playlists chosen, the found with its cover on the row; a
/// row without one is asked for nothing, and the pictures go with the page.
#[test]
fn spotify_is_searched_by_kind_and_its_rows_have_their_covers() {
    use crate::cloud::{List, Load};
    let mut ms = 1000;
    // (one store throughout: a new one at each step decoded nothing)
    let pool = pics();
    let full = move |ms| ctx_full(ms, Some(pool), None);
    let mut p = music_program(&full(ms), 0);
    let mut pc = Pc::default();
    p.view().app_tab(Tab::Lists);
    pc.run(&mut p, &mut ms, 10);
    let press = |p: &mut MusicApp, t: Target, ms: u32| {
        draw_in(p, &full(ms));
        let r = p.spot(Spot::Music(t)).unwrap_or_else(|| panic!("{t:?}"));
        tap(p, r.x + 20, r.y + 10);
    };
    press(&mut p, Target::CloudFind, ms);
    assert!(p.keyboard().is_some() && p.cloud.typing);
    for c in b"road" {
        p.event(Event::Char(char::from(*c)), &full(ms));
    }
    let t = texts(&draw_in(&mut p, &full(ms)));
    assert!(t.contains(&b"road".to_vec()), "{t:?}");
    for w in ["Songs", "Albums", "Playlists", "Artists"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    // asked once the typing rests, the keys still up
    pc.run(&mut p, &mut ms, 30);
    assert_eq!(p.cloud.load, Load::Ready);
    assert!(p.keyboard().is_some());
    p.event(Event::Done, &full(ms));
    assert!(p.keyboard().is_none());
    press(&mut p, Target::CloudKind(2), ms);
    pc.run(&mut p, &mut ms, 10);
    let t = texts(&draw_in(&mut p, &full(ms)));
    for w in ["Road trip", "Me", "40", "Road songs", "More of the list"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    for _ in 0..12 {
        draw_in(&mut p, &full(ms));
        ms += 50;
        p.event(Event::Tick, &full(ms));
        while let Some(a) = p.card_ask() {
            let mut b = [0u8; 300];
            let k = match a.what {
                b"CARDHUB" => p.net_body(0, &mut b, &full(ms)),
                _ => 0,
            };
            let w = std::string::String::from_utf8(b[..k].to_vec()).unwrap();
            let r = pc.answer(a.what, &w);
            p.net_answer(r.is_some(), r.as_deref().unwrap_or(b""), &full(ms));
        }
    }
    let covers = pc.asked.iter().filter(|a| a.contains("ask cover"));
    assert_eq!(covers.count(), 1, "{:?}", pc.asked);
    let pic = p.view().sleeve_pic_for(0).expect("the first row's");
    assert_eq!((pic.w, pic.h), (kit::MUSIC_ROW / 2, kit::MUSIC_ROW));
    assert!(p.view().sleeve_pic_for(1).is_none() && p.lib.row.is_none());
    // the opens; Back, and the search is as it was left
    press(&mut p, Target::Cloud(0), ms);
    assert_eq!(p.cloud.list, List::Playlist);
    p.event(Event::Key(Key::SoftLeft), &full(ms));
    assert_eq!(
        (p.cloud.list, p.cloud.find.get()),
        (List::Found, &b"road"[..])
    );
    pc.run(&mut p, &mut ms, 10);
    draw_in(&mut p, &full(ms));
    assert!(
        p.lib.m.sleeve_of.iter().all(|&n| n == u8::MAX),
        "another page's covers are given back"
    );
}

/// ADR-0044: a Spotify row's cover is fetched and decoded once; the app
/// opened again (a restart is the same to it) has it from the card, and
/// LegacySync isn't asked for it. A station's logo is asked for each time.
#[test]
fn a_spotify_rows_cover_is_fetched_once() {
    let pool = pics();
    let full = move |ms| ctx_full(ms, Some(pool), None);
    let mut kept = std::collections::HashMap::<std::string::String, std::vec::Vec<u8>>::new();
    let mut first = std::vec::Vec::new();
    for opening in 0..3 {
        let mut ms = 1000;
        let mut p = music_program(&full(ms), 0);
        let mut pc = Pc::default();
        p.view().app_tab(Tab::Lists);
        pc.run(&mut p, &mut ms, 10);
        draw_in(&mut p, &full(ms));
        let r = p.spot(Spot::Music(Target::CloudFind)).unwrap();
        tap(&mut p, r.x + 20, r.y + 10);
        for c in b"road" {
            p.event(Event::Char(char::from(*c)), &full(ms));
        }
        pc.run(&mut p, &mut ms, 30);
        p.event(Event::Done, &full(ms));
        draw_in(&mut p, &full(ms));
        let r = p.spot(Spot::Music(Target::CloudKind(2))).unwrap();
        tap(&mut p, r.x + 20, r.y + 10);
        pc.run(&mut p, &mut ms, 10);
        for _ in 0..14 {
            draw_in(&mut p, &full(ms));
            ms += 50;
            p.event(Event::Tick, &full(ms));
            while let Some(a) = p.card_ask() {
                let words = std::str::from_utf8(a.arg.get()).unwrap();
                let said = match a.what {
                    b"CARDART" if words.starts_with("44 x") => {
                        // (its key, till it is kept: as the OS answers)
                        let key = u64::from_str_radix(&words[4..], 16).unwrap() ^ 5;
                        let name = std::format!("44 x{key:016x}");
                        let had = kept.get(&name).cloned();
                        Some(had.unwrap_or_else(|| key.to_le_bytes().to_vec()))
                    }
                    b"CARDARTPUT" => {
                        let mut b = std::vec![0u8; 5000];
                        let n = p.net_body(0, &mut b, &full(ms));
                        b.truncate(n);
                        kept.insert(words.into(), b);
                        Some(std::vec![])
                    }
                    what => {
                        let mut b = [0u8; 300];
                        let n = match what {
                            b"CARDHUB" => p.net_body(0, &mut b, &full(ms)),
                            _ => 0,
                        };
                        pc.answer(what, std::str::from_utf8(&b[..n]).unwrap())
                    }
                };
                p.net_answer(said.is_some(), said.as_deref().unwrap_or(b""), &full(ms));
            }
        }
        let asked = pc.asked.iter().filter(|a| a.contains("ask cover")).count();
        assert_eq!(asked, usize::from(opening == 0), "{:?}", pc.asked);
        let pic = p.view().sleeve_pic_for(0).expect("the first row's");
        assert_eq!((pic.w, pic.h), (kit::MUSIC_ROW / 2, kit::MUSIC_ROW));
        let px = pool.read(pic, <[u32]>::to_vec).unwrap();
        if opening == 0 {
            first = px;
        } else {
            assert!(px == first, "the same picture");
        }
        assert_eq!(kept.len(), 1);
        assert!(p.lib.row.is_none());
    }
}

/// What Spotify plays next (K12): Now Playing's heading opens all of it; a
/// song of it held is put in the queue, in a playlist chosen from the, in
/// the liked songs; Back is to where it was held; read once a song, and
/// again after one was added.
#[test]
fn spotifys_queue_is_up_next_and_a_held_song_is_kept() {
    use crate::cloud::{List, Load};
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc {
        plays: "spotify:track:s1".into(),
        ..Pc::default()
    };
    p.cloud.dock(true, Pc::LINK.as_bytes());
    p.view().app_tab(Tab::Now);
    draw_in(&mut p, &ctx(ms));
    pc.run(&mut p, &mut ms, 60);
    let reads = |pc: &Pc| pc.asked.iter().filter(|a| a.contains("l=queue")).count();
    assert_eq!((p.cloud.list, p.cloud.load), (List::Queue, Load::Ready));
    assert_eq!(reads(&pc), 1, "once a song: {:?}", pc.asked);
    let at = |p: &mut MusicApp, t: Target, ms: u32| {
        draw_in(p, &ctx(ms));
        p.spot(Spot::Music(t)).unwrap_or_else(|| panic!("{t:?}"))
    };
    let r = at(&mut p, Target::UpNext, ms);
    tap(&mut p, r.x + 20, r.y + 10);
    assert_eq!(p.lib.m.detail, Some(crate::music_app::Detail::Cloud));
    pc.run(&mut p, &mut ms, 10);
    assert_eq!(reads(&pc), 1, "what Now Playing read is it");
    // held: its menu, the stylus lifted, then the key pressed
    let pick = |p: &mut MusicApp, pc: &mut Pc, k: usize, ms: &mut u32| {
        let r = at(p, Target::Cloud(1), *ms);
        let (x, y) = (r.x + 20, r.y + 10);
        p.event(Event::PenDown { x, y }, &ctx(*ms));
        pc.run(p, ms, 14);
        assert!(p.lib.m.menu.is_open(), "the hold opened its menu");
        p.event(Event::PenUp { x, y }, &ctx(*ms));
        let t = texts(&draw_in(p, &ctx(*ms)));
        assert!(t.contains(&b"Add to a playlist".to_vec()), "{t:?}");
        for _ in 0..k {
            p.event(Event::Key(Key::Down), &ctx(*ms));
        }
        p.event(Event::Key(Key::Enter), &ctx(*ms));
        assert!(!p.lib.m.menu.is_open());
    };
    pick(&mut p, &mut pc, 1, &mut ms);
    pc.run(&mut p, &mut ms, 20);
    let n = |pc: &Pc, w: &str| pc.asked.iter().filter(|a| *a == w).count();
    assert_eq!(n(&pc, "CARDHUB ask queue spotify:track:q2"), 1);
    assert_eq!(reads(&pc), 2, "read again with it");
    // a playlist of the user's
    pick(&mut p, &mut pc, 3, &mut ms);
    assert_eq!(p.cloud.list, List::Mine);
    pc.run(&mut p, &mut ms, 10);
    let r = at(&mut p, Target::Cloud(0), ms);
    tap(&mut p, r.x + 20, r.y + 10);
    pc.run(&mut p, &mut ms, 20);
    let add = "CARDHUB ask add spotify:track:q2 spotify:playlist:m";
    assert_eq!((n(&pc, add), p.cloud.load), (1, Load::Ready));
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    for w in ["Road trip", "After it", "Earlier in the list"] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    // Back: what plays next, where the song was held
    p.event(Event::Key(Key::SoftLeft), &ctx(ms));
    assert_eq!(p.cloud.list, List::Queue);
    pc.run(&mut p, &mut ms, 10);
    pick(&mut p, &mut pc, 2, &mut ms);
    pc.run(&mut p, &mut ms, 10);
    assert_eq!(n(&pc, "CARDHUB ask add spotify:track:q2 liked"), 1);
    assert_eq!((p.cloud.list, p.cloud.page.len()), (List::Songs, 1));
    assert_eq!(n(&pc, add), 1, "never added twice");
}

/// R1139 (the pick, Spotify B): what Spotify played last is large, its
/// Play plays it, the arrows reach both, and it opens the whole list
/// without asking the PC again.
#[test]
fn spotify_s_page_plays_what_played_last() {
    use crate::cloud::Load;
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.show_spotify_home(b"T\t2\t0\t2\nS\tspotify:track:1\tOne\tBand\tA\t61000\t\nS\tspotify:track:2\tTwo\tBand\tB\t61000\t\n");
    let t = texts(&draw(&mut p));
    for w in [
        "One",
        "Band",
        "RECENTLY PLAYED",
        "Liked Songs",
        "Search Spotify",
    ] {
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    }
    let on = |p: &MusicApp| match p.s.fsel {
        Some(Spot::Music(t)) => Some(t),
        _ => None,
    };
    let mut way = vec![];
    for _ in 0..4 {
        key(&mut p, Key::Down);
        way.push(on(&p));
        draw(&mut p);
    }
    let [
        Some(Target::CloudFind),
        Some(Target::CloudList(3)),
        Some(Target::Cloud(0)),
        Some(Target::CloudList(0..=2)),
    ] = way[..]
    else {
        panic!("{way:?}");
    };
    let r = p.spot(Spot::Music(Target::Cloud(0))).expect("its Play");
    tap(&mut p, r.x + 20, r.y + 20);
    assert!(p.cloud.play_waits(), "played");
    let r = p.spot(Spot::Music(Target::CloudList(3))).expect("the tile");
    tap(&mut p, r.x + 20, r.y + 20);
    assert_eq!(p.lib.m.detail, Some(crate::music_app::Detail::Cloud));
    assert_eq!(p.cloud.load, Load::Ready, "not asked again");
}

/// R1139 (the pick 2, 2026-12-26): Liked Songs, Albums and Playlists each
/// show covers of the songs played last: two, one when only one was played,
/// none when none was; never one cover behind itself.
#[test]
fn spotify_s_lists_show_the_covers_played_last() {
    let cx = ctx(0);
    // (no store here: a cover is its made sleeve, the one square gradient)
    let squares = |covers: &[&str]| {
        let mut p = music_program(&cx, 0);
        let n = covers.len();
        let mut said = std::format!("T\t{n}\t0\t{n}\n");
        for (i, c) in covers.iter().enumerate() {
            said += &std::format!("S\tspotify:track:{i}\tOne\tBand\tA\t61000\t{c}\n");
        }
        p.show_spotify_home(said.as_bytes());
        let f = draw(&mut p);
        let list = p.spot(Spot::Music(Target::CloudList(0))).expect("a list");
        let mut at = vec![];
        for c in f.cmds() {
            if let Cmd::HGradient { r, .. } = *c
                && r.w == r.h
                && r.y >= list.y
            {
                at.push((r.x, r.w));
            }
        }
        at.sort_unstable();
        at
    };
    let (a, b, c) = (
        "https://i.scdn.co/image/1",
        "https://i.scdn.co/image/2",
        "https://i.scdn.co/image/3",
    );
    let three = squares(&[a, b, c]);
    assert_eq!(three.len(), 6, "two on each: {three:?}");
    let sides = |at: &[(u16, u16)]| at.iter().map(|s| s.1).collect::<Vec<_>>();
    assert_eq!(sides(&three), [60, 50, 60, 50, 60, 50]);
    assert_eq!(squares(&[a, b]), three, "two go round");
    assert_eq!(squares(&[a, b, a, b]), three, "the same song twice");
    assert_eq!(sides(&squares(&[a, a])), [60; 3], "one, once on each");
    assert!(squares(&[]).is_empty());
    assert!(squares(&["", ""]).is_empty(), "songs with no cover");
}

/// The D-pad reaches Spotify's rows, and a page that failed says why and is
/// tried again by a tap.
#[test]
fn a_spotify_page_that_fails_says_so_and_is_tried_again() {
    use crate::cloud::Load;
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc::default();
    p.view().app_tab(Tab::Lists);
    pc.run(&mut p, &mut ms, 10);
    draw_in(&mut p, &ctx(ms));
    p.event(Event::Key(Key::Down), &ctx(ms));
    assert_eq!(p.s.fsel, Some(Spot::Music(Target::CloudFind)));
    // (what played last isn't answered here: it says so, and is tried
    // again by a tap)
    p.event(Event::Key(Key::Down), &ctx(ms));
    assert_eq!(p.s.fsel, Some(Spot::Music(Target::CloudAgain)));
    p.event(Event::Key(Key::Down), &ctx(ms));
    assert!(matches!(
        p.s.fsel,
        Some(Spot::Music(Target::CloudList(0..=2)))
    ));
    p.event(Event::Key(Key::Enter), &ctx(ms));
    // (its answer has no such list: "no cover", the stand-in's refusal)
    pc.run(&mut p, &mut ms, 20);
    assert_eq!(p.cloud.load, Load::Failed);
    let t = texts(&draw_in(&mut p, &ctx(ms)));
    assert!(t.contains(&b"Tap to try again".to_vec()), "{t:?}");
    let r = p.spot(Spot::Music(Target::CloudAgain)).unwrap();
    tap(&mut p, r.x + 20, r.y + 10);
    assert_eq!(p.cloud.load, Load::Due);
}

/// Now Playing's foot carries every tab, Lists included, and each word
/// fits its tab (kit os-0041: Lists was two taps away).
#[test]
fn now_playing_s_foot_has_lists_and_every_word_fits() {
    use crate::music_app::{TAB_WORDS, TABS};
    assert_eq!(TAB_WORDS.len(), TABS.len());
    assert_eq!(TAB_WORDS[5], b"Spotify");
    let cx = ctx(0);
    for (k, w) in TAB_WORDS.iter().enumerate() {
        let r = rp_app::kit::foot_tab(TAB_WORDS.len(), k);
        assert!(
            cx.fonts.ui.width(w) + 6 <= r.w,
            "{:?}: {} px in a {} px tab",
            core::str::from_utf8(w),
            cx.fonts.ui.width(w),
            r.w
        );
    }
}

/// R1024 (the pick 1, 2026-12-23): Radio is the last tab of Now Playing's
/// foot and of the library's bar, each word in its tab with room for the
/// lit key, and a tap there, or the D-pad's Enter on it, opens the tuner.
#[test]
fn radio_is_a_foot_tab_on_now_playing_and_the_library() {
    let cx = ctx(1000);
    for tab in [Tab::Now, Tab::Songs] {
        let mut p = music_program(&cx, 0);
        p.view().app_tab(tab);
        let f = draw(&mut p);
        let r = p.spot(Spot::Music(Target::Tuner)).expect("a Radio tab");
        assert!(
            r.y >= rp_app::kit::FOOT.y - 50,
            "{tab:?}: at the foot, {r:?}"
        );
        assert!(r.right() <= 480 - 8, "{tab:?}: on the page, {r:?}");
        let t = texts(&f);
        assert!(t.contains(&b"Radio".to_vec()), "{tab:?}: {t:?}");
        // every tab's word with 4 px each side of it inside the tab
        let words = if tab == Tab::Now { 7 } else { 6 };
        for k in 0..words {
            let h = if k == words - 1 {
                Target::Tuner
            } else {
                Target::Tab((k + usize::from(tab != Tab::Now)) as u8)
            };
            let r = p.spot(Spot::Music(h)).unwrap();
            let w = cx.fonts.ui.width(match (tab, k) {
                (Tab::Now, 0) => b"Playing",
                (_, k) if k == words - 1 => b"Radio",
                (Tab::Now, k) => crate::music_app::TAB_WORDS[k],
                (_, k) => crate::music_app::TAB_WORDS[k + 1],
            });
            assert!(w + 8 <= r.w, "{tab:?} tab {k}: {w} px in a {} px tab", r.w);
        }
        tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
        assert_eq!(
            p.lib.m.detail,
            Some(crate::music_app::Detail::Radio),
            "{tab:?}"
        );
        // the D-pad: Enter on the Radio tab opens it too
        let mut p = music_program(&cx, 0);
        p.view().app_tab(tab);
        draw(&mut p);
        p.s.fsel = Some(Spot::Music(Target::Tuner));
        p.event(Event::Key(Key::Enter), &cx);
        assert_eq!(
            p.lib.m.detail,
            Some(crate::music_app::Detail::Radio),
            "{tab:?} by the D-pad"
        );
    }
}

/// Kit os-0041 (R839); the card log has three DONEs to Music that it said
/// nothing to. A library search left standing (`searching`) took every
/// DONE, though the keys up were Spotify's: typing goes only to the field
/// the keys are for, and one DONE puts the keys away whatever was left
/// standing.
#[test]
fn one_done_puts_the_keys_away_whatever_field_was_left_standing() {
    let ms = 1000;
    let full = |ms| ctx_full(ms, Some(pics()), None);
    let mut p = music_program(&full(ms), 0);
    p.view().app_tab(Tab::Lists);
    // Spotify's search typing, a library search left standing behind it
    p.lib.m.detail = Some(crate::music_app::Detail::Cloud);
    p.cloud.typing = true;
    p.lib.m.searching = true;
    assert!(p.keyboard().is_some());
    p.event(Event::Char('a'), &full(ms));
    assert_eq!(p.lib.m.query_n, 0, "typed into the search not shown");
    p.event(Event::Done, &full(ms));
    assert!(p.keyboard().is_none(), "the keys still up");
    // every field: one DONE each
    for set in [
        |p: &mut MusicApp| p.lib.m.naming = true,
        |p: &mut MusicApp| p.lib.m.typing_url = true,
        |p: &mut MusicApp| p.cloud.typing = true,
    ] {
        p.lib.m.detail = Some(crate::music_app::Detail::Cloud);
        set(&mut p);
        assert!(p.keyboard().is_some());
        p.event(Event::Done, &full(ms));
        assert!(p.keyboard().is_none());
    }
}

/// Kit os-0041 (R838): Spotify's song showed no length beside the seek bar,
/// and nothing in the card log said what came with it. Its length is the
/// R884: a tap a few pixels above a list's first row (between the band
/// and the list: today-0162..0179's ignored taps at y 105-120 in Music)
/// takes that row.
#[test]
fn a_tap_just_above_the_list_takes_its_first_row() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    // (a search's matches: their panel's edge is over the first)
    p.view().app_tab(Tab::Songs);
    (p.lib.m.query[0], p.lib.m.query_n) = (b'o', 1);
    draw_in(&mut p, &cx);
    let top = p.s.view.y;
    let v = p.view();
    let exact = v.hit(200, top + 20).expect("the first row");
    assert_eq!(v.hit(200, top + 1), None, "nothing exactly there");
    assert_eq!(
        v.pick(200, top + 1),
        Some(exact),
        "taken by the row under it"
    );
}

/// R1139 (the pick, Artists C): the arrows, a tap and a finger turn the
/// row, the one facing is large with its Play, and opens.
#[test]
fn artists_turn_open_and_play() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.lib.m.lib.take(
        b"0|One|A|X|1|60|\n1|Two|B|Y|1|61|\n2|Three|C|Z|1|62|\n3|Four|D|V|1|63|\n4|Five|E|U|1|64|\n5|Six|F|T|1|65|\n6|Seven|F|T|2|66|\n",
    );
    p.view().app_tab(Tab::Artists);
    p.lib.m.who.show(0);
    let facing = |p: &mut MusicApp| p.view().facing_artist().unwrap();
    let rest = |p: &mut MusicApp| {
        for k in 1..100 {
            p.event(Event::Tick, &ctx(k * 30));
        }
        texts(&draw(p))
    };
    let t = rest(&mut p);
    assert!(t.contains(&b"1 album, 1 song".to_vec()), "{t:?}");
    let a = facing(&mut p);
    key(&mut p, Key::Right);
    rest(&mut p);
    assert_ne!(facing(&mut p), a, "turned");
    // a tap on the fifth in the row: it comes to face, and is the middle's
    // but for the last two (six of them: the row ends at it)
    let y = p.s.view.y + 250 + 6 + 40;
    tap(&mut p, 8 + 4 * 94 + 40, y);
    rest(&mut p);
    assert_eq!(p.lib.m.who.facing(), 4);
    tap(&mut p, 8 + 4 * 94 + 40, y);
    let t = rest(&mut p);
    assert_eq!(p.lib.m.who.facing(), 5);
    assert!(t.contains(&b"1 album, 2 songs".to_vec()), "{t:?}");
    // its Play: both its songs, no page opened
    let r = p.spot(Spot::Music(Target::PlayAll)).expect("its Play");
    tap(&mut p, r.x + 20, r.y + 20);
    assert_eq!(p.lib.m.qn, 2);
    assert!(p.lib.m.detail.is_none());
    // Enter opens it
    p.s.fsel = None;
    let a = facing(&mut p);
    key(&mut p, Key::Enter);
    assert!(p.lib.m.detail == Some(crate::music_app::Detail::Artist(a)));
}

/// R882: Music's own button, deep in its lists, goes to Now Playing at
/// once (today-0179: ten presses of it answered with nothing).
#[test]
fn music_s_own_button_goes_to_now_playing_from_anywhere() {
    let cx = ctx(0);
    let mut p = music_program(&cx, 0);
    p.view().app_tab(Tab::Albums);
    draw_in(&mut p, &cx);
    assert_eq!(p.lib.m.app(), Some(Tab::Albums));
    assert_eq!(p.event(Event::Key(rp_app::Key::App), &cx), Reply::Redraw);
    assert_eq!(p.lib.m.app(), Some(Tab::Now));
    assert!(p.lib.m.detail.is_none());
}

/// R889 (today-0179, the user: Now Playing's animation through a Spotify
/// album): LegacySync's line comes only in the answers after the PC said
/// something new, and an answer without it left nothing playing, so the
/// record slid back into its sleeve until the next. Spotify's song stays
/// playing between them.
#[test]
fn spotify_s_song_stays_playing_between_legacysync_s_lines() {
    use crate::shared::RADIO_SONG;
    let cx = ctx_full(1000, Some(pics()), None);
    let mut p = music_program(&cx, 0);
    let s = rp_hublink::State {
        there: true,
        playing: true,
        at: 30_000,
        long: 185_000,
        shuffle: false,
        repeat: 0,
        uri: "spotify:track:2Ab",
        name: "Song",
        by: "Band",
        album: "Album",
        cover: "https://i.scdn.co/image/ab67",
    };
    let mut l = [0u8; 512];
    let n = s.line(&mut l).unwrap();
    let mut body = std::vec::Vec::from(&b"P 255 30 162\nL "[..]);
    body.extend_from_slice(&l[..n]);
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, &body, &cx);
    assert!(p.lib.m.playing.is_some_and(|q| !q.held), "playing");
    // the next answer: the OS's player's line alone
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 255 31 167\n", &cx);
    assert_eq!(p.lib.m.song.n, Some(RADIO_SONG));
    assert!(
        p.lib.m.playing.is_some_and(|q| !q.held),
        "still playing between LegacySync's lines"
    );
    assert_eq!(
        p.lib.m.hub_song.get(),
        b"spotify:track:2Ab",
        "the same song"
    );
    // paused on the OS's side: held
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"H 255 32 172\n", &cx);
    assert!(p.lib.m.playing.is_some_and(|q| q.held), "held");
}

/// hub's, read as the card's songs' are, and a line says what it brought.
#[test]
fn spotify_s_song_has_its_length_and_says_what_came_with_it() {
    use crate::shared::RADIO_SONG;
    let ms = 1000;
    let cx = ctx_full(ms, Some(pics()), None);
    let mut p = music_program(&cx, 0);
    let s = rp_hublink::State {
        there: true,
        playing: true,
        at: 30_000,
        long: 185_000,
        shuffle: false,
        repeat: 0,
        uri: "spotify:track:2Ab",
        name: "Song",
        by: "Band",
        album: "Album",
        cover: "https://i.scdn.co/image/ab67",
    };
    let mut l = [0u8; 512];
    let n = s.line(&mut l).unwrap();
    let mut body = std::vec::Vec::from(&b"P 255 30 162\nL "[..]);
    body.extend_from_slice(&l[..n]);
    p.lib.hub_plays(&body, &cx);
    assert_eq!(p.lib.m.song.n, Some(RADIO_SONG));
    assert_eq!(p.view().song_total(RADIO_SONG), 185);
    let mut said = [0u8; 96];
    let k = rp_app::Program::log(&mut *p, &mut said);
    assert_eq!(&said[..k], b"Spotify's song, 185 s long, its cover named");
    // (what the page showed may follow, R689's marks: never the line again)
    let k = rp_app::Program::log(&mut *p, &mut said);
    assert!(k == 0 || said.starts_with(b"did "), "said once");
}

/// R977 (2026-12-22, today-0218): a song that follows on by itself is
/// named by Soloist before its cover is known, and LegacySync says the
/// same song again with the cover once it is. That second line asks for
/// the cover; it was taken as nothing new and the sleeve stayed empty.
#[test]
fn spotify_s_cover_named_late_is_asked_for() {
    use crate::shared::RADIO_SONG;
    let cx = ctx_full(1000, Some(pics()), None);
    let mut p = music_program(&cx, 0);
    let line = |cover: &'static str, album: &'static str| {
        let s = rp_hublink::State {
            there: true,
            playing: true,
            at: 4_000,
            long: 170_000,
            shuffle: false,
            repeat: 0,
            uri: "spotify:track:7Mh",
            name: "Mistletoe And Holly",
            by: "Garth Brooks",
            album,
            cover,
        };
        let mut l = [0u8; 512];
        let n = s.line(&mut l).unwrap();
        let mut body = std::vec::Vec::from(&b"P 255 30 162\nL "[..]);
        body.extend_from_slice(&l[..n]);
        body
    };
    // first said with no cover (Soloist's details are "when known")
    p.lib.hub_plays(&line("", ""), &cx);
    assert_eq!(p.lib.m.song.n, Some(RADIO_SONG));
    assert_eq!(p.lib.m.song.kind, b'-', "no cover to ask for yet");
    let mut said = [0u8; 96];
    let k = rp_app::Program::log(&mut *p, &mut said);
    assert_eq!(&said[..k], b"Spotify's song, 170 s long, no cover named");
    // the same song again, its cover and album known now
    let cover = "https://i.scdn.co/image/ab67616d00001e02";
    p.lib.hub_plays(&line(cover, "Christmas"), &cx);
    assert_eq!(p.lib.m.song.kind, b'J', "its cover to be asked for");
    assert_eq!(p.lib.cover_at.get(), cover.as_bytes());
    assert!(!p.lib.cover_told, "not asked yet: asked next");
    assert_eq!(p.lib.m.song.album.get(), b"Christmas");
    assert_eq!(
        p.lib.m.song.title.get(),
        b"Mistletoe And Holly",
        "the same song"
    );
    let k = rp_app::Program::log(&mut *p, &mut said);
    assert_eq!(&said[..k], b"Spotify's song: its cover named late (R977)");
    // said again with it: nothing more to do, the cover not asked twice
    p.lib.cover_told = true;
    p.lib.hub_plays(&line(cover, "Christmas"), &cx);
    assert!(p.lib.cover_told, "the ask under way left alone");
    // (what the page showed may follow, R689's marks: never the line again)
    let k = rp_app::Program::log(&mut *p, &mut said);
    assert!(k == 0 || said.starts_with(b"did "), "said once");
}

/// R923 (2026-12-20: the hero): a deck piece or the cover whose
/// picture is taken back while the program holds it (its warm copy's
/// pictures not all put back) is read again, never held as read with
/// nothing drawn; a piece refused for want of room is asked again, not
/// failed for good.
#[test]
fn the_decks_pictures_taken_back_are_read_again() {
    let mut p = music_app(&ctx(0));
    let pics = pics();
    let cx = ctx_full(5_000, Some(pics), None);
    give_art(&mut p.lib, &cx);
    assert!(p.lib.m.deck_ready());
    // two pieces and the cover gone behind the program's back
    let Thumb::Made(a) = p.lib.m.art[0] else {
        panic!()
    };
    let Thumb::Made(b) = p.lib.m.art[2] else {
        panic!()
    };
    pics.free(a);
    pics.free(b);
    let cover = pics.alloc(kit::MUSIC_SLEEVE, kit::MUSIC_SLEEVE).unwrap();
    p.lib.m.cover = Thumb::Made(cover);
    pics.free(cover);
    p.lib.heal(&cx);
    assert_eq!(p.lib.m.art[0], Thumb::No);
    assert_eq!(p.lib.m.art[2], Thumb::No);
    assert_eq!(p.lib.m.cover, Thumb::No);
    assert!(!p.lib.m.deck_ready(), "the deck waits for its pieces again");
    assert_eq!(p.lib.m.art_wanted(), Some(0), "and asks for them");
    assert_eq!(
        core::str::from_utf8(p.lib.m.said.get()).unwrap(),
        "the deck's pictures: 3 gone, read again (R923)"
    );
    // a piece refused for want of room: failed, then asked again a
    // second on (an old card's wrong size stays failed)
    let full: Vec<_> = core::iter::from_fn(|| {
        let (_, w, h, _) = super::ART[0];
        pics.alloc_exact(w, h)
    })
    .collect();
    let (_, w, h, _) = super::ART[0];
    p.lib.asking = Some(Ask::Art(0));
    p.lib
        .net_answer(true, &vec![0u8; usize::from(w) * usize::from(h) * 4], &cx);
    assert_eq!(p.lib.m.art[0], Thumb::Failed);
    for f in full {
        pics.free(f);
    }
    p.lib.heal(&ctx_full(5_500, Some(pics), None));
    assert_eq!(p.lib.m.art[0], Thumb::Failed, "a second apart");
    p.lib.heal(&ctx_full(6_000, Some(pics), None));
    assert_eq!(p.lib.m.art[0], Thumb::No, "asked again");
    p.lib.asking = Some(Ask::Art(2));
    p.lib.net_answer(true, &[0u8; 8], &cx);
    assert_eq!(p.lib.m.art[2], Thumb::Failed);
    p.lib.heal(&ctx_full(7_000, Some(pics), None));
    assert_eq!(
        p.lib.m.art[2],
        Thumb::Failed,
        "a wrong-sized file stays failed"
    );
}

/// R1089 (the emulator's station, 2026-12-24: the dock's keys with no room,
/// and a cover that couldn't be had searched for again every second, 27
/// times in half a minute): a picture with no room is not read again until
/// there is a slot for it, and what failed for another reason stays failed.
#[test]
fn a_picture_with_no_room_never_asks_for_the_others_again() {
    let mut p = music_app(&ctx(0));
    let pics = pics();
    let at = |ms| ctx_full(ms, Some(pics), None);
    give_art(&mut p.lib, &at(1_000));
    let k = super::DOCK_GO;
    let (_, w, h, _) = super::ART[k];
    if let Thumb::Made(a) = p.lib.m.art[k] {
        pics.free(a);
    }
    let full: Vec<_> = core::iter::from_fn(|| pics.alloc_exact(w, h)).collect();
    let file = vec![0u8; usize::from(w) * usize::from(h) * 4];
    p.lib.asking = Some(Ask::Art(k as u8));
    p.lib.net_answer(true, &file, &at(1_000));
    assert_eq!(p.lib.m.art[k], Thumb::Failed);
    assert_eq!(
        core::str::from_utf8(p.lib.m.said.get()).unwrap(),
        "the deck's piece MUSQP: no room for it yet (R923)"
    );
    p.lib.m.cover = Thumb::Failed;
    for s in 2..30 {
        p.lib.heal(&at(s * 1_000));
        assert_eq!(p.lib.m.art[k], Thumb::Failed, "not read again at {s} s");
        assert_eq!(p.lib.m.cover, Thumb::Failed, "the cover left at {s} s");
    }
    full.into_iter().for_each(|f| pics.free(f));
    p.lib.heal(&at(30_000));
    assert_eq!(p.lib.m.art[k], Thumb::No, "room: asked again");
    assert_eq!(p.lib.m.cover, Thumb::Failed);
}

/// R1089 (the emulator's screens, 2026-12-24: the bar's Pause a word, its
/// record missing): with every 48 px slot Home's, Music's own two icons
/// never take the dock's.
#[test]
fn musics_icons_never_take_the_docks_places() {
    let pics = pics();
    let icon = super::ICON;
    let _homes: Vec<_> = core::iter::from_fn(|| pics.alloc_exact(icon, icon)).collect();
    let mut p = Box::new(MusicApp::new(System::DEFAULT));
    for ms in 0..200u32 {
        let cx = ctx_full(ms * 20, Some(pics), None);
        draw_in(&mut p, &cx);
        let Some(a) = p.player_ask().or_else(|| p.card_ask()) else {
            continue;
        };
        let stem = a.arg.get();
        match (a.what, super::ART.iter().find(|t| t.0 == stem)) {
            (b"CARDPACK", Some(&(_, w, h, _))) => {
                let file = vec![1u8; usize::from(w) * usize::from(h) * 4];
                p.net_answer(true, &file, &cx)
            }
            (b"CARDPACK", None) => {
                let file = vec![1u8; usize::from(icon) * usize::from(icon) * 4 * super::ICONS];
                p.net_answer(true, &file, &cx)
            }
            (b"CARDPLAY", _) => p.net_answer(true, b"H 0 0 0", &cx),
            (b"CARDFILES", _) => p.net_answer(true, b"0|one.mp3\n", &cx),
            _ => p.net_answer(false, b"", &cx),
        };
    }
    for (k, a) in p.lib.m.art.iter().enumerate() {
        assert!(matches!(a, Thumb::Made(_)), "piece {k}: {a:?}");
    }
    assert_eq!(p.lib.icons.iter().flatten().count(), 2, "and its icons");
}

/// R874, R915: a Spotify list asked, read or failed says so in the card
/// log, with why (the searches failed and no run's log said why).
#[test]
fn spotifys_lists_say_what_became_of_them() {
    use crate::cloud::{Cloud, Hub};
    let mut c = Cloud::new();
    c.answer(Hub::Page, true, b"1", 0);
    assert_eq!(c.said.get(), b"Spotify's Liked Songs: asked of LegacySync");
    // refused twice (the second after opening again): not read, and why
    c.answer(Hub::Page, false, b"", 10);
    c.answer(Hub::Page, false, b"", 20);
    assert_eq!(
        c.said.get(),
        b"Spotify's Liked Songs: not read: Your PC can't be reached"
    );
    c.answer(Hub::Taken, true, b"!Spotify isn't signed in", 30);
    assert_eq!(
        c.said.get(),
        b"Spotify's Liked Songs: not read: Spotify isn't signed in"
    );
}

/// R944 (2026-12-21; today-0189: Spotify's cover wait ran on into the
/// card song and failed its cover 30 s later): a card song ends the
/// stream's cover wait, and its own cover is left to be asked.
#[test]
fn a_card_song_after_spotify_gets_its_own_cover() {
    use crate::shared::RADIO_SONG;
    let cx = ctx_full(1000, Some(pics()), None);
    let mut p = music_program(&cx, 0);
    let s = rp_hublink::State {
        there: true,
        playing: true,
        at: 30_000,
        long: 185_000,
        shuffle: false,
        repeat: 0,
        uri: "spotify:track:2Ab",
        name: "Song",
        by: "Band",
        album: "Album",
        cover: "https://i.scdn.co/image/ab67",
    };
    let mut l = [0u8; 512];
    let n = s.line(&mut l).unwrap();
    let mut body = std::vec::Vec::from(&b"P 255 30 162\nL "[..]);
    body.extend_from_slice(&l[..n]);
    p.lib.hub_plays(&body, &cx);
    assert_eq!(p.lib.m.song.n, Some(RADIO_SONG));
    // the stream's cover asked of LegacySync, on its way
    p.lib.cover_told = true;
    p.lib.ticked(1000);
    assert!(p.lib.cover_waits());
    // a card song starts
    p.lib.asking = Some(Ask::Song(0));
    p.lib.net_answer(true, b"Title\nArtist\nAlbum\n", &cx);
    assert!(
        !p.lib.cover_waits(),
        "the stream's wait ended with its song"
    );
    p.lib.ticked(40_000);
    assert_eq!(
        p.lib.m.cover,
        Thumb::No,
        "the card song's cover still to be asked, never failed"
    );
}

/// R1014 (2026-12-23 photo: a station playing with an empty sleeve; run
/// today-0240: a card song still playing as the station was tuned, its
/// words read again over the station's, and the sleeve's 45 pieces let go
/// as): the station tuned keeps the deck and its sleeve, the card song's
/// words never asked over it.
#[test]
fn a_station_tuned_over_a_card_song_keeps_its_sleeve() {
    let mut ms = 1000;
    let mut p = music_program(&ctx(ms), 0);
    let mut pc = Pc {
        card: Some(0),
        ..Pc::default()
    };
    p.cloud.dock(true, Pc::LINK.as_bytes());
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 0 3 10\n", &ctx(ms));
    assert!(p.lib.m.playing.is_some(), "the card song plays");
    open_menu(&mut p);
    let r = rp_app::menu::Menu::row(7, 5);
    tap(&mut p, r.x + 20, r.y + 20);
    pc.run(&mut p, &mut ms, 10);
    pc.asked.clear();
    key(&mut p, Key::Right);
    pc.run(&mut p, &mut ms, 34);
    let cover = pc
        .asked
        .iter()
        .position(|a| a == "CARDHUB ask cover logo:y2")
        .expect("the sleeve asked");
    let radio = pc
        .asked
        .iter()
        .position(|a| a.starts_with("CARDRADIO "))
        .expect("the station played");
    assert!(
        !pc.asked[cover.min(radio)..]
            .iter()
            .any(|a| a.starts_with("CARDSONG")),
        "the card song's words read over the station's: {:?}",
        pc.asked
    );
    assert_eq!(
        p.lib.m.song.n,
        Some(RADIO_SONG),
        "{:?} {:?}",
        pc.asked,
        p.lib.m.tune.step
    );
    assert_ne!(p.lib.m.cover, Thumb::No, "{:?}", pc.asked);
    assert!(!p.lib.m.said.get().starts_with(b"Spotify's cover: in after"));
}

/// R1059 (found on the preview, 2026-12-24: the hero drawn at two moments was
/// the same picture): stepped as the shell steps a program, only while it
/// answers Animate or Wait. A station playing as Music opens, its deck's
/// pictures not in yet at the first tick: the record comes out, its bars
/// follow the sound, and it goes on by itself.
#[test]
fn a_station_keeps_its_hero_moving_by_itself() {
    let pool = pics();
    let lev = |ms| Ctx {
        levels: Some(0x5555_5555),
        ..ctx_full(ms, Some(pool), None)
    };
    let mut p = music_program(&lev(900), 0);
    p.lib.m.playing = None;
    p.lib.m.station = crate::shared::station_of(
        b"P 255 12 0 00000000 0 0 0\nR p Groove FM\tThe Artist - The Song\n",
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

/// R1059 (2026-12-24: the hero; today-0267's own lines: `station on the
/// deck: c>p, a song playing too`): the player's real answer while a
/// station plays (`P 255 ...` and the station's `R p` line) brings the
/// record out and turns it on the hero.
#[test]
fn a_playing_station_turns_the_record_on_the_hero() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_program(&cx, 0);
    give_art(&mut p.lib, &cx);
    // today-0267: a card song (6) still playing as the station is tuned
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(
        true,
        b"P 6 21 300 11111111 0 0 60\nQ 0 06\nV 40\n",
        &ctx(900),
    );
    assert_eq!(p.lib.m.playing.map(|q| q.n), Some(6));
    p.lib.m.song.n = Some(RADIO_SONG);
    let body = b"P 255 12 0 35a7c2e1 0 0 0\nQ 0 \nR p Groove FM\tThe Artist - The Song\nV 40\n";
    let mut ms = 1000;
    let mut turned = 0;
    for _ in 0..60 {
        p.lib.asking = Some(Ask::Player(Want::State));
        p.net_answer(true, body, &ctx(ms));
        ms += 50;
        let r = p.event(Event::Tick, &ctx(ms));
        if matches!(r, Reply::Animate) {
            turned += 1;
        }
    }
    assert_eq!(
        p.lib.m.deck_playing().map(|q| q.n),
        Some(RADIO_SONG),
        "the station on the deck, not the card song before it"
    );
    assert_eq!(p.lib.m.out, 100, "the record out of its sleeve");
    assert!(turned > 50, "the record turns every tick: {turned} of 60");
}

/// What the hero shows that moves: its label's pixels as the frame has
/// them, and its meters' heights.
fn hero_seen(m: &super::music_app::Music, f: &Frame, pool: &Pics<'static>) -> (Vec<u32>, Vec<u16>) {
    let label = m.label.expect("the label made").0;
    assert!(
        f.cmds()
            .any(|c| matches!(c, Cmd::Pic { pic, .. } if *pic == label)),
        "the label on the hero"
    );
    let px = pool.read(label, <[u32]>::to_vec).unwrap();
    let (right, floor) = (super::shared::MARGIN + super::shared::WIDE - 16, 102 + 90);
    let bars = f
        .cmds()
        .filter_map(|c| match c {
            Cmd::Fill { r, .. } if r.w == 10 && r.x >= right - 112 && r.h < floor => Some(r.h),
            _ => None,
        })
        .collect();
    (px, bars)
}

/// R1059 (2026-12-24, kit 11): the test above counts the ticks, and passed
/// while nothing on the glass moved: the label was one flat color and the
/// meters were never drawn for a station. This one looks at what the hero
/// shows: with no cover and with one, its label's pixels differ from one
/// moment to the next and its eight bars follow the sound.
#[test]
fn a_station_on_the_hero_is_seen_to_move() {
    for covered in [false, true] {
        let pool = pics();
        let mut ms = 1000;
        let lev = move |ms, levels| Ctx {
            levels: Some(levels),
            ..ctx_full(ms, Some(pool), None)
        };
        let mut p = music_program(&lev(ms, 0), 0);
        give_art(&mut p.lib, &lev(ms, 0));
        p.lib.m.song.n = Some(RADIO_SONG);
        p.lib.asking = Some(Ask::Player(Want::State));
        p.net_answer(
            true,
            b"P 255 12 0 00000000 0 0 0\nQ 0 \nR p Groove FM\tThe Artist - The Song\nV 40\n",
            &lev(ms, 0),
        );
        if covered {
            let side = rp_app::kit::MUSIC_SLEEVE;
            let c = pool.alloc_exact(side / 2, side).unwrap();
            pool.write(c, |px| {
                for (i, w) in px.iter_mut().enumerate() {
                    *w = (i as u32).wrapping_mul(0x9E37_79B9);
                }
            });
            p.lib.m.cover = Thumb::Made(c);
            p.lib.m.song_art = true;
        }
        let mut seen = Vec::new();
        for (k, levels) in [0x1111_1111, 0xCCCC_CCCC, 0x4444_4444]
            .into_iter()
            .enumerate()
        {
            for _ in 0..(if k == 0 { 60 } else { 9 }) {
                ms += 50;
                p.event(Event::Tick, &lev(ms, levels));
            }
            let f = draw_in(&mut p, &lev(ms, levels));
            assert!(!f.overflowed(), "{} commands", f.cmds().count());
            seen.push(hero_seen(&p.lib.m, &f, pool));
        }
        for w in seen.windows(2) {
            let moved = w[0].0.iter().zip(&w[1].0).filter(|(a, b)| a != b).count();
            assert!(
                moved > 800,
                "covered {covered}: {moved} of the label's pixels moved"
            );
            assert_eq!((w[0].1.len(), w[1].1.len()), (8, 8), "eight bars");
            assert_ne!(
                w[0].1, w[1].1,
                "covered {covered}: the bars follow the sound"
            );
        }
    }
}

/// 2026-12-24, kit 11: the bar's cover: the dial turned from one station
/// to the next, at every step until it plays the bar has a station, never
/// the card song kept to play again; so too from a card song to the first
/// station, once it is picked.
#[test]
fn the_dial_turned_never_brings_a_card_song_back() {
    for first in [false, true] {
        let mut ms = 1000;
        let pool = pics();
        let full = move |ms| ctx_full(ms, Some(pool), None);
        let mut p = music_program(&full(ms), 0);
        give_art(&mut p.lib, &full(ms));
        let mut pc = Pc {
            card: Some(6),
            ..Pc::default()
        };
        pc.run_in(&mut p, &mut ms, 20, &full, true);
        let card = p.lib.m.lib.songs[6].title.get().to_vec();
        let len = p.lib.m.lib.songs[6].secs;
        p.lib.m.resume = Some((6, 10, len));
        pc.card = None;
        p.lib.m.stations[0] = Text::of(b"http://a.example/1\tFirst FM\tLo-fi, Japan\t128K MP3\t");
        p.lib.m.stations[1] = Text::of(b"http://a.example/2\tSecond FM\tJazz, Japan\t128K MP3\t");
        if !first {
            pc.radio_title = "Weezer - Buddy Holly".into();
            pc.run_in(&mut p, &mut ms, 40, &full, true);
            assert!(p.lib.m.station.is_some());
        } else {
            pc.run_in(&mut p, &mut ms, 40, &full, true);
            assert!(p.lib.m.cued().is_some(), "the card song at rest");
        }
        p.lib.m.detail = Some(super::music_app::Detail::Radio);
        // the dial turned, and the player lets the old station go
        let now = p.lib.m.tune.now;
        p.lib.m.tune.set(crate::tuner::Band::Saved, 1);
        p.lib.m.tune.turned = Some(now.wrapping_sub(crate::tuner::SETTLE_MS));
        pc.radio_title = "".into();
        let mut played = false;
        for _ in 0..60 {
            pc.run_in(&mut p, &mut ms, 1, &full, true);
            if !p.lib.m.tuning() {
                played = true;
                break;
            }
            let t = texts(&draw_in(&mut p, &full(ms)));
            assert!(
                !t.contains(&card),
                "first {first}: the card song back: {t:?}"
            );
            assert!(p.lib.m.cued().is_none(), "first {first}: cued while tuning");
            assert!(
                p.lib.m.station.is_some(),
                "first {first}: a station on the bar"
            );
        }
        assert!(played, "the next station asked for: {:?}", pc.asked);
        assert_eq!(p.lib.m.url.get(), b"http://a.example/2");
    }
}

/// R1051 (2026-12-24, and fast): a station's song, as its title says it,
/// has its own cover found by the X51v (no LegacySync), on the hero in a
/// few steps; the next song's swaps in with the picture before kept on
/// the hero until it does.
#[test]
fn a_stations_song_has_its_cover_on_the_hero_without_legacysync() {
    let mut ms = 1000;
    let pool = pics();
    let full = move |ms| ctx_full(ms, Some(pool), None);
    let mut p = music_program(&full(ms), 0);
    give_art(&mut p.lib, &full(ms));
    let mut pc = Pc::default();
    pc.run_in(&mut p, &mut ms, 10, &full, true);
    // tuned, and its sleeve not found (LegacySync absent)
    p.lib.m.song.n = Some(RADIO_SONG);
    p.lib.m.cover = Thumb::Failed;
    p.lib.m.station = crate::shared::station_of(b"P 255 0 0 00000000 0 0 0\nR c\n");
    pc.radio_title = "Daft Punk - Get Lucky".into();
    pc.run_in(&mut p, &mut ms, 40, &full, true);
    assert!(
        pc.asked
            .iter()
            .any(|a| a == "CARDHUB ask cover song:Daft Punk\tGet Lucky"),
        "{:?}",
        pc.asked
    );
    assert!(!pc.open, "LegacySync never opened");
    let Thumb::Made(first) = p.lib.m.cover else {
        panic!("the song's cover on the hero: {:?}", p.lib.m.cover)
    };
    assert!(p.lib.m.deck_playing().is_some(), "the record turning");
    // the next song: the picture before stays until its own is in
    pc.radio_title = "Coldplay - Yellow".into();
    let mut kept = true;
    for _ in 0..40 {
        pc.run_in(&mut p, &mut ms, 1, &full, true);
        kept &= matches!(p.lib.m.cover, Thumb::Made(_));
    }
    assert!(kept, "never an empty sleeve between songs");
    assert!(
        pc.asked
            .iter()
            .any(|a| a == "CARDHUB ask cover song:Coldplay\tYellow")
    );
    let Thumb::Made(second) = p.lib.m.cover else {
        panic!("the next song's cover: {:?}", p.lib.m.cover)
    };
    assert!(!p.lib.song_swap, "the new song's picture in");
    assert!(
        pc.asked
            .iter()
            .filter(|a| a.starts_with("CARDHUB take"))
            .count()
            >= 2,
        "each song's picture read: {:?}",
        pc.asked
    );
    assert!(
        pool.is_live(second),
        "the hero's new picture is held, never freed"
    );
    // (`first == second` passed here too, and hid that the store's one slot
    // was still the old cover's, so no song's cover ever took over)
    assert_ne!(first, second, "its own picture, not the one before");
    assert!(!pool.is_live(first), "the picture before let go");
}

/// R1050: with no LegacySync a station tuned plays at once, never waiting
/// for its sleeve, and its logo, found by the X51v itself, comes beside it;
/// a song's own cover takes the hero over; a song that has none has the
/// logo, never the song before's picture and never a bare sleeve.
#[test]
fn a_station_has_its_logo_without_legacysync_and_never_waits_for_it() {
    for logo in [SHARP, b"" as &[u8]] {
        let mut ms = 1000;
        let pool = pics();
        let full = move |ms| ctx_full(ms, Some(pool), None);
        let mut p = music_program(&full(ms), 0);
        give_art(&mut p.lib, &full(ms));
        let mut pc = Pc {
            logo,
            ..Pc::default()
        };
        pc.run_in(&mut p, &mut ms, 10, &full, true);
        p.lib.m.stations[0] =
            Text::of(b"http://a.example/1\tFirst FM\tLo-fi, Japan\t128K MP3\tradio:ab-1");
        p.lib.m.detail = Some(super::music_app::Detail::Radio);
        let now = p.lib.m.tune.now;
        p.lib.m.tune.set(crate::tuner::Band::Saved, 0);
        p.lib.m.tune.turned = Some(now.wrapping_sub(crate::tuner::SETTLE_MS));
        pc.asked.clear();
        pc.run_in(&mut p, &mut ms, 40, &full, true);
        let at = |w: &str| pc.asked.iter().position(|a| a.starts_with(w));
        let play = at("CARDRADIO http://a.example/1").expect("played");
        let ask = at("CARDHUB ask cover logo:ab-1").expect("its logo asked for");
        let taken = at("CARDHUB take").expect("and read");
        assert!(play < taken, "played before its logo is in: {:?}", pc.asked);
        assert!(ask < taken);
        assert!(at("CARDHUB ask cover radio:").is_none(), "{:?}", pc.asked);
        assert!(!pc.open, "LegacySync never opened");
        // (the card's name for it, the Radio widget's too: `logo::kept_as`)
        let kept = pc.asked.iter().any(|a| a.contains("x00c1f79a49d31121"));
        assert!(kept, "{:?}", pc.asked);
        let made = |p: &MusicApp| matches!(p.lib.m.cover, Thumb::Made(_));
        assert_eq!(made(&p), !logo.is_empty(), "{:?}", p.lib.m.cover);
        assert!(!p.lib.m.song_art);
        // a song with a cover, one with none, and the first again
        p.lib.m.station = crate::shared::station_of(b"P 255 0 0 00000000 0 0 0\nR c\n");
        for (song, cover) in [
            ("One Band - First", b"" as &[u8]),
            ("Two Band - Second", SHARP),
            ("Three Band - Third", b""),
            ("Four Band - Fourth", TINY),
            ("Five Band - Fifth", SHARP),
        ] {
            pc.radio_title = song.into();
            pc.song_cover = Some(cover);
            pc.run_in(&mut p, &mut ms, 80, &full, true);
            let own = cover == SHARP;
            assert_eq!(made(&p), own || !logo.is_empty(), "{song}");
            assert_eq!(p.lib.m.song_art && made(&p), own, "{song}");
        }
    }
}

/// 2026-12-24, kit 11: a small picture blown up, a tiny file, and a cover
/// that isn't there each give the station's made sleeve, never the song
/// before's cover; the next good one is shown.
#[test]
fn a_poor_radio_cover_gives_the_made_sleeve() {
    for poor in [BLOWN_UP, TINY, IN_PASSES, b"" as &[u8]] {
        let mut ms = 1000;
        let pool = pics();
        let full = move |ms| ctx_full(ms, Some(pool), None);
        let mut p = music_program(&full(ms), 0);
        give_art(&mut p.lib, &full(ms));
        let mut pc = Pc::default();
        pc.run_in(&mut p, &mut ms, 10, &full, true);
        p.lib.m.song.n = Some(RADIO_SONG);
        p.lib.m.cover = Thumb::Failed;
        p.lib.m.station = crate::shared::station_of(b"P 255 0 0 00000000 0 0 0\nR c\n");
        for (song, picture) in [
            ("One Band - First", SHARP),
            ("Two Band - Second", poor),
            ("Three Band - Third", SHARP),
        ] {
            pc.radio_title = song.into();
            pc.song_cover = Some(picture);
            pc.run_in(&mut p, &mut ms, 60, &full, true);
            let made = matches!(p.lib.m.cover, Thumb::Made(_));
            assert_eq!(
                made,
                picture == SHARP,
                "{song}, {} bytes: {:?}",
                picture.len(),
                p.lib.m.cover
            );
            // (its name along the foot of the made sleeve, nowhere else)
            let named = texts(&draw_in(&mut p, &full(ms)))
                .iter()
                .any(|t| t == b"Groove FM");
            assert_eq!(named, !made, "{song}: the station's sleeve");
        }
    }
}

/// R1051 (today-0268: the first station played with "another's words",
/// a card song's still held, so its song's cover was never asked for and
/// the record turned a blank label): a station tuned anywhere, over a
/// card song's words, takes the deck's words, and its song's cover is
/// found and shown (never hidden as a sleeve of another station's).
#[test]
fn a_station_tuned_over_a_card_songs_words_still_has_its_songs_cover() {
    let mut ms = 1000;
    let pool = pics();
    let full = move |ms| ctx_full(ms, Some(pool), None);
    let mut p = music_program(&full(ms), 0);
    give_art(&mut p.lib, &full(ms));
    let mut pc = Pc {
        card: Some(6),
        ..Pc::default()
    };
    pc.run_in(&mut p, &mut ms, 20, &full, true);
    assert_eq!(p.lib.m.song.n, Some(6), "the card song's words held");
    // a station started elsewhere (not this app's dial)
    pc.card = None;
    pc.radio_title = "Daft Punk - Get Lucky".into();
    pc.run_in(&mut p, &mut ms, 60, &full, true);
    assert_eq!(
        p.lib.m.song.n,
        Some(RADIO_SONG),
        "the station's words now: {:?} {:?} {:?}",
        p.lib.m.station.map(|s| s.phase),
        p.lib.m.playing,
        pc.asked.iter().rev().take(8).collect::<std::vec::Vec<_>>()
    );
    assert!(
        pc.asked
            .iter()
            .any(|a| a == "CARDHUB ask cover song:Daft Punk\tGet Lucky"),
        "{:?}",
        pc.asked
    );
    assert!(
        matches!(p.lib.m.cover, Thumb::Made(_)),
        "{:?}",
        p.lib.m.cover
    );
    assert!(p.lib.m.song_art, "shown as the song's own, never hidden");
    assert!(
        p.lib.m.deck_playing().is_some_and(|d| !d.held),
        "the record turning"
    );
}

/// R1051 (2026-12-24, Search Spotify on the dock showing): with a station
/// of the X51v's own playing, Spotify's page stops the station and opens
/// LegacySync, its list read.
#[test]
fn spotify_stops_a_playing_station_and_opens() {
    let mut ms = 1000;
    let pool = pics();
    let full = move |ms| ctx_full(ms, Some(pool), None);
    let mut p = music_program(&full(ms), 0);
    give_art(&mut p.lib, &full(ms));
    let mut pc = Pc::default();
    pc.run_in(&mut p, &mut ms, 10, &full, true);
    p.lib.m.song.n = Some(RADIO_SONG);
    p.lib.m.station = crate::shared::station_of(b"P 255 0 0 00000000 0 0 0\nR c\n");
    pc.radio_title = "Daft Punk - Get Lucky".into();
    pc.run_in(&mut p, &mut ms, 30, &full, true);
    assert!(p.lib.station_holds_link(), "the station plays");
    // Search Spotify, as the photo: songs named road
    p.view().app_tab(Tab::Lists);
    p.cloud.search(b"road");
    pc.run_in(&mut p, &mut ms, 60, &full, true);
    let at = |w: &str| pc.asked.iter().position(|a| a.starts_with(w));
    let stop = at("CARDPLAY stop").unwrap_or_else(|| {
        panic!(
            "the station stopped: {:?} cloud {:?} link {:?}",
            pc.asked,
            p.cloud.load,
            p.cloud.link.get().len()
        )
    });
    let opened = pc
        .asked
        .iter()
        .rposition(|a| a.starts_with("CARDHUB open https://"))
        .expect("LegacySync opened");
    assert!(stop < opened, "{:?}", pc.asked);
    assert!(pc.open, "LegacySync's connection open");
    assert!(pc.radio_title.is_empty(), "the radio gave way");
    assert!(
        pc.asked
            .iter()
            .any(|a| a.starts_with("CARDHUB ask page l=")),
        "Spotify's list asked: {:?}",
        pc.asked
    );
    assert!(
        !p.cloud.why.get().starts_with(b"Your PC"),
        "no refusal shown"
    );
}

/// Finding 47: a song with no `.lrc` whose lyrics are looked for online is
/// asked again until they are in, a second apart, or with no network 20 s,
/// then twice as long each time;
/// nobody's: never again.
#[test]
fn lyrics_looked_for_online_are_asked_again_until_they_come() {
    let mut ms = 1_000;
    let cx = |ms| ctx_full(ms, Some(pics()), None);
    let mut p = music_app(&cx(ms));
    give_art(&mut p.lib, &cx(ms));
    p.lib.asking = Some(Ask::Player(Want::State));
    let state = b"P 2 3 10 00000000 1 2 70\nQ 0 02000305070901\n";
    p.net_answer(true, state, &cx(ms));
    // What the OS says of them, a clock's step of 100 ms each: when asked.
    let mut run = |p: &mut MusicApp, steps: u32, ok: bool, said: &[u8]| {
        let mut at = Vec::new();
        for _ in 0..steps {
            ms += 100;
            p.event(Event::Tick, &cx(ms));
            while let Some((what, _)) = card(p) {
                match &what[..] {
                    b"CARDLYRICS" => {
                        at.push(ms);
                        p.net_answer(ok, said, &cx(ms));
                    }
                    b"CARDSONG" => _ = p.net_answer(true, b"A\nB\nC\n0 - -\n", &cx(ms)),
                    b"CARDPLAY" => _ = p.net_answer(true, state, &cx(ms)),
                    _ => _ = p.net_answer(false, b"", &cx(ms)),
                }
            }
        }
        at
    };
    let at = run(&mut p, 40, false, b"looking");
    assert!((3..=4).contains(&at.len()), "{at:?}");
    assert!(p.lib.m.lyrics.looking);
    let at = run(&mut p, 300, false, b"away");
    assert!((2..=3).contains(&at.len()), "{at:?}");
    assert!(!p.lib.m.lyrics.looking);
    // (the second wait with no network is 40 s)
    let at = run(&mut p, 450, true, b"[00:01.00]here\n");
    assert_eq!((at.len(), p.lib.m.lyrics.count()), (1, 1));
}

/// Finding 47's switch: off, the card alone is asked, and the song playing
/// is asked for again as it is changed.
#[test]
fn lyrics_are_looked_for_online_only_with_the_switch_on() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_app(&cx);
    give_art(&mut p.lib, &cx);
    p.lib.asking = Some(Ask::Player(Want::State));
    let state = b"P 2 3 10 00000000 1 2 70\nQ 0 02000305070901\n";
    p.net_answer(true, state, &cx);
    let n = p.lib.m.playing.unwrap().n;
    let row = crate::music_app::SET_LYRICS;
    for (off, want) in [(1, format!("{n}")), (0, format!("{n} online"))] {
        p.show_settings();
        draw_in(&mut p, &cx);
        // the last row, which the D-pad brings into view
        for _ in 0..=row {
            p.event(Event::Key(Key::Down), &cx);
        }
        draw_in(&mut p, &cx);
        p.event(Event::Key(Key::Enter), &cx);
        assert_eq!(p.lib.m.mprefs[row], off);
        let mut asked = Vec::new();
        for _ in 0..12 {
            let Some((what, arg)) = card(&mut p) else {
                break;
            };
            if what == b"CARDLYRICS" {
                asked.push(String::from_utf8(arg).unwrap());
            }
            p.net_answer(true, if what == b"CARDPLAY" { state } else { b"" }, &cx);
        }
        assert_eq!(asked, [want]);
    }
}

/// Finding 28 (today-0303, 6,231 s: undocked, on home Wi-Fi, LegacySync
/// linked): a station tuned after a Spotify song kept that song's name on
/// the deck, so it never gave way, and each of Spotify's pages said the PC
/// couldn't be reached.
#[test]
fn a_station_after_a_spotify_song_still_gives_way_to_spotify() {
    let mut ms = 1000;
    let pool = pics();
    let full = move |ms| ctx_full(ms, Some(pool), None);
    let mut p = music_program(&full(ms), 0);
    give_art(&mut p.lib, &full(ms));
    let mut pc = Pc {
        plays: "spotify:track:s1".into(),
        ..Pc::default()
    };
    pc.run_in(&mut p, &mut ms, 30, &full, true);
    assert_eq!(p.lib.m.hub_song.get(), b"spotify:track:s1");
    // a station's address played, Spotify's sound over
    p.lib.m.url = Text::of(b"http://jazz.example:8000/live");
    p.lib.m.radio_go = true;
    pc.radio_title = "Daft Punk - Get Lucky".into();
    pc.run_in(&mut p, &mut ms, 30, &full, true);
    assert!(p.lib.station_holds_link(), "the station has the connection");
    assert!(
        pc.asked
            .iter()
            .any(|a| a == "CARDHUB ask cover song:Daft Punk\tGet Lucky"),
        "its song's own cover: {:?}",
        pc.asked
    );
    // Spotify's search: the station stops and the page is read
    p.view().app_tab(Tab::Lists);
    p.cloud.search(b"road");
    pc.run_in(&mut p, &mut ms, 60, &full, true);
    assert!(pc.radio_title.is_empty(), "the radio gave way");
    assert!(pc.open && !p.cloud.why.get().starts_with(b"Your PC"));
}

/// R1062 (a community ask the user brought, 2026-12-24: synced lyrics
/// from the `.lrc` beside a song, as LCG Jukebox reads them): the song
/// playing asks for its lyrics once after its words; with them, the deck
/// offers them, Now Playing still whole on its page; their page shows
/// the line the song is at, the next coming on its own time.
#[test]
fn a_songs_lrc_is_asked_once_and_its_line_follows_the_song() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_app(&cx);
    give_art(&mut p.lib, &cx);
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 2 3 10 00000000 1 2 70\nQ 0 02000305070901\n", &cx);
    let n = p.lib.m.playing.unwrap().n;
    let mut asked = Vec::new();
    for _ in 0..12 {
        let Some((what, arg)) = card(&mut p) else {
            break;
        };
        asked.push(what.clone());
        let body: &[u8] = match &what[..] {
            b"CARDSONG" => b"Starman\nBowie\nZiggy\n0 - -\n",
            b"CARDLYRICS" => {
                assert_eq!(arg, format!("{n} online").into_bytes());
                b"[00:01.00]Didn't know what time it was\n[00:05.00]the lights were low\n"
            }
            _ => b"",
        };
        p.net_answer(true, body, &cx);
    }
    let k = |w: &[u8]| asked.iter().filter(|a| a[..] == *w).count();
    assert_eq!((k(b"CARDSONG"), k(b"CARDLYRICS")), (1, 1), "{asked:?}");
    assert_eq!(p.lib.m.lyrics.count(), 2);
    // the deck offers them; the page still whole
    let f = draw_in(&mut p, &cx);
    assert!(texts(&f).contains(&b"LYRICS".to_vec()), "{:?}", texts(&f));
    assert!(p.s.tall <= super::shared::NOW_VIEW.h);
    let k = p
        .spot(Spot::Music(Target::Lyrics))
        .expect("the deck's LYRICS key");
    assert!(k.bottom() <= super::shared::NOW_VIEW.bottom());
    p.view().act(Spot::Music(Target::Lyrics));
    assert_eq!(p.lib.m.detail, Some(super::music_app::Detail::Lyrics));
    // at 3 s: the first line sung, the second coming
    let mut at = p.lib.m.playing.unwrap();
    (at.secs, at.ms, at.part, at.held) = (3, 3_000, 66, true);
    p.lib.m.playing = Some(at);
    let f = draw_in(&mut p, &cx);
    let t = texts(&f);
    assert!(
        t.contains(&b"Didn't know what time it was".to_vec()),
        "{t:?}"
    );
    assert!(t.contains(&b"the lights were low".to_vec()), "{t:?}");
    assert!(!f.overflowed());
    let lit = f.cmds().any(|c| {
        matches!(*c, Cmd::Text { text, color, .. }
            if color >> 24 == 0xFF && f.text_of(text) == b"Didn't know what time it was")
    });
    assert!(lit, "opened with its line lit");
    assert_eq!(p.lib.m.lyrics.shown, Some(0));
    // playing on: the next line due at 5 s asks for its frame then
    at.held = false;
    p.lib.m.playing = Some(at);
    p.lib.m.placed_at = 0;
    p.lib.m.lyrics.moved = 0;
    let quiet = ctx_full(1_000, Some(pics()), None);
    draw_in(&mut p, &quiet);
    p.lib.m.lyrics.moved = 0;
    assert!(p.quick(), "it rolls by the clock");
    // a song whose first note is still on its way: its place waits for it
    let wait = super::shared::wait_of;
    assert_eq!(wait(b"P 1 0 0 00000000 0 0 200 0 743\nQ 0 01\n"), 743);
    assert_eq!(wait(b"P 1 0 0 00000000 0 0 200 64\nQ 0 01\n"), 0);
    let first = super::shared::Playing { ms: 0, ..at };
    p.lib.m.placed_at = 1_743;
    assert_eq!(p.lib.m.sung_ms(first, 1_000), 0);
    assert_eq!(p.lib.m.sung_ms(first, 1_843), 100);
    p.lib.m.placed_at = 0;
    assert!(!p.lib.m.lyrics_due(1_016), "not a pixel on yet: no frame");
    assert!(p.lib.m.lyrics_due(1_190), "rolling between lines");
    (at.secs, at.ms) = (4, 4_000);
    p.lib.m.playing = Some(at);
    assert!(
        p.lib.m.lyrics_due(1_200),
        "4 s + 1.2 s: the second line's time"
    );
    draw_in(&mut p, &ctx_full(1_200, Some(pics()), None));
    assert_eq!(p.lib.m.lyrics.shown, Some(1));
    // a tick that only rolls gives a frame of the roll's own; the stylus
    // down, or an answer that draws, and the frame is theirs (R1064)
    assert!(!p.paced().alone, "drawn, not asked for by the roll");
    // (the song sought a second on just above: its glide over first)
    (at.secs, at.ms) = (5, 5_700);
    p.lib.m.playing = Some(at);
    p.lib.m.placed_at = 1_700;
    let mut t = 1_700;
    draw_in(&mut p, &ctx_full(t, Some(pics()), None));
    let mut roll = |p: &mut MusicApp| {
        // (the line's own lighting over; its next pixel due)
        p.lib.m.lyrics.moved = 0;
        while !p.lib.m.lyrics_due(t) {
            t += 16;
            assert!(t < 3_200, "no pixel came due");
        }
        let cx = ctx_full(t, Some(pics()), None);
        p.event(Event::Tick, &cx);
        cx
    };
    let cx = roll(&mut p);
    draw_in(&mut p, &cx);
    assert!(p.paced().alone, "the roll's alone");
    let cx = roll(&mut p);
    p.system(&rp_app::system::System::DEFAULT);
    draw_in(&mut p, &cx);
    assert!(!p.paced().alone, "something else's too");
}

/// The lyrics' page asks no frame for the record turning under it
/// (emu-lyrics, 2026-12-26: 816 steps rolled and not one frame counted as
/// the roll's alone, the page drawn again and again for a deck nobody saw).
#[test]
fn the_lyrics_page_draws_nothing_for_the_deck_under_it() {
    let store = pics();
    let cx = ctx_full(1_000, Some(store), None);
    let mut p = music_app(&cx);
    give_art(&mut p.lib, &cx);
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 2 3 10 00000000 1 2 70\nQ 0 02000305070901\n", &cx);
    let n = p.lib.m.playing.unwrap().n;
    p.lib.m.lyrics.take(n, b"[00:01.00]one\n[02:00.00]two\n");
    draw_in(&mut p, &cx);
    assert!(p.lib.m.deck_ready(), "its pieces are in");
    let asked = |p: &mut MusicApp, from: u32| {
        (from..from + 1_000)
            .step_by(16)
            .filter(|&t| {
                let cx = ctx_full(t, Some(store), None);
                let r = p.event(Event::Tick, &cx);
                let draws = !matches!(r, Reply::Nothing | Reply::Wait);
                if draws {
                    draw_in(p, &cx);
                    assert!(p.lib.m.detail.is_none() || p.paced().alone, "{t}: {r:?}");
                }
                draws
            })
            .count()
    };
    assert!(asked(&mut p, 1_016) > 50, "the deck shown moves each step");
    p.view().act(Spot::Music(Target::Lyrics));
    draw_in(&mut p, &ctx_full(2_100, Some(store), None));
    p.lib.m.lyrics.moved = 0;
    let n = asked(&mut p, 2_116);
    assert!(n < 25, "{n} frames in a second for a slow roll");
    // back on the deck, it moves again
    p.lib.m.detail = None;
    assert!(asked(&mut p, 3_200) > 50);
}

/// Words found online come up on the lyrics page already open: it asks no
/// frame for the deck under it, so the answer itself must.
#[test]
fn words_that_come_late_show_on_the_open_lyrics_page() {
    let store = pics();
    let cx = |ms| ctx_full(ms, Some(store), None);
    let mut p = music_app(&cx(1_000));
    give_art(&mut p.lib, &cx(1_000));
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(
        true,
        b"P 2 3 10 00000000 1 2 70\nQ 0 02000305070901\n",
        &cx(1_000),
    );
    let n = p.lib.m.playing.unwrap().n;
    p.lib.m.lyrics.take(n, b"");
    draw_in(&mut p, &cx(1_000));
    p.view().act(Spot::Music(Target::Lyrics));
    draw_in(&mut p, &cx(1_010));
    for (ms, ok, body, shown) in [
        (
            1_100,
            false,
            &b"looking"[..],
            &b"Looking for lyrics online..."[..],
        ),
        (
            2_200,
            true,
            &b"[00:01.00]here they are\n[02:00.00]two\n"[..],
            &b"here they are"[..],
        ),
    ] {
        p.lib.asking = Some(Ask::Lyrics(n));
        let r = p.net_answer(ok, body, &cx(ms));
        assert!(
            !matches!(r, Reply::Nothing | Reply::Wait),
            "{r:?} draws nothing"
        );
        let t = texts(&draw_in(&mut p, &cx(ms)));
        assert!(
            t.contains(&shown.to_vec()),
            "{}",
            String::from_utf8_lossy(shown)
        );
    }
}

/// R1049 (2026-12-24): a word for the player is taken at once, whatever
/// question of the app's is still out (the PC's address, a cover looked
/// for: up to 20 s), and that question's own answer is taken as its own
/// when it comes.
#[test]
fn pause_never_waits_behind_a_question_still_out() {
    let cx = ctx(1000);
    let mut p = music_app(&cx);
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(true, b"P 1 4 20 00000000 0 0 200\nQ 0 01\n", &cx);
    for out in [Ask::Dock, Ask::FindAll] {
        p.lib.asking = Some(out);
        p.lib.m.want = Some(Want::Pause);
        assert!(p.player_waits());
        let a = p.player_ask().expect("the pause, now");
        assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"pause"[..]));
        // one at a time, and nothing else asked over it
        assert!(!p.player_waits() && p.player_ask().is_none());
        assert!(p.card_ask().is_none() && p.net_ask().is_none());
        p.net_answer(true, b"H 1 4 20 00000000 0 0 200\nQ 0 01\n", &cx);
        assert!(p.lib.m.playing.is_some_and(|p| p.held));
        assert_eq!(p.lib.asking, Some(out), "still out");
        p.net_answer(false, b"", &cx);
        assert!(p.lib.asking.is_none());
        assert!(p.lib.m.playing.is_some_and(|p| p.held), "its own answer");
    }
}

/// R1048 (2026-12-24): Now Playing's time and bar at every frame are where
/// the song is by the clock, not where the player last said, and never
/// step back when it says again.
#[test]
fn now_playings_time_and_bar_move_with_the_song() {
    let t0 = 60_000;
    let cx = ctx_full(t0, Some(pics()), None);
    let mut p = music_app(&cx);
    give_art(&mut p.lib, &cx);
    let lit = |f: &Frame| {
        f.cmds()
            .find_map(|c| match *c {
                Cmd::Tint {
                    r,
                    color: 0xFF5A_C8FF,
                } => Some(r.w),
                _ => None,
            })
            .unwrap_or(0)
    };
    let says = |p: &mut MusicApp, secs: u32, ms: u32| {
        p.lib.asking = Some(Ask::Player(Want::State));
        let part = secs * 1000 / 60;
        let line = std::format!("P 0 {secs} {part} 00000000 0 0 60\nQ 0 00\n");
        p.net_answer(true, line.as_bytes(), &ctx_full(ms, Some(pics()), None));
    };
    p.lib.m.lib.add(0, b"0|Song one|Artist|Album|1|60\n");
    says(&mut p, 10, t0);
    let mut was = 0;
    let mut seen = std::vec::Vec::new();
    for k in 0..30u32 {
        let ms = t0 + k * 100;
        if k > 0 && k % 10 == 0 {
            says(&mut p, 10 + k / 10, ms);
        }
        let f = draw_in(&mut p, &ctx_full(ms, Some(pics()), None));
        let w = lit(&f);
        assert!(w >= was, "stepped back at {k}: {was} to {w}");
        was = w;
        seen.push(w);
        let secs = std::format!("0:{}", 10 + k / 10);
        assert!(
            texts(&f).contains(&secs.clone().into_bytes()),
            "{k}: {secs}"
        );
    }
    seen.dedup();
    assert!(seen.len() > 12, "moves between the answers: {seen:?}");
    // held: it stands
    p.lib.m.playing = p
        .lib
        .m
        .playing
        .map(|q| super::shared::Playing { held: true, ..q });
    let a = lit(&draw_in(&mut p, &ctx_full(t0 + 3_000, Some(pics()), None)));
    let b = lit(&draw_in(&mut p, &ctx_full(t0 + 4_400, Some(pics()), None)));
    assert_eq!(a, b);
}

/// R1060 (the photos, 2026-12-24: the same station 104:30 on Today's card,
/// 1:23 in the app): a station's time is the player's count, the same to a
/// copy of the app that never tuned it.
#[test]
fn a_stations_time_is_the_players_count_wherever_it_was_tuned() {
    let ms = 6_270_000; // 104 min 30 s after the X51v started
    let cx = ctx_full(ms, Some(pics()), None);
    let mut p = music_app(&cx);
    give_art(&mut p.lib, &cx);
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(
        true,
        b"P 255 83 0 00000000 0 0 0\nQ 0 \nR p CHILLOUT ANTENNE\tAVIRA - The Day After\n",
        &cx,
    );
    let t = texts(&draw_in(&mut p, &cx));
    assert!(t.contains(&b"1:23".to_vec()), "{t:?}");
    assert!(!t.iter().any(|s| s.starts_with(b"104:")), "{t:?}");
    // run on between answers: 1.2 s later, 1:24
    let t = texts(&draw_in(&mut p, &ctx_full(ms + 1_200, Some(pics()), None)));
    assert!(t.contains(&b"1:24".to_vec()), "{t:?}");
}

/// R1060 (2026-12-24: the bar's square; today-0269: Music back warm with
/// only part of its frozen pictures put back): the bar's small cover, gone
/// behind the program's back, is made again from the song's.
#[test]
fn the_bars_cover_gone_while_away_is_made_again() {
    let pool = pics();
    let cx = ctx_full(0, Some(pool), None);
    let mut p = music_app(&cx);
    let cover = pool
        .alloc_exact(kit::MUSIC_SLEEVE / 2, kit::MUSIC_SLEEVE)
        .unwrap();
    p.lib.m.cover = Thumb::Made(cover);
    p.lib.dock_cover(&cx);
    let (small, from) = p.lib.m.dock_pic.expect("made");
    assert_eq!(from, cover);
    // taken back while the program was away; the song's cover kept
    pool.free(small);
    p.lib.dock_cover(&cx);
    let (again, _) = p.lib.m.dock_pic.expect("made again");
    assert!(pool.read(again, |_: &[u32]| ()).is_some(), "alive");
}

/// R1060 (2026-12-24): on Today's card STATIONS opens the Music app on the
/// dial, and the app opened so (warm or new) is on Radio's page.
#[test]
fn the_cards_stations_key_opens_the_app_on_the_dial() {
    let cx = ctx(0);
    let mut p = music_app(&cx);
    p.lib.m.app = None; // as on Today's card
    assert_eq!(
        p.view().act(Spot::Music(Target::Tuner)),
        Reply::Open(rp_app::system::Place::MusicRadio)
    );
    let mut app = music_app(&cx);
    assert!(app.reopen(rp_app::INTENT_RADIO));
    assert_eq!(app.lib.m.detail, Some(super::music_app::Detail::Radio));
    let mut fresh = music_app(&cx);
    fresh.show_radio();
    draw_in(&mut fresh, &cx);
    assert_eq!(fresh.lib.m.detail, Some(super::music_app::Detail::Radio));
}

/// R1068, R1014: the dial's scale is one line of ticks, the glass's
/// pictures there or not: the same pixels lit, none twice, wherever the
/// needle stands, at both ends of the band, names between its tenths, the
/// page part way off its window.
#[test]
fn the_dials_scale_never_waits_on_pictures() {
    use crate::dial_art::SCALE_INK;
    let pool = pics();
    let cx = ctx_full(0, Some(pool), None);
    let lit = |p: &mut MusicApp| {
        let f = draw_in(p, &cx);
        let mut runs = 0;
        let mut at = std::collections::BTreeMap::new();
        for (c, clip) in f.cmds_clipped() {
            let mut put = |x: i32, y: i32| {
                let (l, t) = (i32::from(clip.x), i32::from(clip.y));
                if (l..l + i32::from(clip.w)).contains(&x)
                    && (t..t + i32::from(clip.h)).contains(&y)
                {
                    *at.entry((x, y)).or_insert(0) += 1;
                }
            };
            match *c {
                Cmd::Text {
                    x,
                    baseline,
                    font,
                    color,
                    text,
                } if core::ptr::eq(font, &rp_app::ticks::TICKS) => {
                    assert_eq!(color, SCALE_INK);
                    runs += 1;
                    let mut pen = i32::from(x);
                    for &c in f.text_of(text) {
                        let g = font.glyph(c).expect("a tick");
                        for i in 0..i32::from(g.w) * i32::from(g.h) {
                            let (x, y) = (i % i32::from(g.w), i / i32::from(g.w));
                            if g.cover[i as usize] == 0 {
                                continue;
                            }
                            put(pen + x, i32::from(baseline) - i32::from(g.top) + y);
                        }
                        pen += i32::from(g.advance);
                    }
                }
                _ => {}
            }
        }
        assert!(at.values().all(|&n| n == 1), "a pixel lit twice");
        assert!(runs <= 1, "one command");
        // (a clip in the page's list ends it: the rows after are not cut
        // over the key, nor the page scrolled as one: emu-radio, R1068)
        let list = f.cmds().skip_while(|c| !matches!(c, Cmd::Moving { .. }));
        let rows = list.take_while(|c| !matches!(c, Cmd::Clip { .. }));
        let words = |t| f.text_of(t).starts_with(b"< TURN");
        if p.s.list.offset() == 0 {
            assert!(
                rows.into_iter()
                    .any(|c| matches!(*c, Cmd::Text { text, .. } if words(text)))
            );
        }
        (at, f.cmds().count())
    };
    let page = b"T\t95\t0\t95\t\nZ\thttp://a\tA\tLo-fi\t128K\t1\tradio:a\n\
        G\t0\tLo-fi\nG\t7\tJazz\nG\t30\tRock\nG\t33\tTalk\nG\t94\tFolk\n";
    let few = b"T\t6\t0\t6\t\nZ\thttp://a\tA\tLo-fi\t128K\t1\tradio:a\n";
    let one = b"T\t1\t0\t1\t\nZ\thttp://a\tA\tLo-fi\t128K\t1\tradio:a\n";
    // (one app all along: the store has room for one)
    let mut p = music_app(&cx);
    for (lines, n) in [(&page[..], 95u32), (&few[..], 6), (&one[..], 1)] {
        for needle in 0..n {
            for up in [0, 90, 150, 200] {
                let mut shown = |pictures: bool| {
                    p.show_music_tuner(lines, needle, &[]);
                    p.lib.m.dial_none = !pictures;
                    draw_in(&mut p, &cx);
                    p.s.list.scroll.set(up);
                    let got = lit(&mut p);
                    assert_eq!(p.lib.m.dial.is_some(), pictures);
                    if let Some(d) = p.lib.m.dial.take() {
                        d.iter().for_each(|&k| pool.free(k));
                    }
                    got
                };
                let (ticks, flat) = shown(false);
                let (pictures, glass) = shown(true);
                assert!(ticks == pictures, "{needle} of {n}, {up} up");
                if up == 0 {
                    assert!(!ticks.is_empty());
                    // (the glass's five flat tints for its eight pictures side
                    // by side: more commands, a third of the pixels)
                    assert_eq!(flat + 3, glass);
                }
            }
        }
    }
}

/// R1060 (2026-12-24, the finger on Radio's tuned card): the station tuned
/// and playing a song whose cover came shows that cover there, as the hero
/// does; its own tile else.
#[test]
fn radios_tuned_card_shows_the_playing_songs_cover() {
    const DIAL: &[u8] = b"T\t1760\t1700\t1750\t\n\
        Z\thttp://a.example/1\tLow Tide Lo-fi\tLo-fi, United Kingdom\t96K AAC\t40\tradio:a\n\
        Z\thttps://yumicoradio.net/stream\tYumi Co. Radio\tVaporwave, France\t256K MP3\t1\tradio:y\n\
        G\t1703\tVaporwave\n";
    const YUMI: &[u8] =
        b"https://yumicoradio.net/stream\tYumi Co. Radio\tVaporwave, France\t256K MP3\tradio:y";
    let pool = pics();
    let cx = ctx_full(0, Some(pool), None);
    let mut p = music_app(&cx);
    p.show_music_tuner(DIAL, 1701, &[]);
    p.show_music_tuned_playing(
        YUMI,
        b"P 255 9 0\nR p Yumi Co. Radio\tNeon Arcade - Lucid Dreams\nQ 0 \n",
    );
    let cover = pool
        .alloc_exact(kit::MUSIC_SLEEVE / 2, kit::MUSIC_SLEEVE)
        .unwrap();
    p.lib.m.cover = Thumb::Made(cover);
    let tuned_card = |p: &mut MusicApp, cx: &Ctx| {
        let f = draw_in(p, cx);
        let pic = p
            .lib
            .m
            .tuned_pic
            .filter(|(_, from)| from.w > 0)
            .map(|(k, _)| k);
        f.cmds()
            .any(|c| matches!(c, Cmd::Pic16 { pic: k, .. } if Some(*k) == pic))
    };
    // R1060: with no cover, the bar has the tile the card has, and the
    // page fits its frame with room for the shell's own (its bar, the
    // clock, the softkeys)
    p.lib.m.cover = Thumb::No;
    draw_in(&mut p, &cx);
    p.lib.dock_cover(&cx);
    let f = draw_in(&mut p, &cx);
    assert!(p.lib.m.dock_pic.is_some(), "the station's tile on the bar");
    let n = f.cmds().count();
    // (R1068: the scale as pictures of ten ticks; 216 before)
    assert!(!f.overflowed() && n <= 170, "{n} commands");
    p.lib.m.cover = Thumb::Made(cover);
    // the station's own sleeve, not the song's: its tile
    p.lib.m.song_art = false;
    assert!(!tuned_card(&mut p, &cx));
    p.lib.m.song_art = true;
    assert!(
        tuned_card(&mut p, &cx),
        "the song's cover on the tuned card"
    );
}

/// R1013 H3 (2026-12-24): a station with no cover shows its made sleeve
/// on the deck, its name on it, never the plain color.
#[test]
fn a_station_with_no_cover_shows_its_made_sleeve() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_app(&cx);
    give_art(&mut p.lib, &cx);
    p.lib.asking = Some(Ask::Player(Want::State));
    p.net_answer(
        true,
        b"P 255 87 0 00000000 0 0 0\nQ 0 \nR p Christmas Vinyl\tSilent Night by George Beverly Shea\n",
        &cx,
    );
    assert_eq!(p.lib.m.cover, Thumb::No);
    let f = draw_in(&mut p, &cx);
    let t = texts(&f);
    assert!(
        t.contains(&b"Christmas Vinyl".to_vec()),
        "its name on the sleeve: {t:?}"
    );
    let (x, y) = (
        super::shared::MARGIN + super::shared::STAGE.0,
        super::shared::STAGE.1,
    );
    let plain = f.cmds().any(|c| {
        matches!(c, Cmd::Fill { r, color } if *color == super::shared::SLEEVE && r.x == x
            && r.w == rp_app::kit::MUSIC_SLEEVE && r.h == rp_app::kit::MUSIC_SLEEVE && r.y >= y)
    });
    assert!(!plain, "never the plain sleeve's color");
    // the bar under the library shows that tile too, never the plain color
    let r = p.spot(key_of(Tab::Albums)).unwrap();
    tap(&mut p, r.x + r.w / 2, r.y + r.h / 2);
    let f = draw_in(&mut p, &cx);
    let kept = kit::keep(super::shared::SLEEVE);
    assert!(
        !f.cmds()
            .any(|c| matches!(c, Cmd::Tint { r, color } if *color == kept && r.w == super::library::DOCK_COVER)),
        "the bar's plain color for a station"
    );
}

/// R1060 (2026-12-24; today-0270): a station's next song with no
/// cover never shows the song before's; its picture is let go.
#[test]
fn a_station_song_with_no_cover_never_shows_the_song_befores() {
    let pool = pics();
    let cx = ctx_full(0, Some(pool), None);
    let mut p = music_app(&cx);
    p.lib.m.song.n = Some(RADIO_SONG);
    let before = pool
        .alloc_exact(kit::MUSIC_SLEEVE / 2, kit::MUSIC_SLEEVE)
        .unwrap();
    p.lib.m.cover = Thumb::Made(before);
    p.lib.song_cover(b"Walm - Silent Night");
    assert_eq!(
        p.lib.m.cover,
        Thumb::Made(before),
        "kept while it is looked for"
    );
    p.lib.asking = Some(Ask::Hub(crate::cloud::Hub::CoverTaken));
    p.net_answer(true, b"!no cover for that song", &cx);
    assert!(
        !matches!(p.lib.m.cover, Thumb::Made(_)),
        "{:?}",
        p.lib.m.cover
    );
    assert!(
        pool.read(before, |_: &[u32]| ()).is_none(),
        "the song before's picture let go"
    );
}

/// R1119: an answer not in yet is asked for again with no frame drawn; the
/// answer itself draws one.
#[test]
fn an_answer_not_in_yet_draws_nothing() {
    use crate::cloud::Hub;
    let pool = pics();
    let cx = ctx_full(0, Some(pool), None);
    let mut p = music_app(&cx);
    for q in [Hub::Taken, Hub::CoverTaken] {
        p.lib.m.song.n = Some(RADIO_SONG);
        p.lib.asking = Some(Ask::Hub(q));
        assert_eq!(p.net_answer(true, b"-", &cx), Reply::Wait, "{q:?}");
        p.lib.asking = Some(Ask::Hub(q));
        let r = p.net_answer(true, b"!no answer", &cx);
        assert!(matches!(r, Reply::Redraw | Reply::Animate), "{q:?}: {r:?}");
    }
}

/// R1086 (2026-12-24, The Dance): a line of lyrics goes by the place the
/// player says is heard, in ms; an older player's by its seconds.
#[test]
fn lyrics_go_by_the_time_heard_not_the_file_s_bytes() {
    let p = super::shared::playing_of(b"P 11 0 66 00000000 0 0 236 410\n").unwrap();
    assert_eq!((p.secs, p.part, p.ms), (0, 66, 410));
    let old = super::shared::playing_of(b"P 11 7 90 00000000 0 0 236\n").unwrap();
    assert_eq!(old.ms, 7_000);
}

/// R1078: the corner opens at a tap, minus and plus set the words half a
/// second at a time, held they go on, the number puts them back; the D-pad's
/// left and right too; kept with the song in the store; no line of the words
/// runs under it.
#[test]
fn the_words_are_set_sooner_and_later_and_kept_with_the_song() {
    let mut p = details(&ctx(0));
    p.lib.m.lib.got = Got::Yes;
    p.lib.m.mpage = None;
    p.lib.m.lyrics.take(
        0,
        b"[00:01.00]one\n[00:03.00]two\n[00:05.00]three\n[00:07.00]four\n[00:09.00]five\n",
    );
    p.lib.m.detail = Some(super::music_app::Detail::Lyrics);
    let mut at = p.lib.m.playing.unwrap();
    (at.n, at.secs, at.ms, at.held) = (0, 5, 5_200, true);
    p.lib.m.playing = Some(at);
    let at = |by| Spot::Music(Target::Words(by));
    let says = |p: &mut MusicApp, w: &str| {
        let f = draw_in(p, &ctx(0));
        assert!(!f.overflowed());
        let t = texts(&f);
        assert!(t.contains(&w.as_bytes().to_vec()), "{w}: {t:?}");
    };
    says(&mut p, "+0.0 s");
    assert!(p.spot(at(1)).is_none(), "closed");
    assert_eq!(p.lib.m.lyrics.shown, Some(2));
    tap_on(&mut p, at(0));
    says(&mut p, "+0.0 s");
    // half a second later, paused: the line before again
    tap_on(&mut p, at(1));
    says(&mut p, "+0.5 s");
    assert_eq!(p.lib.m.lyrics.shown, Some(1));
    // held on: one at the half second, then four a second (0.5 s more by
    // 1.5, 1.75 s of the clock)
    let k = p.spot(at(1)).unwrap();
    let (x, y) = (k.x + k.w / 2, k.y + k.h / 2);
    p.event(Event::PenDown { x, y }, &ctx(1_000));
    for ms in (1_016..=2_010).step_by(16) {
        p.event(Event::Tick, &ctx(ms));
    }
    p.event(Event::PenUp { x, y }, &ctx(2_016));
    says(&mut p, "+1.5 s");
    // the number: back, then closed
    tap_on(&mut p, at(0));
    says(&mut p, "+0.0 s");
    assert_eq!(p.lib.m.lyrics.shown, Some(2));
    tap_on(&mut p, at(0));
    draw_in(&mut p, &ctx(0));
    assert!(p.spot(at(1)).is_none(), "closed again");
    // the D-pad: sooner, and it opens to show it; Back closes it first
    key(&mut p, Key::Left);
    says(&mut p, "-0.5 s");
    assert!(p.spot(at(-1)).is_some());
    key(&mut p, Key::SoftLeft);
    assert_eq!(p.lib.m.detail, Some(super::music_app::Detail::Lyrics));
    // no word over the corner's strip, wherever the song is
    for ms in (0..10_000).step_by(90) {
        let mut now = p.lib.m.playing.unwrap();
        now.ms = ms;
        p.lib.m.playing = Some(now);
        let f = draw_in(&mut p, &ctx(ms));
        let strip = p.spot(at(0)).unwrap().bottom();
        for c in f.cmds() {
            if let Cmd::Text { text, .. } = c
                && [&b"one"[..], b"two", b"three", b"four", b"five"].contains(&f.text_of(*text))
            {
                assert!(c.bounds(&f).y >= strip, "at {ms}");
            }
        }
    }
    // a song neither rated nor set takes no place in the table
    p.view().set_words(0);
    assert!(p.lib.m.ratings.iter().all(|r| r.0 == 0));
    // rated, its words set: each kept as the other goes
    let cx = ctx(0);
    p.view().rate(0, 4, &cx);
    p.view().set_words(1);
    p.view().rate(0, 0, &cx);
    says(&mut p, "+0.5 s");
    p.view().rate(0, 3, &cx);
    p.view().set_words(0);
    assert_eq!(p.view().rating(0), 3);
}

/// R1078: Music opened anew has the words' time from the store, with the
/// song's stars; a song neither rated nor set has neither.
#[test]
fn the_words_time_is_there_when_music_opens_again() {
    use rp_pim::store::Store;
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(pim));
    let open = || {
        let mut p = details(&cx);
        p.lib.m.lib.got = Got::Yes;
        p.lib.m.mpage = None;
        p.lib.m.lyrics.take(0, b"[00:01.00]one\n[00:03.00]two\n");
        p.lib.m.detail = Some(super::music_app::Detail::Lyrics);
        draw_in(&mut p, &cx);
        p
    };
    let mut p = open();
    assert_eq!(p.lib.m.words, 0);
    for _ in 0..3 {
        p.event(Event::Key(Key::Left), &cx);
    }
    p.view().rate(0, 4, &cx);
    draw_in(&mut p, &cx);
    let mut p = open();
    assert_eq!((p.lib.m.words, p.view().rating(0)), (-3, 4));
    assert_eq!(p.view().rating(1), 0);
}

/// R1087 (2026-12-24): LegacySync's connection gone with a station's cover
/// asked of it (never answered): the dial turned to a station past the
/// page it has still reads that page and plays it, long before that
/// cover's 30 s.
#[test]
fn a_cover_that_never_comes_never_holds_the_next_station() {
    let mut ms = 1000;
    let pool = pics();
    let full = move |ms| ctx_full(ms, Some(pool), None);
    let mut p = music_program(&full(ms), 0);
    give_art(&mut p.lib, &full(ms));
    let mut pc = Pc::default();
    p.show_radio();
    pc.run_in(&mut p, &mut ms, 20, &full, true);
    assert_eq!(p.cloud.load, crate::cloud::Load::Ready);
    // a station on, its cover asked for and never in
    pc.radio_title = "Weezer - Buddy Holly".into();
    pc.run_in(&mut p, &mut ms, 20, &full, true);
    p.lib.m.song.n = Some(RADIO_SONG);
    p.lib.m.song.kind = b'J';
    p.lib.m.cover = Thumb::No;
    p.lib.cover_told = true;
    // the page it has is not the one the needle comes to
    p.cloud.page.from = 50;
    pc.asked.clear();
    pc.wait = 0;
    p.lib.m.tune.needle = 1;
    p.lib.m.tune.turned = Some(ms.wrapping_sub(crate::tuner::SETTLE_MS));
    let from = ms;
    let mut played = None;
    for _ in 0..200 {
        // (every look for the cover: not in yet)
        if p.lib.cover_told {
            pc.wait = 9;
        }
        pc.run_in(&mut p, &mut ms, 1, &full, true);
        if pc.asked.iter().any(|a| a.starts_with("CARDRADIO ")) {
            played = Some(ms - from);
            break;
        }
    }
    let after = played.unwrap_or_else(|| panic!("never played: {:?}", pc.asked));
    assert!(after < 9_000, "{after} ms: {:?}", pc.asked);
}

/// R844: an app that may only read the organizer has its settings kept
/// once its call is over, the last word on each; one lost to a fault
/// keeps nothing, and one that may write is given no such way.
#[test]
fn a_reading_apps_settings_are_kept_after_its_call() {
    use rp_app::call::{Answer, Call, Op, Own, Room, Side, answer};
    use rp_pim::store::Store;
    let mut m = Box::<Room>::new_uninit();
    let room = Room::new_in(&mut m);
    let mem: &'static mut [u8] = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let store: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let cx = ctx_full(0, None, Some(store));
    let mut p = music_app(&cx);
    let large = core::cell::RefCell::new(rp_app::call::Large::NONE);
    let mut call = |vals: &[&[u8]], writes: bool, ok: bool| {
        let own = Own {
            shapes: None,
            records: true,
            writes,
            large: Some(&large),
        };
        Call {
            p: Side::App(&mut *p),
            op: &mut Op::Event(Event::Key(Key::Down), &cx),
            out: &mut Answer::new(),
            back: None,
        }
        .through(room, own, &mut |c, _, from| {
            answer(c);
            assert_eq!(from.later.is_some(), !writes);
            if let Some(l) = from.later {
                for v in vals {
                    assert!(l.borrow_mut().keep(b"Music resume", v));
                }
                assert!(l.borrow_mut().keep(b"Music lately", b"x"));
                assert!(!l.borrow_mut().keep(b"a third", b"x"));
                assert!(!l.borrow_mut().keep(b"Music lately", &[0; 65]));
                // (R1283: a long one has a place of its own, one a call)
                let mut l = from.large.unwrap().borrow_mut();
                assert!(l.keep(b"Games page", &[9; rp_app::call::LARGE]));
                assert!(!l.keep(b"Another", &[9; 70]));
                assert!(!l.keep(b"Games page", &[0; rp_app::call::LARGE + 1]));
            } else {
                assert!(from.large.is_none());
            }
            ok
        })
    };
    let kept = || {
        let mut b = [0u8; 8];
        rp_app::menu::load_from(store.borrow().as_ref().unwrap(), b"Music resume", &mut b)
            .then_some(b)
    };
    assert!(!call(&[b"lost"], false, false));
    assert_eq!(kept(), None);
    assert!(call(&[b"first", b"second"], false, true));
    assert_eq!(kept(), Some(*b"second\0\0"));
    let mut long = [0; rp_app::call::LARGE + 1];
    let s = store.borrow();
    assert!(rp_app::menu::load_from(
        s.as_ref().unwrap(),
        b"Games page",
        &mut long
    ));
    drop(s);
    assert!(long[..rp_app::call::LARGE].iter().all(|&b| b == 9));
    assert!(call(&[], true, true));
    // the same again is no change to write
    let marks = store.borrow().as_ref().unwrap().marks();
    assert!(call(&[b"second"], false, true));
    assert_eq!(store.borrow().as_ref().unwrap().marks(), marks);
}

/// R1095: Albums' row under the finger or on its way keeps no cover on the
/// card (75 ms of it, today-0274), and one flying past asks for none; both
/// once it rests, and on any other page as before.
#[test]
fn a_moving_album_row_leaves_the_card_alone() {
    let cx = ctx_full(0, Some(pics()), None);
    let mut p = music_app(&cx);
    p.view().app_tab(Tab::Albums);
    draw_in(&mut p, &cx);
    let pic = cx.pics.unwrap().alloc(64, 128).unwrap();
    p.lib.art_put = Some((pic, 9));
    let kept = |p: &MusicApp| p.lib.next_ask() == Some(Ask::KeepArt);
    p.lib.asking = None;
    // (what comes before a cover, answered)
    let before = p.lib.next_ask();
    if before != Some(Ask::KeepArt) {
        panic!("{before:?} first");
    }
    let n = p.lib.m.lib.na;
    p.lib.m.flow.down(300, 10);
    assert!(kept(&p), "a finger resting");
    p.lib.m.flow.drag(260, n, 20);
    assert!(!kept(&p), "dragged");
    p.lib.m.flow.up(n, 30);
    assert!(!kept(&p), "settling");
    for k in 0..200 {
        p.lib.m.flow.step(30 + k * 16);
    }
    assert!(kept(&p), "at rest");
}

/// Where the tall ticks of a frame's dial stand (their left edges).
fn tall_ticks(f: &rp_draw::Frame) -> std::vec::Vec<i32> {
    use rp_app::ticks::{TALL, TICKS};
    let mut at = std::vec::Vec::new();
    for c in f.cmds() {
        let Cmd::Text { x, font, text, .. } = c else {
            continue;
        };
        if !core::ptr::eq(*font, &TICKS) {
            continue;
        }
        let mut pen = i32::from(*x);
        for &c in f.text_of(*text) {
            if c == TALL {
                at.push(pen);
            }
            pen += i32::from(TICKS.glyph(c).expect("a tick").advance);
        }
    }
    at
}

/// R1096 (2026-12-24): on Popular, whose stations are each of another genre,
/// every tick but the tenths is a short one, wherever the dial stands.
#[test]
fn populars_dial_has_a_tall_tick_every_tenth_alone() {
    let mut page = std::string::String::from("T\t1900\t100\t150\t\n");
    for k in 0..50 {
        let kind = ["Pop", "News", "Rock", "Jazz", "Talk"][k % 5];
        page += &std::format!("Z\thttp://a/{k}\tSt {k}\t{kind}, Spain\t128K\t1\tradio:{k}\n");
    }
    for needle in [101, 110, 126, 127, 128, 149] {
        let cx = ctx_full(0, Some(pics()), None);
        let mut p = music_app(&cx);
        p.show_music_tuner(page.as_bytes(), needle, &[]);
        let f = draw_in(&mut p, &cx);
        let stand = tall_ticks(&f);
        assert!(!stand.is_empty(), "none at {needle}");
        for x in stand {
            let k = needle as i32 + (x - 240) / 6;
            assert_eq!(k % 10, 0, "station {k} is tall at {needle}");
        }
    }
}

/// R1112 (2026-12-24; `emu-radio`, 2026-12-25): on a list in its genres'
/// order a tall tick stood at the dial's left edge wherever it was turned,
/// and at the first station read while its page came. At every place on the
/// dial, whichever page is read: a tall one at a tenth station and where a
/// genre is known to begin, nowhere else.
#[test]
fn a_grouped_dials_tall_ticks_turn_with_it() {
    const MID: i32 = 240;
    let kind = |k: u32| match k {
        0..=2 => "Lo-fi",
        3..=77 => "Jazz",
        _ => "Rock",
    };
    let (mut looked, mut began) = (0, 0);
    for from in [0u32, 25, 50, 75, 100] {
        let mut page = std::format!("T\t150\t{from}\t{}\t\n", from + 50);
        for k in from..from + 50 {
            page += &std::format!(
                "Z\thttp://a/{k}\tSt {k}\t{}, Spain\t128K\t1\tradio:{k}\n",
                kind(k)
            );
        }
        for needle in from.saturating_sub(30)..(from + 60).min(150) {
            let cx = ctx_full(0, Some(pics()), None);
            let mut p = music_app(&cx);
            p.show_music_tuner(page.as_bytes(), needle, &[]);
            let f = draw_in(&mut p, &cx);
            let mut stand = std::vec::Vec::new();
            for x in tall_ticks(&f) {
                looked += 1;
                let off = x - MID;
                assert_eq!(off % 6, 0, "off the scale at {needle}, x {x}");
                stand.push(needle as i32 + off / 6);
                let k = needle as i32 + off / 6;
                let starts = [0, 3, 78].contains(&k);
                began += u32::from(starts);
                assert!(
                    k % 10 == 0 || starts,
                    "station {k} is tall, the needle at {needle}, read from {from}"
                );
            }
            // (one that begins on the dial, the station before it read)
            for k in [3u32, 78] {
                let on = k.abs_diff(needle) <= 36 && k > from && k < from + 50;
                assert_eq!(
                    stand.contains(&(k as i32)),
                    on,
                    "station {k}'s mark, the needle at {needle}, read from {from}"
                );
            }
        }
    }
    assert!(
        looked > 100 && began > 100,
        "{looked} looked at, {began} begin"
    );
}

/// What laying out a frame that moves costs the processor, the deck's and
/// each tab's flicked: run on two builds, `cargo test --release -p
/// rp-app-music a_moving_frames -- --ignored --nocapture`, it says whether a
/// function built small slows a frame (R1139).
#[test]
#[ignore = "a look, run by hand in a release build"]
fn a_moving_frames_cost() {
    use std::time::Instant;
    for (name, tab) in [
        ("deck", Tab::Now),
        ("songs", Tab::Songs),
        ("albums", Tab::Albums),
        ("artists", Tab::Artists),
        ("spotify", Tab::Lists),
    ] {
        let pics = pics();
        let mut p = music_app(&ctx(0));
        give_art(&mut p.lib, &ctx_full(5_000, Some(pics), None));
        let player = b"1|0|0|0|1|5000|200000|0|1|0\n";
        let songs = library(80);
        let mut most = 0;
        let mut least = [u128::MAX; 60];
        for _ in 0..200 {
            p.show_music_app(tab, &songs, player);
            for (k, least) in least.iter_mut().enumerate() {
                let cx = ctx_full(6_000 + k as u32 * 17, Some(pics), None);
                let y = 440 - (k as u16 % 20) * 15;
                match k % 20 {
                    0 => p.event(Event::PenDown { x: 240, y }, &cx),
                    19 => p.event(Event::PenUp { x: 240, y }, &cx),
                    _ => p.event(Event::PenMove { x: 240, y }, &cx),
                };
                let mut f = Box::new(Frame::new());
                let t = Instant::now();
                p.drw(&mut f, &cx);
                *least = (*least).min(t.elapsed().as_nanos());
                most = most.max(f.cmds().count());
            }
        }
        let mean = least.iter().sum::<u128>() / 60;
        std::println!(
            "{name}: {mean} ns a frame, worst {}, {most} commands",
            least.iter().max().unwrap()
        );
    }
}

/// R1146: a station Today's Radio widget played has its own name on the
/// deck, though Music was open on another; an address typed is kept as the
/// one played last, for the widget.
#[test]
fn a_station_played_from_today_has_its_name_in_music() {
    use rp_pim::store::Store;
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let pim: &'static Pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let mut ms = 1000;
    let full = move |ms| ctx_full(ms, Some(pics()), Some(pim));
    let cx = full(ms);
    let mut p = music_program(&cx, 0);
    give_art(&mut p.lib, &cx);
    p.lib.m.tune.tuned = crate::tuner::Rec::of(b"http://a.example/\tFirst\tJazz\t\t");
    p.lib.m.url = Text::of(b"http://a.example/");
    let kept = b"http://b.example/\tSecond\tPop\t\t";
    assert!(rp_app::menu::save(&cx, b"Music station", kept));
    let mut pc = Pc {
        radio_title: "Weezer - Buddy Holly".into(),
        ..Pc::default()
    };
    pc.run_in(&mut p, &mut ms, 20, &full, true);
    assert_eq!(p.lib.m.url.get(), b"http://b.example/");
    assert_eq!(
        crate::tuner::Station::read(p.lib.m.tune.tuned.get()).name,
        b"Second"
    );
    p.lib.m.url = Text::of(b"http://c.example/x");
    p.view().play_url();
    p.view().keep_stations(&cx);
    let mut b = [0u8; 32];
    assert!(rp_app::menu::load(&cx, b"Music station", &mut b));
    assert!(b.starts_with(b"http://c.example/x\0"));
}
