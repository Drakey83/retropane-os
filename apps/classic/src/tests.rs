//! The Classic desktop driven as the D-pad and the stylus drive it (the
//! owner's rule of 2026-12-03: every screen by both), its arrangement kept
//! and restored, and its pictures asked for and cut.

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
    light: true,
    panel: &ART,
    pressed: &ART,
    key: &ART,
    key_down: &ART,
    on: &ART,
};

fn ctx_with(ms: u32, pics: Option<&'static Pics<'static>>) -> Ctx<'static, 'static> {
    Ctx {
        fonts: &FONTS,
        look: &LOOK,
        now: Now {
            day: 19_723,
            minute: 720,
        },
        pics,
        forecast: &[],
        us: true,
        clock12: true,
        utc_offset: 0,
        shapes: Box::leak(Box::new(Shapes::new())),
        clip: Box::leak(Box::new(core::cell::RefCell::new(Text::EMPTY))),
        pim: None,
        ms,
        levels: None,
    }
}

fn ctx(ms: u32) -> Ctx<'static, 'static> {
    ctx_with(ms, None)
}

fn desk() -> Box<Classic> {
    Box::new(Classic::new(System::DEFAULT))
}

fn draw(d: &mut Classic) -> Box<Frame> {
    let mut f = Box::new(Frame::new());
    d.draw(&mut f, &ctx(0));
    f
}

/// Start opened, its slide done.
fn open_start(d: &mut Classic) {
    d.start_opened();
    d.slide_pending = false;
    start_draw(d);
}

fn start_draw(d: &mut Classic) {
    let mut f = Box::new(Frame::new());
    d.start_draw(&mut f, &ctx(0));
}

fn key(d: &mut Classic, k: Key) -> Reply {
    let r = d.event(Event::Key(k), &ctx(0));
    draw(d);
    r
}

fn skey(d: &mut Classic, k: Key) -> Reply {
    let r = d.start_event(Event::Key(k), &ctx(0));
    start_draw(d);
    r
}

fn tap(d: &mut Classic, x: u16, y: u16) -> Reply {
    draw(d);
    d.event(Event::PenDown { x, y }, &ctx(0));
    let r = d.event(Event::PenUp { x, y }, &ctx(10));
    draw(d);
    r
}

fn stap(d: &mut Classic, x: u16, y: u16) -> Reply {
    start_draw(d);
    d.start_event(Event::PenDown { x, y }, &ctx(0));
    let r = d.start_event(Event::PenUp { x, y }, &ctx(10));
    start_draw(d);
    r
}

/// A held touch: down, the clock past the hold, then `then`.
fn hold(d: &mut Classic, x: u16, y: u16) {
    draw(d);
    assert_eq!(d.event(Event::PenDown { x, y }, &ctx(0)), Reply::Animate);
    assert_eq!(d.event(Event::Tick, &ctx(200)), Reply::Animate);
    assert_eq!(d.event(Event::Tick, &ctx(HOLD_MS + 10)), Reply::Redraw);
}

fn mid(r: Rect) -> (u16, u16) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// Icon place `k`'s middle on screen.
fn icon_at(d: &mut Classic, k: u8) -> (u16, u16) {
    draw(d);
    mid(d.hits.find(HomeHit::Icon(k)).expect("drawn"))
}

fn place(r: Reply) -> Place {
    match r {
        Reply::Open(p) => p,
        r => panic!("{r:?} opened nothing"),
    }
}

#[test]
fn every_icon_opens_by_a_tap_and_by_the_d_pad() {
    let mut d = desk();
    for k in 0..d.n {
        let (x, y) = icon_at(&mut d, k);
        let want = ITEMS[usize::from(d.order[usize::from(k)])].to;
        assert_eq!(place(tap(&mut d, x, y)), want, "tap {k}");
    }
    // The D-pad: from nothing, the arrows reach the widget and every icon,
    // and the centre opens what it is on.
    let mut d = desk();
    draw(&mut d);
    let mut reached = Vec::new();
    {
        use Key::{Down as D, Left as L, Right as R};
        // (the weather, the music line, then the icons' rows)
        for k in [D, D, D, R, R, R, D, L, L, L, D, R, R, R] {
            key(&mut d, k);
            if let Some(h) = d.fsel
                && !reached.contains(&h)
            {
                reached.push(h);
            }
        }
    }
    assert!(reached.contains(&HomeHit::Widget));
    for k in 0..d.n {
        assert!(reached.contains(&HomeHit::Icon(k)), "icon {k} by the D-pad");
    }
    // Up from the top: the shell's (Start).
    let mut d = desk();
    draw(&mut d);
    key(&mut d, Key::Down);
    assert_eq!(d.fsel, Some(HomeHit::Widget));
    assert_eq!(place(key(&mut d, Key::Enter)), Place::Weather);
    assert_eq!(key(&mut d, Key::Up), Reply::Nothing);
    assert_eq!(place(key(&mut d, Key::SoftLeft)), Place::App(0));
}

#[test]
fn half_life_is_on_the_desktop_and_starts_game_mode() {
    let mut d = desk();
    let k = d
        .desk()
        .iter()
        .position(|&id| ITEMS[usize::from(id)].label == b"Half-Life")
        .unwrap();
    let (x, y) = icon_at(&mut d, k as u8);
    assert_eq!(place(tap(&mut d, x, y)), Place::Game(0));
    // Counted, and first in Start's recent strip.
    assert_eq!(d.recent[0], 7);
    assert!(d.kept_changed());
}

/// R487: a pressed icon's label pill darkens the glass key under it; no
/// translucent fill shows the wallpaper through a panel, pressed or not,
/// for every icon, its menu and the desktop's (Frame::fill_through_panel).
#[test]
fn no_fill_shows_the_wallpaper_through_a_key() {
    let mut d = desk();
    assert_eq!(draw(&mut d).fill_through_panel(), None, "at rest");
    for k in 0..d.n {
        let (x, y) = icon_at(&mut d, k);
        d.event(Event::PenDown { x, y }, &ctx(0));
        let f = draw(&mut d);
        assert_eq!(f.fill_through_panel(), None, "icon {k} pressed");
        // No pill on the key: the words sit on its glass (the owner,
        // 2026-12-04: a box behind them there is against the design).
        assert!(
            !f.cmds().any(|c| matches!(
                c,
                Cmd::Tint { color, .. } | Cmd::Fill { color, .. } if *color == keep(0x5800_0000)
            ) && matches!(c, Cmd::Tint { r, .. } | Cmd::Fill { r, .. } if r.contains_point(x, y + 30))),
            "icon {k}: no pill on its key"
        );
        d.event(Event::PenUp { x: 0, y: 0 }, &ctx(10));
        d.press = None;
    }
    let (x, y) = icon_at(&mut d, 0);
    hold(&mut d, x, y);
    assert_eq!(draw(&mut d).fill_through_panel(), None, "an icon's menu");
}

