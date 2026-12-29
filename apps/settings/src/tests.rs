//! Settings driven as the D-pad and the stylus drive it (the rule of
//! 2026-12-03: every screen by both), and its requests checked.

extern crate std;

use super::*;
use rp_app::system::LIGHT_LEVEL_MIN;
use rp_app::{Fonts, Look, Now, PanelArt, Shapes};
use rp_draw::{Font, Image};
use std::boxed::Box;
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

fn ctx() -> Ctx<'static, 'static> {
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
        clip: Box::leak(Box::new(core::cell::RefCell::new(Text::EMPTY))),
        pim: None,
        ms: 0,
        levels: None,
        motion: rp_app::system::Motion::Full,
    }
}

fn sys() -> System {
    System {
        wallpapers: 10,
        ..System::DEFAULT
    }
}

fn app() -> Box<Settings> {
    Box::new(Settings::new(19_723, sys()))
}

fn draw(s: &mut Settings) {
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *s, &mut f, &ctx());
}

fn tap_hit(s: &mut Settings, h: Hit) -> Reply {
    draw(s);
    let seen = s.hits.find(h);
    if seen.is_none_or(|r| s.list.under(r.y + r.h / 2)) {
        // Scrolled to it first, as a user drags the list.
        let r = s.nav.find(h).expect("on the page");
        s.list.scroll.set(i32::from(r.y) - 40);
        draw(s);
    }
    let r = s.hits.find(h).expect("drawn");
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    let cx = ctx();
    s.event(Event::PenDown { x, y }, &cx);
    s.event(Event::PenUp { x, y }, &cx)
}

fn changes(s: &mut Settings) -> Vec<Change> {
    core::iter::from_fn(|| s.change()).collect()
}

#[test]
fn every_built_page_is_reached_by_the_stylus_and_back() {
    let mut s = app();
    assert_eq!(tap_hit(&mut s, Hit::Applet(0)), Reply::Redraw);
    assert_eq!(s.page(), Page::Wallpaper);
    tap_hit(&mut s, Hit::Tile(11));
    assert_eq!(s.page(), Page::Own, "the own-picture tile lists the card's");
    assert_eq!(
        s.card_ask().map(|a| a.what),
        Some(&b"CARDFILES"[..]),
        "the card's pictures asked for"
    );
    s.net_answer(true, b"0|beach.jpg\n3|IMG_0042.JPG\n", &ctx());
    tap_hit(&mut s, Hit::OwnFile(1));
    assert_eq!(s.page(), Page::Wallpaper);
    s.event(Event::Key(Key::SoftRight), &ctx());
    assert_eq!(changes(&mut s), [Change::OwnWallpaper(3)]);
}

/// About (R674): reached by the stylus, drawn as every app's About page,
/// its Back soft key home again; its credits name
/// the icons' artist and both Bluetooth lists with their licences.
#[test]
fn about_shows_the_credits_and_goes_back() {
    let mut s = app();
    let at = APPLETS.iter().position(|a| a.name == b"About").unwrap() as u8;
    assert_eq!(tap_hit(&mut s, Hit::Applet(at)), Reply::Redraw);
    assert_eq!(s.page(), Page::About);
    draw(&mut s);
    assert_eq!(s.softkeys(), ("Back", ""));
    assert_eq!(s.event(Event::Key(Key::SoftLeft), &ctx()), Reply::Redraw);
    assert_eq!(s.page(), Page::Home);
    let all: Vec<u8> = CREDITS.concat();
    let has = |w: &[u8]| all.windows(w.len()).any(|x| x == w);
    for w in [
        &b"VClouds"[..],
        b"SDL_GameControllerDB",
        b"zlib",
        b"Android",
        b"Apache 2.0",
    ] {
        assert!(has(w), "{}", std::string::String::from_utf8_lossy(w));
    }
}

#[test]
fn no_applet_is_left_not_yet() {
    // R783: every applet opens a page of its own or its app's settings
    // (Windows Mobile 5's every Settings icon did something).
    for (k, a) in APPLETS.iter().enumerate() {
        let mut s = app();
        let r = tap_hit(&mut s, Hit::Applet(k as u8));
        assert!(
            !matches!(r, Reply::Open(Place::NotYet(_))),
            "{}: {r:?}",
            std::string::String::from_utf8_lossy(a.name)
        );
        assert!(
            a.page.is_some() || a.opens.is_some(),
            "{}",
            std::string::String::from_utf8_lossy(a.name)
        );
    }
}

#[test]
fn the_desktop_switch_asks_at_once_and_once() {
    // One Settings (the pick A, 2026-12-07): the heroes are on the home
    // page itself, no Themes page between.
    let mut s = app();
    assert_eq!(s.page(), Page::Home);
    tap_hit(&mut s, Hit::Desktop(1));
    assert_eq!(changes(&mut s), [Change::Desktop(Desktop::Classic)]);
    // The shell's answer is what the page shows.
    s.system(&System {
        desktop: Desktop::Classic,
        motion: Motion::Calm,
        ..sys()
    });
    tap_hit(&mut s, Hit::Desktop(1));
    assert!(changes(&mut s).is_empty(), "already Classic: nothing asked");
    tap_hit(&mut s, Hit::Motion(2));
    assert_eq!(changes(&mut s), [Change::Motion(Motion::None)]);
    // The lists' switch (R524): slid by the display, or drawn again.
    tap_hit(&mut s, Hit::Lists(0));
    assert_eq!(changes(&mut s), [Change::SlideLists(true)]);
    tap_hit(&mut s, Hit::Lists(1));
    assert_eq!(changes(&mut s), [Change::SlideLists(false)]);
}

#[test]
fn a_tile_changes_the_wallpaper_at_once_and_cancel_puts_it_back() {
    // The user on the kit, 2026-12-05.
    let mut s = app();
    tap_hit(&mut s, Hit::Applet(0));
    tap_hit(&mut s, Hit::Tile(4));
    assert_eq!(
        changes(&mut s),
        [Change::Wallpaper(Wallpaper::Pack(3))],
        "at the tap"
    );
    tap_hit(&mut s, Hit::Tile(4));
    assert!(changes(&mut s).is_empty(), "the same tile again: nothing");
    // The run, 2026-12-05: every choice seen on the wallpaper as it is
    // made (the picker is over the wallpaper).
    assert!(s.over_wallpaper());
    let mut f = Box::new(Frame::new());
    s.draw(&mut f, &ctx());
    assert_eq!(kit::bare_text(&f), None, "every word on glass (R901)");
    tap_hit(&mut s, Hit::Dim);
    assert_eq!(
        changes(&mut s),
        [Change::DimAtNight(true)],
        "the dim at once"
    );
    s.event(Event::Key(Key::SoftLeft), &ctx());
    assert_eq!(s.page(), Page::Home);
    assert!(!s.over_wallpaper(), "the other pages keep their window");
    assert_eq!(
        changes(&mut s),
        [
            Change::Wallpaper(Wallpaper::BuiltIn),
            Change::DimAtNight(false)
        ],
        "Cancel: the old ones back"
    );
    tap_hit(&mut s, Hit::Applet(0));
    tap_hit(&mut s, Hit::Tile(4));
    tap_hit(&mut s, Hit::Dim);
    assert_eq!(
        changes(&mut s),
        [
            Change::Wallpaper(Wallpaper::Pack(3)),
            Change::DimAtNight(true)
        ],
    );
    s.event(Event::Key(Key::SoftRight), &ctx());
    assert!(changes(&mut s).is_empty(), "Done: all asked already");
}

#[test]
fn the_glass_sliders_on_home_follow_the_pen_and_the_d_pad_at_once() {
    // One Settings (the pick A, 2026-12-07): the look and glass are on
    // the home page, and every step is asked for as it is made.
    let mut s = app();
    // Down to the first slider by the D-pad.
    draw(&mut s);
    for _ in 0..12 {
        s.event(Event::Key(Key::Down), &ctx());
        draw(&mut s);
        if s.glass_focused().is_some() {
            break;
        }
    }
    assert_eq!(
        s.glass_focused(),
        Some(0),
        "the D-pad reaches the shade first"
    );
    assert!(s.hits.find(Hit::Glass(0)).is_some(), "and it shows");
    // The shade: 50, the approved glass, one step lighter.
    s.event(Event::Key(Key::Right), &ctx());
    assert_eq!(s.draft_glass, [60, 50, 50]);
    // The transparency under it, two steps less see-through.
    s.event(Event::Key(Key::Down), &ctx());
    draw(&mut s);
    assert_eq!(s.glass_focused(), Some(1));
    s.event(Event::Key(Key::Left), &ctx());
    s.event(Event::Key(Key::Left), &ctx());
    assert_eq!(s.draft_glass, [60, 30, 50]);
    // The streaks by the pen (the D-pad brings them into view): off,
    // then twice the approved.
    s.event(Event::Key(Key::Down), &ctx());
    draw(&mut s);
    assert_eq!(s.glass_focused(), Some(2));
    let r = s.hits.find(Hit::Glass(2)).expect("shown");
    let t = slider_track(Rect::new(r.x, r.y, r.w, kit::ROW));
    let y = r.y + r.h / 2;
    s.event(Event::PenDown { x: t.x, y }, &ctx());
    assert_eq!(s.draft_glass, [60, 30, 0]);
    s.event(Event::PenMove { x: t.x + t.w, y }, &ctx());
    s.event(Event::PenUp { x: t.x + t.w, y }, &ctx());
    assert_eq!(s.draft_glass, [60, 30, 100]);
    // Between steps: the nearest of the eleven made.
    let r = s.hits.find(Hit::Glass(1)).expect("shown");
    let y = r.y + r.h / 2;
    s.event(
        Event::PenDown {
            x: t.x + t.w * 33 / 100,
            y,
        },
        &ctx(),
    );
    assert_eq!(s.draft_glass, [60, 30, 100]);
    s.event(
        Event::PenMove {
            x: t.x + t.w * 36 / 100,
            y,
        },
        &ctx(),
    );
    assert_eq!(s.draft_glass, [60, 40, 100]);
    s.event(Event::PenUp { x: t.x + t.w, y }, &ctx());
    assert_eq!(s.draft_glass, [60, 100, 100]);
    // The transparency is the darkness turned round: 100 see-through is
    // darkness 0.
    let mut got = changes(&mut s);
    got.sort_by_key(|c| std::format!("{c:?}"));
    assert_eq!(
        got,
        [Change::Glass(0), Change::Streaks(100), Change::Tint(60)]
    );
}

