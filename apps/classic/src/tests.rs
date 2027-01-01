//! The Classic desktop driven as the D-pad and the stylus drive it (the
//! rule of 2026-12-03: every screen by both), its arrangement kept and
//! restored, and its pictures asked for and cut.

extern crate std;

use super::*;
use rp_app::desktop::KEEP;
use rp_app::dials::DIALS;
use rp_app::{Fonts, Look, Now, PanelArt, Pics, Shapes};
use rp_draw::{Font, Image};
use std::boxed::Box;
use std::string::String;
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
    blank: &ART,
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
        motion: rp_app::system::Motion::Full,
    }
}

fn ctx(ms: u32) -> Ctx<'static, 'static> {
    ctx_with(ms, None)
}

fn desk() -> Box<Classic> {
    let mut d = Box::new(Classic::new(System::DEFAULT));
    d.mine.none_there();
    d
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

/// Everything on the page shown, by item.
fn icons(d: &Classic) -> Vec<u8> {
    d.desk().icons().collect()
}

/// The number of item `id`'s icon (or a widget's) on the page shown.
fn nth(d: &Classic, id: u8) -> u8 {
    d.desk().find(id).expect("on the page")
}

/// Its cell.
fn cell_of(d: &Classic, id: u8) -> u8 {
    d.desk().get(nth(d, id)).unwrap().at
}

/// The middle of item `id`'s icon (or a widget's) on screen.
fn icon_at(d: &mut Classic, id: u8) -> (u16, u16) {
    draw(d);
    let k = nth(d, id);
    mid(d.hits.find(HomeHit::Tile(k)).expect("drawn"))
}

/// The clock run on until nothing moves.
fn run(d: &mut Classic, from: u32) {
    for k in 0..200 {
        let r = d.event(Event::Tick, &ctx(from + k * 16));
        draw(d);
        if r == Reply::Nothing {
            assert!(!d.quick());
            return;
        }
    }
    panic!("never at rest");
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
    for id in DEFAULT_DESK {
        let (x, y) = icon_at(&mut d, id);
        let want = ITEMS[usize::from(id)].to;
        assert_eq!(place(tap(&mut d, x, y)), want, "tap {id}");
    }
    // The D-pad: from nothing, the arrows reach every widget and icon, and
    // the centre opens what it is on.
    let mut d = desk();
    draw(&mut d);
    let mut reached = Vec::new();
    {
        use Key::{Down as D, Left as L, Right as R};
        // (the weather, the music, then the icons' rows)
        for k in [D, D, D, R, R, R, D, L, L, L, D, R, R, R] {
            key(&mut d, k);
            if let Some(h) = d.fsel
                && !reached.contains(&h)
            {
                reached.push(h);
            }
        }
    }
    for k in 0..d.desk().tiles().len() as u8 {
        assert!(reached.contains(&HomeHit::Tile(k)), "{k} by the D-pad");
    }
    // Up from the top: the shell's (Start).
    let mut d = desk();
    draw(&mut d);
    key(&mut d, Key::Down);
    assert_eq!(d.fsel, Some(HomeHit::Tile(nth(&d, Kind::Weather.id()))));
    assert_eq!(place(key(&mut d, Key::Enter)), Place::Weather);
    assert_eq!(key(&mut d, Key::Up), Reply::Nothing);
    assert_eq!(place(key(&mut d, Key::SoftLeft)), Place::App(0));
}

#[test]
fn half_life_is_on_the_desktop_and_starts_game_mode() {
    let mut d = desk();
    let id = ITEMS.iter().position(|i| i.label == b"Half-Life").unwrap() as u8;
    let (x, y) = icon_at(&mut d, id);
    assert_eq!(place(tap(&mut d, x, y)), Place::Game(0));
    // Counted, and first in Start's recent strip.
    assert_eq!(d.recent[0], 7);
    assert!(d.kept_changed());
    // Where the emulator's walk presses it.
    assert_eq!(mid(d.icon_at("Half-Life").unwrap()), (x, y));
}

/// R487: a pressed icon's label pill darkens the glass key under it; no
/// translucent fill shows the wallpaper through a panel, pressed or not,
/// for every icon, its menu and the desktop's (Frame::fill_through_panel).
#[test]
fn no_fill_shows_the_wallpaper_through_a_key() {
    let mut d = desk();
    assert_eq!(draw(&mut d).fill_through_panel(), None, "at rest");
    for k in DEFAULT_DESK {
        let (x, y) = icon_at(&mut d, k);
        d.event(Event::PenDown { x, y }, &ctx(0));
        let f = draw(&mut d);
        assert_eq!(f.fill_through_panel(), None, "icon {k} pressed");
        // No pill on the key: the words sit on its glass (2026-12-04:
        // a box behind them there is against the design).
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
    let k = nth(&d, 2);
    assert_eq!(d.menu, Menu::Icon(k));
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
        d.menu = Menu::Icon(k);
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
    d.menu = Menu::Icon(k);
    d.row = 0;
    for _ in 0..4 {
        key(&mut d, Key::Down);
    }
    key(&mut d, Key::Enter);
    assert_eq!(icons(&d).len(), 11);
    assert!(!icons(&d).contains(&2), "Notes gone");
    assert_eq!(cell_of(&d, 3), 15, "nothing else moved");
    // A tap outside closes a menu and does nothing else.
    d.menu = Menu::Icon(3);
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
    d.event(
        Event::PenMove {
            x: x + 30,
            y: y + 30,
        },
        &ctx(700),
    );
    assert!(d.moving.is_some_and(|m| m.grab.is_some()));
    assert_eq!(d.softkeys(), ("Done", "Cancel"));
    draw(&mut d);
    d.event(Event::PenMove { x: tx, y: ty }, &ctx(750));
    // The others are on their way at once, and drawn between places.
    for t in [766, 782, 798] {
        assert_eq!(d.event(Event::Tick, &ctx(t)), Reply::Animate);
        assert!(!draw(&mut d).overflowed());
    }
    assert_eq!(&icons(&d)[..6], &[1, 2, 3, 4, 5, 0]);
    // Carried back, everything is back; and there again.
    d.event(Event::PenMove { x, y }, &ctx(810));
    assert_eq!(icons(&d), DEFAULT_DESK);
    d.event(Event::PenMove { x: tx, y: ty }, &ctx(820));
    d.event(Event::PenUp { x: tx, y: ty }, &ctx(830));
    assert_eq!(&icons(&d)[..6], &[1, 2, 3, 4, 5, 0]);
    assert!(d.kept_changed());
    run(&mut d, 900);
    // Let go on the softkey that says Cancel: as it was.
    let before = *d.desk();
    let (x, y) = icon_at(&mut d, 3);
    hold(&mut d, x, y);
    d.event(Event::PenMove { x: 300, y: 80 }, &ctx(700));
    assert!(*d.desk() != before);
    d.event(Event::PenMove { x: 400, y: 620 }, &ctx(720));
    d.event(Event::PenUp { x: 400, y: 620 }, &ctx(740));
    assert!(*d.desk() == before && !d.kept_changed());
    // A plain drag without the hold moves nothing and opens nothing.
    let (x, y) = icon_at(&mut d, 3);
    d.event(Event::PenDown { x, y }, &ctx(0));
    d.event(Event::PenMove { x, y: y - 40 }, &ctx(20));
    assert_eq!(
        d.event(Event::PenUp { x, y: y - 40 }, &ctx(40)),
        Reply::Nothing
    );
    assert!(*d.desk() == before);
}

/// The move the user liked (2026-12-25): a widget carried by its middle
/// over another, which slides to where it was once it is half way over.
#[test]
fn a_widget_is_carried_and_what_it_lands_on_slides_away() {
    let mut d = desk();
    d.desks[0] = Desk::EMPTY;
    for (kind, at) in [(Kind::Next, 0), (Kind::Tasks, 2)] {
        let t = grid::Tile {
            at,
            size: Size::Small,
            ..grid::Tile::icon(kind.id())
        };
        d.desks[0] = d.desks[0].entered(t).unwrap().0;
    }
    let (x, y) = icon_at(&mut d, Kind::Next.id());
    hold(&mut d, x, y);
    // Short of half way it only follows; past it the other goes.
    d.event(Event::PenMove { x: x + 55, y }, &ctx(700));
    assert_eq!(cell_of(&d, Kind::Tasks.id()), 2);
    d.event(Event::PenMove { x: x + 200, y }, &ctx(720));
    assert_eq!(cell_of(&d, Kind::Tasks.id()), 0);
    // The other is between the two places on the way, never a jump.
    let mut xs = Vec::new();
    for t in 0..40 {
        d.event(Event::Tick, &ctx(730 + t * 16));
        draw(&mut d);
        let k = nth(&d, Kind::Tasks.id());
        xs.push(d.hits.find(HomeHit::Tile(k)).unwrap().x);
    }
    assert!(
        xs.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] < 70),
        "{xs:?}"
    );
    assert_eq!(xs.last(), Some(&0));
    let f = draw(&mut d);
    let lit = f
        .cmds()
        .filter(|c| matches!(c, Cmd::Outline { .. }))
        .count();
    assert_eq!(lit, 4, "where it lands, and its glow");
    d.event(Event::PenUp { x: x + 200, y }, &ctx(2000));
    run(&mut d, 2010);
    assert_eq!(cell_of(&d, Kind::Next.id()), 2);
}

#[test]
fn move_by_the_keys_walks_an_icon_through_the_grid() {
    let mut d = desk();
    draw(&mut d);
    // Edit Today with an icon focused: its menu; Move.
    for _ in 0..3 {
        key(&mut d, Key::Down);
    }
    let k = nth(&d, 0);
    assert_eq!(d.fsel, Some(HomeHit::Tile(k)));
    let pick = |d: &mut Classic| {
        key(d, Key::SoftRight);
        assert_eq!(d.menu, Menu::Icon(k));
        for _ in 0..3 {
            key(d, Key::Down);
        }
        key(d, Key::Enter);
        assert!(d.moving.is_some());
    };
    pick(&mut d);
    key(&mut d, Key::Right);
    key(&mut d, Key::Down);
    key(&mut d, Key::Enter);
    assert!(d.moving.is_none());
    assert_eq!(cell_of(&d, 0), 17, "one right, one down");
    assert_eq!(d.fsel, Some(HomeHit::Tile(k)), "still on it");
    run(&mut d, 0);
    // Cancel puts it, and all it moved, back.
    let before = *d.desk();
    pick(&mut d);
    key(&mut d, Key::Left);
    key(&mut d, Key::Up);
    assert!(*d.desk() != before);
    key(&mut d, Key::SoftRight);
    assert!(*d.desk() == before && d.moving.is_none());
    // A tap puts a key-carried icon down where it lands.
    d.lift(k, None);
    let (x, y) = icon_at(&mut d, 1);
    tap(&mut d, x, y);
    assert_eq!(cell_of(&d, 0), 12);
}

/// A widget by the D-pad alone: its strip, sized, moved, taken off.
#[test]
fn a_widget_s_strip_sizes_moves_and_removes_it() {
    let mut d = desk();
    draw(&mut d);
    key(&mut d, Key::Down);
    key(&mut d, Key::SoftRight);
    let w = Kind::Weather.id();
    assert_eq!(
        d.chosen,
        Some(Chosen {
            k: nth(&d, w),
            key: 0
        })
    );
    assert_eq!(d.softkeys().0, "Done");
    draw(&mut d);
    for s in [StripKey::Remove, StripKey::Size, StripKey::Grip] {
        let r = d.hits.find(HomeHit::Strip(s)).expect("drawn");
        assert!(r.right() <= W && r.bottom() <= VIEW.bottom());
    }
    // Size: Wide, then a tile, a strip, a square, wide again; the icons
    // stay whole each time.
    key(&mut d, Key::Down);
    let mut seen = Vec::new();
    for _ in 0..4 {
        key(&mut d, Key::Enter);
        run(&mut d, 0);
        seen.push(d.desk().get(nth(&d, w)).unwrap().size);
        assert_eq!(icons(&d).len(), 12);
    }
    assert_eq!(seen, [Size::One, Size::Strip, Size::Small, Size::Wide]);
    // The grip: the arrows carry it; past the music and back.
    key(&mut d, Key::Down);
    key(&mut d, Key::Enter);
    assert!(d.moving.is_some());
    key(&mut d, Key::Down);
    assert_eq!(cell_of(&d, w), 4);
    assert_eq!(cell_of(&d, Kind::Music.id()), 0);
    key(&mut d, Key::SoftLeft);
    run(&mut d, 0);
    // The X, by the stylus this time.
    let (x, y) = icon_at(&mut d, w);
    hold(&mut d, x, y);
    d.event(Event::PenUp { x, y }, &ctx(700));
    draw(&mut d);
    let (x, y) = mid(d.hits.find(HomeHit::Strip(StripKey::Remove)).unwrap());
    tap(&mut d, x, y);
    assert!(d.desk().find(w).is_none() && d.chosen.is_none());
    // A chosen one is dragged with no hold, by itself or by its grip.
    let m = Kind::Music.id();
    for grip in [false, true] {
        let (mut x, mut y) = icon_at(&mut d, m);
        d.chosen = Some(Chosen {
            k: nth(&d, m),
            key: 0,
        });
        draw(&mut d);
        if grip {
            (x, y) = mid(d.hits.find(HomeHit::Strip(StripKey::Grip)).unwrap());
        }
        d.event(Event::PenDown { x, y }, &ctx(0));
        d.event(Event::PenMove { x, y: y + 20 }, &ctx(10));
        assert!(d.moving.is_some(), "{grip}");
        d.event(Event::PenUp { x, y: y + 20 }, &ctx(20));
        run(&mut d, 30);
    }
}

/// The gallery (3A): every widget seen, sized and added by either hand.
#[test]
fn the_gallery_adds_every_widget_by_the_keys_and_the_stylus() {
    for (i, kind) in Kind::ALL.into_iter().enumerate() {
        for (s, &size) in kind.sizes().iter().enumerate() {
            // The keys: Edit Today, Add a widget, walked to.
            let mut d = desk();
            d.desks[0] = Desk::EMPTY;
            d.fsel = None;
            draw(&mut d);
            key(&mut d, Key::SoftRight);
            key(&mut d, Key::Down);
            key(&mut d, Key::Enter);
            assert_eq!(d.softkeys(), ("Cancel", "Add"));
            for _ in 0..i / 4 {
                key(&mut d, Key::Right);
                key(&mut d, Key::Right);
            }
            for _ in 0..i % 4 / 2 {
                key(&mut d, Key::Down);
            }
            for _ in 0..i % 2 {
                key(&mut d, Key::Right);
            }
            let Menu::Gallery(g) = d.menu else {
                panic!("the gallery")
            };
            assert_eq!(g.kind(), kind);
            if kind.sizes().len() > 1 {
                key(&mut d, Key::Enter);
                assert!(matches!(d.menu, Menu::Gallery(g) if g.sizes && g.kind() == kind));
            }
            for _ in 1..kind.sizes().len() {
                key(&mut d, Key::Left);
            }
            for _ in 0..s {
                key(&mut d, Key::Right);
            }
            key(&mut d, Key::Enter);
            let t = *d.desk().get(nth(&d, kind.id())).unwrap();
            assert_eq!((t.size, t.at), (size, 0), "{kind:?}");
            assert!(d.chosen.is_some() && d.kept_changed());
            // The stylus, on a page with something on it.
            let mut d = desk();
            d.desks[0] = first(&[0]);
            d.menu = Menu::Desk(None);
            d.act(MenuRow::NewWidget);
            draw(&mut d);
            for _ in 0..i / 4 {
                stroke_in_menu(&mut d);
            }
            for h in [
                HomeHit::Pick(i as u8),
                HomeHit::SizeKey(s as u8),
                HomeHit::AddIt,
            ] {
                let r = d.hits.find(h).unwrap_or_else(|| panic!("{h:?}"));
                assert!(r.right() <= W && r.bottom() <= VIEW.bottom());
                let (x, y) = mid(r);
                tap(&mut d, x, y);
            }
            assert_eq!(d.desk().get(nth(&d, kind.id())).unwrap().size, size);
        }
    }
}