#[test]
fn a_hold_opens_the_icon_s_menu_and_every_row_acts() {
    let mut d = desk();
    let (x, y) = icon_at(&mut d, 2);
    hold(&mut d, x, y);
    assert_eq!(d.event(Event::PenUp { x, y }, &ctx(600)), Reply::Redraw);
    assert_eq!(d.menu, Menu::Icon(2));
    draw(&mut d);
    // Open by the stylus.
    let r = d.hits.find(HomeHit::Row(MenuRow::Open)).unwrap();
    let (rx, ry) = mid(r);
    assert_eq!(place(tap(&mut d, rx, ry)), Place::App(3));
    assert_eq!(d.menu, Menu::None);
    // The placeholders say so through the shell.
    for (row, words) in [
        (1u8, &b"Rename"[..]),
        (2, b"Change icon"),
        (5, b"Properties"),
    ] {
        d.menu = Menu::Icon(2);
        d.row = 0;
        draw(&mut d);
        for _ in 0..row {
            key(&mut d, Key::Down);
        }
        assert_eq!(
            place(key(&mut d, Key::Enter)),
            Place::NotYet(Name::of(words))
        );
    }
    // Remove from desktop, by the keys.
    d.menu = Menu::Icon(2);
    d.row = 0;
    for _ in 0..4 {
        key(&mut d, Key::Down);
    }
    key(&mut d, Key::Enter);
    assert_eq!(d.n, 11);
    assert!(!d.desk().contains(&2), "Notes gone");
    // A tap outside closes a menu and does nothing else.
    d.menu = Menu::Icon(0);
    draw(&mut d);
    assert_eq!(tap(&mut d, 470, 590), Reply::Redraw);
    assert_eq!(d.menu, Menu::None);
}

#[test]
fn an_icon_dragged_lands_where_it_is_let_go_and_the_others_make_room() {
    let mut d = desk();
    let (x, y) = icon_at(&mut d, 0);
    let (tx, ty) = icon_at(&mut d, 5);
    hold(&mut d, x, y);
    assert_eq!(
        d.event(
            Event::PenMove {
                x: x + 30,
                y: y + 30
            },
            &ctx(700)
        ),
        Reply::Redraw
    );
    assert!(d.moving.is_some_and(|m| m.pen.is_some()));
    draw(&mut d);
    d.event(Event::PenMove { x: tx, y: ty }, &ctx(750));
    assert_eq!(
        d.event(Event::PenUp { x: tx, y: ty }, &ctx(800)),
        Reply::Redraw
    );
    assert_eq!(&d.desk()[..6], &[1, 2, 3, 4, 5, 0]);
    assert!(d.kept_changed());
    // A plain drag without the hold scrolls (nothing moves when it fits).
    let before = d.order;
    let (x, y) = icon_at(&mut d, 3);
    d.event(Event::PenDown { x, y }, &ctx(0));
    d.event(Event::PenMove { x, y: y - 40 }, &ctx(20));
    d.event(Event::PenUp { x, y: y - 40 }, &ctx(40));
    assert_eq!(d.order, before);
}

#[test]
fn move_by_the_keys_walks_an_icon_through_the_grid() {
    let mut d = desk();
    draw(&mut d);
    // Edit Today with an icon focused: its menu; Move.
    key(&mut d, Key::Down);
    key(&mut d, Key::Down);
    key(&mut d, Key::Down);
    let on = d.fsel;
    assert_eq!(on, Some(HomeHit::Icon(0)));
    key(&mut d, Key::SoftRight);
    assert_eq!(d.menu, Menu::Icon(0));
    for _ in 0..3 {
        key(&mut d, Key::Down);
    }
    key(&mut d, Key::Enter);
    assert!(d.moving.is_some());
    key(&mut d, Key::Right);
    key(&mut d, Key::Down);
    key(&mut d, Key::Enter);
    assert!(d.moving.is_none());
    assert_eq!(d.desk()[5], 0, "one right, one down: place 5");
    // A tap puts a key-carried icon down where it lands.
    d.moving = Some(Moving { k: 5, pen: None });
    let (x, y) = icon_at(&mut d, 1);
    tap(&mut d, x, y);
    assert_eq!(d.desk()[1], 0);
}