#[test]
fn every_target_on_every_page_is_reached_by_the_d_pad() {
    for page in [Page::Home, Page::Wallpaper, Page::Today] {
        let mut s = app();
        s.go(page);
        draw(&mut s);
        let mut seen = Vec::new();
        // Walk down and across from the top, as a user would.
        for _ in 0..60 {
            for k in [Key::Down, Key::Right, Key::Right, Key::Left, Key::Left] {
                s.event(Event::Key(k), &ctx());
                draw(&mut s);
                if let Some(p) = s.focus.point()
                    && let Some(h) = s.nav.at(p.0, p.1)
                    && !seen.contains(&h)
                {
                    // Shown whenever it has the focus.
                    assert!(
                        s.hits.find(h).is_some(),
                        "{page:?}: {h:?} focused off screen"
                    );
                    seen.push(h);
                }
            }
        }
        let all: Vec<Hit> = match page {
            Page::Home => (0..APPLETS.len() as u8)
                .map(Hit::Applet)
                .chain([Hit::Find, Hit::Desktop(0), Hit::Desktop(1)])
                .chain((0..3).map(Hit::Look))
                .chain((0..3).map(Hit::Glass))
                .chain((0..3).map(Hit::Motion))
                .chain((0..2).map(Hit::Lists))
                .chain([
                    Hit::LightLevel,
                    Hit::Contrast,
                    Hit::Picture(0),
                    Hit::Picture(1),
                ])
                .collect(),
            Page::Today => [
                Hit::CardOn(0),
                Hit::CardOn(1),
                Hit::CardDown(0),
                Hit::CardUp(1),
            ]
            .into(),
            _ => (0..TILES as u8).map(Hit::Tile).chain([Hit::Dim]).collect(),
        };
        for h in all {
            assert!(
                seen.contains(&h),
                "{page:?}: {h:?} out of the D-pad's reach"
            );
        }
    }
}

#[test]
fn the_find_line_leaves_the_applets_named() {
    let mut s = app();
    tap_hit(&mut s, Hit::Find);
    assert_eq!(s.keyboard(), Some(Field::Line));
    for &c in b"wall" {
        s.event(Event::Char(char::from(c)), &ctx());
    }
    draw(&mut s);
    assert!(s.hits.find(Hit::Applet(0)).is_some());
    assert!(s.hits.find(Hit::Applet(1)).is_none());
    assert!(
        s.hits.find(Hit::Glass(0)).is_none(),
        "a search shows only the applets it leaves"
    );
    // by what an applet holds too: a proxy is under Wi-Fi & connections
    let mut s = app();
    tap_hit(&mut s, Hit::Find);
    for &c in b"proxy" {
        s.event(Event::Char(char::from(c)), &ctx());
    }
    draw(&mut s);
    let wifi = (0..APPLETS.len())
        .find(|&k| APPLETS[k].name == b"Wi-Fi & connections")
        .unwrap();
    for k in 0..APPLETS.len() {
        assert_eq!(
            s.hits.find(Hit::Applet(k as u8)).is_some(),
            k == wifi,
            "{k}"
        );
    }
}

#[test]
fn a_tile_s_picture_is_asked_for_by_its_card_file() {
    assert_eq!(&thumb_stem(0), b"WPTBI");
    assert_eq!(&thumb_stem(1), b"WPT00");
    assert_eq!(&thumb_stem(10), b"WPT09");
    let mut s = app();
    tap_hit(&mut s, Hit::Applet(0));
    draw(&mut s);
    let a = s.card_ask().expect("the first tile's picture asked for");
    assert_eq!(a.what, b"CARDPACK");
    assert_eq!(a.arg.get(), b"WPTBI");
    // A damaged answer is skipped, never a stuck page.
    s.net_answer(true, b"not planes", &ctx());
    draw(&mut s);
    assert_eq!(
        s.card_ask().map(|a| a.arg.get().to_vec()),
        Some(b"WPT00".to_vec())
    );
}

#[test]
fn with_no_pack_on_the_card_only_the_built_in_and_own_can_be_picked() {
    let mut s = Box::new(Settings::new(19_723, System::DEFAULT));
    s.go(Page::Wallpaper);
    draw(&mut s);
    assert!(s.nav.find(Hit::Tile(0)).is_some());
    assert!(s.nav.find(Hit::Tile(11)).is_some());
    assert!(s.nav.find(Hit::Tile(1)).is_none());
}

fn one_color() -> Box<Settings> {
    let mut sys = sys();
    sys.backdrop.per_app = false;
    Box::new(Settings::new(19_723, sys))
}

/// The shell's part: each change asked for is taken and the page told.
fn settle(s: &mut Settings) -> Vec<Change> {
    let got = changes(s);
    let mut sys = s.sys;
    for c in &got {
        sys = sys.with(*c).expect("allowed");
    }
    s.system(&sys);
    got
}

#[test]
fn app_background_is_reached_and_each_choice_is_asked_at_once() {
    let mut s = app();
    assert_eq!(APPLETS[1].name, b"App background");
    tap_hit(&mut s, Hit::Applet(1));
    assert_eq!(s.page(), Page::Background);
    assert_eq!(s.softkeys(), ("Back", "Done"));
    // Each app has its own color: no color choices on the page.
    draw(&mut s);
    assert!(s.nav.find(Hit::Match).is_none() && s.nav.find(Hit::Hue).is_none());
    tap_hit(&mut s, Hit::Style(8));
    assert_eq!(settle(&mut s), [Change::BackdropStyle(Style::Linen)]);
    tap_hit(&mut s, Hit::PerApp);
    assert_eq!(settle(&mut s), [Change::BackdropPerApp(false)]);
    // One color: the wallpaper's, a swatch, the strip.
    tap_hit(&mut s, Hit::Swatch(2));
    assert_eq!(settle(&mut s), [Change::BackdropColor(SWATCHES[2].1)]);
    tap_hit(&mut s, Hit::Match);
    assert_eq!(settle(&mut s), [Change::BackdropColor(Color::Wallpaper)]);
    // Done keeps them.
    s.event(Event::Key(Key::SoftRight), &ctx());
    assert_eq!(s.page(), Page::Home);
    assert_eq!(changes(&mut s), []);
    assert_eq!(
        s.sys.backdrop,
        AppBackground {
            style: Style::Linen,
            per_app: false,
            color: Color::Wallpaper,
            lightness: 50,
        }
    );
}

#[test]
fn cancel_on_app_background_puts_back_what_it_opened_with() {
    let mut s = app();
    tap_hit(&mut s, Hit::Applet(1));
    tap_hit(&mut s, Hit::Style(0));
    settle(&mut s);
    tap_hit(&mut s, Hit::PerApp);
    settle(&mut s);
    tap_hit(&mut s, Hit::Swatch(5));
    settle(&mut s);
    s.event(Event::Key(Key::SoftLeft), &ctx());
    assert_eq!(s.page(), Page::Home);
    settle(&mut s);
    assert_eq!(s.sys.backdrop, AppBackground::DEFAULT);
}

#[test]
fn the_lightness_slider_follows_the_pen_and_the_d_pad_and_cancel_puts_it_back() {
    let mut s = app();
    s.go(Page::Background);
    draw(&mut s);
    let row = s.hits.find(Hit::Lightness).expect("drawn");
    let t = slider_track(row);
    let cx = ctx();
    let y = row.y + row.h / 2;
    // Down at the track's start, dragged to its end: shown under the pen
    // at once and asked for once, at the lift (a step at a time made the
    // shell paint the window's backdrop for every step, os-0011).
    s.event(Event::PenDown { x: t.x, y }, &cx);
    assert_eq!(changes(&mut s), []);
    assert_eq!(s.drag.map(|d| d.lightness), Some(0));
    s.event(
        Event::PenMove {
            x: t.x + t.w / 4,
            y,
        },
        &cx,
    );
    assert_eq!(s.drag.map(|d| d.lightness), Some(20));
    s.event(Event::PenMove { x: t.x + t.w, y }, &cx);
    assert_eq!(changes(&mut s), []);
    assert_eq!(s.drag.map(|d| d.lightness), Some(100));
    s.event(Event::PenUp { x: t.x + t.w, y }, &cx);
    assert_eq!(changes(&mut s), [Change::BackdropLightness(100)]);
    // Still shown until the shell's answer brings it.
    assert_eq!(s.drag.map(|d| d.lightness), Some(100));
    let mut sys = s.sys;
    sys.backdrop.lightness = 100;
    s.system(&sys);
    assert_eq!(s.drag, None);
    // The D-pad: ten a press, stopping at the ends.
    draw(&mut s);
    for _ in 0..40 {
        if s.focus.rect().is_some() && s.focus.rect() == s.nav.find(Hit::Lightness) {
            break;
        }
        s.event(Event::Key(Key::Down), &cx);
        draw(&mut s);
    }
    assert_eq!(s.focus.rect(), s.nav.find(Hit::Lightness));
    s.event(Event::Key(Key::Right), &cx);
    assert_eq!(settle(&mut s), []);
    s.event(Event::Key(Key::Left), &cx);
    assert_eq!(settle(&mut s), [Change::BackdropLightness(90)]);
    // Cancel: as the page opened.
    s.event(Event::Key(Key::SoftLeft), &cx);
    assert_eq!(settle(&mut s), [Change::BackdropLightness(50)]);
}