/// The gallery with `kind` shown.
fn gallery_on(kind: Kind) -> Gallery {
    let mut g = Gallery::new();
    g.show(Kind::ALL.iter().position(|&k| k == kind).unwrap() as u8);
    g
}

/// A page with these widgets alone, each small.
fn widgets(d: &mut Classic, kinds: &[Kind]) {
    d.desks[0] = Desk::EMPTY;
    for kind in kinds {
        let t = grid::Tile {
            size: Size::Small,
            ..grid::Tile::icon(kind.id())
        };
        d.desks[0].add(t).unwrap();
    }
}

/// A page of these icons alone.
fn first(ids: &[u8]) -> Desk {
    let mut d = Desk::EMPTY;
    for &id in ids {
        d.add(grid::Tile::icon(id)).unwrap();
    }
    d
}

/// A stroke across the gallery: its next page.
fn stroke_in_menu(d: &mut Classic) {
    d.event(Event::PenDown { x: 400, y: 200 }, &ctx(0));
    d.event(Event::PenMove { x: 200, y: 200 }, &ctx(20));
    d.event(Event::PenUp { x: 100, y: 200 }, &ctx(40));
    draw(d);
}

/// No room on the page: the widget goes on the next, made for it; none on
/// five, and the gallery says so and adds nothing.
#[test]
fn a_widget_with_no_room_goes_to_a_page_that_has_it() {
    let mut d = desk();
    let mut g = gallery_on(Kind::Weather);
    for want in 1..PAGES as u8 {
        for _ in 0..3 {
            g.size = 3;
            d.menu = Menu::Gallery(g);
            key(&mut d, Key::SoftRight);
            settle(&mut d);
            assert_eq!(d.at, want);
        }
    }
    assert_eq!(d.pages, 5);
    d.kept_changed();
    d.menu = Menu::Gallery(g);
    key(&mut d, Key::SoftRight);
    assert!(matches!(d.menu, Menu::Gallery(g) if g.full));
    assert!(!d.kept_changed());
}

#[test]
fn the_desktop_menu_by_hold_and_by_edit_today_and_every_row() {
    let mut d = desk();
    draw(&mut d);
    // A hold on the wallpaper (below two rows of icons).
    d.desks[0] = home::first_page(Some(Size::Wide), false, true, &DEFAULT_DESK[..8], |_| ());
    draw(&mut d);
    hold(&mut d, 240, 580);
    d.event(Event::PenUp { x: 240, y: 580 }, &ctx(600));
    assert_eq!(d.menu, Menu::Desk(None));
    draw(&mut d);
    for m in [
        MenuRow::NewShortcut,
        MenuRow::NewWidget,
        MenuRow::NewFolder,
        MenuRow::ArrangeBy,
        MenuRow::AutoArrange,
        MenuRow::AlignGrid,
        MenuRow::IconSize,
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
    for _ in 0..3 {
        key(&mut d, Key::Down);
    }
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
        .icons()
        .map(|id| ITEMS[usize::from(id)].label)
        .collect();
    let mut sorted = labels.clone();
    sorted.sort_unstable();
    assert_eq!(labels, sorted);
    assert_eq!(d.arrange, Arrange::Name);
    // Left leaves a sub-menu, a softkey closes the menu.
    key(&mut d, Key::SoftRight);
    for _ in 0..6 {
        key(&mut d, Key::Down);
    }
    key(&mut d, Key::Right);
    assert_eq!(d.menu, Menu::Desk(Some(Sub::Size)));
    key(&mut d, Key::Left);
    assert_eq!(d.menu, Menu::Desk(None));
    assert_eq!(d.row, 6);
    key(&mut d, Key::Right);
    key(&mut d, Key::Down);
    key(&mut d, Key::Enter);
    assert!(d.small);
    // Properties > Restore default icons.
    d.take(0);
    key(&mut d, Key::SoftRight);
    for _ in 0..9 {
        key(&mut d, Key::Down);
    }
    key(&mut d, Key::Enter);
    assert_eq!(d.menu, Menu::Props);
    key(&mut d, Key::Enter);
    assert!(*d.desk() == *desk().desk());
    // Auto arrange keeps the order by name, and a move by hand ends it.
    key(&mut d, Key::SoftRight);
    for _ in 0..4 {
        key(&mut d, Key::Down);
    }
    key(&mut d, Key::Enter);
    assert!(d.auto);
    assert_eq!(ITEMS[usize::from(icons(&d)[0])].label, b"Browser");
    d.menu = Menu::None;
    d.lift(nth(&d, 5), None);
    key(&mut d, Key::Right);
    key(&mut d, Key::Enter);
    assert!(!d.auto);
    // Align to grid: always on (free placement isn't built), said so.
    d.menu = Menu::Desk(None);
    d.row = 5;
    // Align to grid: on as it comes, off and on again by its row.
    assert!(!d.free);
    key(&mut d, Key::Enter);
    assert!(d.free && d.menu == Menu::Desk(None));
    key(&mut d, Key::Enter);
    assert!(!d.free);
}

/// Nothing is ever off the bottom (the rule, 2026-12-15): a thirteenth
/// icon under the weather and the music goes on the next page.
#[test]
fn an_icon_with_no_room_goes_on_the_next_page() {
    let mut d = desk();
    draw(&mut d);
    d.menu = Menu::Desk(Some(Sub::Add));
    d.act(MenuRow::Add(WEATHER_ID));
    settle(&mut d);
    assert_eq!((d.pages, d.at), (2, 1));
    assert_eq!(icons(&d), [WEATHER_ID]);
    d.menu = Menu::None;
    draw(&mut d);
    key(&mut d, Key::Down);
    assert_eq!(place(key(&mut d, Key::Enter)), Place::Weather);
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
        motion: rp_app::system::Motion::None,
        ..System::DEFAULT
    }));
    d.start_opened();
    start_draw(&mut d);
    assert!(d.shits.find(StartHit::Find).is_some());
}

#[test]
fn the_arrangement_is_kept_and_damage_is_refused() {
    let mut d = desk();
    d.lift(nth(&d, 0), None);
    key(&mut d, Key::Down);
    key(&mut d, Key::Enter);
    d.take(nth(&d, 2));
    d.small = true;
    d.open(9);
    let mut b = [0u8; KEEP];
    let n = d.keep(&mut b);
    assert!(n < KEEP);
    let mut e = desk();
    e.restore(&b[..n]);
    assert!(*e.desk() == *d.desk());
    assert_eq!((e.small, e.recent, e.uses), (d.small, d.recent, d.uses));
    // Damaged or another version: the default stays.
    for bad in [
        &b[..n - 2],
        &[4u8, 0, 0][..],
        &[3u8, 0, 0][..],
        &[2u8, 0, 0][..],
        &[1u8, 0, 2, 3, 3][..],
        &[1u8, 0, 1, 99][..],
        &[][..],
    ] {
        let mut e = desk();
        e.restore(bad);
        assert!(*e.desk() == *desk().desk(), "{bad:?}");
    }
}

/// A desktop kept before the grid comes back as it looked: the icons in
/// their order under the weather at its size and the music, W3's column as
/// four tiles, a page's too many on one of their own, its side pages.
#[test]
fn a_desktop_from_before_the_grid_comes_back() {
    let old = |flags: u8, ids: &[u8], side: &[u8]| {
        let mut b = vec![1, flags, ids.len() as u8];
        b.extend_from_slice(ids);
        b.extend_from_slice(&DEFAULT_RECENT);
        b.extend_from_slice(&[7; OLD_ITEMS]);
        b.extend_from_slice(side);
        let mut d = desk();
        d.restore(&b);
        d
    };
    let ids = [3u8, 1, 4, 0, 5, 9, 2, 6];
    // Large, Small, Off, W3's column; the music on or (bit 6) off.
    let d = old(0, &ids, &[]);
    assert_eq!(icons(&d), ids);
    assert_eq!(d.desk().get(0).unwrap().size, Size::Wide);
    assert_eq!((cell_of(&d, Kind::Music.id()), cell_of(&d, 3)), (8, 12));
    assert_eq!(d.uses[..OLD_ITEMS], [7; OLD_ITEMS]);
    assert_eq!(d.uses[usize::from(LEGACYSYNC_ID)], 0);
    let d = old(1 << 1 | 1 << 6, &ids, &[]);
    assert_eq!(d.desk().get(0).unwrap().size, Size::Strip);
    assert!(!d.has(Kind::Music) && !d.now.shown());
    let d = old(2 << 1 | 1 << 6 | 1, &ids, &[]);
    assert_eq!((cell_of(&d, 3), d.small), (0, true));
    // (My Device's place is LegacySync's since, R940)
    let was: Vec<u8> = (0..=MY_DEVICE).collect();
    let d = old(3 << 1, &was, &[]);
    for (r, k) in (0u8..).zip([Kind::Weather, Kind::Next, Kind::Tasks, Kind::Owner]) {
        assert_eq!(cell_of(&d, k.id()), r * 4 + 3);
    }
    assert_eq!((d.pages, icons(&d)), (1, DEFAULT_DESK.to_vec()));
    // All thirteen under the large weather: one on a page of its own.
    let all: Vec<u8> = (0..OLD_ITEMS as u8).collect();
    let d = old(0, &all, &[]);
    assert_eq!((d.pages, icons(&d).len()), (2, 12));
    assert_eq!(d.desks[1].icons().collect::<Vec<_>>(), [12]);
    // Its side pages, the main one in the middle; damaged ones left out.
    let side = [3 | 1 << 4, 2, 7, 8, 1, 0];
    let d = old(0, &ids, &side);
    assert_eq!((d.pages, d.at, d.main), (3, 1, 1));
    assert_eq!(d.desks[0].icons().collect::<Vec<_>>(), [7, 8]);
    assert_eq!(d.desks[2].icons().collect::<Vec<_>>(), [0]);
    let d = old(0, &ids, &side[..4]);
    assert_eq!((d.pages, icons(&d)), (1, ids.to_vec()));
}

/// R940: a desktop the user arranged on the grid before LegacySync was a
/// program comes back cell for cell; only My Device, if it is there, is
/// LegacySync.
#[test]
fn an_arrangement_from_before_legacysync_comes_back_as_it_was() {
    for (ids, want) in [
        (&[11u8, 0, 5][..], &[LEGACYSYNC_ID, 0, 5][..]),
        (&[4, 0, 5], &[4, 0, 5]),
    ] {
        let mut d = desk();
        d.desks[0] = home::first_page(Some(Size::Strip), false, true, ids, |_| ());
        d.uses = core::array::from_fn(|k| k as u8);
        d.small = true;
        let mut b = [0u8; KEEP];
        let n = d.keep(&mut b);
        // as version 2 wrote it: a count for each of its thirteen
        let mut old = b[..n].to_vec();
        old[0] = 2;
        old.remove(8 + OLD_ITEMS);
        assert_eq!(old.remove(8 + N_ITEMS), 0, "none of the cards' own");
        let mut e = desk();
        e.restore(&old);
        assert_eq!(icons(&e), want);
        let cells = |d: &Classic| {
            d.desk()
                .tiles()
                .iter()
                .map(|t| (t.at, t.size))
                .collect::<Vec<_>>()
        };
        assert_eq!(cells(&e), cells(&d));
        assert_eq!((e.small, e.recent), (true, d.recent));
        assert_eq!(e.uses[..OLD_ITEMS], d.uses[..OLD_ITEMS]);
        // and kept again, it is this version's
        let n = e.keep(&mut b);
        let mut again = desk();
        again.restore(&b[..n]);
        assert!(*again.desk() == *e.desk());
    }
}

/// R940: LegacySync has its own icon, on a new desktop and in Start.
#[test]
fn legacysync_is_on_the_desktop_and_in_start() {
    let it = ITEMS[usize::from(LEGACYSYNC_ID)];
    assert_eq!(ICONS[usize::from(it.icon)], "LegacySync");
    assert_eq!(it.to, Place::App(rp_app::system::LEGACYSYNC));
    assert!(icons(&desk()).contains(&LEGACYSYNC_ID));
    let (rows, n, _) = program_rows(&mine::Mine::NEW);
    let row = |id| rows[..n].iter().any(|r| r.1 == ListRow::Item(id));
    assert!(row(LEGACYSYNC_ID) && row(MY_DEVICE));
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
    for id in d.desk().icons() {
        assert!(d.pics[0][usize::from(ITEMS[usize::from(id)].icon)].is_some());
    }
    for &id in &d.recent {
        assert!(d.pics[1][usize::from(ITEMS[usize::from(id)].icon)].is_some());
    }
    assert!(d.pics[2][usize::from(I_HELP)].is_some());
    assert!(d.big[0].is_some());
    // Only what is shown: nothing more at 48 than the desktop holds.
    assert_eq!(d.have(0).count_ones() as usize, d.desk().icons().count());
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

/// R596, the third time (2026-12-11): the 160 px sky is drawn whatever its
/// shape. A square one (the sun, 160 x 160) was refused by a `p.h <= 150`
/// check and the 66 px one drawn instead, so the widget shrank on every
/// sunny day.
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
            place: Name::of(b"Harborview"),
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
    let (rows, n, height) = program_rows(&mine::Mine::NEW);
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
/// os-0038 (the user; a game had stopped the song between): it stays with
/// no song, at the same place, and goes only when Edit Today takes it
/// off.
#[test]
fn the_music_widget_stays_when_its_song_ends_and_goes_only_by_hand() {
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
    let music = |d: &Classic| {
        d.desk()
            .find(Kind::Music.id())
            .map(|k| d.desk().get(k).unwrap().at)
    };
    assert_eq!(music(&d), Some(8), "the widget with no song");
    let k = nth(&d, Kind::Music.id());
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
    assert_eq!(d.tap(HomeHit::Key(k, 1)), Reply::Redraw);
    let a = d.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"0"[..]));
    d.card_answer(false, b"", &cx);
    // a song plays: its words and its orbs read, nothing moved
    d.now.refresh();
    let asked = answer(&mut d, b"P 4 102 230 f0804c21\n");
    assert!(asked.iter().any(|(w, a)| w == b"CARDSONG" && a == b"4"));
    assert!(asked.iter().any(|(w, a)| w == b"CARDPACK" && a == b"MUSOH"));
    assert_eq!(music(&d), Some(8));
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
    assert_eq!(d.tap(HomeHit::Key(k, 1)), Reply::Redraw);
    let a = d.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"pause"[..]));
    d.card_answer(true, b"H 4 102 230 00000000\n", &cx);
    // R1008: the Music page itself, never the carousel
    assert_eq!(
        d.tap(HomeHit::Tile(k)),
        Reply::Open(Place::Page(rp_app::system::PAGE_MUSIC))
    );
    // a game stops the song: the line stays where it was
    d.now.refresh();
    answer(&mut d, b"S\n");
    assert_eq!(music(&d), Some(8));
    assert!(said(&mut d).iter().any(|w| w == b"Nothing playing"));
    // and is there in the desktop made again from what was saved (a switch
    // to the other look and back, a restart)
    let kept = |d: &Classic| {
        let mut b = [0u8; KEEP];
        let n = d.keep(&mut b);
        b[..n].to_vec()
    };
    let mut again = desk();
    again.restore(&kept(&d));
    assert_eq!(music(&again), Some(8));
    // its strip takes it off: no widget, no questions, saved so
    d.chosen = Some(Chosen { k, key: 0 });
    key(&mut d, Key::Enter);
    assert!(music(&d).is_none() && !d.now.shown() && d.kept_changed());
    said(&mut d);
    assert!(
        answer(&mut d, b"P 4 1 1 00000000\n")
            .iter()
            .all(|(w, _)| w != b"CARDPLAY")
    );
    again.restore(&kept(&d));
    assert!(music(&again).is_none() && !again.now.shown());
    // and the gallery puts it back, where there is room
    let mut g = gallery_on(Kind::Music);
    g.size = 0;
    d.menu = Menu::Gallery(g);
    key(&mut d, Key::SoftRight);
    assert!(music(&d) == Some(8) && d.now.shown());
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