#[test]
fn the_desktop_menu_by_hold_and_by_edit_today_and_every_row() {
    let mut d = desk();
    draw(&mut d);
    // The twelve icons end on the page, under the weather and the music
    // line (the owner's rule: nothing off the bottom).
    assert!(d.content_h() <= VIEW.h, "{} px", d.content_h());
    // A hold on the wallpaper (below two rows of icons).
    d.n = 8;
    draw(&mut d);
    hold(&mut d, 240, 580);
    d.event(Event::PenUp { x: 240, y: 580 }, &ctx(600));
    assert_eq!(d.menu, Menu::Desk(None));
    draw(&mut d);
    for m in [
        MenuRow::NewShortcut,
        MenuRow::NewFolder,
        MenuRow::ArrangeBy,
        MenuRow::AutoArrange,
        MenuRow::AlignGrid,
        MenuRow::IconSize,
        MenuRow::WidgetSize,
        MenuRow::MusicLine,
        MenuRow::Pages,
        MenuRow::Wallpaper,
        MenuRow::DeskProps,
    ] {
        assert!(d.hits.find(HomeHit::Row(m)).is_some(), "{m:?} drawn");
    }
    let r = d.hits.find(HomeHit::Row(MenuRow::Wallpaper)).unwrap();
    let (x, y) = mid(r);
    assert_eq!(place(tap(&mut d, x, y)), Place::Wallpaper);
    // By the keys: Edit Today, Arrange icons by > Name.
    let mut d = desk();
    draw(&mut d);
    key(&mut d, Key::SoftRight);
    assert_eq!(d.menu, Menu::Desk(None));
    key(&mut d, Key::Down);
    key(&mut d, Key::Down);
    key(&mut d, Key::Right);
    assert_eq!(d.menu, Menu::Desk(Some(Sub::Arrange)));
    draw(&mut d);
    assert!(
        d.hits
            .find(HomeHit::Row(MenuRow::By(Arrange::Type)))
            .is_some()
    );
    key(&mut d, Key::Enter);
    let labels: Vec<&[u8]> = d
        .desk()
        .iter()
        .map(|&id| ITEMS[usize::from(id)].label)
        .collect();
    let mut sorted = labels.clone();
    sorted.sort_unstable();
    assert_eq!(labels, sorted);
    assert_eq!(d.arrange, Arrange::Name);
    // Left leaves a sub-menu, a softkey closes the menu.
    key(&mut d, Key::SoftRight);
    for _ in 0..5 {
        key(&mut d, Key::Down);
    }
    key(&mut d, Key::Right);
    assert_eq!(d.menu, Menu::Desk(Some(Sub::Size)));
    key(&mut d, Key::Left);
    assert_eq!(d.menu, Menu::Desk(None));
    assert_eq!(d.row, 5);
    key(&mut d, Key::Right);
    key(&mut d, Key::Down);
    key(&mut d, Key::Enter);
    assert!(d.small);
    assert_eq!(d.cols(), 5);
    // Weather widget > Off, then Properties > Restore default icons.
    key(&mut d, Key::SoftRight);
    for _ in 0..6 {
        key(&mut d, Key::Down);
    }
    key(&mut d, Key::Enter);
    // (Large, Small, Gadgets, Off)
    key(&mut d, Key::Down);
    key(&mut d, Key::Down);
    key(&mut d, Key::Down);
    key(&mut d, Key::Enter);
    assert_eq!(d.widget, Widget::Off);
    key(&mut d, Key::SoftRight);
    for _ in 0..10 {
        key(&mut d, Key::Down);
    }
    key(&mut d, Key::Enter);
    assert_eq!(d.menu, Menu::Props);
    key(&mut d, Key::Enter);
    assert_eq!(d.desk(), &DEFAULT_DESK);
    // Auto arrange keeps the order by name, and a move by hand ends it.
    key(&mut d, Key::SoftRight);
    for _ in 0..3 {
        key(&mut d, Key::Down);
    }
    key(&mut d, Key::Enter);
    assert!(d.auto);
    assert_eq!(ITEMS[usize::from(d.desk()[0])].label, b"Browser");
    d.move_icon(0, 3);
    assert!(!d.auto);
    // Align to grid: always on (free placement isn't built), said so.
    d.menu = Menu::Desk(None);
    d.row = 4;
    assert_eq!(
        place(key(&mut d, Key::Enter)),
        Place::NotYet(Name::of(b"Free placement"))
    );
}

#[test]
fn a_desktop_taller_than_its_window_scrolls_and_the_d_pad_reaches_the_last() {
    let mut d = desk();
    // All thirteen at 48 px under the large widget: a fourth row.
    let mut all = [0u8; N_ITEMS];
    for (k, a) in all.iter_mut().enumerate() {
        *a = k as u8;
    }
    d.order = all;
    d.n = N_ITEMS as u8;
    draw(&mut d);
    assert!(d.content_h() > VIEW.h);
    assert!(
        d.hits
            .find(HomeHit::Icon(12))
            .is_none_or(|r| r.bottom() > VIEW.bottom() || r.h < 94)
    );
    for _ in 0..8 {
        key(&mut d, Key::Down);
    }
    assert!(d.list.offset() > 0, "scrolled to the last row");
    let on = d.fsel;
    assert_eq!(on, Some(HomeHit::Icon(12)));
    assert_eq!(place(key(&mut d, Key::Enter)), Place::Weather);
    // The stylus: dragged up 1:1, then a tap on it.
    let mut d2 = desk();
    d2.order = all;
    d2.n = N_ITEMS as u8;
    draw(&mut d2);
    d2.event(Event::PenDown { x: 240, y: 500 }, &ctx(0));
    d2.event(Event::PenMove { x: 240, y: 470 }, &ctx(20));
    d2.event(Event::PenMove { x: 240, y: 440 }, &ctx(40));
    assert!(d2.list.offset() > 0);
}

#[test]
fn start_every_row_by_tap_and_keys_and_the_find_line() {
    let mut d = desk();
    open_start(&mut d);
    let want: [(StartHit, Place); 4] = [
        (StartHit::Today, Place::Home),
        (StartHit::Item(4), Place::App(1)),
        (StartHit::Settings, Place::App(5)),
        (StartHit::Help, Place::NotYet(Name::of(b"Help"))),
    ];
    for (h, p) in want {
        start_draw(&mut d);
        let (x, y) = mid(d.shits.find(h).expect("drawn"));
        assert_eq!(place(stap(&mut d, x, y)), p, "{h:?}");
    }
    for id in START_LIST {
        start_draw(&mut d);
        let (x, y) = mid(d.shits.find(StartHit::Item(id)).unwrap());
        assert_eq!(place(stap(&mut d, x, y)), ITEMS[usize::from(id)].to);
    }
    for k in 0..6 {
        assert!(d.shits.find(StartHit::Recent(k)).is_some());
    }
    // The D-pad reaches every row and the strip.
    let mut seen = Vec::new();
    for _ in 0..14 {
        skey(&mut d, Key::Down);
        let h = d.sfsel;
        seen.push(h);
    }
    for _ in 0..6 {
        skey(&mut d, Key::Up);
    }
    for h in [
        StartHit::Find,
        StartHit::Today,
        StartHit::Programs,
        StartHit::Help,
    ] {
        assert!(seen.contains(&Some(h)), "{h:?} by the D-pad");
    }
    // A tap outside closes it.
    start_draw(&mut d);
    assert_eq!(
        d.start_event(Event::PenDown { x: 400, y: 300 }, &ctx(0)),
        Reply::Close
    );
    // The find line: typed, one found, Done opens it.
    let mut d = desk();
    open_start(&mut d);
    let (x, y) = mid(d.shits.find(StartHit::Find).unwrap());
    stap(&mut d, x, y);
    assert_eq!(d.keyboard(), Some(Field::Line));
    for &c in b"CALC" {
        d.start_event(Event::Char(char::from(c)), &ctx(0));
    }
    start_draw(&mut d);
    assert!(d.shits.find(StartHit::Item(9)).is_some());
    assert_eq!(place(d.start_event(Event::Done, &ctx(0))), Place::App(4));
    assert_eq!(d.keyboard(), None);
    // Two found: Done only closes the keyboard; a part of a name finds.
    open_start(&mut d);
    for &c in b"e" {
        d.start_event(Event::Char(char::from(c)), &ctx(0));
    }
    assert!(d.found().count() > 1);
    assert_eq!(d.start_event(Event::Done, &ctx(0)), Reply::Redraw);
    d.start_event(Event::Delete, &ctx(0));
    assert!(d.find.is_empty());
}