#[test]
fn the_hue_strip_follows_the_pen_and_the_d_pad() {
    let mut s = one_color();
    s.go(Page::Background);
    draw(&mut s);
    let r = s.hits.find(Hit::Hue).unwrap_or_else(|| {
        let r = s.nav.find(Hit::Hue).expect("on the page");
        s.list.scroll.set(i32::from(r.y) - 40);
        draw(&mut s);
        s.hits.find(Hit::Hue).expect("drawn")
    });
    let strip = Settings::hue_strip(Rect::new(r.x, r.y, r.w, 40));
    let cx = ctx();
    let y = strip.y + 4;
    // Down at the strip's start (red), dragged to its middle, then past
    // its end: shown under the pen, asked for once at the lift.
    s.event(Event::PenDown { x: strip.x, y }, &cx);
    s.event(
        Event::PenMove {
            x: strip.x + strip.w / 2,
            y,
        },
        &cx,
    );
    assert_eq!(changes(&mut s), []);
    assert_eq!(s.drag.map(|d| d.color), Some(Color::Hue(90)));
    s.event(Event::PenUp { x: 479, y }, &cx);
    assert_eq!(settle(&mut s), [Change::BackdropColor(Color::Hue(179))]);
    // The D-pad: to the strip, then six degrees a press, round the wheel.
    draw(&mut s);
    for _ in 0..40 {
        if s.focus.rect() == s.nav.find(Hit::Hue) && s.focus.rect().is_some() {
            break;
        }
        s.event(Event::Key(Key::Down), &cx);
        draw(&mut s);
    }
    assert_eq!(s.focus.rect(), s.nav.find(Hit::Hue));
    s.event(Event::Key(Key::Right), &cx);
    assert_eq!(settle(&mut s), [Change::BackdropColor(Color::Hue(2))]);
    s.event(Event::Key(Key::Left), &cx);
    assert_eq!(settle(&mut s), [Change::BackdropColor(Color::Hue(179))]);
}

#[test]
fn every_target_on_app_background_is_reached_by_the_d_pad_and_the_stylus() {
    let mut s = one_color();
    s.go(Page::Background);
    draw(&mut s);
    let all: Vec<Hit> = (0..10)
        .map(Hit::Style)
        .chain([Hit::Lightness, Hit::PerApp, Hit::Match, Hit::Hue])
        .chain((0..8).map(Hit::Swatch))
        .collect();
    // Steered to each one as a user steers: down or up to its row, then
    // across to it.
    for &h in &all {
        let mut s = one_color();
        s.go(Page::Background);
        draw(&mut s);
        s.event(Event::Key(Key::Enter), &ctx());
        draw(&mut s);
        for _ in 0..40 {
            let (Some(at), Some(to)) = (s.focus.rect(), s.nav.find(h)) else {
                panic!("{h:?} not on the page");
            };
            if at == to {
                break;
            }
            let k = if to.y >= at.y + at.h {
                Key::Down
            } else if to.y + to.h <= at.y {
                Key::Up
            } else if to.x > at.x {
                Key::Right
            } else {
                Key::Left
            };
            s.event(Event::Key(k), &ctx());
            settle(&mut s);
            draw(&mut s);
        }
        assert_eq!(
            s.focus.rect(),
            s.nav.find(h),
            "{h:?} out of the D-pad's reach"
        );
        assert!(s.hits.find(h).is_some(), "{h:?} focused off screen");
        let r = s.hits.find(h).unwrap();
        assert!(
            !s.list.under(r.y + r.h / 2),
            "{h:?} focused under the more-below key"
        );
    }
    // The stylus: each one tapped where it is drawn (scrolled to if the
    // page is taller than its window).
    let mut s = one_color();
    s.go(Page::Background);
    for h in all {
        if h != Hit::Hue && h != Hit::Lightness {
            assert_eq!(tap_hit(&mut s, h), Reply::Redraw, "{h:?}");
        }
    }
}

#[test]
fn the_style_tiles_are_made_one_a_frame_in_the_color_chosen() {
    use rp_draw::pics::Pics;
    let words = Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [u32] = Box::leak(std::vec![0u32; words].into_boxed_slice());
    let pics: &'static Pics<'static> =
        Box::leak(Box::new(Pics::new(block, &rp_app::kit::PIC_CLASSES)));
    let cx = Ctx {
        pics: Some(pics),
        ..ctx()
    };
    let mut s = app();
    s.go(Page::Background);
    let mut frames = 0;
    // A frame, then a tick answered another until every tile is in.
    loop {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *s, &mut f, &cx);
        frames += 1;
        if s.event(Event::Tick, &cx) != Reply::Animate {
            break;
        }
        assert!(frames < 20, "the tiles never finish");
    }
    assert_eq!(frames, 10);
    assert!(s.styles.iter().all(Option::is_some));
    let first = s.styles;
    // One color for every app: the tiles made again in it.
    let mut sys = s.sys;
    sys.backdrop.per_app = false;
    sys.backdrop.color = Color::Hue(6);
    assert_eq!(s.system(&sys), Reply::Animate);
    for _ in 0..10 {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *s, &mut f, &cx);
    }
    assert!(s.styles.iter().all(Option::is_some));
    assert_ne!(s.styles, first);
    assert_eq!(s.event(Event::Tick, &cx), Reply::Nothing);
}

/// 2026-12-08: dragging the lightness remakes the chosen style's tile in
/// the frame the pen moves, and only it; nothing is asked of the shell
/// until the lift, and the chosen tile is kept through it.
#[test]
fn a_dragged_slider_remakes_the_chosen_tile_at_once_and_asks_at_the_lift() {
    use rp_draw::pics::Pics;
    let words = Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [u32] = Box::leak(std::vec![0u32; words].into_boxed_slice());
    let pics: &'static Pics<'static> =
        Box::leak(Box::new(Pics::new(block, &rp_app::kit::PIC_CLASSES)));
    let cx = Ctx {
        pics: Some(pics),
        ..ctx()
    };
    let frame = |s: &mut Settings| {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *s, &mut f, &cx);
    };
    let mut s = app();
    s.go(Page::Background);
    for _ in 0..12 {
        frame(&mut s);
    }
    assert!(s.styles.iter().all(Option::is_some));
    let before = s.styles;
    let chosen = Style::ALL
        .iter()
        .position(|st| *st == s.sys.backdrop.style)
        .expect("a style");
    let row = s.hits.find(Hit::Lightness).expect("drawn");
    let t = slider_track(row);
    let y = row.y + row.h / 2;
    s.event(Event::PenDown { x: t.x + t.w, y }, &cx);
    frame(&mut s);
    for (n, (a, b)) in before.iter().zip(&s.styles).enumerate() {
        if n == chosen {
            assert_ne!(a, b, "the chosen tile made again under the pen");
        } else {
            assert_eq!(a, b, "tile {n} left until the lift");
        }
    }
    assert_eq!(changes(&mut s), []);
    let dragged = s.styles[chosen];
    s.event(Event::PenUp { x: t.x + t.w, y }, &cx);
    assert_eq!(changes(&mut s), [Change::BackdropLightness(100)]);
    let mut sys = s.sys;
    sys.backdrop.lightness = 100;
    s.system(&sys);
    for _ in 0..12 {
        frame(&mut s);
    }
    assert_eq!(
        s.styles[chosen], dragged,
        "the chosen tile kept through the lift"
    );
    assert!(s.styles.iter().all(Option::is_some));
}

/// R540 (the photo, run os-0008): at every scroll offset, every applet's
/// row wholly inside the list's window has its name drawn, its group card
/// with it (a tall group whose top went above the screen's was left out
/// whole).
#[test]
fn every_row_in_the_window_is_drawn_at_every_scroll() {
    let mut s = app();
    let cx = ctx();
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *s, &mut f, &cx);
    let max = s.list.scroll.max();
    assert!(max > 0, "the home page scrolls");
    let mut cut_seen = false;
    for off in (0..=max).step_by(3) {
        s.list.scroll.set(off);
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *s, &mut f, &cx);
        let texts: Vec<Vec<u8>> = f
            .cmds()
            .filter_map(|c| match *c {
                Cmd::Text { text, .. } => Some(f.text_of(text).to_vec()),
                _ => None,
            })
            .collect();
        cut_seen |= f
            .cmds()
            .any(|c| matches!(*c, Cmd::Panel { cut, .. } if cut > 0));
        for (k, a) in APPLETS.iter().enumerate() {
            let Some(r) = s.hits.find(Hit::Applet(k as u8)) else {
                continue;
            };
            if r.y >= s.view.y && r.y + r.h <= s.view.y + s.view.h {
                assert!(
                    texts.iter().any(|t| t.as_slice() == a.name),
                    "scrolled {off}: {:?}'s row at {} not drawn",
                    core::str::from_utf8(a.name),
                    r.y
                );
            }
        }
    }
    assert!(cut_seen, "a group was scrolled past the screen's top");
}