/// The wall's New page (Edit Today > Pages), then Add icons and the ticks
/// of its list for `ids`; put before the others unless `right`.
fn add_page(d: &mut Classic, right: bool, ids: &[u8]) {
    d.fsel = None;
    d.menu = Menu::Desk(None);
    d.act(MenuRow::Pages);
    draw(d);
    let n = d.pages;
    let (x, y) = mid(d.hits.find(HomeHit::Page(n)).expect("New page"));
    tap(d, x, y);
    assert_eq!((d.pages, d.at, d.menu), (n + 1, n, Menu::None));
    draw(d);
    if !ids.is_empty() {
        let (x, y) = mid(d.hits.find(HomeHit::NewIcons).unwrap());
        tap(d, x, y);
        draw(d);
    }
    for &id in ids {
        let r = d.hits.find(HomeHit::Row(MenuRow::Add(id))).expect("listed");
        assert!(r.y >= VIEW.y && r.bottom() <= VIEW.bottom(), "on the page");
        let (x, y) = mid(r);
        tap(d, x, y);
        draw(d);
    }
    d.menu = Menu::None;
    if !right {
        // The wall by the keys: picked up, to the front, put down, opened.
        key(d, Key::SoftRight);
        d.act(MenuRow::Pages);
        key(d, Key::Enter);
        assert_eq!(d.softkeys(), ("Done", "Cancel"));
        for _ in 0..n {
            key(d, Key::Left);
        }
        key(d, Key::Enter);
        run(d, 0);
        assert_eq!(d.at, 0);
        key(d, Key::SoftLeft);
    }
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

/// R811 (kit os-0038): made by the menu on either side, the main one
/// keeping its icons, its weather and its music.
#[test]
fn pages_are_made_on_either_side_and_filled() {
    let mut d = desk();
    draw(&mut d);
    add_page(&mut d, true, &[0, 3]);
    assert_eq!((d.pages, d.at, d.main), (2, 1, 0));
    assert_eq!(icons(&d), [0, 3]);
    assert!(!d.shows(|_| true), "no widget on it");
    d.show_page(0);
    settle(&mut d);
    add_page(&mut d, false, &[5]);
    assert_eq!((d.pages, d.at, d.main), (3, 0, 1));
    assert_eq!(d.desks[1].icons().collect::<Vec<_>>(), DEFAULT_DESK);
    assert_eq!(d.desks[2].icons().collect::<Vec<_>>(), [0, 3]);
    d.show_page(1);
    settle(&mut d);
    assert!(d.shows(|k| k == Kind::Weather));
    // Nothing put on one: it goes as it is left, and is never kept.
    add_page(&mut d, true, &[]);
    settle(&mut d);
    assert_eq!((d.pages, d.at), (4, 3));
    let mut b = [0u8; KEEP];
    let n = d.keep(&mut b);
    let mut e = desk();
    e.restore(&b[..n]);
    assert_eq!((e.pages, e.main), (3, 1));
    key(&mut d, Key::Left);
    settle(&mut d);
    assert_eq!((d.pages, d.at, d.main), (3, 2, 1));
    // Five at most: the menu then offers none.
    d.insert_page(0);
    d.insert_page(0);
    d.menu = Menu::Desk(None);
    d.act(MenuRow::Pages);
    draw(&mut d);
    assert_eq!(d.hits.find(HomeHit::Page(5)), None);
}

/// 2A, the pick (2026-12-25) there is always one more page, with its two
/// keys; left empty it is gone, and there is never a second.
#[test]
fn there_is_always_one_more_page() {
    for keys in [true, false] {
        let mut d = desk();
        draw(&mut d);
        assert!(d.one_more(), "the plus after the dots");
        if keys {
            // Past the furthest icon; not from one with others past it.
            d.fsel = Some(HomeHit::Tile(nth(&d, 1)));
            key(&mut d, Key::Right);
            assert_eq!((d.pages, d.fsel), (1, Some(HomeHit::Tile(nth(&d, 2)))));
            d.fsel = Some(HomeHit::Tile(nth(&d, 3)));
            key(&mut d, Key::Right);
        } else {
            stroke(&mut d, 400, 200, 30);
        }
        settle(&mut d);
        assert_eq!((d.pages, d.at), (2, 1));
        assert!(!d.one_more() && !d.kept_changed());
        // Its keys: the first has the D-pad.
        if !keys {
            key(&mut d, Key::Down);
        }
        assert_eq!(d.fsel, Some(HomeHit::NewWidget));
        key(&mut d, Key::Down);
        assert_eq!(d.fsel, Some(HomeHit::NewIcons));
        // Nothing past it.
        key(&mut d, Key::Right);
        assert_eq!(d.pages, 2);
        stroke(&mut d, 400, 200, 30);
        settle(&mut d);
        assert_eq!((d.pages, d.at), (2, 1));
        // Left empty: gone.
        stroke(&mut d, 100, 300, 30);
        settle(&mut d);
        assert_eq!((d.pages, d.at), (1, 0));
        // Come to again, and an icon put on it by its key: it stays.
        stroke(&mut d, 400, 200, 30);
        settle(&mut d);
        let (x, y) = mid(d.hits.find(HomeHit::NewIcons).unwrap());
        tap(&mut d, x, y);
        assert_eq!(d.menu, Menu::Desk(Some(Sub::Add)));
        d.act(MenuRow::Add(4));
        d.menu = Menu::None;
        d.show_page(0);
        settle(&mut d);
        assert_eq!(d.pages, 2);
        assert!(d.one_more() && d.kept_changed());
    }
}

/// .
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
    // A quick short one is a flick; before the first page it only gives.
    assert!(stroke(&mut d, 100, 160, 4) > 0);
    settle(&mut d);
    assert_eq!(d.at, 0);
    assert_eq!(stroke(&mut d, 100, 400, 20), 100, "a third as far");
    settle(&mut d);
    assert_eq!(d.at, 0);
    // The D-pad: over the edge the row is kept, inside the page it walks.
    draw(&mut d);
    let nth_id = |d: &Classic, h: Option<HomeHit>| match h {
        Some(HomeHit::Tile(k)) => d.desk().get(k).unwrap().at,
        h => panic!("{h:?}, not an icon"),
    };
    d.fsel = Some(HomeHit::Tile(nth(&d, 7)));
    key(&mut d, Key::Right);
    settle(&mut d);
    assert_eq!(d.at, 1);
    // (row 4 has nothing there: the nearest row that has)
    assert_eq!(nth_id(&d, d.fsel), 4, "the first column");
    key(&mut d, Key::Right);
    assert_eq!((d.at, nth_id(&d, d.fsel)), (1, 5));
    key(&mut d, Key::Left);
    key(&mut d, Key::Left);
    settle(&mut d);
    assert_eq!(d.at, 0);
    let k = nth_id(&d, d.fsel);
    assert!(k == 0 || k % 4 == 3, "against the right side: {k}");
    // With nothing focused too, and no page that way changes nothing.
    d.fsel = None;
    key(&mut d, Key::Right);
    settle(&mut d);
    assert_eq!(d.at, 1);
}

/// An icon goes to another page in the hand (held at the screen's side) or
/// by Move's arrows, a page made for it past the last; emptied, it goes.
#[test]
fn an_icon_is_carried_to_another_page() {
    let mut d = desk();
    let (x, y) = icon_at(&mut d, 3);
    let id = 3;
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
    d.event(Event::PenMove { x: 300, y: 200 }, &ctx(6000));
    d.event(Event::PenUp { x: 300, y: 200 }, &ctx(6010));
    assert_eq!(icons(&d), [id]);
    assert_eq!(cell_of(&d, id), 6, "where it was let go");
    assert!(d.desks[0].find(id).is_none());
    // Back by the arrows: the page left empty goes.
    settle(&mut d);
    d.lift(0, None);
    for _ in 0..3 {
        key(&mut d, Key::Left);
    }
    assert_eq!((d.at, d.main), (0, 0));
    assert!(d.moving.is_some());
    key(&mut d, Key::Enter);
    settle(&mut d);
    assert_eq!(d.pages, 1);
    assert_eq!(icons(&d).len(), DEFAULT_DESK.len());
    // Carried over and Cancel: back where it was, on its own page.
    let before = *d.desk();
    d.lift(nth(&d, 5), None);
    for _ in 0..4 {
        key(&mut d, Key::Right);
    }
    assert_eq!((d.pages, d.at), (2, 1));
    key(&mut d, Key::SoftRight);
    settle(&mut d);
    assert_eq!((d.pages, d.at), (1, 0));
    assert!(*d.desk() == before);
    // A page removed gives its icons back to the main one.
    d.take(nth(&d, 3));
    add_page(&mut d, true, &[12, 0]);
    key(&mut d, Key::SoftRight);
    d.act(MenuRow::Pages);
    assert_eq!(d.softkeys(), ("Done", "Remove"));
    key(&mut d, Key::SoftRight);
    run(&mut d, 0);
    assert_eq!(d.softkeys(), ("Done", ""), "Today's stays");
    key(&mut d, Key::SoftLeft);
    // (Calendar was there already; Weather had no room there)
    assert_eq!((d.at, icons(&d).len()), (0, DEFAULT_DESK.len()));
}

/// The pages are kept with the arrangement, whichever is shown; damaged,
/// the default comes back whole.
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
        assert!(e.desks[p] == d.desks[p]);
    }
    for cut in 1..n {
        let mut e = desk();
        e.restore(&b[..n - cut]);
        assert_eq!((e.pages, e.at, e.main), (1, 0, 0));
        assert!(*e.desk() == *desk().desk());
    }
    // As the version before the cards' own kept it.
    let mut old = b[..n].to_vec();
    old[0] = 3;
    old.remove(9 + N_ITEMS);
    let mut e = desk();
    e.restore(&old);
    assert!(e.desks[..3] == d.desks[..3] && e.mine.news && !e.free);
    // Every cell of five pages a widget: within what is kept.
    let mut d = desk();
    let mut full = Desk::EMPTY;
    for k in 0..grid::CELLS {
        let kind = [Kind::Weather, Kind::Next, Kind::Tasks][k % 3];
        full.add(grid::Tile::icon(kind.id())).unwrap();
    }
    d.pages = 5;
    d.desks = [full; PAGES];
    let n = d.keep(&mut b);
    assert_eq!(n, 389);
    let mut e = desk();
    e.restore(&b[..n]);
    assert!(e.pages == 5 && e.desks[4] == full);
}