#[test]
fn programs_lists_everything_and_scrolls_to_the_last_by_the_keys() {
    let mut d = desk();
    open_start(&mut d);
    let (x, y) = mid(d.shits.find(StartHit::Programs).unwrap());
    stap(&mut d, x, y);
    assert_eq!(d.page, Page::Programs);
    let mut seen = Vec::new();
    for _ in 0..N_ITEMS + 2 {
        skey(&mut d, Key::Down);
        if let Some(StartHit::Item(id)) = d.sfsel {
            seen.push(id);
        }
    }
    for id in 0..N_ITEMS as u8 {
        assert!(
            seen.contains(&id),
            "{} by the D-pad",
            core::str::from_utf8(ITEMS[usize::from(id)].label).unwrap()
        );
    }
    // Half-Life is a program here too.
    assert!(seen.contains(&7));
    // Left goes back.
    for _ in 0..N_ITEMS + 2 {
        skey(&mut d, Key::Up);
    }
    skey(&mut d, Key::Left);
    skey(&mut d, Key::Left);
    assert_eq!(d.page, Page::Main);
}

#[test]
fn start_slides_in_only_with_motion() {
    let mut d = desk();
    d.start_opened();
    let mut f = Box::new(Frame::new());
    d.start_draw(&mut f, &ctx(0));
    assert!(
        d.shits.find(StartHit::Find).is_none(),
        "hidden before its first step"
    );
    assert_eq!(d.start_event(Event::Tick, &ctx(1000)), Reply::Animate);
    assert_eq!(d.start_event(Event::Tick, &ctx(1075)), Reply::Animate);
    assert!(d.slide_off(1075) > 0 && d.slide_off(1075) < START.w);
    assert_eq!(
        d.start_event(Event::Tick, &ctx(1000 + SLIDE_MS)),
        Reply::Redraw
    );
    assert_eq!(d.slide_off(5000), 0);
    // Motion None: there at once.
    let mut d = Box::new(Classic::new(System {
        motion: Motion::None,
        ..System::DEFAULT
    }));
    d.start_opened();
    start_draw(&mut d);
    assert!(d.shits.find(StartHit::Find).is_some());
}

#[test]
fn the_arrangement_is_kept_and_damage_is_refused() {
    let mut d = desk();
    d.move_icon(0, 4);
    d.remove_icon(2);
    d.small = true;
    d.widget = Widget::Small;
    d.open(9);
    let mut b = [0u8; KEEP];
    let n = d.keep(&mut b);
    assert!(n < KEEP);
    let mut e = desk();
    e.restore(&b[..n]);
    assert_eq!(e.desk(), d.desk());
    assert_eq!(
        (e.small, e.widget, e.recent, e.uses),
        (d.small, d.widget, d.recent, d.uses)
    );
    // Damaged or another version: the default stays.
    for bad in [
        &b[..n - 2],
        &[2u8, 0, 0][..],
        &[1u8, 0, 2, 3, 3][..],
        &[1u8, 0, 1, 99][..],
        &[][..],
    ] {
        let mut e = desk();
        e.restore(bad);
        assert_eq!(e.desk(), &DEFAULT_DESK, "{bad:?}");
    }
}

#[test]
fn the_icons_are_asked_for_by_size_and_cut_into_pictures() {
    // A store with the kit's classes, as the shell's (program side).
    let words = Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
    let pics: &'static Pics<'static> =
        Box::leak(Box::new(Pics::new(block, &rp_app::kit::PIC_CLASSES)));
    let cx = ctx_with(0, Some(pics));
    let mut d = desk();
    let file = |side: usize| -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..ICONS.len() {
            for _ in 0..side * side {
                v.extend_from_slice(&(0xFF00_0000u32 | i as u32).to_le_bytes());
            }
        }
        v
    };
    let mut asked = Vec::new();
    while let Some(a) = d.card_ask() {
        if a.what == b"CARDPLAY" {
            // the player asked once the icons are in (R708): no song
            assert_eq!(a.arg.get(), b"state");
            d.card_answer(true, b"S\n", &cx);
            continue;
        }
        assert_eq!(a.what, b"CARDPACK");
        let stem = a.arg.get().to_vec();
        asked.push(stem.clone());
        let body = match &stem[..] {
            b"DKI48" => file(48),
            b"DKI32" => file(32),
            b"DKI24" => file(24),
            b"DKIWX" => vec![0xFF; 64 * 64 * 4],
            // the music line's Play key, with no song (R810)
            b"MUSOP" => vec![0xFF; 64 * 64 * 4],
            s => panic!("{s:?}"),
        };
        d.card_answer(true, &body, &cx);
        assert!(asked.len() < 8, "never asks forever");
    }
    assert_eq!(
        asked,
        [&b"DKI48"[..], b"DKI32", b"DKI24", b"DKIWX", b"MUSOP"]
    );
    // Every desktop icon at 48, the strip at 32, the Start rows at 24.
    for &id in d.desk() {
        assert!(d.pics[0][usize::from(ITEMS[usize::from(id)].icon)].is_some());
    }
    for &id in &d.recent {
        assert!(d.pics[1][usize::from(ITEMS[usize::from(id)].icon)].is_some());
    }
    assert!(d.pics[2][usize::from(I_HELP)].is_some());
    assert!(d.wx_pic.is_some());
    // Only what is shown: nothing more at 48 than the desktop holds.
    assert_eq!(d.have(0).count_ones() as usize, d.desk().len());
    // Small icons: the 48s given back, the 32s asked for.
    d.small = true;
    let mut f = Box::new(Frame::new());
    d.draw(&mut f, &cx);
    assert_eq!(d.have(0), 0);
    let a = d.card_ask().unwrap();
    assert_eq!(a.arg.get(), b"DKI32");
    d.card_answer(true, &file(32), &cx);
    // nothing more but the player, asked again once the desktop is drawn
    let a = d.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"state"[..]));
    assert_eq!(d.card_answer(true, b"S\n", &cx), Reply::Nothing);
    assert!(d.card_ask().is_none());
    // A file the card lacks: drawn plainly, asked once.
    let mut d = desk();
    while d.card_ask().is_some() {
        d.card_answer(false, b"not on the card", &cx);
    }
    let f = draw(&mut d);
    assert!(!f.is_empty());
}

#[test]
fn the_home_and_start_fit_one_frame_with_room_for_the_keyboard() {
    let mut d = desk();
    let w = WeatherNow {
        place: Name::of(b"Seattle"),
        temp: 68,
        sky: Name::of(b"Partly cloudy"),
        high: 75,
        low: 52,
        icon: None,
        big: None,
        known: true,
    };
    d.weather(&w);
    let mut f = Box::new(Frame::new());
    let cx = ctx(0);
    assert!(d.bars(
        &mut f,
        Bars {
            title: Rect::new(0, 0, W, 36),
            softkeys: Rect::new(0, 600, W, 40),
            start_open: true,
        },
        &cx
    ));
    d.draw(&mut f, &cx);
    d.start_opened();
    d.slide_pending = false;
    d.start_draw(&mut f, &cx);
    // The shell's words and its keyboard take the rest (~80).
    assert!(f.len() < rp_draw::MAX_CMDS - 90, "{} commands", f.len());
}