#[test]
fn the_light_level_follows_the_d_pad_and_the_pen_and_never_goes_under_its_least() {
    let mut s = app();
    draw(&mut s);
    let cx = ctx();
    // The D-pad down to it (the page scrolls to show it), then ten a
    // press, stopping at 100 and at the least.
    for _ in 0..60 {
        if s.focus.rect().is_some() && s.focus.rect() == s.nav.find(Hit::LightLevel) {
            break;
        }
        s.event(Event::Key(Key::Down), &cx);
        draw(&mut s);
    }
    assert_eq!(
        s.focus.rect(),
        s.nav.find(Hit::LightLevel),
        "reached by the D-pad"
    );
    assert_eq!(s.sys.light_level, 100);
    s.event(Event::Key(Key::Right), &cx);
    assert_eq!(settle(&mut s), []);
    s.event(Event::Key(Key::Left), &cx);
    assert_eq!(settle(&mut s), [Change::LightLevel(90)]);
    let mut sys = s.sys;
    sys.light_level = LIGHT_LEVEL_MIN;
    s.system(&sys);
    s.event(Event::Key(Key::Left), &cx);
    assert_eq!(settle(&mut s), [], "not under the least");
    // The pen: down at the track's start asks for the least, not 0; at
    // its end, 100.
    draw(&mut s);
    let row = s.hits.find(Hit::LightLevel).expect("drawn");
    let t = slider_track(row);
    let y = row.y + row.h / 2;
    s.event(Event::PenDown { x: t.x, y }, &cx);
    assert_eq!(settle(&mut s), []);
    s.event(Event::PenMove { x: t.x + t.w, y }, &cx);
    s.event(Event::PenUp { x: t.x + t.w, y }, &cx);
    assert_eq!(settle(&mut s), [Change::LightLevel(100)]);
}

#[test]
fn the_look_chips_on_home_ask_for_the_look_at_once() {
    let mut s = app();
    draw(&mut s);
    tap_hit(&mut s, Hit::Look(2));
    assert_eq!(changes(&mut s), [Change::Light(Light::Dark)]);
    tap_hit(&mut s, Hit::Look(0));
    assert_eq!(changes(&mut s), [Change::Light(Light::Auto)]);
}

#[test]
fn the_home_glass_follows_the_shell_unless_a_slider_is_held() {
    let mut s = app();
    let mut sys = s.sys;
    sys.glass = 0;
    s.system(&sys);
    assert_eq!(s.draft_glass, glass_shown(&sys), "the shell's answer shown");
    // Held: the pen's value stays under the finger until it lets go.
    draw(&mut s);
    for _ in 0..12 {
        if s.hits.find(Hit::Glass(0)).is_some() {
            break;
        }
        s.event(Event::Key(Key::Down), &ctx());
        draw(&mut s);
    }
    let r = s.hits.find(Hit::Glass(0)).expect("shown");
    let t = slider_track(Rect::new(r.x, r.y, r.w, kit::ROW));
    let y = r.y + r.h / 2;
    s.event(Event::PenDown { x: t.x + t.w, y }, &ctx());
    let held = s.draft_glass;
    let now = s.sys;
    s.system(&now);
    assert_eq!(s.draft_glass, held, "not pulled back mid-drag");
    s.event(Event::PenUp { x: t.x + t.w, y }, &ctx());
}

#[test]
fn your_apps_open_each_app_s_own_settings() {
    // One Settings (the pick A for R586): every app's settings from
    // the one list.
    let mut s = app();
    let at = |name: &[u8]| APPLETS.iter().position(|a| a.name == name).unwrap() as u8;
    for (name, place) in [
        (&b"Weather"[..], Place::WeatherSettings),
        (b"Calendar", Place::AppSettings(0)),
        (b"Contacts", Place::AppSettings(1)),
        // R775: every app with settings (full-screen-apps.md F6)
        (b"Tasks", Place::AppSettings(2)),
        (b"Notes", Place::AppSettings(3)),
        (b"Calculator", Place::AppSettings(4)),
        (b"Music", Place::AppSettings(8)),
    ] {
        assert_eq!(
            tap_hit(&mut s, Hit::Applet(at(name))),
            Reply::Open(place),
            "{}",
            std::string::String::from_utf8_lossy(name)
        );
    }
}

#[test]
fn screen_and_region_holds_start_s_three_tools() {
    // One Settings (the pick A for R586): Start's tools moved here.
    let mut s = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Screen & region")
        .unwrap() as u8;
    tap_hit(&mut s, Hit::Applet(at));
    assert_eq!(s.page(), Page::Screen);
    for t in [
        rp_app::system::TOOL_ALIGN,
        rp_app::system::TOOL_COMPARE,
        rp_app::system::TOOL_SKY,
    ] {
        assert_eq!(tap_hit(&mut s, Hit::Tool(t)), Reply::Open(Place::Tool(t)));
    }
    // Windows Mobile's Regional Settings: the region, units and clock,
    // kept with the weather's place.
    assert_eq!(
        tap_hit(&mut s, Hit::Region),
        Reply::Open(Place::WeatherSettings)
    );
    assert_eq!(s.event(Event::Key(Key::SoftLeft), &ctx()), Reply::Redraw);
    assert_eq!(s.page(), Page::Home, "Back");
}

#[test]
fn every_card_showing_in_the_window_is_drawn_at_every_scroll() {
    // Run os-0012 (the photo): a card whose top was above the screen's
    // was left out whole while its lower rows still showed in the window
    // (R540's class: Settings' look and glass card, its desktop keys, the
    // wallpaper and style grids). Every target showing in the window has
    // glass drawn under it.
    let cx = ctx();
    for page in [Page::Home, Page::Wallpaper, Page::Background] {
        let mut s = Box::new(Settings::at(19_723, sys(), page));
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *s, &mut f, &cx);
        let max = s.list.scroll.max();
        assert!(max > 0 || page == Page::Background, "{page:?} scrolls");
        for off in (0..=max).step_by(2) {
            s.list.scroll.set(off);
            let mut f = Box::new(Frame::new());
            rp_app::guard::draw_through(&mut *s, &mut f, &cx);
            let panels: Vec<Rect> = f
                .cmds()
                .filter_map(|c| match *c {
                    Cmd::Panel { r, .. } => Some(r),
                    _ => None,
                })
                .collect();
            for (r, h) in s.hits.each() {
                if r.h < 8 || r.y < s.view.y {
                    continue;
                }
                let (mx, my) = (r.x + r.w / 2, r.y + r.h / 2);
                assert!(
                    panels.iter().any(|p| p.contains_point(mx, my)),
                    "{page:?} scrolled {off}: {h:?} at {r:?} shows with no glass under it"
                );
            }
        }
    }
}

#[test]
fn the_wi_fi_and_bluetooth_rows_open_wireless() {
    assert_eq!(
        APPLETS[usize::from(WIFI_APPLET)].name,
        b"Wi-Fi & connections"
    );
    assert_eq!(APPLETS[usize::from(BLUETOOTH_APPLET)].name, b"Bluetooth");
    let mut s = app();
    assert_eq!(
        tap_hit(&mut s, Hit::Applet(WIFI_APPLET)),
        Reply::Open(Place::App(rp_app::system::WIRELESS))
    );
    let mut s = app();
    assert_eq!(
        tap_hit(&mut s, Hit::Applet(BLUETOOTH_APPLET)),
        Reply::Open(Place::Bluetooth)
    );
}

#[test]
fn the_contrast_follows_the_d_pad_and_the_pen_in_quarter_steps_and_original_is_a_chip() {
    let mut s = app();
    draw(&mut s);
    let cx = ctx();
    for _ in 0..80 {
        if s.focus.rect().is_some() && s.focus.rect() == s.nav.find(Hit::Contrast) {
            break;
        }
        s.event(Event::Key(Key::Down), &cx);
        draw(&mut s);
    }
    assert_eq!(
        s.focus.rect(),
        s.nav.find(Hit::Contrast),
        "reached by the D-pad"
    );
    assert_eq!(s.sys.contrast, CONTRAST_DEFAULT);
    s.event(Event::Key(Key::Right), &cx);
    assert_eq!(settle(&mut s), [Change::Contrast(CONTRAST_DEFAULT + 1)]);
    let mut sys = s.sys;
    sys.contrast = 0;
    s.system(&sys);
    s.event(Event::Key(Key::Left), &cx);
    assert_eq!(settle(&mut s), [], "not under 1.00");
    sys.contrast = CONTRAST_MAX;
    s.system(&sys);
    s.event(Event::Key(Key::Right), &cx);
    assert_eq!(settle(&mut s), [], "not over 4.00");
    // The pen: the track's start is 1.00, its end 4.00, its middle 2.50.
    draw(&mut s);
    let row = s.hits.find(Hit::Contrast).expect("drawn");
    let t = slider_track(row);
    let y = row.y + row.h / 2;
    s.event(Event::PenDown { x: t.x, y }, &cx);
    s.event(Event::PenUp { x: t.x, y }, &cx);
    assert_eq!(settle(&mut s), [Change::Contrast(0)]);
    s.event(
        Event::PenDown {
            x: t.x + t.w / 2,
            y,
        },
        &cx,
    );
    s.event(
        Event::PenUp {
            x: t.x + t.w / 2,
            y,
        },
        &cx,
    );
    assert_eq!(settle(&mut s), [Change::Contrast(6)]);
    // Original: a chip; the dial moved while it is on brings the curve back.
    draw(&mut s);
    tap_hit(&mut s, Hit::Picture(1));
    assert_eq!(settle(&mut s), [Change::Original(true)]);
    tap_hit(&mut s, Hit::Picture(1));
    assert_eq!(settle(&mut s), [], "already on");
    // back up to the slider, as a user drags the list
    let r = s.nav.find(Hit::Contrast).expect("on the page");
    s.list.scroll.set(i32::from(r.y) - 40);
    draw(&mut s);
    let row = s.hits.find(Hit::Contrast).expect("drawn");
    let t = slider_track(row);
    s.event(
        Event::PenDown {
            x: t.x + t.w / 2,
            y: row.y + row.h / 2,
        },
        &cx,
    );
    s.event(
        Event::PenUp {
            x: t.x + t.w / 2,
            y: row.y + row.h / 2,
        },
        &cx,
    );
    assert_eq!(
        settle(&mut s),
        [Change::Original(false)],
        "the same step, the curve back"
    );
    tap_hit(&mut s, Hit::Picture(1));
    assert_eq!(settle(&mut s), [Change::Original(true)]);
    tap_hit(&mut s, Hit::Picture(0));
    assert_eq!(settle(&mut s), [Change::Original(false)]);
}