/// An arrangement a newer system kept, with widgets this one hasn't: every
/// page comes back with all the rest in place.
#[test]
fn a_newer_system_s_widgets_are_left_out_and_nothing_else() {
    let mut d = desk();
    draw(&mut d);
    let mut mixed = Desk::EMPTY;
    for id in [
        0,
        grid::WIDGET | 60,
        3,
        Kind::Next.id(),
        grid::WIDGET | 61,
        7,
    ] {
        mixed.add(grid::Tile::icon(id)).unwrap();
    }
    d.pages = 3;
    (d.desks[1], d.desks[2]) = (mixed, mixed);
    let mut b = [0u8; KEEP];
    let n = d.keep(&mut b);
    let mut e = desk();
    e.restore(&b[..n]);
    assert_eq!((e.pages, e.main), (3, d.main));
    assert!(e.desks[0] == d.desks[0]);
    for p in [1, 2] {
        let ids: Vec<_> = e.desks[p].tiles().iter().map(|t| (t.id, t.at)).collect();
        let were: Vec<_> = (mixed.tiles().iter())
            .filter(|t| t.id < grid::WIDGET | 60)
            .map(|t| (t.id, t.at))
            .collect();
        assert_eq!(ids, were);
    }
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
        // (the main page's is there whether or not it is left of the screen)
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

/// W3's column, now four tiles any page can have (R1146).
#[test]
fn the_organizer_s_widgets_show_today_and_open_their_apps() {
    let cx = glance_ctx();
    for size in [Size::One, Size::Small] {
        let mut d = desk();
        d.desks[0] = Desk::EMPTY;
        let kinds = [Kind::Weather, Kind::Next, Kind::Tasks, Kind::Owner];
        for kind in kinds {
            let t = grid::Tile {
                size,
                ..grid::Tile::icon(kind.id())
            };
            d.desks[0].add(t).unwrap();
        }
        let mut f = Box::new(Frame::new());
        d.draw(&mut f, &cx);
        let g = d.glance;
        assert!(g.ready);
        let words = |l: &widget::Line| l.0[..usize::from(l.1)].to_vec();
        let (key, t) = g.next[0].expect("an appointment still to come");
        assert_eq!(key, 13 * 60 + 1, "the next one, not the ended or the later");
        assert_eq!(
            words(&t),
            b"Private appointment",
            "its title Calendar's own"
        );
        let (key, t) = g.next[1].expect("and the one after");
        assert_eq!((key, words(&t)), (15 * 60 + 1, b"Dentist".to_vec()));
        assert_eq!((g.due, g.late), (2, 1));
        assert_eq!(words(&g.owner), b"Sam Doe");
        // Each opens its app, by the stylus and the D-pad.
        let places = [Place::Weather, Place::App(0), Place::App(2), Place::App(5)];
        for (k, p) in (0u8..).zip(places) {
            let (x, y) = mid(d.hits.find(HomeHit::Tile(k)).unwrap());
            d.event(Event::PenDown { x, y }, &cx);
            assert_eq!(d.event(Event::PenUp { x, y }, &cx), Reply::Open(p));
            d.fsel = Some(HomeHit::Tile(k));
            assert_eq!(d.event(Event::Key(Key::Enter), &cx), Reply::Open(p));
        }
        assert_eq!(d.home_nav().1, 5, "and the dots");
    }
}

#[test]
fn the_organizer_s_widgets_draw_again_only_when_they_change() {
    use rp_pim::store::{Kind, tag};
    let cx = glance_ctx();
    let mut d = desk();
    d.desks[0] = home::first_page(None, true, false, &[], |_| ());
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

/// 2B, the pick behind the dots: every page small, in the order they
/// are dragged into, by either hand; a page taken off by its X.
#[test]
fn the_page_wall_orders_removes_and_opens_pages() {
    let mut d = desk();
    draw(&mut d);
    for ids in [[1u8], [2], [3]] {
        add_page(&mut d, true, &ids);
    }
    d.kept_changed();
    let order = |d: &Classic| -> Vec<Vec<u8>> {
        (0..usize::from(d.pages))
            .map(|p| d.desks[p].icons().collect())
            .collect()
    };
    let main = DEFAULT_DESK.to_vec();
    d.show_page(0);
    settle(&mut d);
    // The dots: Down past the last row and Enter, or a tap; and shut again.
    for _ in 0..8 {
        key(&mut d, Key::Down);
    }
    assert_eq!(d.fsel, Some(HomeHit::Dots));
    key(&mut d, Key::Enter);
    assert!(matches!(d.menu, Menu::Wall(_)));
    let (x, y) = mid(home::DOTS);
    tap(&mut d, x, y);
    assert_eq!(d.menu, Menu::None);
    tap(&mut d, x, y);
    assert!(matches!(d.menu, Menu::Wall(_)));
    assert!(!draw(&mut d).overflowed());
    // The first dragged to the third's place: the ones between slide.
    let at = |d: &Classic, p: u8| mid(d.hits.find(HomeHit::Page(p)).unwrap());
    let ((x, y), (tx, ty)) = (at(&d, 0), at(&d, 2));
    d.event(Event::PenDown { x, y }, &ctx(0));
    d.event(Event::PenMove { x: x + 20, y }, &ctx(20));
    d.event(Event::PenMove { x: tx, y: ty }, &ctx(40));
    assert!(d.event(Event::Tick, &ctx(56)) == Reply::Animate);
    assert!(!draw(&mut d).overflowed());
    d.event(Event::PenUp { x: tx, y: ty }, &ctx(60));
    run(&mut d, 70);
    let want = [vec![1], vec![2], main.clone(), vec![3]];
    assert_eq!((order(&d), d.main, d.at), (want.to_vec(), 2, 2));
    assert!(d.kept_changed());
    // By the arrows, then Cancel: nothing changed.
    key(&mut d, Key::Enter);
    key(&mut d, Key::Up);
    key(&mut d, Key::SoftRight);
    run(&mut d, 0);
    assert_eq!(order(&d), want.to_vec());
    // Its X; the one shown stays shown.
    let (x, y) = mid(d.hits.find(HomeHit::PageX(0)).unwrap());
    tap(&mut d, x, y);
    run(&mut d, 0);
    assert_eq!((order(&d), d.main, d.at), (want[1..].to_vec(), 1, 1));
    assert_eq!(d.hits.find(HomeHit::PageX(1)), None, "never Today's");
    // A tap opens a page; so does the centre twice.
    let (x, y) = at(&d, 0);
    tap(&mut d, x, y);
    assert_eq!((d.at, d.menu), (0, Menu::None));
    d.act(MenuRow::Pages);
    key(&mut d, Key::Right);
    key(&mut d, Key::Enter);
    key(&mut d, Key::Enter);
    assert_eq!((d.at, d.menu), (1, Menu::None));
    assert_eq!(order(&d), want[1..].to_vec());
}

/// The options window (3A): the way a widget is shown, changed live behind
/// it, kept or undone.
#[test]
fn a_widget_s_options_change_it_at_once_and_are_kept_or_undone() {
    let opt = |d: &Classic, k: Kind| d.desk().get(nth(d, k.id())).unwrap().opt;
    for kind in Kind::ALL.into_iter().filter(|k| !k.ways().is_empty()) {
        let mut d = desk();
        widgets(&mut d, &[kind]);
        draw(&mut d);
        d.kept_changed();
        d.fsel = Some(HomeHit::Tile(0));
        // By the keys: Edit Today, Options, the other way, Save.
        key(&mut d, Key::SoftRight);
        assert_eq!(d.softkeys(), ("Done", "Options"));
        key(&mut d, Key::SoftRight);
        assert_eq!(d.softkeys(), ("Cancel", "Save"));
        key(&mut d, Key::Right);
        assert_eq!(opt(&d, kind), 1, "live behind the window");
        key(&mut d, Key::SoftLeft);
        assert_eq!((opt(&d, kind), d.kept_changed()), (0, false));
        // The stylus: the strip's key, the way, Save on its softkey.
        draw(&mut d);
        let (x, y) = mid(d.hits.find(HomeHit::Strip(StripKey::Options)).unwrap());
        tap(&mut d, x, y);
        draw(&mut d);
        let (x, y) = mid(d.hits.find(HomeHit::Way(1)).unwrap());
        tap(&mut d, x, y);
        key(&mut d, Key::SoftRight);
        assert_eq!((opt(&d, kind), d.kept_changed()), (1, true));
        // Its X undoes.
        d.menu = Menu::Options(1);
        d.set_way(0);
        d.tap(HomeHit::Away);
        assert_eq!((opt(&d, kind), d.menu), (1, Menu::None));
        // Kept.
        let mut b = [0u8; KEEP];
        let n = d.keep(&mut b);
        let mut e = desk();
        e.restore(&b[..n]);
        assert_eq!(opt(&e, kind), 1);
    }
}

/// The timer: set by either hand, it is an alarm of the organizer's (so it
/// rings from standby), its minutes left drawn as each passes.
#[test]
fn the_timer_is_an_alarm_set_and_stopped_by_either_hand() {
    let mut cx = glance_ctx();
    let mut d = desk();
    widgets(&mut d, &[Kind::Timer]);
    let mut f = Box::new(Frame::new());
    d.draw(&mut f, &cx);
    let now = widget::minutes(cx.now);
    let rings = |cx: &Ctx| {
        let g = cx.pim.unwrap().borrow();
        rp_pim::alarm::timer(g.as_ref().unwrap(), now)
    };
    // The D-pad: Right goes into its keys, then among them.
    let press = |d: &mut Classic, cx: &Ctx, k: Key| {
        let r = d.event(Event::Key(k), cx);
        d.draw(&mut Box::new(Frame::new()), cx);
        r
    };
    d.fsel = Some(HomeHit::Tile(0));
    press(&mut d, &cx, Key::Right);
    assert_eq!(d.fsel, Some(HomeHit::Key(0, 0)));
    press(&mut d, &cx, Key::Right);
    press(&mut d, &cx, Key::Enter);
    assert_eq!(widget::timer_minutes(d.desk().get(0).unwrap().opt), 15);
    press(&mut d, &cx, Key::Down);
    press(&mut d, &cx, Key::Enter);
    assert_eq!(rings(&cx), Some(now + 15));
    assert_eq!(d.glance.timer, Some(now + 15));
    // The minute passes: drawn again; at its time, off.
    cx.now.minute += 1;
    assert_eq!(d.event(Event::Tick, &cx), Reply::Redraw);
    d.draw(&mut f, &cx);
    cx.now.minute += 14;
    d.draw(&mut f, &cx);
    assert_eq!(d.glance.timer, None);
    // The stylus: started, and stopped.
    cx.now.minute -= 15;
    d.draw(&mut f, &cx);
    let (x, y) = mid(d.hits.find(HomeHit::Key(0, 2)).unwrap());
    for on in [false, true] {
        d.event(Event::PenDown { x, y }, &cx);
        d.event(Event::PenUp { x, y }, &cx);
        d.draw(&mut f, &cx);
        assert_eq!(rings(&cx).is_some(), on);
    }
    // One timer at most, and never among Settings' alarms.
    let g = cx.pim.unwrap().borrow();
    let mut a = [rp_pim::alarm::Alarm::NEW; rp_pim::alarm::MAX];
    assert_eq!(rp_pim::alarm::list(g.as_ref().unwrap(), &mut a), 0);
}

/// The clock ages at the minute and the calendar at midnight; the battery's
/// charge is drawn as it is told. At rest nothing else is.
#[test]
fn the_instruments_are_drawn_again_only_as_their_facts_change() {
    for (kind, minute, day) in [
        (Kind::Clock, true, true),
        (Kind::Calendar, false, true),
        (Kind::Battery, false, false),
    ] {
        let mut d = desk();
        widgets(&mut d, &[kind]);
        let mut cx = ctx(0);
        d.draw(&mut Box::new(Frame::new()), &cx);
        assert_eq!(d.event(Event::Tick, &cx), Reply::Nothing);
        cx.now.minute += 1;
        assert_eq!(
            d.event(Event::Tick, &cx) == Reply::Redraw,
            minute,
            "{kind:?}"
        );
        cx.now.day += 1;
        assert_eq!(d.event(Event::Tick, &cx) == Reply::Redraw, day, "{kind:?}");
        // The charge: a battery widget's alone.
        d.draw(&mut Box::new(Frame::new()), &cx);
        let mut sys = d.sys;
        sys.charge = Some((81, true));
        d.system(&sys);
        let told = d.event(Event::Tick, &cx) == Reply::Redraw;
        assert_eq!(told, kind == Kind::Battery);
    }
}

/// Memory and Storage ask once for both, count the card a piece a
/// question, and ask again for the memory alone ten minutes on.
#[test]
fn the_memory_and_the_card_are_asked_for_once_and_shown() {
    let mut d = desk();
    widgets(&mut d, &[Kind::Memory, Kind::Storage]);
    d.missing = u8::MAX;
    let mut cx = ctx(0);
    let mut f = Box::new(Frame::new());
    d.draw(&mut f, &cx);
    let body = |all: u64, free: u64, whole: bool| {
        let mut b = Vec::new();
        b.extend(all.to_le_bytes());
        b.extend(free.to_le_bytes());
        b.push(u8::from(whole));
        b.extend((16u32 << 20).to_le_bytes());
        b.extend((64u32 << 20).to_le_bytes());
        b
    };
    let ask = |d: &mut Classic| d.card_ask().map(|a| (a.what, a.arg.get().to_vec()));
    let space = |n: &[u8]| Some((&b"CARDSPACE"[..], n.to_vec()));
    assert_eq!(ask(&mut d), space(b"0"));
    assert_eq!(ask(&mut d), None, "one at a time");
    d.card_answer(true, &body(32 << 30, 1 << 30, false), &cx);
    assert_eq!(ask(&mut d), space(b"1"), "counted on");
    d.card_answer(true, &body(32 << 30, 8 << 30, true), &cx);
    assert_ne!(ask(&mut d), space(b"1"), "whole: no more");
    // (the music's own question, answered: one is out at a time)
    d.card_answer(false, &[], &cx);
    d.draw(&mut f, &cx);
    let w = words(&f);
    for s in ["75", "8.0 GB free", "16 MB free"] {
        assert!(w.iter().any(|x| x == s), "{s} in {w:?}");
    }
    // Ten minutes on, the memory alone; and with no widget, never.
    cx.now.minute += 10;
    d.event(Event::Tick, &cx);
    assert_eq!(ask(&mut d), space(b"1"));
    d.card_answer(true, &body(0, 0, true), &cx);
    d.draw(&mut f, &cx);
    assert!(words(&f).iter().any(|x| x == "No card in"));
    widgets(&mut d, &[Kind::Clock]);
    cx.now.minute += 10;
    d.event(Event::Tick, &cx);
    assert_ne!(ask(&mut d).map(|a| a.0), Some(&b"CARDSPACE"[..]));
}

/// The Wireless widget's two switches, by both hands, and what it says.
#[test]
fn the_wireless_widget_says_the_network_and_switches_each_radio() {
    use rp_app::radio::{Ask, BtNow, Now, WifiNow};
    let mut d = desk();
    widgets(&mut d, &[Kind::Wireless]);
    let mut name = [0u8; 32];
    name[..4].copy_from_slice(b"Home");
    let mut sys = d.sys;
    sys.radios = Now {
        wifi: WifiNow::Joined {
            name,
            len: 4,
            addr: [0; 4],
        },
        bt: BtNow::Off,
    };
    d.system(&sys);
    let cx = ctx(0);
    assert_eq!(d.event(Event::Tick, &cx), Reply::Redraw);
    let mut f = Box::new(Frame::new());
    d.draw(&mut f, &cx);
    let w = words(&f);
    assert!(w.iter().any(|x| x == "Home") && w.iter().any(|x| x == "Off"));
    assert_eq!(d.event(Event::Tick, &cx), Reply::Nothing);
    d.fsel = Some(HomeHit::Tile(0));
    key(&mut d, Key::Right);
    key(&mut d, Key::Enter);
    assert_eq!(d.radio_ask(), Some(Ask::WifiPower(false)));
    assert_eq!(d.radio_ask(), None);
    let (x, y) = mid(d.hits.find(HomeHit::Key(0, 1)).unwrap());
    tap(&mut d, x, y);
    assert_eq!(d.radio_ask(), Some(Ask::Power(true)));
}

/// The puzzle played by the arrows and the stylus, its picture asked for
/// once and its slide over by itself.
#[test]
fn the_puzzle_is_mixed_and_slid_by_both_hands() {
    let mut d = desk();
    widgets(&mut d, &[Kind::Puzzle]);
    d.missing = u8::MAX;
    draw(&mut d);
    let a = d.card_ask().unwrap();
    assert_eq!((a.what, a.arg.get()), (&b"CARDPACK"[..], &b"WPTBI"[..]));
    d.card_answer(false, &[], &ctx(0));
    draw(&mut d);
    assert_ne!(d.card_ask().map(|a| a.what), Some(&b"CARDPACK"[..]));
    // The arrows: into the pieces, down the middle, 7 slides right.
    d.fsel = Some(HomeHit::Tile(0));
    for k in [Key::Right, Key::Down, Key::Down, Key::Right] {
        key(&mut d, k);
    }
    assert_eq!(d.fsel, Some(HomeHit::Key(0, 7)));
    key(&mut d, Key::Enter);
    assert!(!d.puzzle.solved() && d.quick());
    let cx = ctx(400);
    d.event(Event::Tick, &cx);
    assert!(!d.quick(), "at rest");
    draw(&mut d);
    // The stylus puts it back.
    let (x, y) = mid(d.hits.find(HomeHit::Key(0, 8)).unwrap());
    tap(&mut d, x, y);
    assert!(d.puzzle.solved());
    let (x, y) = mid(d.hits.find(HomeHit::Key(0, puzzle::MIX)).unwrap());
    tap(&mut d, x, y);
    assert!(!d.puzzle.solved());
}

/// Every word a frame draws.
fn words(f: &Frame) -> Vec<String> {
    f.cmds()
        .filter_map(|c| match *c {
            Cmd::Text { text, .. } => Some(String::from_utf8_lossy(f.text_of(text)).into_owned()),
            _ => None,
        })
        .collect()
}

/// The programs' own slots, all of them, the desktop asking.
fn store() -> &'static Pics<'static> {
    let c = &rp_app::kit::PIC_CLASSES;
    let s: &'static Pics = Box::leak(Box::new(Pics::new(
        Box::leak(vec![0; Pics::words(c)].into_boxed_slice()),
        c,
    )));
    s.set_owner(rp_draw::pics::DESKTOP);
    s
}

/// The dials' pictures a frame draws: the clock's strips, the gauges'
/// halves, the masks.
fn dials_in(f: &Frame) -> [usize; 3] {
    let mut n = [0; 3];
    for c in f.cmds() {
        match c {
            Cmd::Pic { pic, .. } if (pic.w, pic.h) == (52, 156) => n[0] += 1,
            Cmd::Pic { pic, .. } if (pic.w, pic.h) == (66, 132) => n[1] += 1,
            Cmd::Cover { pic, .. } if (pic.w, pic.h) == (17, 132) => n[2] += 1,
            _ => {}
        }
    }
    n
}