/// The emulator's walks find Start's Settings row by drawing Start with
/// no motion (`xtask` `classic_settings`, 2026-12-11): that row is where
/// the default look's Start comes to rest, and a tap on its middle opens
/// Settings.
#[test]
fn start_settings_row_is_where_the_walks_tap() {
    let mut still = Classic::new(System {
        motion: rp_app::system::Motion::None,
        ..System::DEFAULT
    });
    still.start_opened();
    start_draw(&mut still);
    let r = still.settings_row().expect("Start drew its Settings row");
    let mut d = Classic::new(System::DEFAULT);
    open_start(&mut d);
    assert_eq!(d.settings_row(), Some(r));
    assert_eq!(
        stap(&mut d, r.x + r.w / 2, r.y + r.h / 2),
        Reply::Open(Place::App(5))
    );
}

/// R596, the third time (the owner, 2026-12-11: "the classic weather icon
/// has reverted to a small weather icon again, this needs to be permanently
/// fixed"): the 160 px sky is drawn whatever its shape. A square one (the
/// sun, 160 x 160) was refused by a `p.h <= 150` check and the 66 px one
/// drawn instead, so the widget shrank on every sunny day.
#[test]
fn the_large_widget_draws_the_160_px_sky_whatever_its_shape() {
    let store = Pics::new(
        Box::leak(vec![0u32; 160 * 160 + 160 * 100 + 66 * 66].into_boxed_slice()),
        &[(160, 160, 1), (160, 100, 1), (66, 66, 1)],
    );
    let small = store.alloc(66, 66).unwrap();
    for (w, h) in [(160, 160), (160, 100)] {
        let big = store.alloc(w, h).unwrap();
        let mut d = desk();
        d.weather(&WeatherNow {
            place: Name::of(b"Perryville"),
            temp: 59,
            sky: Name::of(b"Sunny"),
            high: 68,
            low: 43,
            icon: Some(small),
            big: Some(big),
            known: true,
        });
        let f = draw(&mut d);
        let drawn: Vec<(u16, u16)> = f
            .cmds()
            .filter_map(|c| match c {
                Cmd::Pic { pic, .. } => Some((pic.w, pic.h)),
                _ => None,
            })
            .collect();
        assert!(
            drawn.contains(&(w, h)),
            "the {w} x {h} sky not drawn: {drawn:?}"
        );
        assert!(
            !drawn.contains(&(66, 66)),
            "the 66 px sky drawn in its place ({w} x {h})"
        );
        // the big font's own degree sign (rp_weather::DEG_BIG)
        let said = f
            .cmds()
            .any(|c| matches!(c, Cmd::Text { text, .. } if f.text_of(*text) == b"59;"));
        assert!(said, "the temperature without its degree sign");
        store.free(big);
    }
}

/// WM5's Programs by its folders (R689 parity): each folder headed in one
/// list, its programs by name under it; every program under its own
/// heading, the D-pad walking the programs in that order and never
/// stopping on a heading.
#[test]
fn programs_are_headed_by_folder_and_walked_in_that_order() {
    let (rows, n, height) = program_rows();
    let mut head = None;
    let mut order = Vec::new();
    let mut last_label: Option<&[u8]> = None;
    for &(_, row) in &rows[..n] {
        match row {
            ListRow::Head(k) => {
                head = Some(FOLDERS[k].0);
                last_label = None;
            }
            ListRow::Item(id) => {
                let it = ITEMS[usize::from(id)];
                assert_eq!(Some(it.kind), head, "{:?} under its folder", it.label);
                assert!(last_label.is_none_or(|l| l < it.label), "by name");
                last_label = Some(it.label);
                order.push(id);
            }
        }
    }
    assert_eq!(order.len(), N_ITEMS, "every program once");
    let heads = rows[..n]
        .iter()
        .filter(|r| matches!(r.1, ListRow::Head(_)))
        .count();
    assert_eq!(height, N_ITEMS as u16 * ROW_H + heads as u16 * HEAD_H);
    // the D-pad's walk: the programs in the list's order
    let mut d = desk();
    open_start(&mut d);
    let (x, y) = mid(d.shits.find(StartHit::Programs).unwrap());
    stap(&mut d, x, y);
    let mut seen = Vec::new();
    for _ in 0..N_ITEMS + 4 {
        skey(&mut d, Key::Down);
        if let Some(StartHit::Item(id)) = d.sfsel
            && seen.last() != Some(&id)
        {
            seen.push(id);
        }
    }
    assert_eq!(seen, order);
}