/// R665: Today's cards: a switch turns a card off (never the last one
/// on), Up and Down move it with its switch, each asked of the system at
/// once; the first card has no Up and the last no Down.
#[test]
fn todays_cards_switch_and_move() {
    use rp_app::system::{TodayCard, TodayCards};
    let mut s = app();
    tap_hit(&mut s, Hit::Applet(2));
    assert_eq!(s.page(), Page::Today);
    draw(&mut s);
    assert!(s.nav.find(Hit::CardUp(0)).is_none());
    assert!(s.nav.find(Hit::CardDown(1)).is_none());
    tap_hit(&mut s, Hit::CardOn(0));
    let mut off = TodayCards::DEFAULT;
    off.on = [false, true];
    assert_eq!(changes(&mut s), [Change::Today(off)]);
    tap_hit(&mut s, Hit::CardOn(1));
    assert!(changes(&mut s).is_empty(), "the last card on stays on");
    tap_hit(&mut s, Hit::CardUp(1));
    let moved = TodayCards {
        order: [TodayCard::Wireless, TodayCard::Agenda],
        on: [true, false],
    };
    assert_eq!(changes(&mut s), [Change::Today(moved)]);
}

#[test]
fn sounds_and_notifications_sets_the_volume_and_which_sounds_play() {
    // R781 (Windows Mobile 5's Sounds & Notifications): the title bar's
    // SETTINGS opens Settings here; the volume and mute are asked of the
    // shell (the image's), the sounds kept with the system's settings.
    let mut slot = Box::new(core::mem::MaybeUninit::uninit());
    let s = Settings::new_in(&mut slot, 19_723, sys(), rp_app::INTENT_SOUNDS);
    assert_eq!(s.page, Page::Sounds);
    // the applet opens the same page
    let mut home = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Sounds & notifications")
        .unwrap() as u8;
    assert_eq!(tap_hit(&mut home, Hit::Applet(at)), Reply::Redraw);
    assert_eq!(home.page, Page::Sounds);
    // mute, and back
    tap_hit(s, Hit::Mute);
    assert_eq!(settle(s), [Change::Mute(true)]);
    assert!(s.sys.muted);
    tap_hit(s, Hit::Mute);
    assert_eq!(settle(s), [Change::Mute(false)]);
    // the slider: its right end is 100, the D-pad steps it by ten
    draw(s);
    let r = s.hits.find(Hit::Volume).expect("the slider on screen");
    let t = slider_track(r);
    let (x, y) = (t.x + t.w, r.y + r.h / 2);
    s.event(Event::PenDown { x, y }, &ctx());
    s.event(Event::PenUp { x, y }, &ctx());
    assert_eq!(settle(s), [Change::Volume(100)]);
    s.focus.set(s.nav.find(Hit::Volume).unwrap());
    s.event(Event::Key(Key::Left), &ctx());
    assert_eq!(settle(s), [Change::Volume(90)]);
    // which sounds play
    tap_hit(s, Hit::Reminders);
    let got = settle(s);
    assert!(
        matches!(got[..], [Change::Sounds(v)] if !v.reminders && v.alarms_through_mute),
        "{got:?}"
    );
    tap_hit(s, Hit::AlarmsMuted);
    let got = settle(s);
    assert!(
        matches!(got[..], [Change::Sounds(v)] if !v.reminders && !v.alarms_through_mute),
        "{got:?}"
    );
    // the OS's own as it starts and stops (R860)
    tap_hit(s, Hit::StartStop);
    let got = settle(s);
    assert!(
        matches!(got[..], [Change::Sounds(v)] if !v.start_stop && !v.reminders),
        "{got:?}"
    );
    // Music's own sound settings, a row here
    assert_eq!(
        tap_hit(s, Hit::MusicSound),
        Reply::Open(Place::AppSettings(rp_app::system::MUSIC))
    );
}

/// Settings on its Headphones page, reached as a user does.
fn phones_page() -> Box<Settings> {
    let mut s = Box::new(Settings::at(19_723, sys(), Page::Sounds));
    assert!(shown_words(&mut s).contains(&b"Off >".to_vec()));
    assert_eq!(tap_hit(&mut s, Hit::Headphones), Reply::Redraw);
    assert_eq!(s.page, Page::Headphones);
    s
}

#[test]
fn headphones_are_set_by_the_ready_made_sounds_and_the_pen() {
    // R740 (the pick B, 2026-12-26)
    let mut s = phones_page();
    assert_eq!(s.sys.sounds.phones.now(), Tone::default(), "off as new");
    // a ready-made sound, at once
    tap_hit(&mut s, Hit::PhoneSound(1));
    let got = settle(&mut s);
    assert!(
        matches!(got[..], [Change::Sounds(v)] if v.phones.now().bass == 4 && v.reminders),
        "{got:?}"
    );
    assert!(shown_words(&mut s).contains(&b"+6 dB".to_vec()));
    // a slider dragged from there: the user's own, the bass as it was
    let slide = |s: &mut Settings, k: u8, part: u16| {
        draw(s);
        let r = s.hits.find(Hit::Tone(k)).expect("drawn");
        let t = slider_track(r);
        let y = r.y + r.h / 2;
        s.event(Event::PenDown { x: t.x, y }, &ctx());
        settle(s);
        let x = t.x + t.w * part / 100;
        s.event(Event::PenMove { x, y }, &ctx());
        settle(s);
        s.event(Event::PenUp { x, y }, &ctx());
        settle(s);
        s.sys.sounds.phones
    };
    let p = slide(&mut s, 1, 60);
    assert_eq!((p.kind, p.own.bass, p.own.treble), (Phones::OWN, 4, 2));
    let p = slide(&mut s, 2, 50);
    assert_eq!((p.own.bass, p.own.treble, p.own.wide), (4, 2, 4));
    assert!(shown_words(&mut s).contains(&b"4 of 8".to_vec()));
    // a touch on a slider's name moves nothing
    draw(&mut s);
    let r = s.hits.find(Hit::Tone(0)).expect("drawn");
    let (x, y) = (r.x + 20, r.y + 20);
    s.event(Event::PenDown { x, y }, &ctx());
    s.event(Event::PenUp { x, y }, &ctx());
    assert!(changes(&mut s).is_empty());
    // off keeps the user's own for later
    tap_hit(&mut s, Hit::PhoneSound(0));
    settle(&mut s);
    assert_eq!(s.sys.sounds.phones.now(), Tone::default());
    tap_hit(&mut s, Hit::PhoneSound(Phones::OWN));
    settle(&mut s);
    assert_eq!(s.sys.sounds.phones, p);
    // back to where it was opened from, which says what is chosen
    s.event(Event::Key(Key::SoftLeft), &ctx());
    assert_eq!(s.page, Page::Sounds);
    assert!(shown_words(&mut s).contains(&b"My own >".to_vec()));
}

#[test]
fn headphones_are_set_by_the_d_pad() {
    let mut s = phones_page();
    // Down reaches the chips, then each slider
    let mut seen = Vec::new();
    for _ in 0..6 {
        s.event(Event::Key(Key::Down), &ctx());
        draw(&mut s);
        seen.extend(s.nav.held(&s.focus));
    }
    for k in 0..3 {
        assert!(seen.contains(&Hit::Tone(k)), "{seen:?}");
    }
    assert!(
        seen.iter().any(|h| matches!(h, Hit::PhoneSound(_))),
        "{seen:?}"
    );
    for (k, top) in [(0, 6i8), (1, 6), (2, 8)] {
        s.focus.set(s.nav.find(Hit::Tone(k)).unwrap());
        s.event(Event::Key(Key::Right), &ctx());
        settle(&mut s);
        assert_eq!(tone_value(s.sys.sounds.phones.now(), k), 1, "a step");
        for _ in 0..12 {
            draw(&mut s);
            s.event(Event::Key(Key::Right), &ctx());
            settle(&mut s);
        }
        assert_eq!(tone_value(s.sys.sounds.phones.now(), k), top);
        s.event(Event::Key(Key::Left), &ctx());
        settle(&mut s);
        assert_eq!(tone_value(s.sys.sounds.phones.now(), k), top - 1);
    }
}