const FOUR: [Kind; 4] = [Kind::Clock, Kind::Battery, Kind::Memory, Kind::Storage];

/// The dials are painted a piece a step, only while nothing is held or
/// moving; the digits stand until every piece is there; the ones whose
/// slots another program takes are painted again when next shown.
#[test]
fn the_dials_are_made_a_piece_a_step_at_rest_and_give_way() {
    let pics = store();
    let mut d = desk();
    widgets(&mut d, &FOUR);
    let was = pics.used();
    let show = |d: &mut Classic, ms: u32| {
        let mut f = Box::new(Frame::new());
        d.draw(&mut f, &ctx_with(ms, Some(pics)));
        assert!(!f.overflowed());
        dials_in(&f)
    };
    assert_eq!(show(&mut d, 0), [0, 0, 0], "digits first");
    assert!(d.quick(), "it asks for its steps");
    // held: nothing painted, nothing asked
    let at = Event::PenDown { x: 100, y: 200 };
    d.event(at, &ctx_with(0, Some(pics)));
    let held = pics.used();
    d.event(Event::Tick, &ctx_with(16, Some(pics)));
    assert!(pics.used() == held && !d.quick());
    d.event(Event::PenMove { x: 100, y: 260 }, &ctx_with(20, Some(pics)));
    assert_eq!(pics.used(), held, "none under a stroke");
    d.press = None;
    d.menu = Menu::None;
    (d.turn, d.slide) = (None, None);
    let (mut ms, mut steps) = (100, 0);
    while d.quick() {
        let before = pics.used();
        d.event(Event::Tick, &ctx_with(ms, Some(pics)));
        assert!(pics.used() <= before + 1, "one piece a step");
        show(&mut d, ms);
        (ms, steps) = (ms + 16, steps + 1);
        assert!(steps < 60, "it comes to rest");
    }
    assert_eq!(show(&mut d, ms), [3, 6, 6]);
    assert_eq!(pics.used() - was, 11, "one face for the three gauges");
    // another program takes every slot there is
    pics.set_owner(20);
    while pics.alloc(1, 1).is_some() {}
    pics.set_owner(rp_draw::pics::DESKTOP);
    assert_eq!(show(&mut d, ms), [0, 0, 0], "digits, never a hole");
    // it is the one just left, spared: they stay digits, at rest
    pics.spare(1 << 20);
    for _ in 0..12 {
        d.event(Event::Tick, &ctx_with(ms, Some(pics)));
        ms += 16;
    }
    assert!(show(&mut d, ms) == [0, 0, 0] && !d.quick());
    // it closes, and the minute after they are back
    pics.free_owned(20);
    let had = d.dials_had(&ctx_at(pics, 721));
    d.dials.want(&ctx_at(pics, 721), had, d.dials_here());
    for _ in 0..40 {
        d.event(Event::Tick, &ctx_at(pics, 721));
    }
    let mut f = Box::new(Frame::new());
    d.draw(&mut f, &ctx_at(pics, 721));
    assert_eq!(dials_in(&f), [3, 6, 6]);
}

/// The dials of a page not shown take no slot of a program kept warm; as
/// that page comes to be shown they do, a slot a step.
#[test]
fn only_the_page_shown_takes_a_warm_program_s_slots() {
    let pics = store();
    let mut d = desk();
    widgets(&mut d, &FOUR);
    pics.set_owner(20);
    while pics.alloc(1, 1).is_some() {}
    pics.set_owner(rp_draw::pics::DESKTOP);
    let lent = |d: &Classic| {
        let had = d.dials_had(&ctx_at(pics, 720));
        assert!(had[..4].iter().all(Option::is_some));
        had
    };
    let taken = || pics.owned(rp_draw::pics::LENT);
    let had = lent(&d);
    for here in [[false; DIALS], [false, true, false, false, false]] {
        d.dials.want(&ctx_at(pics, 720), had, here);
        for _ in 0..80 {
            let was = taken();
            d.dials.step(&ctx_at(pics, 720), false);
            assert!(taken() <= was + 1);
        }
        // (the battery's face and its arc's two masks)
        assert_eq!(taken(), if here[1] { 4 } else { 0 });
        assert!(!d.dials.due());
    }
}

/// The puzzle's picture is cut a piece a step, its numbers standing until
/// all eight are there, and the room it was unpacked in given back.
#[test]
fn the_puzzle_s_picture_comes_whole() {
    let pics = store();
    let mut d = desk();
    widgets(&mut d, &[Kind::Puzzle]);
    d.missing = u8::MAX;
    let shown = |d: &mut Classic, ms: u32| {
        let mut f = Box::new(Frame::new());
        d.draw(&mut f, &ctx_with(ms, Some(pics)));
        let piece = |c: &&Cmd| matches!(c, Cmd::Pic16 { pic, .. } if pic.h == 44);
        f.cmds().filter(piece).count()
    };
    shown(&mut d, 0);
    let was = pics.used();
    assert!(d.card_ask().is_some());
    // its tile, LZ4 of nothing but itself
    let (w, h) = rp_app::kit::THUMB;
    let len = usize::from(w) * usize::from(h) * 2;
    let mut tile = vec![0xF0];
    tile.extend(vec![255; (len - 15) / 255]);
    tile.push(((len - 15) % 255) as u8);
    tile.extend((0..len).map(|k| k as u8));
    d.card_answer(true, &tile, &ctx_with(0, Some(pics)));
    let (mut ms, mut seen) = (0, vec![]);
    while d.quick() {
        let before = pics.used();
        d.event(Event::Tick, &ctx_with(ms, Some(pics)));
        assert!(pics.used() <= before + 1);
        seen.push(shown(&mut d, ms));
        ms += 16;
        assert!(ms < 2000);
    }
    assert!(seen.iter().all(|&n| n == 0 || n == 8), "{seen:?}");
    assert_eq!((seen[0], shown(&mut d, ms)), (0, 8));
    assert_eq!(pics.used() - was, 8);
    // another program takes the slots: its numbers again
    pics.set_owner(20);
    while pics.alloc(1, 1).is_some() {}
    pics.set_owner(rp_draw::pics::DESKTOP);
    assert_eq!(shown(&mut d, ms), 0);
}

fn ctx_at(pics: &'static Pics<'static>, minute: u16) -> Ctx<'static, 'static> {
    let mut cx = ctx_with(0, Some(pics));
    cx.now.minute = minute;
    cx
}

/// At each new minute the clock's three strips change in one frame: every
/// frame has all three of one minute, never two minutes' at once.
#[test]
fn the_clock_s_strips_change_together() {
    let pics = store();
    let mut d = desk();
    widgets(&mut d, &[Kind::Clock]);
    let strips = |d: &mut Classic, minute: u16| {
        let mut f = Box::new(Frame::new());
        d.draw(&mut f, &ctx_at(pics, minute));
        let strip = |c: &Cmd| match c {
            Cmd::Pic { pic, .. } if pic.h == 156 => Some(pic.key()),
            _ => None,
        };
        f.cmds().filter_map(strip).collect::<Vec<_>>()
    };
    strips(&mut d, 720);
    for _ in 0..40 {
        d.event(Event::Tick, &ctx_at(pics, 720));
    }
    for minute in 721..740 {
        let old = strips(&mut d, minute);
        assert_eq!(old.len(), 3);
        let mut seen = 0;
        while d.quick() {
            d.event(Event::Tick, &ctx_at(pics, minute));
            let now = strips(&mut d, minute);
            let same = now.iter().filter(|k| old.contains(k)).count();
            assert!(now.len() == 3 && (same == 3 || same == 0), "{minute}");
            seen += 1;
            assert!(seen < 20);
        }
        assert!(!strips(&mut d, minute).iter().any(|k| old.contains(k)));
    }
}

#[test]
fn the_page_dots_give_way_to_the_keyboard_s_button_only_while_start_is_typed_in() {
    let mut d = Classic::new(System::DEFAULT);
    d.insert_page(1);
    let drawn = |d: &mut Classic, start_open: bool| {
        let mut f = Box::new(Frame::new());
        let b = Bars {
            title: Rect::new(0, 0, W, 36),
            softkeys: Rect::new(0, 600, W, 40),
            start_open,
        };
        assert!(d.bars(&mut f, b, &ctx(0)));
        f.cmds().count()
    };
    let (home, open) = (drawn(&mut d, false), drawn(&mut d, true));
    d.typing = true;
    // two dots, two bands each
    assert_eq!(drawn(&mut d, true), open - 4, "the button's place");
    // (Start closed without DONE)
    assert_eq!(drawn(&mut d, false), home);
    // One page and the plus of the next (R1146): both give way.
    let mut d = Classic::new(System::DEFAULT);
    assert!(d.pages == 1 && d.one_more());
    let open = drawn(&mut d, true);
    d.typing = true;
    assert_eq!(drawn(&mut d, true), open - 4, "the dot and the plus");
}

/// A grey picture as a camera's file is made: baseline, a DC a block.
fn grey_jpeg(w: u16, h: u16) -> Vec<u8> {
    let mut j = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
    j.extend([1u8; 64]);
    j.extend([0xFF, 0xC0, 0, 11, 8]);
    j.extend(h.to_be_bytes());
    j.extend(w.to_be_bytes());
    j.extend([1, 1, 0x11, 0]);
    // one code each table: no DC change; the block's end
    for class in [0u8, 0x10] {
        j.extend([0xFF, 0xC4, 0, 20, class, 1]);
        j.extend([0u8; 15]);
        j.push(0);
    }
    j.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
    let blocks = usize::from(w).div_ceil(8) * usize::from(h).div_ceil(8);
    j.extend(vec![0u8; blocks.div_ceil(4)]);
    j.extend([0xFF, 0xD9]);
    j
}

/// The slide show on the card's own pictures: read a piece a question,
/// shown whole at once with its round corners, changed by the hour on the
/// battery and by five minutes in the dock, nothing asked between, and
/// every slot given back.
#[test]
fn the_slide_show_reads_one_picture_and_rests_until_the_next() {
    let pics = store();
    let file = grey_jpeg(640, 480);
    let mut d = desk();
    widgets(&mut d, &[Kind::Slides]);
    d.desks[0] = Desk::EMPTY;
    let wide = grid::Tile {
        size: Size::Wide,
        ..grid::Tile::icon(Kind::Slides.id())
    };
    d.desks[0].add(wide).unwrap();
    d.missing = u8::MAX;
    let cx = |ms: u32, minute: u16| {
        let mut cx = ctx_with(ms, Some(pics));
        cx.now.minute = minute;
        cx
    };
    let halves = |d: &mut Classic, ms: u32, minute: u16| {
        let mut f = Box::new(Frame::new());
        d.draw(&mut f, &cx(ms, minute));
        let half = |c: &&Cmd| matches!(c, Cmd::Pic16 { pic, .. } if pic.h == 176);
        f.cmds().filter(half).count()
    };
    assert_eq!(halves(&mut d, 0, 600), 0);
    let was = pics.used();
    let mut ms = 0;
    // One change: every question answered, every step taken; the pictures
    // asked for.
    let mut run = |d: &mut Classic, minute: u16| {
        let mut read = Vec::new();
        for _ in 0..4000 {
            ms += 16;
            d.event(Event::Tick, &cx(ms, minute));
            if let Some(a) = d.card_ask() {
                let arg = String::from_utf8(a.arg.get().to_vec()).unwrap();
                match a.what {
                    b"CARDFILES" => {
                        assert_eq!(arg, "pic");
                        d.card_answer(true, b"0|A.JPG\n1|B.JPG\n2|C.JPG\n", &cx(ms, minute));
                    }
                    b"CARDFILE" => {
                        let mut w = arg.split(' ');
                        let n: u32 = w.next().unwrap().parse().unwrap();
                        assert_eq!(w.next(), Some("pic"));
                        let at: usize = w.next().unwrap().parse().unwrap();
                        if at == 0 {
                            read.push(n);
                        }
                        let mut b = (file.len() as u32).to_le_bytes().to_vec();
                        b.extend(&file[at..file.len().min(at + 1500)]);
                        d.card_answer(true, &b, &cx(ms, minute));
                    }
                    _ => {
                        d.card_answer(false, b"", &cx(ms, minute));
                    }
                }
            } else if !d.quick() {
                break;
            }
            let n = halves(d, ms, minute);
            assert!(n == 0 || n == 2, "whole or not at all");
        }
        assert!(!d.quick(), "at rest");
        assert_eq!(halves(d, ms, minute), 2, "a picture is up");
        read
    };
    let first = run(&mut d, 600);
    assert_eq!(first.len(), 1);
    assert_eq!(pics.used() - was, 4, "its four pieces and no more");
    assert_eq!(run(&mut d, 659), [] as [u32; 0], "the battery: an hour");
    assert_eq!(run(&mut d, 660), [(first[0] + 1) % 3]);
    d.sys.charge = Some((80, true));
    assert_eq!(run(&mut d, 664), [] as [u32; 0]);
    assert_eq!(
        run(&mut d, 665),
        [(first[0] + 2) % 3],
        "the dock: five minutes"
    );
    assert_eq!(pics.used() - was, 4);
    // Taken off: all given back.
    d.desks[0] = Desk::EMPTY;
    halves(&mut d, 0, 665);
    assert_eq!(pics.used(), was);
}

/// With no one there it asks nothing, makes nothing and changes nothing;
/// a picture half read goes on from the same byte when someone is back.
#[test]
fn a_slide_show_no_one_sees_waits_where_it_is() {
    let pics = store();
    let file = grey_jpeg(640, 480);
    let mut d = desk();
    widgets(&mut d, &[Kind::Slides]);
    d.missing = u8::MAX;
    draw_with(&mut d, pics);
    let mut ms = 0;
    let (mut heads, mut at_last) = (0, 0);
    // (`n` steps; the questions put for pictures)
    let mut run = |d: &mut Classic, n: u32| {
        let mut asked = 0;
        for _ in 0..n {
            ms += 16;
            let cx = ctx_with(ms, Some(pics));
            d.event(Event::Tick, &cx);
            let Some(a) = d.card_ask() else { continue };
            let arg = String::from_utf8(a.arg.get().to_vec()).unwrap();
            match a.what {
                b"CARDFILES" => {
                    asked += 1;
                    d.card_answer(true, b"0|A.JPG\n", &cx);
                }
                b"CARDFILE" => {
                    asked += 1;
                    let at: usize = arg.rsplit(' ').next().unwrap().parse().unwrap();
                    heads += u32::from(at == 0);
                    assert!(at == 0 || at > at_last, "on from where it was");
                    at_last = at;
                    let mut b = (file.len() as u32).to_le_bytes().to_vec();
                    b.extend(&file[at..file.len().min(at + 300)]);
                    d.card_answer(true, &b, &cx);
                }
                _ => {
                    d.card_answer(false, b"", &cx);
                }
            }
        }
        asked
    };
    d.looked_at(false);
    assert_eq!(run(&mut d, 200), 0, "not begun with no one there");
    d.looked_at(true);
    d.mine.none_there();
    assert!(run(&mut d, 4) > 1);
    assert!(matches!(d.slides.stage, slides::Stage::Read { .. }));
    d.looked_at(false);
    assert_eq!(run(&mut d, 200), 0, "stopped half way");
    assert!(!d.quick());
    d.looked_at(true);
    d.mine.none_there();
    while !matches!(d.slides.stage, slides::Stage::Make { .. }) {
        run(&mut d, 1);
    }
    d.looked_at(false);
    assert!(!d.quick(), "nor its rows made");
    run(&mut d, 200);
    assert!(matches!(d.slides.stage, slides::Stage::Make { .. }));
    d.looked_at(true);
    d.mine.none_there();
    assert!(d.quick());
    run(&mut d, 400);
    assert_eq!(d.slides.stage, slides::Stage::Rest);
    assert!(!d.quick());
    drop(run);
    assert_eq!(heads, 1, "read once");
}