/// R708, R810: Classic's music player line, under the weather widget with
/// the icons below it; its record turns and its meters move on ticks; its
/// keys are the player's words and the line itself opens the Music page.
/// os-0038 (the owner: "one time i went to classic mode and there was a
/// music widget, the second time i went there it was gone"; a game had
/// stopped the song between): it stays with no song, at the same place,
/// and goes only when Edit Today takes it off.
#[test]
fn the_music_line_stays_when_its_song_ends_and_edit_today_puts_it_on_and_off() {
    let words = Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
    let pics: &'static Pics<'static> =
        Box::leak(Box::new(Pics::new(block, &rp_app::kit::PIC_CLASSES)));
    let cx = ctx_with(0, Some(pics));
    let mut d = desk();
    let answer = |d: &mut Classic, play: &[u8]| {
        let mut asked = Vec::new();
        while let Some(a) = d.card_ask() {
            asked.push((a.what.to_vec(), a.arg.get().to_vec()));
            let body: Vec<u8> = match (a.what, a.arg.get()) {
                (b"CARDPLAY", b"state") => play.to_vec(),
                (b"CARDPLAY", _) => play.to_vec(),
                (b"CARDSONG", _) => b"Enjoy the Silence\nDepeche Mode\nViolator\n".to_vec(),
                (b"CARDPACK", s) if s.starts_with(b"MUSO") => {
                    let side = if s == b"MUSOB" || s == b"MUSON" {
                        40
                    } else {
                        64
                    };
                    vec![0xFF; side * side * 4]
                }
                _ => {
                    d.card_answer(false, b"", &cx);
                    continue;
                }
            };
            d.card_answer(true, &body, &cx);
            assert!(asked.len() < 40, "never asks forever");
        }
        asked
    };
    answer(&mut d, b"S\n");
    // no song: the line all the same, with Play alone
    let r0 = d.now_rect().expect("the line with no song");
    let icons = d.icons_top();
    assert!(icons >= r0.y + r0.h);
    let said = |d: &mut Classic| {
        let mut f = Box::new(Frame::new());
        d.draw(&mut f, &cx);
        f.cmds()
            .filter_map(|c| match c {
                Cmd::Text { text, .. } => Some(f.text_of(*text).to_vec()),
                _ => None,
            })
            .collect::<Vec<Vec<u8>>>()
    };
    let idle = said(&mut d);
    assert!(idle.iter().any(|w| w == b"Nothing playing"), "{idle:?}");
    assert_eq!(d.event(Event::Tick, &cx), Reply::Nothing, "still at rest");
    answer(&mut d, b"S\n");
    assert_eq!(d.tap(HomeHit::Now(1)), Reply::Redraw);
    let a = d.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"0"[..]));
    d.card_answer(false, b"", &cx);
    // a song plays: its words and its orbs read, nothing moved
    d.now.refresh();
    let asked = answer(&mut d, b"P 4 102 230 f0804c21\n");
    assert!(asked.iter().any(|(w, a)| w == b"CARDSONG" && a == b"4"));
    assert!(asked.iter().any(|(w, a)| w == b"CARDPACK" && a == b"MUSOH"));
    let r = d.now_rect().expect("the line");
    assert_eq!((r, d.icons_top()), (r0, icons));
    // drawn: the turning record, the song's words, eight meters
    let mut f = Box::new(Frame::new());
    d.draw(&mut f, &cx);
    let words: Vec<Vec<u8>> = f
        .cmds()
        .filter_map(|c| match c {
            Cmd::Text { text, .. } => Some(f.text_of(*text).to_vec()),
            _ => None,
        })
        .collect();
    assert!(
        words.iter().any(|w| w.starts_with(b"Enjoy the")),
        "{words:?}"
    );
    assert!(words.iter().any(|w| w.ends_with(b"1:42")), "{words:?}");
    // ticks: the meters up, motion asked for
    assert_eq!(d.event(Event::Tick, &cx), Reply::Animate);
    // Play or Pause is the player's word; the line opens Music
    assert_eq!(d.tap(HomeHit::Now(1)), Reply::Redraw);
    let a = d.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"pause"[..]));
    d.card_answer(true, b"H 4 102 230 00000000\n", &cx);
    // R1008: the Music page itself, never the carousel
    assert_eq!(
        d.tap(HomeHit::Now(3)),
        Reply::Open(Place::Page(rp_app::system::PAGE_MUSIC))
    );
    // a game stops the song: the line stays where it was
    d.now.refresh();
    answer(&mut d, b"S\n");
    assert_eq!((d.now_rect(), d.icons_top()), (Some(r0), icons));
    assert!(said(&mut d).iter().any(|w| w == b"Nothing playing"));
    // and is there in the desktop made again from what was saved (a switch
    // to the other look and back, a restart)
    let kept = |d: &Classic| {
        let mut b = [0u8; 64];
        let n = d.keep(&mut b);
        b[..n].to_vec()
    };
    let mut again = desk();
    again.restore(&kept(&d));
    assert_eq!(again.now_rect(), Some(r0));
    // Edit Today takes it off: no line, no questions, saved so
    d.menu = Menu::Desk(None);
    assert!(d.menu_rows().contains(&MenuRow::MusicLine));
    d.act(MenuRow::MusicLine);
    assert!(d.now_rect().is_none() && d.icons_top() < icons && d.kept_changed());
    said(&mut d);
    assert!(
        answer(&mut d, b"P 4 1 1 00000000\n")
            .iter()
            .all(|(w, _)| w != b"CARDPLAY")
    );
    again.restore(&kept(&d));
    assert!(again.now_rect().is_none());
    // and puts it back
    d.act(MenuRow::MusicLine);
    assert_eq!(d.now_rect(), Some(r0));
}

/// R779 M3b: a press on the desktop says where its lift opens, exactly:
/// every point of the screen pressed, the answer while down is the lift's
/// app when the lift opens one, and nothing when it doesn't.
#[test]
fn a_press_says_exactly_which_app_its_lift_opens() {
    let mut said = 0;
    for y in (0..640u16).step_by(12) {
        for x in (0..480u16).step_by(12) {
            let mut d = Classic::new(System::DEFAULT);
            draw(&mut d);
            d.event(Event::PenDown { x, y }, &ctx(0));
            let before = d.press_opens();
            let r = d.event(Event::PenUp { x, y }, &ctx(10));
            match (before, r) {
                (Some(Place::App(a)), Reply::Open(Place::App(b))) => {
                    assert_eq!(a, b, "at {x},{y}");
                    said += 1;
                }
                (Some(p), r) => assert_eq!(Reply::Open(p), r, "said {p:?} at {x},{y}"),
                (None, Reply::Open(Place::App(b))) => {
                    panic!("app {b} opened at {x},{y} without being said")
                }
                (None, _) => {}
            }
        }
    }
    assert!(said > 0, "some icon opens an app");
}

/// Every step of a turn taken, as the shell's clock takes them.
fn settle(d: &mut Classic) {
    for k in 1..60 {
        d.event(Event::Tick, &ctx(5_000 + k * 16));
        draw(d);
    }
    assert!(d.turn.is_none(), "at rest");
}

/// Edit Today > Pages > Add on the `right` (or left), then the ticks of the
/// Add list for `ids`, as the keys do it.
fn add_page(d: &mut Classic, right: bool, ids: &[u8]) {
    d.fsel = None;
    d.menu = Menu::Desk(Some(Sub::Pages));
    d.row = u8::from(right);
    key(d, Key::Enter);
    assert_eq!(d.menu, Menu::Desk(Some(Sub::Add)), "what to put on it");
    settle(d);
    for &id in ids {
        let r = d.hits.find(HomeHit::Row(MenuRow::Add(id))).expect("listed");
        assert!(r.y >= VIEW.y && r.bottom() <= VIEW.bottom(), "on the page");
        let (x, y) = mid(r);
        tap(d, x, y);
    }
    key(d, Key::SoftRight);
    assert_eq!(d.menu, Menu::None);
}

/// A stroke from `x0` to `x1` in steps of 10 ms, let go.
fn stroke(d: &mut Classic, x0: u16, x1: u16, steps: u16) -> i32 {
    let y = 500;
    d.event(Event::PenDown { x: x0, y }, &ctx(1000));
    for k in 1..=steps {
        let x = i32::from(x0) + (i32::from(x1) - i32::from(x0)) * i32::from(k) / i32::from(steps);
        d.event(
            Event::PenMove { x: x as u16, y },
            &ctx(1000 + u32::from(k) * 10),
        );
        draw(d);
    }
    let off = d.turn.map_or(0, |t| t.off);
    d.event(
        Event::PenUp { x: x1, y },
        &ctx(1000 + u32::from(steps) * 10),
    );
    off
}