#[test]
fn the_headphones_curve_fits_its_card_and_the_frame_at_every_setting() {
    let mut s = phones_page();
    for bass in -4..=6 {
        for treble in -4..=6 {
            for low in [false, true] {
                let own = Tone {
                    bass,
                    treble,
                    low,
                    wide: 8,
                };
                s.sys.sounds.phones = Phones {
                    kind: Phones::OWN,
                    own,
                };
                // above the labels, under the card's top
                assert!((0..COLUMNS).all(|i| (-50..=80).contains(&curve_at(own, i))));
                assert_eq!(curve_at(own, 0), i32::from(bass) * 12);
                let mut f = Box::new(Frame::new());
                rp_app::guard::draw_through(&mut *s, &mut f, &ctx());
                assert!(!f.overflowed(), "{own:?}: {} commands", f.len());
            }
        }
    }
}

#[test]
fn brightness_and_power_sets_the_light_and_the_clock_face_s_times() {
    // R783 (Windows Mobile 5's Backlight and Power): the brightness is the
    // Screen page's one setting; each standby time steps by a tap (around
    // the list) and by the D-pad; the battery's charge is shown.
    let mut home = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Brightness & power")
        .unwrap() as u8;
    assert_eq!(tap_hit(&mut home, Hit::Applet(at)), Reply::Redraw);
    assert_eq!(home.page, Page::Power);
    let s = &mut home;
    s.sys.charge = Some((73, false));
    let shown = shown_words(s);
    for w in [
        &b"Brightness"[..],
        b"On battery",
        b"1 minute",
        b"5 minutes",
        b"73%",
        b"On battery",
    ] {
        assert!(
            shown.iter().any(|t| t == w),
            "{:?}",
            core::str::from_utf8(w)
        );
    }
    // the light: the D-pad steps the one brightness
    s.focus.set(s.nav.find(Hit::LightLevel).unwrap());
    s.event(Event::Key(Key::Left), &ctx());
    assert_eq!(settle(s), [Change::LightLevel(90)]);
    // a tap steps on battery's time; past Never it comes round
    tap_hit(s, Hit::StandbyBattery);
    assert_eq!(
        settle(s),
        [Change::Power(Power {
            battery: 2,
            docked: 1
        })]
    );
    for _ in 0..3 {
        tap_hit(s, Hit::StandbyBattery);
        settle(s);
    }
    assert_eq!(
        s.sys.power.idle_ms(false),
        Some(30_000),
        "round to the first"
    );
    // the dock's by the D-pad, back to Never
    draw(s);
    s.focus.set(s.nav.find(Hit::StandbyDock).unwrap());
    s.event(Event::Key(Key::Left), &ctx());
    settle(s);
    draw(s);
    s.event(Event::Key(Key::Left), &ctx());
    let got = settle(s);
    assert_eq!(
        got.last(),
        Some(&Change::Power(Power {
            battery: 0,
            docked: 4
        })),
        "{got:?}"
    );
    assert_eq!(s.sys.power.idle_ms(true), None);
    assert!(shown_words(s).iter().any(|t| t == b"Never"));
    // unread (the emulator, the PC): said so, no number
    s.sys.charge = None;
    assert!(shown_words(s).iter().any(|t| t == b"Not read here"));
}

/// The words a page draws now.
fn shown_words(s: &mut Settings) -> Vec<Vec<u8>> {
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *s, &mut f, &ctx());
    f.cmds()
        .filter_map(|c| match *c {
            Cmd::Text { text, .. } => Some(f.text_of(text).to_vec()),
            _ => None,
        })
        .collect()
}

#[test]
fn buttons_and_input_sets_each_program_button_s_program() {
    // R783 (Windows Mobile 5's Buttons): a row per program button, its
    // program on it; a tap steps it on, the D-pad either way.
    use rp_app::system::{Buttons, MUSIC};
    let mut home = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Buttons & input")
        .unwrap() as u8;
    assert_eq!(tap_hit(&mut home, Hit::Applet(at)), Reply::Redraw);
    assert_eq!(home.page, Page::Buttons);
    let s = &mut home;
    let shown = shown_words(s);
    for w in [
        &b"Calendar button"[..],
        b"Contacts button",
        b"Record button",
        b"Notes, on a new note",
    ] {
        assert!(
            shown.iter().any(|t| t == w),
            "{:?}",
            core::str::from_utf8(w)
        );
    }
    // Record: Notes, then Calculator, then Music
    tap_hit(s, Hit::Button(2));
    assert_eq!(settle(s), [Change::Buttons(Buttons { apps: [0, 1, 4] })]);
    tap_hit(s, Hit::Button(2));
    settle(s);
    assert_eq!(s.sys.buttons.apps[2], MUSIC);
    assert!(shown_words(s).iter().any(|t| t == b"Music"));
    // Calendar's by the D-pad, back round to Wireless
    draw(s);
    s.focus.set(s.nav.find(Hit::Button(0)).unwrap());
    s.event(Event::Key(Key::Left), &ctx());
    assert_eq!(
        settle(s),
        [Change::Buttons(Buttons {
            apps: [rp_app::system::WIRELESS, 1, MUSIC]
        })]
    );
}

#[test]
fn owner_keeps_who_it_belongs_to_as_typed() {
    // R783 (Windows Mobile 5's Owner Information): each field typed in
    // place with its own keyboard, kept as typed, back when reopened.
    let mut s = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Owner & lock")
        .unwrap() as u8;
    assert_eq!(tap_hit(&mut s, Hit::Applet(at)), Reply::Redraw);
    assert_eq!(s.page, Page::Owner);
    assert_eq!(
        shown_words(&mut s)
            .iter()
            .filter(|t| t == &b"Tap to add")
            .count(),
        4
    );
    tap_hit(&mut s, Hit::OwnerField(1));
    assert_eq!(s.keyboard(), Some(Field::Phone), "a phone's pad");
    let cx = ctx();
    for c in *b"555-0100x" {
        s.event(Event::Char(char::from(c)), &cx);
    }
    s.event(Event::Delete, &cx);
    s.event(Event::Done, &cx);
    assert_eq!(s.keyboard(), None);
    assert_eq!(s.owner[1].get(), b"555-0100");
    // a name past the field's room stops at it
    tap_hit(&mut s, Hit::OwnerField(0));
    for _ in 0..50 {
        s.event(Event::Char('a'), &cx);
    }
    assert_eq!(s.owner[0].get().len(), 40);
    // the record and back
    let mut b = [0u8; OWNER_BYTES];
    let n = owner_record(&s.owner, &mut b);
    assert_eq!(owner_of(&b[..n])[1].get(), b"555-0100");
    assert_eq!(
        owner_of(b"Pat\0\x01bad\0")[1].get(),
        b"",
        "a control byte cuts it"
    );
    assert_eq!(owner_of(b"")[0].get(), b"");
}

#[test]
fn owner_and_lock_asks_the_shell_for_the_pin_and_steps_its_time() {
    // R784: the PIN is the shell's (this program asks for its pad and
    // never sees a digit); with none kept only "Set a PIN" shows; the idle
    // time steps around Settings' choices by tap or D-pad.
    let mut s = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Owner & lock")
        .unwrap() as u8;
    tap_hit(&mut s, Hit::Applet(at));
    let words = shown_words(&mut s);
    assert!(words.iter().any(|t| t == b"Set a PIN"));
    assert!(!words.iter().any(|t| t == b"Lock now"), "no PIN: one row");
    assert_eq!(
        tap_hit(&mut s, Hit::LockPin),
        Reply::Open(Place::Lock(rp_app::system::LOCK_SET))
    );
    let cx = ctx();
    assert_eq!(s.lock_after_index(&cx), rp_app::system::LOCK_AFTER_DEFAULT);
    s.step_lock_after(&cx, 1);
    assert_eq!(s.lock_after, Some(rp_app::system::LOCK_AFTER_DEFAULT + 1));
    s.step_lock_after(&cx, -2);
    assert_eq!(s.lock_after, Some(rp_app::system::LOCK_AFTER_DEFAULT - 1));
    let mut w = [0u8; 16];
    assert_eq!(lock_after_words(0, &mut w), b"When asked");
    assert_eq!(lock_after_words(2, &mut w), b"5 minutes");
    assert_eq!(lock_after_words(3, &mut w), b"15 minutes");
    assert_eq!(lock_after_words(5, &mut w), b"1 hour");
}

#[test]
fn memory_and_programs_shows_the_ram_and_the_card_s_space() {
    // R783 (Windows Mobile 5's Memory): asked of the image on opening, the
    // card counted on until whole, sizes in words.
    let mut s = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Memory & programs")
        .unwrap() as u8;
    assert_eq!(tap_hit(&mut s, Hit::Applet(at)), Reply::Redraw);
    assert_eq!(s.page, Page::Memory);
    let a = s.card_ask().expect("asked on opening");
    assert_eq!((a.what, a.arg.get()), (&b"CARDSPACE"[..], &b"0"[..]));
    assert!(shown_words(&mut s).iter().any(|t| t == b"Asking"));
    let answer = |total: u64, free: u64, done: bool, ram_free: u32| {
        let mut b = std::vec::Vec::new();
        b.extend_from_slice(&total.to_le_bytes());
        b.extend_from_slice(&free.to_le_bytes());
        b.push(u8::from(done));
        b.extend_from_slice(&ram_free.to_le_bytes());
        b.extend_from_slice(&(64u32 << 20).to_le_bytes());
        b
    };
    let cx = ctx();
    s.net_answer(true, &answer(7_948_206_080, 0, false, 40 << 20), &cx);
    let a = s.card_ask().expect("counted on");
    assert_eq!(a.arg.get(), b"1");
    let shown = shown_words(&mut s);
    assert!(shown.iter().any(|t| t == b"Counting"));
    assert!(
        shown.iter().any(|t| t == b"25 MB of 67 MB in use"),
        "{shown:?}"
    );
    s.net_answer(
        true,
        &answer(7_948_206_080, 3_400_000_000, true, 40 << 20),
        &cx,
    );
    assert_eq!(
        s.card_ask().map(|a| a.what),
        Some(&b"CARDPORTS"[..]),
        "whole: no more space asked; the card's games next"
    );
    let shown = shown_words(&mut s);
    assert!(shown.iter().any(|t| t == b"3.4 GB free"), "{shown:?}");
    assert!(
        shown.iter().any(|t| t == b"4.5 GB of 7.9 GB in use"),
        "{shown:?}"
    );
    // no card: said so, the RAM still shown (the games' answer in first,
    // then the space asked again)
    s.net_answer(true, b"", &cx);
    s.asked = b"CARDSPACE";
    s.net_answer(true, &answer(0, 0, true, 40 << 20), &cx);
    assert!(shown_words(&mut s).iter().any(|t| t == b"No card in"));
    let mut b = [0u8; 12];
    assert_eq!(size_words(980, b"", &mut b), b"0.9 KB");
    assert_eq!(
        size_words(123_456_789, b" free", &mut [0u8; 16]),
        b"123 MB free"
    );
}