/// No card, no pictures, or none that can be read: it says so or stays as
/// it was, and asks no more until the next change.
#[test]
fn a_slide_show_with_nothing_to_show_asks_and_stops() {
    for list in [&b""[..], b"0|A.JPG\n1|B.JPG\n"] {
        let pics = store();
        let mut d = desk();
        widgets(&mut d, &[Kind::Slides]);
        d.missing = u8::MAX;
        draw_with(&mut d, pics);
        let was = pics.used();
        let mut asked = 0;
        for ms in 0..200 {
            let cx = ctx_with(ms * 16, Some(pics));
            d.event(Event::Tick, &cx);
            let Some(a) = d.card_ask() else { continue };
            asked += 1;
            let is_list = a.what == b"CARDFILES";
            let body = if is_list {
                list
            } else {
                b"\x09\0\0\0not a jpeg"
            };
            d.card_answer(!body.is_empty(), body, &cx);
        }
        assert!((1..=8).contains(&asked), "{asked}");
        assert!(!d.quick());
        assert_eq!(pics.used(), was);
    }
}

fn draw_with(d: &mut Classic, pics: &'static Pics<'static>) {
    d.draw(&mut Box::new(Frame::new()), &ctx_with(0, Some(pics)));
}

/// The stopwatch: by either hand it starts, takes a lap, stops, goes on and
/// is cleared; it asks to be woken for its seconds alone, each once, and
/// for none while it stands, is off its page or no one is there.
#[test]
fn the_stopwatch_counts_by_two_moments_and_wakes_once_a_second() {
    let pics = store();
    let mut d = desk();
    widgets(&mut d, &[Kind::Stopwatch]);
    let cx = |ms: u32| ctx_with(ms, Some(pics));
    let words = |d: &mut Classic, ms: u32| {
        let mut f = Box::new(Frame::new());
        d.draw(&mut f, &cx(ms));
        assert!(!f.overflowed());
        dials_in(&f)
    };
    let settle = |d: &mut Classic, mut ms: u32| {
        let mut n = 0;
        while d.quick() {
            if d.event(Event::Tick, &cx(ms)) != Reply::Wait {
                words(d, ms);
            }
            (ms, n) = (ms + 1, n + 1);
            assert!(n < 400);
        }
        n
    };
    words(&mut d, 0);
    settle(&mut d, 0);
    assert_eq!(words(&mut d, 500), [0, 2, 2], "the gauges' own face");
    assert_eq!(d.next(), None, "it stands");
    let press = |d: &mut Classic, n: u8, ms: u32| {
        let (x, y) = mid(d.hits.find(HomeHit::Key(0, n)).unwrap());
        d.event(Event::PenDown { x, y }, &cx(ms));
        d.event(Event::PenUp { x, y }, &cx(ms));
        words(d, ms);
    };
    // just before the clock's own end: nothing breaks as it goes round
    let t0 = u32::MAX - 1_500;
    let at = |ms: u32| t0.wrapping_add(ms);
    press(&mut d, 0, at(0));
    for s in 1..=61u32 {
        assert_eq!(d.next(), Some(at(s * 1000)));
        assert!(!d.quick(), "nothing between");
        let r = d.event(Event::Tick, &cx(at(s * 1000)));
        assert_eq!(r, Reply::Wait, "its ring is painted first");
        assert!(settle(&mut d, at(s * 1000 + 1)) <= 3);
        assert_eq!(d.watch.second(), s);
        assert_eq!(u32::from(d.watch.share()), s % 60 * 100 / 60);
    }
    // laps: each from the last one
    press(&mut d, 1, at(61_500));
    assert_eq!(d.watch.lap(), Some(61));
    press(&mut d, 1, at(70_500));
    assert_eq!(d.watch.lap(), Some(9));
    // no touch for long: it goes on, the page is lit
    d.looked_at(false);
    assert_eq!(d.next(), Some(at(71_000)));
    // (its page not shown for a while: the time is right at the next look)
    d.event(Event::Tick, &cx(at(200_300)));
    settle(&mut d, at(200_301));
    assert_eq!((d.watch.second(), d.next()), (200, Some(at(201_000))));
    // stopped, on again, cleared
    press(&mut d, 0, at(200_700));
    assert_eq!((d.next(), d.watch.time(at(900_000))), (None, 200_700));
    press(&mut d, 0, at(900_000));
    assert_eq!(d.next(), Some(at(900_300)));
    // the D-pad, by its face
    d.fsel = Some(HomeHit::Tile(0));
    d.event(Event::Key(Key::Enter), &cx(at(901_000)));
    assert_eq!(d.watch.time(0), 201_700);
    words(&mut d, at(901_000));
    press(&mut d, 1, at(902_000));
    assert_eq!(d.watch, watch::Watch::NEW);
    // no picture to be had: its digits, still each second
    pics.set_owner(20);
    while pics.alloc(1, 1).is_some() {}
    pics.set_owner(rp_draw::pics::DESKTOP);
    pics.spare(1 << 20);
    press(&mut d, 0, 10_000);
    settle(&mut d, 10_001);
    assert_eq!(words(&mut d, 10_100), [0, 0, 0]);
    assert_eq!(d.event(Event::Tick, &cx(11_000)), Reply::Redraw);
    let mut b = [0u8; 12];
    assert_eq!(watch::figures(&mut b, 161), b"2:41");
    assert_eq!(watch::figures(&mut b, 3_761), b"1:02:41");
}

/// The Game widget (R1146, B with arrows): the cards asked once, the game
/// there played by a tap, none offers the Games page, one has no arrows.
#[test]
fn the_game_widget_plays_the_game_there_or_offers_to_add_one() {
    use rp_app::system::{GAMES, PAGE_GAMES};
    let cx = glance_ctx();
    let mut d = desk();
    widgets(&mut d, &[Kind::Game]);
    let mut f = Box::new(Frame::new());
    d.draw(&mut f, &cx);
    let ask = d.games.ask().unwrap();
    assert_eq!((ask.what, ask.arg.get()), (&b"CARDGAMES"[..], &b"0 0 "[..]));
    assert!(d.games.asked() && d.games.ask().is_none());
    // None there: the Games page, where one is added.
    let said = |on: &str, more: u8| {
        std::format!("{more} 0{}\n", std::format!(" {on}").repeat(GAMES.len()))
    };
    assert_eq!(
        d.card_answer(true, said("0", 0).as_bytes(), &cx),
        Reply::Redraw
    );
    assert_eq!(
        d.tap(HomeHit::Tile(0)),
        Reply::Open(Place::Page(PAGE_GAMES))
    );
    // Come back to: asked again, and still looking is asked on.
    d.games.check(&cx, false);
    d.games.check(&cx, true);
    assert!(d.games.ask().is_some());
    assert_eq!(
        d.card_answer(true, said("0", 1).as_bytes(), &cx),
        Reply::Wait
    );
    assert!(d.games.ask().is_some());
    assert_eq!(
        d.card_answer(true, said("2", 0).as_bytes(), &cx),
        Reply::Redraw
    );
    // (on a card, but it never really started: the page, not the game)
    assert_eq!(
        d.tap(HomeHit::Tile(0)),
        Reply::Open(Place::Page(PAGE_GAMES))
    );
    rp_app::menu::save(&cx, rp_app::system::GAMES_PLAYED, &5u32.to_le_bytes());
    d.games.check(&cx, false);
    d.games.check(&cx, true);
    assert_eq!(d.tap(HomeHit::Tile(0)), Reply::Open(Place::Game(0)));
    // There: never asked again.
    d.games.check(&cx, false);
    d.games.check(&cx, true);
    assert!(d.games.ask().is_none());
    d.draw(&mut f, &cx);
    if GAMES.len() == 1 {
        assert!(
            d.hits.find(HomeHit::Key(0, 0)).is_none(),
            "no arrows for one"
        );
    }
}

/// Its arrows by either hand: the stylus goes round, the D-pad leaves the
/// widget past an end, so it is never caught there.
#[test]
fn the_game_widget_steps_round_by_stylus_and_leaves_past_an_end_by_d_pad() {
    use crate::games::Order;
    let mut o = Order { n: 3, at: 0 };
    let mut steps = |next, round| (o.step(next, round), o.at).1;
    assert_eq!(
        [steps(true, true), steps(true, true), steps(true, true)],
        [1, 2, 0]
    );
    assert_eq!(steps(false, true), 2);
    let mut o = Order { n: 3, at: 2 };
    assert!(!o.step(true, false) && o.at == 2);
    assert!(o.step(false, false) && o.at == 1);
    let mut one = Order { n: 1, at: 0 };
    assert!(!one.step(true, true) && !one.step(false, true));
}

/// R1146: the Radar widget keeps one picture, asks once for it, plays the
/// hour once and rests on the newest; the pen on its bar moves the hour and
/// never the page; with no one there it asks nothing.
#[test]
fn the_radar_widget_rests_plays_the_hour_once_and_is_dragged() {
    use rp_app::kit::{RADAR_HEAD, RADAR_PIC};
    let mut cx = glance_ctx();
    cx.pics = Some(store());
    let mut d = desk();
    widgets(&mut d, &[Kind::Radar]);
    d.desks[0] = Desk::EMPTY;
    d.desks[0]
        .add(grid::Tile {
            size: Size::Wide,
            ..grid::Tile::icon(Kind::Radar.id())
        })
        .unwrap();
    d.desks[1] = first(&[1]);
    d.pages = 2;
    d.missing = u8::MAX;
    let mut f = Box::new(Frame::new());
    cx.ms = 1000;
    d.draw(&mut f, &cx);
    let picture = |n: u8| {
        let mut b =
            vec![0x5A; RADAR_HEAD + usize::from(RADAR_PIC.0) * usize::from(RADAR_PIC.1) * 2];
        b[..4].copy_from_slice(&[b'R', n, 0x94, 0x02]);
        b
    };
    let asked = |d: &mut Classic| {
        let a = d.card_ask()?;
        (a.what == b"CARDRADAR").then(|| a.arg.get().to_vec())
    };
    assert_eq!(asked(&mut d).unwrap(), b"0 0");
    // Still coming: asked again a little on, not at once.
    d.card_answer(true, &[b'W', 0, 0, 0], &cx);
    assert!(d.radar.ask().is_none() && Home::next(&*d) == Some(1300));
    cx.ms = 1300;
    d.event(Event::Tick, &cx);
    assert_eq!(asked(&mut d).unwrap(), b"0 0");
    assert_eq!(d.card_answer(true, &picture(1), &cx), Reply::Redraw);
    d.draw(&mut f, &cx);
    let halves = |f: &Frame| f.cmds().filter(|c| matches!(c, Cmd::Pic16 { .. })).count();
    assert_eq!(halves(&f), 2, "the map");
    assert!(
        d.radar.ask().is_none() && d.radar.next().is_none(),
        "at rest"
    );
    // Play, by the pen on the triangle: the hour once, then the newest.
    let bar = d.hits.find(HomeHit::Key(0, 0)).unwrap();
    let (x, y) = (bar.x + 30, bar.y + 30);
    d.event(Event::PenDown { x, y }, &cx);
    d.event(Event::PenUp { x, y }, &cx);
    let mut seen = vec![];
    for _ in 0..60 {
        if let Some(a) = asked(&mut d) {
            seen.push(a[0] - b'0');
            d.card_answer(true, &picture(7), &cx);
        }
        let Some(at) = d.radar.next() else { break };
        cx.ms = at;
        d.event(Event::Tick, &cx);
    }
    assert_eq!(seen, [6, 5, 4, 3, 2, 1, 0]);
    assert!(d.radar.next().is_none(), "at rest again");
    // The thumb dragged to the left: an earlier frame, the page still.
    let x = bar.right() - 40;
    d.event(Event::PenDown { x, y }, &cx);
    d.event(Event::PenMove { x: x - 150, y }, &cx);
    assert!(d.turn.is_none() && d.at == 0);
    let a = asked(&mut d).unwrap();
    assert!(a[0] > b'0' && a[2] == b'1', "{a:?}");
    d.card_answer(true, &picture(7), &cx);
    d.event(Event::PenUp { x: x - 150, y }, &cx);
    assert!(d.turn.is_none() && d.at == 0);
    // The D-pad: Right into the bar, Left an earlier hour, Right a later.
    d.fsel = Some(HomeHit::Key(0, 0));
    d.event(Event::Key(Key::Left), &cx);
    assert_eq!(asked(&mut d).unwrap()[0], a[0] + 1);
    d.card_answer(true, &picture(7), &cx);
    // A tap on the map opens Weather's Radar.
    assert_eq!(d.tap(HomeHit::Tile(0)), Reply::Open(Place::WeatherRadar));
    // No one there: nothing asked; the page left: the hour let go.
    d.looked_at(false);
    assert!(d.radar.ask().is_none() && d.radar.next().is_none());
    d.looked_at(true);
    d.mine.none_there();
    d.at = 1;
    d.draw(&mut f, &cx);
    assert_eq!(asked(&mut d).unwrap(), b"off");
}