/// R811 (the owner, kit os-0038: "multiple pages to the left and right of
/// the main page, to house icons"): made by the menu on either side, the
/// main one keeping its icons, its weather and its music line.
#[test]
fn pages_are_made_on_either_side_and_filled() {
    let mut d = desk();
    draw(&mut d);
    add_page(&mut d, true, &[0, 3]);
    assert_eq!((d.pages, d.at, d.main), (2, 1, 0));
    assert_eq!(d.desk(), &[0, 3]);
    assert!(d.widget_rect().is_none() && d.now_rect().is_none());
    d.show_page(0);
    settle(&mut d);
    add_page(&mut d, false, &[5]);
    assert_eq!((d.pages, d.at, d.main), (3, 0, 1));
    assert_eq!(d.page_ids(1), &DEFAULT_DESK);
    assert_eq!(d.page_ids(2), &[0, 3]);
    d.show_page(1);
    settle(&mut d);
    assert!(d.widget_rect().is_some());
    // Nothing put on one: it goes as the menu closes.
    add_page(&mut d, true, &[]);
    settle(&mut d);
    assert_eq!((d.pages, d.at, d.main), (3, 1, 1));
    assert_eq!(d.page_ids(2), &[0, 3]);
    // Five at most: the menu then offers none.
    d.insert_page(0);
    d.insert_page(0);
    d.menu = Menu::Desk(Some(Sub::Pages));
    assert_eq!(d.menu_rows(), &[MenuRow::PagesFull]);
}

/// "that you should be able to navigat to through the dpad or swipe to".
#[test]
fn a_swipe_and_the_d_pad_both_turn_the_pages() {
    let mut d = desk();
    draw(&mut d);
    add_page(&mut d, true, &[0, 1, 2, 3, 4, 5]);
    d.show_page(0);
    settle(&mut d);
    // 1:1 with the stylus, on past 120 px, back short of it.
    assert_eq!(stroke(&mut d, 400, 220, 60), -180);
    settle(&mut d);
    assert_eq!(d.at, 1);
    assert_eq!(stroke(&mut d, 100, 180, 60), 80);
    settle(&mut d);
    assert_eq!(d.at, 1, "a short slow one falls back");
    // A quick short one is a flick; past the last page it only gives.
    assert!(stroke(&mut d, 100, 160, 4) > 0);
    settle(&mut d);
    assert_eq!(d.at, 0);
    assert_eq!(stroke(&mut d, 100, 400, 20), 100, "a third as far");
    settle(&mut d);
    assert_eq!(d.at, 0);
    // The D-pad: over the edge the row is kept, inside the page it walks.
    draw(&mut d);
    d.fsel = Some(HomeHit::Icon(7));
    key(&mut d, Key::Right);
    settle(&mut d);
    assert_eq!(d.at, 1);
    let Some(HomeHit::Icon(k)) = d.fsel else {
        panic!("an icon focused")
    };
    assert_eq!(k % 4, 0, "the first column");
    key(&mut d, Key::Right);
    assert_eq!((d.at, d.fsel), (1, Some(HomeHit::Icon(k + 1))));
    key(&mut d, Key::Left);
    key(&mut d, Key::Left);
    settle(&mut d);
    assert_eq!(d.at, 0);
    let Some(HomeHit::Icon(k)) = d.fsel else {
        panic!("an icon focused")
    };
    assert_eq!(k % 4, 3, "the last column");
    // With nothing focused too, and no page that way changes nothing.
    d.fsel = None;
    key(&mut d, Key::Right);
    settle(&mut d);
    assert_eq!(d.at, 1);
    // One page: a stroke across is nothing, as before.
    let mut d = desk();
    draw(&mut d);
    assert_eq!(stroke(&mut d, 400, 200, 20), 0);
    assert!(d.turn.is_none());
}

/// An icon goes to another page in the hand (held at the screen's side) or
/// by Move's arrows, a page made for it past the last; emptied, it goes.
#[test]
fn an_icon_is_carried_to_another_page() {
    let mut d = desk();
    let (x, y) = icon_at(&mut d, 3);
    let id = d.desk()[3];
    hold(&mut d, x, y);
    d.event(Event::PenMove { x: x - 40, y }, &ctx(700));
    assert!(d.moving.is_some());
    d.event(Event::PenMove { x: 470, y }, &ctx(800));
    d.event(Event::Tick, &ctx(1300));
    assert_eq!(d.pages, 1, "not yet");
    d.event(Event::Tick, &ctx(1500));
    assert_eq!((d.pages, d.at, d.main), (2, 1, 0), "a page made");
    for k in 0..200 {
        d.event(Event::Tick, &ctx(1600 + k * 16));
    }
    assert_eq!(d.pages, 2, "held on: no page after page");
    d.event(Event::PenMove { x: 240, y: 200 }, &ctx(6000));
    d.event(Event::PenUp { x: 240, y: 200 }, &ctx(6010));
    assert_eq!(d.desk(), &[id]);
    assert!(!d.page_ids(0).contains(&id));
    // Back by the arrows: the page left empty goes.
    settle(&mut d);
    d.moving = Some(Moving { k: 0, pen: None });
    key(&mut d, Key::Left);
    assert_eq!((d.pages, d.at, d.main), (1, 0, 0));
    assert!(d.moving.is_some());
    key(&mut d, Key::Enter);
    settle(&mut d);
    assert_eq!(d.desk().len(), DEFAULT_DESK.len());
    // A page removed gives its icons back to the main one.
    add_page(&mut d, true, &[12, 0]);
    d.menu = Menu::Desk(Some(Sub::Pages));
    d.row = 2;
    key(&mut d, Key::Enter);
    settle(&mut d);
    assert_eq!((d.pages, d.at), (1, 0));
    assert_eq!(d.desk().len(), DEFAULT_DESK.len() + 1);
}