/// R809 (the user, the pick B): at rest, wherever a page is scrolled to,
/// no words or keys are cut by the list's end while more lies below; the
/// key under it names what comes next, and a tap on it moves on until
/// the page's end, where it goes.
#[test]
fn a_page_at_rest_ends_on_whole_rows_and_its_key_moves_on() {
    let mut s = app();
    let cx = ctx();
    let mut f = Box::new(Frame::new());
    let end_of = |s: &Settings| (0..640u16).find(|&y| s.list.under(y));
    rp_app::guard::draw_through(&mut *s, &mut f, &cx);
    let far = s.list.scroll.max();
    assert!(far > 400, "a long page");
    for off in (0..=far).step_by(7) {
        s.list.scroll.set(off);
        f.clear();
        rp_app::guard::draw_through(&mut *s, &mut f, &cx);
        let Some(end) = end_of(&s) else {
            assert!(far - off <= 8, "more below at {off} of {far}, unsaid");
            continue;
        };
        let mut in_list = false;
        for c in f.cmds() {
            match c {
                Cmd::Moving { r, .. } => {
                    in_list = true;
                    assert_eq!(r.y + r.h, end, "the window ends with the rows");
                }
                Cmd::Clip { .. } => in_list = false,
                Cmd::Text { text, .. } if in_list => {
                    let b = c.bounds(&f);
                    assert!(
                        b.y + 9 >= end || b.y + b.h <= end + 9,
                        "{:?} cut at {end}, scrolled {off}",
                        core::str::from_utf8(f.text_of(*text))
                    );
                }
                _ => {}
            }
        }
    }
    s.list.scroll.set(0);
    let mut taps = 0;
    loop {
        f.clear();
        rp_app::guard::draw_through(&mut *s, &mut f, &cx);
        let Some(end) = end_of(&s) else { break };
        let (x, y) = (240, end + 16);
        let was = s.list.offset();
        s.event(Event::PenDown { x, y }, &cx);
        s.event(Event::PenUp { x, y }, &cx);
        for k in 1..200 {
            let mut t = ctx();
            t.ms = cx.ms + k * 16;
            s.event(Event::Tick, &t);
        }
        assert!(s.list.offset() > was, "the key moved it on from {was}");
        taps += 1;
        assert!(taps < 20, "it ends");
    }
    assert!(far - s.list.offset() <= 8, "at the page's end");
}

/// Windows Mobile's Settings > Menus: Buttons & input lists every Start
/// entry but Settings, a tap leaves one out or brings it back, and each
/// row is in the D-pad's reach.
#[test]
fn buttons_and_input_chooses_what_start_lists() {
    let mut home = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Buttons & input")
        .unwrap() as u8;
    tap_hit(&mut home, Hit::Applet(at));
    let s = &mut home;
    draw(s);
    let n = rp_app::system::START_MENU.len() - 1;
    for k in 0..n as u8 {
        assert!(s.nav.find(Hit::StartEntry(k)).is_some(), "row {k}");
    }
    assert!(
        s.nav.find(Hit::StartEntry(n as u8)).is_none(),
        "Settings has no row"
    );
    tap_hit(s, Hit::StartEntry(1));
    assert_eq!(settle(s), [Change::StartHidden(0b10)]);
    assert_eq!(s.sys.start_hidden, 0b10);
    tap_hit(s, Hit::StartEntry(1));
    assert_eq!(settle(s), [Change::StartHidden(0)]);
    // Settings' own bit is never kept.
    assert_eq!(
        s.sys
            .with(Change::StartHidden(0xFFFF))
            .map(|x| x.start_hidden),
        Some(rp_app::system::START_HIDEABLE)
    );
}

/// R1128: the on-screen keyboard's size, a chip each, by the stylus and by
/// the D-pad.
#[test]
fn buttons_and_input_sizes_the_keyboard() {
    use rp_app::system::KeySize;
    let mut home = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Buttons & input")
        .unwrap() as u8;
    tap_hit(&mut home, Hit::Applet(at));
    let s = &mut home;
    draw(s);
    for (i, want) in [
        (1, KeySize::Medium),
        (2, KeySize::Large),
        (0, KeySize::Small),
    ] {
        tap_hit(s, Hit::KeySize(i));
        assert_eq!(settle(s), [Change::Keys(want)]);
        assert_eq!(s.sys.keys, want);
        draw(s);
    }
    let on = |s: &Settings, i| {
        s.focus
            .rect()
            .is_some_and(|r| s.nav.find(Hit::KeySize(i)) == Some(r))
    };
    for k in [Key::Down; 20].into_iter().chain([Key::Right; 2]) {
        if (k == Key::Down) != (0..3).any(|i| on(s, i)) && !on(s, 2) {
            s.event(Event::Key(k), &ctx());
            draw(s);
        }
    }
    assert!(on(s, 2), "the D-pad reaches each chip");
    s.event(Event::Key(Key::Enter), &ctx());
    assert_eq!(settle(s), [Change::Keys(KeySize::Large)]);
}

/// R1282: a switch for each other alphabet of the keyboard, both off from
/// the start, by the stylus and by the D-pad.
#[test]
fn buttons_and_input_switches_each_alphabet() {
    let mut home = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Buttons & input")
        .unwrap() as u8;
    tap_hit(&mut home, Hit::Applet(at));
    let s = &mut home;
    draw(s);
    assert_eq!(s.sys.alphabets, 0);
    for (k, want) in [(0, 1), (1, 3), (0, 2), (1, 0)] {
        let mut steps = 0;
        while s
            .focus
            .rect()
            .is_none_or(|r| s.nav.find(Hit::Alphabet(k)) != Some(r))
        {
            steps += 1;
            assert!(steps < 30, "the D-pad reaches switch {k}");
            let key = if k == 0 && want == 2 {
                Key::Up
            } else {
                Key::Down
            };
            s.event(Event::Key(key), &ctx());
            draw(s);
        }
        s.event(Event::Key(Key::Enter), &ctx());
        assert_eq!(settle(s), [Change::Alphabets(want)]);
        draw(s);
    }
    tap_hit(s, Hit::Alphabet(1));
    assert_eq!(settle(s), [Change::Alphabets(2)]);
}

/// A context holding a store of its own (the alarms', the zone's).
fn ctx_with_store() -> Ctx<'static, 'static> {
    let mut store = rp_pim::store::Store::new(std::vec![0u8; rp_pim::store::MEMORY].leak());
    store.load_start(None);
    let cell: &'static core::cell::RefCell<Option<rp_pim::store::Store<'static>>> =
        Box::leak(Box::new(core::cell::RefCell::new(Some(store))));
    Ctx {
        pim: Some(cell),
        ..ctx()
    }
}

fn draw_in(s: &mut Settings, cx: &Ctx) {
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *s, &mut f, cx);
}

fn tap_in(s: &mut Settings, h: Hit, cx: &Ctx) -> Reply {
    draw_in(s, cx);
    let seen = s.hits.find(h);
    if seen.is_none_or(|r| s.list.under(r.y + r.h / 2)) {
        let r = s.nav.find(h).expect("on the page");
        s.list.scroll.set(i32::from(r.y) - 40);
        draw_in(s, cx);
    }
    let r = s.hits.find(h).expect("drawn");
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    s.event(Event::PenDown { x, y }, cx);
    s.event(Event::PenUp { x, y }, cx)
}

fn clock_page(cx: &Ctx) -> Box<Settings> {
    let mut s = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Clock & alarms")
        .unwrap() as u8;
    tap_in(&mut s, Hit::Applet(at), cx);
    assert_eq!(s.page, Page::Clock);
    s
}

fn alarms(cx: &Ctx) -> Vec<rp_pim::alarm::Alarm> {
    let mut out = [rp_pim::alarm::Alarm::NEW; rp_pim::alarm::MAX];
    let g = cx.pim.unwrap().borrow();
    let n = rp_pim::alarm::list(g.as_ref().unwrap(), &mut out);
    out[..n].to_vec()
}