/// R1146: the Radio widget shows the station played last, plays the ones
/// beside it with no app opened, and asks the player only while one plays
/// and someone is there.
#[test]
fn the_radio_widget_plays_the_stations_saved() {
    let mut cx = glance_ctx();
    let list = b"http://a.example/live\tHarbor Jazz FM\tJazz, Norway\t128K\t\nhttp://b.example:80/x\nhttp://c.example/\tThird\tPop\t\t\n";
    assert!(rp_app::menu::save(&cx, b"Music radio", list));
    let mut d = desk();
    widgets(&mut d, &[Kind::Radio]);
    d.missing = u8::MAX;
    // (the Music widget is on no page: it asks nothing)
    d.now.set_on(false);
    let mut f = Box::new(Frame::new());
    cx.ms = 1000;
    d.draw(&mut f, &cx);
    let ask = |d: &mut Classic| {
        let a = d.card_ask()?;
        Some((a.what, a.arg.get().to_vec()))
    };
    let state = Some((&b"CARDPLAY"[..], b"state".to_vec()));
    assert_eq!(ask(&mut d), state);
    d.card_answer(true, b"S 0 0\nQ 0 \n", &cx);
    assert!(
        ask(&mut d).is_none() && Home::next(&*d).is_none(),
        "at rest"
    );
    assert_eq!(d.tuner.shown(), (&b"Harbor Jazz FM"[..], &b"Jazz"[..]));
    // Next: the second, named by its host; asked again as it comes in.
    d.tap(HomeHit::Key(0, 2));
    assert_eq!(ask(&mut d), Some((&b"CARDSTATION"[..], b"b".to_vec())));
    d.card_answer(true, b"P 255 0 0 00000000 0 0 0 0\nQ 0 \nR c\n", &cx);
    d.draw(&mut f, &cx);
    assert_eq!(d.tuner.shown().0, b"b.example:80");
    assert!(d.tuner.on() && Home::next(&*d) == Some(3000));
    cx.ms = 3000;
    d.event(Event::Tick, &cx);
    assert_eq!(ask(&mut d), state);
    let live = b"P 255 3 0 12345678 0 0 0 0\nQ 0 \nR p B radio\tA song\n";
    assert_eq!(d.card_answer(true, live, &cx), Reply::Redraw);
    assert_eq!(Home::next(&*d), Some(8000));
    // No one there: not asked.
    d.looked_at(false);
    assert_eq!(Home::next(&*d), None);
    d.looked_at(true);
    d.mine.none_there();
    assert_eq!(ask(&mut d), state);
    d.card_answer(true, live, &cx);
    // The middle key stops it, and then plays the same one again.
    d.tap(HomeHit::Key(0, 1));
    assert_eq!(ask(&mut d), Some((&b"CARDPLAY"[..], b"stop".to_vec())));
    d.card_answer(true, b"S 0 0\nQ 0 \n", &cx);
    assert!(!d.tuner.on());
    // Another desktop (a start): the station played last, not the first.
    let mut e = desk();
    widgets(&mut e, &[Kind::Radio]);
    e.draw(&mut f, &cx);
    assert_eq!(e.tuner.shown().0, b"b.example:80");
    // Music finds it as the station played last.
    let mut b = [0u8; 64];
    assert!(rp_app::menu::load(&cx, b"Music station", &mut b));
    assert!(b.starts_with(b"http://b.example:80/x\0"));
    let mut b = [0u8; 7];
    assert!(rp_app::menu::load(&cx, b"Music resume", &mut b) && b[0] == 2);
    // Radio opened meanwhile, one of them let go: still the one played;
    // and another played there, not saved: that one, and Next from it the
    // first of those saved.
    let less = b"http://a.example/live\tHarbor Jazz FM\tJazz\nhttp://c.example/\tThird\nhttp://b.example:80/x\n";
    assert!(rp_app::menu::save(&cx, b"Music radio", less));
    let play = |e: &mut Classic, k: u8, arg: &[u8]| {
        // (the icons' packs are not what is tested)
        e.missing = u8::MAX;
        e.tap(HomeHit::Key(0, k));
        let a = e.card_ask().unwrap();
        assert_eq!((a.what, a.arg.get()), (&b"CARDSTATION"[..], arg));
    };
    let again = |e: &mut Classic, f: &mut Frame| {
        e.looked_at(false);
        e.looked_at(true);
        e.mine.none_there();
        e.draw(f, &cx);
    };
    again(&mut e, &mut f);
    assert_eq!(e.tuner.shown().0, b"b.example:80");
    play(&mut e, 1, b"c");
    e.card_answer(true, b"S 0 0\nQ 0 \n", &cx);
    e.draw(&mut f, &cx);
    assert!(rp_app::menu::save(
        &cx,
        b"Music station",
        b"http://d.example/\tFourth\tRock, US\n"
    ));
    again(&mut e, &mut f);
    assert_eq!(e.tuner.shown(), (&b"Fourth"[..], &b"Rock"[..]));
    play(&mut e, 1, b"q");
    e.card_answer(true, b"S 0 0\nQ 0 \n", &cx);
    play(&mut e, 2, b"a");
    e.card_answer(true, b"S 0 0\nQ 0 \n", &cx);
    e.draw(&mut f, &cx);
    assert_eq!(e.tuner.shown().0, b"Harbor Jazz FM");
    // A song in the player is no station; a refusal is said.
    again(&mut e, &mut f);
    e.missing = u8::MAX;
    e.now.set_on(false);
    assert_eq!(ask(&mut e), state);
    e.card_answer(true, b"P 3 9 0 12345678 0 0 200 0\nQ 0 03\n", &cx);
    assert!(!e.tuner.on());
    e.missing = u8::MAX;
    e.tap(HomeHit::Key(0, 1));
    let _ = ask(&mut e);
    e.card_answer(true, b"S 0 0\nQ 0 \nR f 0 0\n", &cx);
    assert!(!e.tuner.on() && ask(&mut e).is_none());
    assert_eq!(e.tap(HomeHit::Tile(0)), Reply::Open(Place::MusicRadio));
}

/// R1146: the Radio widget's picture is painted once for a kind of music
/// and kept, painted again only if its slot was taken or the kind is
/// another, and given back off its page.
#[test]
fn the_radio_widget_s_picture_is_painted_once() {
    let words = Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
    let pics: &'static Pics<'static> =
        Box::leak(Box::new(Pics::new(block, &rp_app::kit::PIC_CLASSES)));
    pics.set_owner(rp_draw::pics::DESKTOP);
    let cx = Ctx {
        pics: Some(pics),
        ..glance_ctx()
    };
    let list = b"http://a/\tA\tJazz\nhttp://b/\tB\tJazz\nhttp://c/\tC\tPop\n";
    assert!(rp_app::menu::save(&cx, b"Music radio", list));
    let mut d = desk();
    widgets(&mut d, &[Kind::Radio]);
    let shown = |d: &mut Classic| {
        let mut f = Box::new(Frame::new());
        d.draw(&mut f, &cx);
        let its = |c: &Cmd| match c {
            Cmd::Pic { pic, .. } if (pic.w, pic.h) == (80, 80) => Some(*pic),
            _ => None,
        };
        f.cmds().find_map(its)
    };
    let jazz = shown(&mut d).expect("a picture");
    assert_eq!(shown(&mut d), Some(jazz), "kept at rest");
    d.tap(HomeHit::Key(0, 2));
    assert_eq!(shown(&mut d), Some(jazz), "another of its kind");
    d.tap(HomeHit::Key(0, 2));
    let pop = shown(&mut d).expect("a picture");
    assert_ne!(pop, jazz);
    assert!(!pics.lent(jazz), "the one before given back");
    // Its slot taken by a program: painted again.
    pics.free(pop);
    assert!(shown(&mut d).is_some_and(|p| p != pop));
    assert_eq!(pics.owned(rp_draw::pics::LENT), 1);
    widgets(&mut d, &[Kind::Clock]);
    assert_eq!(shown(&mut d), None);
    assert_eq!(pics.owned(rp_draw::pics::LENT), 0);
}

/// R1146: the Game widget's picture is 64 px; from a card whose widget
/// file is an older one, with the weather's alone, it is the desktop's 48.
/// Neither is kept once no widget shows it.
#[test]
fn the_game_widget_s_picture_is_64_or_an_older_card_s_48() {
    for (pictures, side) in [(BIG, 64), (1, 48)] {
        let words = Pics::words(&rp_app::kit::PIC_CLASSES);
        let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
        let pics: &'static Pics<'static> =
            Box::leak(Box::new(Pics::new(block, &rp_app::kit::PIC_CLASSES)));
        let cx = ctx_with(0, Some(pics));
        let mut d = desk();
        d.small = true;
        widgets(&mut d, &[Kind::Game]);
        let mut f = Box::new(Frame::new());
        for _ in 0..12 {
            d.draw(&mut f, &cx);
            let Some(a) = d.card_ask() else { break };
            let body = match a.arg.get() {
                b"DKIWX" => vec![0xFF; pictures * 64 * 64 * 4],
                b"DKI48" => vec![0xFF; ICONS.len() * 48 * 48 * 4],
                b"DKI32" => vec![0xFF; ICONS.len() * 32 * 32 * 4],
                b"DKI24" => vec![0xFF; ICONS.len() * 24 * 24 * 4],
                _ => vec![],
            };
            d.card_answer(!body.is_empty(), &body, &cx);
        }
        assert_eq!(d.game_pics().map(|p| p.map(|p| p.w)), [Some(side); 2]);
        assert!(d.big[0].is_none(), "no weather's with no Weather widget");
        widgets(&mut d, &[Kind::Clock]);
        d.draw(&mut f, &cx);
        assert_eq!(d.game_pics(), [None; 2]);
    }
}

/// The shell's word of the apps open puts Running Programs up over
/// whatever menu was there (a merge once lost it, and only the lint knew).
#[test]
fn the_shells_list_of_open_apps_puts_running_programs_up() {
    let mut d = desk();
    open_start(&mut d);
    let name = Name::of(b"Music");
    let one = Running {
        name,
        app: 3,
        on: Name::of(b""),
    };
    d.running(&[one]);
    assert!(d.running.up() && d.menu == Menu::None);
    d.running(&[]);
    assert!(!d.running.up());
}

/// R1050: the Radio widget shows the station's own logo: the card's as it
/// is come to, or one found once the station plays, asked for again until it
/// is in; never twice, never another station's; its kind of music's picture
/// where there is none.
#[test]
fn the_radio_widget_shows_the_stations_logo() {
    let words = Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
    let pics: &'static Pics<'static> =
        Box::leak(Box::new(Pics::new(block, &rp_app::kit::PIC_CLASSES)));
    pics.set_owner(rp_draw::pics::DESKTOP);
    let mut cx = Ctx {
        pics: Some(pics),
        ..glance_ctx()
    };
    let list =
        b"http://a/\tA\tJazz\t\tradio:a1\nhttp://b/\tB\tJazz\nhttp://c/\tC\tPop\t\tradio:c3\n";
    assert!(rp_app::menu::save(&cx, b"Music radio", list));
    let mut d = desk();
    widgets(&mut d, &[Kind::Radio]);
    d.missing = u8::MAX;
    d.now.set_on(false);
    let middle = |d: &mut Classic, cx: &Ctx| {
        let mut f = Box::new(Frame::new());
        d.draw(&mut f, cx);
        let its = |c: &Cmd| match c {
            Cmd::Pic { pic, .. } if (pic.w, pic.h) == (80, 80) => Some(*pic),
            _ => None,
        };
        let p = f.cmds().find_map(its)?;
        pics.read(p, |px| px[40 * 80 + 40])
    };
    // the next question that is not the player's state
    let ask = |d: &mut Classic, cx: &Ctx, state: &[u8]| loop {
        let a = d.card_ask()?;
        if a.what != b"CARDPLAY" {
            return Some((a.what, a.arg.get().to_vec()));
        }
        d.card_answer(true, state, cx);
    };
    let logo = |c: Argb| c.to_le_bytes().repeat(80 * 80);
    let off = b"S 0 0\nQ 0 \n";
    let live = b"P 255 3 0 12345678 0 0 0 0\nQ 0 \nR p A\t\n";
    cx.ms = 1000;
    assert_eq!(middle(&mut d, &cx), None, "its logo a moment off");
    assert_eq!(
        ask(&mut d, &cx, off),
        Some((&b"CARDLOGO"[..], b"a0".to_vec()))
    );
    // the card has it
    d.card_answer(true, &logo(0xFF12_3456), &cx);
    assert_eq!(middle(&mut d, &cx), Some(0xFF12_3456));
    assert_eq!(ask(&mut d, &cx, off), None);
    // looked at again: kept, not asked for again
    d.looked_at(false);
    d.looked_at(true);
    d.mine.none_there();
    assert_eq!(middle(&mut d, &cx), Some(0xFF12_3456));
    assert_eq!(ask(&mut d, &cx, off), None);
    // Next: a station the directory doesn't know, its kind of music's
    d.tap(HomeHit::Key(0, 2));
    let sunset = middle(&mut d, &cx).unwrap();
    assert_ne!(sunset, 0xFF12_3456);
    assert_eq!(ask(&mut d, &cx, live).unwrap().0, b"CARDSTATION");
    d.card_answer(true, live, &cx);
    assert_eq!(ask(&mut d, &cx, live), None);
    // Next: none kept, found once it plays, and asked for till it is in
    d.tap(HomeHit::Key(0, 2));
    middle(&mut d, &cx);
    assert_eq!(ask(&mut d, &cx, live).unwrap().0, b"CARDSTATION");
    d.card_answer(true, b"P 255 0 0 0 0 0 0 0\nQ 0 \nR c\n", &cx);
    let c = |how: &[u8]| Some((&b"CARDLOGO"[..], [b"c", how].concat()));
    assert_eq!(ask(&mut d, &cx, live), c(b"0"));
    d.card_answer(false, b"no logo kept", &cx);
    assert_eq!(ask(&mut d, &cx, live), None, "not before it plays");
    middle(&mut d, &cx);
    cx.ms = 4000;
    d.event(Event::Tick, &cx);
    assert_eq!(ask(&mut d, &cx, live), c(b"1"));
    d.card_answer(true, b"-", &cx);
    assert_eq!(ask(&mut d, &cx, live), None, "not at once");
    assert_eq!(Home::next(&*d), Some(4500));
    cx.ms = 4500;
    d.event(Event::Tick, &cx);
    assert_eq!(ask(&mut d, &cx, live), c(b"2"));
    // (Back meanwhile: this answer is not the one shown now)
    d.tap(HomeHit::Key(0, 0));
    middle(&mut d, &cx);
    d.card_answer(true, &logo(0xFF65_4321), &cx);
    assert_eq!(middle(&mut d, &cx), Some(sunset));
    // none to be had: its kind of music's, and never asked for again
    d.tap(HomeHit::Key(0, 2));
    middle(&mut d, &cx);
    while let Some((what, _)) = ask(&mut d, &cx, live) {
        if what == b"CARDSTATION" {
            d.card_answer(true, live, &cx);
        } else {
            d.card_answer(false, b"none", &cx);
        }
    }
    assert!(middle(&mut d, &cx).is_some_and(|p| p != 0xFF65_4321));
    assert_eq!(pics.owned(rp_draw::pics::LENT), 1);
    cx.ms = 60_000;
    d.event(Event::Tick, &cx);
    assert_eq!(ask(&mut d, &cx, live), None);
}

/// A question of Start's own answered as the shell answers it: `list`'s
/// lines, and for an icon a plain square (none for the program 3).
fn told_of(d: &mut Classic, cx: &Ctx, list: &str) {
    while d.mine.asked() || {
        let a = d.mine.ask();
        a.is_some_and(|a| {
            let (ok, body) = if a.what == b"CARDGAMESNEW" {
                assert!(a.arg.get().ends_with(b" all"));
                (true, list.as_bytes().to_vec())
            } else {
                // (as many at once as are named; none for the program 3)
                let all: Vec<_> = a.arg.get().split(|&c| c == b' ').collect();
                let all: Vec<_> = all.into_iter().filter(|w| !w.is_empty()).collect();
                let mut b = vec![all.len() as u8, 0, 0, 0];
                for (k, w) in all.iter().enumerate() {
                    assert_eq!(w.len(), 8);
                    if *w != b"00000003" {
                        b[1] |= 1 << k;
                        b.extend([0x40, 0x80, 0xC0, 0xFF].repeat(48 * 48));
                    }
                }
                (true, b)
            };
            d.mine.answer(ok, &body, cx);
            d.own_wanted();
            true
        })
    } {}
}