/// The pages are kept with the arrangement, whichever is shown; damaged,
/// the main one alone comes back.
#[test]
fn the_pages_are_kept() {
    let mut d = desk();
    draw(&mut d);
    add_page(&mut d, true, &[0, 3]);
    d.show_page(0);
    settle(&mut d);
    add_page(&mut d, false, &[7, 12]);
    let mut b = [0u8; KEEP];
    let n = d.keep(&mut b);
    let mut e = desk();
    e.restore(&b[..n]);
    assert_eq!((e.pages, e.at, e.main), (3, 1, 1), "Today first");
    for p in 0..3 {
        assert_eq!(e.page_ids(p), d.page_ids(p));
    }
    for cut in 1..5 {
        let mut e = desk();
        e.restore(&b[..n - cut]);
        assert_eq!((e.pages, e.at, e.main), (1, 0, 0));
        assert_eq!(e.desk(), &DEFAULT_DESK);
    }
    // All five, full: within what is kept.
    let mut d = desk();
    for _ in 0..4 {
        d.insert_page(1);
        d.desks[1] = Desk {
            n: N_ITEMS as u8,
            ids: core::array::from_fn(|i| i as u8),
        };
    }
    let n = d.keep(&mut b);
    let mut e = desk();
    e.restore(&b[..n]);
    assert_eq!(e.pages, 5);
    assert_eq!(e.page_ids(4).len(), N_ITEMS);
}

/// A turn's frame holds both pages within the frame's own limits, nothing
/// of either left of the screen.
#[test]
fn a_turn_draws_both_pages_in_one_frame() {
    let mut d = desk();
    draw(&mut d);
    add_page(&mut d, true, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    d.show_page(0);
    settle(&mut d);
    for off in [-1, -100, -240, -479] {
        d.turn = Some(Turn {
            off,
            from: off,
            t0: None,
            pen: None,
        });
        let f = draw(&mut d);
        assert!(!f.overflowed(), "{off}");
        let n = f
            .cmds()
            .filter(|c| matches!(c, Cmd::Text { text, .. } if f.text_of(*text) == b"Contacts"))
            .count();
        assert_eq!(n, 2, "on both pages");
    }
}

/// A store as the shell's, with today's appointments and tasks and the
/// owner's name: W3's gadgets read it.
fn glance_ctx() -> Ctx<'static, 'static> {
    use rp_pim::store::{Kind, Store, tag};
    let mem = vec![0u8; rp_pim::store::MEMORY].leak();
    let mut s = Store::new(mem);
    s.load_start(None);
    let today = 19_723;
    let appt = |s: &mut Store<'_>, title: &[u8], at: u32, more: &[(u8, &[u8])]| {
        let st = (rp_pim::date::start_of(today) + at).to_le_bytes();
        let ln = 60u32.to_le_bytes();
        let mut f = vec![
            (tag::TITLE, title),
            (tag::START, &st[..]),
            (tag::MINUTES, &ln[..]),
        ];
        f.extend_from_slice(more);
        s.put(Kind::Appointment, None, &f).unwrap();
    };
    let yes = 1u32.to_le_bytes();
    appt(&mut s, b"Standup", 9 * 60, &[]); // ended by noon
    appt(&mut s, b"Dentist", 15 * 60, &[]);
    appt(&mut s, b"Lawyer", 13 * 60, &[(tag::PRIVATE, &yes)]);
    let d = |v: i32| (v as u32).to_le_bytes();
    let (t0, t1) = (d(today), d(today - 2));
    s.put(
        Kind::Task,
        None,
        &[(tag::TITLE, b"Pay rent"), (tag::DUE, &t0)],
    )
    .unwrap();
    s.put(Kind::Task, None, &[(tag::TITLE, b"Taxes"), (tag::DUE, &t1)])
        .unwrap();
    let pim = Box::leak(Box::new(core::cell::RefCell::new(Some(s))));
    let mut cx = ctx(0);
    cx.pim = Some(pim);
    assert!(rp_app::menu::save(
        &cx,
        b"Owner",
        b"Sam Doe\x00555 0100\0\0\0"
    ));
    cx
}

#[test]
fn w3_gadgets_show_todays_glances_and_open_their_apps() {
    let cx = glance_ctx();
    let mut d = desk();
    d.widget = Widget::Gadgets;
    let mut f = Box::new(Frame::new());
    d.draw(&mut f, &cx);
    let g = d.glance;
    assert!(g.ready);
    let (key, t, n) = g.next.expect("an appointment still to come");
    assert_eq!(key, 13 * 60 + 1, "the next one, not the ended or the later");
    assert_eq!(
        &t[..usize::from(n)],
        b"Private appointment",
        "its title kept to Calendar"
    );
    assert_eq!((g.due, g.late), (2, 1));
    assert_eq!(&g.owner.0[..usize::from(g.owner.1)], b"Sam Doe");
    // The icons in three columns, clear of the column.
    assert_eq!(d.cols(), 3);
    let c = d.gadgets_rect().unwrap();
    for k in 0..u16::from(d.n) {
        let r = d.cell(k);
        assert!(r.x + r.w <= c.x, "icon {k} {r:?} clear of {c:?}");
    }
    // Everything on the page (the owner's rule, 2026-12-15).
    assert!(c.y + c.h <= d.content_h());
    // Each gadget opens its app.
    let places = [Place::Weather, Place::App(0), Place::App(2), Place::App(5)];
    for (k, p) in places.into_iter().enumerate() {
        let (x, y) = (c.x + 20, VIEW.y + c.y + k as u16 * 104 + 40);
        d.event(Event::PenDown { x, y }, &cx);
        assert_eq!(
            d.event(Event::PenUp { x, y }, &cx),
            Reply::Open(p),
            "gadget {k}"
        );
        let mut f = Box::new(Frame::new());
        d.draw(&mut f, &cx);
    }
    // The D-pad reaches them.
    let (nav, n) = d.home_nav();
    assert_eq!(
        nav[..n]
            .iter()
            .filter(|h| matches!(h.1, HomeHit::Gadget(_)))
            .count(),
        4
    );
    // Kept with the desktop.
    let mut b = [0u8; KEEP];
    let n = d.keep(&mut b);
    let mut e = desk();
    e.restore(&b[..n]);
    assert_eq!(e.widget, Widget::Gadgets);
}

#[test]
fn w3_draws_again_only_when_a_glance_changes() {
    use rp_pim::store::{Kind, tag};
    let cx = glance_ctx();
    let mut d = desk();
    d.widget = Widget::Gadgets;
    let mut f = Box::new(Frame::new());
    d.draw(&mut f, &cx);
    assert_eq!(
        d.event(Event::Tick, &cx),
        Reply::Nothing,
        "nothing changed: no frame"
    );
    // A task ticked done elsewhere.
    {
        let mut g = cx.pim.unwrap().borrow_mut();
        let s = g.as_mut().unwrap();
        let id = s.all(Kind::Task).next().unwrap().id;
        s.change(id, &[(tag::DONE, &1u32.to_le_bytes())]).unwrap();
    }
    assert_eq!(d.event(Event::Tick, &cx), Reply::Redraw);
}