/// Windows Mobile's Clock & Alarms: the time set by hand goes to the
/// image as one act (the minute it is now, local), stepped from the
/// clock's own; nothing asked until SET.
#[test]
fn the_clock_is_set_by_hand_from_its_own_time() {
    let cx = ctx_with_store();
    let mut s = clock_page(&cx);
    // 12:00 on January 1, 2024 (the test clock): 1 PM, 12:59, the 2nd.
    tap_in(&mut s, Hit::ClockStep(0, true), &cx);
    tap_in(&mut s, Hit::ClockStep(1, false), &cx);
    tap_in(&mut s, Hit::ClockStep(2, true), &cx);
    assert!(changes(&mut s).is_empty(), "nothing until SET");
    tap_in(&mut s, Hit::ClockSet, &cx);
    let want = (19_724 * 1440 + 13 * 60 + 59) as u32;
    assert_eq!(changes(&mut s), [Change::ClockSet(want)]);
    // The hour goes round.
    for _ in 0..13 {
        tap_in(&mut s, Hit::ClockStep(0, false), &cx);
    }
    assert_eq!(s.clock_hand, Some((19_723, 23 * 60)));
}

/// The zone is Calendar's and Today's one record: stepped from the PC's
/// guess through the common zones and back, by a tap and the D-pad.
#[test]
fn the_time_zone_steps_through_the_common_ones_and_back_to_the_pc_s() {
    let cx = ctx_with_store();
    let mut s = clock_page(&cx);
    let chosen = |cx: &Ctx| {
        let g = cx.pim.unwrap().borrow();
        rp_pim::zone::chosen(g.as_ref().unwrap())
    };
    assert_eq!(chosen(&cx), None);
    tap_in(&mut s, Hit::ClockZone, &cx);
    assert_eq!(chosen(&cx), rp_pim::zone::common().next());
    assert!(shown_words_in(&mut s, &cx).iter().any(|w| w == b"New York"));
    draw_in(&mut s, &cx);
    s.focus.set(s.nav.find(Hit::ClockZone).unwrap());
    s.event(Event::Key(Key::Left), &cx);
    assert_eq!(chosen(&cx), None, "back to the PC's guess");
    s.event(Event::Key(Key::Left), &cx);
    assert_eq!(chosen(&cx), rp_pim::zone::common().last());
}

fn shown_words_in(s: &mut Settings, cx: &Ctx) -> Vec<Vec<u8>> {
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *s, &mut f, cx);
    f.cmds()
        .filter_map(|c| match *c {
            Cmd::Text { text, .. } => Some(f.text_of(text).to_vec()),
            _ => None,
        })
        .collect()
}

/// Alarms: a new one, its time, days and switch set by taps, kept at
/// once in the store as the shell's reminder scan reads them, and taken
/// away; at most six, then New alarm is gone.
#[test]
fn alarms_are_made_set_kept_and_taken_away() {
    let cx = ctx_with_store();
    let mut s = clock_page(&cx);
    tap_in(&mut s, Hit::AlarmNew, &cx);
    assert_eq!(alarms(&cx).len(), 1);
    assert_eq!(s.alarm_open, Some(0), "its settings open");
    // 7:00 on weekdays: an hour down, six 5-minute steps up (6:30),
    // Saturday added; then off.
    tap_in(&mut s, Hit::AlarmStep(0, false), &cx);
    for _ in 0..6 {
        tap_in(&mut s, Hit::AlarmStep(1, true), &cx);
    }
    tap_in(&mut s, Hit::AlarmDay(5), &cx);
    let a = alarms(&cx)[0];
    assert_eq!((a.minute, a.days, a.on), (6 * 60 + 30, 0b011_1111, true));
    tap_in(&mut s, Hit::AlarmOn, &cx);
    assert!(!alarms(&cx)[0].on);
    let words = shown_words_in(&mut s, &cx);
    assert!(words.iter().any(|w| w == b"Mon Tue Wed Thu Fri Sat"));
    assert!(words.iter().any(|w| w == b"OFF"));
    // Closed by its row; every target reached by the D-pad.
    tap_in(&mut s, Hit::Alarm(0), &cx);
    assert_eq!(s.alarm_open, None);
    for _ in 1..rp_pim::alarm::MAX {
        tap_in(&mut s, Hit::AlarmNew, &cx);
    }
    assert_eq!(alarms(&cx).len(), rp_pim::alarm::MAX);
    draw_in(&mut s, &cx);
    assert!(s.nav.find(Hit::AlarmNew).is_none(), "six at most");
    // Six alarms, one open, at every scroll: inside one frame's room.
    for at in (0..1400).step_by(100) {
        s.list.scroll.set(at);
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *s, &mut f, &cx);
        let n = f.cmds().count();
        let text: usize = f
            .cmds()
            .filter_map(|c| match *c {
                Cmd::Text { text, .. } => Some(f.text_of(text).len()),
                _ => None,
            })
            .sum();
        assert!(
            n < rp_draw::MAX_CMDS && text < rp_draw::MAX_TEXT,
            "{at}: {n} commands, {text} bytes"
        );
    }
    tap_in(&mut s, Hit::AlarmDelete, &cx);
    assert_eq!(alarms(&cx).len(), rp_pim::alarm::MAX - 1);
    assert_eq!(s.alarm_open, None);
}

/// Windows Mobile's Remove Programs: the card's games (the folders in
/// Ports) are asked for once the space is in, a tap asks SURE?, a second
/// takes the game away a piece a question, and then the list and the
/// space are counted again.
#[test]
fn a_game_on_the_card_is_asked_about_then_taken_away_a_piece_at_a_time() {
    let cx = ctx();
    let mut s = app();
    let at = APPLETS
        .iter()
        .position(|a| a.name == b"Memory & programs")
        .unwrap() as u8;
    tap_hit(&mut s, Hit::Applet(at));
    assert_eq!(s.card_ask().map(|a| a.what), Some(&b"CARDSPACE"[..]));
    let mut space = [0u8; 25];
    space[16] = 1; // whole
    s.net_answer(true, &space, &cx);
    let a = s.card_ask().expect("the games asked for next");
    assert_eq!(a.what, b"CARDPORTS");
    s.net_answer(true, b"Half-Life\nDoom\n", &cx);
    let words = shown_words(&mut s);
    assert!(words.iter().any(|w| w == b"Half-Life"));
    assert!(words.iter().any(|w| w == b"Doom"));
    // The first tap only asks.
    tap_hit(&mut s, Hit::Port(1));
    assert!(s.card_ask().is_none());
    assert!(shown_words(&mut s).iter().any(|w| w == b"SURE?"));
    tap_hit(&mut s, Hit::Port(1));
    let a = s.card_ask().expect("taken away");
    assert_eq!((a.what, a.arg.get()), (&b"CARDPORTDEL"[..], &b"0 Doom"[..]));
    // More to go: asked again, the count said; a tap meanwhile does
    // nothing.
    s.net_answer(true, &[b'0', 16], &cx);
    assert_eq!(s.card_ask().map(|a| a.what), Some(&b"CARDPORTDEL"[..]));
    assert!(
        shown_words(&mut s)
            .iter()
            .any(|w| w == b"Taking it away: 16 gone")
    );
    tap_hit(&mut s, Hit::Port(0));
    assert_eq!(s.port_sure, None);
    // Gone: the space, then the games, counted again.
    s.net_answer(true, &[b'1', 3], &cx);
    assert_eq!(s.card_ask().map(|a| a.what), Some(&b"CARDSPACE"[..]));
    s.net_answer(true, &space, &cx);
    assert_eq!(s.card_ask().map(|a| a.what), Some(&b"CARDPORTS"[..]));
    s.net_answer(true, b"Half-Life\n", &cx);
    let words = shown_words(&mut s);
    assert!(!words.iter().any(|w| w == b"Doom"));
    // A card with none says where games go.
    s.net_answer(true, b"", &cx);
    s.asked = b"CARDPORTS";
    s.net_answer(true, b"", &cx);
    assert!(
        shown_words(&mut s)
            .iter()
            .any(|w| w == b"No games on the card")
    );
}

/// The pick (2026-12-26): the levels darker than Windows Mobile's dimmest
/// stay amber with a line at their end, wherever the knob stands.
#[test]
fn the_brightness_slider_marks_its_night_part() {
    let t = Rect::new(100, 50, 200, 4);
    for level in [LIGHT_LEVEL_MIN, 40] {
        let mut f = std::boxed::Box::new(Frame::new());
        light_slider(&mut f, &ctx(), t, level);
        let drawn: std::vec::Vec<_> = f
            .cmds()
            .filter_map(|c| match c {
                Cmd::Fill { r, color } => Some((true, *r, *color)),
                Cmd::Tint { r, color } if r.w == 2 => Some((false, *r, *color)),
                _ => None,
            })
            .collect();
        let end = t.x + t.w * u16::from(light_level_place(LIGHT_LEVEL_WAKE)) / 100;
        let night = Rect::new(t.x, t.y, end - t.x, t.h);
        assert_eq!(drawn[0], (true, night, kit::AMBER));
        // the line laid over, so no look shows the wallpaper through it
        let line = Rect::new(end, t.y - 5, 2, t.h + 10);
        assert_eq!(drawn[drawn.len() - 1], (false, line, TEXT));
        assert_eq!(drawn.len(), if level < LIGHT_LEVEL_WAKE { 2 } else { 3 });
    }
}

/// The Agenda page's clock opens Clock & alarms (it said long after the
/// page was made: R689), fresh and already open.
#[test]
fn the_agenda_s_clock_opens_clock_and_alarms() {
    let mut slot = core::mem::MaybeUninit::uninit();
    let s = Settings::new_in(&mut slot, 19_723, sys(), rp_app::INTENT_CLOCK);
    assert_eq!(s.page, Page::Clock);
    s.go(Page::Home);
    assert!(s.reopen(rp_app::INTENT_CLOCK));
    assert_eq!(s.page, Page::Clock);
}