/// The games on the cards and what is installed (R1452): in Start's Programs
/// under their headings, by name, with their own icons; found by typing;
/// opened as what they are; gone with their card.
#[test]
fn what_is_installed_is_in_programs() {
    let words = Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
    let pics: &'static Pics<'static> =
        Box::leak(Box::new(Pics::new(block, &rp_app::kit::PIC_CLASSES)));
    let cx = &ctx_with(0, Some(pics));
    let mut d = desk();
    open_start(&mut d);
    let (x, y) = mid(d.shits.find(StartHit::Programs).unwrap());
    stap(&mut d, x, y);
    let list = "0 3\n00000001 1 Quake 3|Q3CE.EXE\n00000002 0 heretic|H.exe\n00000003 2 Pocket RAR|rar.exe\n";
    told_of(&mut d, cx, list);
    assert_eq!(d.mine.len(), 3);
    let (rows, n, _) = program_rows(&d.mine);
    let under = |kind| {
        let mut on = false;
        let mut names = vec![];
        for (_, r) in &rows[..n] {
            match r {
                ListRow::Head(k) => on = FOLDERS[*k].0 == kind,
                ListRow::Item(id) if on => {
                    names.push(String::from_utf8(item(&d.mine, *id).1.get().to_vec()).unwrap());
                }
                ListRow::Item(_) => {}
            }
        }
        names
    };
    let games = under(Group::Game);
    let at = |w: &str| games.iter().position(|n| n == w).unwrap();
    assert!(at("heretic") < at("Quake 3"));
    assert!(under(Group::App).iter().any(|n| n == "Pocket RAR"));
    assert!(d.mine.pic(0).is_some() && d.mine.pic(1).is_some());
    assert!(d.mine.pic(2).is_none(), "the Programs icon stands for it");
    let go = d.start_tap(StartHit::Item(MINE));
    assert!(matches!(go, Reply::Open(Place::OldGame(1))));
    d.find = Text::of(b"rar");
    assert_eq!(d.found().collect::<Vec<_>>(), [MINE + 2]);
    d.find = Text::EMPTY;
    // asked again when the page is next opened: one card gone
    d.mine.come();
    told_of(&mut d, cx, "0 1\n00000002 0 heretic|H.exe\n");
    assert_eq!(d.mine.len(), 1);
    assert!(d.mine.pic(0).is_some(), "its icon kept");
}

/// A desktop with its games come: `n` of them on the cards, their pictures
/// in the store.
fn with_games(n: u32) -> (Box<Classic>, Ctx<'static, 'static>) {
    let pics = store();
    let cx = ctx_with(0, Some(pics));
    let mut d = Box::new(Classic::new(System::DEFAULT));
    told_games(&mut d, &cx, n);
    (d, cx)
}

fn told_games(d: &mut Classic, cx: &Ctx, n: u32) {
    let mut list = std::format!("0 {}\n", n + 1);
    for k in 1..=n {
        list += &std::format!("{:08x} {} Game {k:02}|G{k}.EXE\n", k + 0x10, k % 2);
    }
    list += "00000003 2 Pocket RAR|rar.exe\n";
    told_of(d, cx, &list);
    d.draw(&mut Box::new(Frame::new()), cx);
    told_of(d, cx, &list);
    d.draw(&mut Box::new(Frame::new()), cx);
}

fn games_on(d: &Classic) -> Vec<u8> {
    let all = d.desks[..usize::from(d.pages)].iter();
    let mut all: Vec<_> = all
        .flat_map(|d| d.icons())
        .filter(|i| i & grid::OWN != 0)
        .collect();
    all.sort_unstable();
    all
}

/// Each game on the cards has its own icon on the desktop with its own
/// picture, opened as Windows' are; the installed program is in Add icons;
/// one taken off stays off; gone with its card and back in its place.
#[test]
fn every_game_has_its_icon_on_the_desktop() {
    let (mut d, cx) = with_games(26);
    assert_eq!(games_on(&d).len(), 26);
    assert_eq!((d.pages, d.at), (3, 0), "the main page was full");
    let all = (0..26).all(|k| d.mine.big(k).is_some());
    assert!(all, "their own pictures, no program's room taken");
    assert!(d.mine.big(26).is_none());
    d.show_page(1);
    settle(&mut d);
    let id = d.desk().tiles()[3].id;
    let want = item(&d.mine, mine::shown(&d.own, &d.mine, id).unwrap()).2;
    assert!(matches!(want, Place::OldGame(_)));
    let (x, y) = icon_at(&mut d, id);
    d.event(Event::PenDown { x, y }, &cx);
    assert_eq!(d.press_opens(), Some(want));
    assert_eq!(place(d.event(Event::PenUp { x, y }, &cx)), want);
    // taken off by its menu: not put on again as the cards are looked at
    let k = nth(&d, id);
    d.menu = Menu::Icon(k);
    d.act(MenuRow::Remove);
    d.looked_at(true);
    told_games(&mut d, &cx, 26);
    assert_eq!(games_on(&d).len(), 25);
    // its card out: nothing drawn, tapped or stepped on; then as it was
    let was = *d.desk();
    d.looked_at(true);
    told_games(&mut d, &cx, 0);
    draw(&mut d);
    assert!(*d.desk() == was);
    assert!(d.hits.find(HomeHit::Tile(0)).is_none());
    assert_eq!(d.home_nav().1, 1, "the dots alone");
    let (x, y) = mid(Rect::new(0, VIEW.y, grid::CW, grid::CH));
    assert_eq!(d.under(x, y), None);
    d.looked_at(true);
    told_games(&mut d, &cx, 26);
    assert!(d.hits.find(HomeHit::Tile(0)).is_some());
    assert!(*d.desk() == was);
    // Add icons lists them and the program, a part at a time
    d.menu = Menu::Desk(Some(Sub::Add));
    d.row = 0;
    let n = d.menu_rows().len();
    assert_eq!(n, 1 + N_ITEMS + 27);
    let mut seen = std::collections::BTreeSet::new();
    loop {
        draw(&mut d);
        for m in d.menu_rows() {
            if d.hits
                .find(HomeHit::Row(*m))
                .is_some_and(|r| r.bottom() <= VIEW.bottom())
            {
                seen.insert(std::format!("{m:?}"));
            }
        }
        assert!(d.hits.find(HomeHit::Row(MenuRow::MoreIcons)).is_some());
        d.act(MenuRow::MoreIcons);
        if d.row == 0 {
            break;
        }
    }
    assert_eq!(seen.len(), n, "every one of them can be tapped");
    d.act(MenuRow::Add(MINE + 26));
    settle(&mut d);
    let rar = d.desk_id(MINE + 26).unwrap();
    assert!(d.desk().find(rar).is_some());
}

/// What File Explorer sends to the desktop: a file's icon, its app's, put on
/// once and told so; tapped, the shell opens it; deleted, it is gone from the
/// shell's list, and a program is only off the desktop.
#[test]
fn a_file_sent_from_file_explorer_has_an_icon_till_it_is_deleted() {
    let cx = ctx(0);
    let mut d = desk();
    let mut list = String::from(
        "0 3\n000000a1 I Song|Song.mp3\n000000a2 2 Pocket RAR|rar.exe\n000000a3 0 Doom|d.exe\n",
    );
    // (the shell: its list, and what it is told)
    let run = |d: &mut Classic, list: &str| {
        let mut said = vec![];
        for _ in 0..20 {
            draw(d);
            let Some(a) = d.mine.ask() else { continue };
            let w = String::from_utf8(a.arg.get().to_vec()).unwrap();
            let all = w.ends_with(" all");
            let body = if all { list.as_bytes() } else { b"" };
            d.mine.answer(a.what == b"CARDGAMESNEW", body, &cx);
            if !all && a.what == b"CARDGAMESNEW" {
                said.push(w);
            }
        }
        said
    };
    let icon = |d: &mut Classic, k| {
        // (its page shown: the main one is full as it comes)
        let id = d.desk_id(MINE + k).unwrap();
        let p = d.desks.iter().position(|p| p.find(id).is_some())?;
        d.at = p as u8;
        d.desk().find(id)
    };
    d.mine.come();
    assert_eq!(run(&mut d, &list), ["+000000a1"]);
    assert!(icon(&mut d, 0).is_some());
    assert!(icon(&mut d, 2).is_some());
    assert!(icon(&mut d, 1).is_none(), "a program isn't put on unasked");
    assert_eq!(item(&d.mine, MINE).0, 7, "Media's icon");
    let (rows, n, _) = program_rows(&d.mine);
    assert!(!rows[..n].iter().any(|r| r.1 == ListRow::Item(MINE)));
    // the program sent; one with its icon on already is told of, not doubled
    list = list.replace(" I Song", " a Song").replace("a2 2", "a2 6");
    list = list.replace("a3 0", "a3 4");
    let count = |d: &Classic| -> usize { d.desks.iter().map(|p| p.tiles().len()).sum() };
    let before = count(&d);
    d.mine.come();
    let mut said = run(&mut d, &list);
    said.sort();
    assert_eq!(said, ["+000000a2", "+000000a3"]);
    assert_eq!(count(&d), before + 1);
    list = list.replace("a2 6", "a2 2").replace("a3 4", "a3 0");
    // tapped: the shell says which app, or that it is there no more
    let id = d.desk_id(MINE).unwrap();
    for (ok, body, app) in [(true, vec![8], 8), (false, vec![], rp_app::system::GONE)] {
        assert_eq!(d.open(id), Reply::Wait);
        let a = d.mine.ask().unwrap();
        assert_eq!(a.arg.get(), b"=000000a1");
        let r = d.card_answer(ok, &body, &cx);
        assert_eq!(r, Reply::Open(Place::Handed(app)));
    }
    // deleted by its menu
    for (k, told) in [(0u8, vec!["-000000a1"]), (1, vec![])] {
        d.menu = Menu::Icon(icon(&mut d, k).unwrap());
        assert_eq!(d.row_words(MenuRow::Remove).0.get(), b"Delete");
        d.act(MenuRow::Remove);
        d.menu = Menu::None;
        assert_eq!(run(&mut d, &list), told);
        assert!(icon(&mut d, k).is_none());
    }
    // sent again, it is back
    list = list.replace(" a Song", " I Song");
    d.mine.come();
    assert_eq!(run(&mut d, &list), ["+000000a1"]);
    assert!(icon(&mut d, 0).is_some());
    // and Add icons leads to File Explorer
    d.menu = Menu::Desk(Some(Sub::Add));
    assert_eq!(d.menu_rows()[0], MenuRow::Browse);
    let to = Place::App(rp_app::system::FILES);
    assert_eq!(d.act(MenuRow::Browse), Reply::Open(to));
}

/// Align to grid off (Windows' own switch): an icon stays exactly where it
/// is let go, over another too, moving nothing; by the stylus and the
/// arrows, onto any page; kept; and ticked again, each goes to the free
/// cell nearest it.
#[test]
fn an_icon_stays_where_it_is_let_go_with_the_grid_off() {
    let (mut d, _) = with_games(5);
    d.act(MenuRow::AlignGrid);
    d.menu = Menu::None;
    settle(&mut d);
    let was = *d.desk();
    let (x, y) = icon_at(&mut d, 0);
    let c = cells_of(&d, 0);
    hold(&mut d, x, y);
    let (tx, ty) = (x + 131, y + 47);
    d.event(Event::PenMove { x: x + 20, y }, &ctx(600));
    d.event(Event::PenMove { x: tx, y: ty }, &ctx(620));
    d.event(Event::PenUp { x: tx, y: ty }, &ctx(640));
    run(&mut d, 700);
    let now = cells_of(&d, 0);
    assert_eq!(
        (now.x, now.y),
        ((c.x + 131) & !1, VIEW.y + ((c.y - VIEW.y + 47) & !1))
    );
    let others = |d: &Desk| {
        d.tiles()
            .iter()
            .filter(|t| t.id != 0)
            .copied()
            .collect::<Vec<_>>()
    };
    assert_eq!(others(d.desk()), others(&was), "nothing else moved");
    // the one on top is the one tapped
    let (mx, my) = mid(now);
    assert_eq!(d.under(mx, my), Some(nth(&d, 0)));
    assert_eq!(place(tap(&mut d, mx, my)), Place::App(0));
    // by the arrows: a step each, then on to the next page and down there
    d.lift(nth(&d, 0), None);
    key(&mut d, Key::Down);
    assert_eq!(cells_of(&d, 0).y, now.y + 12);
    for _ in 0..60 {
        if d.at == 1 {
            break;
        }
        key(&mut d, Key::Right);
    }
    assert_eq!(d.at, 1);
    key(&mut d, Key::Enter);
    settle(&mut d);
    let there = cells_of(&d, 0);
    assert_eq!((there.x, there.y), (0, now.y + 12));
    // kept as it stands
    let mut b = [0u8; rp_app::desktop::KEEP];
    let n = d.keep(&mut b);
    let mut e = desk();
    e.restore(&b[..n]);
    assert!(e.free && e.own == d.own);
    assert!(e.desks[..2] == d.desks[..2]);
    // ticked again: all on the grid, none lost, none on another
    let n = d.desk().tiles().len();
    d.act(MenuRow::AlignGrid);
    settle(&mut d);
    let mut at: Vec<_> = d.desk().tiles().iter().map(|t| t.at).collect();
    at.sort_unstable();
    at.dedup();
    assert_eq!(at.len(), n);
    assert!(d.desk().tiles().iter().all(|t| t.free().is_none()));
}

fn cells_of(d: &Classic, id: u8) -> Rect {
    let t = d.desk().get(nth(d, id)).unwrap();
    match t.free() {
        Some((x, y)) => Rect::new(x, VIEW.y + y, grid::CW, grid::CH),
        None => {
            let (c, r) = (u16::from(t.at % grid::COLS), u16::from(t.at / grid::COLS));
            Rect::new(c * grid::CW, VIEW.y + r * grid::CH, grid::CW, grid::CH)
        }
    }
}

/// Five pages full of icons off the grid are more than the settings'
/// record holds: they come back by their cells, and nothing is lost whole.
#[test]
fn what_is_too_much_to_keep_is_kept_by_its_cells() {
    let (mut d, _) = with_games(30);
    while usize::from(d.pages) < PAGES {
        d.insert_page(d.pages);
    }
    d.free = true;
    for desk in &mut d.desks[..PAGES] {
        *desk = Desk::EMPTY;
        for k in 0..24u8 {
            let mut t = grid::Tile::icon(if k < 14 { k } else { grid::OWN | (k - 14) });
            t.let_go(u16::from(k) * 15, u16::from(k) * 19);
            *desk = desk.entered(t).unwrap().0;
        }
    }
    let mut b = [0u8; rp_app::desktop::KEEP];
    let n = d.keep(&mut b);
    assert!(n <= b.len());
    let mut e = desk();
    e.restore(&b[..n]);
    assert_eq!(usize::from(e.pages), PAGES);
    assert_eq!(e.desk().tiles().len(), 24);
    assert!(e.desk().tiles().iter().all(|t| t.free().is_none()));
    // still too much: his own icons and widgets, the games put on anew
    for desk in &mut d.desks[3..PAGES] {
        *desk = Desk::EMPTY;
        while desk
            .add(grid::Tile {
                opt: 1,
                ..grid::Tile::icon(Kind::Clock.id())
            })
            .is_some()
        {}
    }
    let n = d.keep(&mut b);
    let mut e = desk();
    e.restore(&b[..n]);
    assert_eq!((usize::from(e.pages), e.desk().tiles().len()), (PAGES, 14));
    assert!(e.mine.news);
    // as many as he has: each to its pixel
    d.desks[2..PAGES].fill(Desk::EMPTY);
    let n = d.keep(&mut b);
    let mut e = desk();
    e.restore(&b[..n]);
    assert!(e.desks[..2] == d.desks[..2]);
}
