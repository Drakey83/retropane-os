use rp_draw::{Glyph, MAX_CMDS};

use super::weather_settings::Item;
use super::*;

static G: Glyph = Glyph {
    w: 1,
    h: 1,
    left: 0,
    top: 1,
    advance: 8,
    cover: &[255],
    sub: 0,
};
static GLYPHS: [Glyph; 0xB1 - 0x20] = [G; 0xB1 - 0x20];
static FONT: Font = Font {
    line: 12,
    ascent: 10,
    first: 0x20,
    glyphs: &GLYPHS,
    glow: Some(&FONT_GLOW),
    glows: false,
    more: None,
};
static FONT_GLOW: Font = Font {
    line: 12,
    ascent: 10,
    first: 0x20,
    glyphs: &GLYPHS,
    glow: None,
    glows: true,
    more: None,
};

/// A picture for every slot: the frame holds as many commands as the
/// device's, whose pictures are all there (with none, a test counted fewer
/// commands than the X51v draws and missed Hourly's 2D frame overflowing:
/// 185 commands against 160).
static PIC: Image = Image {
    w: 4,
    h: 4,
    px: &[0; 16],
};

thread_local! {
    /// The store of the shell made last on this thread (the tests'
    /// renderers draw its pictures).
    static STORE: core::cell::Cell<Option<&'static rp_draw::pics::Pics<'static>>> =
        const { core::cell::Cell::new(None) };
}

/// The store of the shell made last.
fn store() -> &'static rp_draw::pics::Pics<'static> {
    STORE.with(core::cell::Cell::get).expect("a shell made")
}

/// A store with a 4 px picture for every condition at every size and room
/// for Hourly's graph (leaked: the shell's handles are checked against a
/// live store, as on the X51v).
fn every_pic() -> Icons {
    const CLASSES: [(u16, u16, u8); 3] = [
        (4, 4, 88),
        (weather_app::GRAPH_PIC.0, weather_app::GRAPH_PIC.1, 1),
        (chart::CHART_PIC.0, chart::CHART_PIC.1, 1),
    ];
    let store: &'static rp_draw::pics::Pics<'static> =
        Box::leak(Box::new(rp_draw::pics::Pics::new(
            Box::leak(vec![0; rp_draw::pics::Pics::words(&CLASSES)].into_boxed_slice()),
            &CLASSES,
        )));
    STORE.with(|s| s.set(Some(store)));
    let mut icons = Icons::NONE;
    for size in Size::ALL {
        for p in icons.of_mut(size) {
            *p = store.alloc(4, 4);
        }
    }
    icons.radar = [Some(&PIC); 3];
    icons
}

pub(crate) fn shell(dev: bool) -> Shell {
    let mut s = Shell::new(
        Fonts {
            ui: &FONT,
            label: &FONT,
            big: &FONT,
            num: &FONT,
            title: &FONT,
        },
        every_pic(),
        dev,
    );
    // The lists the device keeps in its RAM pool (R191).
    s.keep_lists(std::vec![0; SHOWN_WORDS].leak());
    // Hourly's graph, painted as the device paints it.
    let pics = store();
    let (gw, gh) = weather_app::GRAPH_PIC;
    let graph = pics.alloc(gw, gh);
    if let Some(g) = graph {
        pics.write(g, |px| s.paint_graph(px));
    }
    s.set_graph(graph);
    s
}

/// The right softkey: on Weather its Menu, then the menu's Settings row
/// (R469: the band's menu, Settings after its actions, as every app's);
/// elsewhere the softkey alone.
/// A tap on the status bar's open part, beside the title (its middle lies
/// on the speaker in a full-screen app, the status left of the minimize and
/// X): it drops the shade.
pub(crate) const SHADE_TAP: Rect = Rect::new(shade::BAR.x + 4, 8, 4, 4);

pub(crate) fn soft_right(s: &mut Shell) -> Action {
    // On Weather its settings, by the band's three dots (R867: the right
    // softkey is Refresh there, the menu the dots alone)
    let a = if s.screen() == Screen::Weather && s.chart.is_none() {
        let r = s.rect_of(Target::More);
        tap(s, r)
    } else {
        tap(s, SOFT_RIGHT)
    };
    if s.screen() == Screen::Weather && s.weather_menu {
        let n = s.weather_actions().1;
        return tap(s, rp_app::menu::Menu::row(n, n));
    }
    a
}

/// A frame set up as [`Shell::frame`] sets one before it draws (the
/// screen's window under it, R201; the backdrop picture; the look's glass
/// streaks, R542), for the tests that draw a screen in full to compare:
/// one place, so none of them misses what the frame sets (a light-look
/// frame drawn against dark streaks differed by a shade everywhere).
fn as_framed(s: &Shell) -> Frame {
    let mut g = Frame::new();
    g.set_floor(s.floor());
    g.set_floor_picture(s.backdrops && s.floor().is_some());
    g.set_streak_look(s.streaks());
    g
}

pub(crate) fn tap(s: &mut Shell, r: Rect) -> Action {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    s.input(Input::PenDown { x, y });
    s.input(Input::PenUp { x, y })
}

pub(crate) fn drawn(s: &mut Shell) -> Frame {
    let mut f = Frame::new();
    s.frame(&mut f);
    f
}

#[test]
fn the_first_frame_is_the_whole_screen_and_fits() {
    let mut s = shell(true);
    assert!(s.needs_frame());
    let f = drawn(&mut s);
    assert_eq!(f.dirty(), &[Rect::new(0, 0, W, H)]);
    assert!(!f.overflowed());
    assert!(f.cmds().count() < MAX_CMDS);
    assert!(!s.needs_frame());
    // With the menu open, the busiest scene still fits.
    tap(&mut s, START);
    let f = drawn(&mut s);
    assert!(!f.overflowed(), "{} commands", f.cmds().count());
}

#[test]
fn start_opens_and_closes_the_menu() {
    let mut s = shell(false);
    drawn(&mut s);
    assert_eq!(tap(&mut s, START), Action::Redraw);
    assert!(s.menu_open());
    let f = drawn(&mut s);
    assert!(
        f.dirty()
            .iter()
            .any(|d| d.intersect(&s.menu_rect()) == s.menu_rect())
    );
    assert_eq!(tap(&mut s, START), Action::Redraw);
    assert!(!s.menu_open());
}

#[test]
fn a_tap_outside_the_menu_closes_it_and_does_nothing_else() {
    let mut s = shell(false);
    tap(&mut s, START);
    // Where a quick button is, under nothing of the menu? The menu covers
    // the left; the last quick button is at the right.
    let r = quick_rect(4);
    assert!(!s.menu_rect().contains_point(r.x + 10, r.y + 10));
    tap(&mut s, r);
    assert!(!s.menu_open());
    assert_eq!(s.notice(), None, "the tap only closed the menu");
}

#[test]
fn placeholders_say_not_yet_and_the_notice_goes() {
    let mut s = shell(false);
    s.tick(1000);
    // The first quick button starts a note (batch 1 of the core apps);
    // the second has no program yet.
    tap(&mut s, quick_rect(1));
    assert_eq!(s.notice(), Some(not_yet(QUICK[1])));
    drawn(&mut s);
    assert_eq!(s.tick(1000 + NOTICE_MS - 1), Action::Nothing);
    assert_eq!(s.tick(1000 + NOTICE_MS), Action::Redraw);
    assert_eq!(s.notice(), None);
    let f = drawn(&mut s);
    assert_eq!(f.dirty(), &[s.notice_area()]);
}

#[test]
fn a_tap_that_slides_off_its_target_does_nothing() {
    let mut s = shell(false);
    let r = quick_rect(1);
    s.input(Input::PenDown {
        x: r.x + 5,
        y: r.y + 5,
    });
    assert_eq!(s.input(Input::PenUp { x: 5, y: 300 }), Action::Redraw); // unpressed
    assert_eq!(s.notice(), None);
}

#[test]
fn back_to_loader_only_in_test_images() {
    let mut s = shell(false);
    tap(&mut s, START);
    assert_eq!(s.menu_len() as usize, MENU.len());
    let mut s = shell(true);
    tap(&mut s, START);
    let last = s.menu_len() - 1;
    assert_eq!(tap(&mut s, Shell::menu_entry(last)), Action::BackToLoader);
}

#[test]
fn menu_entries_close_the_menu_and_today_says_nothing() {
    let mut s = shell(false);
    tap(&mut s, START);
    tap(&mut s, Shell::menu_entry(0)); // Today
    assert!(!s.menu_open());
    assert_eq!(s.notice(), None);
    tap(&mut s, START);
    tap(&mut s, Shell::menu_entry(Shell::menu_row("Settings")));
    assert_eq!(s.notice(), Some("Not yet: Settings"));
}

#[test]
fn the_d_pad_reaches_every_target() {
    let mut s = shell(false);
    // The first key press shows the focus on Start.
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::Start));
    // Down to the weather hero (straight below, though wide), down to the
    // quick row under its middle, across it, down to the softkeys.
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::Hero));
    // The five days under it, along them both ways (the user on the X51v
    // 2026-12-03: they did nothing), then down to the calendar panel.
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::Day(2)));
    for (k, want) in [(Key::Left, 1), (Key::Left, 0), (Key::Left, 0)] {
        s.input(Input::Key(k));
        assert_eq!(s.focus(), Some(Target::Day(want)));
    }
    for want in 1..=4 {
        s.input(Input::Key(Key::Right));
        assert_eq!(s.focus(), Some(Target::Day(want)));
    }
    s.input(Input::Key(Key::Up));
    assert_eq!(s.focus(), Some(Target::Hero));
    s.input(Input::Key(Key::Down));
    // The calendar panel, its tasks line on the right and back; down from
    // either to the quick row.
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::Agenda));
    s.input(Input::Key(Key::Right));
    assert_eq!(s.focus(), Some(Target::TasksLine));
    s.input(Input::Key(Key::Right));
    assert_eq!(s.focus(), Some(Target::TasksLine));
    s.input(Input::Key(Key::Left));
    assert_eq!(s.focus(), Some(Target::Agenda));
    s.input(Input::Key(Key::Right));
    s.input(Input::Key(Key::Up));
    assert_eq!(s.focus(), Some(Target::Day(2)));
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::Agenda));
    // The slot's dots under it (R665), then the quick row.
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::Cards));
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::Quick(2)));
    s.input(Input::Key(Key::Left));
    s.input(Input::Key(Key::Left));
    assert_eq!(s.focus(), Some(Target::Quick(0)));
    for i in 1..5 {
        s.input(Input::Key(Key::Right));
        assert_eq!(s.focus(), Some(Target::Quick(i)));
    }
    // Past the edge: stays.
    s.input(Input::Key(Key::Right));
    assert_eq!(s.focus(), Some(Target::Quick(4)));
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::SoftRight));
    s.input(Input::Key(Key::Left));
    assert_eq!(s.focus(), Some(Target::SoftLeft));
    s.input(Input::Key(Key::Up));
    assert!(matches!(s.focus(), Some(Target::Quick(_))));
    // Enter acts on the focus (a quick button with no program yet: the
    // first one starts a note).
    s.input(Input::Key(Key::Right));
    assert!(matches!(s.focus(), Some(Target::Quick(1..))));
    s.input(Input::Key(Key::Enter));
    assert!(s.notice().is_some());
}

#[test]
fn todays_note_button_opens_notes_on_a_new_note() {
    let mut s = shell(true);
    s.use_programs(true);
    // (Down first: with nothing focused, Left and Right turn to the card
    // beside, R701)
    while s.focus() != Some(Target::Quick(0)) {
        let was = s.focus();
        s.input(Input::Key(if matches!(was, Some(Target::Quick(_))) {
            Key::Left
        } else {
            Key::Down
        }));
        assert_ne!(s.focus(), was, "the D-pad never reached Note");
    }
    assert_eq!(s.input(Input::Key(Key::Enter)), Action::OpenProgram(3));
    assert_eq!(s.take_intent(), rp_app::INTENT_NEW);
}

#[test]
fn the_d_pad_walks_the_menu_and_home_goes_back() {
    let mut s = shell(true);
    s.input(Input::Key(Key::Enter)); // focus Start
    s.input(Input::Key(Key::Enter)); // open
    assert!(s.menu_open());
    assert_eq!(s.focus(), Some(Target::Menu(0)));
    for i in 1..s.menu_len() {
        s.input(Input::Key(Key::Down));
        assert_eq!(s.focus(), Some(Target::Menu(i)));
    }
    s.input(Input::Key(Key::Home));
    assert!(!s.menu_open());
    assert_eq!(s.focus(), None);
}

#[test]
fn a_new_minute_redraws_only_the_clocks() {
    let mut s = shell(false);
    let t = Time {
        hour: 9,
        minute: 41,
        weekday: 1,
        day: 13,
        month: 10,
    };
    s.set_time(t);
    drawn(&mut s);
    assert_eq!(s.set_time(t), Action::Nothing);
    s.set_time(Time { minute: 42, ..t });
    let f = drawn(&mut s);
    let area: u32 = f
        .dirty()
        .iter()
        .map(|r| u32::from(r.w) * u32::from(r.h))
        .sum();
    assert!(area < u32::from(W) * u32::from(H) / 8, "{:?}", f.dirty());
    assert!(f.dirty().contains(&TITLE_CLOCK));
}

/// R963: the contrast dial is under the draw list (the panels' art takes it
/// in the renderer), so a new dial draws the whole screen, not only where
/// the list differs.
#[test]
fn a_new_contrast_dial_draws_the_whole_screen() {
    let mut s = shell(false);
    drawn(&mut s);
    drawn(&mut s);
    s.set_dial(5, false);
    let f = drawn(&mut s);
    assert_eq!(f.dirty(), &[Rect::new(0, 0, W, H)]);
    // the same dial again: nothing
    s.set_dial(5, false);
    let f = drawn(&mut s);
    assert_ne!(f.dirty(), &[Rect::new(0, 0, W, H)]);
}

#[test]
fn text_formats() {
    let mut b = [0; 32];
    let t = Time {
        hour: 0,
        minute: 0,
        weekday: 1,
        day: 13,
        month: 10,
    };
    assert_eq!(date_line(&mut b, t, false), b"TUE 13 OCTOBER");
    // The region's order (R383 follow-on): month first in the US.
    assert_eq!(date_line(&mut b, t, true), b"TUE OCTOBER 13");
    let t = Time {
        weekday: 6,
        day: 1,
        month: 1,
        ..t
    };
    assert_eq!(date_line(&mut b, t, false), b"SUN 1 JANUARY");
    assert_eq!(date_line(&mut b, t, true), b"SUN JANUARY 1");
    // Out-of-range values are clamped, never a panic.
    let bad = Time {
        hour: 99,
        minute: 99,
        weekday: 99,
        day: 0,
        month: 0,
    };
    assert_eq!(date_line(&mut b, bad, false), b"SUN 1 JANUARY");
    assert_eq!(date_line(&mut b, bad, true), b"SUN JANUARY 1");
}

#[test]
fn many_changes_between_frames_merge() {
    let mut s = shell(false);
    drawn(&mut s);
    for i in 0..40u16 {
        s.input(Input::PenDown {
            x: i * 11,
            y: i * 15,
        });
        s.input(Input::PenUp {
            x: i * 11,
            y: i * 15,
        });
    }
    let f = drawn(&mut s);
    assert!(f.dirty().len() <= rp_draw::MAX_DIRTY);
}

/// Draws only what the shell marked dirty, frame after frame, and checks
/// the plane against a full redraw of the same state every time: a change
/// the shell forgets to mark shows up here.
#[test]
fn incremental_frames_match_full_redraws() {
    use rp_draw::Renderer;
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;

    let (w, h) = (u32::from(W), u32::from(H));
    let mut px = vec![0; (w * h) as usize];
    let mut plane = vec![0u8; (w * h * 4) as usize];
    let mut inc = CpuRenderer::new(
        Layer::new(&mut px, w, h, w as usize).unwrap(),
        &mut plane,
        w as usize * 4,
        PlaneFormat::Argb8888,
    );
    let mut s = shell(true);
    inc.set_pics(store());
    let mut f = Frame::new();
    let mut seed = 0x1234_5678u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut now = 0;
    // Every text run of the whole scene, placed: one that appears (new
    // words, or old ones moved) must lie inside what the frame marks
    // changed, even where the test font draws no pixels for it (the
    // key-entry count once didn't, 2026-10-30).
    let placed = |s: &Shell| {
        let mut g = Frame::new();
        s.scene(&mut g);
        g.cmds_clipped()
            .filter_map(|(c, clip)| match *c {
                Cmd::Text {
                    x,
                    baseline,
                    text,
                    font,
                    ..
                } => {
                    // The line box (the bounds less their overhang margin,
                    // which a run at x 0 has no room for), inside its clip
                    // (what can show).
                    let b = Rect::new(
                        x,
                        baseline.saturating_sub(u16::from(font.ascent)),
                        font.width(g.text_of(text)),
                        u16::from(font.line),
                    )
                    .intersect(&clip);
                    Some((x, baseline, g.text_of(text).to_vec(), b))
                }
                _ => None,
            })
            .collect::<std::vec::Vec<_>>()
    };
    for step in 0..300 {
        let before = placed(&s);
        let r = next();
        let (x, y) = ((r % u32::from(W)) as u16, ((r >> 10) % u32::from(H)) as u16);
        match r % 7 {
            0 | 1 => {
                s.input(Input::PenDown { x, y });
                s.input(Input::PenUp { x, y });
            }
            2 => {
                s.input(Input::PenDown { x, y });
                s.input(Input::PenUp { x: y % W, y: x });
            }
            3 => {
                let k = [
                    Key::Up,
                    Key::Down,
                    Key::Left,
                    Key::Right,
                    Key::Enter,
                    Key::Home,
                ];
                s.input(Input::Key(k[(r >> 3) as usize % k.len()]));
            }
            4 => {
                now += 700;
                s.tick(now);
            }
            // Data that may show anywhere, or nowhere on the screen open:
            // the frame marks only where its draw list changed (R191).
            5 => match (r >> 3) % 3 {
                0 => {
                    let size =
                        [Size::Hero, Size::Card, Size::Mid, Size::Row][(r >> 5) as usize % 4];
                    let icon = (r >> 7) as usize % 22;
                    let other = s.pic(size, (icon + 1) % 22);
                    s.set_pic(size, icon, if r & 0x8000 == 0 { None } else { other });
                }
                1 => {
                    let mut w = *s.forecast();
                    w.now.temp += i16::from(r & 0x400 == 0) * 2 - 1;
                    if r & 0x800 == 0 {
                        w.days.rotate_left(1);
                    }
                    s.set_forecast(w);
                }
                _ => {
                    let g = s.graph();
                    s.set_graph(None);
                    s.frame(&mut f);
                    inc.draw(&f);
                    s.set_graph(g);
                }
            },
            // Into the Weather app's lower screens and their keys (the
            // key-entry count once sat outside what it marked changed).
            6 if r & 0x100 == 0 => {
                s.input(Input::Key(Key::Home));
                let cap = |k: u32| Target::Cap(((r >> k) % 41) as u8);
                for t in [
                    Target::Hero,
                    Target::SoftRight,
                    Target::Row(if r & 0x1000 == 0 {
                        4
                    } else {
                        ((r >> 13) % 8) as u8
                    }),
                    cap(15),
                    cap(20),
                ] {
                    let rr = s.rect_of(t);
                    let (x, y) = (rr.x + rr.w / 2, rr.y + rr.h / 2);
                    s.input(Input::PenDown { x, y });
                    s.input(Input::PenUp { x, y });
                }
            }
            _ => {
                let t = Time {
                    hour: (r >> 4) as u8 % 24,
                    minute: (r >> 9) as u8 % 60,
                    weekday: (r >> 15) as u8 % 7,
                    day: 1 + (r >> 18) as u8 % 31,
                    month: 1 + (r >> 23) as u8 % 12,
                };
                s.set_time(t);
            }
        }
        s.frame(&mut f);
        for (x, y, t, b) in placed(&s) {
            if t.is_empty()
                || b.is_empty()
                || before
                    .iter()
                    .any(|(x0, y0, t0, _)| (*x0, *y0, t0) == (x, y, &t))
            {
                continue;
            }
            assert!(
                f.dirty().iter().any(|d| d.intersect(&b) == b),
                "step {step} ({:?}): {:?} at ({x}, {y}) is new but not marked changed (bounds {b:?}, dirty {:?})",
                s.screen(),
                std::string::String::from_utf8_lossy(&t),
                f.dirty()
            );
        }
        inc.draw(&f);
        // The same state, drawn in full on a fresh plane.
        let mut px2 = vec![0; (w * h) as usize];
        let mut plane2 = vec![0u8; (w * h * 4) as usize];
        let mut full = CpuRenderer::new(
            Layer::new(&mut px2, w, h, w as usize).unwrap(),
            &mut plane2,
            w as usize * 4,
            PlaneFormat::Argb8888,
        );
        full.set_pics(store());
        let mut g = as_framed(&s);
        s.scene(&mut g);
        s.look(&mut g);
        g.tint_the_glass(); // (as `frame` ends, R487)
        g.damage(Rect::new(0, 0, W, H));
        full.draw(&g);
        let first = inc
            .plane()
            .iter()
            .zip(full.plane())
            .position(|(a, b)| a != b)
            .map(|i| ((i / 4) % W as usize, (i / 4) / W as usize));
        assert!(
            first.is_none(),
            "step {step} ({:?}, input {}): incremental differs from full at {first:?}",
            s.screen(),
            r % 7
        );
    }
}

/// A panel like the X51v's: raw X follows the vertical, raw Y the
/// horizontal mirrored. `bend` pushes the centre's raw X (a non-linear
/// panel).
fn raw_at(x: u16, y: u16, bend: bool) -> (u16, u16) {
    let mut rx = 99 + u32::from(y) * 4128 / 1000;
    let ry = 3719 - u32::from(x) * 7083 / 1000;
    if bend && (200..280).contains(&x) && (280..360).contains(&y) {
        rx += 120;
    }
    (rx as u16, ry as u16)
}

/// Holds the pen on screen point `(x, y)` for `n` readings, then lifts.
fn hold(s: &mut Shell, x: u16, y: u16, n: usize, bend: bool) -> Action {
    let (rx, ry) = raw_at(x, y, bend);
    for _ in 0..n {
        s.input(Input::Raw { rx, ry });
    }
    s.input(Input::RawUp)
}

fn open_align(s: &mut Shell) {
    // Settings' Screen & region (One Settings, R586: Start's tools moved).
    s.open_place(rp_app::system::Place::Tool(rp_app::system::TOOL_ALIGN));
    assert!(s.aligning() && s.wants_raw());
}

#[test]
fn the_align_screen_finds_the_panel() {
    let mut s = shell(true);
    open_align(&mut s);
    for &(x, y) in &align::TARGETS {
        assert_eq!(hold(&mut s, x, y, align::HOLD, false), Action::Redraw);
    }
    let Action::Calibrated(cal) = hold(&mut s, align::CHECK.0, align::CHECK.1, align::HOLD, false)
    else {
        panic!("not calibrated");
    };
    assert!(!s.aligning());
    // its readings, once, as the new map sees them
    let points = s.aligned().expect("the readings kept");
    assert!(points.iter().all(|p| cal.miss(p) <= 1));
    assert!(s.aligned().is_none());
    // Anywhere on screen now maps back within a pixel.
    for (x, y) in [(10, 10), (470, 630), (240, 500), (100, 200)] {
        let (rx, ry) = raw_at(x, y, false);
        let (mx, my) = cal.to_screen(rx, ry, (W, H));
        assert!(
            mx.abs_diff(x) <= 1 && my.abs_diff(y) <= 1,
            "{x},{y} -> {mx},{my}"
        );
    }
    // The frames while it ran fit.
    let f = drawn(&mut s);
    assert!(!f.overflowed());
}

#[test]
fn the_align_screen_wants_a_real_hold() {
    let mut s = shell(true);
    open_align(&mut s);
    let (x, y) = align::TARGETS[0];
    hold(&mut s, x, y, align::HOLD - 1, false);
    assert!(s.aligning());
    // Still on the first target, and it says why.
    let mut f = Frame::new();
    s.frame(&mut f);
    assert!(f.cmds().count() > 0);
    hold(&mut s, x, y, align::HOLD, false);
    let (x, y) = align::TARGETS[1];
    hold(&mut s, x, y, align::HOLD, false);
}

#[test]
fn a_bent_panel_or_a_missed_check_starts_again() {
    let mut s = shell(true);
    open_align(&mut s);
    for &(x, y) in &align::TARGETS {
        hold(&mut s, x, y, align::HOLD, true);
    }
    // The corners' fit misses the bent centre: back to the first target.
    assert!(s.aligning());
    for &(x, y) in &align::TARGETS {
        hold(&mut s, x, y, align::HOLD, false);
    }
    // The check tap far from the dot: once more.
    assert_eq!(hold(&mut s, 50, 600, align::HOLD, false), Action::Redraw);
    assert!(s.aligning());
}

#[test]
fn home_leaves_the_align_screen_unchanged() {
    let mut s = shell(true);
    open_align(&mut s);
    assert_eq!(s.input(Input::Key(Key::Home)), Action::Redraw);
    assert!(!s.aligning());
    // Raw readings outside it do nothing.
    assert_eq!(s.input(Input::Raw { rx: 1, ry: 1 }), Action::Nothing);
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[test]
fn the_today_layout_fits_the_screen_and_nothing_overlaps() {
    let mut boxes = vec![TITLE, HERO, FORECAST_ROW, CALENDAR_PANEL, SOFTKEYS];
    // The cards sit inside the row, below the icons' headroom.
    let card = Rect::new(FORECAST_ROW.x, FORECAST_TOP, FORECAST_ROW.w, FORECAST_H);
    assert!(FORECAST_ROW.union(&card) == FORECAST_ROW);
    boxes.extend((0..5).map(quick_rect));
    for r in &boxes {
        assert!(r.x + r.w <= W && r.y + r.h <= H, "{r:?} leaves the screen");
    }
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            assert!(!overlap(*a, *b), "{a:?} overlaps {b:?}");
        }
    }
    // The date sits inside the hero; the five forecast cards inside their row.
    assert!(HERO.union(&DATE_BOX) == HERO);
    const { assert!(4 * FORECAST_STEP + FORECAST_W <= FORECAST_ROW.w) };
    // The weather icon's box reaches over the hero's top right, as in the
    // mock-ups, but stays on the screen.
    const { assert!(HERO_ICON.x + HERO_ICON.w <= W) };
}

#[test]
fn a_new_day_redraws_the_date_and_forecast_names_not_the_screen() {
    let mut s = shell(false);
    drawn(&mut s);
    let monday = Time {
        hour: 23,
        minute: 59,
        weekday: 0,
        day: 12,
        month: 10,
    };
    s.set_time(monday);
    drawn(&mut s);
    s.set_time(Time {
        hour: 0,
        minute: 0,
        weekday: 1,
        day: 13,
        ..monday
    });
    let f = drawn(&mut s);
    for want in [TITLE_CLOCK, DATE_BOX, FORECAST_ROW] {
        assert!(
            f.dirty().contains(&want),
            "{want:?} not redrawn: {:?}",
            f.dirty()
        );
    }
    // A minute within the day redraws neither of the day's boxes.
    s.set_time(Time {
        minute: 1,
        weekday: 1,
        day: 13,
        hour: 0,
        ..monday
    });
    let f = drawn(&mut s);
    assert!(!f.dirty().contains(&DATE_BOX) && !f.dirty().contains(&FORECAST_ROW));
}

/// Every text the frame draws.
fn texts(f: &Frame) -> Vec<Vec<u8>> {
    f.cmds()
        .filter_map(|c| match *c {
            Cmd::Text { text, .. } => Some(f.text_of(text).to_vec()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_title_clock_is_twelve_hour_with_am_and_pm() {
    let mut s = shell(false);
    s.set_time(Time {
        hour: 14,
        minute: 5,
        ..Time::default()
    });
    assert!(texts(&drawn(&mut s)).contains(&b"2:05 PM".to_vec()));
}

#[test]
fn the_hero_and_days_read_the_forecast_including_frost_and_heat() {
    let mut s = shell(false);
    let f = drawn(&mut s);
    let t = texts(&f);
    assert!(t.contains(&b"72;".to_vec()), "{t:?}");
    assert!(
        t.iter()
            .any(|x| x.starts_with(b"High 75\x7f  Low 52\x7f  Feels ")),
        "{t:?}"
    );
    assert!(t.contains(&b"73\x7f 52\x7f".to_vec()));
    // A winter morning and a desert afternoon: no leading zeros, no caps.
    s.wx.now.temp = -70;
    s.wx.days[1].high = 463;
    s.wx.days[1].low = 50;
    s.dirty(Rect::new(0, 0, W, H));
    let t = texts(&drawn(&mut s));
    assert!(t.contains(&b"19;".to_vec()), "{t:?}");
    assert!(t.contains(&b"115\x7f 41\x7f".to_vec()), "{t:?}");
    s.region = Region::METRIC;
    s.wx.now.temp = -70;
    s.dirty(Rect::new(0, 0, W, H));
    assert!(texts(&drawn(&mut s)).contains(&b"-7;".to_vec()));
}

fn weather(page: u8) -> Shell {
    let mut s = shell(true);
    drawn(&mut s);
    tap(&mut s, HERO);
    assert_eq!(s.screen(), Screen::Weather);
    s.settle();
    if page > 0 {
        tap(&mut s, weather_app::tab_rect(page));
        s.settle();
    }
    s
}

/// R1198: nothing on the radar's page moves as it comes, so it has no
/// entrance: the X51v's log called 634 ms of the same page a movement at 10
/// frames a second.
#[test]
fn the_radar_comes_whole_with_no_entrance() {
    use rp_app::system::Light;
    let page = |s: &mut Shell| {
        let mut f = Frame::new();
        s.redraw_all();
        s.frame(&mut f);
        std::format!("{:?}", f.cmds().collect::<Vec<_>>())
    };
    for light in [false, true] {
        let mut s = weather(0);
        let mut sys = s.system();
        sys.light = if light { Light::Light } else { Light::Dark };
        s.set_system(sys);
        s.set_tab(weather_app::RADAR);
        assert!(s.anim.is_none() && !s.animating());
        let whole = page(&mut s);
        // with the entrance it had: the same page at every step of it
        s.anim = Some(s.now);
        for ms in [0, 16, 100, 270, 500] {
            s.anim = Some(s.now.wrapping_sub(ms));
            assert!(page(&mut s) == whole, "{ms} ms in");
        }
        s.anim = None;
        // the other pages keep theirs
        s.set_tab(1);
        assert!(s.animating());
    }
}

/// R1198: the place's map may be made ready while another of Weather's
/// pages is up; Radar then asks for it in the same pass as its tap.
#[test]
fn the_radar_s_map_is_wanted_ahead_and_at_the_tap() {
    let mut s = weather(0);
    assert_eq!(s.radar_ahead(), Some(s.radar_key()));
    assert!(!s.radar_told());
    s.set_tab(weather_app::RADAR);
    assert_eq!(s.radar_ahead(), None);
    assert_eq!(s.radar_map_wanted(), Some(s.radar_key()));
    s.radar_map_card(Some(7));
    assert!(s.radar_told());
    s.radar_map_in();
    assert!(!s.radar_told());
    s.set_tab(0);
    assert_eq!(s.radar_ahead(), None, "it is in");
    s.radar_released();
    assert!(s.radar_ahead().is_some());
    s.go_today();
    assert_eq!(s.radar_ahead(), None);
}

#[test]
fn the_hero_opens_weather_and_home_comes_back() {
    let mut s = weather(0);
    assert_eq!(s.weather_page(), (0, 0));
    assert_eq!(s.input(Input::Key(Key::Home)), Action::Redraw);
    assert_eq!(s.screen(), Screen::Today);
    // The D-pad reaches the hero from Start, and Enter opens it.
    s.input(Input::Key(Key::Enter));
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::Hero));
    s.input(Input::Key(Key::Enter));
    assert_eq!(
        (s.screen(), s.focus()),
        (Screen::Weather, Some(Target::Tab(0)))
    );
    // The Start menu's Today entry also comes home.
    tap(&mut s, START);
    tap(&mut s, Shell::menu_entry(0));
    assert_eq!(s.screen(), Screen::Today);
}

/// Today's five days are buttons, by stylus and D-pad (the user on the
/// X51v 2026-12-03): each opens Weather on that day's page (R476), over
/// 10 Day.
#[test]
fn each_of_today_s_days_opens_its_own_page() {
    for i in 0..5 {
        let mut s = weather(0);
        s.input(Input::Key(Key::Home));
        assert_eq!(s.screen(), Screen::Today);
        let r = s.rect_of(Target::Day(i));
        tap(&mut s, r);
        assert_eq!(
            (s.screen(), s.weather_page().0, s.day_open()),
            (Screen::Weather, 2, Some(i + 1)),
            "day {i}"
        );
        s.settle();
        // Back: 10 Day, then Today.
        s.go_back();
        assert_eq!(
            (s.screen(), s.weather_page().0, s.day_open()),
            (Screen::Weather, 2, None)
        );
        s.go_back();
        assert_eq!(s.screen(), Screen::Today);
    }
    let mut s = weather(0);
    s.input(Input::Key(Key::Home));
    s.input(Input::Key(Key::Enter));
    s.input(Input::Key(Key::Down));
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::Day(2)));
    s.input(Input::Key(Key::Enter));
    assert_eq!(
        (s.screen(), s.day_open(), s.focus()),
        (Screen::Weather, Some(3), Some(Target::Chip(1)))
    );
}

/// The hours the picked picture shows, as the X51v reads them, and the
/// forecast's days around them (Wednesday 9 December 2026 first).
fn with_hours(s: &mut Shell) {
    use rp_weather::dayhours::{DayHours, Reader};
    for (k, d) in s.wx.days.iter_mut().enumerate() {
        d.weekday = (2 + k as u8) % 7;
    }
    let p = s.wset.place();
    let (mut r, mut h) = (Reader::START, DayHours::EMPTY);
    r.begin(p.lat, p.lon, &mut h);
    r.feed(
        include_bytes!("../../weather/tests/data/open-meteo-days-made.json"),
        &mut h,
    );
    assert!(r.end(&mut h));
    s.day_hours(Some(&h));
}

/// R476, the pick A: a strip of days, the day, its hours as one graph,
/// its wind, by the stylus and the D-pad.
#[test]
fn a_day_opens_its_own_page_and_the_days_turn() {
    let mut s = weather(2);
    with_hours(&mut s);
    let says = |s: &mut Shell, t: &[u8]| {
        s.dirty(Rect::new(0, 0, W, H));
        let f = drawn(s);
        let all = texts(&f);
        assert_eq!(kit_clip(&f), None);
        assert!(
            all.contains(&t.to_vec()),
            "{:?} in {:?}",
            String::from_utf8_lossy(t),
            all.iter()
                .map(|t| String::from_utf8_lossy(t))
                .collect::<Vec<_>>()
        );
    };
    let row = s.rect_of(Target::DayRow(1));
    tap(&mut s, row);
    s.settle();
    assert_eq!(s.day_open(), Some(1));
    for t in [
        &b"Thursday"[..],
        b"THURSDAY, DECEMBER 10",
        b"Rain from noon to 5 PM",
        b"Seattle \x80 rain from noon to 5 PM",
        b"Sunrise 7:51 AM",
        b"Sunset 4:19 PM",
        b"SW 12 mph, gusts 24",
        b"Noon",
        b"Wed",
        b"Sun",
    ] {
        says(&mut s, t);
    }
    // A chip, then a swipe each way.
    let r = s.rect_of(Target::Chip(2));
    tap(&mut s, r);
    assert_eq!(s.day_open(), Some(2));
    for (x0, x1, want) in [(400u16, 60u16, 3), (60, 400, 2)] {
        s.input(Input::PenDown { x: x0, y: 400 });
        s.input(Input::PenMove { x: x1, y: 400 });
        s.input(Input::PenUp { x: x1, y: 400 });
        assert_eq!((s.day_open(), s.weather_page().0), (Some(want), 2));
    }
    // The D-pad: a day a press, to both ends, the day's chip always there.
    for _ in 0..12 {
        s.input(Input::Key(Key::Right));
        let k = s.day_open().unwrap();
        assert!((0..5).any(|i| s.chip_day(i) == k));
    }
    assert_eq!(s.day_open(), Some(9));
    says(&mut s, b"FRIDAY, DECEMBER 18");
    for _ in 0..12 {
        s.input(Input::Key(Key::Left));
    }
    assert_eq!(s.day_open(), Some(0));
    says(&mut s, b"WEDNESDAY, DECEMBER 9");
    // Its own tab closes it, another leaves for that page.
    tap(&mut s, weather_app::tab_rect(2));
    assert_eq!((s.day_open(), s.weather_page().0), (None, 2));
    tap(&mut s, row);
    tap(&mut s, weather_app::tab_rect(1));
    assert_eq!((s.day_open(), s.weather_page().0), (None, 1));
}

/// Finding 46: a day's page has the dots and Weather's menu under them, by
/// the stylus and the D-pad; Back closes the menu, then the day.
#[test]
fn a_day_s_page_has_weather_s_menu() {
    let mut s = weather(2);
    with_hours(&mut s);
    s.open_day(2);
    s.settle();
    let more = rp_app::menu::MORE;
    let up = |s: &mut Shell| {
        s.dirty(Rect::new(0, 0, W, H));
        texts(&drawn(s)).contains(&b"Version, credits".to_vec())
    };
    tap(&mut s, more);
    assert!(up(&mut s) && s.day_open() == Some(2));
    // (what lies under the menu isn't pressed through it)
    assert!(!s.targets().any(|t| matches!(t, Target::Chip(_))));
    s.go_back();
    assert!(!up(&mut s) && s.day_open() == Some(2), "the menu alone");
    tap(&mut s, more);
    let n = s.weather_actions().1;
    let row = s.rect_of(Target::MoreItem(n));
    tap(&mut s, row);
    assert_eq!(s.screen(), Screen::WeatherSettings);
    let mut s = weather(2);
    s.open_day(2);
    s.go_back();
    assert_eq!((s.screen(), s.day_open()), (Screen::Weather, None));
}

/// Minimized with a day open: back at that day.
#[test]
fn a_day_minimized_comes_back() {
    let mut s = weather(2);
    let row = s.rect_of(Target::DayRow(4));
    tap(&mut s, row);
    s.minimize_app();
    assert_eq!((s.screen(), s.day_open()), (Screen::Today, None));
    tap(&mut s, HERO);
    assert_eq!((s.screen(), s.day_open()), (Screen::Weather, Some(4)));
}

/// No hours (a place chosen away from any network): the forecast's own
/// words, and what the graph waits for; asked for once a forecast is in,
/// again in five minutes, and good for three hours.
#[test]
fn a_day_without_its_hours_says_so_and_they_are_asked_for_sparingly() {
    let mut s = weather(2);
    s.came_at = None;
    assert_eq!(s.day_hours_wanted(), None, "no forecast yet");
    s.came_at = Some(s.now);
    let p = s.wset.place();
    assert_eq!(s.day_hours_wanted(), Some((p.lat, p.lon)));
    let row = s.rect_of(Target::DayRow(1));
    tap(&mut s, row);
    s.settle();
    s.dirty(Rect::new(0, 0, W, H));
    let f = drawn(&mut s);
    assert!(texts(&f).contains(&b"The hours come with the internet".to_vec()));
    assert!(!texts(&f).contains(&b"Wind".to_vec()), "no empty wind card");
    assert_eq!(kit_clip(&f), None);
    // With a way to the internet it is never the internet that is blamed.
    let says = |s: &mut Shell, t: &[u8]| {
        s.dirty(Rect::new(0, 0, W, H));
        assert!(texts(&drawn(s)).contains(&t.to_vec()));
    };
    s.day_hours_online(true);
    says(&mut s, b"Getting the hours...");
    s.day_hours(None);
    says(&mut s, b"The hours didn't come. Asking again soon");
    assert_eq!(s.day_hours_wanted(), None, "not at once again");
    s.now += 5 * 60_000;
    assert!(s.day_hours_wanted().is_some());
    // (a day opened after a miss asks at once)
    s.day_hours(None);
    s.close_day();
    assert_eq!(s.day_hours_wanted(), None);
    s.open_day(1);
    assert!(s.day_hours_wanted().is_some());
    with_hours(&mut s);
    // The place's midnight passes and the forecast is a day on: its last
    // day has no hours yet, so they are asked for, not three hours later.
    let was = s.wx.days;
    for d in &mut s.wx.days {
        d.weekday = (d.weekday + 1) % 7;
    }
    s.now += 5 * 60_000;
    assert!(s.day_hours_wanted().is_some());
    s.wx.days = was;
    s.now -= 5 * 60_000;
    s.now += 3 * 3_600_000 - 1;
    assert_eq!(s.day_hours_wanted(), None);
    s.now += 1;
    assert!(s.day_hours_wanted().is_some());
}

/// Metric, a 24-hour clock and the day first, on every day.
#[test]
fn a_day_reads_in_every_country() {
    let mut s = weather(2);
    with_hours(&mut s);
    s.set_region(rp_weather::Region::METRIC);
    let row = s.rect_of(Target::DayRow(1));
    tap(&mut s, row);
    s.settle();
    for k in 0..10 {
        s.turn_day(k);
        s.dirty(Rect::new(0, 0, W, H));
        let f = drawn(&mut s);
        assert_eq!(kit_clip(&f), None, "day {k}");
        assert!(!f.overflowed());
        assert!(!texts(&f).iter().any(|t| t.ends_with(b" PM")));
        if k == 1 {
            assert!(texts(&f).contains(&b"THURSDAY, 10 DECEMBER".to_vec()));
            assert!(texts(&f).contains(&b"Rain from 12:00 to 17:00".to_vec()));
        }
    }
}

#[test]
fn every_page_fits_a_frame_even_with_the_menu_open_and_while_moving() {
    for page in 0..3 {
        let mut s = weather(page);
        let f = drawn(&mut s);
        assert!(
            !f.overflowed(),
            "page {page}: {} commands",
            f.cmds().count()
        );
        assert!(f.cmds().count() < MAX_CMDS);
        tap(&mut s, START);
        let f = drawn(&mut s);
        assert!(
            !f.overflowed(),
            "page {page} with the menu: {}",
            f.cmds().count()
        );
        tap(&mut s, START);
        drawn(&mut s);
        // Mid-entrance, every command is still drawn.
        s.set_tab((page + 1) % 3);
        s.tick(s.now + 100);
        assert!(!drawn(&mut s).overflowed());
        // Pulled past the end and scrolled: still every command.
        s.input(Input::PenDown { x: 240, y: 200 });
        s.input(Input::PenMove { x: 240, y: 560 });
        assert!(!drawn(&mut s).overflowed());
        s.input(Input::PenUp { x: 240, y: 560 });
    }
}

#[test]
fn the_entrance_runs_redraws_the_page_and_ends_in_place() {
    let mut s = shell(false);
    s.tick(1_000);
    drawn(&mut s);
    tap(&mut s, HERO);
    assert!(s.animating());
    assert_eq!(s.ease(0), 0, "it starts from the side");
    drawn(&mut s);
    assert_eq!(s.tick(1_100), Action::Redraw);
    let f = drawn(&mut s);
    assert!(f.dirty().contains(&weather_app::PAGE));
    let mid = s.ease(0);
    assert!(mid > 0 && mid < 1024, "{mid}");
    // Later items start later.
    assert!(s.ease(5) < mid);
    s.tick(1_000 + weather_app::ANIM_MS);
    assert!(!s.animating());
    assert_eq!(s.ease(9), 1024);
    // The count-up ends on the reading.
    assert!(texts(&drawn(&mut s)).contains(&b"72;".to_vec()));
    // The clock wrapping round mid-entrance doesn't stick it.
    s.now = u32::MAX - 50;
    s.set_tab(1);
    s.tick((u32::MAX - 50).wrapping_add(weather_app::ANIM_MS));
    assert!(!s.animating());
}

#[test]
fn tabs_turn_by_tap_d_pad_and_swipe_and_stop_at_the_ends() {
    let mut s = weather(0);
    s.input(Input::Key(Key::Right));
    assert_eq!(s.weather_page().0, 1);
    for _ in 0..3 {
        s.input(Input::Key(Key::Right));
    }
    assert_eq!(s.weather_page().0, weather_app::RADAR, "the last page");
    s.input(Input::Key(Key::Left));
    s.input(Input::Key(Key::Left));
    assert_eq!(s.weather_page().0, 1);
    // A swipe left on the page turns forward; a short one is a tap.
    s.input(Input::PenDown { x: 400, y: 300 });
    s.input(Input::PenUp { x: 320, y: 310 });
    assert_eq!(s.weather_page().0, 2);
    s.input(Input::PenDown { x: 300, y: 300 });
    s.input(Input::PenUp { x: 260, y: 300 });
    assert_eq!(s.weather_page().0, 2);
    s.input(Input::PenDown { x: 100, y: 300 });
    s.input(Input::PenUp { x: 200, y: 300 });
    assert_eq!(s.weather_page().0, 1);
    // A stroke starting on the tabs is not a swipe.
    s.input(Input::PenDown {
        x: 400,
        y: weather_app::TABS.y + 10,
    });
    s.input(Input::PenUp {
        x: 200,
        y: weather_app::TABS.y + 10,
    });
    assert_eq!(s.weather_page().0, 1);
}

#[test]
fn the_hourly_graph_fits_and_a_tap_on_it_picks_the_hour_for_the_card() {
    let mut s = weather(1);
    assert!(
        weather_app::max_scroll(1) > 300,
        "the 24-hour grid to scroll to"
    );
    assert_eq!(s.hour_pick, 0);
    let g = weather_app::HOURLY_GRAPH;
    // The seventh hour's column (12 hours, 35 px each from x 30).
    tap(&mut s, Rect::new(30 + 6 * 35, g.y + 60, 35, 10));
    assert_eq!(s.hour_pick, 6);
    let f = drawn(&mut s);
    assert!(!f.overflowed(), "{}", f.cmds().count());
    let rain = rp_weather::Line::new()
        .push(b"Humidity ")
        .num(i32::from(s.wx.hours[6].humidity))
        .push(b"%")
        .push(weather_app::SEP)
        .push(b"dew point ")
        .push(s.region.temp(s.wx.hours[6].dew).as_bytes());
    assert!(texts(&f).contains(&rain.as_bytes().to_vec()));
    // Off the graph, a tap changes nothing.
    tap(&mut s, Rect::new(240, 450, 2, 2));
    assert_eq!(s.hour_pick, 6);
}

/// R698: a press on Hourly's graph moves the hour at once (not when the pen
/// lifts), a stroke along it follows the pen and never turns the page, and
/// a stroke up or down still scrolls.
#[test]
fn hourlys_graph_answers_the_press_itself_and_follows_the_pen() {
    let mut s = weather(1);
    let _ = drawn(&mut s);
    let g = weather_app::HOURLY_GRAPH;
    let y = g.y + 60;
    let col = |h: u16| 30 + h * 35 + 17;
    s.input(Input::PenDown { x: col(6), y });
    assert_eq!(s.hour_pick, 6, "picked as the pen touches");
    assert!(s.damaged > 0, "the next frame shows it");
    let _ = drawn(&mut s);
    // a held pen, then along: a scrub (a flick turns the page)
    s.now = s.now.wrapping_add(200);
    for h in [7, 8, 9, 10, 3, 0] {
        s.input(Input::PenMove { x: col(h), y });
        assert_eq!(s.hour_pick, h as u8, "follows the pen");
    }
    // Past the graph's end it stays on the last hour.
    s.input(Input::PenMove { x: 479, y });
    assert_eq!(usize::from(s.hour_pick), weather_app::GRAPH_HOURS_SHOWN - 1);
    s.input(Input::PenUp { x: 479, y });
    assert_eq!(
        s.weather_page().0,
        1,
        "a stroke along the graph turns no page"
    );
    assert_eq!(usize::from(s.hour_pick), weather_app::GRAPH_HOURS_SHOWN - 1);
    // A flick across the graph still turns the page, its hour put back.
    s.input(Input::PenDown { x: col(8), y });
    s.input(Input::PenMove { x: col(8) - 60, y });
    s.input(Input::PenUp { x: col(8) - 200, y });
    assert_eq!(s.weather_page().0, 2, "a flick turns the page");
    assert_eq!(usize::from(s.hour_pick), weather_app::GRAPH_HOURS_SHOWN - 1);
    let mut s = weather(1);
    let _ = drawn(&mut s);
    // Up or down from the graph still scrolls the page.
    s.input(Input::PenDown {
        x: col(2),
        y: y + 100,
    });
    s.input(Input::PenMove {
        x: col(2),
        y: y + 40,
    });
    s.input(Input::PenMove { x: col(2), y });
    s.input(Input::PenUp { x: col(2), y });
    assert_eq!(s.weather_page().0, 1);
}

#[test]
fn a_drag_on_a_page_redraws_only_the_page_and_springs_back() {
    // 10 Day fits its page: a drag gives way and springs back.
    let mut s = weather(2);
    s.tick(1_000);
    drawn(&mut s);
    s.input(Input::PenDown { x: 240, y: 400 });
    // Inside the slop it may still be a tap: nothing moves.
    s.input(Input::PenMove { x: 241, y: 395 });
    assert_eq!(s.weather_page().1, 0);
    assert!(!s.needs_frame());
    // Past it (R841's measured 28 px), the page gives way (it fits: a
    // rubber band).
    for (k, y) in [360u16, 340, 300].into_iter().enumerate() {
        s.tick(1_000 + 7 * (k as u32 + 1));
        s.input(Input::PenMove { x: 241, y });
        assert!(s.weather_page().1 > 0, "sample {k}");
        let f = drawn(&mut s);
        assert_eq!(f.dirty(), &[weather_app::PAGE][..], "sample {k}");
    }
    s.tick(1_200);
    s.input(Input::PenUp { x: 241, y: 300 });
    for k in 1..60 {
        s.tick(1_200 + 50 * k);
    }
    assert_eq!(s.weather_page().1, 0, "back in place");
    assert!(!s.animating());
}

#[test]
fn pulled_past_either_end_it_gives_way_then_springs_back() {
    let mut s = weather(1);
    // Down at the top: a third as far, then back to 0.
    s.tick(1_000);
    s.input(Input::PenDown { x: 240, y: 150 });
    s.tick(1_010);
    s.input(Input::PenMove { x: 240, y: 300 });
    assert_eq!(s.weather_page().1, -50);
    s.tick(1_400);
    s.input(Input::PenUp { x: 240, y: 300 });
    assert!(s.animating());
    let mut last = s.weather_page().1;
    for k in 1..=60 {
        s.tick(1_400 + 10 * k);
        let now = s.weather_page().1;
        assert!(
            now >= last && now <= 0,
            "no wobble past the end: {last} -> {now}"
        );
        last = now;
    }
    assert_eq!(s.weather_page().1, 0);
    assert!(!s.animating());
    // A page that fits gives way too (the user missed the rebound).
    s.set_tab(2);
    s.tick(5_000);
    s.input(Input::PenDown { x: 240, y: 400 });
    s.tick(5_010);
    s.input(Input::PenMove { x: 240, y: 250 });
    assert_eq!(s.weather_page().1, 50);
    s.tick(5_300);
    s.input(Input::PenUp { x: 240, y: 250 });
    for k in 1..=60 {
        s.tick(5_300 + 10 * k);
    }
    assert_eq!(s.weather_page().1, 0);
    // The band never shows more than 120 px however far it's pulled.
    s.tick(9_000);
    s.input(Input::PenDown { x: 240, y: 100 });
    s.tick(9_010);
    s.input(Input::PenMove { x: 240, y: 600 });
    assert!(s.weather_page().1 >= -120);
    s.input(Input::PenUp { x: 240, y: 600 });
}

#[test]
fn a_press_that_moves_is_no_tap_and_loses_its_press_state() {
    let mut s = weather(1);
    // Down on a tab, slid off it: unpressed, the lift does nothing.
    let tab = weather_app::tab_rect(2);
    s.input(Input::PenDown {
        x: tab.x + 20,
        y: tab.y + 10,
    });
    assert_eq!(s.pressed, Some(Target::Tab(2)));
    s.input(Input::PenMove {
        x: tab.x + 20,
        y: tab.y - 30,
    });
    assert_eq!(s.pressed, None);
    s.input(Input::PenUp {
        x: tab.x + 20,
        y: tab.y + 10,
    });
    assert_eq!(s.weather_page().0, 1);
}

#[test]
fn a_swipe_moves_the_underline_as_it_goes_and_turns_the_page_on_lift() {
    let mut s = weather(1);
    s.tick(1_000);
    drawn(&mut s);
    s.input(Input::PenDown { x: 400, y: 300 });
    s.input(Input::PenMove { x: 350, y: 302 });
    assert_eq!(s.swipe_dx(), -50);
    let f = drawn(&mut s);
    // (covered: a touching piece may join it, K9's merge)
    assert!(
        f.dirty()
            .iter()
            .any(|d| d.intersect(&weather_app::TABS) == weather_app::TABS),
        "{:?}",
        f.dirty()
    );
    // Short of the turn, back: nothing turns, nothing scrolled.
    s.input(Input::PenMove { x: 380, y: 300 });
    s.input(Input::PenUp { x: 380, y: 300 });
    assert_eq!(s.weather_page(), (1, 0));
    s.input(Input::PenDown { x: 400, y: 300 });
    s.input(Input::PenMove { x: 330, y: 305 });
    s.input(Input::PenUp { x: 300, y: 305 });
    assert_eq!(s.weather_page(), (2, 0));
}

#[test]
fn back_goes_up_a_screen_by_header_softkey_or_home() {
    // The Weather app: the header's control goes back, and the left
    // softkey (R867: Back left in every full-screen app); the right one
    // refreshes.
    let mut s = weather(1);
    tap(&mut s, weather_settings::BACK);
    assert_eq!(s.screen(), Screen::Today);
    let mut s = weather(1);
    tap(&mut s, SOFT_LEFT);
    assert_eq!(s.screen(), Screen::Today);
    let mut s = weather(1);
    tap(&mut s, SOFT_RIGHT);
    assert_eq!(s.screen(), Screen::Weather);
    assert!(s.wants(Ask::Forecast));
    // Menu, then Add a place, then back up one at a time.
    let mut s = weather(0);
    soft_right(&mut s);
    assert_eq!(s.screen(), Screen::WeatherSettings);
    tap_item(&mut s, Item::AddPlace);
    assert_eq!(s.screen(), Screen::AddPlace);
    tap(&mut s, weather_settings::BACK);
    assert_eq!(s.screen(), Screen::WeatherSettings);
    tap_item(&mut s, Item::Forecast);
    assert_eq!(s.screen(), Screen::WeatherFrom);
    tap(&mut s, SOFT_LEFT);
    assert_eq!(s.screen(), Screen::WeatherSettings);
    tap(&mut s, SOFT_LEFT);
    assert_eq!(s.screen(), Screen::Weather);
    // Home from anywhere.
    soft_right(&mut s);
    s.input(Input::Key(Key::Home));
    assert_eq!(s.screen(), Screen::Today);
}

/// Taps target `t`.
/// A tap on `t`, for other modules' tests.
pub(crate) fn tap_target(s: &mut Shell, t: Target) -> Action {
    tap_t(s, t)
}

fn tap_t(s: &mut Shell, t: Target) -> Action {
    let r = s.rect_of(t);
    tap(s, r)
}

/// Taps the first row that is `it`.
fn tap_item(s: &mut Shell, it: Item) -> Action {
    let t = row_of(s, it);
    tap_t(s, t)
}

/// The target of the first row that is `it` on the screen up.
fn row_of(s: &Shell, it: Item) -> Target {
    let (items, n) = s.items();
    let k = items[..usize::from(n)]
        .iter()
        .position(|i| *i == it)
        .unwrap_or_else(|| panic!("{it:?} not on {:?}", s.screen()));
    Target::Row(k as u8)
}

#[test]
fn settings_rows_change_what_every_screen_shows_and_are_kept() {
    let mut s = weather(0);
    soft_right(&mut s);
    drawn(&mut s);
    // Units: the next region and its units, every number redrawn, kept.
    tap_item(&mut s, Item::Units);
    assert_eq!(s.wset.region_info().name, "Canada");
    assert_eq!(s.region.temp, rp_weather::Temp::C);
    assert!(drawn(&mut s).dirty().contains(&Rect::new(0, 0, W, H)));
    assert!(s.wants(Ask::Save));
    // Appearance: Auto, Light, Dark.
    tap_item(&mut s, Item::Appearance);
    assert_eq!(s.wset.appearance, rp_weather::settings::Appearance::Light);
    // The provider: picked on T3, the forecast asked for again.
    tap_item(&mut s, Item::Forecast);
    tap_item(&mut s, Item::Provider(2));
    assert_eq!(s.wset.provider, rp_weather::settings::Provider::MetNo);
    assert!(s.wants(Ask::Forecast));
    // The save carries all of it, never the key.
    let mut q = None;
    while let Some(next) = s.next_ask() {
        let a = next.ask;
        if a == Ask::Save {
            q = Some(next);
            break;
        }
        s.net_answer(false, b"");
    }
    let q = q.expect("a save");
    assert_eq!(q.line(), b"RPNET SAVE 827\n");
    let back = rp_weather::store::decode(
        &q.body.expect("the record"),
        rp_weather::settings::Secret::NONE,
    );
    assert_eq!(back.provider, rp_weather::settings::Provider::MetNo);
    assert_eq!(back.region, 1);
}

/// Taps the keys for `text` (Shift before a capital; the symbols layer
/// for what only it has).
fn type_keys(s: &mut Shell, text: &[u8]) {
    let find = |s: &Shell, cap: keyboard::Cap| {
        (0..keyboard::CAPS)
            .find(|&i| s.kb.cap(i).is_some_and(|(c, _)| c == cap))
            .expect("the key")
    };
    for &c in text {
        let low = c.to_ascii_lowercase();
        if s.kb.cap_of(low).is_none() && s.kb.cap_of(c).is_none() {
            let sym = find(s, keyboard::Cap::Symbols);
            tap_t(s, Target::Cap(sym));
            let i = s.kb.cap_of(c).expect("a key for every character");
            tap_t(s, Target::Cap(i));
            let sym = find(s, keyboard::Cap::Symbols);
            tap_t(s, Target::Cap(sym));
            continue;
        }
        if c.is_ascii_uppercase() {
            let shift = find(s, keyboard::Cap::Shift);
            tap_t(s, Target::Cap(shift));
        }
        let i = s.kb.cap_of(c).expect("a key for every character");
        tap_t(s, Target::Cap(i));
    }
}

#[test]
fn the_tempest_key_is_typed_masked_kept_and_never_drawn_in_full() {
    let key = b"0a1B2c3d-4e5f-6789-abcd-ef0123456789";
    let mut s = weather(0);
    soft_right(&mut s);
    tap_item(&mut s, Item::Station);
    tap_item(&mut s, Item::StationKind(0));
    assert_eq!(s.screen(), Screen::KeyEntry);
    type_keys(&mut s, key);
    assert_eq!(&s.typed[..s.typed_n], key);
    // Masked as typed: only the last four characters drawn.
    let shown = texts(&drawn(&mut s));
    assert!(
        shown
            .iter()
            .all(|t| !t.windows(8).any(|w| key.windows(8).any(|k| k == w)))
    );
    assert!(shown.iter().any(|t| t.ends_with(b"6789")));
    // Done keeps it, connects the station and zeroes the typed copy.
    soft_right(&mut s);
    assert_eq!(s.screen(), Screen::WeatherFrom);
    assert_eq!(s.wset.tempest_key.expose(), key);
    assert_eq!(s.wset.station, rp_weather::settings::Station::Tempest);
    assert!(s.typed.iter().all(|&b| b == 0) && s.typed_n == 0);
    // Typed again and cancelled: the kept key stays, the typed one goes.
    tap_item(&mut s, Item::StationKind(0));
    type_keys(&mut s, b"abc");
    tap(&mut s, SOFT_LEFT);
    assert_eq!(s.wset.tempest_key.expose(), key);
    assert!(s.typed.iter().all(|&b| b == 0));
    // Home half way through forgets it too.
    tap_item(&mut s, Item::StationKind(0));
    type_keys(&mut s, b"xyz");
    s.input(Input::Key(Key::Home));
    assert!(s.typed.iter().all(|&b| b == 0) && s.typed_n == 0);
}

#[test]
fn every_new_screen_fits_a_frame_and_the_d_pad_reaches_its_targets() {
    for screen in [
        Screen::WeatherSettings,
        Screen::WeatherPlaces,
        Screen::AddPlace,
        Screen::WeatherFrom,
        Screen::KeyEntry,
    ] {
        let mut s = weather(0);
        soft_right(&mut s);
        s.open(screen);
        assert_eq!(s.screen(), screen);
        let f = drawn(&mut s);
        assert!(!f.overflowed(), "{screen:?}: {}", f.cmds().count());
        // Every row on the screen, above the keyboard and the softkeys.
        for k in 0..s.rows() {
            let r = s.rect_of(Target::Row(k));
            let floor = if s.has_keyboard() {
                keyboard::PANEL.y
            } else {
                H - 40
            };
            assert!(r.h > 0 && r.y + r.h <= floor, "{screen:?} row {k}: {r:?}");
        }
        // The D-pad walks from Start to every row or key and back.
        s.input(Input::Key(Key::Enter));
        let mut seen = std::vec::Vec::new();
        for k in [Key::Down; 12].into_iter().chain([Key::Right; 10]) {
            s.input(Input::Key(k));
            seen.extend(s.focus());
        }
        assert!(
            seen.iter()
                .any(|t| matches!(t, Target::Row(_) | Target::Cap(_))),
            "{screen:?}: {seen:?}"
        );
    }
}

/// The recorded answers (shell/weather/tests/data).
const SEATTLE_JSON: &[u8] = include_bytes!("../../weather/tests/data/open-meteo-seattle.json");
const HARBORVIEW_JSON: &[u8] =
    include_bytes!("../../weather/tests/data/open-meteo-find-harborview.json");

#[test]
fn the_dock_flow_loads_fetches_searches_adds_and_refreshes() {
    let mut s = weather(0);
    // At start: the stored settings; none (no dock answer) gives the
    // default place's forecast, from Open-Meteo, by position only.
    let q = s.next_ask().expect("load");
    assert_eq!(q.line(), b"RPNET LOAD\n");
    assert!(s.next_ask().is_none(), "one question at a time");
    s.net_answer(false, b"");
    let q = s.next_ask().expect("the forecast");
    assert_eq!(q.line(), b"RPNET OPENMETEO 47.606 -122.332\n");
    s.net_answer(true, SEATTLE_JSON);
    assert_eq!((s.wx.now.temp, s.wx.source), (61, "Open-Meteo"));
    assert_eq!(s.read_at().as_bytes(), b"12:00 AM");
    s.tick(s.now + 5 * 60_000);
    assert_eq!(s.read_at().as_bytes(), b"11:55 PM");
    // Add a place: typed, searched once typing pauses, a match tapped.
    soft_right(&mut s);
    tap_item(&mut s, Item::AddPlace);
    type_keys(&mut s, b"Harbor");
    assert!(!s.wants(Ask::Find), "not while typing");
    let now = s.now;
    s.tick(now + weather_settings::SEARCH_PAUSE_MS + 1);
    while let Some(q) = s.next_ask() {
        if q.ask == Ask::Find {
            assert_eq!(q.line(), b"RPNET FIND Harbor\n");
            s.net_answer(true, HARBORVIEW_JSON);
            break;
        }
        s.net_answer(true, b"");
    }
    assert!(s.n_found >= 3);
    assert!(texts(&drawn(&mut s)).contains(&b"Oregon, US".to_vec()));
    tap_item(&mut s, Item::Match(0));
    assert_eq!(s.screen(), Screen::WeatherSettings);
    assert_eq!(
        (s.wset.n_places, s.wset.place().name.as_str()),
        (2, "Harborview")
    );
    assert_eq!(s.wx.place.as_str(), "Harborview");
    let mut fetched = false;
    while let Some(q) = s.next_ask() {
        if q.ask == Ask::Forecast {
            assert_eq!(q.line(), b"RPNET OPENMETEO 44.123 -123.123\n");
            fetched = true;
        }
        s.net_answer(false, b"");
    }
    assert!(fetched);
    // A hostile search answer finds nothing and says so.
    s.open(Screen::AddPlace);
    type_keys(&mut s, b"zz");
    s.tick(s.now + 1000);
    while let Some(q) = s.next_ask() {
        let a = q.ask;
        s.net_answer(
            true,
            if a == Ask::Find {
                b"\xff{\"results\":[{"
            } else {
                b""
            },
        );
    }
    assert_eq!((s.n_found, s.find_status), (0, "Nothing found"));
}

/// The recorded answer's slot: `current.time` 1793465100, interval 900 s.
const SLOT: i64 = 1_793_465_100;

/// Every question asked until none is left, each answered `ok` with
/// `body` for the forecast and nothing for the rest.
fn asks_until_quiet(s: &mut Shell, ok: bool, body: &[u8]) -> std::vec::Vec<Ask> {
    let mut asked = std::vec::Vec::new();
    while let Some(q) = s.next_ask() {
        asked.push(q.ask);
        s.net_answer(ok, if q.ask == Ask::Forecast { body } else { b"" });
    }
    asked
}

/// A shell whose clock is the PC's, `utc` Unix seconds now.
fn clocked(utc: i64) -> Shell {
    let mut s = weather(0);
    s.set_clock_utc(utc - i64::from(s.now / 1000));
    s
}

/// The kept file a forecast answer leaves: its header, then the body.
fn kept_after_answer(s: &mut Shell) -> std::vec::Vec<u8> {
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Load));
    s.net_answer(false, b"");
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Forecast));
    s.net_answer(true, SEATTLE_JSON);
    let h = s.take_forecast_to_keep().expect("a header to keep");
    assert!(s.take_forecast_to_keep().is_none(), "handed over once");
    let mut f = h.to_vec();
    f.extend_from_slice(SEATTLE_JSON);
    f
}

#[test]
fn a_kept_forecast_shows_at_start_and_is_not_asked_while_fresh() {
    // Answered two minutes into its slot: kept, good until the slot ends.
    let mut s = clocked(SLOT + 120);
    let file = kept_after_answer(&mut s);
    let h = rp_weather::fcard::read(&file).unwrap();
    assert_eq!((h.at, h.good_until), (SLOT + 120, SLOT + 900));
    assert_eq!(h.provider, rp_weather::settings::Provider::OpenMeteo);
    // The next start, ten minutes later, with no dock yet: the kept
    // forecast is shown, the time it came with it, before any answer.
    let mut t = clocked(SLOT + 720);
    assert_ne!(t.wx.source, "Open-Meteo", "a stand-in before");
    let got = t.forecast_from_card(&file).expect("used");
    assert_eq!(got, h);
    assert_eq!((t.wx.now.temp, t.wx.source), (61, "Open-Meteo"));
    assert_eq!(t.wx, s.wx, "the same forecast as the network's");
    let read_at = t.read_at();
    assert_ne!(read_at.as_bytes(), b"sample");
    assert_ne!(read_at.as_bytes(), b"updating");
    // Inside the refresh (3 hours): the relay's LOAD asks only the alerts,
    // never the forecast, and the log says why.
    let asked = asks_until_quiet(&mut t, false, b"");
    assert!(!asked.contains(&Ask::Forecast), "{asked:?}");
    assert!(asked.contains(&Ask::Alerts), "{asked:?}");
    let mut log = std::vec::Vec::new();
    t.take_log(|l| log.extend_from_slice(l));
    assert!(
        log.windows(48)
            .any(|w| w == b"forecast: the kept one is fresh, not asked (10 m"),
        "{}",
        String::from_utf8_lossy(&log)
    );
    // The refresh comes when its window ends, counted from when it came,
    // not from this start.
    let now = t.now;
    t.tick(now + (180 - 10) * 60_000 - 1000);
    assert!(!t.wants(Ask::Forecast), "a second early");
    t.tick(now + (180 - 10) * 60_000 + 1000);
    assert!(t.wants(Ask::Forecast), "on time");
}

#[test]
fn a_kept_forecast_past_its_window_or_elsewhere_is_asked_for() {
    let mut s = clocked(SLOT + 120);
    let file = kept_after_answer(&mut s);
    // Four hours later: shown (better than a stand-in), and asked.
    let mut t = clocked(SLOT + 120 + 4 * 3600);
    assert!(t.forecast_from_card(&file).is_ok());
    assert_eq!(t.wx.source, "Open-Meteo");
    assert!(asks_until_quiet(&mut t, false, b"").contains(&Ask::Forecast));
    // No PC clock: shown, its age unknown, so asked.
    let mut t = weather(0);
    assert!(t.forecast_from_card(&file).is_ok());
    assert!(asks_until_quiet(&mut t, false, b"").contains(&Ask::Forecast));
    // A clock behind the file (a card from another device): asked.
    let mut t = clocked(SLOT);
    assert!(t.forecast_from_card(&file).is_ok());
    assert!(asks_until_quiet(&mut t, false, b"").contains(&Ask::Forecast));
    // Another place's: not used at all, the stand-in stays.
    let mut t = clocked(SLOT + 720);
    t.wset.places[0].lat += 1;
    let before = t.wx;
    assert_eq!(
        t.forecast_from_card(&file),
        Err("another place's or provider's")
    );
    assert_eq!(t.wx, before);
    // Damaged anywhere: not used, nothing shown from it.
    let mut t = clocked(SLOT + 720);
    for i in [0, 5, 20, 40, file.len() / 2, file.len() - 1] {
        let mut d = file.clone();
        d[i] ^= 1;
        assert!(t.forecast_from_card(&d).is_err(), "byte {i}");
    }
    assert_eq!(t.wx, before);
}

#[test]
fn the_timer_waits_for_the_providers_good_until() {
    // "Every 15 min" with an answer whose slot holds 15 min from now:
    // the timer waits for whichever is later.
    let mut s = clocked(SLOT);
    s.wset.refresh = 0;
    assert_eq!(s.wset.refresh_minutes(), 15);
    let _ = kept_after_answer(&mut s);
    let now = s.now;
    s.tick(now + 15 * 60_000 - 1000);
    assert!(!s.wants(Ask::Forecast));
    s.tick(now + 15 * 60_000 + 1000);
    assert!(s.wants(Ask::Forecast));
    // Answered late in its slot (14 min in), good until is a minute away:
    // the 15 minutes rule.
    let mut s = clocked(SLOT + 14 * 60);
    s.wset.refresh = 0;
    let _ = kept_after_answer(&mut s);
    let now = s.now;
    s.tick(now + 60_000 + 1000);
    assert!(!s.wants(Ask::Forecast), "not at good-until alone");
    s.tick(now + 15 * 60_000 + 1000);
    assert!(s.wants(Ask::Forecast));
    // No clock: no header to keep, and the owner's timer as before.
    let mut s = weather(0);
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Load));
    s.net_answer(false, b"");
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Forecast));
    s.net_answer(true, SEATTLE_JSON);
    assert!(s.take_forecast_to_keep().is_none());
}

#[test]
fn a_translated_forecast_is_asked_changed_since_and_same_keeps_it() {
    // P7 point 3: MET Norway's answer as the dock translates it, with its
    // Last-Modified; the next ask sends it back, and SAME keeps the
    // forecast shown, good until the provider's new Expires.
    let body = br#"{"source":"MET Norway","current":{"time":1793465100,"interval":1560,"modified":1793464000,"temperature_2m":6.1}}"#;
    let mut s = clocked(SLOT);
    s.wset.provider = rp_weather::settings::Provider::MetNo;
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Load));
    s.net_answer(false, b"");
    let q = s.next_ask().unwrap();
    assert_eq!(q.ask, Ask::Forecast);
    assert!(q.line().starts_with(b"RPNET METNO "));
    assert!(!q.line().ends_with(b" 1793464000\n"), "nothing kept yet");
    s.net_answer(true, body);
    assert_eq!(s.wx.source, "MET Norway");
    let _ = asks_until_quiet(&mut s, false, b"");
    s.want(Ask::Forecast);
    let q = s.next_ask().unwrap();
    assert!(
        q.line().ends_with(b" 1793464000\n"),
        "{}",
        String::from_utf8_lossy(q.line())
    );
    let before = s.wx;
    s.net_answer(true, b"SAME 1793468000");
    assert_eq!(s.wx, before);
    assert_eq!(s.good_until, Some(s.now.wrapping_add(2_900_000)));
    assert_eq!(s.came_at, Some(s.now));
    let mut log = std::vec::Vec::new();
    s.take_log(|l| log.extend_from_slice(l));
    assert!(log.windows(9).any(|w| w == b"net: SAME"));
    // Open-Meteo's own answers carry no validator: nothing is sent back.
    let mut s = clocked(SLOT);
    let _ = kept_after_answer(&mut s);
    let _ = asks_until_quiet(&mut s, false, b"");
    s.want(Ask::Forecast);
    let q = s.next_ask().unwrap();
    assert_eq!(q.line(), b"RPNET OPENMETEO 47.606 -122.332\n");
}

/// A forecast chosen that doesn't answer is never passed over in silence:
/// Open-Meteo's comes in its place and is said to be, for that place only.
#[test]
fn a_forecast_that_does_not_answer_gives_way_to_open_meteo_and_says_so() {
    use rp_weather::settings::Provider;
    let asked = |s: &mut Shell| loop {
        let q = s.next_ask()?;
        if q.ask == Ask::Forecast {
            return Some(q.line().to_vec());
        }
        s.net_answer(false, b"");
    };
    for (p, word, said) in [
        (
            Provider::MetNo,
            &b"RPNET METNO "[..],
            "Open-Meteo: MET Norway didn't answer",
        ),
        (
            Provider::Nws,
            b"RPNET NWS ",
            "Open-Meteo: the NWS didn't answer",
        ),
    ] {
        let mut s = clocked(SLOT);
        s.wset.provider = p;
        assert!(asked(&mut s).unwrap().starts_with(word));
        s.net_answer(false, b"");
        assert_ne!(s.notice.map(|n| n.0), Some(said), "not before it comes");
        assert!(asked(&mut s).unwrap().starts_with(b"RPNET OPENMETEO "));
        s.net_answer(true, SEATTLE_JSON);
        assert_eq!(s.notice.map(|n| n.0), Some(said));
        // (a notice holds 40 letters: the first words picked were cut)
        s.settle();
        s.dirty(Rect::new(0, 0, W, H));
        let f = drawn(&mut s);
        assert!(texts(&f).contains(&said.as_bytes().to_vec()), "{said}: cut");
        assert!(s.stood_in() && s.came_at.is_some());
        assert_eq!(s.wset.provider, p, "his choice is kept");
        // The settings' row says whose it is.
        s.open(Screen::WeatherSettings);
        s.settle();
        s.dirty(Rect::new(0, 0, W, H));
        let f = drawn(&mut s);
        assert!(texts(&f).contains(&b"Open-Meteo for now".to_vec()));
        // Later ones go to Open-Meteo and say nothing again; Refresh tries
        // the one chosen.
        s.notice = None;
        s.want(Ask::Forecast);
        assert!(asked(&mut s).unwrap().starts_with(b"RPNET OPENMETEO "));
        s.net_answer(true, SEATTLE_JSON);
        assert_eq!(s.notice, None);
        s.refresh();
        assert!(asked(&mut s).unwrap().starts_with(word));
        // Neither answers: nothing is said to be Open-Meteo's, no asking
        // round and round.
        s.net_answer(false, b"");
        assert!(asked(&mut s).unwrap().starts_with(b"RPNET OPENMETEO "));
        s.net_answer(false, b"");
        assert!(!s.stood_in());
        assert_eq!(asked(&mut s), None);
    }
}

#[test]
fn a_slot_claimed_far_ahead_is_believed_three_hours_at_most() {
    // A body whose slot ends a day ahead (a wrong clock or a hostile
    // relay): good until is held to three hours.
    let body = br#"{"current":{"time":1793465100,"interval":86400,"temperature_2m":6.1}}"#;
    let mut s = clocked(SLOT);
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Load));
    s.net_answer(false, b"");
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Forecast));
    s.net_answer(true, body);
    let h = rp_weather::fcard::read(&s.take_forecast_to_keep().unwrap()).unwrap();
    assert_eq!(h.good_until, SLOT + 3 * 3600);
}

#[test]
fn an_old_forecast_says_when_it_came_on_the_hero() {
    // Look sheet item 9 (the pick, 2026-12-01): no line while the
    // forecast is fresh; past the refresh setting (3 hours), "UPDATED"
    // and the time it came, on Today and on the Now page's card.
    let mut s = shell(true);
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Load));
    s.net_answer(false, b"");
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Forecast));
    s.net_answer(true, SEATTLE_JSON);
    let updated = |s: &mut Shell| {
        texts(&drawn(s))
            .into_iter()
            .find(|t| t.starts_with(b"UPDATED "))
    };
    assert_eq!(updated(&mut s), None, "fresh: no line");
    // The clock moves with the ticks: it came at t0.
    let t0 = s.time;
    let came = s.region.time(t0.hour, t0.minute, true);
    let later = |m: u32| {
        let m = (u32::from(t0.hour) * 60 + u32::from(t0.minute) + m) % (24 * 60);
        Time {
            hour: (m / 60) as u8,
            minute: (m % 60) as u8,
            ..t0
        }
    };
    let now = s.now;
    s.tick(now + 3 * 3600 * 1000 - 60_000);
    s.set_time(later(179));
    assert_eq!(updated(&mut s), None, "a minute short of 3 hours");
    s.tick(now + 3 * 3600 * 1000 + 1000);
    s.set_time(later(180));
    let line = updated(&mut s).expect("old: the line");
    assert_eq!(
        &line[8..],
        came.as_bytes(),
        "{}",
        String::from_utf8_lossy(&line)
    );
    // A stand-in (nothing fetched) has no age to say.
    let mut t = shell(true);
    t.tick(t.now + 4 * 3600 * 1000);
    t.set_time(Time {
        minute: 3,
        ..t.time
    });
    assert_eq!(updated(&mut t), None);
}

#[test]
fn autos_sheet_picks_the_sun_or_set_times_and_the_segments_set_the_look() {
    use rp_weather::settings::Appearance;
    // Look sheet item 8, B (the pick, 2026-12-01).
    let mut s = weather(0);
    soft_right(&mut s);
    assert_eq!(s.screen(), Screen::WeatherSettings);
    assert_eq!(s.wset.appearance, Appearance::Auto);
    let words = |s: &mut Shell| texts(&drawn(s)).concat();
    let has = |all: &[u8], w: &[u8]| all.windows(w.len()).any(|x| x == w);
    assert!(!has(&words(&mut s), b"At set times"), "closed at first");
    // Auto, on already: its sheet opens.
    tap_t(&mut s, Target::Look(0));
    assert!(has(&words(&mut s), b"By the sun") && has(&words(&mut s), b"At set times"));
    // At set times: chosen, the sheet closes, the setting is saved.
    tap_t(&mut s, Target::LookSheet(1));
    assert!(s.wset.set_times);
    assert!(s.wants(Ask::Save));
    assert!(
        !has(&words(&mut s), b"At set times"),
        "closed after a choice"
    );
    // The one day/night clock follows the set times (7:00 AM to 7:00 PM).
    let at = |s: &mut Shell, h: u8, m: u8| {
        s.set_time(Time {
            hour: h,
            minute: m,
            ..s.time
        });
        s.night()
    };
    assert!(at(&mut s, 6, 59));
    assert!(!at(&mut s, 7, 0));
    assert!(!at(&mut s, 18, 59));
    assert!(at(&mut s, 19, 0));
    // By the sun again: the place's sunrise and sunset rule.
    tap_t(&mut s, Target::Look(0));
    tap_t(&mut s, Target::LookSheet(0));
    assert!(!s.wset.set_times);
    let (rise, set) = s.wx.sun;
    assert!(!at(&mut s, (rise / 60) as u8, (rise % 60) as u8));
    assert!(at(&mut s, (set / 60) as u8, (set % 60) as u8));
    // A tap outside the open sheet only closes it: the row under it is
    // not tapped (the living sky stays as it was).
    tap_t(&mut s, Target::Look(0));
    let sky = s.wset.living_sky;
    let under = s.rect_of(Target::LookSheet(1));
    tap(&mut s, Rect::new(20, under.y + 4, 40, 10));
    assert_eq!(s.wset.living_sky, sky);
    assert!(!has(&words(&mut s), b"At set times"));
    // Light and Dark set at once (no cycling through), and Auto from them
    // sets Auto without opening the sheet.
    tap_t(&mut s, Target::Look(2));
    assert_eq!(s.wset.appearance, Appearance::Dark);
    tap_t(&mut s, Target::Look(1));
    assert_eq!(s.wset.appearance, Appearance::Light);
    tap_t(&mut s, Target::Look(0));
    assert_eq!(s.wset.appearance, Appearance::Auto);
    assert!(!has(&words(&mut s), b"At set times"));
    // Leaving the screen closes the sheet.
    tap_t(&mut s, Target::Look(0));
    tap_t(&mut s, Target::Back);
    soft_right(&mut s);
    assert!(!has(&words(&mut s), b"At set times"));
}

#[test]
fn autos_set_times_change_in_the_picker_and_a_draft_is_kept_only_by_done() {
    // R447, the pick of look sheet item 11, A.
    let mut s = weather(0);
    soft_right(&mut s);
    let words = |s: &mut Shell| texts(&drawn(s)).concat();
    let has = |all: &[u8], w: &[u8]| all.windows(w.len()).any(|x| x == w);
    let night = |s: &mut Shell, h: u8, m: u8| {
        s.set_time(Time {
            hour: h,
            minute: m,
            ..s.time
        });
        s.night()
    };
    // The sheet shows both set times as keys; Dark's opens the picker on
    // its time, nothing chosen yet.
    tap_t(&mut s, Target::Look(0));
    let w = words(&mut s);
    assert!(has(&w, b"7:00 AM") && has(&w, b"7:00 PM"));
    tap_t(&mut s, Target::LookSheet(3));
    assert!(!s.wset.set_times);
    assert!(has(&words(&mut s), b"Dark from"));
    // 10 (key 9), :15, AM then PM: the draft follows, nothing saved.
    let saves = s.wants(Ask::Save);
    for k in [9, 13, 16] {
        tap_t(&mut s, Target::TimePick(k));
    }
    assert!(has(&words(&mut s), b"10:15 AM"));
    tap_t(&mut s, Target::TimePick(17));
    assert!(has(&words(&mut s), b"10:15 PM"));
    assert_eq!(s.wset.dark_from, 19 * 60);
    assert_eq!(s.wants(Ask::Save), saves);
    // Done: kept, Auto at set times, saved, the picker closed.
    tap_t(&mut s, Target::TimePick(weather_settings::PICK_DONE));
    assert_eq!(s.wset.dark_from, 22 * 60 + 15);
    assert!(s.wset.set_times && s.wants(Ask::Save));
    assert!(!has(&words(&mut s), b"Dark from"));
    // The one day/night clock follows it.
    assert!(!night(&mut s, 22, 14));
    assert!(night(&mut s, 22, 15));
    assert!(!night(&mut s, 7, 0));
    // And the record keeps it.
    let back = rp_weather::store::decode(
        &rp_weather::store::encode(&s.wset),
        rp_weather::settings::Secret::NONE,
    );
    assert_eq!((back.light_from, back.dark_from), (7 * 60, 22 * 60 + 15));
    // 12 on the 12-hour keys is the half's first hour: 12 AM is midnight.
    tap_t(&mut s, Target::Look(0));
    tap_t(&mut s, Target::LookSheet(2));
    tap_t(&mut s, Target::TimePick(11));
    tap_t(&mut s, Target::TimePick(16));
    assert!(has(&words(&mut s), b"12:00 AM"));
    // A tap outside drops the draft and does nothing else.
    let sky = s.wset.living_sky;
    let row = s.rect_of(Target::Look(0));
    tap(&mut s, Rect::new(20, row.y + 4, 40, 10));
    assert_eq!(s.wset.light_from, 7 * 60);
    assert_eq!(s.wset.living_sky, sky);
    assert!(!has(&words(&mut s), b"Light from"));
    // Back drops it too, and the screen stays.
    tap_t(&mut s, Target::Look(0));
    tap_t(&mut s, Target::LookSheet(2));
    tap_t(&mut s, Target::TimePick(0));
    s.go_back();
    assert_eq!(s.screen(), Screen::WeatherSettings);
    assert_eq!(s.wset.light_from, 7 * 60);
    // On a 24-hour clock the same keys read 12-23 in the day's second
    // half: key 5 there is 17:00.
    s.wset.clock12 = false;
    s.apply_settings();
    tap_t(&mut s, Target::Look(0));
    tap_t(&mut s, Target::LookSheet(2));
    tap_t(&mut s, Target::TimePick(17));
    tap_t(&mut s, Target::TimePick(5));
    tap_t(&mut s, Target::TimePick(12));
    let w = words(&mut s);
    assert!(has(&w, b"17:00") && has(&w, b"12-23"));
    tap_t(&mut s, Target::TimePick(weather_settings::PICK_DONE));
    assert_eq!(s.wset.light_from, 17 * 60);
}

#[test]
fn a_pull_past_the_top_refreshes_and_a_scroll_does_not() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    // A scroll up the page: no refresh.
    s.input(Input::PenDown { x: 240, y: 500 });
    for y in (300..500).rev().step_by(20) {
        s.input(Input::PenMove { x: 240, y });
    }
    s.input(Input::PenUp { x: 240, y: 300 });
    assert!(!s.wants(Ask::Forecast));
    s.settle();
    s.scroll.set(0);
    // Pulled down from the top well past the rebound: refresh.
    s.input(Input::PenDown { x: 240, y: 200 });
    for y in (200..440).step_by(20) {
        s.input(Input::PenMove { x: 240, y });
    }
    s.input(Input::PenUp { x: 240, y: 440 });
    assert!(s.wants(Ask::Forecast));
}

#[test]
fn pictures_replace_the_outlines_and_still_fit_a_frame() {
    let mut s = shell(true);
    let f = drawn(&mut s);
    let images = f.cmds().filter(|c| matches!(c, Cmd::Pic { .. })).count();
    assert_eq!(images, 6);
    assert!(!f.overflowed());
    // Without pictures the same places draw outlines and no images.
    let mut none = shell(true);
    none.set_icons(Icons::NONE);
    let f = drawn(&mut none);
    assert_eq!(f.cmds().filter(|c| matches!(c, Cmd::Pic { .. })).count(), 0);
}

#[test]
fn the_wallpaper_comparison_switches_depth_and_shows_the_wallpaper_alone() {
    // Settings' Screen & region's tool (One Settings, R586); the test
    // image's menu stays above the softkeys.
    let mut s = shell(true);
    assert!(s.menu_rect().bottom() <= SOFTKEYS.y, "{:?}", s.menu_rect());
    drawn(&mut s);

    // The wallpaper alone: nothing over it once the depth's notice has gone.
    assert_eq!(
        s.open_place(rp_app::system::Place::Tool(rp_app::system::TOOL_COMPARE)),
        Action::Redraw
    );
    assert!(s.wallpaper_only());
    assert_eq!(s.notice(), Some(SHOWING_DITHERED));
    let f = drawn(&mut s);
    assert!(f.dirty().contains(&Rect::new(0, 0, W, H)));
    assert!(f.cmds().count() > 0, "the depth's notice");
    s.tick(NOTICE_MS + 1);
    let f = drawn(&mut s);
    assert_eq!(f.cmds().count(), 0);
    // R990: gone from the screen too, the place it was drawn repainted
    assert!(f.dirty().contains(&NOTICE), "{:?}", f.dirty());
    // A tap anywhere switches the depth, and back; nothing else acts.
    assert_eq!(
        tap(&mut s, START),
        Action::WallpaperDepth { dithered: false }
    );
    assert_eq!(s.notice(), Some(SHOWING_PLAIN));
    assert!(drawn(&mut s).dirty().contains(&Rect::new(0, 0, W, H)));
    assert_eq!(
        tap(&mut s, SOFT_RIGHT),
        Action::WallpaperDepth { dithered: true }
    );
    assert_eq!(
        tap(&mut s, SOFT_RIGHT),
        Action::WallpaperDepth { dithered: false }
    );
    assert!(s.wallpaper_only());
    assert_eq!(s.input(Input::Key(Key::Down)), Action::Nothing);
    // Home goes back to the Today screen, at the depth chosen (named).
    assert_eq!(s.input(Input::Key(Key::Home)), Action::Redraw);
    assert!(!s.wallpaper_only());
    assert_eq!(s.notice(), Some(SHOWING_PLAIN));
    assert!(drawn(&mut s).cmds().count() > 20);
}

/// Every notice the shell's code can show is in NOTICES (the width check
/// runs over that list, in rp-today, with the real font).
#[test]
fn every_notice_shown_is_listed() {
    let src = [
        include_str!("lib.rs"),
        include_str!("weather_settings.rs"),
        include_str!("wireless_key.rs"),
    ];
    for text in src {
        for part in text.split("show_notice(\"").skip(1) {
            let n = part.split('"').next().unwrap_or("");
            assert!(NOTICES.contains(&n), "{n} not listed");
        }
        for part in text.split("=> \"Not yet: ").skip(1) {
            let n = std::format!("Not yet: {}", part.split('"').next().unwrap_or(""));
            assert!(NOTICES.contains(&n.as_str()), "{n} not listed");
        }
    }
}

/// The radar's map follows the app's appearance (2026-11-06): Paper in the
/// light look, Night in the dark, Auto by the sun; nothing under any other
/// page. Without real frames nothing loops, and the page says it is loading
/// (no sample's rain: run today-0055).
#[test]
fn the_radar_map_follows_the_appearance_and_nothing_loops_without_real_frames() {
    use rp_weather::maplayers::Look;
    use rp_weather::settings::Appearance;
    let mut s = weather(weather_app::RADAR);
    s.wset.appearance = Appearance::Light;
    assert_eq!(s.backdrop(), Some(Look::Paper));
    s.wset.appearance = Appearance::Dark;
    assert_eq!(s.backdrop(), Some(Look::Night));
    s.wset.appearance = Appearance::Auto;
    s.set_time(Time {
        hour: 12,
        ..Time::default()
    });
    assert_eq!(s.backdrop(), Some(Look::Paper), "noon: light");
    s.set_time(Time {
        hour: 22,
        ..Time::default()
    });
    assert_eq!(s.backdrop(), Some(Look::Night), "night: dark");
    s.radar_frame = 0;
    s.radar_at = 10_000;
    for t in [10_000, 10_400, 12_000, 20_000] {
        s.tick(t);
        assert_eq!(s.radar_frame, 0, "no real frames: nothing loops");
    }
    let f = drawn(&mut s);
    let t = texts(&f);
    assert!(t.contains(&b"RADAR LOADING".to_vec()), "{t:?}");
    assert!(!t.contains(&b"RAIN  SAMPLE".to_vec()));
    assert!(
        !f.cmds().any(|c| matches!(
            c,
            Cmd::Image { img, .. } if rp_weather::radar::CELLS.contains(&(img.w, img.h))
        )),
        "no sample rain cells"
    );
    s.set_tab(0);
    assert_eq!(s.backdrop(), None);
}

#[test]
fn the_radar_timeline_picks_a_frame_and_play_pauses() {
    use rp_weather::radar::{FRAMES, NOW_FRAME};
    let mut s = weather(weather_app::RADAR);
    let tl = weather_app::TIMELINE;
    // The track's middle is now; its ends the first and last frames.
    for (x, want) in [
        (96 + 176, NOW_FRAME),
        (96, 0),
        (tl.x + tl.w - 1, FRAMES - 1),
    ] {
        tap(&mut s, Rect::new(x, tl.y + 40, 1, 1));
        assert_eq!(s.radar_frame, want, "x {x}");
        assert!(!s.radar_play, "a pick pauses");
    }
    s.tick(50_000);
    s.tick(60_000);
    assert_eq!(s.radar_frame, FRAMES - 1, "paused: it stays");
    tap_t(&mut s, Target::Play);
    assert!(s.radar_play);
    // A vertical stroke on the map moves nothing.
    s.input(Input::PenDown { x: 240, y: 300 });
    s.input(Input::PenMove { x: 240, y: 380 });
    s.input(Input::PenUp { x: 240, y: 380 });
    assert_eq!(s.weather_page(), (weather_app::RADAR, 0));
    assert!(!drawn(&mut s).overflowed());
}

#[test]
fn every_entrance_ends_in_place_and_none_has_no_entrance() {
    use weather_app::Motion;
    let settled = {
        let mut s = weather(0);
        texts(&drawn(&mut s))
    };
    for m in [
        Motion::Stagger,
        Motion::Rise,
        Motion::Expand,
        Motion::None,
        Motion::Cascade,
        Motion::Reveal,
    ] {
        let mut s = shell(false);
        s.set_motion(m);
        s.tick(1_000);
        drawn(&mut s);
        tap(&mut s, HERO);
        assert_eq!(s.animating(), m != Motion::None, "{m:?}");
        for k in 1..=20 {
            s.tick(1_000 + 20 * k);
            let f = drawn(&mut s);
            assert!(!f.overflowed(), "{m:?} at {k}");
        }
        s.tick(1_000 + weather_app::ANIM_MS);
        assert!(!s.animating(), "{m:?}");
        assert_eq!(texts(&drawn(&mut s)), settled, "{m:?}: in place");
    }
}

#[test]
fn reveal_opens_from_the_card_and_cascade_grows_down_with_nothing_inside_moving() {
    use weather_app::{Motion, PAGE};
    // Reveal: the window starts on the Today card and grows to the screen;
    // the app is final inside it from the first frame.
    let mut s = shell(false);
    s.set_motion(Motion::Reveal);
    s.tick(1_000);
    drawn(&mut s);
    tap(&mut s, HERO);
    let first = s.reveal().expect("revealing");
    assert_eq!(first, HERO, "it starts as the card");
    assert_eq!(
        HERO.y + s.lift(),
        weather_app::PANEL_Y,
        "the big panel starts where the card was"
    );
    assert_eq!(s.ease(0), 1024, "nothing inside counts up");
    let mut last = first;
    let mut lift = s.lift();
    for k in 1..=20 {
        s.tick(1_000 + 25 * k);
        if let Some(r) = s.reveal() {
            assert!(s.lift() <= lift, "it glides only down, at {k}");
            lift = s.lift();
            assert!(r.w >= last.w && r.h >= last.h, "it only grows, at {k}");
            assert!(r.y >= TITLE.h, "never over the title bar, at {k}");
            last = r;
        }
        assert!(!drawn(&mut s).overflowed(), "at {k}");
    }
    s.tick(1_000 + weather_app::ANIM_MS);
    assert_eq!(s.reveal(), None, "open");
    assert_eq!(s.lift(), 0, "in place as the window is whole");

    // Its pages then cascade: the page's window grows down from its top.
    s.set_tab(1);
    let opened = s.now;
    let mut h = 0;
    for k in 0..=20 {
        s.tick(opened + 27 * k);
        let a = s.page_area();
        assert_eq!((a.x, a.y, a.w), (PAGE.x, PAGE.y, PAGE.w));
        assert!(a.h >= h, "it only grows, at {k}");
        h = a.h;
    }
    assert_eq!(s.page_area(), PAGE);
    assert_eq!(s.reveal(), None, "a page turn never reveals");
}

// ---- the plane path (sheet weather-gpu-movement.md; ADR-0034 C4 as changed, L2)

/// A layer of `w` x `h` drawn by the CPU renderer (ARGB8888, straight
/// alpha), cleared.
fn cpu_layer(w: u32, h: u32) -> (Vec<u32>, Vec<u8>) {
    (vec![0; (w * h) as usize], vec![0u8; (w * h * 4) as usize])
}

/// Page `tab`'s whole picture as the device draws it: band by band.
fn picture_of(s: &mut Shell, tab: u8) -> Vec<u32> {
    use rp_draw::Renderer;
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;
    let rows = u32::from(picture_rows(tab));
    let (mut px, mut plane) = cpu_layer(480, rows);
    {
        let mut r = CpuRenderer::new(
            Layer::new(&mut px, 480, rows, 480).unwrap(),
            &mut plane,
            480 * 4,
            PlaneFormat::Argb8888,
        );
        r.set_pics(store());
        let mut f = Frame::new();
        let mut top = 0;
        while top < rows as u16 {
            let n = 100.min(rows as u16 - top);
            s.page_band(tab, &mut f, top, n);
            assert!(!f.overflowed(), "band {top}: {} commands", f.cmds().count());
            r.draw(&f);
            top += n;
        }
    }
    px
}

/// The page area of the screen as the 2D path draws it (the page's own
/// commands only: everything else drawn transparent is left out by
/// clearing the rest of the frame's commands' reach to the page).
fn page_2d(s: &mut Shell) -> Vec<u32> {
    use rp_draw::Renderer;
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;
    let (w, h) = (u32::from(W), u32::from(H));
    let (mut px, mut plane) = cpu_layer(w, h);
    {
        let mut r = CpuRenderer::new(
            Layer::new(&mut px, w, h, w as usize).unwrap(),
            &mut plane,
            w as usize * 4,
            PlaneFormat::Argb8888,
        );
        r.set_pics(store());
        let mut f = Frame::new();
        f.damage(weather_app::PAGE);
        f.clip(Some(weather_app::PAGE));
        match s.weather_page().0 {
            0 => s.now_page(&mut f),
            1 => s.hourly_page(&mut f),
            _ => s.days_page(&mut f),
        }
        // the look's pass, as the screen's frame and the page's bands run
        s.look(&mut f);
        r.draw(&f);
    }
    px
}

#[test]
fn each_pages_picture_is_the_page_the_2d_path_draws() {
    // The page layer shows a picture drawn once in bands; at every scroll
    // its window must show exactly what the 2D path draws there (the
    // scroll bar aside: screen 0's on the planes).
    for tab in 0..3u8 {
        let mut s = weather(tab);
        let pic = picture_of(&mut s, tab);
        let max = i32::from(weather_app::max_scroll(tab));
        for scroll in [0, max / 3, max] {
            s.scroll.set(scroll);
            let flat = page_2d(&mut s);
            let p = weather_app::PAGE;
            for y in p.y..p.y + p.h {
                let row = u32::from(LAYER_MARGIN) + u32::from(y - p.y) + scroll as u32;
                // Hourly's graph: painted per pixel in the picture, pieces
                // on the 2D path (alike, not equal: checked by eye).
                let content = i32::from(y) + scroll;
                let g = weather_app::HOURLY_GRAPH;
                if tab == 1 && (i32::from(g.y)..i32::from(g.y + g.h)).contains(&content) {
                    continue;
                }
                for x in 0..W - 10 {
                    let a = flat[usize::from(y) * 480 + usize::from(x)];
                    let b = pic[row as usize * 480 + usize::from(x)];
                    assert_eq!(a, b, "page {tab} scroll {scroll} at ({x}, {y})");
                }
            }
        }
    }
}

#[test]
fn on_the_planes_screen_0_carries_only_the_chrome_and_a_drag_only_the_bar() {
    let mut s = weather(1);
    s.use_planes(true);
    let f = drawn(&mut s);
    // The page's area is the wallpaper's on screen 0: nothing of the page
    // but the scroll bar is drawn there.
    let page = weather_app::PAGE;
    let inside = f
        .cmds_clipped()
        .filter(|(c, clip)| !c.bounds(&f).intersect(clip).intersect(&page).is_empty())
        .count();
    assert_eq!(inside, 2, "the bar's track and thumb only");
    let v = s.page_layer().expect("the layer shows Hourly");
    assert_eq!((v.tab, v.win, v.row), (1, page, LAYER_MARGIN));
    // A drag moves the layer's row; screen 0 redraws only the bar.
    let (x, y) = (240, 400);
    s.input(Input::PenDown { x, y });
    s.input(Input::PenMove { x, y: y - 20 });
    s.input(Input::PenMove { x, y: y - 60 });
    let f = drawn(&mut s);
    assert!(
        f.dirty().iter().all(|d| d.x >= W - 9 && d.w <= 3),
        "{:?}",
        f.dirty()
    );
    let v = s.page_layer().unwrap();
    assert!(v.row > LAYER_MARGIN, "pulled up: {}", v.row);
    s.input(Input::PenUp { x, y: y - 60 });
}

#[test]
fn on_the_planes_the_layer_hands_back_for_menus_the_radar_and_settings() {
    let mut s = weather(0);
    s.use_planes(true);
    drawn(&mut s);
    assert!(s.page_layer().is_some());
    // The menu over the page: the page comes back to screen 0, whole.
    tap(&mut s, START);
    assert!(s.page_layer().is_none());
    let f = drawn(&mut s);
    assert!(
        f.dirty().iter().any(|d| d.union(&weather_app::PAGE) == *d),
        "{:?}",
        f.dirty()
    );
    tap(&mut s, START);
    assert!(s.page_layer().is_some());
    // The radar stays 2D.
    tap(&mut s, weather_app::tab_rect(weather_app::RADAR));
    assert!(s.page_layer().is_none());
}

/// R976 (2026-12-22, photo at 11:51: the Wireless button's card drawn
/// behind Now's glass temperature panel): a page on its layer is over the
/// 2D frame, so every overlay takes the page off it while it is up, the
/// Wireless card and the recording's banner included, and the page goes
/// back on once the card is gone.
#[test]
fn on_the_planes_every_overlay_takes_the_page_off_its_layer() {
    use wireless_key::SHOWN_MS;
    let mut s = weather(0);
    s.use_planes(true);
    s.tick(10_000);
    drawn(&mut s);
    assert!(s.page_layer().is_some(), "Now on its layer");
    s.input(Input::Key(Key::Wireless));
    assert!(s.overlay_up());
    assert!(
        s.page_layer().is_none(),
        "the card over the page, not under it"
    );
    let f = drawn(&mut s);
    assert!(texts(&f).iter().any(|t| t == b"WIRELESS BUTTON"));
    assert!(
        f.dirty().iter().any(|d| d.union(&weather_app::PAGE) == *d),
        "the page drawn again on screen 0: {:?}",
        f.dirty()
    );
    // the card gone: the page back on its layer
    while s.take_radio_ask().is_some() {}
    s.tick(10_000 + SHOWN_MS + 6_000);
    drawn(&mut s);
    assert!(!s.overlay_up());
    assert!(s.page_layer().is_some(), "Now back on its layer");
    // the recording's banner too
    s.rec_saved(Some(recorder::Run::default()));
    assert!(s.overlay_up());
    assert!(s.page_layer().is_none(), "the banner over the page");
}

#[test]
fn on_the_planes_entrances_move_the_window_and_draw_nothing() {
    let mut s = shell(true);
    s.use_planes(true);
    drawn(&mut s);
    // Reveal from the Today card (R470): screen 0 draws only inside the
    // window (Today kept round it), the page on its layer from the first
    // frame, clipped to the window and gliding down with the band.
    tap(&mut s, HERO);
    let r0 = s.reveal_window().expect("revealing");
    assert_eq!(r0, HERO);
    let f = drawn(&mut s);
    assert!(
        f.dirty()
            .iter()
            .all(|d| *d == TITLE || HERO.intersect(d) == *d),
        "the title bar and the card's window alone: {:?}",
        f.dirty()
    );
    let v = s.page_layer().expect("the page on its layer");
    assert!({
        let c = Rect::new(v.win.x + 8, v.win.y, v.win.w - 8, v.win.h);
        HERO.intersect(&c) == c
    });
    assert_eq!(v.win.x % 8, 0);
    assert_eq!(v.win.y, HERO.y, "the window's top cuts the page");
    // Its picture row: the page lifted, cut by the window's top.
    let lifted = weather_app::PAGE.y - s.lift();
    assert_eq!(
        i32::from(v.row),
        i32::from(weather_app::LAYER_MARGIN) + i32::from(v.win.y - lifted)
    );
    s.tick(200);
    drawn(&mut s);
    s.tick(217);
    let r1 = s.reveal_window().unwrap();
    assert!(r1.w > r0.w && r1.y < r0.y, "{r0:?} to {r1:?}");
    let f = drawn(&mut s);
    assert!(
        f.dirty().iter().all(|d| r1.intersect(d) == *d),
        "inside the window only: {:?}",
        f.dirty()
    );
    let px: u32 = f
        .dirty()
        .iter()
        .map(|d| u32::from(d.w) * u32::from(d.h))
        .sum();
    assert!(
        px < u32::from(r1.w) * u32::from(r1.h) / 2,
        "its new edge and the band: {px}"
    );
    s.tick(10_000);
    assert!(s.reveal_window().is_none());
    assert_eq!(s.lift(), 0);
    assert_eq!(s.page_layer().unwrap().win, weather_app::PAGE, "in place");
    let f = drawn(&mut s);
    assert!(
        f.dirty()
            .iter()
            .any(|d| d.intersect(&weather_app::HEAD) == weather_app::HEAD),
        "the band, in place"
    );
    s.tick(10_100);
    assert!(!s.animating() && !s.needs_frame(), "nothing left to draw");
    // Cascade between pages: the window grows down from the tabs' foot.
    drawn(&mut s);
    tap(&mut s, weather_app::tab_rect(2));
    let v0 = s.page_layer().unwrap();
    assert!(v0.win.h < weather_app::PAGE.h && v0.win.h.is_multiple_of(2));
    drawn(&mut s);
    tap(&mut s, weather_app::tab_rect(1));
    drawn(&mut s);
    tap(&mut s, weather_app::tab_rect(2));
    let v0 = s.page_layer().unwrap();
    let now = s.now;
    s.tick(now + 100);
    let v1 = s.page_layer().unwrap();
    assert!(v1.win.h > v0.win.h, "{v0:?} to {v1:?}");
    let f = drawn(&mut s);
    // Nothing of the page on screen 0 but Hourly's scroll bar going away.
    assert!(
        f.dirty()
            .iter()
            .all(|d| d.intersect(&weather_app::PAGE).is_empty() || d.x >= W - 9 && d.w <= 3),
        "{:?}",
        f.dirty()
    );
}

#[test]
fn a_long_swipe_moves_the_tab_line_one_tab_at_most() {
    // A swipe turns one page; its line over the tabs follows the pen no
    // further (2026-10-30: a long swipe slid it two or three).
    let mut s = weather(1);
    drawn(&mut s);
    s.input(Input::PenDown { x: 440, y: 300 });
    for x in [420, 300, 150, 40] {
        s.input(Input::PenMove { x, y: 300 });
    }
    let f = drawn(&mut s);
    let line = f
        .cmds()
        .find_map(|c| match *c {
            Cmd::Fill { r, color } if color == FOCUS && r.h == 3 => Some(r),
            _ => None,
        })
        .expect("the tab line");
    let next = weather_app::tab_rect(2);
    assert_eq!(line.x, next.x + 12, "{line:?}: on 10 Day, not past it");
}

#[test]
fn a_connected_station_becomes_the_place_shown_and_home() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.wset.station = rp_weather::settings::Station::Tempest;
    s.want(Ask::Tempest);
    let q = s.next_ask().expect("the station");
    assert_eq!(q.ask, Ask::Tempest);
    s.net_answer(
        true,
        br#"{"location_name":"Harborview Hill Station","latitude":31.000,"longitude":-97.000,"timezone_offset_minutes":-300,"current_conditions":{"air_temperature":18.0}}"#,
    );
    let p = s.wset.place();
    assert_eq!(
        (p.name.as_str(), p.lat, p.lon),
        ("Harborview Hill Station", 31_000, -97_000)
    );
    assert_eq!(s.wset.home, s.wset.current);
    assert_eq!(s.wx.place.as_str(), "Harborview Hill Station");
    assert!(s.wants(Ask::Forecast) && s.wants(Ask::Save));
    // The band menu's Station row (R469: after Refresh and Places), then
    // its screen: every instrument card drawn, within one frame.
    assert!(s.station.is_some());
    s.open_weather();
    s.settle();
    tap(&mut s, rp_app::menu::MORE);
    assert_eq!(s.weather_actions().1, 3, "Station among the actions");
    tap(&mut s, rp_app::menu::Menu::row(3, 2));
    assert_eq!(s.screen(), Screen::Station);
    let f = drawn(&mut s);
    assert!(!f.overflowed());
    assert!(texts(&f).contains(&b"LIGHTNING".to_vec()));
    tap(&mut s, SOFT_LEFT);
    assert_eq!(s.screen(), Screen::Weather);
    // Seattle can go: Manage places, Remove, tap it.
    soft_right(&mut s);
    s.open(Screen::WeatherSettings);
    tap_item(&mut s, Item::AllPlaces);
    assert_eq!(s.screen(), Screen::WeatherPlaces);
    soft_right(&mut s);
    tap_item(&mut s, Item::Place(0));
    assert_eq!(s.wset.n_places, 1);
    assert_eq!(s.wset.place().name.as_str(), "Harborview Hill Station");
}

#[test]
fn the_radar_asks_its_frames_then_the_map_then_each_rain_frame_in_one_answer() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    // A place: Harborview (the sample tiles' place).
    s.wset.places[0].lat = 31_000;
    s.wset.places[0].lon = -97_000;
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    let q = s.next_ask().expect("the frames");
    // (the view goes with it: the relay picks the source by it, R159)
    let v = s.radar_view();
    let asked = format!("RPNET FRAMES 7 {} {} {} {}\n", v.tx, v.ty, v.ox, v.oy);
    assert_eq!(q.line(), asked.as_bytes());
    s.net_answer(true, b"1793457000 1793457600 1793458200");
    assert_eq!(s.radar_real(), None, "no map yet");
    let mut lines = std::vec::Vec::new();
    while let Some(q) = s.next_ask() {
        assert_eq!(q.ask, Ask::Tile);
        lines.push(q.line().to_vec());
        s.net_answer(true, b"");
    }
    assert_eq!(
        lines.len(),
        1 + 3,
        "the map's layers (one answer, R184), then three frames, one answer each (RPRN)"
    );
    assert_eq!(lines[0], b"RPNET LAYERS 31.000 -97.000 7\n");
    // The newest frame first (R184 step 2), the oldest last.
    // The frame, its zoom, the view's first tile and where the view starts
    // in it: the relay stitches the nine tiles itself.
    let v = rp_weather::tiles::View::centred(31_000, -97_000);
    let want = format!("RPNET RAIN 2 7 28 51 {} {}\n", v.ox, v.oy);
    assert_eq!(lines[1], want.as_bytes());
    assert!(lines[3].starts_with(b"RPNET RAIN 0 7 28 51 "));
    assert_eq!(s.radar_frames(), 3);
    assert_eq!(s.radar_real(), Some(Some(2)), "the newest shown");
    let f = drawn(&mut s);
    assert!(!f.overflowed());
    assert!(texts(&f).contains(&b"Natural Earth, Mapzen, RainViewer".to_vec()));
}

#[test]
fn an_alert_in_force_shows_in_the_header_and_opens_in_full() {
    let mut s = weather(1);
    let f = drawn(&mut s);
    assert!(
        !texts(&f)
            .iter()
            .any(|t| t.as_slice() == b"Winter Weather Advisory")
    );
    s.set_alerts_from_nws(include_bytes!(
        "../../weather/tests/data/nws-alerts-two.json"
    ));
    let f = drawn(&mut s);
    assert!(!f.overflowed(), "{}", f.cmds().count());
    assert!(
        texts(&f)
            .iter()
            .any(|t| t.as_slice() == b"Winter Weather Advisory")
    );
    let chip = s.alert_rect();
    tap(&mut s, chip);
    assert_eq!(s.screen(), Screen::Alert);
    let f = drawn(&mut s);
    // In the region's order and clock: the US's, then a 24-hour day-first
    // region's.
    assert!(texts(&f).contains(&b"MODERATE  UNTIL NOVEMBER 2 11:00 AM".to_vec()));
    s.set_region(rp_weather::Region::METRIC);
    let f = drawn(&mut s);
    assert!(texts(&f).contains(&b"MODERATE  UNTIL 2 NOVEMBER 11:00".to_vec()));
    tap(&mut s, SOFT_LEFT);
    assert_eq!(s.screen(), Screen::Weather);
}

/// A long warning's words scroll by stylus and D-pad (R475, 2026-12-03:
/// every screen by D-pad and stylus; the alert's end was cut off at the
/// card's foot).
#[test]
fn a_long_alert_scrolls_to_its_last_words() {
    let mut s = weather(0);
    let words = "Heavy snow and blowing snow are expected over the passes. ".repeat(25);
    let json = format!(
        r#"{{"type": "FeatureCollection", "features": [{{"properties": {{
          "ends": "2026-11-02T11:00:00-07:00", "severity": "Severe",
          "event": "Winter Storm Warning",
          "headline": "Winter Storm Warning issued November 1 by NWS Seattle WA",
          "description": "{words}THE LAST WORDS."}}}}]}}"#
    );
    s.set_alerts_from_nws(json.as_bytes());
    let chip = s.alert_rect();
    tap(&mut s, chip);
    assert_eq!(s.screen(), Screen::Alert);
    let last = |s: &mut Shell| {
        let f = drawn(s);
        texts(&f).iter().any(|t| t.ends_with(b"WORDS."))
    };
    assert!(!last(&mut s), "the end below the card at first");
    // The D-pad scrolls it down to the end.
    for _ in 0..20 {
        s.input(Input::Key(Key::Down));
    }
    assert!(last(&mut s), "the D-pad reached the last words");
    // The stylus drags it back to the top: the headline in sight again.
    for _ in 0..6 {
        s.input(Input::PenDown { x: 200, y: 140 });
        for y in (150..=540).step_by(30) {
            s.input(Input::PenMove { x: 200, y });
        }
        s.input(Input::PenUp { x: 200, y: 540 });
        for t in 0..200 {
            s.tick(10_000 + t * 16);
        }
    }
    let f = drawn(&mut s);
    assert!(
        texts(&f)
            .iter()
            .any(|t| t.starts_with(b"Winter Storm Warning issued")),
        "dragged back to the headline"
    );
    assert!(!last(&mut s));
}

/// A Tempest answer: the station's place and its reading now.
const STATION_JSON: &[u8] = br#"{"latitude": 44.1, "longitude": -123.123,
  "location_name": "Harborview Hill Station",
  "current_conditions": {"time": 1761900000, "conditions": "Clear", "icon": "clear-night",
    "air_temperature": 17.4, "feels_like": 17.1, "relative_humidity": 93,
    "wind_avg": 5.0, "wind_direction": 360, "uv": 0, "station_pressure": 1013.2}}"#;

#[test]
fn a_kept_station_forecast_brings_back_the_station_key_and_asks_the_station() {
    // 2026-12-19 (today-0179: the kept forecast fresh, nothing asked).
    let station = |utc| {
        let mut s = clocked(utc);
        s.wset.provider = rp_weather::settings::Provider::Tempest;
        s.wset.station = rp_weather::settings::Station::Tempest;
        s
    };
    let mut s = station(SLOT + 120);
    let mut file = None;
    for _ in 0..12 {
        let Some(q) = s.next_ask() else { break };
        let tempest = q.line().starts_with(b"RPNET TEMPEST");
        s.net_answer(tempest, if tempest { STATION_JSON } else { b"" });
        if let Some(h) = s.take_forecast_to_keep() {
            let mut f = h.to_vec();
            f.extend_from_slice(STATION_JSON);
            file = Some(f);
        }
    }
    assert!(s.at_station());
    let file = file.expect("the station's forecast kept");
    // The next start, ten minutes on: the kept forecast read back, at the
    // station's place, before any answer.
    let mut t = station(SLOT + 720);
    t.wset = s.wset;
    assert!(t.station_key().is_none(), "no instruments yet");
    t.forecast_from_card(&file).expect("used");
    assert!(t.station_key().is_some(), "the Station key back with it");
    let asked = asks_until_quiet(&mut t, false, b"");
    assert!(!asked.contains(&Ask::Forecast), "{asked:?}");
    assert!(asked.contains(&Ask::Tempest), "asked live: {asked:?}");
}

#[test]
fn a_place_picked_keeps_its_own_forecast_once_a_station_is_home() {
    // 2026-10-31 (today-0036): with the station connected, Seattle
    // picked from the header's menu still showed the station.
    let mut s = weather(0);
    s.wset.provider = rp_weather::settings::Provider::Tempest;
    s.wset.station = rp_weather::settings::Station::Tempest;
    // No station place yet: the first question is the station's.
    let mut asked = Vec::new();
    for _ in 0..8 {
        let Some(q) = s.next_ask() else { break };
        asked.push(q.line().to_vec());
        let tempest = q.line().starts_with(b"RPNET TEMPEST");
        s.net_answer(tempest, if tempest { STATION_JSON } else { b"" });
    }
    assert!(
        asked.iter().any(|l| l.starts_with(b"RPNET TEMPEST")),
        "{asked:?}"
    );
    assert!(s.at_station(), "the station's place is home and shown");
    assert_eq!(s.wset.place().name.as_str(), "Harborview Hill Station");
    // Seattle picked: its forecast from the internet, and it stays.
    tap(&mut s, weather_app::PLACE_BTN);
    let seattle = (0..s.wset.n_places)
        .find(|&i| s.wset.places()[usize::from(i)].name.as_str() == "Seattle")
        .expect("Seattle");
    tap(&mut s, Shell::place_item(seattle));
    assert_eq!(s.wset.place().name.as_str(), "Seattle");
    let mut forecast = None;
    for _ in 0..8 {
        let Some(q) = s.next_ask() else { break };
        if q.ask == Ask::Forecast {
            forecast = Some(q.line().to_vec());
        }
        let tempest = q.line().starts_with(b"RPNET TEMPEST");
        s.net_answer(tempest, if tempest { STATION_JSON } else { b"" });
    }
    assert_eq!(
        forecast.as_deref(),
        Some(&b"RPNET OPENMETEO 47.606 -122.332\n"[..])
    );
    assert_eq!(
        s.wset.place().name.as_str(),
        "Seattle",
        "a station answer doesn't take it back"
    );
}

#[test]
fn hourlys_line_runs_on_past_its_ends_on_the_curves_slope() {
    // Past the first and last hours the painted line keeps the curve's
    // slope there: in whole tenths a slope over 1/16 hour rounded to
    // nothing and the ends lay flat (emu-today, 2026-10-31).
    let g = weather_app::HOURLY_GRAPH;
    for (first, second) in [(220i16, 237i16), (237, 220), (220, 226)] {
        let mut s = weather(1);
        s.wx.hours[0].temp = first;
        s.wx.hours[1].temp = second;
        let (stride, rows) = (
            usize::from(weather_app::GRAPH_PIC.0),
            usize::from(weather_app::GRAPH_PIC.1),
        );
        let mut px = vec![0u32; stride * rows];
        s.paint_graph(&mut px);
        // The line's top edge in a column (the first row painted; the
        // picture starts at the panel's first inner column).
        let top = |x: u16| {
            (0..rows)
                .find(|&y| px[y * stride + usize::from(x - g.x - 1)] != 0)
                .expect("the line in every column")
        };
        let (edge, inner) = (top(g.x + 1), top(g.x + 20));
        // Rising, the end is lower (a later row); falling, higher.
        assert_eq!(
            edge.cmp(&inner),
            second.cmp(&first),
            "{first} then {second}: the left end at row {edge}, inside at {inner}"
        );
    }
}

#[test]
fn a_tap_off_the_page_is_never_a_tap_on_it() {
    // Hourly scrolled, then Home: the Start menu's last entry lies where a
    // grid cell would be, and picked an hour instead of going back to the
    // loader (emu-today, 2026-10-31). Every page, dragged or not.
    for page in 0..3 {
        for drag in [false, true] {
            let mut s = weather(page);
            drawn(&mut s);
            if drag {
                s.input(Input::PenDown { x: 240, y: 500 });
                for y in [470, 430, 390, 350, 310] {
                    s.input(Input::PenMove { x: 240, y });
                }
                s.input(Input::PenUp { x: 240, y: 310 });
                s.settle();
            }
            s.input(Input::Key(Key::Home));
            s.settle();
            drawn(&mut s);
            let pick = s.hour_pick;
            tap(&mut s, START);
            let last = s.menu_len() - 1;
            assert_eq!(
                tap(&mut s, Shell::menu_entry(last)),
                Action::BackToLoader,
                "page {page}, dragged {drag}"
            );
            assert_eq!(s.hour_pick, pick, "page {page}, dragged {drag}");
        }
    }
}

/// Each picture a frame draws, as (size, pack id less one).
fn pics_drawn(s: &Shell, f: &Frame) -> Vec<(Size, usize)> {
    f.cmds()
        .filter_map(|c| match c {
            Cmd::Pic { pic, .. } if Some(*pic) != s.graph() => Some(*pic),
            _ => None,
        })
        .map(|pic| {
            Size::ALL
                .iter()
                .flat_map(|&z| (0..22).map(move |i| (z, i)))
                .find(|&(z, i)| s.pic(z, i) == Some(pic))
                .expect("a drawn picture is one the shell holds")
        })
        .collect()
}

#[test]
fn the_screens_draw_only_wanted_pictures_and_every_hour_s_card_is_wanted() {
    // Option C (docs/design/weather-rule0.md): the device decodes what
    // `wanted` lists and nothing else, so a picture drawn but not listed
    // would be missing on the X51v.
    let mut s = shell(true);
    let want = s.wanted();
    let f = drawn(&mut s);
    let today = pics_drawn(&s, &f);
    assert!(!today.is_empty());
    for (z, i) in today {
        assert!(want.has(z, i), "Today draws {z:?} {i} unlisted");
    }
    for page in 0..3 {
        let mut s = weather(page);
        let picks: Vec<u8> = if page == 1 {
            (0..24).collect()
        } else {
            vec![0]
        };
        for h in picks {
            s.hour_pick = h;
            s.dirty(Rect::new(0, 0, W, H));
            let f = drawn(&mut s);
            let shown = pics_drawn(&s, &f);
            for &(z, i) in &shown {
                assert!(want.has(z, i), "page {page} draws {z:?} {i} unlisted");
            }
            if page == 1 {
                let k = usize::from(Icon::of(s.wx.hours[usize::from(h)].sky).id() - 1);
                assert!(shown.contains(&(Size::Mid, k)), "hour {h}'s card picture");
            }
        }
    }
    // Given back, a picture is simply not drawn; the count is what the
    // device's store must hold (its classes: docs/design/weather-rule0.md).
    let mut s = shell(true);
    let k = usize::from(Icon::of(s.wx.now.sky).id() - 1);
    s.set_pic(Size::Hero, k, None);
    s.set_pic(Size::Card, k, None);
    let f = drawn(&mut s);
    assert!(pics_drawn(&s, &f).iter().all(|&(z, _)| z == Size::Card));
    assert!(want.count() <= 2 + 4 + 8 + 16, "{want:?}");
}

#[test]
fn classic_s_widget_sky_is_wanted_even_when_no_forecast_card_shows_it() {
    // The run, 2026-12-05: Overcast now, no card Overcast, and the
    // Classic widget drew the Weather app's own icon.
    let mut s = shell(true);
    // Overcast now (WMO 3, full cover) and every card clear by day.
    s.wx.now.sky = rp_weather::Sky {
        wmo: 3,
        night: false,
        cover: 100,
        wind: 0,
    };
    let now = s.wx.now.sky;
    for d in &mut s.wx.days[1..6] {
        d.sky = rp_weather::Sky {
            wmo: 0,
            night: false,
            cover: 0,
            wind: 0,
        };
    }
    assert!(
        s.wx.days[1..6]
            .iter()
            .all(|d| Icon::of(d.sky) != Icon::of(now)),
        "no card shares the sky now"
    );
    let k = usize::from(Icon::of(s.sky_now()).id() - 1);
    assert!(s.wanted().has(Size::Card, k), "the widget's picture");
}

#[test]
fn classic_s_large_widget_sky_is_wanted_big_even_when_no_hour_shows_it() {
    // Run os-0012 (2026-12-07): the station's live sky Sunny, no hour row
    // Sunny, so its 160 px picture was never made and the large widget
    // drew the 66 px one.
    let mut s = shell(true);
    let clear = rp_weather::Sky {
        wmo: 0,
        night: false,
        cover: 0,
        wind: 0,
    };
    let cloudy = rp_weather::Sky {
        wmo: 3,
        night: false,
        cover: 100,
        wind: 0,
    };
    s.wx.now.sky = clear;
    for h in &mut s.wx.hours {
        h.sky = cloudy;
    }
    let now = Icon::of(s.sky_now());
    assert!(
        s.wx.hours.iter().all(|h| Icon::of(h.sky) != now),
        "no hour shares the sky now"
    );
    let k = usize::from(now.id() - 1);
    assert!(s.wanted().has(Size::Mid, k), "the large widget's picture");
}

#[test]
fn the_default_pack_is_asked_by_offset_after_the_forecast_and_kept_by_the_device() {
    // Option C: an image with no card fills its copy of the default icon
    // pack from the PC a piece at a time; the shell only asks.
    let mut s = shell(true);
    while let Some(q) = s.next_ask() {
        s.net_answer(false, &[]);
        assert_ne!(q.ask, Ask::Pack);
    }
    s.want(Ask::Forecast);
    s.want_pack(196_608);
    assert!(s.wants(Ask::Pack));
    let q = s.next_ask().expect("a question");
    assert_eq!(q.ask, Ask::Forecast, "the forecast first");
    s.net_answer(false, &[]);
    let q = s.next_ask().expect("the pack's piece");
    assert_eq!(q.line(), b"RPNET PACK 196608\n");
    let before = *s.forecast();
    s.net_answer(true, &[1, 2, 3]);
    assert!(!s.wants(Ask::Pack));
    assert!(
        *s.forecast() == before,
        "the answer is the device's, not the shell's"
    );
}

#[test]
fn the_busiest_frame_leaves_a_quarter_of_the_frame_spare() {
    // MAX_CMDS is sized from this (P6: budgets the build enforces): every
    // screen, every page scrolled to its top, middle and end, with the
    // menu open and not, at most three quarters of a frame.
    let mut most = (0usize, String::new());
    let mut note = |f: &Frame, what: String| {
        assert!(!f.overflowed(), "{what}");
        let n = f.cmds().count();
        if n > most.0 {
            most = (n, what);
        }
    };
    let mut s = shell(true);
    note(&drawn(&mut s), "Today".into());
    tap(&mut s, START);
    note(&drawn(&mut s), "Today, menu".into());
    for page in 0..3u8 {
        let max = i32::from(weather_app::max_scroll(page));
        for scroll in [0, max / 2, max] {
            for menu in [false, true] {
                let mut s = weather(page);
                s.scroll.set(scroll);
                s.dirty(Rect::new(0, 0, W, H));
                if menu {
                    tap(&mut s, START);
                }
                note(
                    &drawn(&mut s),
                    format!("page {page} at {scroll}, menu {menu}"),
                );
            }
        }
    }
    for screen in [
        Screen::WeatherSettings,
        Screen::WeatherPlaces,
        Screen::AddPlace,
        Screen::WeatherFrom,
        Screen::KeyEntry,
    ] {
        let mut s = weather(0);
        soft_right(&mut s);
        s.open(screen);
        note(&drawn(&mut s), format!("{screen:?}"));
    }
    // The living sky at its busiest (a storm: heavy rain, every cloud and
    // the flash), the menu open over it.
    let mut s = shell(true);
    let mut wx = s.wx;
    wx.now.sky.wmo = 95;
    wx.now.sky.cover = 100;
    s.set_forecast(wx);
    s.preview_sky(true);
    s.tick(5200 * 3 + 10);
    note(&drawn(&mut s), "Today, storm sky".into());
    tap(&mut s, START);
    note(&drawn(&mut s), "Today, storm sky, menu".into());
    // Your station on Now (N1, N2) with a chart's sheet open over it, and
    // the Station screen with one.
    let storm: &[u8] = br#"{"current_conditions": {"time": 1761900000,
      "air_temperature": 20.0, "relative_humidity": 61, "wind_avg": 12.9, "wind_gust": 33.8,
      "sea_level_pressure": 1016.4, "pressure_trend": "rising", "uv": 6,
      "lightning_strike_count_last_3hr": 4, "lightning_strike_last_distance": 10}}"#;
    let mut s = weather(0);
    s.set_station_from_tempest(storm);
    note(&drawn(&mut s), "Now, your station".into());
    let r = s.now_reading_rect(0);
    tap(&mut s, r);
    note(&drawn(&mut s), "Now, a chart".into());
    s.open(Screen::Station);
    tap(&mut s, station::reading_rect(1));
    note(&drawn(&mut s), "Station, a chart".into());
    // The light look's faded glass: five pieces a panel, every screen.
    for page in 0..3u8 {
        let max = i32::from(weather_app::max_scroll(page));
        for scroll in [0, max] {
            for menu in [false, true] {
                let mut s = weather(page);
                s.wset.appearance = rp_weather::settings::Appearance::Light;
                s.set_station_from_tempest(storm);
                s.scroll.set(scroll);
                s.dirty(Rect::new(0, 0, W, H));
                if menu {
                    tap(&mut s, START);
                }
                note(
                    &drawn(&mut s),
                    format!("light page {page} at {scroll}, menu {menu}"),
                );
            }
        }
    }
    let mut s = shell(true);
    s.wset.appearance = rp_weather::settings::Appearance::Light;
    s.set_station_from_tempest(storm);
    s.preview_sky(true);
    s.tick(5200 * 3 + 10);
    tap(&mut s, START);
    note(&drawn(&mut s), "light Today, sky, menu".into());
    for screen in [
        Screen::Station,
        Screen::WeatherSettings,
        Screen::WeatherPlaces,
    ] {
        let mut s = weather(0);
        s.wset.appearance = rp_weather::settings::Appearance::Light;
        s.set_station_from_tempest(storm);
        s.open(screen);
        note(&drawn(&mut s), format!("light {screen:?}"));
    }
    println!("busiest frame: {} commands ({})", most.0, most.1);
    assert!(
        most.0 * 4 <= MAX_CMDS * 3,
        "{} commands ({})",
        most.0,
        most.1
    );
}

#[test]
fn a_radar_refresh_fetches_only_the_frames_it_has_not_got() {
    // P7, by key: ten minutes on, RainViewer's list has moved on by one
    // frame; the map and the frames still listed are kept (moved by the
    // device), so 9 tiles are asked, not 37.
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.wset.places[0].lat = 31_000;
    s.wset.places[0].lon = -97_000;
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    let all = |s: &mut Shell| {
        let mut n = 0;
        while let Some(q) = s.next_ask() {
            assert_eq!(q.ask, Ask::Tile);
            n += 1;
            s.net_answer(true, b"");
        }
        n
    };
    let q = s.next_ask().expect("the frames");
    assert_eq!(q.ask, Ask::Frames);
    s.net_answer(true, b"100 200 300 400");
    assert_eq!(all(&mut s), 1 + 4, "the map's layers, then four frames");
    assert_eq!(s.take_radar_moves(), None, "nothing kept the first time");
    assert!(s.radar_complete());
    // Ten minutes on: the same place.
    s.tick(s.now + 600_001);
    let q = s.next_ask().expect("the frames again");
    assert_eq!(q.ask, Ask::Frames);
    assert!(s.radar_real().is_some(), "still shown while it asks");
    s.net_answer(true, b"200 300 400 500");
    let m = s.take_radar_moves().expect("frames kept");
    assert_eq!(&m[..4], &[1, 2, 3, u8::MAX]);
    assert_eq!(s.radar_have(), 0b0111);
    assert!(
        matches!(s.radar_real(), Some(Some(f)) if f < 3),
        "the frame shown is a kept one: {:?}",
        s.radar_real()
    );
    assert!(!s.radar_complete(), "the newest not in yet");
    let tiles: Vec<Vec<u8>> = core::iter::from_fn(|| {
        let q = s.next_ask()?;
        let l = q.line().to_vec();
        s.net_answer(true, b"");
        Some(l)
    })
    .collect();
    assert_eq!(tiles.len(), 1, "only the new frame");
    assert!(tiles[0].starts_with(b"RPNET RAIN 3 "));
    assert_eq!(s.radar_frames(), 4);
    assert!(s.radar_complete());
    // A frame the device couldn't keep is asked again, alone.
    s.radar_forget(1);
    assert!(!s.radar_complete());
    let again: Vec<Vec<u8>> = core::iter::from_fn(|| {
        let q = s.next_ask()?;
        let l = q.line().to_vec();
        s.net_answer(true, b"");
        Some(l)
    })
    .collect();
    assert_eq!(again.len(), 1);
    assert!(again[0].starts_with(b"RPNET RAIN 1 "));
    assert!(s.radar_complete());
    // Another place: nothing kept.
    s.wset.places[0].lat = 47_606;
    s.tick(s.now + 10);
    let q = s.next_ask().expect("the frames for the new place");
    assert_eq!(q.ask, Ask::Frames);
    s.net_answer(true, b"200 300 400 500");
    assert_eq!(s.take_radar_moves(), None);
    assert_eq!(all(&mut s), 1 + 4, "the map's layers, then four frames");
}

/// R159: a list the relay marks MRMS is the US weather service's: named on
/// the map, and no frame kept from RainViewer passes for one of its own.
#[test]
fn the_weather_service_s_rain_is_named_and_never_mixed_with_rainviewer_s() {
    let mut s = weather(0);
    s.radar_map = true;
    s.radar_n = 2;
    s.radar_times[..2].copy_from_slice(&[1_793_457_000, 1_793_457_600]);
    s.radar_have = 0b11;
    s.radar_refresh = true;
    s.frames_answer(b"MRMS 1793457000 1793457600 1793457720");
    assert!(s.radar_us);
    assert_eq!((s.radar_n, s.radar_have), (3, 0), "all asked for again");
    s.radar_have = 0b111;
    s.radar_refresh = true;
    s.frames_answer(b"MRMS 1793457000 1793457600 1793457840");
    assert_eq!(s.radar_have, 0b011, "the same source's two kept");
    s.frames_answer(b"1793457000 1793457600");
    assert!(!s.radar_us);
}

/// R184 step 2 (R177): two hours of frames (13, RainViewer's whole past
/// list, the newest kept if it lists more); the newest is shown still
/// while the rest come; the loop starts only once all are in; the
/// timeline counts them in, then names the span.
#[test]
fn the_real_radar_holds_its_newest_frame_until_all_thirteen_are_in() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.wset.places[0].lat = 31_000;
    s.wset.places[0].lon = -97_000;
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Frames));
    // Fourteen listed: the oldest dropped.
    let list: Vec<u8> = (0..14u32)
        .map(|k| (1_793_450_000 + 600 * k).to_string())
        .collect::<Vec<_>>()
        .join(" ")
        .into_bytes();
    s.net_answer(true, &list);
    assert_eq!(s.radar_frames(), 13);
    let layers = s.next_ask().expect("the map");
    assert!(layers.line().starts_with(b"RPNET LAYERS "));
    s.net_answer(true, b"");
    // The newest frame (one answer): then it shows, still.
    let q = s.next_ask().expect("a frame");
    assert!(q.line().starts_with(b"RPNET RAIN 12 "));
    s.net_answer(true, b"");
    assert_eq!(s.radar_real(), Some(Some(12)));
    // Composed by the device: then it counts as in.
    s.set_radar_ready(1 << 12);
    let f = drawn(&mut s);
    assert!(
        texts(&f).contains(&b"1 of 13 in".to_vec()),
        "{:?}",
        texts(&f)
    );
    let t = s.now;
    for k in 1..20 {
        assert!(!s.radar_step(t + k * 2000), "held while frames come");
    }
    assert_eq!(s.radar_real(), Some(Some(12)));
    // The rest, newest to oldest.
    let mut order = Vec::new();
    while let Some(q) = s.next_ask() {
        let l = q.line().to_vec();
        order.push(l[11..13].to_vec());
        s.net_answer(true, b"");
    }
    let want: Vec<Vec<u8>> = (0..12)
        .rev()
        .map(|f: u8| format!("{f} ").into_bytes()[..2].to_vec())
        .collect();
    assert_eq!(order, want);
    assert!(s.radar_complete());
    assert!(
        !s.radar_step(t + 50_000),
        "held until the device has composed them"
    );
    s.set_radar_ready(0x1FFF);
    let f = drawn(&mut s);
    assert!(
        texts(&f).contains(&b"past 2 hours".to_vec()),
        "{:?}",
        texts(&f)
    );
    assert!(s.radar_step(t + 60_000), "the loop plays once all are in");
}

#[test]
fn weathers_band_menu_is_every_apps_with_its_own_rows_and_closes_as_theirs() {
    use rp_app::menu::{MORE, Menu};
    // R469: Weather's band has the three dots where every app has them;
    // their menu is the kit's sheet: Refresh, Places, then Settings and
    // About (Station too once one answers).
    let mut s = weather(0);
    assert!(!s.weather_menu);
    tap(&mut s, MORE);
    assert!(s.weather_menu, "the dots open it");
    assert_eq!(
        s.page_layer(),
        None,
        "menus are drawn in 2D, the page off its layer"
    );
    let f = drawn(&mut s);
    for w in [&b"Refresh"[..], b"Places", b"Settings", b"About"] {
        assert!(
            texts(&f).contains(&w.to_vec()),
            "{:?}",
            String::from_utf8_lossy(w)
        );
    }
    assert_eq!(kit_clip(&f), None, "nothing cut");
    // A tap off the sheet closes it and does nothing else (it lies over the
    // page: a reading's chart must not open under it).
    tap(&mut s, Rect::new(40, 500, 4, 4));
    assert!(!s.weather_menu);
    assert_eq!(s.screen(), Screen::Weather);
    assert!(s.chart.is_none());
    // The three dots open it again (R867: the right softkey is Refresh,
    // the menu the dots alone).
    let r = s.rect_of(Target::More);
    tap(&mut s, r);
    assert!(s.weather_menu, "the dots open it");
    let n = s.weather_actions().1;
    assert_eq!(n, 2, "no station: Refresh and Places");
    tap(&mut s, Menu::row(n, 1));
    assert_eq!(s.screen(), Screen::WeatherPlaces, "Places");
    s.go_back();
    s.go_back();
    assert_eq!(s.screen(), Screen::Weather);
    tap(&mut s, MORE);
    tap(&mut s, Menu::row(n, n + 1));
    assert_eq!(s.screen(), Screen::WeatherAbout, "About");
    let f = drawn(&mut s);
    assert!(texts(&f).contains(&b"Weather icons by VClouds".to_vec()));
    assert_eq!(kit_clip(&f), None, "About: nothing cut");
    tap(&mut s, SOFT_LEFT);
    assert_eq!(s.screen(), Screen::Weather, "Back from About");
    // Refresh, its first row.
    tap(&mut s, MORE);
    tap(&mut s, Menu::row(n, 0));
    assert!(!s.weather_menu && s.wants(Ask::Forecast), "Refresh");
    // Another page or Home closes it.
    tap(&mut s, MORE);
    s.set_tab(1);
    assert!(!s.weather_menu, "a page turn closes it");
    tap(&mut s, MORE);
    s.input(Input::Key(Key::Home));
    assert!(!s.weather_menu, "Home closes it");
}

/// The kit's clipped-text checks on a shell frame (R469, R726), as words:
/// a text past what holds it, or one a key drawn after it partly covers.
fn kit_clip(f: &Frame) -> Option<String> {
    rp_app::kit::clipped_text(f)
        .map(|(ink, within, t)| {
            format!(
                "{:?} at {ink:?} past {within:?}",
                String::from_utf8_lossy(t)
            )
        })
        .or_else(|| {
            rp_app::kit::covered_text(f).map(|(ink, key, t)| {
                format!(
                    "{:?} at {ink:?} under a key at {key:?}",
                    String::from_utf8_lossy(t)
                )
            })
        })
}

#[test]
fn a_word_a_key_partly_covers_fails_and_the_keys_own_word_passes() {
    // R726 (the photo, kit os-0020) ran under its FIND key.
    let key = Rect::new(300, 200, 132, 34);
    let mut f = Frame::new();
    f.text(
        20,
        222,
        &FONT,
        0xFFFF_FFFF,
        b"2 devices found: tap one above to pair them now please",
    );
    f.push(Cmd::Panel {
        r: key,
        art: &crate::panel_art::KEY,
        cut: 0,
        left: 0,
    });
    let (_, at, t) = rp_app::kit::covered_text(&f).expect("under the key");
    assert_eq!((at, &t[..2]), (key, &b"2 "[..]));
    // the key's own word, drawn on it: whole inside, passes; a word
    // beside it passes
    let mut f = Frame::new();
    f.text(20, 222, &FONT, 0xFFFF_FFFF, b"Find");
    f.push(Cmd::Panel {
        r: key,
        art: &crate::panel_art::KEY,
        cut: 0,
        left: 0,
    });
    f.text(340, 222, &FONT, 0xFFFF_FFFF, b"FIND");
    assert!(rp_app::kit::covered_text(&f).is_none());
    // a menu (taller than a key) over words is a layer, not a key
    let mut f = Frame::new();
    f.text(20, 222, &FONT, 0xFFFF_FFFF, b"Under a menu");
    f.push(Cmd::Panel {
        r: Rect::new(60, 150, 300, 200),
        art: &crate::panel_art::KEY,
        cut: 0,
        left: 0,
    });
    assert!(rp_app::kit::covered_text(&f).is_none());
    // a layer's own keys over words the layer already hides (R778: the
    // volume sheet's - over Today's line): hidden, not cut; a word beside
    // the layer, under its key, still is
    let mut f = Frame::new();
    f.text(31, 100, &FONT, 0xFFFF_FFFF, b"Now playing");
    f.text(
        300,
        300,
        &FONT,
        0xFFFF_FFFF,
        b"beside the sheet, long enough",
    );
    f.push(Cmd::Panel {
        r: Rect::new(8, 40, 464, 226),
        art: &crate::panel_art::KEY,
        cut: 0,
        left: 0,
    });
    f.push(Cmd::Panel {
        r: Rect::new(20, 88, 54, 44),
        art: &crate::panel_art::KEY,
        cut: 0,
        left: 0,
    });
    assert!(rp_app::kit::covered_text(&f).is_none());
    f.push(Cmd::Panel {
        r: Rect::new(420, 280, 54, 44),
        art: &crate::panel_art::KEY,
        cut: 0,
        left: 0,
    });
    assert!(rp_app::kit::covered_text(&f).is_some());
}

#[test]
fn the_place_arrow_opens_the_menu_whatever_the_name() {
    // The run, 2026-12-03: with the arrow sat past the fixed 200 px button
    // and did nothing. The tap area follows the drawn name and arrow, for
    // any name, never under the dots.
    for name in [
        "Ely",
        "Harborview Hill Station",
        "Llanfairpwllgwyngyll Station West",
    ] {
        let mut s = weather(0);
        s.wx.place = rp_weather::Name::new(name);
        drawn(&mut s);
        let mx = s.place_mark_x();
        let arrow = Rect::new(mx, weather_app::PLACE_BTN.y + 4, 8, 20);
        tap(&mut s, arrow);
        assert!(s.place_menu, "{name}: the arrow at x {mx}");
        let r = s.rect_of(Target::PlaceMenu);
        assert!(r.right() <= rp_app::menu::MORE.x, "{name}: {r:?}");
        assert!(r.right() >= mx + 8 + 16, "{name}: room past the arrow");
    }
}

#[test]
fn the_place_menu_closes_on_a_tap_outside_home_and_any_screen_or_page_change() {
    // Left open, the place menu kept the page off its layer and stayed
    // drawn behind Today and the app (run, 2026-10-31; emu-today-steps
    // shot 09). Every way out closes it, and the layer takes the page
    // back.
    let open = |s: &mut Shell| {
        tap(s, weather_app::PLACE_BTN);
        assert!(s.place_menu, "opened");
    };
    let mut s = weather(0);
    s.use_planes(true);
    open(&mut s);
    assert_eq!(
        s.layer_tab(),
        None,
        "the page off its layer while it is open"
    );
    tap(&mut s, Rect::new(380, 380, 40, 40));
    assert!(!s.place_menu, "a tap outside closes it");
    assert_eq!(s.layer_tab(), Some(0), "the page back on its layer");
    assert_eq!(s.screen(), Screen::Weather);
    open(&mut s);
    s.input(Input::Key(Key::Home));
    assert!(!s.place_menu, "Home closes it");
    tap(&mut s, HERO);
    assert!(!s.place_menu && s.screen() == Screen::Weather);
    open(&mut s);
    s.set_tab(1);
    assert!(!s.place_menu, "a page turn closes it");
    open(&mut s);
    s.open(Screen::WeatherSettings);
    assert!(!s.place_menu, "another screen closes it");
    // Picking a place still works.
    s.open_weather();
    open(&mut s);
    tap(&mut s, Shell::place_item(0));
    assert!(!s.place_menu);
}

#[test]
fn a_pressed_button_is_solid_under_its_label() {
    // 2026-10-31: a see-through press; the user picked solid slate
    // (docs/design/mockups/pressed-look-choices.png). Held, a button draws
    // an opaque fill before its label, and nothing see-through over it; the
    // weather card still darkens.
    let mut s = weather(0);
    let r = weather_app::tab_rect(1);
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    s.input(Input::PenDown { x, y });
    let f = drawn(&mut s);
    let cmds: Vec<&Cmd> = f.cmds().collect();
    let fill = cmds
        .iter()
        .position(|c| matches!(c, Cmd::Tint { r: fr, color } if *fr == r && color >> 24 == 0xFF))
        .expect("a solid fill over the pressed tab");
    let label = cmds
        .iter()
        .rposition(|c| matches!(c, Cmd::Text { x: tx, .. } if *tx >= r.x && *tx < r.x + r.w))
        .expect("the tab's label");
    assert!(fill < label, "the fill under the label");
    assert!(
        !cmds[fill + 1..]
            .iter()
            .any(|c| matches!(c, Cmd::Fill { r: fr, color } | Cmd::Tint { r: fr, color } if *fr == r && color >> 24 != 0xFF)),
        "nothing see-through over it"
    );
}

#[test]
fn every_day_and_every_hour_shows_its_chance_of_rain() {
    // 2026-10-31 (the third time): rows without a percentage look
    // broken. Every 10 Day row and every Hourly cell shows one, 0% too.
    let mut s = weather(2);
    for d in &mut s.wx.days {
        d.precip = 0;
    }
    s.dirty(Rect::new(0, 0, W, H));
    let f = drawn(&mut s);
    let zeros = texts(&f).iter().filter(|t| t.as_slice() == b"0%").count();
    assert_eq!(zeros, rp_weather::DAYS, "a 0% on each 10 Day row");
    let mut s = weather(1);
    for h in &mut s.wx.hours {
        h.precip = 0;
    }
    s.use_planes(true);
    let mut seen = 0;
    let rows = picture_rows(1);
    let mut top = 0;
    while top < rows {
        let n = 100.min(rows - top);
        let mut f = Frame::new();
        s.page_band(1, &mut f, top, n);
        seen += texts(&f).iter().filter(|t| t.as_slice() == b"0%").count();
        top += n;
    }
    assert!(
        seen >= rp_weather::HOURS,
        "a 0% in each hour's cell: {seen}"
    );
}

#[test]
fn the_weather_app_has_no_ok_in_its_title_bar() {
    // The ruling, 2026-10-31 (R162): back and Home do its job.
    for screen in [
        Screen::Weather,
        Screen::WeatherSettings,
        Screen::WeatherPlaces,
        Screen::WeatherFrom,
    ] {
        let mut s = weather(0);
        if screen != Screen::Weather {
            s.open(screen);
        }
        let f = drawn(&mut s);
        assert!(
            !texts(&f).iter().any(|t| t.as_slice() == b"ok"),
            "{screen:?}"
        );
        assert_ne!(
            s.hit(OK_BOX.x + 20, OK_BOX.y + 14),
            Some(Target::Ok),
            "{screen:?}"
        );
    }
}

#[test]
fn light_and_dark_change_every_screen_and_auto_follows_the_sun() {
    // R160: the settings' Light and Dark changed nothing. Light turns the
    // neutral colours (glass, text) to their light twins and keeps accents;
    // Auto is light between sunrise and sunset.
    use rp_weather::settings::Appearance;
    let text_colors = |s: &mut Shell| -> Vec<Argb> {
        drawn(s)
            .cmds()
            .filter_map(|c| match c {
                Cmd::Text { color, .. } => Some(*color),
                _ => None,
            })
            .collect()
    };
    let mut s = weather(0);
    s.wset.appearance = Appearance::Dark;
    s.dirty(Rect::new(0, 0, W, H));
    let dark = text_colors(&mut s);
    s.wset.appearance = Appearance::Light;
    s.dirty(Rect::new(0, 0, W, H));
    let light = text_colors(&mut s);
    assert!(dark.contains(&TEXT) && !light.contains(&TEXT));
    assert!(
        light.contains(&light_text(TEXT)),
        "the words mirrored darker than the glass (R1010)"
    );
    assert_eq!(light_twin(FOCUS), FOCUS, "an accent keeps its colour");
    // Mirrored short of white (run, 2026-11-01: too bright): the glass a
    // light grey, the text near black.
    let glass = light_twin(GLASS_LEFT);
    assert!(
        (glass & 0xFF) <= 196 && (glass & 0xFF) >= 176,
        "{glass:08X}"
    );
    assert!(light_twin(TEXT) & 0xFF <= 16);
    // Auto: by the sun at the place shown, and a change redraws it all.
    s.wset.appearance = Appearance::Auto;
    let (rise, set) = s.wx.sun;
    let t = |m: u16| Time {
        hour: (m / 60) as u8,
        minute: (m % 60) as u8,
        ..s.time
    };
    let (day, night) = (t(rise + 60), t(set + 60));
    s.set_time(day);
    assert!(s.light() && !s.night());
    drawn(&mut s);
    s.set_time(night);
    assert!(!s.light() && s.night());
    // The day/night clock is the look's whatever the setting (L3): a
    // fixed look doesn't move night.
    s.wset.appearance = Appearance::Light;
    assert!(s.light() && s.night());
    s.wset.appearance = Appearance::Auto;
    assert!(drawn(&mut s).dirty().contains(&Rect::new(0, 0, W, H)));
}

#[test]
fn the_cards_settings_name_the_pack_and_place_from_the_start() {
    // R153's settings half: the record the relay keeps, read from the card
    // at start, so the chosen pack is known before any picture is made; a
    // damaged one gives the defaults.
    let mut s = shell(true);
    let mut set = s.wset;
    set.pack = 2;
    let rec = rp_weather::store::encode(&set);
    s.settings_from_card(&rec);
    assert_eq!(s.icon_pack(), 2);
    let mut bad = rec;
    bad[10] ^= 0xFF;
    s.settings_from_card(&bad);
    assert_eq!(s.icon_pack(), 0, "a damaged record: the defaults");
}

#[test]
fn with_a_station_now_shows_its_live_readings_and_what_matters_now() {
    // N1 and N2 (docs/design/station-everywhere.md): the big temperature
    // and the fields are the station's, marked live.
    let storm: &[u8] = br#"{"current_conditions": {"time": 1761900000,
      "air_temperature": 20.0, "feels_like": 19.5, "relative_humidity": 61, "dew_point": 12.2,
      "wind_avg": 12.9, "wind_gust": 33.8, "wind_direction": 315, "uv": 3,
      "sea_level_pressure": 1016.4, "pressure_trend": "rising",
      "lightning_strike_count_last_3hr": 4, "lightning_strike_last_distance": 10}}"#;
    let mut s = weather(0);
    let before = texts(&drawn(&mut s));
    assert!(!before.iter().any(|t| t.as_slice() == b" LIVE"));
    s.set_station_from_tempest(storm);
    s.dirty(Rect::new(0, 0, W, H));
    let f = drawn(&mut s);
    assert!(!f.overflowed(), "{} commands", f.cmds().count());
    let t = texts(&f);
    let has = |b: &[u8]| t.iter().any(|x| x.as_slice() == b);
    assert!(has(b" LIVE"));
    assert!(has(b"68;"), "the station's 20.0 C as 68 F: {t:?}");
    // (R157: the gusts are the wind dial's second line, 33.8 km/h as mph)
    assert!(has(b"LIGHTNING") && has(b"WIND NW") && has(b"PRESSURE"));
    assert!(has(b"to 21"), "{t:?}");
    // Stale (an hour old): the forecast's again.
    s.now = s.station_at.wrapping_add(61 * 60_000);
    s.dirty(Rect::new(0, 0, W, H));
    assert!(
        !texts(&drawn(&mut s))
            .iter()
            .any(|x| x.as_slice() == b" LIVE")
    );
}

#[test]
fn a_reading_opens_its_chart_the_marker_scrubs_and_the_sheet_closes() {
    // N3, N4 (docs/design/station-everywhere.md): the wind card opens the
    // wind's chart, the station's day joined to the forecast at now; the
    // D-pad and a finger move the marker; up changes the reading; Close, a
    // tap above and a pull down shut it.
    let now: &[u8] = br#"{"current_conditions": {"time": 1761900000,
      "air_temperature": 20.0, "relative_humidity": 61, "wind_avg": 12.9,
      "sea_level_pressure": 1016.4, "pressure_trend": "rising"}}"#;
    let mut s = weather(0);
    s.set_station_from_tempest(now);
    // A day of half-hour rows, as Tempest's observations answer.
    let rows: Vec<String> = (0..48)
        .map(|i| {
            format!(
                "[{},0.5,{}.0,6.0,315,3,{}.0,{}.0,60]",
                1_761_900_000 - (47 - i) * 1800,
                1 + i % 5,
                990 + i / 8,
                10 + i / 4
            )
        })
        .collect();
    let json = format!("{{\"obs\":[{}]}}", rows.join(","));
    s.history = rp_weather::tempest::history(json.as_bytes());
    assert!(s.history.is_some());
    drawn(&mut s);
    assert!(s.reading_shown(1));
    let r = s.now_reading_rect(1);
    tap(&mut s, r);
    assert_eq!(s.chart.map(|c| c.reading), Some(chart::Reading::Wind));
    assert_eq!(s.softkeys(), ("Close", "2 days"));
    let f = drawn(&mut s);
    assert!(!f.overflowed(), "{} commands", f.cmds().count());
    let t = texts(&f);
    let has = |t: &[Vec<u8>], b: &[u8]| t.iter().any(|x| x.as_slice() == b);
    assert!(has(&t, b"WIND") && has(&t, b"NOW, YOUR STATION"), "{t:?}");
    // The line is painted into the chart's own picture, Hourly's left be.
    let (gw, gh) = chart::CHART_PIC;
    let mut px = vec![0u32; usize::from(gw) * usize::from(gh)];
    s.paint_chart_pic(&mut px);
    assert!(px.iter().filter(|p| **p >> 24 > 0x80).count() > 400);
    let hourly = s.graph_key();
    assert!(s.chart_pic_key().is_some());
    let c = s.chart.take();
    assert_eq!(s.graph_key(), hourly, "Hourly's key apart from the chart");
    assert!(s.chart_pic_key().is_none());
    s.chart = c;
    // The D-pad: right into the forecast, left back into the station's.
    s.input(Input::Key(Key::Right));
    assert_eq!(s.chart.map(|c| c.at), Some(1));
    assert!(has(&texts(&drawn(&mut s)), b"THE FORECAST"));
    for _ in 0..3 {
        s.input(Input::Key(Key::Left));
    }
    assert_eq!(s.chart.map(|c| c.at), Some(-2));
    assert!(has(&texts(&drawn(&mut s)), b"YOUR STATION MEASURED"));
    // A finger at the line's left end: twelve hours ago.
    let (x, y) = (17 + 10, chart::SHEET.y + 156 + 80);
    s.input(Input::PenDown { x, y });
    s.input(Input::PenMove { x: x + 1, y });
    s.input(Input::PenUp { x: x + 1, y });
    assert_eq!(s.chart.map(|c| c.at), Some(-24));
    // Up: the next reading round (temperature); the right softkey: 2 days.
    s.input(Input::Key(Key::Up));
    assert_eq!(s.chart.map(|c| c.reading), Some(chart::Reading::Temp));
    soft_right(&mut s);
    assert_eq!(s.chart.map(|c| c.span), Some(1));
    assert!(!drawn(&mut s).overflowed());
    // Close; then a tap above the sheet; then a pull down from its top.
    tap(&mut s, SOFT_LEFT);
    assert!(s.chart.is_none());
    assert_eq!(s.screen(), Screen::Weather);
    let r = s.now_reading_rect(0);
    tap(&mut s, r);
    assert!(s.chart.is_some());
    s.input(Input::PenDown { x: 240, y: 120 });
    s.input(Input::PenUp { x: 240, y: 120 });
    assert!(s.chart.is_none());
    let r = s.now_reading_rect(2);
    tap(&mut s, r);
    assert_eq!(s.chart.map(|c| c.reading), Some(chart::Reading::Pressure));
    let y0 = chart::SHEET.y + 20;
    s.input(Input::PenDown { x: 100, y: y0 });
    s.input(Input::PenMove { x: 100, y: y0 + 50 });
    s.input(Input::PenUp { x: 100, y: y0 + 50 });
    assert!(s.chart.is_none());
    // The Station screen's tiles open it too.
    s.open(Screen::Station);
    drawn(&mut s);
    tap(&mut s, station::reading_rect(1));
    assert_eq!(s.chart.map(|c| c.reading), Some(chart::Reading::Wind));
    assert!(!drawn(&mut s).overflowed());
}

#[test]
fn the_sky_asks_for_no_step_where_today_is_not_drawn() {
    // R1192: the step is never taken there, so asking for it kept the loop
    // awake as long as the clock was up.
    let mut s = shell(false);
    drawn(&mut s);
    s.set_battery(Battery {
        mv: 3_800,
        docked: false,
        level: 64,
    });
    s.preview_sky(true);
    s.input(Input::Key(Key::Down));
    let t = s.now + IDLE_BATTERY_MS + 10;
    assert!(s.sky_due_in(s.now).is_some(), "moving on Today");
    s.tick(t);
    assert!(s.on_standby());
    drawn(&mut s);
    assert_eq!(s.sky_due_in(t + 60_000), None, "still behind the clock");
    // awake again, it moves on
    s.input(Input::PenDown { x: 20, y: 620 });
    s.input(Input::PenUp { x: 20, y: 620 });
    assert!(!s.on_standby());
    drawn(&mut s);
    assert!(s.sky_due_in(s.now).is_some(), "moving again");
    // nor under the PIN's page, drawn in Today's place
    s.lock_up(lock::Mode::New);
    drawn(&mut s);
    let t = s.now + 1_000;
    assert_eq!(s.sky_due_in(t), None, "still behind the PIN's page");
    assert_eq!(s.tick(t), Action::Nothing, "no frame for it");
}

#[test]
fn the_sky_moves_only_with_a_real_forecast_at_its_own_pace() {
    // W6: rain falls through drifting cloud behind Today's picture; the
    // sample forecast keeps it still (nothing pretends).
    let mut s = shell(false);
    drawn(&mut s);
    let mut wx = s.wx;
    wx.now.sky.wmo = 63;
    s.set_forecast(wx);
    drawn(&mut s);
    assert!(!s.sky_live(), "the sample forecast: still");
    assert_eq!(s.tick(1000), Action::Nothing);
    s.preview_sky(true);
    assert!(s.sky_live());
    drawn(&mut s);
    assert_eq!(s.tick(2000), Action::Redraw);
    let f = drawn(&mut s);
    assert!(
        f.dirty()
            .iter()
            .all(|d| sky::AREA.intersect(d) == *d || *d == sky::AREA)
    );
    let runs = f
        .cmds()
        .filter(|c| matches!(c, Cmd::Text { font, .. } if core::ptr::eq(*font, &sky::SKY)))
        .count();
    assert!(runs >= 10, "{runs} runs of the sky's glyphs");
    // Not again before its step; then again.
    assert_eq!(s.tick(2000 + sky::STEP_MS - 1), Action::Nothing);
    assert_eq!(s.tick(2000 + sky::STEP_MS), Action::Redraw);
    // R777: on its own grid. A loop that comes 3 ms late every time still
    // gets 30 steps a second (from `now` each step came 3 ms later, 27 a
    // second: os-0030's 29.4 fps), and one held a second starts the grid
    // again instead of catching up in a burst.
    let mut steps = 0;
    let mut t = 2000 + sky::STEP_MS;
    let end = t + 3000;
    while t < end {
        t += 1;
        if s.sky_due_in(t) == Some(1) && s.tick(t + 3) == Action::Redraw {
            steps += 1;
            t += 3;
        }
    }
    assert!(
        (89..=91).contains(&steps),
        "{steps} steps in 3 s, 3 ms late each"
    );
    assert_eq!(s.tick(t + 1000), Action::Redraw);
    assert_eq!(
        s.tick(t + 1001),
        Action::Nothing,
        "no burst after a held loop"
    );
    // Off the Today screen: still.
    tap(&mut s, HERO);
    assert!(!s.sky_live());
}

#[test]
fn reveal_glides_the_page_down_as_the_window_grows() {
    // R470, the user on the X51v 2026-12-03: one motion, from rest to
    // rest, ending as the window does.
    use weather_app::{HEAD, LIFT, PAGE};
    let mut s = shell(false);
    s.set_motion(weather_app::Motion::Reveal);
    s.tick(1_000);
    drawn(&mut s);
    tap(&mut s, HERO);
    let title = |s: &mut Shell| {
        let f = drawn(s);
        f.cmds()
            .find_map(|c| match *c {
                rp_draw::Cmd::Text { baseline, text, .. }
                    if baseline > TITLE.h && f.text_of(text) == b"Weather" =>
                {
                    Some(i32::from(baseline))
                }
                _ => None,
            })
            .unwrap_or(-1)
    };
    assert_eq!(s.lift(), LIFT, "the big panel where the card was");
    let mut last = LIFT;
    let mut moved = 0;
    for k in 1..=30u32 {
        s.tick(1_000 + k * weather_app::ANIM_MS / 30);
        let l = s.lift();
        assert!(l <= last, "only down, at {k}");
        if k == 1 {
            assert!(LIFT - l <= 2, "from rest: {l}");
        }
        if s.reveal().is_some() && l < last {
            moved += 1;
        }
        last = l;
        let f = drawn(&mut s);
        assert!(!f.overflowed());
        // Nothing of the band over the title bar.
        for (c, clip) in f.cmds_clipped() {
            if let rp_draw::Cmd::HGradient { r, .. } = *c
                && r.y < HEAD.y
                && r.y + r.h > TITLE.h
            {
                assert!(clip.y >= TITLE.h, "at {k}: {r:?} in {clip:?}");
            }
        }
    }
    assert!(moved > 20, "it glides while the window grows: {moved}");
    assert_eq!(s.lift(), 0);
    assert!(!s.animating());
    assert_eq!(title(&mut s), i32::from(HEAD.y) + 37, "in place");
    assert_eq!(s.page_area(), PAGE);
}

#[test]
fn reveal_starts_from_rest() {
    // The 60 fps video (2026-11-01): the window's foot dropped ~38 px
    // in the first refresh. From rest now: a few px in the first two
    // refreshes, every refresh's step no more than twice the mean.
    let mut s = shell(false);
    s.use_planes(true);
    s.tick(1000);
    drawn(&mut s);
    tap(&mut s, HERO);
    let foot = |s: &Shell| s.reveal_window().map(|r| i32::from(r.y + r.h));
    // It starts as Today's card, its big panel where the card was (R470:
    // gliding down as the window grows).
    assert_eq!(s.reveal_window(), Some(HERO));
    assert_eq!(HERO.y + s.lift(), weather_app::PANEL_Y);
    let start = foot(&s).expect("revealing");
    s.tick(1017);
    let one = foot(&s).expect("revealing");
    s.tick(1034);
    let two = foot(&s).expect("revealing");
    assert!(one - start <= 3 && two - start <= 8, "{start} {one} {two}");
    let mean = (i32::from(H) - start) * 17 / weather_app::ANIM_MS as i32;
    let mut last = start;
    for k in 1..32 {
        s.tick(1000 + k * 17);
        let Some(f) = foot(&s) else { break };
        assert!(
            f - last <= mean * 2,
            "refresh {k}: {last} to {f}, mean {mean}"
        );
        last = f;
    }
}

#[test]
fn the_sky_test_cycles_through_the_weathers_and_back() {
    // 2026-11-01: a way to see rain, snow and a storm on demand.
    let mut s = shell(true);
    drawn(&mut s);
    assert!(!s.sky_live(), "the sample forecast: still");
    let pick = |s: &mut Shell| {
        s.open_place(rp_app::system::Place::Tool(rp_app::system::TOOL_SKY));
        s.notice()
    };
    assert_eq!(pick(&mut s), Some("Sky test: rain"));
    assert!(s.sky_live() && weather_of_test(&s) == 63);
    // The hero's big picture is asked for whatever sky it draws (R207:
    // the test's was not, and the hero fell back to a card's), within
    // the store's two big slots.
    let big_wanted = |s: &Shell| {
        let w = s.wanted();
        let id = usize::from(rp_weather::Icon::of(s.sky_now()).id() - 1);
        assert!(w.has(Size::Hero, id), "the hero's picture not asked for");
        assert!(w.0[Size::Hero.at()].count_ones() <= 2);
    };
    big_wanted(&s);
    for want in [
        "Sky test: heavy rain",
        "Sky test: snow",
        "Sky test: storm",
        "Sky test: cloudy",
    ] {
        assert_eq!(pick(&mut s), Some(want));
        assert!(!drawn(&mut s).overflowed());
        big_wanted(&s);
    }
    assert_eq!(pick(&mut s), Some("Sky: the forecast's"));
    assert!(!s.sky_live());
    // Every menu row fits above the softkeys.
    let last = Shell::menu_entry(s.menu_len() - 1);
    assert!(last.y + last.h <= H - 40);
}

/// R183: the hero's words name the sky drawn behind them: with the sky
/// test's rain on, never the forecast's "Cloudy" over falling rain.
#[test]
fn the_heros_words_name_the_sky_drawn() {
    let mut s = shell(true);
    let mut wx = s.wx;
    wx.now.sky.wmo = 3;
    wx.now.sky.cover = 60;
    s.set_forecast(wx);
    let t = texts(&drawn(&mut s));
    assert!(t.contains(&b"Cloudy".to_vec()), "{t:?}");
    s.open_place(rp_app::system::Place::Tool(rp_app::system::TOOL_SKY));
    assert_eq!(weather_of_test(&s), 63, "the sky test's rain");
    let t = texts(&drawn(&mut s));
    let words = rp_weather::Icon::of(s.sky_now())
        .words()
        .as_bytes()
        .to_vec();
    assert!(t.contains(&words), "the rain named: {t:?}");
    assert!(
        !t.contains(&b"Cloudy".to_vec()),
        "never Cloudy over the rain: {t:?}"
    );
}

/// R183's class: the sky's weather changing between steps (here straight
/// in the forecast, as a path that skips the full redraw would) redraws
/// the whole card once, so no streak of the old rain stays on a dry step.
#[test]
fn a_change_of_the_skys_weather_redraws_the_whole_card_once() {
    let mut s = shell(false);
    let mut wx = s.wx;
    wx.now.sky.wmo = 63;
    s.set_forecast(wx);
    s.preview_sky(true);
    drawn(&mut s);
    assert_eq!(s.tick(2000), Action::Redraw);
    drawn(&mut s);
    // Dry now, with no full redraw asked.
    s.wx.now.sky.wmo = 3;
    let mut t = 2000;
    let mut whole = false;
    for _ in 0..8 {
        t += sky::STEP_MS;
        if s.tick(t) == Action::Redraw {
            whole |= drawn(&mut s).dirty().contains(&sky::AREA);
            break;
        }
    }
    assert!(
        whole,
        "the first step after the change redraws the whole card"
    );
}

fn weather_of_test(s: &Shell) -> u8 {
    s.sky_now().wmo
}

#[test]
fn every_station_field_opens_its_own_chart() {
    // 2026-11-01 Every tile on the Station screen, every card and strip item
    // on Now, opens its reading's chart, each drawn within the frame.
    use chart::Reading as R;
    let storm: &[u8] = br#"{"current_conditions": {"time": 1761900000,
      "air_temperature": 20.0, "relative_humidity": 61, "dew_point": 12.2, "wind_avg": 12.9,
      "wind_gust": 33.8, "sea_level_pressure": 1016.4, "pressure_trend": "rising", "uv": 6,
      "solar_radiation": 420, "precip_accum_local_day": 3.0,
      "lightning_strike_count_last_3hr": 4, "lightning_strike_last_distance": 10}}"#;
    let mut s = weather(0);
    s.set_station_from_tempest(storm);
    let rows: Vec<String> = (0..48)
        .map(|i| {
            format!(
                "[{},0.5,2.0,6.0,315,60,990.0,18.0,70,9000,{}.5,{},{}.{},0,8,{}]",
                1_761_900_000 - (47 - i) * 1800,
                i % 7,
                100 + i * 9,
                i % 3,
                i % 9,
                i % 4
            )
        })
        .collect();
    s.history =
        rp_weather::tempest::history(format!("{{\"obs\":[{}]}}", rows.join(",")).as_bytes());
    let h = s.history.expect("a history");
    assert_eq!(h.s[47].uv, Some(55), "UV 5.5 in tenths");
    assert_eq!(h.s[47].strikes, Some(3));
    assert_eq!(h.s[47].solar, Some(523));
    assert_eq!(h.s[47].rain, Some(22), "2.2 mm in tenths");
    drawn(&mut s);
    let mut seen = Vec::new();
    for i in 0..8u8 {
        if !s.reading_shown(i) {
            continue;
        }
        let r = s.now_reading_rect(i);
        tap(&mut s, r);
        let got = s
            .chart
            .map(|c| c.reading)
            .unwrap_or_else(|| panic!("slot {i}: no chart"));
        assert_eq!(got, s.reading_of(i));
        assert!(!drawn(&mut s).overflowed());
        seen.push(got);
        s.close_chart();
        drawn(&mut s);
    }
    assert_eq!(
        seen.len(),
        8,
        "the panel, three dials, four readings: {seen:?}"
    );
    assert!(seen.contains(&R::Sun) && seen.contains(&R::Lightning) && seen.contains(&R::Uv));
    s.open(Screen::Station);
    drawn(&mut s);
    let mut seen = Vec::new();
    for i in 0..7u8 {
        assert!(s.reading_shown(i));
        tap(&mut s, station::reading_rect(i));
        let got = s.chart.map(|c| c.reading).expect("a chart");
        // Every reading has a value somewhere on its chart.
        assert!(
            (-24..=24).any(|o| s.chart_value(got, o).is_some()),
            "{got:?}"
        );
        let (gw, gh) = chart::CHART_PIC;
        let mut px = vec![0u32; usize::from(gw) * usize::from(gh)];
        s.paint_chart_pic(&mut px);
        assert!(px.iter().any(|p| p >> 24 > 0x80), "{got:?} painted");
        seen.push(got);
        s.close_chart();
    }
    assert_eq!(
        seen,
        [
            R::Temp,
            R::Wind,
            R::Pressure,
            R::Uv,
            R::Rain,
            R::Lightning,
            R::Sun
        ]
    );
}

#[test]
fn todays_card_and_the_now_panel_are_one_card() {
    // The 60 fps video (2026-11-01): Reveal's first refresh jumped from
    // Today's lines to the app's. Every text the Today card draws, the Now
    // panel draws at the same offset from its own top (Reveal reads the app
    // 28 rows lower, so the first refresh is the same picture), with the
    // station's temperature on both (S3).
    let storm: &[u8] = br#"{"current_conditions": {"time": 1761900000,
      "air_temperature": 25.6, "feels_like": 26.0, "relative_humidity": 61}}"#;
    let card_texts = |f: &Frame, top: u16| -> Vec<(u16, i32, Vec<u8>)> {
        f.cmds()
            .filter_map(|c| match *c {
                Cmd::Text {
                    x, baseline, text, ..
                } if (top..top + 196).contains(&baseline) && x < 470 => Some((
                    x,
                    i32::from(baseline) - i32::from(top),
                    f.text_of(text).to_vec(),
                )),
                _ => None,
            })
            .collect()
    };
    let mut s = shell(false);
    s.set_station_from_tempest(storm);
    s.dirty(Rect::new(0, 0, W, H));
    // The same offsets; Reveal reads the app so the panel is where the card
    // is (R469: the band put the panel under it), so nothing moves in the
    // first refresh.
    assert_eq!(HERO, Rect::new(16, 80, 448, 206));
    let today = card_texts(&drawn(&mut s), 80);
    assert!(
        today.iter().any(|t| t.2 == b"78;"),
        "the station's 25.6 C: {today:?}"
    );
    let mut s2 = weather(0);
    s2.set_station_from_tempest(storm);
    s2.dirty(Rect::new(0, 0, W, H));
    let panel = card_texts(&drawn(&mut s2), weather_app::PANEL_Y);
    for t in &today {
        assert!(
            panel.contains(t),
            "{t:?} not on the panel at the same place: {panel:?}"
        );
    }
}

#[test]
fn clouds_move_a_whole_pixel_at_an_even_pace() {
    for small in [false, true] {
        clouds_move_evenly(small);
    }
}

/// R1274: a storm lights a whole large cloud, its underside too, and one
/// that isn't on the card is never the one struck.
#[test]
fn a_storm_lights_a_large_cloud_from_within() {
    let mut s = shell(false);
    let mut wx = s.wx;
    wx.now.sky.wmo = 95;
    wx.now.sky.cover = 90;
    s.set_forecast(wx);
    s.preview_sky(true);
    let (mut lit, mut now) = (0, 0);
    for _ in 0..900 {
        now += sky::STEP_MS;
        s.tick(now);
        let f = drawn(&mut s);
        let inks: Vec<(u8, Argb)> = f
            .cmds()
            .filter_map(|c| match c {
                Cmd::Text {
                    font, color, text, ..
                } if sky::is_clouds(font) => Some((f.text_of(*text)[0], *color)),
                _ => None,
            })
            .collect();
        // (a cover's glyph is one of the first four, its light's the next)
        let struck = inks
            .chunks(2)
            .filter(|p| p[0].0 < p[1].0 && p[0].1 == p[1].1)
            .count();
        assert!(struck <= 1);
        lit += struck;
    }
    // 30 s: five or six flashes of 140 ms
    assert!((15..=35).contains(&lit), "{lit} steps lit");
}

fn clouds_move_evenly(small: bool) {
    // The runs (2026-11-01): by the clock, under a pixel a step, the clouds
    // stood and hopped; a pixel every step, they raced. Now each cloud
    // moves at most 1 px a step, one step in four in a breeze.
    let mut s = shell(false);
    s.wset.small_clouds = small;
    let mut wx = s.wx;
    wx.now.sky.wmo = 3;
    wx.now.sky.cover = 90;
    wx.now.sky.wind = 80;
    s.set_forecast(wx);
    s.preview_sky(true);
    let puffs = |s: &mut Shell| -> Vec<(u16, u16)> {
        let f = drawn(s);
        let mut at: Vec<_> = f
            .cmds()
            .filter_map(|c| match *c {
                Cmd::Text {
                    x, baseline, font, ..
                } if sky::is_clouds(font) => Some((baseline, x)),
                _ => None,
            })
            .collect();
        // (a large one's shade and its light lie on each other)
        at.dedup();
        at
    };
    let mut now = 1000;
    s.tick(now);
    let mut last = puffs(&mut s);
    let (mut pairs, mut moves) = (0, 0);
    for _ in 0..240 {
        now += sky::STEP_MS;
        s.tick(now);
        let next = puffs(&mut s);
        assert!((2..=3).contains(&next.len()), "{} clouds", next.len());
        for &(y, x) in &next {
            let near = last
                .iter()
                .filter(|p| p.0 == y)
                .map(|p| (i32::from(x) - i32::from(p.1)).abs())
                .min();
            if let Some(d) = near.filter(|&d| d <= 3) {
                assert!(d <= 1, "a cloud at y {y} moved {d} px in a step");
                pairs += 1;
                moves += usize::from(d == 1);
            }
        }
        last = next;
    }
    let share = moves as f64 / pairs as f64;
    // (a large one, up to half as fast again)
    let even = if small { 0.2..0.3 } else { 0.2..0.4 };
    assert!(
        pairs > 400 && even.contains(&share),
        "{moves} of {pairs} moved"
    );
}

/// L1's build check (R442, ui.md "Light and dark", decided 2026-11-30):
/// every word every screen draws reads, in both looks, on what is really
/// behind it. Rule 0: the proposal was a hand-kept role table, a light and
/// a dark value per role, and a check refusing raw colours; the shell
/// instead maps every colour of every frame through one function
/// (`look_color`: neutrals mirrored, accents given computed twins), so no
/// screen can be forgotten in one look by construction, and a hand table
/// would only add a second place to drift. What the table's check was for,
/// a word unreadable in one look, is checked here on the pixels: the frame
/// drawn by the CPU renderer without its words, over the darkest and the
/// lightest wallpaper pixel (black and white, so any wallpaper), and each
/// word's ink box held to WCAG AA (4.5:1; 3:1 for large type, 24 px lines
/// and up) on nine in ten of the pixels behind it (the rest are the edges
/// of rims and rings its box grazes). It replaced the light look's own
/// test (the pick A, 2026-11-01), which held every word to the frosted
/// glass alone: wrong for a word on a lit switch, blind to the dark look.
/// Every word of `s`'s screen in both looks held to WCAG AA on the pixels
/// behind it ([`every_word_reads_in_both_looks`]'s check, shared with the
/// desktops' tests, R1010): each word below it named in `bad`, each word
/// checked counted in `words`.
pub(crate) fn unreadable_words(
    s: &mut Shell,
    what: &str,
    bad: &mut Vec<String>,
    words: &mut usize,
) {
    use rp_weather::settings::Appearance;
    for look in [Appearance::Dark, Appearance::Light] {
        s.wset.appearance = look;
        // In its own window, as the X51v draws it: the backdrop the host
        // paints is what lies under the glass, not a wallpaper (R1181: the
        // check drew the wallpaper's glass over one flat color there).
        let window = s.backdrops.then(|| s.backdrop_key()).flatten().map(|b| {
            let mut px = vec![0u16; W as usize * H as usize];
            rp_app::aurora::paint(&mut px, b);
            px
        });
        // (the radar's: its map's darkest and lightest ground)
        let map = s.backdrop().filter(|_| s.backdrops).map(|l| {
            use rp_weather::maplayers::{Look, water};
            match l {
                Look::Night => [water(l), 0xFF38_4048],
                Look::Paper | Look::Ink => [water(l), 0xFFFF_FFFF],
            }
        });
        let mut g = as_framed(s);
        s.scene(&mut g);
        s.look(&mut g);
        if s.preview_home.is_some() {
            s.home_over(&mut g);
        }
        let walls = |x: u16, y: u16| match (&window, map) {
            (Some(px), _) => {
                let c = u32::from(px[usize::from(y) * W as usize + usize::from(x)]);
                let (r, g, b) = (c >> 11, c >> 5 & 63, c & 31);
                [0xFF00_0000 | (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2);
                    2]
            }
            (None, Some(m)) => m,
            // (the picture's darkest and lightest as the shell was told
            // them, R901; black and white where it was told nothing)
            (None, None) if s.wall == NO_SHADES => rp_gfx::readable::ANY_WALL,
            (None, None) => [s.wall.0, s.wall.1].map(|g| 0xFF00_0000 | (u32::from(g) * 0x01_0101)),
        };
        // each shade judged alone (R901); a window has the one
        for end in 0..if window.is_some() { 1 } else { 2 } {
            for w in rp_gfx::readable::words(
                &g,
                Some(store()),
                None,
                &|x, y| [walls(x, y)[end]; 2],
                s.graph(),
                &crate::is_word,
                true,
            ) {
                *words += 1;
                if w.faint() {
                    bad.push(format!("{what} ({look:?}): {}", w.said()));
                }
            }
        }
    }
}

#[test]
fn every_word_reads_in_both_looks() {
    let mut bad: Vec<String> = Vec::new();
    let mut words = 0usize;
    let mut check = |s: &mut Shell, what: &str| unreadable_words(s, what, &mut bad, &mut words);
    let storm: &[u8] = br#"{"current_conditions": {"time": 1761900000,
      "air_temperature": 20.0, "relative_humidity": 61, "wind_avg": 12.9, "wind_gust": 33.8,
      "sea_level_pressure": 1016.4, "pressure_trend": "rising", "uv": 6,
      "lightning_strike_count_last_3hr": 4, "lightning_strike_last_distance": 10}}"#;
    // R900 (2026-12-19, the X51v at glass 80, shades 20 and 10, streaks
    // 40): the check held at the approved glass alone never saw the
    // user's; every word now at the approved settings, the user's, and
    // each slider's ends
    let sets = glass::make(Box::leak(Box::new(glass::Grid {
        sets: [glass::NO_SET; glass::GRID],
        glows: crate::glass::NO_GLOWS,
    })));
    let mut cases = vec![
        (None, [50, 50], 50, None),
        // the (kit d91b8edc's card log, R1010), and two more of the
        // glass slider's steps at the shade's ends
        (Some(60), [50, 40], 50, None),
        (Some(70), [0, 0], 0, None),
        (Some(90), [50, 50], 50, None),
        (Some(80), [20, 10], 40, None),
        (Some(100), [100, 100], 100, None),
        (Some(100), [0, 0], 0, None),
        (Some(50), [0, 100], 100, None),
    ];
    // R901 (the pick, 2026-12-25): the glass as clear as it goes, and the
    // shades each look finds hardest (the dark look's lightest at 50 too),
    // over a black, a grey and a white picture the shell was told of: the
    // glass thickened as each needs
    for wall in [0, 0x60, 0xC0, 0xFF] {
        for (g, tints) in [
            (0, [50, 50]),
            (0, [100, 0]),
            (0, [0, 100]),
            (20, [80, 20]),
            (50, [100, 0]),
        ] {
            cases.push((Some(g), tints, 50, Some(wall)));
        }
    }
    for (glass_at, tints, streaks, wall) in cases {
        let set = |s: &mut Shell| {
            if let Some(g) = glass_at {
                s.give_glass(Some(sets));
                let mut sys = s.system();
                (sys.glass, sys.tints, sys.streaks) = (g, tints, streaks);
                s.set_system(sys);
            }
            if let Some(w) = wall {
                s.set_wall((rp_app::system::NO_HUE, (w, w)));
            }
        };
        let at = format!("glass {glass_at:?} shades {tints:?} streaks {streaks} wall {wall:?}");
        let mut s = shell(true);
        set(&mut s);
        s.set_station_from_tempest(storm);
        check(&mut s, &format!("Today, {at}"));
        tap(&mut s, START);
        check(&mut s, &format!("the Start menu, {at}"));
        for page in 0..3 {
            let mut s = weather(page);
            set(&mut s);
            s.set_station_from_tempest(storm);
            check(&mut s, &format!("Weather page {page}, {at}"));
        }
        let mut s = weather(0);
        set(&mut s);
        s.set_station_from_tempest(storm);
        s.open(Screen::Station);
        check(&mut s, &format!("Station, {at}"));
        for screen in [
            Screen::WeatherSettings,
            Screen::WeatherPlaces,
            Screen::AddPlace,
            Screen::WeatherFrom,
            Screen::KeyEntry,
            Screen::Alert,
            Screen::WeatherAbout,
        ] {
            let mut s = weather(0);
            set(&mut s);
            s.open(screen);
            check(&mut s, &format!("{screen:?}, {at}"));
        }
    }
    assert!(words > 200, "only {words} words checked");
    assert!(
        bad.is_empty(),
        "{} of {words} words below WCAG AA:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// R1181 (2026-12-25, kit 20): every screen of Weather as the X51v draws
/// it, in its window over the painted backdrop, with the settings from
/// that run's log and at the sliders' ends; and no dark word of it with a
/// white ring.
#[test]
fn every_weather_word_reads_in_its_window_and_wears_no_white_ring() {
    let storm: &[u8] = br#"{"current_conditions": {"time": 1761900000,
      "air_temperature": 20.0, "relative_humidity": 61, "wind_avg": 12.9, "wind_gust": 33.8,
      "sea_level_pressure": 1016.4, "pressure_trend": "rising", "uv": 6,
      "lightning_strike_count_last_3hr": 4, "lightning_strike_last_distance": 10}}"#;
    let sets = glass::make(Box::leak(Box::new(glass::Grid {
        sets: [glass::NO_SET; glass::GRID],
        glows: crate::glass::NO_GLOWS,
    })));
    let (mut bad, mut words) = (Vec::new(), 0);
    for (glass_at, tints, streaks, level) in [
        // the glass (kit 20's log; the page background's lightness isn't
        // in it: as shipped, and both ends)
        (60, [50, 40], 20, 50),
        (60, [50, 40], 20, 100),
        (60, [50, 40], 20, 0),
        (60, [50, 50], 50, 50),
        (70, [0, 0], 0, 50),
        (80, [20, 10], 40, 50),
        (100, [100, 100], 100, 100),
        (100, [0, 0], 0, 0),
        (50, [0, 100], 100, 0),
    ] {
        let at = format!("glass {glass_at} shades {tints:?} streaks {streaks} background {level}");
        let page = |tab: u8, screen: Screen| {
            let mut s = weather(tab);
            s.use_backdrops(true);
            s.give_glass(Some(sets));
            let mut sys = s.system();
            (sys.glass, sys.tints, sys.streaks) = (glass_at, tints, streaks);
            sys.backdrop.lightness = level;
            s.set_system(sys);
            s.set_station_from_tempest(storm);
            // (an alert in force: its chip in the band, its page's words)
            s.set_alerts_from_nws(include_bytes!(
                "../../weather/tests/data/nws-alerts-two.json"
            ));
            if screen != Screen::Weather {
                s.open(screen);
            }
            s
        };
        for (tab, screen) in (0..4).map(|t| (t, Screen::Weather)).chain(
            [
                Screen::Station,
                Screen::WeatherSettings,
                Screen::WeatherPlaces,
                Screen::AddPlace,
                Screen::WeatherFrom,
                Screen::KeyEntry,
                Screen::Alert,
                Screen::WeatherAbout,
            ]
            .map(|w| (0, w)),
        ) {
            let mut s = page(tab, screen);
            unreadable_words(
                &mut s,
                &format!("{screen:?} {tab}, {at}"),
                &mut bad,
                &mut words,
            );
            s.wset.appearance = rp_weather::settings::Appearance::Light;
            let f = drawn(&mut s);
            for c in f.cmds() {
                if let Cmd::Text {
                    font, color, text, ..
                } = *c
                {
                    assert_ne!(
                        rp_draw::glow_ring(font, color, f.text_of(text)),
                        Some(0xFFFF_FFFF),
                        "{screen:?} {tab}: a white ring round {:?}",
                        String::from_utf8_lossy(f.text_of(text))
                    );
                }
            }
        }
    }
    assert!(words > 1000, "only {words} words checked");
    assert!(
        bad.is_empty(),
        "{} of {words} words below WCAG AA:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// R1147 (R1140's rest): what every app draws its chosen keys with, held
/// to the same check in both looks: the blue glass is one color in both,
/// and its words turned dark in the light look until then.
#[test]
fn the_words_on_a_lit_key_read_in_both_looks() {
    use rp_app::kit;
    fn page(f: &mut Frame, cx: &rp_app::Ctx) {
        kit::panel(f, cx, rp_app::CONTENT);
        let r = |y| Rect::new(24, y, 432, 52);
        kit::chips(f, cx, r(90), &[b"DAY", b"WEEK", b"MONTH"], 1, kit::TEXT);
        kit::gel(f, cx, r(160), b"TURN OFF TUNNEL", true);
        kit::gel(f, cx, r(230), b"DONE", false);
        kit::key(f, cx, r(300), kit::KeyState::On);
        kit::text(f, 40, 322, cx.fonts.ui, kit::TEXT, b"A chosen row");
        kit::text(f, 40, 342, cx.fonts.label, kit::DIM, b"and its note");
        // a key no taller than its word's font (Calendar's OPEN: skipped as
        // "a cover", its word read 2.4:1, R1173)
        kit::gel(f, cx, Rect::new(24, 380, 84, 26), b"OPEN", true);
        kit::foot_keys(f, cx, &[b"Sync", b"VPN"], 1);
    }
    let (mut bad, mut words) = (Vec::new(), 0);
    let mut s = shell(true);
    s.preview_home(Some(page));
    unreadable_words(&mut s, "a page of lit keys", &mut bad, &mut words);
    assert!(words >= 18, "only {words} words checked");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn the_living_sky_moves_inside_the_weather_card() {
    // The run, 2026-11-01: the sky drew 27 px above the card.
    let mut s = shell(true);
    s.preview_sky(true);
    let f = drawn(&mut s);
    let mut seen = 0;
    let mut clip = None;
    for c in f.cmds() {
        match *c {
            Cmd::Clip { r } => clip = Some(r),
            Cmd::Text { font, .. } if core::ptr::eq(font, &sky::SKY) || sky::is_clouds(font) => {
                let r = clip.expect("the sky is clipped");
                assert_eq!(r.intersect(&HERO), r, "{r:?} outside the card {HERO:?}");
                seen += 1;
            }
            _ => {}
        }
    }
    assert!(seen > 0, "no sky drawn");
}

#[test]
fn the_pressed_weather_card_keeps_its_words_and_picture() {
    // The video, 2026-11-01: a dark fill over the pressed card set its
    // pixels, the glass, words and picture gone for the press. Pressed, the
    // card's glass is drawn darker, and nothing is filled over it.
    let mut s = shell(true);
    drawn(&mut s);
    let (x, y) = (HERO.x + HERO.w / 2, HERO.y + HERO.h / 2);
    s.input(Input::PenDown { x, y });
    let f = drawn(&mut s);
    let mut glass = 0;
    let mut after = false;
    for c in f.cmds() {
        match *c {
            Cmd::Panel { r, art, .. } if r == HERO => {
                assert!(
                    core::ptr::eq(art, panel::pressed(s.glass, s.light())),
                    "pressed glass"
                );
                glass += 1;
                after = true;
            }
            Cmd::Fill { r, .. } | Cmd::HGradient { r, .. } if after => {
                assert!(
                    r.intersect(&HERO).is_empty(),
                    "{r:?} filled over the pressed card"
                );
            }
            _ => {}
        }
    }
    assert_eq!(glass, 1);
}

/// The engine commands a screen's whole frame sends (R176: the glass
/// panels expanded into their fills and corners), per screen and look.
#[test]
#[ignore = "exploration: prints each screen's commands"]
fn engine_commands_per_screen() {
    // Engine operations: a see-through fill is a wallpaper copy and a
    // blend; in a panel, its clears are the copy and its rows the blend
    // alone (R176). `old`: every panel fill a copy and a blend, as before.
    let count = |f: &rp_draw::Frame| {
        let (mut cmds, mut ops, mut old, mut panel) = (0, 0, 0, 0);
        for c in f.cmds() {
            cmds += 1;
            match *c {
                rp_draw::Cmd::Panel { r, art, cut, .. } => {
                    panel += 1;
                    rp_draw::panel_cmds(r, art, cut, 0, |p| {
                        ops += 1;
                        if let rp_draw::Cmd::Fill { color, .. } = p {
                            old += if color == rp_draw::CLEAR { 0 } else { 2 };
                        } else {
                            old += 1;
                        }
                    });
                }
                rp_draw::Cmd::Fill { color, .. } if color >> 24 != 255 => {
                    ops += 2;
                    old += 2;
                }
                _ => {
                    ops += 1;
                    old += 1;
                }
            }
        }
        (cmds, ops, old, panel)
    };
    for hour in [12u8, 22] {
        let mut shell = shell(true);
        shell.set_time(Time {
            hour,
            minute: 0,
            weekday: 0,
            day: 1,
            month: 11,
        });
        let mut f = rp_draw::Frame::new();
        let mut shot = |shell: &mut Shell, what: &str| {
            shell.redraw_all();
            shell.frame(&mut f);
            let (c, e, o, p) = count(&f);
            std::println!(
                "{hour:02}h {what:<12} frame {c:>3} cmds, {p:>2} panels -> engine operations {e:>4} (each row a copy and a blend: {o})"
            );
        };
        shot(&mut shell, "Today");
        shell.open(Screen::Weather);
        shell.settle();
        shot(&mut shell, "Weather");
        shell.open(Screen::Station);
        shell.settle();
        shot(&mut shell, "Station");
        shell.open(Screen::WeatherSettings);
        shell.settle();
        shot(&mut shell, "Settings");
    }
}

#[test]
fn the_living_sky_can_be_turned_off_and_stays_off() {
    // 2026-11-01. Off, nothing of the sky is drawn or woken for.
    let mut s = shell(true);
    s.preview_sky(true);
    assert!(s.sky_due_in(0).is_some());
    s.wset.living_sky = false;
    s.dirty(Rect::new(0, 0, W, H));
    let f = drawn(&mut s);
    assert!(s.sky_due_in(0).is_none(), "no wake for the sky");
    for c in f.cmds() {
        if let Cmd::Text { font, .. } = *c {
            assert!(
                !core::ptr::eq(font, &sky::SKY) && !sky::is_clouds(font),
                "sky drawn while off"
            );
        }
    }
    // Kept with the other settings.
    let r = rp_weather::store::encode(&s.wset);
    let back = rp_weather::store::decode(&r, rp_weather::settings::Secret::NONE);
    assert!(!back.living_sky);
}

/// The living sky's steps drawn only where they change (a dry sky: only
/// where a cloud was and is; a step with none moved: nothing) give the same
/// pixels as the whole card drawn each step.
#[test]
fn the_sky_drawn_where_it_changes_matches_it_drawn_whole() {
    use rp_draw::Renderer;
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;

    let (w, h) = (u32::from(W), u32::from(H));
    let mut px = vec![0; (w * h) as usize];
    let mut plane = vec![0u8; (w * h * 4) as usize];
    let mut inc = CpuRenderer::new(
        Layer::new(&mut px, w, h, w as usize).unwrap(),
        &mut plane,
        w as usize * 4,
        PlaneFormat::Argb8888,
    );
    let mut s = shell(true);
    inc.set_pics(store());
    let mut wx = *s.forecast();
    wx.now.sky.wmo = 2;
    wx.now.sky.cover = 60;
    s.set_forecast(wx);
    s.preview_sky(true);
    let mut f = Frame::new();
    s.frame(&mut f);
    inc.draw(&f);
    let (mut now, mut drawn_steps, mut whole) = (0u32, 0, 0);
    for step in 0..1200 {
        now += sky::STEP_MS;
        s.tick(now);
        if !s.needs_frame() {
            continue;
        }
        s.frame(&mut f);
        drawn_steps += 1;
        if f.dirty().contains(&sky::AREA) {
            whole += 1;
        }
        inc.draw(&f);
        if step % 40 != 0 {
            continue;
        }
        let mut px2 = vec![0; (w * h) as usize];
        let mut plane2 = vec![0u8; (w * h * 4) as usize];
        let mut full = CpuRenderer::new(
            Layer::new(&mut px2, w, h, w as usize).unwrap(),
            &mut plane2,
            w as usize * 4,
            PlaneFormat::Argb8888,
        );
        full.set_pics(store());
        let mut g = as_framed(&s);
        s.scene(&mut g);
        s.look(&mut g);
        g.tint_the_glass(); // (as `frame` ends, R487)
        g.damage(Rect::new(0, 0, W, H));
        full.draw(&g);
        assert!(
            inc.plane() == full.plane(),
            "step {step}: the sky drawn in parts differs"
        );
    }
    // A dry sky's clouds move a quarter pixel every step (R565: 30 fps,
    // the sky's floor), each step drawing only where they were and are.
    assert_eq!(drawn_steps, 1200, "every step a frame");
    assert_eq!(whole, 0, "a dry sky never redraws the whole card");
}

/// R184 step 2 (run today-0054: the relay refused frames 10-12 and the
/// newest showed dry): a refused tile asks its frame again from its first
/// tile, once; refused again, the frame is lost (a stub, skipped by the
/// loop), and the next frame is asked.
#[test]
fn a_refused_rain_frame_is_asked_again_once_then_skipped_never_shown_dry() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.wset.places[0].lat = 31_000;
    s.wset.places[0].lon = -97_000;
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Frames));
    s.net_answer(true, b"100 200 300");
    assert!(
        s.next_ask()
            .is_some_and(|q| q.line().starts_with(b"RPNET LAYERS"))
    );
    s.net_answer(true, b"");
    // Frame 2's first tile refused: asked again from its first tile.
    let mut lines = Vec::new();
    for ok in [false, false] {
        let q = s.next_ask().expect("a tile");
        lines.push(q.line().to_vec());
        s.net_answer(ok, b"");
    }
    assert!(lines[0].starts_with(b"RPNET RAIN 2 7 28 51 "));
    assert_eq!(lines[0], lines[1], "asked again once");
    // Refused again: lost, and frame 1 asked next.
    let q = s.next_ask().expect("the next frame");
    assert!(q.line().starts_with(b"RPNET RAIN 1 "), "{:?}", q.line());
    assert_ne!(s.radar_real(), Some(Some(2)), "never shown as a dry frame");
    s.net_answer(true, b"");
    while s.next_ask().is_some() {
        s.net_answer(true, b"");
    }
    assert!(s.radar_complete(), "in or lost: the loop may start");
    s.set_radar_ready(0b011);
    s.radar_frame = 0;
    let t = s.now;
    assert!(s.radar_step(t + 2000));
    assert_eq!(s.radar_frame, 1);
    assert!(s.radar_step(t + 4000));
    assert_eq!(s.radar_frame, 0, "the lost frame 2 skipped");
}

/// Audit C97: a rain frame the device can't keep or read is asked again
/// once, then lost, and while the frame shown is lost (or there is no
/// memory to compose it) the radar says "RAIN UNAVAILABLE", never a dry
/// map.
#[test]
fn a_rain_frame_that_cannot_be_kept_is_asked_once_then_said_unavailable() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.wset.places[0].lat = 31_000;
    s.wset.places[0].lon = -97_000;
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    let lines = |s: &mut Shell| -> Vec<Vec<u8>> {
        core::iter::from_fn(|| {
            let q = s.next_ask()?;
            let l = q.line().to_vec();
            s.net_answer(true, b"");
            Some(l)
        })
        .collect()
    };
    let q = s.next_ask().expect("the frames");
    assert_eq!(q.ask, Ask::Frames);
    s.net_answer(true, b"100 200 300 400");
    assert_eq!(lines(&mut s).len(), 1 + 4, "the map, then four frames");
    assert!(s.radar_complete());
    let chip = |s: &mut Shell| texts(&drawn(s)).contains(&b"RAIN UNAVAILABLE".to_vec());
    assert!(!chip(&mut s), "all frames in: no chip");
    // The newest (shown) unreadable: asked again, once.
    s.radar_frame = 3;
    s.radar_forget(3);
    let again = lines(&mut s);
    assert_eq!(again.len(), 1);
    assert!(again[0].starts_with(b"RPNET RAIN 3 "));
    assert!(s.radar_complete());
    assert!(!chip(&mut s), "the retry came: no chip");
    // Unreadable again: lost, not asked a third time, and said so.
    s.radar_forget(3);
    assert!(lines(&mut s).is_empty(), "never asked a third time");
    assert!(s.radar_complete(), "lost counts as done: the loop plays");
    assert!(chip(&mut s), "the frame shown is lost: RAIN UNAVAILABLE");
    // Another frame shown: its rain is there.
    s.radar_frame = 2;
    assert!(!chip(&mut s));
    // No memory to compose the frame shown: said so until there is.
    s.set_radar_rain_room(false);
    assert!(chip(&mut s), "no room: RAIN UNAVAILABLE");
    s.set_radar_rain_room(true);
    assert!(!chip(&mut s));
}

/// While Radar is open its questions go first (run today-0055: its frame
/// list waited 4.4 s behind the station's history); with no dock the page
/// says so, never a sample's rain.
#[test]
fn the_radar_asks_first_while_open_and_says_when_there_is_no_dock() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.wset.places[0].lat = 31_000;
    s.wset.places[0].lon = -97_000;
    s.refresh();
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    assert!(s.wants(Ask::Forecast), "the forecast also waits");
    assert_eq!(
        s.next_ask().map(|q| q.ask),
        Some(Ask::Frames),
        "the radar's first"
    );
    s.net_answer(false, b"");
    let t = texts(&drawn(&mut s));
    assert!(t.contains(&b"RADAR NEEDS THE DOCK".to_vec()), "{t:?}");
    assert!(t.contains(&b"No radar".to_vec()));
}

/// R184 step 3: a map kept on the device's card: the device says so in the
/// pass Radar opens; the rain is asked at once (no map over the dock), the
/// map shows when the device has unpacked it, and once the rain is in the
/// map is checked with the relay by its CRC-32 (an empty answer: the same).
#[test]
fn a_map_kept_on_the_card_lets_the_rain_go_first_and_is_checked_last() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.wset.places[0].lat = 31_000;
    s.wset.places[0].lon = -97_000;
    assert_eq!(s.radar_map_wanted(), None, "Radar not open");
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    let key = s.radar_map_wanted().expect("the device looks on its card");
    assert_eq!((key.lat, key.lon, key.zoom), (31_000, -97_000, 7));
    s.radar_map_card(Some(0x0012_ABCD));
    assert_eq!(s.radar_map_wanted(), None, "answered once");
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Frames));
    s.net_answer(true, b"100 200 300");
    let q = s.next_ask().expect("the rain");
    assert!(q.line().starts_with(b"RPNET RAIN 2 "), "{:?}", q.line());
    s.net_answer(true, b"");
    assert_eq!(s.radar_real(), None, "the map not unpacked yet");
    s.radar_map_in();
    assert_eq!(s.radar_real(), Some(Some(2)));
    let mut lines = Vec::new();
    while let Some(q) = s.next_ask() {
        lines.push(q.line().to_vec());
        s.net_answer(true, b"");
    }
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].starts_with(b"RPNET RAIN 1 "));
    assert!(lines[1].starts_with(b"RPNET RAIN 0 "));
    assert_eq!(
        lines[2], b"RPNET LAYERS 31.000 -97.000 7 0012abcd\n",
        "the check last"
    );
    assert!(s.radar_complete());
    assert_eq!(s.next_ask().map(|q| q.ask), None, "checked once");
    // The ten-minute refresh keeps the map: no check again.
    s.tick(s.now + 600_001);
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Frames));
    s.net_answer(true, b"200 300 400");
    let rest: Vec<Vec<u8>> = core::iter::from_fn(|| {
        let q = s.next_ask()?;
        let l = q.line().to_vec();
        s.net_answer(true, b"");
        Some(l)
    })
    .collect();
    assert_eq!(rest.len(), 1, "only the new frame: {rest:?}");
    assert!(rest[0].starts_with(b"RPNET RAIN 2 "));
}

/// A kept map that turns out unreadable (its CRC wrong) is the dock's
/// after all; a refused check keeps the kept map.
#[test]
fn an_unreadable_kept_map_is_asked_of_the_dock() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.wset.places[0].lat = 31_000;
    s.wset.places[0].lon = -97_000;
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    s.radar_map_card(Some(7));
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Frames));
    s.net_answer(true, b"100 200");
    let q = s.next_ask().expect("the newest rain");
    assert!(q.line().starts_with(b"RPNET RAIN 1 "));
    // The card's file failed its check while the rain came.
    s.radar_map_card(None);
    s.net_answer(true, b"");
    let q = s.next_ask().expect("the map");
    assert_eq!(q.line(), b"RPNET LAYERS 31.000 -97.000 7\n");
    s.net_answer(true, b"");
    assert!(s.radar_real().is_some(), "the dock's map in");
    // Not on the card from the start: the map first, as before.
    let mut t = weather(0);
    while t.next_ask().is_some() {
        t.net_answer(false, b"");
    }
    t.wset.places[0].lat = 47_606;
    t.wset.places[0].lon = -122_332;
    t.set_tab(weather_app::RADAR);
    t.tick(t.now + 10);
    t.radar_map_card(None);
    assert_eq!(t.next_ask().map(|q| q.ask), Some(Ask::Frames));
    t.net_answer(true, b"100 200");
    let q = t.next_ask().expect("the map");
    assert_eq!(q.line(), b"RPNET LAYERS 47.606 -122.332 7\n");
    // A refused check keeps the kept map, asked no more.
    let mut u = weather(0);
    while u.next_ask().is_some() {
        u.net_answer(false, b"");
    }
    u.set_tab(weather_app::RADAR);
    u.tick(u.now + 10);
    u.radar_map_card(Some(9));
    u.radar_map_in();
    assert_eq!(u.next_ask().map(|q| q.ask), Some(Ask::Frames));
    u.net_answer(true, b"100");
    assert!(
        u.next_ask()
            .is_some_and(|q| q.line().starts_with(b"RPNET RAIN 0 "))
    );
    u.net_answer(true, b"");
    assert!(
        u.next_ask()
            .is_some_and(|q| q.line().starts_with(b"RPNET LAYERS "))
    );
    u.net_answer(false, b"");
    assert_eq!(u.next_ask().map(|q| q.ask), None);
    assert!(u.radar_real().is_some());
}

/// With no dock, a place's map from the card still shows (R184 step 3),
/// with the page saying the rain needs the dock; a refused frame list
/// asked again doesn't take the map away.
#[test]
fn with_no_dock_the_kept_map_shows_and_says_the_rain_needs_the_dock() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.wset.places[0].lat = 31_000;
    s.wset.places[0].lon = -97_000;
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    s.radar_map_card(Some(1));
    s.radar_map_in();
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Frames));
    s.net_answer(false, b"");
    let t = texts(&drawn(&mut s));
    assert!(s.radar_real().is_some(), "the map shown");
    assert!(t.contains(&b"RADAR NEEDS THE DOCK".to_vec()), "{t:?}");
    assert!(t.contains(&b"No radar".to_vec()));
    assert!(
        !t.contains(&b"latest".to_vec()),
        "no frame times without frames"
    );
    assert!(
        t.contains(&b"Natural Earth, Mapzen".to_vec()),
        "the map's sources shown with the map: {t:?}"
    );
    // Asked again: the map stays, and the device isn't asked to look again.
    s.tick(s.now + 10);
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Frames));
    assert!(s.radar_real().is_some());
    assert_eq!(s.radar_map_wanted(), None);
}

/// The living sky's report for the device's log (2026-11-06): why it isn't
/// running, and once it runs, its steps and those that moved something.
#[test]
fn the_sky_report_says_why_it_waits_and_counts_its_moves() {
    let mut s = shell(true);
    let mut wx = rp_weather::sample();
    wx.now.sky.wmo = 95;
    wx.now.sky.cover = 100;
    s.set_forecast(wx);
    let r = s.sky_report();
    assert!(!r.live);
    assert_eq!(r.why, "no forecast yet");
    assert!(r.moving, "a storm moves");
    s.preview_sky(true);
    assert!(s.sky_report().live);
    for t in 1..=10 {
        s.tick(t * 40);
    }
    let r = s.sky_report();
    assert_eq!(r.steps, 10);
    assert_eq!(r.moved, 10, "rain moves every step");
    s.wset.living_sky = false;
    assert_eq!(s.sky_report().why, "off in Settings");
    s.wset.living_sky = true;
    tap(&mut s, HERO);
    assert_eq!(s.sky_report().why, "not on Today");
}

/// R191 (run today-0115): an icon decoded on Today marks only where it
/// shows, not the whole screen (Today was drawn whole for each icon at
/// start-up, 35.6-47.6 ms a frame), and a forecast answered while Settings
/// is open, which shows none of it, draws nothing (52.3 and 46.1 ms).
#[test]
fn today_kept_and_back_marks_only_where_today_changed() {
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;
    // A frame drawn whole on a fresh plane.
    let plane_of = |g: &Frame| -> std::vec::Vec<u8> {
        let (w, h) = (u32::from(W), u32::from(H));
        let mut px = vec![0; (w * h) as usize];
        let mut plane = vec![0u8; (w * h * 4) as usize];
        let mut r = CpuRenderer::new(
            Layer::new(&mut px, w, h, w as usize).unwrap(),
            &mut plane,
            w as usize * 4,
            PlaneFormat::Argb8888,
        );
        r.set_pics(store());
        rp_draw::Renderer::draw(&mut r, g);
        r.plane().to_vec()
    };
    // The screen a state shows, drawn whole.
    let whole = |s: &Shell| -> std::vec::Vec<u8> {
        let (w, h) = (u32::from(W), u32::from(H));
        let mut px = vec![0; (w * h) as usize];
        let mut plane = vec![0u8; (w * h * 4) as usize];
        let mut r = CpuRenderer::new(
            Layer::new(&mut px, w, h, w as usize).unwrap(),
            &mut plane,
            w as usize * 4,
            PlaneFormat::Argb8888,
        );
        r.set_pics(store());
        let mut g = as_framed(s);
        s.scene(&mut g);
        s.look(&mut g);
        g.damage(Rect::new(0, 0, W, H));
        rp_draw::Renderer::draw(&mut r, &g);
        r.plane().to_vec()
    };
    let mut f = Frame::new();
    let mut s = shell(true);
    s.keep_today_list(vec![0; LIST_WORDS].leak());
    s.frame(&mut f);
    assert!(!s.take_left_today() && !s.take_from_kept());
    let t = Time {
        hour: 9,
        minute: 41,
        weekday: 3,
        day: 12,
        month: 11,
    };
    for case in 0..5 {
        s.set_time(t);
        s.frame(&mut f);
        let mut kept = whole(&s);
        // Away: the Weather app, a frame or two there.
        tap(&mut s, HERO);
        assert_eq!(s.screen(), Screen::Weather);
        s.frame(&mut f);
        assert!(s.take_left_today(), "case {case}: leaving Today is said");
        s.settle();
        s.frame(&mut f);
        assert!(!s.take_left_today());
        let mut g = Frame::new();
        assert_eq!(
            s.today_ahead(&mut g),
            Some(true),
            "case {case}: the kept list current"
        );
        assert_eq!(s.screen(), Screen::Weather, "the state unchanged");
        // What changes while away.
        match case {
            4 => {
                // The other look: Today composed ahead into the kept picture.
                s.wset.appearance = if s.light() {
                    rp_weather::settings::Appearance::Dark
                } else {
                    rp_weather::settings::Appearance::Light
                };
                assert_eq!(
                    s.today_ahead(&mut g),
                    Some(false),
                    "stale in the other look"
                );
                kept = plane_of(&g);
                s.today_composed(&g);
                assert_eq!(s.today_ahead(&mut g), Some(true));
            }
            1 => {
                s.set_time(Time { minute: 42, ..t });
            }
            2 => {
                let (id, _) = s.today_cards()[0];
                s.set_pic(Size::Card, usize::from(id), None);
            }
            3 => {
                let mut w = *s.forecast();
                w.now.temp += 4;
                s.set_forecast(w);
            }
            _ => {}
        }
        s.frame(&mut f);
        // Back.
        s.input(Input::Key(Key::Home));
        assert_eq!(s.screen(), Screen::Today);
        s.frame(&mut f);
        assert!(
            s.take_from_kept(),
            "case {case}: the return starts from the kept list"
        );
        let now = whole(&s);
        let px = |i: usize| ((i / 4) % usize::from(W), (i / 4) / usize::from(W));
        for (i, (a, b)) in kept.iter().zip(&now).enumerate() {
            if a != b {
                let (x, y) = px(i);
                assert!(
                    f.dirty()
                        .iter()
                        .any(|d| d.contains_point(x as u16, y as u16)),
                    "case {case}: ({x}, {y}) changed since Today was kept but isn't marked ({:?})",
                    f.dirty()
                );
            }
        }
        let area: u32 = f
            .dirty()
            .iter()
            .map(|d| u32::from(d.w) * u32::from(d.h))
            .sum();
        if case == 0 || case == 4 {
            assert!(
                f.dirty().is_empty(),
                "case {case}: nothing changed: {:?}",
                f.dirty()
            );
        } else {
            assert!(
                area > 0 && area < u32::from(W) * u32::from(H) / 4,
                "case {case}: {:?}",
                f.dirty()
            );
        }
        s.frame(&mut f);
        assert!(!s.take_from_kept(), "once");
    }
    // Without the kept list the return is drawn whole, as before.
    let mut s = shell(true);
    s.frame(&mut f);
    tap(&mut s, HERO);
    s.frame(&mut f);
    s.input(Input::Key(Key::Home));
    s.frame(&mut f);
    assert!(!s.take_from_kept());
    assert!(f.dirty().contains(&Rect::new(0, 0, W, H)));
}

#[test]
fn data_that_shows_little_or_nowhere_marks_only_that() {
    let full = u32::from(W) * u32::from(H);
    let area = |f: &Frame| -> u32 {
        f.dirty()
            .iter()
            .map(|d| u32::from(d.w) * u32::from(d.h))
            .sum()
    };
    let mut f = Frame::new();
    let mut s = shell(true);
    s.frame(&mut f);
    assert_eq!(s.screen(), Screen::Today);
    let (id, pic) = s.today_cards()[0];
    assert!(pic.is_some(), "the card shows a picture");
    s.set_pic(Size::Card, usize::from(id), None);
    assert!(s.needs_frame());
    s.frame(&mut f);
    assert!(
        area(&f) > 0 && area(&f) < full / 8,
        "a card's picture gone: {:?}",
        f.dirty()
    );
    s.set_pic(Size::Card, usize::from(id), pic);
    s.frame(&mut f);
    assert!(
        area(&f) > 0 && area(&f) < full / 8,
        "a card's picture in: {:?}",
        f.dirty()
    );

    let mut s = weather(0);
    soft_right(&mut s);
    assert_eq!(s.screen(), Screen::WeatherSettings);
    s.frame(&mut f);
    let mut w = *s.forecast();
    w.now.temp += 3;
    w.days.rotate_left(1);
    s.set_forecast(w);
    assert!(s.needs_frame());
    s.frame(&mut f);
    assert!(f.dirty().is_empty(), "Settings: {:?}", f.dirty());
}

/// A reminder due comes up as the banner; Snooze takes it away and it
/// comes back five minutes later; Dismiss then takes it away for good.
#[test]
fn a_snoozed_reminder_comes_back_five_minutes_later() {
    use rp_pim::date::{self, Date};
    use rp_pim::store::{Kind, tag};
    let mut s = shell(true);
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.set_year(2024);
    let at = |h: u8, m: u8| Time {
        hour: h,
        minute: m,
        weekday: 0,
        day: 1,
        month: 1,
    };
    s.set_time(at(14, 40));
    {
        let p = s.pim().unwrap();
        p.load_start(None);
        // Dentist at 15:00, reminded 15 minutes before.
        let day = date::days_from(Date {
            year: 2024,
            month: 1,
            day: 1,
        });
        let start = (date::start_of(day) + 15 * 60).to_le_bytes();
        let remind = 15u32.to_le_bytes();
        p.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Dentist"),
                (tag::START, &start),
                (tag::REMIND, &remind),
            ],
        )
        .unwrap();
    }
    s.pim_loaded();
    assert!(!s.reminder_shown());
    s.set_time(at(14, 45));
    assert!(s.reminder_shown());
    let snooze = crate::apps::preview::REMINDER_SNOOZE;
    tap(&mut s, snooze);
    assert!(!s.reminder_shown());
    s.set_time(at(14, 49));
    assert!(!s.reminder_shown());
    s.set_time(at(14, 50));
    assert!(s.reminder_shown(), "back after five minutes");
    tap(&mut s, crate::apps::preview::REMINDER_DISMISS);
    s.set_time(at(14, 56));
    assert!(!s.reminder_shown());
}

/// A program that draws one card and answers nothing (the window tests).
pub(crate) struct Plain;

impl rp_app::Program for Plain {
    fn title(&self) -> &'static str {
        "Plain"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, f: &mut Frame, _cx: &rp_app::Ctx) {
        f.push(Cmd::Fill {
            r: Rect::new(20, 100, 200, 40),
            color: 0x8040_4040,
        });
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// A program whose left softkey answers with its one reply: another app
/// opened, or itself closed.
struct Answers(rp_app::Reply);

impl rp_app::Program for Answers {
    fn title(&self) -> &'static str {
        "Answers"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "")
    }
    fn draw(&mut self, _: &mut Frame, _: &rp_app::Ctx) {}
    fn event(&mut self, e: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
        match e {
            rp_app::Event::Key(rp_app::Key::SoftLeft) => self.0,
            _ => rp_app::Reply::Nothing,
        }
    }
}

/// What a late answer (the card's, the network's) opens is opened: it was
/// dropped, so no file tapped in File Explorer ever opened its app.
#[test]
fn a_place_a_late_answer_opens_is_opened_once() {
    use rp_app::{Reply, system::Place};
    struct Late(rp_app::Reply);
    impl rp_app::Program for Late {
        fn title(&self) -> &'static str {
            "Late"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _: &mut Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
        fn net_answer(&mut self, _: bool, _: &[u8], _: &rp_app::Ctx) -> rp_app::Reply {
            self.0
        }
    }
    let open = |r| {
        let mut s = shell(true);
        s.use_programs(true);
        s.open_program_n(rp_app::system::FILES, Box::leak(Box::new(Late(r))));
        s.end_opening();
        s
    };
    let to = Reply::Open(Place::Handed(rp_app::system::INSTALLER));
    let mut s = open(to);
    s.program_net(true, b"");
    let now = s.now;
    assert_eq!(
        s.tick(now + 1),
        Action::OpenProgram(rp_app::system::INSTALLER)
    );
    assert_ne!(
        s.tick(now + 2),
        Action::OpenProgram(rp_app::system::INSTALLER)
    );
    // another app opened first: the old one's answer is not carried out
    let mut s = open(to);
    s.program_net(true, b"");
    s.open_program_n(1, Box::leak(Box::new(Late(Reply::Nothing))));
    s.end_opening();
    let now = s.now;
    assert_ne!(
        s.tick(now + 1),
        Action::OpenProgram(rp_app::system::INSTALLER)
    );
    // and one that closes goes home
    let mut s = open(Reply::Close);
    s.program_net(true, b"");
    let now = s.now;
    s.tick(now + 1);
    assert_eq!(s.screen, Screen::Today);
}

#[test]
fn back_goes_to_the_app_that_opened_it_and_home_to_today() {
    // Kit 22.1: Contacts opened from LegacySync went back to Today.
    use rp_app::{Reply, system::Place};
    let leak = |r| Box::leak(Box::new(Answers(r)));
    let two = || {
        let mut s = shell(true);
        s.use_programs(true);
        s.open_program_n(1, leak(Reply::Open(Place::App(3))));
        s.end_opening();
        assert_eq!(
            s.program_event(rp_app::Event::Key(rp_app::Key::SoftLeft)),
            Action::OpenProgram(3)
        );
        s.open_program_n(3, leak(Reply::Close));
        s.end_opening();
        s
    };
    let mut s = two();
    assert_eq!(
        s.program_event(rp_app::Event::Key(rp_app::Key::SoftLeft)),
        Action::OpenProgram(1)
    );
    // once there, its own Back is Today's
    s.open_program_n(1, leak(Reply::Close));
    s.end_opening();
    let done = s.program_event(rp_app::Event::Key(rp_app::Key::SoftLeft));
    assert!(!matches!(done, Action::OpenProgram(_)));
    assert_eq!(s.screen(), Screen::Today);
    // left by Home and opened from Start: nothing to go back to
    let mut s = two();
    s.go_today();
    s.open_program_n(3, leak(Reply::Close));
    s.end_opening();
    let done = s.program_event(rp_app::Event::Key(rp_app::Key::SoftLeft));
    assert!(!matches!(done, Action::OpenProgram(_)));
    assert_eq!(s.screen(), Screen::Today);
    // the one that opened it closed meanwhile
    let mut s = two();
    s.end_app(1);
    let done = s.program_event(rp_app::Event::Key(rp_app::Key::SoftLeft));
    assert!(!matches!(done, Action::OpenProgram(_)));
    assert_eq!(s.screen(), Screen::Today);
}

/// A page whose film may lie at a row.
struct FilmCard;

impl rp_app::Program for FilmCard {
    fn title(&self) -> &'static str {
        "Videos"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Music", "Calendar")
    }
    fn draw(&mut self, _: &mut Frame, _: &rp_app::Ctx) {}
    fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn film_at(&self) -> Option<u16> {
        Some(52)
    }
}

/// Findings 11, 12 and 21: Back from Videos is the ring's Videos page, and
/// a film may lie on its card there, never under the menu or the ring.
#[test]
fn back_from_videos_is_its_card_where_the_film_goes_on() {
    use rp_app::{Reply, system};
    let mut s = shell(true);
    s.use_programs(true);
    s.open_program_n(system::VIDEOS, Box::leak(Box::new(Answers(Reply::Close))));
    s.end_opening();
    assert!(s.film_open() && !s.film_card());
    let a = s.program_event(rp_app::Event::Key(rp_app::Key::SoftLeft));
    assert_eq!(a, Action::OpenProgram(system::PAGES));
    s.open_program_n(system::PAGES, Box::leak(Box::new(FilmCard)));
    s.end_opening();
    assert_eq!(s.ring_page_shown(), Some(system::PAGE_VIDEOS));
    assert!(s.film_card() && s.film_front() && !s.film_open());
    assert_eq!(s.film_at(), Some(52));
    assert!(s.film_clear());
    s.lift_ring(4, None);
    assert!(!s.film_card() && s.film_at().is_none() && !s.film_clear());
}

/// A program that asks the system's settings to change on its left soft
/// key (as Settings' Done on Wallpaper) and on its clock's step.
struct Changer(Option<rp_app::system::Change>);

impl rp_app::Program for Changer {
    fn title(&self) -> &'static str {
        "Changer"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Done", "Cancel")
    }
    fn draw(&mut self, f: &mut Frame, _cx: &rp_app::Ctx) {
        f.push(Cmd::Fill {
            r: Rect::new(20, 100, 200, 40),
            color: 0x8040_4040,
        });
    }
    fn event(&mut self, e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        use rp_app::system::{Change, Motion};
        match e {
            rp_app::Event::Key(rp_app::Key::SoftLeft) => {
                self.0 = Some(Change::Motion(Motion::Calm));
                rp_app::Reply::Redraw
            }
            rp_app::Event::PenUp { .. } => rp_app::Reply::Animate,
            rp_app::Event::Tick => {
                self.0 = Some(Change::Motion(Motion::None));
                rp_app::Reply::Redraw
            }
            _ => rp_app::Reply::Nothing,
        }
    }
    fn change(&mut self) -> Option<rp_app::system::Change> {
        self.0.take()
    }
}

/// A program's answer reaches the image whichever way it came: the
/// screen's soft keys handed it nothing back, so Settings' Done never
/// changed the wallpaper (found by `cargo xtask emu-happy`, 2026-12-04),
/// and a step of its clock turned any answer into a plain redraw.
#[test]
fn a_change_asked_on_a_soft_key_or_a_clock_step_reaches_the_caller() {
    use rp_app::system::{Change, Motion};
    let mut s = shell(true);
    s.open_program(Box::leak(Box::new(Changer(None))));
    drawn(&mut s);
    assert_eq!(
        tap(&mut s, SOFT_LEFT),
        Action::Changed(Change::Motion(Motion::Calm))
    );
    drawn(&mut s);
    tap(&mut s, Rect::new(20, 100, 200, 40));
    let mut got = Action::Nothing;
    for t in [10_000, 10_050, 10_100, 10_200] {
        let a = s.tick(t);
        if a != Action::Nothing && a != Action::Redraw {
            got = a;
        }
    }
    assert_eq!(got, Action::Changed(Change::Motion(Motion::None)));
}

/// A program that waits on its clock and at its second step asks for a light
/// no screen has.
struct Refused(u32);

/// The steps [`Refused`] was given.
static REFUSED_TICKS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

impl rp_app::Program for Refused {
    fn title(&self) -> &'static str {
        "Refused"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        if e == rp_app::Event::Tick {
            self.0 += 1;
            REFUSED_TICKS.store(self.0, core::sync::atomic::Ordering::Relaxed);
        }
        rp_app::Reply::Wait
    }
    fn change(&mut self) -> Option<rp_app::system::Change> {
        (self.0 == 2).then_some(rp_app::system::Change::LightLevel(0))
    }
}

/// A change refused doesn't stop the program that asked: its clock goes on
/// (the drivers' test stood still for good after one, 2026-12-28).
#[test]
fn a_refused_change_leaves_the_programs_clock_going() {
    let mut s = shell(true);
    s.open_program(Box::leak(Box::new(Refused(0))));
    drawn(&mut s);
    let was = s.system().light_level;
    for _ in 0..60 {
        if s.needs_frame() {
            drawn(&mut s);
        }
        s.tick(s.now + 40);
    }
    assert_eq!(s.system().light_level, was, "the change was refused");
    let n = REFUSED_TICKS.load(core::sync::atomic::Ordering::Relaxed);
    assert!(n > 10, "{n} steps");
}

/// A program that asks the card one question and starts motion with its
/// answer, counting the steps it is given.
struct Mover {
    asked: bool,
}

/// The steps [`Mover`] was given.
static MOVER_TICKS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

impl rp_app::Program for Mover {
    fn title(&self) -> &'static str {
        "Mover"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        match e {
            rp_app::Event::Tick => {
                use core::sync::atomic::Ordering::Relaxed;
                if MOVER_TICKS.fetch_add(1, Relaxed) + 1 < 3 {
                    rp_app::Reply::Animate
                } else {
                    rp_app::Reply::Nothing
                }
            }
            _ => rp_app::Reply::Nothing,
        }
    }
    fn card_ask(&mut self) -> Option<rp_app::NetAsk> {
        (!core::mem::replace(&mut self.asked, true)).then(|| rp_app::NetAsk {
            what: b"CARDPLAY",
            arg: rp_app::Text::of(b"state"),
        })
    }
    fn net_answer(&mut self, _ok: bool, _body: &[u8], _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Animate
    }
}

/// A program in motion without end: by the clock (`quick`), or by its ticks.
struct Roller {
    quick: bool,
    ticks: &'static core::sync::atomic::AtomicU32,
}

impl rp_app::Program for Roller {
    fn title(&self) -> &'static str {
        "Roller"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn quick(&self) -> bool {
        self.quick
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        self.ticks
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        rp_app::Reply::Animate
    }
}

/// A program whose answers move one small clock on a page of its own.
struct Clocked(u16);

impl Clocked {
    const CLOCK: Rect = Rect {
        x: 40,
        y: 300,
        w: 60,
        h: 20,
    };
}

impl rp_app::Program for Clocked {
    fn title(&self) -> &'static str {
        "Clocked"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, f: &mut Frame, _cx: &rp_app::Ctx) {
        f.push(Cmd::Fill {
            r: Rect::new(20, 100, 440, 160),
            color: 0x8040_4040,
        });
        f.push(Cmd::Fill {
            r: Self::CLOCK,
            color: 0xFF00_0000 | u32::from(self.0),
        });
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn net_answer(&mut self, _ok: bool, body: &[u8], _cx: &rp_app::Ctx) -> rp_app::Reply {
        self.0 += body.len() as u16;
        rp_app::Reply::Redraw
    }
}

/// The X51v, today-0141: each answer about the song playing drew Music's
/// whole page again (38 ms; its hero skipped two frames a second). An
/// answer draws where the page changed, as an event does.
#[test]
fn an_answer_draws_only_what_it_changed() {
    let mut s = shell(true);
    s.open_program(Box::leak(Box::new(Clocked(1))));
    let _ = drawn(&mut s);
    let _ = drawn(&mut s);
    s.program_net(true, b"1");
    assert!(s.needs_frame());
    let f = drawn(&mut s);
    assert!(!f.dirty().is_empty(), "the clock moved");
    for r in f.dirty() {
        assert_eq!(Clocked::CLOCK.intersect(r), *r, "{r:?} is past the clock");
    }
    s.program_net(true, b"");
    let f = drawn(&mut s);
    assert!(f.dirty().is_empty(), "nothing changed: {:?}", f.dirty());
}

/// R801: what moves by the clock is stepped every 16 ms (a flick and the
/// hero ran at 33 fps at best); what counts its ticks keeps its 30.
#[test]
fn motion_by_the_clock_steps_a_frame_of_the_screen() {
    for (quick, steps) in [(true, 55..=63), (false, 30..=34)] {
        let ticks = Box::leak(Box::new(core::sync::atomic::AtomicU32::new(0)));
        let mut s = shell(true);
        s.open_program_n(
            rp_app::system::MUSIC,
            Box::leak(Box::new(Roller { quick, ticks })),
        );
        drawn(&mut s);
        let _ = s.tick(10_000);
        let _ = s.input(Input::Key(Key::Enter));
        ticks.store(0, core::sync::atomic::Ordering::Relaxed);
        for t in 1..=1_000u32 {
            let _ = s.tick(10_000 + t);
        }
        let n = ticks.load(core::sync::atomic::Ordering::Relaxed);
        assert!(steps.contains(&n), "quick {quick}: {n} steps in a second");
    }
}

/// R1111: the image grades what a page moves by itself only where the page
/// says it moves: never a clock that ticks, a page only stepped by its
/// ticks, or the radar's loop, which has a pace of its own.
#[test]
fn only_a_page_that_says_so_moves_by_itself() {
    let roller = |quick| {
        let ticks = Box::leak(Box::new(core::sync::atomic::AtomicU32::new(0)));
        let mut s = shell(true);
        s.open_program_n(
            rp_app::system::MUSIC,
            Box::leak(Box::new(Roller { quick, ticks })),
        );
        drawn(&mut s);
        s
    };
    assert_eq!(roller(true).page_moves(), Some("Music"));
    assert_eq!(roller(false).page_moves(), None);
    // A clock.
    let mut s = shell(true);
    s.open_program(Box::leak(Box::new(Clocked(1))));
    for t in 0..40 {
        s.program_net(true, b"1");
        let _ = s.tick(t * 30);
        drawn(&mut s);
        assert_eq!(s.page_moves(), None);
    }
    // The radar playing, every step of its loop.
    let mut s = weather(weather_app::RADAR);
    s.radar_play = true;
    for t in 0..100 {
        let _ = s.tick(20_000 + t * 30);
        drawn(&mut s);
        assert_eq!(s.page_moves(), None);
    }
    // ... with a moving app still open behind it.
    let mut s = roller(true);
    s.screen = Screen::Weather;
    assert_eq!(s.page_moves(), None);
}

/// R1049: a program's word for the player is taken while its own card
/// question is still out, and the answer reaches it.
#[test]
fn a_word_for_the_player_never_waits_on_a_card_question() {
    struct Both {
        word: bool,
        answers: &'static core::sync::atomic::AtomicU32,
    }
    impl rp_app::Program for Both {
        fn title(&self) -> &'static str {
            "Both"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
        fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
        fn card_ask(&mut self) -> Option<rp_app::NetAsk> {
            Some(rp_app::NetAsk {
                what: b"CARDFILES",
                arg: rp_app::Text::of(b"mus"),
            })
        }
        fn player_waits(&self) -> bool {
            self.word
        }
        fn player_ask(&mut self) -> Option<rp_app::NetAsk> {
            core::mem::take(&mut self.word).then(|| rp_app::NetAsk {
                what: b"CARDPLAY",
                arg: rp_app::Text::of(b"pause"),
            })
        }
        fn net_answer(&mut self, ok: bool, body: &[u8], _cx: &rp_app::Ctx) -> rp_app::Reply {
            assert_eq!((ok, body), (true, &b"H 0"[..]));
            self.answers
                .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            rp_app::Reply::Redraw
        }
    }
    static ANSWERS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
    let mut s = shell(true);
    s.open_program(Box::leak(Box::new(Both {
        word: true,
        answers: &ANSWERS,
    })));
    drawn(&mut s);
    assert!(s.card_ask().is_some(), "a card question out");
    let (what, arg) = s.player_ask().expect("the word, now");
    assert_eq!((what, arg.get()), (&b"CARDPLAY"[..], &b"pause"[..]));
    s.player_answer(true, b"H 0");
    assert_eq!(ANSWERS.load(core::sync::atomic::Ordering::Relaxed), 1);
    assert!(s.player_ask().is_none());
}

/// Motion a card answer starts gets its steps, as an event's does (the
/// Music deck's record stayed in its sleeve: the answer's Animate was
/// taken for a plain redraw, 2026-12-12).
#[test]
fn motion_an_answer_starts_gets_its_steps() {
    let mut s = shell(true);
    s.open_program(Box::leak(Box::new(Mover { asked: false })));
    drawn(&mut s);
    assert!(s.card_ask().is_some());
    s.card_answer(true, b"P 0 0 0");
    for t in 0..10u32 {
        let _ = s.tick(10_000 + t * 40);
    }
    let ticks = MOVER_TICKS.load(core::sync::atomic::Ordering::Relaxed);
    assert_eq!(ticks, 3, "three steps, then it stopped asking");
}

#[test]
fn an_app_runs_in_its_own_opaque_window() {
    use rp_weather::settings::Appearance;
    // R201 (2026-11-14): no wallpaper behind an app. The renderers'
    // floor covers its whole area, opaque, in both looks; off an app the
    // wallpaper is back.
    for body in [WindowBody::Solid, WindowBody::Aero, WindowBody::Tinted] {
        for look in [Appearance::Light, Appearance::Dark] {
            let mut s = shell(true);
            s.set_appearance(look);
            s.set_window_body(body);
            assert_eq!(s.floor(), None);
            s.open_program(Box::leak(Box::new(Plain)));
            let (r, left, right) = s.floor().expect("an app's window");
            assert_eq!(r, Rect::new(0, 0, W, H));
            assert_eq!((left >> 24, right >> 24), (0xFF, 0xFF), "{body:?} {look:?}");
            if body == WindowBody::Solid {
                assert_eq!(left, right);
            }
        }
    }
}

#[test]
fn only_an_apps_frames_carry_its_window() {
    // The device run of emu-apps, 2026-11-14: Today composed ahead while
    // an app was up came back on the app's window, not the wallpaper. The
    // floor is the frame's: an app's frames carry it, Today's drawn ahead
    // (and every other screen's) don't.
    let mut s = shell(true);
    s.keep_today_list(std::vec![0; LIST_WORDS].leak());
    let today = drawn(&mut s);
    assert_eq!(today.floor(), None);
    s.open_program(Box::leak(Box::new(Plain)));
    let app = drawn(&mut s);
    assert!(app.floor().is_some());
    let mut ahead = Frame::new();
    ahead.set_floor(app.floor());
    let _ = s.today_ahead(&mut ahead);
    assert_eq!(ahead.floor(), None);
}

#[test]
fn the_start_menu_and_banner_go_over_an_app() {
    // 2026-11-14. Over an app the menu is drawn after the app's
    // content.
    let mut s = shell(true);
    s.open_program(Box::leak(Box::new(Plain)));
    tap(&mut s, START_BOX);
    assert!(s.menu_open);
    let f = drawn(&mut s);
    let cmds: std::vec::Vec<&Cmd> = f.cmds().collect();
    let app = cmds
        .iter()
        .position(|c| {
            matches!(
                c,
                Cmd::Fill {
                    color: 0x8040_4040,
                    ..
                }
            )
        })
        .expect("the app's card");
    let menu = s.menu_rect();
    let last_menu = cmds
        .iter()
        .rposition(|c| c.bounds(&f).intersect(&menu) == menu)
        .expect("the menu's glass");
    assert!(
        last_menu > app,
        "the menu ({last_menu}) under the app ({app})"
    );
}

#[test]
fn the_program_buttons_open_their_apps_from_anywhere() {
    // 2026-11-14.
    let mut s = shell(true);
    s.use_programs(true);
    assert_eq!(s.input(Input::Key(Key::Calendar)), Action::OpenProgram(0));
    // From inside another app: it is closed first.
    s.open_program(Box::leak(Box::new(Plain)));
    assert_eq!(s.input(Input::Key(Key::Contacts)), Action::OpenProgram(1));
    assert_eq!(s.screen(), Screen::Today);
    // Its own button with the app open is the app's: not opened again.
    struct Cal(std::rc::Rc<core::cell::Cell<u32>>);
    impl rp_app::Program for Cal {
        fn title(&self) -> &'static str {
            "Calendar"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("Back", "")
        }
        fn draw(&mut self, _: &mut rp_app::Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, e: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            if e == rp_app::Event::Key(rp_app::Key::App) {
                self.0.set(self.0.get() + 1);
            }
            rp_app::Reply::Redraw
        }
    }
    let presses = std::rc::Rc::new(core::cell::Cell::new(0));
    s.open_program(Box::leak(Box::new(Cal(presses.clone()))));
    assert_ne!(s.input(Input::Key(Key::Calendar)), Action::OpenProgram(0));
    assert_eq!((presses.get(), s.screen()), (1, Screen::Program));
    assert_eq!(s.input(Input::Key(Key::Contacts)), Action::OpenProgram(1));
    // The D-pad reaches Start from inside an app: up, where the app has
    // nothing higher, lands on it; down gives the arrows back; the centre
    // opens the menu.
    s.open_program(Box::leak(Box::new(Plain)));
    s.input(Input::Key(Key::Up));
    assert_eq!(s.focus, Some(Target::Start));
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus, None);
    s.input(Input::Key(Key::Up));
    s.input(Input::Key(Key::Enter));
    assert!(s.menu_open, "the Start menu from the D-pad, in an app");
    s.input(Input::Key(Key::Home));
    // Record: Notes on a new note.
    assert_eq!(s.input(Input::Key(Key::Record)), Action::OpenProgram(3));
    assert_eq!(s.take_intent(), rp_app::INTENT_NEW);
    // Without programs they do nothing.
    let mut s = shell(true);
    assert_eq!(s.input(Input::Key(Key::Calendar)), Action::Nothing);
}

/// A program that asks the picture store for a ring each time it draws
/// for the first time (as Calendar's and Tasks' homes do).
#[derive(Default)]
struct Ringed {
    ring: Option<rp_app::Pic>,
    got: std::rc::Rc<core::cell::Cell<bool>>,
}

impl rp_app::Program for Ringed {
    fn title(&self) -> &'static str {
        "Ringed"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, cx: &rp_app::Ctx) {
        if self.ring.is_none() {
            self.ring = cx.pics.and_then(|p| p.alloc(4, 4));
            self.got.set(self.ring.is_some());
        }
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

#[test]
fn a_closed_app_gives_its_pictures_back() {
    // emu-apps, 2026-11-14: the second Calendar found no slot for its
    // ring: programs kept their pictures after closing. Open and close an
    // app more times than the store has slots: each still gets its picture,
    // and the shell's own pictures are untouched.
    let mut s = shell(true);
    let pics = store();
    s.give_pics(pics);
    let before = pics.used();
    for round in 0..(pics.slots() + 4) {
        let p: &'static mut Ringed = Box::leak(Box::default());
        let got = p.got.clone();
        s.open_program(p);
        let _ = drawn(&mut s);
        assert!(got.get(), "round {round}: no slot left");
        s.input(Input::Key(Key::Home));
        assert_eq!(pics.used(), before, "round {round}");
    }
}

/// A task with a time is reminded of at its time, while it is not done,
/// and its banner opens Tasks (the user on the X51v, 2026-11-15).
#[test]
fn a_task_with_a_time_brings_the_banner_at_its_time() {
    use rp_pim::date::{self, Date};
    use rp_pim::store::{Kind, tag};
    let mut s = shell(true);
    s.use_programs(true);
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.set_year(2024);
    let at = |h: u8, m: u8| Time {
        hour: h,
        minute: m,
        weekday: 0,
        day: 1,
        month: 1,
    };
    s.set_time(at(14, 40));
    let day = date::days_from(Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    let (bank, done) = {
        let p = s.pim().unwrap();
        p.load_start(None);
        let when = (date::start_of(day) + 15 * 60).to_le_bytes();
        let bank = p
            .put(
                Kind::Task,
                None,
                &[(tag::TITLE, b"Call the bank"), (tag::REMIND_AT, &when)],
            )
            .unwrap();
        // One done already, and one with no time: neither reminds.
        let done = p
            .put(
                Kind::Task,
                None,
                &[
                    (tag::TITLE, b"Done one"),
                    (tag::REMIND_AT, &when),
                    (tag::DONE, &when),
                ],
            )
            .unwrap();
        p.put(Kind::Task, None, &[(tag::TITLE, b"No time")])
            .unwrap();
        (bank, done)
    };
    s.pim_loaded();
    s.set_time(at(14, 59));
    assert!(!s.reminder_shown());
    s.set_time(at(15, 0));
    assert!(s.reminder_shown(), "at its time");
    let _ = (bank, done);
    // Open goes to Tasks (program 2), not Calendar.
    s.input(Input::PenDown {
        x: crate::apps::preview::REMINDER_OPEN.x + 5,
        y: crate::apps::preview::REMINDER_OPEN.y + 5,
    });
    assert_eq!(
        s.input(Input::PenUp {
            x: crate::apps::preview::REMINDER_OPEN.x + 5,
            y: crate::apps::preview::REMINDER_OPEN.y + 5,
        }),
        Action::OpenProgram(2)
    );
    s.set_time(at(15, 5));
    assert!(!s.reminder_shown(), "the done one never reminded");
}

/// A program with a question for the network (the address typed, as
/// Contacts asks).
struct Asker(bool);

impl rp_app::Program for Asker {
    fn title(&self) -> &'static str {
        "Asker"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn net_ask(&mut self) -> Option<rp_app::NetAsk> {
        (!core::mem::replace(&mut self.0, true)).then(|| rp_app::NetAsk {
            what: b"ADDR",
            arg: rp_app::Text::of(b"410 Pi"),
        })
    }
}

#[test]
fn every_question_is_one_whole_line() {
    // The X51v, 2026-11-15: a program's question had no line end, so the
    // relay read it run together with Weather's next one and refused both
    // ("REFUSED 400 not an address"): no address, money rate or calendar
    // was ever answered on the device. Every question sent, a program's
    // and each of Weather's, is one line: a newline at its end and nowhere
    // else.
    let whole = |l: &[u8]| l.iter().position(|&c| c == 10) == Some(l.len() - 1);
    let mut s = shell(true);
    while let Some(q) = s.next_ask() {
        assert!(whole(q.line()), "{:?}", core::str::from_utf8(q.line()));
        s.net_answer(false, b"");
    }
    s.open_program(Box::leak(Box::new(Asker(false))));
    let mut asked = false;
    while let Some(q) = s.next_ask() {
        assert!(whole(q.line()), "{:?}", core::str::from_utf8(q.line()));
        asked |= q.line() == b"RPNET ADDR 410 Pi\n";
        s.net_answer(false, b"");
    }
    assert!(asked, "the program's question was sent");
}

/// The frame's use of the renderer's layers, if any.
fn layer_op(f: &Frame) -> Option<rp_draw::LayerOp> {
    f.cmds().find_map(|c| match *c {
        Cmd::Layers { op } => Some(op),
        _ => None,
    })
}

/// An opening's frames after its capture, ticked every 16 ms from `t`:
/// each Show's card (its `from` the card, the title bar beside it, and
/// nothing marked to draw), until the landing frame.
fn opening_steps(s: &mut Shell, t: u32) -> std::vec::Vec<Rect> {
    let mut cards = std::vec::Vec::new();
    for ms in (t..t + 2 * weather_app::ANIM_MS).step_by(16) {
        assert_eq!(s.tick(ms), Action::Redraw, "every step a frame");
        let f = drawn(s);
        match layer_op(&f) {
            Some(rp_draw::LayerOp::Show {
                card,
                from,
                arriving_in_card,
                band,
            }) => {
                // The whole window, scaled into the card.
                assert!(arriving_in_card && u16::from(band) == TITLE.h);
                assert_eq!(from, Rect::new(0, TITLE.h, W, H - TITLE.h));
                assert!(f.dirty().is_empty(), "nothing drawn: {:?}", f.dirty());
                cards.push(card);
            }
            Some(rp_draw::LayerOp::Land) => {
                assert!(f.dirty().is_empty(), "nothing drawn to land");
                return cards;
            }
            op => panic!("{op:?} at {ms} ms"),
        }
    }
    panic!("never landed");
}

#[test]
fn an_app_opens_out_of_today_on_the_layers() {
    use rp_draw::LayerOp;
    // The user on the X51v, 2026-11-15: an app opens out of Today as
    // Weather does, its window growing from the touch; 2026-11-24 (every
    // step drew the app again: R395). Now: the app captured into layer B
    // in two frames (the screen as it was kept in A, nothing shown), then
    // the window grows showing B's part of it, nothing drawn, then B
    // lands. A renderer without layers: the app at once.
    let mut s = shell(true);
    s.tick(1_000);
    let _ = drawn(&mut s);
    s.open_program(Box::leak(Box::new(Plain)));
    assert!(!s.opening_app(), "at once without layers");
    let f = drawn(&mut s);
    assert_eq!(layer_op(&f), None);
    assert!(f.dirty().contains(&Rect::new(0, 0, W, H)), "whole");
    let mut s = shell(true);
    s.use_layers(true);
    // (The window's look, kept beside the opening in depth.)
    s.open_in_depth(false);
    s.tick(1_000);
    let _ = drawn(&mut s);
    s.input(Input::PenUp { x: 100, y: 300 });
    s.open_program(Box::leak(Box::new(Plain)));
    let first = s.prog_window().expect("opening");
    // The window's own shape (480 x 600) round the touch, as wide as the
    // tile: 96 x 120 centred on y 300.
    assert_eq!(first, Rect::new(52, 240, 96, 120));
    // Drawn whole into its layer: the floor is the whole screen's.
    assert_eq!(s.floor().map(|f| f.0), Some(Rect::new(0, 0, W, H)));
    // The capture: the whole app, a band of rows a frame from the top, the
    // clock not running (the window where it began).
    let f = drawn(&mut s);
    let of = CAPTURE_PARTS;
    assert_eq!(layer_op(&f), Some(LayerOp::Capture { part: 0, of }));
    assert!(f.dirty().contains(&Rect::new(0, 0, W, H)));
    assert!(s.animating());
    for part in 1..of {
        assert_eq!(s.tick(1_100 + u32::from(part) * 100), Action::Redraw);
        let f = drawn(&mut s);
        assert_eq!(layer_op(&f), Some(LayerOp::Capture { part, of }));
        assert!(f.dirty().is_empty(), "the same list: nothing of its own");
        assert_eq!(s.prog_window(), Some(first));
    }
    assert_eq!(s.open_step(), Some(OpenStep::Show));
    // The steps: from the touch, only ever larger, to the whole window.
    let cards = opening_steps(&mut s, 1_516);
    // 300 ms at 16 ms a frame.
    assert!(cards.len() > 15, "{} steps", cards.len());
    assert_eq!(cards[0], first, "the first step where it began");
    for w in cards.windows(2) {
        assert_eq!(w[1].union(&w[0]), w[1], "the window only grows");
    }
    // The last step within a frame's 2 px of the whole window (the spring
    // reaches it exactly at the end, where it lands).
    let last = *cards.last().unwrap();
    let whole = Rect::new(0, TITLE.h, W, H - TITLE.h);
    assert_eq!(whole.union(&last), whole);
    assert!(last.w + 2 >= whole.w && last.h + 2 >= whole.h, "{last:?}");
    // Landed: nothing more, and the next frame draws nothing again.
    assert!(!s.opening_app() && !s.animating());
    assert_eq!(s.prog_window(), None);
    let f = drawn(&mut s);
    assert_eq!(layer_op(&f), None);
    assert!(f.dirty().is_empty(), "nothing drawn again: {:?}", f.dirty());
}

#[test]
fn an_app_opens_in_depth_the_same_from_anywhere() {
    use rp_draw::LayerOp;
    // 2026-12-05, apps open from the Start menu, buttons, icons and cards;
    // the pick, "4": the screen sinks back and dims, the app comes forward
    // and fades in. One motion wherever the stylus was and whatever was
    // left (Today or another app): the capture as before, then depth
    // frames going only forward for the motion's length, then the landing.
    let run = |tap: Option<(u16, u16)>, from_app: bool| {
        let mut s = shell(true);
        s.use_layers(true);
        s.use_programs(true);
        s.tick(1_000);
        let _ = drawn(&mut s);
        if from_app {
            s.open_program(Box::leak(Box::new(Plain)));
            s.settle();
            let _ = drawn(&mut s);
            assert!(!s.opening_app());
        }
        if let Some((x, y)) = tap {
            s.input(Input::PenUp { x, y });
        }
        s.tick(5_000);
        s.open_program(Box::leak(Box::new(Plain)));
        let of = CAPTURE_PARTS;
        for part in 0..of {
            if part > 0 {
                assert_eq!(s.tick(5_000 + u32::from(part) * 16), Action::Redraw);
            }
            assert_eq!(
                layer_op(&drawn(&mut s)),
                Some(LayerOp::Capture { part, of })
            );
        }
        let mut steps = std::vec::Vec::new();
        for ms in (5_100..6_000).step_by(16) {
            assert_eq!(s.tick(ms), Action::Redraw, "every step a frame");
            match layer_op(&drawn(&mut s)) {
                Some(LayerOp::Depth { p, back }) => {
                    assert!(!back);
                    steps.push((ms - 5_100, p));
                }
                Some(LayerOp::Land) => break,
                op => panic!("{op:?} at {ms} ms"),
            }
        }
        assert!(!s.opening_app() && !s.animating(), "landed");
        let f = drawn(&mut s);
        assert_eq!(layer_op(&f), None);
        assert!(f.dirty().is_empty(), "nothing drawn again: {:?}", f.dirty());
        steps
    };
    let steps = run(Some((100, 300)), false);
    // From rest, only forward, whole by the motion's length, landed a
    // frame or two after it: a quarter of a second, not seven tenths.
    assert_eq!(steps[0].1, 0);
    assert!(steps.windows(2).all(|w| w[1].1 >= w[0].1));
    let (last_ms, last_p) = *steps.last().unwrap();
    assert_eq!(last_p, 255);
    assert!(
        (rp_draw::depth::MS..rp_draw::depth::MS + 50).contains(&last_ms),
        "{last_ms} ms"
    );
    // The same from a corner, with no touch at all (a button), and over
    // another app.
    assert_eq!(run(Some((470, 40)), false), steps);
    assert_eq!(run(None, false), steps);
    assert_eq!(run(None, true), steps);
}

/// R763: the Music app's Back to the Music page: the pages program opens
/// as an app closes (captured whole in one frame, then depth frames marked
/// `back`, then the landing), and stays open: it is the screen now.
#[test]
fn a_page_gone_back_to_opens_in_depth_backwards() {
    use rp_draw::LayerOp;
    let mut s = shell(true);
    s.use_layers(true);
    s.use_programs(true);
    s.tick(1_000);
    let _ = drawn(&mut s);
    s.open_program(Box::leak(Box::new(Plain)));
    s.settle();
    let _ = drawn(&mut s);
    s.tick(5_000);
    assert_eq!(
        s.open_place(rp_app::system::Place::PageBack(2)),
        Action::OpenProgram(rp_app::system::PAGES)
    );
    // (the caller loads the pages program, on the Music page)
    s.open_program(Box::leak(Box::new(Plain)));
    assert_eq!(s.screen(), Screen::Program);
    assert!(s.closing_app(), "backwards");
    assert_eq!(
        layer_op(&drawn(&mut s)),
        Some(LayerOp::Capture { part: 0, of: 1 })
    );
    let mut steps = 0;
    for ms in (5_016..6_000).step_by(16) {
        assert_eq!(s.tick(ms), Action::Redraw, "every step a frame");
        match layer_op(&drawn(&mut s)) {
            Some(LayerOp::Depth { back, .. }) => {
                assert!(back);
                steps += 1;
            }
            Some(LayerOp::Land) => break,
            op => panic!("{op:?} at {ms} ms"),
        }
    }
    assert!(steps > 8, "{steps} steps");
    assert!(!s.opening_app() && !s.closing_app());
    assert_eq!(s.screen(), Screen::Program, "the page is the screen");
    // the next program opened forward again
    s.tick(7_000);
    s.open_program(Box::leak(Box::new(Plain)));
    assert!(s.opening_app() && !s.closing_app());
}

#[test]
fn an_app_closes_in_depth_backwards() {
    use rp_draw::LayerOp;
    // The pick "4", 2026-12-05. Home from an app: Today captured in one
    // frame (its kept picture is the renderer's base), then depth frames
    // marked `back` for the motion's length, then the landing on Today,
    // nothing drawn again.
    let mut s = shell(true);
    s.use_layers(true);
    s.use_programs(true);
    s.tick(1_000);
    let _ = drawn(&mut s);
    s.open_program(Box::leak(Box::new(Plain)));
    s.settle();
    let _ = drawn(&mut s);
    s.tick(5_000);
    s.input(Input::Key(Key::Home));
    assert_eq!(s.screen(), Screen::Today);
    assert!(s.closing_app() && s.animating());
    assert_eq!(
        layer_op(&drawn(&mut s)),
        Some(LayerOp::Capture { part: 0, of: 1 })
    );
    let mut steps = std::vec::Vec::new();
    for ms in (5_016..6_000).step_by(16) {
        assert_eq!(s.tick(ms), Action::Redraw, "every step a frame");
        match layer_op(&drawn(&mut s)) {
            Some(LayerOp::Depth { p, back }) => {
                assert!(back);
                steps.push((ms - 5_016, p));
            }
            Some(LayerOp::Land) => break,
            op => panic!("{op:?} at {ms} ms"),
        }
    }
    assert!(!s.opening_app() && !s.closing_app() && !s.animating());
    assert_eq!(steps[0].1, 0);
    assert!(steps.windows(2).all(|w| w[1].1 >= w[0].1));
    let (last_ms, last_p) = *steps.last().unwrap();
    assert_eq!(last_p, 255);
    assert!((rp_draw::depth::MS..rp_draw::depth::MS + 50).contains(&last_ms));
    let f = drawn(&mut s);
    assert_eq!(layer_op(&f), None);
    assert!(f.dirty().is_empty(), "nothing drawn again: {:?}", f.dirty());

    // Another app opened as this one closes: the closing gives way to the
    // opening (never two motions).
    s.open_program(Box::leak(Box::new(Plain)));
    s.settle();
    let _ = drawn(&mut s);
    s.tick(7_000);
    s.input(Input::Key(Key::Home));
    let _ = drawn(&mut s);
    s.open_program(Box::leak(Box::new(Plain)));
    assert!(s.opening_app() && !s.closing_app());
    assert_eq!(
        layer_op(&drawn(&mut s)),
        Some(LayerOp::Capture {
            part: 0,
            of: CAPTURE_PARTS
        })
    );
    // With the window look (the switch off) closing is at once, as before.
    let mut s = shell(true);
    s.use_layers(true);
    s.use_programs(true);
    s.open_in_depth(false);
    s.tick(1_000);
    let _ = drawn(&mut s);
    s.open_program(Box::leak(Box::new(Plain)));
    s.settle();
    let _ = drawn(&mut s);
    s.input(Input::Key(Key::Home));
    assert!(!s.opening_app());
}

#[test]
fn one_app_comes_over_another_from_the_right_edge() {
    use rp_draw::LayerOp;
    // The user on the X51v, 2026-11-15. An app's button pressed in another
    // app: the new one's window is the screen's right edge growing left,
    // its right side never leaving the edge, over the old app (layer A)
    // until it is open, in half the time.
    let mut s = shell(true);
    s.use_layers(true);
    s.open_in_depth(false);
    s.use_programs(true);
    s.tick(1_000);
    s.open_program(Box::leak(Box::new(Plain)));
    s.settle();
    let _ = drawn(&mut s);
    assert!(!s.opening_app());
    s.tick(5_000);
    assert!(matches!(
        s.input(Input::Key(Key::Calendar)),
        Action::OpenProgram(_)
    ));
    s.open_program(Box::leak(Box::new(Plain)));
    let first = s.prog_window().expect("opening");
    assert_eq!(first, Rect::new(W - 8, TITLE.h, 8, H - TITLE.h));
    let of = CAPTURE_PARTS;
    for part in 0..of {
        if part > 0 {
            s.tick(5_000 + u32::from(part) * 16);
        }
        assert_eq!(
            layer_op(&drawn(&mut s)),
            Some(LayerOp::Capture { part, of })
        );
    }
    let cards = opening_steps(&mut s, 5_100);
    for w in &cards {
        assert_eq!((w.right(), w.y, w.h), (W, TITLE.h, H - TITLE.h));
    }
    let n = cards.len() as u32;
    assert!(
        n * 16 <= weather_app::ANIM_MS / 2 + 16,
        "open in half the time: {n} steps"
    );
    // From the Start menu an app opens out of the menu's sheet.
    let mut s = shell(true);
    s.use_layers(true);
    s.use_programs(true);
    s.tick(1_000);
    let _ = drawn(&mut s);
    tap(&mut s, START);
    let sheet = s.menu_rect();
    s.input(Input::PenDown {
        x: 60,
        y: Shell::menu_entry(1).y + 4,
    });
    let a = s.input(Input::PenUp {
        x: 60,
        y: Shell::menu_entry(1).y + 4,
    });
    assert!(matches!(a, Action::OpenProgram(_)), "{a:?}");
    s.open_program(Box::leak(Box::new(Plain)));
    assert_eq!(s.prog_window(), Some(sheet));
}

/// A program that changes what it draws when touched.
struct Toggle(bool);

impl rp_app::Program for Toggle {
    fn title(&self) -> &'static str {
        "Toggle"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, f: &mut Frame, _cx: &rp_app::Ctx) {
        f.push(Cmd::Fill {
            r: Rect::new(20, 100, 200, 40),
            color: if self.0 { 0xFF80_4040 } else { 0xFF40_4080 },
        });
    }
    fn event(&mut self, e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        if matches!(e, rp_app::Event::PenUp { .. }) {
            self.0 = !self.0;
            rp_app::Reply::Redraw
        } else {
            rp_app::Reply::Nothing
        }
    }
}

#[test]
fn an_opening_that_anything_changes_under_ends_drawn_whole() {
    // What the layers hold is the app as captured: a change under it (a
    // tap the app answers, the clock's minute in the title bar) would never
    // show if the opening went on and landed B. It ends at once instead,
    // the screen drawn whole, never a stale picture; the pen never waits.
    let opened = |s: &mut Shell| {
        s.use_layers(true);
        s.tick(1_000);
        let _ = drawn(s);
        s.open_program(Box::leak(Box::new(Toggle(false))));
        let _ = drawn(s);
        for part in 1..=CAPTURE_PARTS {
            s.tick(1_000 + u32::from(part) * 16);
            let _ = drawn(s);
        }
        s.tick(1_100);
        let f = drawn(s);
        assert!(matches!(layer_op(&f), Some(rp_draw::LayerOp::Depth { .. })));
    };
    // A tap the app answers.
    let mut s = shell(true);
    opened(&mut s);
    s.input(Input::PenDown { x: 240, y: 300 });
    s.input(Input::PenUp { x: 240, y: 300 });
    s.tick(1_116);
    let f = drawn(&mut s);
    assert_eq!(layer_op(&f), None, "the opening ended");
    assert!(f.dirty().contains(&Rect::new(0, 0, W, H)), "drawn whole");
    assert!(!s.opening_app());
    // The clock's minute (the title bar is in layer B too).
    let mut s = shell(true);
    opened(&mut s);
    s.set_time(Time {
        hour: 11,
        minute: 7,
        weekday: 1,
        day: 13,
        month: 10,
    });
    s.tick(1_116);
    let f = drawn(&mut s);
    assert_eq!(layer_op(&f), None);
    assert!(f.dirty().contains(&Rect::new(0, 0, W, H)));
    // Mid-capture too, and settled: the app whole at once.
    let mut s = shell(true);
    s.use_layers(true);
    s.tick(1_000);
    let _ = drawn(&mut s);
    s.open_program(Box::leak(Box::new(Toggle(false))));
    let _ = drawn(&mut s);
    s.settle();
    assert!(!s.opening_app());
    let f = drawn(&mut s);
    assert_eq!(layer_op(&f), None);
    assert!(f.dirty().contains(&Rect::new(0, 0, W, H)));
}

#[test]
fn a_reminder_made_after_its_time_shows_at_once_and_once() {
    // The user on the X51v, 2026-11-15: an alarm set in Calendar. An
    // appointment ten minutes off with its alert a quarter of an hour
    // before: the alert's time is past as it is made, and only times
    // still to come were looked for.
    use rp_pim::date::{self, Date};
    use rp_pim::store::{Kind, tag};
    let mut s = shell(true);
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.set_year(2024);
    let at = |h: u8, m: u8| Time {
        hour: h,
        minute: m,
        weekday: 0,
        day: 1,
        month: 1,
    };
    s.set_time(at(14, 49));
    s.pim().unwrap().load_start(None);
    s.pim_loaded();
    assert!(!s.reminder_shown());
    let day = date::days_from(Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    let put = |s: &mut Shell, title: &[u8], h: u32, m: u32, lead: u32| {
        let start = (date::start_of(day) + h * 60 + m).to_le_bytes();
        s.pim()
            .unwrap()
            .put(
                Kind::Appointment,
                None,
                &[
                    (tag::TITLE, title),
                    (tag::START, &start),
                    (tag::REMIND, &lead.to_le_bytes()),
                ],
            )
            .unwrap();
    };
    put(&mut s, b"Dentist", 15, 0, 15);
    s.set_time(at(14, 50));
    assert!(s.reminder_shown(), "reminded at the next minute");
    assert!(s.take_chime().is_some(), "with its sound");
    tap(&mut s, crate::apps::preview::REMINDER_DISMISS);
    assert!(!s.reminder_shown());
    // Another record made: the one answered stays away; one whose alert
    // was hours ago, or that is over, is not brought up.
    put(&mut s, b"Long ago", 16, 0, 600);
    put(&mut s, b"Over", 13, 0, 0);
    s.set_time(at(14, 51));
    assert!(!s.reminder_shown());
    assert!(s.take_chime().is_none());
    // One at its start, to the minute.
    put(&mut s, b"Alarm", 14, 53, 0);
    s.set_time(at(14, 52));
    assert!(!s.reminder_shown());
    s.set_time(at(14, 53));
    assert!(s.reminder_shown());
    assert!(s.take_chime().is_some());
}

#[test]
fn a_clear_stays_a_clear_in_every_look() {
    // A program's fill of nothing means "the window here" (rp_draw::CLEAR):
    // the light look's pass made it glass, and Calendar's zoom card showed
    // the month through the day (2026-11-23, its preview).
    for style in [
        LightStyle::Grey,
        LightStyle::Frosted,
        LightStyle::Tonal,
        LightStyle::Washed,
        LightStyle::Window,
    ] {
        assert_eq!(look_color(rp_draw::CLEAR, false, style), rp_draw::CLEAR);
        assert_eq!(look_color(rp_draw::CLEAR, true, style), rp_draw::CLEAR);
    }
}

/// A program that wants a map (Contacts' address), and what it was lent.
struct Mapper {
    ask: Option<rp_app::MapAsk>,
    got: std::rc::Rc<core::cell::Cell<Option<Option<Pic>>>>,
}

impl rp_app::Program for Mapper {
    fn title(&self) -> &'static str {
        "Mapper"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn map_ask(&self) -> Option<rp_app::MapAsk> {
        self.ask
    }
    fn map_answer(
        &mut self,
        _ask: rp_app::MapAsk,
        map: Option<Pic>,
        _cx: &rp_app::Ctx,
    ) -> rp_app::Reply {
        self.got.set(Some(map));
        rp_app::Reply::Redraw
    }
}

#[test]
fn a_programs_map_is_the_radars_coloured_into_its_picture() {
    // contacts-rule0.md "Where they are" (group E): the program names a
    // place; the shell asks the device (its RAM, its card), else the relay
    // for the radar's layers there; the layers come back coloured in the
    // look shown into the program's 16-bit picture, the place at its middle.
    const CLASSES: [(u16, u16, u8); 1] = [(rp_app::kit::MAP_PIC.0 / 2, rp_app::kit::MAP_PIC.1, 1)];
    let pics: &'static rp_draw::pics::Pics<'static> =
        Box::leak(Box::new(rp_draw::pics::Pics::new(
            Box::leak(vec![0; rp_draw::pics::Pics::words(&CLASSES)].into_boxed_slice()),
            &CLASSES,
        )));
    let mut s = shell(true);
    s.give_pics(pics);
    let got = std::rc::Rc::new(core::cell::Cell::new(None));
    let ask = rp_app::MapAsk {
        lat: 38_887_100,
        lon: -77_094_700,
        zoom: 10,
    };
    s.open_program(Box::leak(Box::new(Mapper {
        ask: Some(ask),
        got: got.clone(),
    })));
    // The device is asked once, by the radar's key (thousandths, rounded).
    let key = rp_weather::mapcard::Key {
        lat: 38_887,
        lon: -77_095,
        zoom: 10,
    };
    assert_eq!(s.prog_map_wanted(), Some(key));
    assert_eq!(s.prog_map_key(), Some(key));
    // Not on its card: the relay is asked for the radar's layers there.
    s.prog_map_card(None);
    assert_eq!(s.prog_map_wanted(), None, "asked once");
    let q = loop {
        let q = s.next_ask().expect("the map asked");
        if q.ask == crate::weather_net::Ask::ProgMap {
            break q;
        }
        s.net_answer(false, b"");
    };
    assert_eq!(q.line(), b"RPNET LAYERS 38.887 -77.095 10\n");
    assert!(q.tile.is_some_and(|t| t.0.is_none()), "taken as a map");
    assert!(s.layers_for_program());
    assert_eq!(s.layers_key(), key);
    // The layers: land everywhere, a road across the middle row.
    let (w, h) = (rp_weather::maplayers::W, rp_weather::maplayers::H);
    let mut layers = vec![0u8; rp_weather::maplayers::BYTES];
    layers[..w * h].fill(255);
    let road = rp_weather::maplayers::Layer::Road as usize;
    layers[road * w * h + (h / 2) * w..road * w * h + (h / 2 + 1) * w].fill(255);
    s.prog_map_layers(key, &layers);
    s.net_answer(true, b"");
    let pic = got.get().flatten().expect("a picture lent");
    assert_eq!(
        (pic.w, pic.h),
        (rp_app::kit::MAP_PIC.0 / 2, rp_app::kit::MAP_PIC.1)
    );
    // Each pixel the radar's own colour for its layers there (the dark
    // look: Night), at 16 bits on the device's dither.
    let look = rp_weather::maplayers::Look::Night;
    let mut row = vec![0u32; w];
    pics.read(pic, |px| {
        let pw = usize::from(pic.w);
        for y in [0usize, 167, 168, 335] {
            rp_weather::maplayers::colour_row(&layers, y + (h - 336) / 2, look, &mut row);
            for x in [0usize, 1, 223, 447] {
                let pair = px[y * pw + x / 2];
                let got = if x % 2 == 0 {
                    pair as u16
                } else {
                    (pair >> 16) as u16
                };
                let want = crate::prog_map::dither565(row[x + (w - 448) / 2], x, y);
                assert_eq!(got, want, "({x}, {y})");
            }
        }
    })
    .expect("readable");
    // A look change colours it again, from the device's RAM or card.
    s.set_appearance(rp_weather::settings::Appearance::Light);
    assert_eq!(s.prog_map_wanted(), Some(key));
    s.prog_map_layers(key, &layers);
    assert!(
        got.get().flatten().is_some(),
        "coloured again, the old one given back"
    );
    // (the one picture given back)
    s.input(Input::Key(Key::Home));
    // Closer than the relay draws: street tiles' (R477), the place
    // whole, never asked of the card's maps or the relay.
    let mut s = shell(true);
    s.give_pics(pics);
    s.open_program(Box::leak(Box::new(Mapper {
        ask: Some(rp_app::MapAsk { zoom: 11, ..ask }),
        got: got.clone(),
    })));
    assert_eq!(s.prog_map_wanted(), None);
    let closer = rp_app::MapAsk { zoom: 11, ..ask };
    assert_eq!(s.prog_streets(), Some(closer));
    let key = s.prog_map_key().expect("wanted");
    assert_eq!((key.lat, key.lon, key.zoom), (ask.lat, ask.lon, 11));
    got.set(None);
    s.prog_map_layers(key, &layers);
    assert!(got.get().flatten().is_some() && s.prog_streets().is_none());
    // Wi-Fi alone, no relay ever: the town from street tiles too (the page
    // waited for the dock without end).
    let mut s = shell(true);
    s.give_pics(pics);
    s.open_program(Box::leak(Box::new(Mapper {
        ask: Some(ask),
        got: got.clone(),
    })));
    s.prog_map_wanted();
    s.prog_map_card(None);
    assert_eq!(s.prog_streets(), None, "the relay's first");
    s.net_link(false);
    assert_eq!(s.prog_streets(), Some(ask));
    // No connection and none kept: the program is told none can be had.
    got.set(None);
    s.open_program(Box::leak(Box::new(Mapper {
        ask: Some(ask),
        got: got.clone(),
    })));
    s.prog_map_wanted();
    s.prog_map_card(None);
    while let Some(q) = s.next_ask() {
        let map = q.ask == crate::weather_net::Ask::ProgMap;
        s.net_answer(false, b"");
        if map {
            break;
        }
    }
    assert_eq!(got.get(), None, "street tiles are looked for first");
    assert_eq!(s.prog_streets(), Some(ask));
    s.prog_map_failed();
    assert_eq!(got.get(), Some(None), "told: no map");
    // Back to Today: forgotten (its picture went with its others).
    s.input(Input::Key(Key::Home));
    assert_eq!(s.prog_map_key(), None);
}

/// A program asking with an argument of any script (R382).
struct Abroad(&'static [u8], bool);

impl rp_app::Program for Abroad {
    fn title(&self) -> &'static str {
        "Abroad"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn net_ask(&mut self) -> Option<rp_app::NetAsk> {
        (!core::mem::replace(&mut self.1, true)).then(|| rp_app::NetAsk {
            what: b"ADDR",
            arg: rp_app::Text::of(self.0),
        })
    }
}

#[test]
fn an_address_of_any_script_reaches_the_relay_whole() {
    // R382: only ASCII went, so "Zürich" was asked as "Zrich". Letters of
    // every script go as their UTF-8 bytes in %XX (the relay decodes and
    // checks them); symbols, control bytes and broken UTF-8 stay out; a
    // letter that won't fit whole is left off, the line always ends.
    let ask = |arg: &'static [u8]| {
        let mut s = shell(true);
        while s.next_ask().is_some() {
            s.net_answer(false, b"");
        }
        s.open_program(Box::leak(Box::new(Abroad(arg, false))));
        let q = s.next_ask().expect("asked");
        std::string::String::from_utf8(q.line().to_vec()).unwrap()
    };
    assert_eq!(
        ask("Bahnhofstrasse 1, Zürich".as_bytes()),
        "RPNET ADDR Bahnhofstrasse 1, Z%C3%BCrich\n"
    );
    assert_eq!(ask("東京".as_bytes()), "RPNET ADDR %E6%9D%B1%E4%BA%AC\n");
    assert_eq!(
        ask("Kraków; €5\u{7}".as_bytes()),
        "RPNET ADDR Krak%C3%B3w 5\n"
    );
    assert_eq!(ask(b"Z\xFFrich \xC3"), "RPNET ADDR Zrich \n");
    // 64 bytes of three-byte letters (21 of them): as many whole as fit.
    let long = ask("東".repeat(21).leak().as_bytes());
    assert!(long.ends_with('\n') && long.len() <= 95, "{long}");
    let body = &long["RPNET ADDR ".len()..long.len() - 1];
    assert!(
        body.len() % 9 == 0 && !body.is_empty(),
        "whole letters only: {body}"
    );
}

/// The notification service's day (calendar-rule0.md, tasks-rule0.md):
/// a shell with an empty store loaded on Monday 1 January 2024.
fn reminders_shell() -> (Shell, i32) {
    use rp_pim::date::{self, Date};
    let mut s = shell(true);
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.set_year(2024);
    s.set_time(clock(8, 0));
    s.pim().unwrap().load_start(None);
    s.pim_loaded();
    let day = date::days_from(Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    (s, day)
}

fn clock(h: u8, m: u8) -> Time {
    Time {
        hour: h,
        minute: m,
        weekday: 0,
        day: 1,
        month: 1,
    }
}

/// An appointment at `h`:`m` on `day` with `leads` and an optional repeat.
fn appointment(s: &mut Shell, day: i32, h: u32, m: u32, leads: &[u32], repeat: Option<u32>) -> u32 {
    use rp_pim::store::{Kind, tag};
    let start = (rp_pim::date::start_of(day) + h * 60 + m).to_le_bytes();
    let mut buf = [0u8; 4 * rp_pim::remind::LEADS_MAX];
    let n = rp_pim::remind::pack(leads, &mut buf);
    let rp = repeat.unwrap_or(0).to_le_bytes();
    let mut f: std::vec::Vec<(u8, &[u8])> = std::vec![
        (tag::TITLE, &b"Dentist"[..]),
        (tag::PLACE, b"Dr. Lee, 410 Pine St"),
        (tag::START, &start),
        (tag::REMIND, &buf[..n]),
    ];
    if repeat.is_some() {
        f.push((tag::REPEAT, &rp));
    }
    s.pim().unwrap().put(Kind::Appointment, None, &f).unwrap()
}

/// Weather opened with something over it: the page is not on its layer, so
/// the opening must not be the layer's glide, which the image's loop waits
/// on (today-0122 on the X51v, 2026-12-16: a reminder's banner up, Weather
/// tapped, and no frame drawn again).
#[test]
fn weather_opened_under_a_banner_never_waits_for_its_layer() {
    let (mut s, day) = reminders_shell();
    s.use_planes(true);
    appointment(&mut s, day, 15, 0, &[60], None);
    s.set_time(clock(14, 0));
    assert!(s.reminder_shown());
    drawn(&mut s);
    tap(&mut s, HERO);
    assert_eq!(s.screen(), Screen::Weather);
    for ms in (0..1_000).step_by(16) {
        s.tick(ms);
        assert!(
            !s.gliding() || s.page_layer().is_some(),
            "{ms} ms: a glide with no page on the layer"
        );
        drawn(&mut s);
    }
    // the banner answered: the page goes onto its layer, in place
    tap(&mut s, crate::apps::preview::REMINDER_DISMISS);
    assert_eq!(s.page_layer().unwrap().win, weather_app::PAGE);
    // and one that comes up while the window glides
    let (mut s, day) = reminders_shell();
    s.use_planes(true);
    appointment(&mut s, day, 15, 0, &[60], None);
    drawn(&mut s);
    tap(&mut s, HERO);
    s.tick(16);
    assert!(s.gliding());
    s.set_time(clock(14, 0));
    assert!(s.reminder_shown());
    assert!(!s.gliding(), "the glide is over with its layer");
}

/// Several alerts on one appointment (a day, an hour and 15 minutes
/// before): each sounds at its time, the later one takes the earlier's
/// place on the banner (one card per appointment), and an answered one
/// never comes back.
#[test]
fn several_alerts_on_one_appointment_each_sound_once() {
    let (mut s, day) = reminders_shell();
    appointment(&mut s, day, 15, 0, &[60, 15, 0], None);
    s.set_time(clock(13, 59));
    assert!(!s.reminder_shown());
    s.set_time(clock(14, 0));
    assert!(s.reminder_shown(), "an hour before");
    assert!(s.take_chime().is_some());
    s.set_time(clock(14, 30));
    assert!(s.take_chime().is_none(), "nothing between the alerts");
    s.set_time(clock(14, 45));
    assert!(s.take_chime().is_some(), "15 minutes before, sounded again");
    assert_eq!(s.apps.n_due, 1, "one card for the appointment");
    tap(&mut s, crate::apps::preview::REMINDER_DISMISS);
    assert!(!s.reminder_shown());
    s.set_time(clock(14, 59));
    assert!(!s.reminder_shown());
    s.set_time(clock(15, 0));
    assert!(s.reminder_shown(), "at its start");
    assert!(s.take_chime().is_some());
    tap(&mut s, crate::apps::preview::REMINDER_DISMISS);
    s.set_time(clock(15, 30));
    assert!(!s.reminder_shown());
}

/// 15 MIN snoozes for fifteen minutes; the next minute it would sound is
/// what the device must wake for.
#[test]
fn snooze_fifteen_and_the_next_wake() {
    let (mut s, day) = reminders_shell();
    let start = rp_pim::date::start_of(day);
    appointment(&mut s, day, 15, 0, &[30], None);
    s.set_time(clock(14, 0));
    assert_eq!(s.next_reminder(), Some(start + 14 * 60 + 30), "its alert");
    s.set_time(clock(14, 30));
    assert!(s.reminder_shown());
    tap(&mut s, crate::apps::preview::REMINDER_SNOOZE_15);
    assert!(!s.reminder_shown());
    assert_eq!(s.next_reminder(), Some(start + 14 * 60 + 45), "the snooze");
    s.set_time(clock(14, 44));
    assert!(!s.reminder_shown());
    s.set_time(clock(14, 45));
    assert!(s.reminder_shown(), "back after fifteen minutes");
    assert!(s.take_chime().is_some());
}

/// A weekly appointment reminds on each week's day, with that day's time
/// on the card, not only on its first.
#[test]
fn a_repeating_appointment_reminds_every_time() {
    use rp_pim::repeat::{Every, Rule};
    let (mut s, day) = reminders_shell();
    let weekly = Rule {
        every: Every::Week,
        n: 1,
        days: 0,
        until: None,
        after: false,
    }
    .pack(day - 14);
    appointment(&mut s, day - 14, 10, 0, &[15], Some(weekly));
    s.set_time(clock(9, 44));
    assert!(!s.reminder_shown());
    s.set_time(clock(9, 45));
    assert!(s.reminder_shown(), "the third week's");
    assert_eq!(
        s.apps_due_start(),
        Some(rp_pim::date::start_of(day) + 10 * 60)
    );
}

/// Over an open app the banner's keys are the banner's (they were the
/// app's: the app's area took the touch first), and a stroke that starts
/// on the app and lifts on the banner stays the app's.
#[test]
fn the_banner_answers_over_an_open_app() {
    struct Counter(std::rc::Rc<core::cell::Cell<u32>>);
    impl rp_app::Program for Counter {
        fn title(&self) -> &'static str {
            "Counter"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _: &mut rp_app::Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            self.0.set(self.0.get() + 1);
            rp_app::Reply::Nothing
        }
    }
    let (mut s, day) = reminders_shell();
    s.use_programs(true);
    let hits = std::rc::Rc::new(core::cell::Cell::new(0));
    s.open_program(Box::leak(Box::new(Counter(hits.clone()))));
    appointment(&mut s, day, 9, 0, &[0], None);
    s.set_time(clock(9, 0));
    assert!(s.reminder_shown());
    // A stroke from the app onto the banner: the app's, the banner stays.
    let k = crate::apps::preview::REMINDER_DISMISS;
    s.input(Input::PenDown { x: 240, y: 400 });
    s.input(Input::PenUp {
        x: k.x + 5,
        y: k.y + 5,
    });
    assert!(s.reminder_shown());
    let before = hits.get();
    assert!(before > 0);
    // OPEN on the banner: the banner's, not the app's.
    let o = crate::apps::preview::REMINDER_OPEN;
    s.input(Input::PenDown {
        x: o.x + 5,
        y: o.y + 5,
    });
    assert_eq!(
        s.input(Input::PenUp {
            x: o.x + 5,
            y: o.y + 5,
        }),
        Action::OpenProgram(0)
    );
    assert_eq!(hits.get(), before, "the app saw none of it");
    assert!(!s.reminder_shown());
}

/// The banner draws its card and four keys inside the screen, the keys
/// inside the card and apart.
#[test]
fn the_banner_fits_and_draws() {
    let (mut s, day) = reminders_shell();
    appointment(&mut s, day, 9, 0, &[0], None);
    s.set_time(clock(9, 0));
    {
        let (card, keys) = s.banner_layout();
        assert!(card.x + card.w <= W && card.y + card.h <= rp_app::CONTENT.y + rp_app::CONTENT.h);
        for (i, k) in keys.iter().enumerate() {
            assert!(
                k.x >= card.x
                    && k.y >= card.y
                    && k.x + k.w <= card.x + card.w
                    && k.y + k.h <= card.y + card.h,
                "key {i}"
            );
            for o in &keys[i + 1..] {
                assert_eq!(k.intersect(o).w, 0, "keys overlap");
            }
        }
        let mut f = Frame::new();
        s.frame(&mut f);
        // Each key, pressed and let go elsewhere, answers nothing.
        let k = keys[0];
        s.input(Input::PenDown {
            x: k.x + 2,
            y: k.y + 2,
        });
        s.input(Input::PenUp {
            x: card.x + 2,
            y: card.y + card.h - 2,
        });
        assert!(s.reminder_shown());
    }
}

/// A task ticked done, or an appointment moved or deleted, while its
/// banner shows: the card goes at once (it was left up, or blank and
/// still catching touches).
#[test]
fn the_banner_follows_the_records() {
    use rp_pim::store::{Kind, tag};
    let (mut s, day) = reminders_shell();
    let id = appointment(&mut s, day, 9, 0, &[0], None);
    let at = (rp_pim::date::start_of(day) + 9 * 60).to_le_bytes();
    let task = s
        .pim()
        .unwrap()
        .put(
            Kind::Task,
            None,
            &[(tag::TITLE, b"Bank"), (tag::REMIND_AT, &at)],
        )
        .unwrap();
    s.set_time(clock(9, 0));
    assert_eq!(s.apps.n_due, 2);
    s.pim().unwrap().change(task, &[(tag::DONE, &at)]).unwrap();
    s.reminders_follow();
    assert_eq!(s.apps.n_due, 1, "the done task's card gone");
    // Moved to 11:00: its card goes; it reminds again at 11:00.
    let later = (rp_pim::date::start_of(day) + 11 * 60).to_le_bytes();
    s.pim()
        .unwrap()
        .change(id, &[(tag::START, &later)])
        .unwrap();
    s.reminders_follow();
    assert!(!s.reminder_shown());
    s.set_time(clock(11, 0));
    assert!(s.reminder_shown());
    s.pim().unwrap().remove(id).unwrap();
    s.reminders_follow();
    assert!(!s.reminder_shown(), "deleted: gone");
}

/// Today's calendar panel and tasks line from the store (calendar-rule0.md,
/// tasks-rule0.md): what is left of today with its time, the tasks due and
/// late on the top right; the panel opens Calendar and the line Tasks.
#[test]
fn todays_panel_shows_the_store_and_opens_calendar_and_tasks() {
    use rp_pim::date::{self, Date};
    use rp_pim::store::{Kind, tag};
    let mut s = shell(true);
    s.use_programs(true);
    // Before the store is given: the panel says so, no sample lines.
    let t = texts(&drawn(&mut s));
    assert!(t.iter().any(|x| x == b"Calendar loading"));
    assert!(!t.iter().any(|x| x == b"Team call" || x == b"sample data"));
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.set_year(2024);
    s.set_time(Time {
        hour: 10,
        minute: 0,
        weekday: 0,
        day: 1,
        month: 1,
    });
    let day = date::days_from(Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    {
        let p = s.pim().unwrap();
        p.load_start(None);
        let at = |m: u32| (date::start_of(day) + m).to_le_bytes();
        let (nine, three) = (at(9 * 60), at(15 * 60));
        p.put(
            Kind::Appointment,
            None,
            &[(tag::TITLE, b"Stand-up"), (tag::START, &nine)],
        )
        .unwrap();
        p.put(
            Kind::Appointment,
            None,
            &[(tag::TITLE, b"Dentist"), (tag::START, &three)],
        )
        .unwrap();
        let (today, late) = ((day as u32).to_le_bytes(), ((day - 2) as u32).to_le_bytes());
        p.put(
            Kind::Task,
            None,
            &[(tag::TITLE, b"Pay rent"), (tag::DUE, &today)],
        )
        .unwrap();
        p.put(
            Kind::Task,
            None,
            &[(tag::TITLE, b"Taxes"), (tag::DUE, &late)],
        )
        .unwrap();
    }
    s.dirty(Rect::new(0, 0, W, H));
    let t = texts(&drawn(&mut s));
    // The stand-up ended at 10:00: the dentist is what is left.
    assert!(t.iter().any(|x| x == b"Dentist"));
    assert!(!t.iter().any(|x| x == b"Stand-up"));
    assert!(t.iter().any(|x| x == b"3:00 PM"));
    assert!(t.iter().any(|x| x == b"2 TASKS DUE"));
    assert!(t.iter().any(|x| x.ends_with(b"1 LATE")));
    assert_eq!(tap_t(&mut s, Target::TasksLine), Action::OpenProgram(2));
    assert_eq!(tap_t(&mut s, Target::Agenda), Action::OpenProgram(0));
}

/// R383: the clock is a setting of its own beside the region. The Clock
/// row switches it and nothing else; every screen's clock follows, and it
/// is kept with the other settings.
#[test]
fn the_clock_row_switches_the_24_hour_clock_and_only_it() {
    let mut s = weather(0);
    s.set_time(Time {
        hour: 14,
        minute: 5,
        ..Time::default()
    });
    soft_right(&mut s);
    assert_eq!(s.screen(), Screen::WeatherSettings);
    let before = (s.wset.region, s.wset.metric, s.region.temp);
    assert!(s.region.clock12);
    tap_item(&mut s, Item::Clock);
    assert!(!s.wset.clock12 && !s.region.clock12);
    assert_eq!((s.wset.region, s.wset.metric, s.region.temp), before);
    // Its row shows the choice lit, the screen still fits above the bar.
    let t = texts(&drawn(&mut s));
    assert!(t.contains(&b"Clock".to_vec()) && t.contains(&b"24-hour".to_vec()));
    let (items, n) = s.items();
    let last = s.settings_rect(Target::Row(n - 1));
    assert_eq!(items[usize::from(n) - 1], Item::Icons);
    assert!(last.y + last.h <= H - 40, "the rows fit above the bar");
    // The title clock follows.
    tap(&mut s, SOFT_LEFT);
    assert!(texts(&drawn(&mut s)).contains(&b"14:05".to_vec()));
    // Kept.
    let back = rp_weather::store::decode(
        &rp_weather::store::encode(&s.wset),
        rp_weather::settings::Secret::NONE,
    );
    assert!(!back.clock12);
    // A region moved to brings its own clock (the next is Canada's 12-hour).
    s.wset.next_region();
    assert!(s.wset.clock12);
}

/// A program asking like Contacts' map: once, and again at once after a
/// "no link" answer; the answers it heard kept.
type Heard = std::rc::Rc<core::cell::RefCell<std::vec::Vec<(bool, std::vec::Vec<u8>)>>>;

struct MapAsker {
    asks: std::rc::Rc<core::cell::Cell<u32>>,
    pending: bool,
    heard: Heard,
}

impl rp_app::Program for MapAsker {
    fn title(&self) -> &'static str {
        "Map"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn net_ask(&mut self) -> Option<rp_app::NetAsk> {
        if !core::mem::replace(&mut self.pending, false) {
            return None;
        }
        self.asks.set(self.asks.get() + 1);
        Some(rp_app::NetAsk {
            what: b"ADDR",
            arg: rp_app::Text::of(b"Unter den Linden 1 Berlin"),
        })
    }
    fn net_answer(&mut self, ok: bool, body: &[u8], _cx: &rp_app::Ctx) -> rp_app::Reply {
        self.heard.borrow_mut().push((ok, body.to_vec()));
        self.pending = body == rp_app::NO_LINK;
        rp_app::Reply::Redraw
    }
}

fn map_asker() -> &'static mut MapAsker {
    Box::leak(Box::new(MapAsker {
        asks: std::rc::Rc::default(),
        pending: true,
        heard: std::rc::Rc::default(),
    }))
}

const ADDR_LINE: &[u8] = b"RPNET ADDR Unter den Linden 1 Berlin\n";

#[test]
fn a_program_question_lost_to_a_closed_port_is_sent_again_and_none_starve() {
    // Run today-0014 (R398): "RPNET PHOTOS 0" was asked, the port closed
    // under it (the PC's load reading the log), and `net_retry` made it a
    // wanted bit that no question clears: Weather's questions still went,
    // but no program asked again for the rest of the run, so the
    // contact's map never asked its address.
    let mut s = shell(true);
    while let Some(_q) = s.next_ask() {
        s.net_answer(false, b"");
    }
    s.open_program(map_asker());
    let q = s.next_ask().expect("the map's question");
    assert_eq!(q.line(), ADDR_LINE);
    s.net_retry();
    let q = s.next_ask().expect("asked again when the port opens");
    assert_eq!(q.line(), ADDR_LINE, "the same question, whole");
    s.net_answer(true, b"[]");
    // And nothing stuck: Weather's next question still goes, and so does
    // a program's after it.
    s.want(Ask::Forecast);
    assert!(s.next_ask().is_some());
    s.net_answer(false, b"");
    assert!(s.next_ask().is_none(), "nothing wanted is left over");
}

#[test]
fn the_open_program_asks_before_weather_s_queue_then_they_take_turns() {
    // R398: a program's question went only when Weather wanted nothing,
    // so it waited behind Weather's start-up questions (queued while there
    // was no link). The open program's goes first, then turn about.
    let mut s = shell(true);
    s.open_program(map_asker());
    s.want(Ask::Forecast);
    s.want(Ask::Alerts);
    let q = s.next_ask().unwrap();
    assert_eq!(q.line(), ADDR_LINE, "the program first, over Load");
    s.net_answer(false, b"");
    assert_ne!(s.next_ask().unwrap().ask, Ask::Program, "then Weather's");
}

#[test]
fn with_no_link_the_program_hears_so_once_and_is_answered_when_it_comes() {
    // R398: with no link the map said for good. Down past the grace, its
    // question is answered NO_LINK at once (its page says no
    // connection); it asks again and that question is held, never
    // answered no link twice in one outage, and sent when the link is
    // back.
    let mut s = shell(true);
    let m = map_asker();
    let (asks, log) = (m.asks.clone(), m.heard.clone());
    s.open_program(m);
    let heard = || log.borrow().clone();
    for _ in 0..3 {
        s.net_link(false);
    }
    assert_eq!(heard(), [(false, rp_app::NO_LINK.to_vec())]);
    s.net_link(true);
    let q = s.next_ask().expect("the question asked again goes");
    assert_eq!(q.line(), ADDR_LINE);
    s.net_answer(true, b"[]");
    assert_eq!(heard().len(), 2);
    assert_eq!(asks.get(), 2);
}

/// A program asking for an album's cover, as Music's "Find all missing
/// covers" does (R749): `COVER <length>`, the artist and album its body.
struct CoverAsker {
    pending: bool,
    heard: Heard,
}

impl rp_app::Program for CoverAsker {
    fn title(&self) -> &'static str {
        "Music"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn net_ask(&mut self) -> Option<rp_app::NetAsk> {
        core::mem::replace(&mut self.pending, false).then(|| rp_app::NetAsk {
            what: b"COVER",
            arg: rp_app::Text::of(b"19"),
        })
    }
    fn net_body(&mut self, at: usize, out: &mut [u8], _cx: &rp_app::Ctx) -> usize {
        let b = &b"Daft Punk\nDiscovery"[at.min(19)..];
        let n = b.len().min(out.len());
        out[..n].copy_from_slice(&b[..n]);
        n
    }
    fn net_answer(&mut self, ok: bool, body: &[u8], _cx: &rp_app::Ctx) -> rp_app::Reply {
        self.heard.borrow_mut().push((ok, body.to_vec()));
        rp_app::Reply::Redraw
    }
}

#[test]
fn with_no_link_a_cover_search_is_held_for_the_x51vs_own_finder() {
    // R1040 (2026-12-24: the album stuff should work): with no relay a
    // cover's search isn't answered no link: the OS's finder takes it (its
    // words read as the relay reads them), and its answer goes to the
    // program; the link back first, the relay takes it.
    let mut s = shell(true);
    let heard = Heard::default();
    s.open_program(Box::leak(Box::new(CoverAsker {
        pending: true,
        heard: heard.clone(),
    })));
    s.net_link(false);
    assert!(heard.borrow().is_empty(), "not answered no link");
    assert_eq!(s.cover_wanted(), Some(19));
    let mut w = [0u8; 32];
    let n = s.program_body(0, &mut w);
    assert_eq!(&w[..n], b"Daft Punk\nDiscovery");
    s.cover_found(Ok(&[0xFF, 0xD8, 0xFF, 0xD9]));
    assert_eq!(*heard.borrow(), [(true, std::vec![0xFF, 0xD8, 0xFF, 0xD9])]);
    assert_eq!(s.cover_wanted(), None, "answered once");
    s.cover_found(Err(b"late"));
    assert_eq!(
        heard.borrow().len(),
        1,
        "an answer with none held does nothing"
    );
}

/// R1067: a program whose body is a picture of its own: the store's owner
/// is the program while its body is taken, as in every other call (kit
/// 38243dec's covers: on the X51v the store refuses an app a picture that
/// isn't the user's).
struct OwnBody(
    std::rc::Rc<core::cell::Cell<bool>>,
    core::cell::Cell<Option<rp_draw::pics::Pic>>,
);

impl rp_app::Program for OwnBody {
    fn title(&self) -> &'static str {
        "Music"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, cx: &rp_app::Ctx) {
        if self.1.get().is_none() {
            self.1.set(cx.pics.and_then(|p| p.alloc(8, 8)));
        }
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn net_body(&mut self, _at: usize, _out: &mut [u8], cx: &rp_app::Ctx) -> usize {
        let mine = cx.pics.zip(self.1.get()).is_some_and(|(s, p)| s.is_mine(p));
        self.0.set(mine);
        0
    }
}

#[test]
fn a_programs_body_is_taken_with_its_pictures_its_own() {
    let mut s = shell(true);
    let words = rp_draw::pics::Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [u32] = Box::leak(std::vec![0; words].into_boxed_slice());
    s.give_pics(Box::leak(Box::new(rp_draw::pics::Pics::new(
        block,
        &rp_app::kit::PIC_CLASSES,
    ))));
    let mine = std::rc::Rc::new(core::cell::Cell::new(false));
    s.use_programs(true);
    s.open_program(Box::leak(Box::new(OwnBody(
        mine.clone(),
        core::cell::Cell::new(None),
    ))));
    drawn(&mut s);
    s.program_body(0, &mut [0; 8]);
    assert!(mine.get());
}

/// The real Contacts behind the shell, its store on.
pub(crate) fn contacts_shell() -> Shell {
    let mut s = shell(true);
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.pim().unwrap().load_start(None);
    s.pim_loaded();
    s.use_programs(true);
    s.open_program(Box::leak(Box::new(rp_app_contacts::Contacts::new())));
    drawn(&mut s);
    s
}

/// The program keyboard's key that is `cap`.
fn cap_rect(s: &Shell, cap: keyboard::Cap) -> Rect {
    (0..keyboard::CAPS)
        .find_map(|i| s.kb.cap(i).filter(|(c, _)| *c == cap).map(|(_, r)| r))
        .expect("the key")
}

/// A new person typed through the shell's keyboard, on to the mobile
/// number's pad.
fn ada_to_her_number(s: &mut Shell) {
    tap(s, SOFT_RIGHT);
    drawn(s);
    assert_eq!(
        s.prog_field,
        Some(rp_app::Field::Name),
        "the name typed first"
    );
    // The name field starts with Shift on: its A, then "da".
    let a = s.kb.cap_of(b'A').expect("Shift on for a name");
    tap_t(s, Target::Cap(a));
    type_keys(s, b"da");
    for _ in 0..8 {
        if s.kb.pad {
            break;
        }
        s.input(Input::Key(Key::Down));
        drawn(s);
    }
    assert!(s.kb.pad, "the phone pad up");
    type_keys(s, b"5095550100");
    drawn(s);
}

/// Each kept person's mobile number, its digits only.
fn kept_numbers(s: &mut Shell) -> std::vec::Vec<std::vec::Vec<u8>> {
    use rp_pim::store::{Kind, tag};
    let p = s.pim().unwrap();
    p.all(Kind::Contact)
        .map(|r| {
            r.text(tag::MOBILE)
                .iter()
                .copied()
                .filter(u8::is_ascii_digit)
                .collect()
        })
        .collect()
}

fn log_of(s: &mut Shell) -> std::string::String {
    let mut out = std::string::String::new();
    s.take_log(|l| out.push_str(core::str::from_utf8(l).unwrap()));
    out
}

#[test]
fn the_phone_pads_done_keeps_the_number_where_the_pen_lifts() {
    // R416, run today-0016: the pen went down at 414,536, on the space key
    // just above DONE, and lifted at 414,565 on DONE. The key was typed on
    // the landing: a space went into the number and nothing was kept. The
    // key under the lift is the one typed.
    let mut s = contacts_shell();
    ada_to_her_number(&mut s);
    let space = cap_rect(&s, keyboard::Cap::Char(b' '));
    let done = cap_rect(&s, keyboard::Cap::Done);
    let (x, y0) = (done.x + done.w / 2, space.y + space.h - 6);
    let y1 = done.y + done.h / 2;
    s.input(Input::PenDown { x, y: y0 });
    assert_eq!(
        s.pressed,
        Some(Target::Cap(s.cap_at(x, y0).unwrap())),
        "shown at once"
    );
    s.input(Input::PenMove { x, y: y1 });
    s.input(Input::PenUp { x, y: y1 });
    drawn(&mut s);
    assert_eq!(s.prog_field, None, "the keyboard closed: the person kept");
    let kept = kept_numbers(&mut s);
    assert_eq!(kept.len(), 1);
    // Kept in full form (+1, the US plan).
    assert_eq!(kept[0], b"15095550100");
    // (Contacts' own marks, R689, come first in the log)
    let log = log_of(&mut s);
    assert!(log.contains("\nkeyboard: DONE to Contacts, down "), "{log}");
    assert!(log.contains("(landed on another key)"), "{log}");
    assert!(log.contains("kept as new record"), "{log}");
    assert!(log.ends_with('\n'));
    // Taken: said once.
    assert!(log_of(&mut s).is_empty());
}

#[test]
fn a_key_types_once_on_the_lift_and_a_slide_off_the_keyboard_types_nothing() {
    let mut s = contacts_shell();
    ada_to_her_number(&mut s);
    let one = cap_rect(&s, keyboard::Cap::Char(b'1'));
    let (x, y) = (one.x + one.w / 2, one.y + one.h / 2);
    // Down: shown, nothing typed yet; the lift types it.
    s.input(Input::PenDown { x, y });
    s.input(Input::PenUp { x, y });
    // Down on 1, slid off the keyboard into the form: nothing typed, and
    // the form under the lift isn't tapped.
    s.input(Input::PenDown { x, y });
    s.input(Input::PenMove { x, y: 200 });
    assert_eq!(s.pressed, None, "off the keyboard: no key shown");
    s.input(Input::PenUp { x, y: 200 });
    assert!(s.kb.pad, "still typing the number");
    // DONE pressed where it is: kept with the one 1 added.
    let done = cap_rect(&s, keyboard::Cap::Done);
    tap(&mut s, done);
    assert_eq!(kept_numbers(&mut s), [b"150955501001".to_vec()]);
    let log = log_of(&mut s);
    assert!(!log.contains("landed"), "a clean press: {log}");
}

#[test]
fn a_refused_keep_is_said_on_the_form_and_in_the_log() {
    // A keep with no name: the form says so, the log says why, the
    // keyboard stays.
    let mut s = contacts_shell();
    soft_right(&mut s);
    drawn(&mut s);
    let done = cap_rect(&s, keyboard::Cap::Done);
    tap(&mut s, done);
    assert!(s.prog_field.is_some(), "still typing");
    let log = log_of(&mut s);
    assert!(log.contains("not kept: no name"), "{log}");
}

/// An organiser with its store loaded at 14:49 on 1 January 2024.
fn organiser_at(h: u8, m: u8) -> Shell {
    let mut s = shell(true);
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.set_year(2024);
    s.set_time(Time {
        hour: h,
        minute: m,
        weekday: 0,
        day: 1,
        month: 1,
    });
    s.pim().unwrap().load_start(None);
    s.pim_loaded();
    s
}

#[test]
fn an_alarm_rings_rising_until_stopped_and_rings_out_as_missed() {
    // R411: an appointment set to ring as an alarm: soft at first, louder
    // each ring to full at 30 s, STOP takes it away; unanswered for five
    // minutes it stops by itself and the banner says it was missed.
    use rp_pim::date::{self, Date};
    use rp_pim::store::{Kind, tag};
    let mut s = organiser_at(14, 49);
    let day = date::days_from(Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    let start = (date::start_of(day) + 15 * 60).to_le_bytes();
    let put = |s: &mut Shell, ring: u8, tone: u8| {
        s.pim()
            .unwrap()
            .put(
                Kind::Appointment,
                None,
                &[
                    (tag::TITLE, b"Dentist"),
                    (tag::START, &start),
                    (tag::REMIND, &10u32.to_le_bytes()),
                    (tag::RING, &[ring]),
                    (tag::TONE, &[tone]),
                ],
            )
            .unwrap()
    };
    put(&mut s, 1, 1);
    s.tick(1_000);
    let at = |h: u8, m: u8| Time {
        hour: h,
        minute: m,
        weekday: 0,
        day: 1,
        month: 1,
    };
    s.set_time(at(14, 50));
    assert!(s.reminder_shown());
    let first = s.take_chime().expect("it rings");
    assert_eq!((first.tone, first.level), (1, 20), "soft at first");
    let (card, keys) = s.banner_layout();
    assert!(card.h > 300, "the ringing card");
    // the time large, its minutes too (it was the hour alone on a 12-hour
    // clock: "7" at 7:30)
    let words = texts(&drawn(&mut s));
    let clocks = words.iter().filter(|w| *w == b"2:50 PM").count();
    assert_eq!(clocks, 2, "the title bar's and the card's");
    // Rings again every 2.5 s, louder, full by 30 s.
    s.tick(3_600);
    let second = s.take_chime().expect("again");
    assert!(second.level > 20 && second.level < 100, "{second:?}");
    s.tick(40_000);
    assert_eq!(s.take_chime().map(|c| c.level), Some(100));
    // STOP: gone, quiet.
    tap(&mut s, keys[0]);
    assert!(!s.reminder_shown());
    s.tick(45_000);
    assert!(s.take_chime().is_none());
    // Another, never answered: missed after five minutes.
    let mut s = organiser_at(14, 49);
    put(&mut s, 1, 0);
    s.tick(1_000);
    s.set_time(at(14, 50));
    let _ = s.take_chime();
    s.tick(1_000 + 5 * 60_000 + 10);
    assert!(s.reminder_shown(), "still on the banner");
    assert_eq!(
        s.banner_layout().0.h,
        124,
        "the plain banner, saying it was missed"
    );
    let shown = texts(&drawn(&mut s));
    assert!(shown.iter().any(|t| t.starts_with(b"MISSED ALARM")));
    s.tick(1_000 + 6 * 60_000);
    assert!(s.take_chime().is_none(), "quiet once missed");
}

#[test]
fn a_chime_alert_sounds_once_and_an_alarm_snoozes_for_ten_minutes() {
    use rp_pim::date::{self, Date};
    use rp_pim::store::{Kind, tag};
    let mut s = organiser_at(14, 49);
    let day = date::days_from(Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    let start = (date::start_of(day) + 15 * 60).to_le_bytes();
    s.pim()
        .unwrap()
        .put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Call"),
                (tag::START, &start),
                (tag::REMIND, &10u32.to_le_bytes()),
                (tag::RING, &[1]),
            ],
        )
        .unwrap();
    s.tick(1_000);
    s.set_time(Time {
        hour: 14,
        minute: 50,
        weekday: 0,
        day: 1,
        month: 1,
    });
    let _ = s.take_chime();
    let (_, keys) = s.banner_layout();
    // 10 MIN: gone now, back at 15:00.
    tap(&mut s, keys[2]);
    assert!(!s.reminder_shown());
    assert_eq!(s.next_reminder(), Some(date::start_of(day) + 15 * 60));
}

#[test]
fn a_birthday_reminds_the_day_before_at_nine_by_contacts_settings() {
    use rp_pim::store::{Kind, tag};
    let mut s = organiser_at(8, 59);
    let born = rp_pim::contact::Day {
        year: Some(1815),
        month: 1,
        day: 2,
    }
    .field()
    .unwrap();
    s.pim()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[
                (tag::FIRST, b"Ada"),
                (tag::LAST, b"Kit"),
                (tag::BIRTHDAY, &born),
            ],
        )
        .unwrap();
    s.tick(1_000);
    s.set_time(Time {
        hour: 9,
        minute: 0,
        weekday: 0,
        day: 1,
        month: 1,
    });
    assert!(s.reminder_shown(), "the day before, 9:00 AM");
    assert!(s.take_chime().is_some());
    let shown = texts(&drawn(&mut s));
    assert!(shown.iter().any(|t| t.starts_with(b"BIRTHDAY")));
    assert!(shown.iter().any(|t| t == b"Ada Kit"));
    // Off in Contacts' Settings: none next year.
    let off = [0u8, 0, 0, 0];
    let mut s = organiser_at(8, 59);
    s.pim()
        .unwrap()
        .put(
            Kind::Data,
            None,
            &[(tag::NAME, b"settings:Contacts"), (tag::TEXT, &off)],
        )
        .unwrap();
    s.pim()
        .unwrap()
        .put(
            Kind::Contact,
            None,
            &[(tag::FIRST, b"Ada"), (tag::BIRTHDAY, &born)],
        )
        .unwrap();
    s.tick(1_000);
    s.set_time(Time {
        hour: 9,
        minute: 0,
        weekday: 0,
        day: 1,
        month: 1,
    });
    assert!(!s.reminder_shown());
}

/// K9 (kit os-0032: the volume drag at 20-30 fps, each step redrawing
/// the whole sheet): a step of the slider redraws only the level's band
/// (the numerals and the slider's row), and what it draws there is the
/// same as a whole redraw.
#[test]
fn a_volume_drag_redraws_only_the_level_s_band() {
    use crate::volume::{CARD, LEVEL_AREA};
    let mut s = weather(0);
    s.set_volume_state(60, false, false);
    drawn(&mut s);
    let key = s.volume_key();
    tap(&mut s, key);
    drawn(&mut s);
    s.input(Input::PenDown {
        x: CARD.x + CARD.w / 2,
        y: CARD.y + 70,
    });
    drawn(&mut s);
    s.input(Input::PenMove {
        x: CARD.x + CARD.w / 2 + 30,
        y: CARD.y + 70,
    });
    let f = drawn(&mut s);
    let area: u32 = f
        .dirty()
        .iter()
        .map(|r| u32::from(r.w) * u32::from(r.h))
        .sum();
    let band =
        u32::from(LEVEL_AREA.w) * u32::from(LEVEL_AREA.h) + u32::from(key.w) * u32::from(key.h);
    assert!(
        area <= band,
        "a drag step redrew {area} px, the band is {band}"
    );
    assert!(area > 0, "a drag step redrew nothing");
}

/// R884 (today-0179: the volume sheet over an open app, each step's
/// answer 100-250 ms, the screen's whole width and height converted): the
/// same drag over a program redraws only the level's band too.
#[test]
fn a_volume_drag_over_an_app_redraws_only_the_level_s_band() {
    use crate::volume::{CARD, LEVEL_AREA};
    let mut s = contacts_shell();
    s.set_volume_state(60, false, false);
    drawn(&mut s);
    let key = s.volume_key();
    tap(&mut s, key);
    drawn(&mut s);
    s.input(Input::PenDown {
        x: CARD.x + CARD.w / 2,
        y: CARD.y + 70,
    });
    drawn(&mut s);
    for step in 1..4u16 {
        s.input(Input::PenMove {
            x: CARD.x + CARD.w / 2 + 30 * step,
            y: CARD.y + 70,
        });
        s.set_volume_state(s.volume_level_now(), false, false);
        let f = drawn(&mut s);
        let area: u32 = f
            .dirty()
            .iter()
            .map(|r| u32::from(r.w) * u32::from(r.h))
            .sum();
        let band =
            u32::from(LEVEL_AREA.w) * u32::from(LEVEL_AREA.h) + u32::from(key.w) * u32::from(key.h);
        std::println!(
            "step {step}: {area} px, the band {band}, rects {:?}",
            f.dirty()
        );
        assert!(
            area <= band,
            "a drag step over an app redrew {area} px, the band is {band}"
        );
    }
}

/// R807: the OS keeps the level, whoever set it: once it has stayed put a
/// second, one write a drag; asked of the image again at the next start; a
/// test's build neither reads nor writes it.
#[test]
fn the_os_keeps_the_volume_whoever_set_it() {
    use crate::volume::VolAct;
    let kept = |s: &mut Shell| {
        let mut b = [u8::MAX];
        rp_app::menu::load_from(s.pim().unwrap(), b"Music volume", &mut b).then_some(b[0])
    };
    for test in [false, true] {
        let mut s = shell(true);
        s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
        if test {
            s.volume_is_a_test_s();
        }
        // the player's own start, before the store is in: never kept
        s.set_volume_state(22, false, false);
        s.tick(5_000);
        s.pim().unwrap().load_start(None);
        s.pim_loaded();
        assert_eq!(s.take_volume(), None, "nothing kept yet");
        s.tick(9_000);
        assert_eq!(kept(&mut s), None);
        // a drag: kept once, a second after its end
        for (k, v) in [30, 50, 64].into_iter().enumerate() {
            s.tick(10_000 + k as u32 * 500);
            s.set_volume_state(v, false, false);
        }
        s.tick(11_900);
        assert_eq!(kept(&mut s), None, "still under the pen");
        s.tick(12_000);
        assert_eq!(kept(&mut s), (!test).then_some(64));
        // muted, the level to go back to stays
        s.volume_preview_mute();
        s.set_volume_state(0, false, false);
        s.tick(15_000);
        assert_eq!(kept(&mut s), (!test).then_some(64));
    }
    // the next start: what was kept, asked of the image once
    let mut s = shell(true);
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.pim().unwrap().load_start(None);
    {
        let p = s.pim().unwrap();
        use rp_pim::store::{Kind, tag};
        let mut name = [0u8; 32];
        let n = rp_app::menu::settings_name(b"Music volume", &mut name);
        p.put(
            Kind::Data,
            None,
            &[(tag::NAME, &name[..n]), (tag::TEXT, &[43])],
        )
        .unwrap();
    }
    s.set_volume_state(22, false, false);
    s.pim_loaded();
    assert_eq!(s.take_volume(), Some(VolAct::Kept(43)));
    s.set_volume_state(43, false, false);
    s.pim_loaded();
    assert_eq!(s.take_volume(), None, "once");
}

#[test]
fn the_title_bar_speaker_drops_the_volume_sheet_and_sets_the_level() {
    use crate::volume::{CARD, VolAct};
    // R778, the pick C (2026-12-13).
    let mut s = weather(0);
    let screen = s.screen();
    let words = |s: &mut Shell| texts(&drawn(s)).concat();
    let has = |all: &[u8], w: &[u8]| all.windows(w.len()).any(|x| x == w);
    s.set_volume_state(60, false, false);
    drawn(&mut s);
    let key = s.volume_key();
    assert!(key.w > 0 && key.y < 36, "the speaker in the title bar");
    // a tap on the speaker drops it; the shade stays shut
    tap(&mut s, key);
    assert!(s.volume_open() && !s.shade_open());
    let w = words(&mut s);
    for word in [
        &b"VOLUME"[..],
        b"60",
        b"PLAYING ON",
        b"SPEAKER",
        b"PAIR A HEADSET",
        b"MUTE",
        b"SETTINGS",
    ] {
        assert!(has(&w, word), "{}", String::from_utf8_lossy(word));
    }
    // + and - step it by 5, each asked of the image
    tap(&mut s, Rect::new(CARD.x + CARD.w - 66, CARD.y + 48, 54, 44));
    assert_eq!(s.take_volume(), Some(VolAct::Level(65)));
    tap(&mut s, Rect::new(CARD.x + 12, CARD.y + 48, 54, 44));
    assert_eq!(s.take_volume(), Some(VolAct::Level(60)));
    // the slider: the pen down at its far end, dragged back to the start
    s.input(Input::PenDown {
        x: CARD.x + CARD.w - 100,
        y: CARD.y + 70,
    });
    assert!(matches!(s.take_volume(), Some(VolAct::Level(l)) if l >= 95));
    s.input(Input::PenMove {
        x: 60,
        y: CARD.y + 70,
    });
    s.input(Input::PenUp {
        x: 60,
        y: CARD.y + 70,
    });
    assert_eq!(s.take_volume(), Some(VolAct::Level(0)));
    tap(&mut s, Rect::new(CARD.x + CARD.w - 66, CARD.y + 48, 54, 44));
    assert_eq!(s.take_volume(), Some(VolAct::Level(5)));
    // MUTE: the level 0 asked, the level kept, chimes silenced; again
    // gives it back
    let mute = Rect::new(CARD.x + 8, CARD.y + 174, (CARD.w - 24) / 2, 40);
    tap(&mut s, mute);
    assert_eq!(s.take_volume(), Some(VolAct::Level(0)));
    assert!(s.volume_muted() && has(&words(&mut s), b"MUTED"));
    s.set_volume_state(0, false, false);
    assert!(s.volume_muted(), "the image's 0 is the mute, not a level");
    tap(&mut s, mute);
    assert_eq!(s.take_volume(), Some(VolAct::Level(5)));
    assert!(!s.volume_muted());
    // a level set elsewhere (the headset's wheel) while muted unmutes
    tap(&mut s, mute);
    s.take_volume();
    s.set_volume_state(40, false, false);
    assert!(!s.volume_muted());
    // a tap outside only closes it: nothing under it pressed
    tap(&mut s, SOFT_RIGHT);
    assert!(!s.volume_open());
    assert_eq!(s.screen(), screen);
    // the bar beside the speaker is still the shade's
    tap(&mut s, Rect::new(150, 10, 10, 10));
    assert!(s.shade_open() && !s.volume_open());
    tap(&mut s, shade::GRIP);
    // PLAYING ON with a headset: SPEAKER keeps the sound off it, HEADSET
    // gives it back
    s.set_volume_state(40, true, true);
    let key = s.volume_key();
    tap(&mut s, key);
    tap(
        &mut s,
        Rect::new(CARD.x + 8, CARD.y + 126, (CARD.w - 24) / 2, 40),
    );
    assert_eq!(s.take_volume(), Some(VolAct::Speaker(true)));
    s.set_volume_state(40, true, false);
    tap(
        &mut s,
        Rect::new(
            CARD.x + 16 + (CARD.w - 24) / 2,
            CARD.y + 126,
            (CARD.w - 24) / 2,
            40,
        ),
    );
    assert_eq!(s.take_volume(), Some(VolAct::Speaker(false)));
    // the D-pad: Right and Left on the slider step it, Up closes
    s.input(Input::Key(Key::Right));
    assert_eq!(s.take_volume(), Some(VolAct::Level(45)));
    s.input(Input::Key(Key::Left));
    assert_eq!(s.take_volume(), Some(VolAct::Level(40)));
    s.input(Input::Key(Key::Up));
    assert!(!s.volume_open());
    // and reaches it: Start, Right to the bar, Right to the speaker, Enter
    s.set_focus(Some(Target::Bar));
    s.input(Input::Key(Key::Right));
    assert_eq!(s.focus, Some(Target::Volume));
    s.input(Input::Key(Key::Enter));
    assert!(s.volume_open());
    // the ring on the slider when the D-pad opened it; none by the pen
    let ring = |s: &mut Shell| {
        drawn(s)
            .cmds()
            .any(|c| matches!(c, Cmd::Outline { r, .. } if r.y > 36 && r.y < CARD.y + CARD.h))
    };
    assert!(ring(&mut s));
    s.input(Input::Key(Key::Up));
    let key = s.volume_key();
    tap(&mut s, key);
    assert!(
        s.volume_open() && !ring(&mut s),
        "the pen's sheet as the mock-up: no ring"
    );
    s.input(Input::Key(Key::Down));
    assert!(ring(&mut s), "a key shows it");
    // Home closes it and goes on
    s.input(Input::Key(Key::Home));
    assert!(!s.volume_open());
    // SETTINGS opens Music's settings, the sheet closed
    s.use_programs(true);
    let key = s.volume_key();
    tap(&mut s, key);
    let a = tap(
        &mut s,
        Rect::new(
            CARD.x + 16 + (CARD.w - 24) / 2,
            CARD.y + 174,
            (CARD.w - 24) / 2,
            40,
        ),
    );
    // Settings on its Sounds & notifications page (R781)
    assert_eq!(a, Action::OpenProgram(5));
    assert_eq!(s.take_intent(), rp_app::INTENT_SOUNDS);
    assert!(!s.volume_open());
}

#[test]
fn the_shade_opens_from_the_status_bar_and_its_switch_sets_the_look() {
    use rp_weather::settings::Appearance;
    // R448, look sheet item 10 A (the pick, 2026-12-01).
    let mut s = weather(0);
    let screen = s.screen();
    let words = |s: &mut Shell| texts(&drawn(s)).concat();
    let has = |all: &[u8], w: &[u8]| all.windows(w.len()).any(|x| x == w);
    assert!(!s.shade_open());
    tap(&mut s, SHADE_TAP);
    assert!(s.shade_open(), "a tap on the status bar opens it");
    assert_eq!(s.layer_tab(), None, "the page layer steps aside under it");
    let w = words(&mut s);
    for word in [
        &b"LIGHT"[..],
        b"DARK",
        b"REMINDERS",
        b"No reminders",
        b"AUTO: ",
    ] {
        assert!(has(&w, word), "{}", String::from_utf8_lossy(word));
    }
    // DARK: the look fixed dark (Auto off), saved; the shade stays open.
    tap(&mut s, shade::segment(1));
    assert_eq!(s.wset.appearance, Appearance::Dark);
    assert!(!s.light());
    assert!(s.wants(Ask::Save));
    assert!(s.shade_open());
    assert!(has(&words(&mut s), b"AUTO IS OFF"));
    // A tap outside only closes it: nothing under it is tapped.
    tap(&mut s, SOFT_RIGHT);
    assert!(!s.shade_open());
    assert_eq!(s.screen(), screen, "the softkey under the tap not pressed");
    // The D-pad: Left gives light, Enter closes.
    tap(&mut s, SHADE_TAP);
    s.input(Input::Key(Key::Left));
    assert_eq!(s.wset.appearance, Appearance::Light);
    assert!(s.light());
    s.input(Input::Key(Key::Enter));
    assert!(!s.shade_open());
    // The grip closes it; the sheet elsewhere doesn't.
    tap(&mut s, SHADE_TAP);
    tap(&mut s, Rect::new(200, 60, 10, 10));
    assert!(s.shade_open());
    tap(&mut s, shade::GRIP);
    assert!(!s.shade_open());
    // Home closes it and goes on to Today.
    tap(&mut s, SHADE_TAP);
    s.input(Input::Key(Key::Home));
    assert!(!s.shade_open());
    assert_eq!(s.screen(), Screen::Today);
    // Start keeps its own tap.
    tap(&mut s, START);
    assert!(!s.shade_open());
}

#[test]
fn a_swipe_across_today_opens_the_carousel_and_enter_opens_the_glowing_card() {
    // 2026-12-05.
    for (dx, focus, page) in [(-200i32, 1usize, 0u8), (200, 7, 6)] {
        let mut s = shell(true);
        s.use_programs(true);
        let mut t = 10_000;
        s.tick(t);
        assert_eq!(s.screen(), Screen::Today);
        let x0: u16 = if dx < 0 { 400 } else { 80 };
        s.input(Input::PenDown { x: x0, y: 300 });
        for k in 1..=20 {
            t += 10;
            s.tick(t);
            let x = (i32::from(x0) + dx * k / 20) as u16;
            s.input(Input::PenMove { x, y: 302 });
            if k == 10 {
                let v = s
                    .carousel_view()
                    .expect("the ring lifts as the stylus moves");
                assert!(v.pull > 0.3 && v.pull < 0.6, "{v:?}");
            }
        }
        s.input(Input::PenUp {
            x: (i32::from(x0) + dx) as u16,
            y: 302,
        });
        // It settles in the overview, the card in the glow, not opened.
        for _ in 0..40 {
            t += 16;
            s.tick(t);
        }
        let v = s.carousel_view().expect("open");
        assert_eq!((v.pull, v.focus), (1.0, focus));
        assert!(!s.animating());
        assert_eq!(s.screen(), Screen::Today);
        // Enter swoops into it and opens it.
        assert_eq!(s.input(Input::Key(Key::Enter)), Action::Redraw);
        let mut opened = None;
        for _ in 0..40 {
            t += 16;
            if let a @ Action::OpenProgram(_) = s.tick(t) {
                opened = Some(a);
                break;
            }
        }
        assert_eq!(opened, Some(Action::OpenProgram(rp_app::system::PAGES)));
        assert!(s.carousel_view().is_none());
        assert_eq!(s.take_intent(), rp_app::INTENT_PAGE + page);
    }
}

#[test]
fn the_carousels_softkeys_open_a_card_and_move_one_and_the_order_is_kept() {
    // No dead control under the ring (D-pad and stylus everywhere): Open
    // swoops into the card in the glow as Enter does, Edit lifts it (R1146).
    for (x, opens) in [(SOFT_LEFT.x + 40, true), (SOFT_RIGHT.x + 40, false)] {
        let mut s = shell(true);
        s.use_programs(true);
        let mut t = 10_000;
        s.tick(t);
        assert_eq!(s.softkeys(), ("Calendar", "Edit"));
        s.input(Input::PenDown { x: 400, y: 300 });
        for k in 1..=20 {
            t += 10;
            s.tick(t);
            s.input(Input::PenMove {
                x: 400 - 10 * k,
                y: 302,
            });
        }
        s.input(Input::PenUp { x: 200, y: 302 });
        for _ in 0..40 {
            t += 16;
            s.tick(t);
        }
        assert_eq!(s.carousel_view().expect("open").focus, 1);
        assert_eq!(s.softkeys(), ("Open", "Edit"));
        // A stroke down on the key and off it presses nothing.
        let y = SOFT_LEFT.y + 20;
        s.input(Input::PenDown { x, y });
        s.input(Input::PenUp { x: 240, y: 300 });
        assert_eq!(s.carousel_view().expect("still open").pull, 1.0);
        // Down and up on it: pressed.
        s.input(Input::PenDown { x, y });
        assert_eq!(s.input(Input::PenUp { x, y }), Action::Redraw);
        if !opens {
            // Edit lifts the card in the glow; its softkeys, then a move
            // and Done, which keeps the order (R1146).
            assert_eq!(s.softkeys(), ("Done", "Cancel"));
            s.input(Input::Key(Key::Right));
            let done = SOFT_LEFT.x + 40;
            s.input(Input::PenDown { x: done, y });
            let Action::Changed(rp_app::system::Change::Ring(o)) =
                s.input(Input::PenUp { x: done, y })
            else {
                panic!("the new order kept")
            };
            assert_eq!(o.cards(), [0, 2, 1, 3, 4, 5, 6, 7]);
            assert_eq!(s.system().ring, o);
            assert_eq!(s.softkeys(), ("Open", "Edit"));
            // Edit again and Cancel: nothing to keep, the order as it was.
            s.input(Input::PenDown { x, y });
            s.input(Input::PenUp { x, y });
            s.input(Input::Key(Key::Left));
            s.input(Input::PenDown { x, y });
            assert_eq!(s.input(Input::PenUp { x, y }), Action::Redraw);
            assert_eq!(s.system().ring, o);
            assert_eq!(s.softkeys(), ("Open", "Edit"));
            // Today by Home, and Right from it: the first card is now
            // Applications.
            s.input(Input::Key(Key::Home));
        }
        let mut opened = None;
        for _ in 0..40 {
            t += 16;
            if let a @ Action::OpenProgram(_) = s.tick(t) {
                opened = Some(a);
            }
        }
        assert!(s.carousel_view().is_none());
        if opens {
            assert_eq!(opened, Some(Action::OpenProgram(rp_app::system::PAGES)));
            assert_eq!(s.take_intent(), rp_app::INTENT_PAGE);
        } else {
            assert_eq!(opened, None);
            assert_eq!(s.screen(), Screen::Today);
            assert_eq!(s.softkeys(), ("Calendar", "Edit"));
            // (turned to, finding 42)
            assert_eq!(s.input(Input::Key(Key::Right)), Action::Redraw);
            assert_eq!(s.title(), "Applications");
            let there = (0..60).any(|_| {
                t += 16;
                s.tick(t) == Action::OpenProgram(rp_app::system::PAGES)
            });
            assert!(there);
            assert_eq!(s.take_intent(), rp_app::INTENT_PAGE + 1);
        }
    }
}

#[test]
fn home_in_the_carousel_swoops_back_into_today_and_a_program_button_still_works() {
    let mut s = shell(true);
    s.use_programs(true);
    let mut t = 10_000;
    s.tick(t);
    s.input(Input::PenDown { x: 400, y: 300 });
    s.input(Input::PenMove { x: 380, y: 300 });
    s.input(Input::PenMove { x: 150, y: 300 });
    s.input(Input::PenUp { x: 150, y: 300 });
    assert!(s.carousel_view().is_some());
    s.input(Input::Key(Key::Home));
    for _ in 0..60 {
        t += 16;
        s.tick(t);
    }
    assert!(s.carousel_view().is_none());
    assert_eq!(s.screen(), Screen::Today);
    // Again, then the Calendar button: the carousel closes, Calendar opens.
    s.input(Input::PenDown { x: 400, y: 300 });
    s.input(Input::PenMove { x: 380, y: 300 });
    s.input(Input::PenMove { x: 150, y: 300 });
    s.input(Input::PenUp { x: 150, y: 300 });
    assert_eq!(s.input(Input::Key(Key::Calendar)), Action::OpenProgram(0));
    assert!(s.carousel_view().is_none());
}

#[test]
fn start_is_tapped_over_the_carousel() {
    // Run os-0012: the carousel took every touch, Start's too.
    let mut s = shell(true);
    s.use_programs(true);
    let t = 10_000;
    s.tick(t);
    s.input(Input::PenDown { x: 400, y: 300 });
    s.input(Input::PenMove { x: 380, y: 300 });
    s.input(Input::PenMove { x: 150, y: 300 });
    s.input(Input::PenUp { x: 150, y: 300 });
    assert!(s.carousel_view().is_some());
    let (x, y) = (START.x + START.w / 2, START.y + START.h / 2);
    s.input(Input::PenDown { x, y });
    s.input(Input::PenUp { x, y });
    assert!(s.carousel_view().is_none(), "the carousel closed");
    assert!(s.menu_open, "and Start opened");
}

/// A ring page as a program (its title one of `RING_PAGES`).
struct RingPage(&'static str);
impl rp_app::Program for RingPage {
    fn title(&self) -> &'static str {
        self.0
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Today", "Next")
    }
    fn draw(&mut self, _: &mut rp_app::Frame, _: &rp_app::Ctx) {}
    fn event(&mut self, e: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
        // A page with nothing to move to: its keys go unused.
        if matches!(e, rp_app::Event::Key(_)) {
            rp_app::Reply::Nothing
        } else {
            rp_app::Reply::Redraw
        }
    }
}

/// Ticks `s` on 16 ms at a time for `n` frames from `*t`; the last
/// action that opened a program, if any.
fn run_frames(s: &mut Shell, t: &mut u32, n: u32) -> Option<Action> {
    let mut opened = None;
    for _ in 0..n {
        *t += 16;
        if let a @ Action::OpenProgram(_) = s.tick(*t) {
            opened = Some(a);
        }
    }
    opened
}

#[test]
fn the_orb_in_the_bars_middle_lifts_the_ring_by_tap_by_enter_and_by_a_drag_up() {
    // 2026-12-05.
    let (cx, cy) = (ORB.x + ORB.w / 2, ORB.y + ORB.h / 2);
    // A tap on Today: the overview with Today in front and in the glow.
    let mut s = shell(true);
    s.use_programs(true);
    let mut t = 10_000;
    s.tick(t);
    assert!(s.orb_shown());
    assert_eq!(s.hit(cx, cy), Some(Target::Orb));
    s.input(Input::PenDown { x: cx, y: cy });
    assert_eq!(s.input(Input::PenUp { x: cx, y: cy }), Action::Redraw);
    run_frames(&mut s, &mut t, 40);
    let v = s.carousel_view().expect("the orb lifts the ring");
    assert_eq!((v.pull, v.focus), (1.0, 0));
    assert!(!s.orb_shown(), "the orb gives the bar to Today and Open");
    s.input(Input::Key(Key::Home));
    assert_eq!(run_frames(&mut s, &mut t, 40), None);
    assert!(s.carousel_view().is_none());
    assert!(s.orb_shown());

    // By the D-pad: the orb is a target between the softkeys; Enter on it.
    s.focus = Some(Target::SoftLeft);
    s.input(Input::Key(Key::Right));
    assert_eq!(s.focus, Some(Target::Orb));
    s.input(Input::Key(Key::Enter));
    run_frames(&mut s, &mut t, 40);
    assert_eq!(s.carousel_view().expect("by Enter").focus, 0);
    s.input(Input::Key(Key::Home));
    run_frames(&mut s, &mut t, 40);

    // On a ring page (Music, card 3): a drag up follows the stylus, the
    // page's card kept in front; let go past the open share, it opens.
    let page = rp_app::system::RING_PAGES[2];
    s.open_program(Box::leak(Box::new(RingPage(page))));
    run_frames(&mut s, &mut t, 40);
    assert_eq!(s.ring_page_shown(), Some(2));
    assert!(s.orb_shown());
    s.input(Input::PenDown { x: cx, y: cy });
    let mut y = cy;
    for _ in 0..12 {
        t += 16;
        s.tick(t);
        y -= 10;
        s.input(Input::PenMove { x: cx, y });
    }
    assert_eq!(s.screen(), Screen::Today, "the page left for the ring");
    let v = s.carousel_view().expect("the drag lifts it");
    assert!(v.pull > 0.4 && v.pull < 0.6, "{v:?}");
    assert_eq!(v.focus, 3);
    s.input(Input::PenUp { x: cx, y });
    run_frames(&mut s, &mut t, 40);
    let v = s.carousel_view().expect("open");
    assert_eq!((v.pull, v.focus), (1.0, 3));
    s.input(Input::Key(Key::Home));
    run_frames(&mut s, &mut t, 40);

    // A short, slow drag up from a page falls back into that page.
    s.open_program(Box::leak(Box::new(RingPage(page))));
    run_frames(&mut s, &mut t, 40);
    s.input(Input::PenDown { x: cx, y: cy });
    let mut y = cy;
    // (36 px: past the measured slop, R841)
    for _ in 0..4 {
        t += 200;
        s.tick(t);
        y -= 9;
        s.input(Input::PenMove { x: cx, y });
    }
    t += 200;
    s.tick(t);
    s.input(Input::PenUp { x: cx, y });
    assert_eq!(
        run_frames(&mut s, &mut t, 40),
        Some(Action::OpenProgram(rp_app::system::PAGES))
    );
    assert_eq!(s.take_intent(), rp_app::INTENT_PAGE + 2);
    assert!(s.carousel_view().is_none());
}

#[test]
fn nothing_is_drawn_under_the_ring_s_scene_and_today_comes_back_whole() {
    // today-0274 on the X51v: all of Today drawn and dithered under the
    // opaque ring before its first frame, 46 ms.
    let (cx, cy) = (ORB.x + ORB.w / 2, ORB.y + ORB.h / 2);
    for from_page in [false, true] {
        let mut s = shell(true);
        s.use_programs(true);
        s.tick(10_000);
        let _ = drawn(&mut s);
        if from_page {
            s.open_program(Box::leak(Box::new(RingPage(rp_app::system::RING_PAGES[2]))));
            s.settle();
            let _ = drawn(&mut s);
        }
        assert_eq!(s.may_lift(), None);
        s.input(Input::PenDown { x: cx, y: cy });
        assert_eq!(s.may_lift(), Some(if from_page { 3 } else { 0 }));
        s.input(Input::PenUp { x: cx, y: cy });
        assert!(s.carousel_view().is_some());
        assert_eq!(s.may_lift(), None);
        s.set_scene_rows(Some((36, 596)));
        let f = drawn(&mut s);
        assert!(!f.dirty().is_empty(), "the bars");
        for r in f.dirty() {
            assert!(r.y + r.h <= 36 || r.y >= 596, "{r:?} under the ring");
        }
        assert!(f.dirty().iter().any(|r| r.y + r.h == H), "its softkeys");
        // Closed with the scene still standing (the core busy): whole.
        s.input(Input::Key(Key::Home));
        for k in 0..60 {
            s.tick(10_100 + k * 16);
        }
        assert!(s.carousel_view().is_none());
        assert_eq!(drawn(&mut s).dirty(), &[Rect::new(0, 0, W, H)]);
    }
}

#[test]
fn the_ring_lifted_from_a_page_carries_no_closing_window_under_it() {
    use rp_draw::LayerOp;
    // Run os-0010 on the X51v (2026-12-06, R571): the ring lifted from a
    // page's orb ran three refreshes a frame (80 frames 45.5 ms apart, each
    // with 5.1 ms of the 2D engine) where the ring lifted from Today ran
    // two (120 frames 34.5 ms apart, the engine idle), and "close: ... the
    // app's window ended early ...: 86 frames ... in 7509 ms": the page's
    // closing in depth, begun as the page was left, stood still under the
    // ring (the ring's tick comes first) and every ring frame carried its
    // step. The ring's lift is the page's way out: no closing under it.
    let (cx, cy) = (ORB.x + ORB.w / 2, ORB.y + ORB.h / 2);
    let mut s = shell(true);
    s.use_layers(true);
    s.use_programs(true);
    let mut t = 10_000;
    s.tick(t);
    let _ = drawn(&mut s);
    s.open_program(Box::leak(Box::new(RingPage(rp_app::system::RING_PAGES[2]))));
    s.settle();
    let _ = drawn(&mut s);
    assert_eq!(s.ring_page_shown(), Some(2));
    s.input(Input::PenDown { x: cx, y: cy });
    assert_eq!(s.input(Input::PenUp { x: cx, y: cy }), Action::Redraw);
    assert!(s.carousel_view().is_some());
    assert!(!s.opening_app() && !s.closing_app());
    // Its first frame draws the stage; after it the ring's frames change
    // nothing in 2D and carry no layer step.
    let first = drawn(&mut s);
    assert_eq!(layer_op(&first), None);
    for _ in 0..40 {
        t += 16;
        s.tick(t);
        assert!(!s.needs_frame(), "a ring frame with 2D work at {t} ms");
        assert_eq!(layer_op(&drawn(&mut s)), None::<LayerOp>);
    }
    // Home from an app still closes in depth.
    s.input(Input::Key(Key::Home));
    run_frames(&mut s, &mut t, 60);
    assert!(s.carousel_view().is_none());
    s.open_program(Box::leak(Box::new(Plain)));
    s.settle();
    let _ = drawn(&mut s);
    s.input(Input::Key(Key::Home));
    assert!(s.closing_app());
    // Home again while it closes lifts the ring: the closing ends there.
    t += 32;
    s.tick(t);
    let _ = drawn(&mut s);
    s.input(Input::Key(Key::Home));
    assert!(s.carousel_view().is_some(), "Home at home lifts the ring");
    assert!(!s.closing_app());
    let _ = drawn(&mut s);
    for _ in 0..20 {
        t += 16;
        s.tick(t);
        assert_eq!(layer_op(&drawn(&mut s)), None::<LayerOp>);
    }
}

#[test]
fn the_orb_is_on_modern_today_and_the_ring_pages_only() {
    let mut s = shell(true);
    s.use_programs(true);
    s.open_program(Box::leak(Box::new(RingPage("Calendar"))));
    s.tick(20_000);
    assert!(!s.orb_shown(), "an app's bar keeps its own middle");
    assert!(!s.targets().any(|t| t == Target::Orb));
}

#[test]
fn a_page_swooped_into_opens_in_place_and_keeps_its_orb() {
    // The run, 2026-12-05: after the swoop the page's window came in again
    // (the landing), read as it glitching, vanishing and loading, the orb
    // gone meanwhile. The swoop is the entrance.
    let mut s = shell(true);
    s.use_programs(true);
    s.use_layers(true);
    let mut t = 10_000;
    s.tick(t);
    let _ = drawn(&mut s);
    // lifted with Games in the glow (the swipe's way; the D-pad turns
    // straight to the card, R730)
    s.open_place(rp_app::system::Place::Ring(1));
    assert!(s.carousel_view().is_some());
    run_frames(&mut s, &mut t, 40);
    s.input(Input::Key(Key::Enter));
    assert_eq!(
        run_frames(&mut s, &mut t, 40),
        Some(Action::OpenProgram(rp_app::system::PAGES))
    );
    let _ = drawn(&mut s);
    s.open_program(Box::leak(Box::new(RingPage(rp_app::system::RING_PAGES[0]))));
    assert!(!s.opening_app(), "no second entrance");
    assert!(s.orb_shown(), "the orb stays in the bar");
    // The next app opened from it has its entrance again.
    let _ = drawn(&mut s);
    s.input(Input::PenUp { x: 100, y: 300 });
    s.open_program(Box::leak(Box::new(Plain)));
    assert!(s.opening_app());
}

#[test]
fn the_d_pad_reaches_the_orb_below_a_page_and_home_on_today_lifts_the_ring() {
    // The run, 2026-12-05.
    let mut s = shell(true);
    s.use_programs(true);
    s.use_layers(true);
    let mut t = 10_000;
    s.tick(t);
    let _ = drawn(&mut s);
    // Home on Today: the ring, Today's card in front.
    s.input(Input::Key(Key::Home));
    assert!(s.carousel_view().is_some(), "Home at home lifts the ring");
    run_frames(&mut s, &mut t, 40);
    s.input(Input::Key(Key::Right));
    run_frames(&mut s, &mut t, 40);
    s.input(Input::Key(Key::Enter));
    assert_eq!(
        run_frames(&mut s, &mut t, 40),
        Some(Action::OpenProgram(rp_app::system::PAGES))
    );
    let _ = drawn(&mut s);
    s.open_program(Box::leak(Box::new(RingPage(rp_app::system::RING_PAGES[0]))));
    let _ = drawn(&mut s);
    // Down past the page's last: the orb; Up gives the arrows back.
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus, Some(Target::Orb));
    s.input(Input::Key(Key::Up));
    assert_eq!(s.focus, None);
    // Down again and the centre: the ring, this page's card in front.
    s.input(Input::Key(Key::Down));
    s.input(Input::Key(Key::Enter));
    assert!(s.carousel_view().is_some(), "the orb by the D-pad");
    // On a page Home is still Today (Windows Mobile's), not the ring.
    let mut s = shell(true);
    s.use_programs(true);
    s.open_program(Box::leak(Box::new(Plain)));
    s.input(Input::Key(Key::Home));
    assert!(s.carousel_view().is_none());
}

/// A ring page that reads one file from the card, then draws a panel.
static BEHIND_EVENTS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

struct BehindPage {
    asked: bool,
    answered: bool,
}
impl rp_app::Program for BehindPage {
    fn title(&self) -> &'static str {
        rp_app::system::RING_PAGES[4]
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Agenda", "Media")
    }
    fn draw(&mut self, f: &mut rp_app::Frame, cx: &rp_app::Ctx) {
        if self.answered {
            rp_app::kit::panel(f, cx, Rect::new(16, 120, 448, 200));
        }
    }
    fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
        BEHIND_EVENTS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        rp_app::Reply::Redraw
    }
    fn card_ask(&mut self) -> Option<rp_app::NetAsk> {
        (!core::mem::replace(&mut self.asked, true)).then(|| rp_app::NetAsk {
            what: b"CARDLIST",
            arg: rp_app::Text::of(b"pictures"),
        })
    }
    fn net_answer(&mut self, ok: bool, _: &[u8], _: &rp_app::Ctx) -> rp_app::Reply {
        self.answered = ok;
        rp_app::Reply::Redraw
    }
}

/// One program behind Today for every face: turned to the next page it is
/// told what is so now, asks again, and Today isn't redrawn; one that can't
/// turn is let go.
#[test]
fn the_program_behind_today_turns_to_the_next_page() {
    struct Turns(u8, std::rc::Rc<core::cell::Cell<u32>>);
    impl rp_app::Program for Turns {
        fn title(&self) -> &'static str {
            "Turns"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _: &mut Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
        fn system(&mut self, _: &rp_app::system::System) -> rp_app::Reply {
            self.1.set(self.1.get() + 1);
            rp_app::Reply::Redraw
        }
        fn radio(&mut self, _: rp_app::radio::Note, _: &rp_app::Ctx) -> rp_app::Reply {
            self.1.set(self.1.get() + 100);
            rp_app::Reply::Redraw
        }
        fn reopen(&mut self, intent: u8) -> bool {
            self.0 = intent;
            intent < rp_app::INTENT_PAGE + 7
        }
    }
    let mut s = shell(true);
    s.use_programs(true);
    s.tick(10_000);
    assert!(!s.turn_behind(rp_app::INTENT_PAGE), "none held");
    let told = std::rc::Rc::new(core::cell::Cell::new(0));
    drawn(&mut s);
    assert!(!s.needs_frame());
    assert!(s.hold_behind(Box::leak(Box::new(Turns(0, told.clone())))));
    assert!(told.get() >= 100, "the radios told");
    assert!(!s.needs_frame(), "nor for it held");
    told.set(0);
    assert!(s.turn_behind(rp_app::INTENT_PAGE + 3));
    assert_eq!(told.get() % 100, 1, "the settings now");
    assert!(told.get() >= 100, "the radios now");
    assert!(!s.needs_frame(), "Today is not redrawn for it");
    assert_eq!(s.screen(), Screen::Today);
    assert!(s.holds_behind());
    assert!(!s.turn_behind(rp_app::INTENT_PAGE + 7), "no such page");
    assert!(!s.holds_behind(), "let go");
}

/// The page a game was started from is told once it is over: it said "Not
/// played yet" of it until it was left (the emulator, 2026-12-30).
#[test]
fn the_page_under_a_game_is_opened_again_after_it() {
    struct Under(std::rc::Rc<core::cell::Cell<u32>>);
    impl rp_app::Program for Under {
        fn title(&self) -> &'static str {
            "Under"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _: &mut Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
        fn reopen(&mut self, intent: u8) -> bool {
            self.0.set(self.0.get() + 1 + 100 * u32::from(intent));
            true
        }
    }
    let mut s = shell(true);
    s.use_programs(true);
    s.game_ended();
    let told = std::rc::Rc::new(core::cell::Cell::new(0));
    s.open_program(Box::leak(Box::new(Under(told.clone()))));
    drawn(&mut s);
    s.chip_memory_lost();
    s.game_ended();
    assert_eq!(told.get(), 1, "once, plainly");
    assert!(s.needs_frame());
}

/// R504: a ring page held behind Modern's Today reads its files, draws in
/// its own window into a frame for its face, and never shows or takes
/// input; Today isn't redrawn for it; it is let go before anything else.
#[test]
fn a_ring_page_behind_today_reads_and_draws_its_face_unseen() {
    let mut s = shell(true);
    s.use_programs(true);
    let mut t = 10_000;
    s.tick(t);
    let page: &'static mut BehindPage = Box::leak(Box::new(BehindPage {
        asked: false,
        answered: false,
    }));
    assert!(s.hold_behind(page));
    assert!(s.holds_behind());
    assert_eq!(s.screen(), Screen::Today);
    // Its card question, answered quietly.
    drawn(&mut s);
    let (what, arg, _) = s.card_ask().expect("the page's question");
    assert_eq!((what, arg.get()), (&b"CARDLIST"[..], &b"pictures"[..]));
    s.card_answer(true, b"a.jpg\n");
    assert!(!s.needs_frame(), "Today is not redrawn for it");
    assert!(s.card_ask().is_none(), "nothing more to read");
    // Input is Today's.
    s.input(Input::Key(Key::Down));
    s.tick(t + 16);
    t += 16;
    let _ = t;
    // Its face's frame: the page in its window, its glass at the setting.
    let mut f = Frame::new();
    assert!(s.behind_frame(&mut f));
    assert!(f.floor().is_some(), "drawn in its window");
    assert!(
        f.cmds()
            .any(|c| matches!(c, Cmd::Panel { r, .. } if *r == Rect::new(16, 120, 448, 200))),
        "its panel"
    );
    assert_eq!(s.screen(), Screen::Today, "Today still up");
    assert!(s.drop_behind());
    assert!(!s.holds_behind() && !s.drop_behind());
    assert_eq!(
        BEHIND_EVENTS.load(core::sync::atomic::Ordering::Relaxed),
        0,
        "no input reached the page behind"
    );
    // Not on a program's screen, nor under Classic.
    let other: &'static mut BehindPage = Box::leak(Box::new(BehindPage {
        asked: true,
        answered: true,
    }));
    s.open_program(Box::leak(Box::new(RingPage(rp_app::system::RING_PAGES[0]))));
    assert!(!s.hold_behind(other), "only behind Today");
}

/// R511 (2026-12-05): the carousel's stage under the ring is each look's
/// own, never the dark one in the light look.
#[test]
fn the_carousel_s_stage_is_each_look_s_own() {
    for (appearance, look) in [
        (rp_weather::settings::Appearance::Dark, rp_ring::Look::DARK),
        (
            rp_weather::settings::Appearance::Light,
            rp_ring::Look::LIGHT,
        ),
    ] {
        let mut s = shell(true);
        s.use_programs(true);
        s.wset.appearance = appearance;
        let mut t = 10_000;
        s.tick(t);
        let _ = drawn(&mut s);
        s.open_place(rp_app::system::Place::Ring(1));
        assert!(s.carousel_view().is_some());
        run_frames(&mut s, &mut t, 20);
        let mut f = Frame::new();
        s.redraw_all();
        s.frame(&mut f);
        let stage = Rect::new(0, rp_ring::TOP as u16, W, rp_ring::VIEW_H as u16);
        assert!(
            f.cmds()
                .any(|c| matches!(*c, Cmd::Fill { r, color } if r == stage && color == look.stage)),
            "{appearance:?}: the stage in its look's colour"
        );
    }
}

#[test]
fn the_backdrop_a_press_would_open_is_named_ahead_and_is_the_one_the_window_reads() {
    // R547: the host paints it while the stylus is still down.
    use rp_app::kit::tint;
    let mut s = shell(true);
    s.use_programs(true);
    s.use_backdrops(true);
    // Nothing pressed or focused: Weather's, the likeliest (R777).
    assert_eq!(
        s.backdrop_ahead().map(|b| b.tint),
        Some(tint::WEATHER),
        "nothing pressed or focused"
    );
    struct Cal;
    impl rp_app::Program for Cal {
        fn title(&self) -> &'static str {
            "Calendar"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("Back", "")
        }
        fn accent(&self) -> Option<rp_app::Argb> {
            Some(tint::CALENDAR)
        }
        fn draw(&mut self, _: &mut rp_app::Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Redraw
        }
    }
    for (t, want) in [
        (Target::Agenda, tint::CALENDAR),
        (Target::SoftLeft, tint::CALENDAR),
        (Target::TasksLine, tint::TASKS),
        (Target::Quick(0), tint::NOTES),
        (Target::Hero, tint::WEATHER),
        (Target::Day(2), tint::WEATHER),
    ] {
        s.pressed = Some(t);
        assert_eq!(s.backdrop_ahead().map(|b| b.tint), Some(want), "{t:?}");
        // By the D-pad's focus too.
        s.pressed = None;
        s.focus = Some(t);
        assert_eq!(s.backdrop_ahead().map(|b| b.tint), Some(want), "{t:?}");
        s.focus = None;
    }
    // Something that opens no window: no guess.
    s.pressed = Some(Target::Start);
    assert_eq!(s.backdrop_ahead(), None);
    // The guess for Calendar is the picture its window then reads; with
    // the window up there is no guess (the window reads the picture).
    s.pressed = Some(Target::Agenda);
    let ahead = s.backdrop_ahead();
    s.pressed = None;
    s.open_program(Box::leak(Box::new(Cal)));
    s.settle();
    assert_eq!(s.backdrop_key(), ahead);
    assert!(ahead.is_some());
    s.pressed = Some(Target::Start);
    assert_eq!(s.backdrop_ahead(), None);
    // One colour for every window (Settings): the same guess whatever
    // is pressed.
    let mut s = shell(true);
    s.use_programs(true);
    s.system.backdrop.per_app = false;
    s.pressed = Some(Target::Agenda);
    let a = s.backdrop_ahead();
    s.pressed = Some(Target::Hero);
    assert_eq!(s.backdrop_ahead(), a);
}

#[test]
fn the_d_pad_opens_the_shade_from_the_status_bar() {
    // R555 (the HARD rule: every screen by the D-pad and the stylus): Right
    // from Start reaches the bar, Enter opens the shade; Up from below
    // still lands on Start, not the bar.
    let mut s = weather(0);
    s.input(Input::Key(Key::Down));
    assert_eq!(s.focus(), Some(Target::Start));
    s.input(Input::Key(Key::Right));
    assert_eq!(s.focus(), Some(Target::Bar));
    s.input(Input::Key(Key::Enter));
    assert!(s.shade_open(), "Enter on the bar opens the shade");
    s.input(Input::Key(Key::Enter));
    assert!(!s.shade_open(), "Enter closes it again");
    // On Today, Up from the hero goes to Start as before, not the bar.
    let mut t = shell(true);
    drawn(&mut t);
    t.input(Input::Key(Key::Down));
    t.input(Input::Key(Key::Down));
    assert_eq!(t.focus(), Some(Target::Hero));
    t.input(Input::Key(Key::Up));
    assert_eq!(t.focus(), Some(Target::Start));
    t.input(Input::Key(Key::Right));
    assert_eq!(t.focus(), Some(Target::Bar));
    t.input(Input::Key(Key::Down));
    assert_ne!(t.focus(), Some(Target::Bar), "Down leaves the bar");
    // Inside an app: Up lands on Start, Right on the bar, Enter opens it.
    struct Plain;
    impl rp_app::Program for Plain {
        fn title(&self) -> &'static str {
            "Plain"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _: &mut Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
    }
    s.open_program(Box::leak(Box::new(Plain)));
    s.input(Input::Key(Key::Up));
    assert_eq!(s.focus(), Some(Target::Start));
    s.input(Input::Key(Key::Right));
    assert_eq!(s.focus(), Some(Target::Bar));
    s.input(Input::Key(Key::Left));
    assert_eq!(s.focus(), Some(Target::Start));
    s.input(Input::Key(Key::Right));
    s.input(Input::Key(Key::Enter));
    assert!(s.shade_open(), "from inside an app too");
}

#[test]
fn the_screen_recorder_starts_stops_and_is_left_out_of_its_recording() {
    // R554: no key without a recorder; with one, RECORD SCREEN by the
    // stylus and by the D-pad (Down from the switch, Enter), the shade
    // closed as it starts; the bar's mark while it runs is named by its
    // commands so the recording leaves it out; STOP the same ways; the
    // banner's DELETE and OK by both too.
    let mut s = shell(true);
    drawn(&mut s);
    tap(&mut s, SHADE_TAP);
    assert!(s.shade_open());
    assert_eq!(
        tap(&mut s, recorder::KEY),
        Action::Redraw,
        "no recorder: no key"
    );
    s.input(Input::Key(Key::Up));
    assert!(!s.shade_open());
    s.use_recorder(true);
    // The stylus.
    tap(&mut s, SHADE_TAP);
    assert_eq!(
        tap(&mut s, recorder::KEY),
        Action::Recorder(recorder::RecAct::Start)
    );
    assert!(!s.shade_open(), "the shade closes as it starts");
    s.set_recording(Some(recorder::Run {
        ms: 65_000,
        bytes: 300_000,
    }));
    assert!(s.recording());
    let f = drawn(&mut s);
    let hide = s.rec_hidden();
    assert!(!hide.is_empty(), "the bar's mark drawn and named");
    let red = f
        .cmds()
        .enumerate()
        .filter(|(_, c)| matches!(c, Cmd::Fill { color, .. } if *color == recorder::RED))
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    assert!(
        !red.is_empty() && red.iter().all(|i| hide.contains(i)),
        "every red fill is the mark's: {red:?} in {hide:?}"
    );
    let words = f
        .cmds()
        .skip(hide.start)
        .take(hide.len())
        .any(|c| matches!(c, Cmd::Text { text, .. } if f.text_of(*text) == b"1:05"));
    assert!(words, "the time so far, m:ss");
    // The D-pad: the bar, Enter, Down to the key (STOP), Enter.
    s.input(Input::Key(Key::Down));
    s.input(Input::Key(Key::Up));
    while s.focus() != Some(Target::Bar) {
        s.input(Input::Key(Key::Right));
    }
    s.input(Input::Key(Key::Enter));
    assert!(s.shade_open());
    let f = drawn(&mut s);
    assert!(s.rec_hidden().is_empty(), "no mark under the shade");
    assert!(
        texts(&f).iter().any(|t| t == b"1:05   293 KB"),
        "the shade's row: the time and size so far: {:?}",
        texts(&f)
            .iter()
            .map(|t| String::from_utf8_lossy(t).into_owned())
            .collect::<Vec<_>>()
    );
    s.input(Input::Key(Key::Down));
    s.input(Input::Key(Key::Up));
    assert!(s.shade_open(), "Up from the key goes back to the switch");
    s.input(Input::Key(Key::Down));
    assert_eq!(
        s.input(Input::Key(Key::Enter)),
        Action::Recorder(recorder::RecAct::Stop)
    );
    assert!(!s.shade_open());
    s.set_recording(None);
    // The banner: DELETE by the stylus.
    s.rec_saved(Some(recorder::Run {
        ms: 84_000,
        bytes: 2_202_009,
    }));
    let f = drawn(&mut s);
    assert!(
        texts(&f)
            .iter()
            .any(|t| t == b"1 min 24 s, 2.1 MB on the card")
    );
    // R852 (kit os-0043: both recordings deleted a second after they were
    // saved): the taps made while it was written, queued, arrive as the
    // banner goes up and press nothing, DELETE included
    let mut now = 50_000;
    s.tick(now);
    assert_eq!(tap(&mut s, recorder::banner_key(0)), Action::Nothing);
    now += recorder::BANNER_GRACE_MS - 1;
    s.tick(now);
    assert_eq!(tap(&mut s, recorder::banner_key(0)), Action::Nothing);
    assert_eq!(s.input(Input::Key(Key::Enter)), Action::Nothing);
    assert!(
        texts(&drawn(&mut s))
            .iter()
            .any(|t| t == b"SCREEN RECORDING SAVED")
    );
    // read and pressed: DELETE goes
    now += 1;
    s.tick(now);
    assert_eq!(
        tap(&mut s, recorder::banner_key(0)),
        Action::Recorder(recorder::RecAct::Delete)
    );
    // OK by the D-pad (Enter alone is OK; Left then Enter is DELETE).
    s.rec_saved(Some(recorder::Run::default()));
    s.tick(now);
    now += recorder::BANNER_GRACE_MS;
    s.tick(now);
    assert_eq!(s.input(Input::Key(Key::Enter)), Action::Redraw);
    let f = drawn(&mut s);
    assert!(!texts(&f).iter().any(|t| t == b"SCREEN RECORDING SAVED"));
    s.rec_saved(Some(recorder::Run::default()));
    s.tick(now);
    now += recorder::BANNER_GRACE_MS;
    s.tick(now);
    s.input(Input::Key(Key::Left));
    assert_eq!(
        s.input(Input::Key(Key::Enter)),
        Action::Recorder(recorder::RecAct::Delete)
    );
}

#[test]
fn a_ring_page_opened_in_depth_gets_its_orb_once_it_lands() {
    // emu-apps, 2026-12-06: the Pages program's bar kept the divider the
    // opening drew under it; the orb came only when something else moved.
    let mut s = shell(true);
    s.use_programs(true);
    s.use_layers(true);
    s.open_in_depth(false);
    s.tick(1_000);
    let _ = drawn(&mut s);
    s.input(Input::PenUp { x: 100, y: 300 });
    s.open_program(Box::leak(Box::new(RingPage(rp_app::system::RING_PAGES[1]))));
    assert!(s.opening_app());
    let mut t = 1_000;
    while s.opening_app() {
        t += 16;
        let _ = s.tick(t);
        let _ = drawn(&mut s);
        assert!(t < 5_000, "the opening lands");
    }
    assert!(s.orb_shown());
    assert!(s.needs_frame(), "the bar drawn again with the orb");
    let f = drawn(&mut s);
    assert!(
        f.dirty().iter().any(|d| d.union(&ORB) == *d),
        "{:?}",
        f.dirty()
    );
    assert!(f.cmds().any(|c| matches!(
        c,
        Cmd::Image { x, y, .. } if ORB.contains_point(*x, *y)
    )));
}

#[test]
fn the_shade_s_all_settings_key_opens_settings_by_the_pen_and_the_d_pad() {
    // One Settings (the pick A for R586, 2026-12-07): the shade's
    // shortcut to Settings' home, only where programs are opened.
    let mut s = weather(0);
    tap(&mut s, SHADE_TAP);
    let has = |all: &[u8], w: &[u8]| all.windows(w.len()).any(|x| x == w);
    assert!(
        !has(&texts(&drawn(&mut s)).concat(), b"ALL SETTINGS"),
        "no programs: no key"
    );
    s.input(Input::Key(Key::Up));
    assert!(!s.shade_open(), "no key: Up closes as before");
    s.use_programs(true);
    tap(&mut s, SHADE_TAP);
    assert!(has(&texts(&drawn(&mut s)).concat(), b"ALL SETTINGS"));
    assert_eq!(
        tap(&mut s, shade::SETTINGS_KEY),
        Action::OpenProgram(shade::SETTINGS_APP)
    );
    assert!(!s.shade_open(), "the shade closed as Settings opens");
    assert_eq!(
        rp_app::system::APPS[usize::from(shade::SETTINGS_APP)],
        "Settings"
    );
    // The D-pad: Up from the switch to the key, Down back (Left and Right
    // there pick no look), Up and Enter open it.
    tap(&mut s, SHADE_TAP);
    let look = s.wset.appearance;
    s.input(Input::Key(Key::Up));
    assert!(s.shade_open());
    s.input(Input::Key(Key::Right));
    assert_eq!(s.wset.appearance, look, "Right on the key picks no look");
    s.input(Input::Key(Key::Down));
    s.input(Input::Key(Key::Up));
    assert_eq!(
        s.input(Input::Key(Key::Enter)),
        Action::OpenProgram(shade::SETTINGS_APP)
    );
    // Up twice: the key, then closed.
    tap(&mut s, SHADE_TAP);
    s.input(Input::Key(Key::Up));
    s.input(Input::Key(Key::Up));
    assert!(!s.shade_open());
}

#[test]
fn the_look_is_one_setting_wherever_it_is_set() {
    use rp_app::system::{Change, Light, Motion};
    use rp_weather::settings::Appearance;
    // The shade's DARK is the system's look (Settings' Look shows it, the
    // system's file keeps it), and a later change elsewhere doesn't put
    // the old look back.
    let mut s = weather(0);
    tap(&mut s, SHADE_TAP);
    tap(&mut s, shade::segment(1));
    assert_eq!(s.system().light, Light::Dark);
    assert!(s.system_owed(), "kept with the system's settings");
    assert!(!s.system_owed(), "once");
    s.input(Input::Key(Key::Enter));
    s.change_system(Change::Motion(Motion::Calm));
    assert_eq!(s.wset.appearance, Appearance::Dark, "not put back");
    assert!(!s.light());
    // And Settings' ask sets the shade's look.
    s.change_system(Change::Light(Light::Light));
    assert_eq!(s.wset.appearance, Appearance::Light);
    assert_eq!(s.system().light, Light::Light);
}

#[test]
fn an_app_s_settings_place_opens_the_app_on_its_settings_page() {
    use rp_app::system::Place;
    let mut s = weather(0);
    s.use_programs(true);
    assert_eq!(s.open_place(Place::AppSettings(1)), Action::OpenProgram(1));
    assert_eq!(s.take_intent(), rp_app::INTENT_SETTINGS);
    s.open_place(Place::WeatherSettings);
    assert_eq!(s.screen(), Screen::WeatherSettings);
    tap(&mut s, SOFT_LEFT);
    assert_eq!(s.screen(), Screen::Weather, "Back to the Weather app");
}

#[test]
fn start_s_tools_leave_start_where_settings_has_them() {
    let mut s = shell(true);
    let n = s.menu_len();
    assert_eq!(n, Shell::menu_entries(true, true));
    assert!((0..n).any(|i| s.menu_label(i) == "Sky test"));
    s.start_tools(false);
    let n = s.menu_len();
    assert_eq!(n, Shell::menu_entries(true, false));
    assert!((0..n).all(|i| s.menu_label(i) != "Sky test" && s.menu_label(i) != "Align screen"));
    assert_eq!(s.menu_label(n - 1), BACK_TO_LOADER);
}

#[test]
fn the_band_s_station_key_opens_your_station_by_pen_and_d_pad() {
    // Run os-0012 (the screen had no key that led
    // to it): R469 had moved R138's STATION button into the
    // band's menu. Back on the band once the station answers.
    let mut s = weather(0);
    s.open_weather();
    s.settle();
    assert!(s.station_key().is_none(), "no station yet: no key");
    s.set_station_from_tempest(br#"{"current_conditions":{"air_temperature":18.0}}"#);
    s.settle();
    let k = s.station_key().expect("the key");
    assert!(texts(&drawn(&mut s)).contains(&b"STATION".to_vec()));
    // Never over the dots or the alert's chip.
    assert!(k.right() <= rp_app::menu::MORE.x);
    if let Some((a, _)) = s.alert_chip() {
        assert!(a.right() <= k.x);
    }
    tap(&mut s, k);
    assert_eq!(s.screen(), Screen::Station);
    tap(&mut s, SOFT_LEFT);
    assert_eq!(s.screen(), Screen::Weather);
    // The D-pad reaches it too: Right along the band from the place,
    // Left from the dots, Right back.
    s.settle();
    s.set_focus(Some(Target::PlaceMenu));
    s.input(Input::Key(Key::Right));
    if s.focus == Some(Target::Alert) {
        s.input(Input::Key(Key::Right));
    }
    assert_eq!(s.focus, Some(Target::StationKey), "Right from the place");
    s.input(Input::Key(Key::Right));
    assert_eq!(s.focus, Some(Target::More), "then the dots");
    s.input(Input::Key(Key::Left));
    assert_eq!(s.focus, Some(Target::StationKey), "Left from the dots");
    s.input(Input::Key(Key::Right));
    assert_eq!(s.focus, Some(Target::More), "and Right back");
    s.input(Input::Key(Key::Left));
    s.input(Input::Key(Key::Enter));
    assert_eq!(s.screen(), Screen::Station);
}

#[test]
fn a_notice_in_the_soft_bar_s_middle_is_not_crossed_by_its_divider() {
    // The previews' "Key kept" (2026-12-07): an app's soft bar divider, a
    // 1-pixel line at its middle, drawn through the notice's words.
    let mut s = weather(0);
    s.open_weather();
    s.settle();
    let divider = |s: &mut Shell| {
        drawn(s).cmds().any(
            |c| matches!(*c, Cmd::Tint { r, .. } if r.x == W / 2 && r.w == 1 && r.y >= SOFTKEYS.y),
        )
    };
    assert!(divider(&mut s), "the divider between the soft keys");
    // (the slot style's case; the toast leaves the bar alone, R558)
    s.set_notice_style(NoticeStyle::Slot);
    s.show_notice("Key kept");
    assert!(!divider(&mut s), "none through the notice");
}

/// R629: the contrast dial reaches the theme's colors. At the default step
/// a frame is command for command today's; at another every paint color's
/// channels go through `from_default`, alpha kept, and the identities
/// (a clear, the panels' tokens, the wash, kept paper) never change.
#[test]
fn the_dial_maps_paint_colors_and_leaves_identities_and_the_default_alone() {
    let colors = |f: &Frame| -> Vec<u32> {
        f.cmds()
            .filter_map(|c| match c {
                Cmd::Fill { color, .. } | Cmd::Text { color, .. } => Some(*color),
                _ => None,
            })
            .collect()
    };
    let mut a = shell(true);
    let base = colors(&drawn(&mut a));
    let mut b = shell(true);
    b.set_dial(rp_draw::look::DEFAULT_STEP, false);
    assert_eq!(colors(&drawn(&mut b)), base, "the default: today's colors");
    let mut c = shell(true);
    c.set_dial(9, false);
    let m = rp_draw::look::from_default(9, false);
    let got = colors(&drawn(&mut c));
    assert_eq!(got.len(), base.len());
    assert!(got != base, "step 9 changes the screen's colors");
    for (g, o) in got.iter().zip(&base) {
        assert_eq!(*g, dial_color(*o, &m));
        assert_eq!(g >> 24, o >> 24, "alpha kept");
    }
    for id in [rp_draw::CLEAR, WASH] {
        assert_eq!(dial_color(id, &m), id, "{id:08X} is an identity");
    }
    // R630: the glass panels' art, which the renderer expands, gets the
    // map with the frame; none at the default (the art as made).
    assert_eq!(drawn(&mut c).dial(), Some((9, false)));
    assert_eq!(drawn(&mut b).dial(), None);
    assert_eq!(drawn(&mut a).dial(), None);
}

/// R665: Today's slot pages through the cards chosen, in their order, by
/// the dots under it (a tap or Enter by the D-pad); the Wireless card
/// shows the radios the OS hands over and opens Wireless; one card on
/// hides the dots; the tasks line is only on the agenda.
#[test]
fn todays_slot_pages_through_the_chosen_cards() {
    use rp_app::radio::{BtNow, Now, WifiNow};
    use rp_app::system::{Change, TodayCard};
    let mut s = shell(true);
    s.use_programs(true);
    assert_eq!(s.today_card(), TodayCard::Agenda);
    assert!(s.targets().any(|t| t == Target::Cards));
    assert!(s.targets().any(|t| t == Target::TasksLine));
    tap_t(&mut s, Target::Cards);
    assert_eq!(s.today_card(), TodayCard::Wireless);
    assert!(!s.targets().any(|t| t == Target::TasksLine));
    let mut name = [0u8; 32];
    name[..4].copy_from_slice(b"Axim");
    let mut dev = [0u8; 32];
    dev[..3].copy_from_slice(b"A50");
    let now = Now {
        wifi: WifiNow::Joined {
            name,
            len: 4,
            addr: [192, 168, 1, 114],
        },
        bt: BtNow::Connected { name: dev, len: 3 },
    };
    assert!(s.set_radios(now), "a change shown owes a frame");
    assert!(!s.set_radios(now), "no change, no frame");
    let t = texts(&drawn(&mut s));
    assert!(t.iter().any(|x| x == b"WIRELESS"));
    assert!(t.iter().any(|x| x == b"Axim"));
    assert!(t.iter().any(|x| x == b"192.168.1.114"));
    assert!(t.iter().any(|x| x == b"A50"));
    assert_eq!(tap_t(&mut s, Target::Agenda), Action::OpenProgram(7));
    // By the D-pad: Enter on the dots turns back to the agenda.
    s.focus = Some(Target::Cards);
    s.input(Input::Key(Key::Enter));
    assert_eq!(s.today_card(), TodayCard::Agenda);
    // Only Wireless on: no dots, the slot is Wireless.
    let mut only = s.system().today;
    only.order = [TodayCard::Wireless, TodayCard::Agenda];
    only.on = [true, false];
    s.change_system(Change::Today(only));
    assert_eq!(s.today_card(), TodayCard::Wireless);
    assert!(!s.targets().any(|t| t == Target::Cards));
}

/// A program that shows its press while the pen is down, clears it on the
/// lift and answers the lift with nothing (as a tap that lands on no key).
struct Presser(bool);

impl rp_app::Program for Presser {
    fn title(&self) -> &'static str {
        "Presser"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, f: &mut Frame, _cx: &rp_app::Ctx) {
        f.push(Cmd::Fill {
            r: Rect::new(20, 100, 200, 40),
            color: if self.0 { 0xFF20_60C0 } else { 0x8040_4040 },
        });
    }
    fn event(&mut self, e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        match e {
            rp_app::Event::PenDown { .. } => {
                self.0 = true;
                rp_app::Reply::Redraw
            }
            rp_app::Event::PenUp { .. } => {
                self.0 = false;
                rp_app::Reply::Nothing
            }
            _ => rp_app::Reply::Nothing,
        }
    }
}

/// R688 (os-0016: 4 lifts in apps with no frame after a touch that drew;
/// the user's): a lift after a touch that drew is drawn whatever the
/// program answers; a lift after a touch that drew nothing still costs
/// nothing.
#[test]
fn a_press_shown_is_never_left_on_the_screen_by_a_silent_lift() {
    let mut s = shell(true);
    s.open_program(Box::leak(Box::new(Presser(false))));
    drawn(&mut s);
    assert_eq!(s.input(Input::PenDown { x: 60, y: 120 }), Action::Redraw);
    drawn(&mut s);
    assert_eq!(
        s.input(Input::PenUp { x: 60, y: 120 }),
        Action::Redraw,
        "the press cleared reaches the screen"
    );
    drawn(&mut s);
    s.open_program(Box::leak(Box::new(Plain)));
    drawn(&mut s);
    assert_eq!(s.input(Input::PenDown { x: 60, y: 120 }), Action::Nothing);
    assert_eq!(
        s.input(Input::PenUp { x: 60, y: 120 }),
        Action::Nothing,
        "nothing drawn, nothing to draw"
    );
}

/// What a program heard from the radios (the test of R700's fix).
struct Listener(&'static core::cell::RefCell<std::vec::Vec<rp_app::radio::Note>>);

impl rp_app::Program for Listener {
    fn title(&self) -> &'static str {
        "Listener"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn radio(&mut self, n: rp_app::radio::Note, _cx: &rp_app::Ctx) -> rp_app::Reply {
        self.0.borrow_mut().push(n);
        rp_app::Reply::Nothing
    }
}

/// A program that answers the radios' word with an ask of its own (as
/// Wireless does: the connection after a pairing, the chime owed once a
/// headset connects).
struct Answerer(Option<rp_app::radio::Ask>);

impl rp_app::Program for Answerer {
    fn title(&self) -> &'static str {
        "Answerer"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn radio(&mut self, n: rp_app::radio::Note, _cx: &rp_app::Ctx) -> rp_app::Reply {
        if n == rp_app::radio::Note::Paired {
            self.0 = Some(rp_app::radio::Ask::Connect(0x80));
        }
        rp_app::Reply::Nothing
    }
    fn radio_ask(&mut self) -> Option<rp_app::radio::Ask> {
        self.0.take()
    }
}

/// Kit os-0023: what a program asks in answer to the radios reaches the
/// OS at once, with no tap between (the log's Connect came 6.6 s after
/// the pairing it answered, with the next tap).
#[test]
fn an_ask_made_in_answer_to_the_radios_goes_without_a_tap() {
    use rp_app::radio::{Ask, Note};
    let mut s = shell(true);
    s.use_programs(true);
    drawn(&mut s);
    s.open_program(Box::leak(Box::new(Answerer(None))));
    drawn(&mut s);
    while s.take_radio_ask().is_some() {}
    s.radio_note(Note::Paired);
    assert_eq!(s.take_radio_ask(), Some(Ask::Connect(0x80)));
}

/// An app opened while the radios are on hears so at once: each radio's
/// state and the network joined (kit os-0018, 2026-12-11: Wireless showed
/// both off while Today's card showed them on). With both off it hears
/// that, and nothing joined.
#[test]
fn an_app_opened_hears_the_radios_as_they_are() {
    use rp_app::radio::{BtNow, Note, Now, WifiNow};
    let mut name = [0u8; 32];
    name[..4].copy_from_slice(b"Axim");
    let heard: &'static core::cell::RefCell<std::vec::Vec<Note>> =
        Box::leak(Box::new(core::cell::RefCell::new(std::vec::Vec::new())));
    let mut s = shell(true);
    s.use_programs(true);
    s.set_radios(Now {
        wifi: WifiNow::Joined {
            name,
            len: 4,
            addr: [192, 168, 1, 114],
        },
        bt: BtNow::On,
    });
    s.open_program(Box::leak(Box::new(Listener(heard))));
    assert_eq!(
        heard.borrow().as_slice(),
        &[
            Note::Radios {
                wifi: true,
                bt: true
            },
            Note::WifiJoined {
                name,
                len: 4,
                addr: [192, 168, 1, 114]
            },
        ]
    );
    let heard: &'static core::cell::RefCell<std::vec::Vec<Note>> =
        Box::leak(Box::new(core::cell::RefCell::new(std::vec::Vec::new())));
    let mut s = shell(true);
    s.use_programs(true);
    s.open_program(Box::leak(Box::new(Listener(heard))));
    assert_eq!(
        heard.borrow().as_slice(),
        &[Note::Radios {
            wifi: false,
            bt: false
        }]
    );
}

/// The keyboard's own button (kit os-0018, 2026-12-11): in the middle of
/// the bottom bar while a program has a field; a tap puts the keyboard
/// away with the field still the program's, another brings it back; with
/// no field, no button.
#[test]
fn the_keyboard_button_puts_the_keyboard_away_and_brings_it_back() {
    let mut s = contacts_shell();
    assert!(
        !s.targets().any(|t| t == Target::Keys),
        "no field, no button"
    );
    ada_to_her_number(&mut s);
    assert!(s.targets().any(|t| t == Target::Keys));
    assert!(s.prog_field.is_some());
    let _ = log_of(&mut s);
    tap_t(&mut s, Target::Keys);
    drawn(&mut s);
    assert_eq!(s.prog_field, None, "the keyboard away");
    // R868: each tap in the run log with what it did
    let log = log_of(&mut s);
    assert!(
        log.contains("keyboard: its button tapped, the keys away"),
        "{log}"
    );
    assert!(s.targets().any(|t| t == Target::Keys), "its button stays");
    tap_t(&mut s, Target::Keys);
    drawn(&mut s);
    assert!(s.prog_field.is_some(), "the keyboard back");
    let log = log_of(&mut s);
    assert!(
        log.contains("keyboard: its button tapped, the keys up"),
        "{log}"
    );
}

/// R707 (kit os-0018: the X51v's battery died with no warning and nothing
/// in the log): the low notice at the gauge's 10% once per drain, never on
/// the dock's power.
#[test]
fn the_battery_low_notice_comes_once_a_drain_and_never_docked() {
    let mut s = shell(false);
    // (awake: under the standby clock a notice waits for the wake, R1182)
    s.allow_standby(false);
    s.set_battery(Battery {
        mv: 3_900,
        docked: false,
        level: 60,
    });
    assert_eq!(s.notice(), None);
    s.set_battery(Battery {
        mv: 3_600,
        docked: true,
        level: 8,
    });
    assert_eq!(s.notice(), None, "docked: charging, no warning");
    s.set_battery(Battery {
        mv: 3_600,
        docked: false,
        level: 8,
    });
    assert_eq!(s.notice(), Some("Battery low: dock it"));
    let f = drawn(&mut s);
    assert!(
        f.dirty()
            .iter()
            .any(|d| d.intersect(&TITLE_CLOCK) == TITLE_CLOCK)
    );
    // the notice gone, the battery lower still: not again
    s.tick(s.now.wrapping_add(60_000));
    s.set_battery(Battery {
        mv: 3_580,
        docked: false,
        level: 5,
    });
    assert_ne!(s.notice(), Some("Battery low: dock it"));
    // nearly gone: said once more, in its own words
    s.set_battery(Battery {
        mv: 3_540,
        docked: false,
        level: 3,
    });
    assert_eq!(s.notice(), Some("Battery almost empty"));
    s.tick(s.now.wrapping_add(60_000));
    s.set_battery(Battery {
        mv: 3_530,
        docked: false,
        level: 2,
    });
    assert_eq!(s.notice(), None);
    // charged on the dock, then drained again: warned again
    s.set_battery(Battery {
        mv: 4_000,
        docked: true,
        level: 80,
    });
    s.tick(s.now.wrapping_add(60_000));
    s.set_battery(Battery {
        mv: 3_590,
        docked: false,
        level: 7,
    });
    assert_eq!(s.notice(), Some("Battery low: dock it"));
}

/// R701 (kit os-0018): on Today with nothing focused the D-pad's left and
/// right lift the carousel as a swipe does; a page asking for the ring
/// (its swipe or the D-pad past its side) lifts it with its card in the
/// glow.
#[test]
fn left_and_right_turn_to_the_card_beside_and_a_page_s_swipe_lifts_the_carousel() {
    // The D-pad past Today's side: straight to the card beside, Games on
    // the right, System on the left (R730, 2026-12-11), no carousel and
    // not the focus on Start. Turned to as a face of the ring at full
    // size (finding 42), its name and softkeys there from the first
    // frame, then its page.
    for (k, page, name, keys) in [
        (Key::Right, 0u8, "Games", ("Today", "Applications")),
        (Key::Left, 6, "System", ("Agenda", "Today")),
    ] {
        let mut want = shell(true);
        want.use_programs(true);
        want.tick(10_000);
        let want = want.open_place(rp_app::system::Place::Page(page));
        assert_ne!(want, Action::Nothing);
        let mut s = shell(true);
        s.use_programs(true);
        s.tick(10_000);
        assert_eq!(s.screen(), Screen::Today);
        assert_eq!(s.input(Input::Key(k)), Action::Redraw, "{k:?}");
        assert_eq!((s.title(), s.softkeys()), (name, keys));
        let (mut t, mut half) = (10_000, false);
        let got = loop {
            t += 16;
            let a = s.tick(t);
            if a == want {
                break t - 10_000;
            }
            let v = s.carousel_view().expect("turning");
            assert_eq!(v.pull, 0.0, "the card stays full size");
            half |= (0.2..0.8).contains(&v.spin.abs());
            assert!(t < 11_000, "{k:?}: never there");
        };
        assert!(half, "{k:?}: seen on its way");
        assert!((200..=700).contains(&got), "{k:?}: {got} ms");
        assert!(s.carousel_view().is_none(), "{k:?}: over");
        // Motion None: there at once, no turn.
        let mut s = shell(true);
        s.use_programs(true);
        s.system.motion = rp_app::system::Motion::None;
        s.tick(10_000);
        assert_eq!(s.input(Input::Key(k)), want, "{k:?}: at once");
        assert!(s.carousel_view().is_none());
    }
    let mut s = shell(true);
    s.use_programs(true);
    s.tick(10_000);
    s.open_place(rp_app::system::Place::Ring(4));
    let mut t = 10_000;
    for _ in 0..40 {
        t += 16;
        s.tick(t);
    }
    let v = s.carousel_view().expect("lifted");
    assert_eq!((v.pull, v.focus), (1.0, 4));
    assert_eq!(s.screen(), Screen::Today);
}

/// A headset connected before an app opens is told to it (kit os-0019: the
/// Games page said the sound was on the X51v's speaker with the headset
/// connected). Forgotten, it isn't.
#[test]
fn an_app_opened_hears_the_devices_connected_before_it() {
    use rp_app::radio::{BtNow, Kind, Note, Now, WifiNow};
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    let heard: &'static core::cell::RefCell<std::vec::Vec<Note>> =
        Box::leak(Box::new(core::cell::RefCell::new(std::vec::Vec::new())));
    let mut s = shell(true);
    s.use_programs(true);
    s.set_radios(Now {
        wifi: WifiNow::Off,
        bt: BtNow::On,
    });
    let a50 = Note::Found {
        id: 3,
        name,
        len: 3,
        kind: Kind::Headset,
        paired: true,
        connected: true,
    };
    s.radio_note(Note::Found {
        id: 3,
        name,
        len: 3,
        kind: Kind::Headset,
        paired: true,
        connected: false,
    });
    s.radio_note(a50);
    s.radio_note(Note::Found {
        id: 9,
        name,
        len: 3,
        kind: Kind::Headset,
        paired: false,
        connected: false,
    });
    s.open_program(Box::leak(Box::new(Listener(heard))));
    let got = heard.borrow();
    assert_eq!(
        got.iter()
            .filter(|n| matches!(n, Note::Found { .. }))
            .count(),
        1,
        "{got:?}"
    );
    assert!(got.contains(&a50), "the headset as connected: {got:?}");
    drop(got);
    s.radio_note(Note::Forgot);
    heard.borrow_mut().clear();
    s.open_program(Box::leak(Box::new(Listener(heard))));
    assert!(
        !heard
            .borrow()
            .iter()
            .any(|n| matches!(n, Note::Found { .. }))
    );
}

/// The X51v's log of games4: the clock face up within 40 ms of the end of a
/// game longer than the wait, though its player's hands were on it all along.
#[test]
fn a_game_that_ends_is_not_met_by_the_clock_face() {
    let mut s = shell(false);
    drawn(&mut s);
    s.set_battery(Battery {
        mv: 3_800,
        docked: false,
        level: 64,
    });
    s.input(Input::Key(Key::Down));
    let end = s.now + 10 * IDLE_BATTERY_MS;
    s.back_from_game();
    s.tick(end);
    assert!(!s.on_standby(), "just back from ten minutes of play");
    s.tick(end + IDLE_BATTERY_MS - 1_000);
    assert!(!s.on_standby());
    s.tick(end + IDLE_BATTERY_MS + 10);
    assert!(s.on_standby(), "left alone since, it comes as ever");
}

/// R136 (the clock face on an idle Axim): a minute idle on battery the face comes
/// up with the light at the standby level; the touch that wakes it only
/// wakes it; on the dock the wait is longer; never without a battery read
/// (the emulator's and previews' screens are compared).
#[test]
fn a_minute_idle_on_battery_brings_the_clock_face_and_a_touch_wakes_it() {
    let texts = |f: &Frame| -> std::vec::Vec<std::vec::Vec<u8>> {
        f.cmds()
            .filter_map(|c| match c {
                Cmd::Text { text, .. } => Some(f.text_of(*text).to_vec()),
                _ => None,
            })
            .collect()
    };
    let mut s = shell(false);
    drawn(&mut s);
    // no battery read: never
    s.tick(IDLE_BATTERY_MS + 1_000);
    assert!(!s.on_standby(), "no meter: no standby");
    s.set_battery(Battery {
        mv: 3_800,
        docked: false,
        level: 64,
    });
    s.input(Input::Key(Key::Down));
    let t0 = s.now;
    s.tick(t0 + IDLE_BATTERY_MS / 2);
    assert!(!s.on_standby(), "half a minute: not yet");
    // an input resets the wait
    s.input(Input::Key(Key::Down));
    let t1 = s.now;
    s.tick(t1 + IDLE_BATTERY_MS - 1_000);
    assert!(!s.on_standby());
    assert_eq!(s.tick(t1 + IDLE_BATTERY_MS + 10), Action::Redraw);
    assert!(s.on_standby());
    assert_eq!(s.backlight_level(), STANDBY_LIGHT);
    let f = drawn(&mut s);
    let words = texts(&f);
    assert!(
        words.iter().any(|w| w == b"64%"),
        "the battery on the face: {words:?}"
    );
    assert!(
        words.len() <= 3,
        "the face is the time, date and battery only: {words:?}"
    );
    // the touch that wakes: only wakes
    let menu_before = s.menu_open;
    s.input(Input::PenDown { x: 20, y: 620 });
    s.input(Input::PenUp { x: 20, y: 620 });
    assert!(!s.on_standby(), "awake");
    assert_eq!(s.menu_open, menu_before, "the waking tap pressed nothing");
    assert_eq!(s.backlight_level(), s.system().light_level);
    // a night level: a touch keeps it, a button never wakes to a dark screen
    s.system.light_level = 2;
    s.enter_standby();
    assert_eq!(s.backlight_level(), 2, "the face no brighter than chosen");
    s.input(Input::PenUp { x: 20, y: 620 });
    assert_eq!(s.backlight_level(), 2);
    s.enter_standby();
    s.input(Input::Key(Key::Down));
    assert_eq!(s.backlight_level(), rp_app::system::LIGHT_LEVEL_WAKE);
    // docked: five minutes
    s.set_battery(Battery {
        mv: 4_100,
        docked: true,
        level: 90,
    });
    let t2 = s.now;
    s.tick(t2 + IDLE_BATTERY_MS * 2);
    assert!(!s.on_standby(), "docked: longer");
    s.tick(t2 + IDLE_DOCKED_MS + 10);
    assert!(s.on_standby());
    let f = drawn(&mut s);
    assert!(texts(&f).iter().any(|w| w == b"90%, charging"));
}

/// R740: the power button puts the screen out at once, with no battery read
/// too; a touch or the D-pad in a pocket doesn't bring it back, a program
/// button or power does and does nothing else; a hot or empty battery
/// meanwhile leaves it out.
#[test]
fn the_power_button_puts_the_screen_out_and_a_pocket_does_not_wake_it() {
    let mut s = shell(false);
    drawn(&mut s);
    s.power_off();
    assert!(s.is_off() && s.on_standby());
    assert_eq!(s.backlight_level(), 0);
    s.input(Input::PenDown { x: 20, y: 620 });
    s.input(Input::PenUp { x: 20, y: 620 });
    s.input(Input::Key(Key::Enter));
    assert!(s.is_off(), "a pocket's touch");
    s.set_battery_hot(true);
    s.set_battery(Battery {
        mv: 3_500,
        docked: false,
        level: 0,
    });
    assert!(s.is_off(), "still off");
    s.set_battery(Battery {
        mv: 3_800,
        docked: false,
        level: 64,
    });
    let screen = s.screen();
    assert_eq!(s.input(Input::Key(Key::Calendar)), Action::Redraw);
    assert!(!s.is_off() && !s.on_standby());
    assert_eq!(s.screen(), screen, "the waking press opened nothing");
    assert_eq!(s.backlight_level(), s.system().light_level);
    s.power_off();
    s.power_on();
    assert!(!s.on_standby());
    assert_eq!(s.backlight_level(), s.system().light_level);
}

/// R740: the dock's power and the battery each keep the brightness last
/// chosen on them, and a restart (the record) knows whose is whose.
#[test]
fn the_battery_and_the_dock_each_keep_their_brightness() {
    use rp_app::system::{Change, light_level_of, light_level_record};
    let mut s = shell(false);
    let on = |s: &mut Shell, docked| {
        s.set_battery(Battery {
            mv: 3_900,
            docked,
            level: 64,
        });
    };
    let set = |s: &mut Shell, l| s.system = s.system.with(Change::LightLevel(l)).unwrap();
    on(&mut s, false);
    set(&mut s, 40);
    on(&mut s, true);
    assert_eq!(s.backlight_level(), 40, "none chosen for the dock yet");
    set(&mut s, 90);
    on(&mut s, false);
    assert_eq!(s.backlight_level(), 40);
    let kept = light_level_record(s.system.light_level, s.system.light_other);
    on(&mut s, true);
    assert_eq!(s.backlight_level(), 90);
    // restarted from the record made on battery, now docked
    let mut t = shell(false);
    (t.system.light_level, t.system.light_other) = light_level_of(&kept).unwrap();
    on(&mut t, true);
    assert_eq!(t.backlight_level(), 90);
}

/// R740: the power button held puts the light out with everything working,
/// and a wake from standby always comes back lit.
#[test]
fn the_light_put_out_by_hand_stays_out_until_asked_or_woken() {
    let mut s = shell(false);
    s.toggle_light();
    assert!(!s.on_standby());
    assert_eq!(s.backlight_level(), 0);
    s.input(Input::Key(Key::Down));
    assert_eq!(s.backlight_level(), 0, "a key works in the dark");
    s.toggle_light();
    assert_eq!(s.backlight_level(), s.system().light_level);
    s.toggle_light();
    s.power_off();
    s.input(Input::Key(Key::Home));
    assert_eq!(s.backlight_level(), s.system().light_level);
}

/// R707: the battery empty off the dock: the face at once, its words lit low
/// for 10 s, then dark; a touch in the dark lights them 5 s more, one in
/// their light wakes the OS; docked, back to the brightness chosen.
#[test]
fn an_empty_battery_says_so_then_goes_dark() {
    let empty = Battery {
        mv: 3_500,
        docked: false,
        level: 0,
    };
    let said = |s: &mut Shell| {
        texts(&drawn(s))
            .iter()
            .any(|w| w == b"Battery empty: dock to charge")
    };
    let mut s = shell(false);
    s.tick(1_000);
    s.set_battery(Battery { level: 4, ..empty });
    assert!(!s.on_standby());
    s.set_battery(empty);
    assert!(s.on_standby(), "at once");
    assert_eq!(s.backlight_level(), STANDBY_LIGHT, "lit low");
    assert!(s.needs_frame() && said(&mut s), "the face says it");
    s.tick(1_000 + EMPTY_LIT_MS - 1);
    assert_eq!(s.backlight_level(), STANDBY_LIGHT);
    s.tick(1_000 + EMPTY_LIT_MS);
    assert_eq!(s.backlight_level(), 0, "then dark");
    s.redraw(Rect::new(0, 0, 1, 1));
    assert!(!s.needs_frame(), "the light off: nothing drawn");
    // a touch, and a button: the words again, nothing woken
    let mut t = 20_000;
    for by in [Input::PenUp { x: 20, y: 620 }, Input::Key(Key::Down)] {
        s.tick(t);
        assert_eq!(s.input(by), Action::Redraw);
        assert!(s.on_standby(), "only lit");
        assert_eq!(s.backlight_level(), STANDBY_LIGHT);
        assert!(s.needs_frame() && said(&mut s));
        s.tick(t + EMPTY_AGAIN_MS);
        assert_eq!(s.backlight_level(), 0);
        t += 20_000;
    }
    // a second one in their light: the OS, for a minute at most
    s.tick(t);
    s.input(Input::Key(Key::Down));
    s.input(Input::Key(Key::Down));
    assert!(!s.on_standby(), "a gauge too early locks nobody out");
    assert_eq!(s.backlight_level(), s.system().light_level);
    s.tick(t + IDLE_BATTERY_MS);
    assert!(s.on_standby());
    assert_eq!(s.backlight_level(), STANDBY_LIGHT);
    s.tick(t + IDLE_BATTERY_MS + EMPTY_LIT_MS);
    assert_eq!(s.backlight_level(), 0);
    // on the dock: lit as the clock is, and a key wakes it
    s.set_battery(Battery {
        mv: 3_700,
        docked: true,
        level: 0,
    });
    assert_eq!(s.backlight_level(), STANDBY_LIGHT);
    s.input(Input::Key(Key::Down));
    assert!(!s.on_standby());
    assert_eq!(s.backlight_level(), s.system().light_level);
    assert!(s.needs_frame(), "the light back: drawn");
    // over an open app: the same face
    let mut s = shell(false);
    s.screen = Screen::Program;
    s.tick(1_000);
    s.set_battery(empty);
    assert_eq!(s.backlight_level(), STANDBY_LIGHT);
    assert!(said(&mut s), "the face says it over an app too");
    s.tick(1_000 + EMPTY_LIT_MS);
    assert_eq!(s.backlight_level(), 0);
}

#[test]
fn the_air_key_changes_when_a_headset_connects_or_goes_and_only_then() {
    // kit os-0019: the carousel takes its faces again when this
    // changes.
    use rp_app::radio::{BtNow, Kind, Note, WifiNow};
    let mut s = shell(true);
    s.set_radios(rp_app::radio::Now {
        wifi: WifiNow::Off,
        bt: BtNow::On,
    });
    let quiet = s.air_key();
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    let headset = |connected| Note::Found {
        id: 3,
        name,
        len: 3,
        kind: Kind::Headset,
        paired: true,
        connected,
    };
    s.radio_note(headset(false));
    assert_eq!(s.air_key(), quiet, "paired, not connected: the faces stand");
    s.radio_note(headset(true));
    let on = s.air_key();
    assert_ne!(
        on, quiet,
        "the headset connected: the faces are taken again"
    );
    s.radio_note(headset(true));
    assert_eq!(s.air_key(), on, "told again, nothing changed");
    s.radio_note(headset(false));
    assert_eq!(s.air_key(), quiet, "gone: back as before");
    s.set_radios(rp_app::radio::Now {
        wifi: WifiNow::Looking,
        bt: BtNow::On,
    });
    assert_ne!(s.air_key(), quiet, "a radio switched");
}

#[test]
fn the_bt_signal_is_kept_for_a_program_opened_later_and_dropped_with_the_link() {
    use rp_app::radio::{BtNow, Kind, Note, WifiNow};
    let mut s = shell(true);
    s.set_radios(rp_app::radio::Now {
        wifi: WifiNow::Off,
        bt: BtNow::On,
    });
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    let headset = |connected| Note::Found {
        id: 3,
        name,
        len: 3,
        kind: Kind::Headset,
        paired: true,
        connected,
    };
    s.radio_note(headset(true));
    s.radio_note(Note::BtSignal { percent: 64 });
    let heard = Box::leak(Box::new(std::cell::RefCell::new(Vec::new())));
    s.open_program(Box::leak(Box::new(Listener(heard))));
    assert!(
        heard.borrow().contains(&Note::BtSignal { percent: 64 }),
        "told on opening"
    );
    s.radio_note(headset(false));
    heard.borrow_mut().clear();
    s.open_program(Box::leak(Box::new(Listener(heard))));
    assert!(
        !heard
            .borrow()
            .iter()
            .any(|n| matches!(n, Note::BtSignal { .. })),
        "the link gone: no signal told"
    );
}

#[test]
fn the_standby_face_shows_the_skys_glyph_and_the_temperature_once_a_forecast_came() {
    // 2026-12-11.
    let face = |real: bool| {
        let mut s = shell(true);
        // the X51v's store: the shell given it, then the pack's pictures
        // in every slot left (a small picture short of its own slots takes
        // the next size up: the glyph's slot, unless held from the start)
        const CLASSES: [(u16, u16, u8); 2] = [
            (Size::Mid.side(), Size::Mid.side(), 2),
            (crate::STANDBY_GLYPH, crate::STANDBY_GLYPH, 1),
        ];
        let pics: &'static rp_draw::pics::Pics<'static> =
            Box::leak(Box::new(rp_draw::pics::Pics::new(
                Box::leak(vec![0; rp_draw::pics::Pics::words(&CLASSES)].into_boxed_slice()),
                &CLASSES,
            )));
        s.give_pics(pics);
        while pics.alloc(4, 4).is_some() {}
        assert_eq!(pics.used(), 3, "every slot taken");
        if real {
            let mut wx = rp_weather::sample();
            wx.place = rp_weather::Name::new("Portland");
            s.set_forecast(wx);
        }
        s.set_battery(Battery {
            mv: 3_850,
            docked: false,
            level: 64,
        });
        s.input(Input::Key(Key::Down));
        let now = s.now();
        s.tick(now + IDLE_BATTERY_MS + 10);
        assert!(s.on_standby());
        let mut f = Frame::new();
        s.frame(&mut f);
        let pic = f
            .cmds()
            .any(|c| matches!(c, Cmd::Pic { y, .. } if *y < 220));
        let deg = f
            .cmds()
            .any(|c| matches!(*c, Cmd::Text { text, .. } if f.text_of(text) == [rp_weather::DEG]));
        (pic, deg)
    };
    assert_eq!(
        face(true),
        (true, true),
        "the glyph and the degrees over the time"
    );
    assert_eq!(
        face(false),
        (false, false),
        "the built-in sample isn't the sky outside"
    );
}

/// R724 (kit os-0020): each radio step said in the OS's notice as it starts
/// and as it ends, a step under way kept up until its result, a note
/// repeated said nothing, and a bonded device heard during a search never
/// called "no answer".
#[test]
fn the_radios_steps_are_told_as_they_happen_and_only_once() {
    use rp_app::radio::{Ask, Kind, Note};
    let mut s = shell(false);
    s.tick(1000);
    let words = |s: &Shell| s.radio_words().map(<[u8]>::to_vec);
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    let head = |connected| Note::Found {
        id: 0x80,
        name,
        len: 3,
        kind: Kind::Headset,
        paired: true,
        connected,
    };
    // the radios as first told: nothing said
    s.radio_note(Note::Radios {
        wifi: false,
        bt: false,
    });
    assert_eq!(words(&s), None);
    s.radio_asked(Ask::Power(true));
    assert_eq!(words(&s).as_deref(), Some(&b"Bluetooth: turning on..."[..]));
    // still up past a result's two and a half seconds: it takes time
    assert_eq!(s.tick(4000), s.tick(4000));
    assert!(words(&s).is_some(), "a step under way stays up");
    s.radio_note(Note::Radios {
        wifi: false,
        bt: true,
    });
    assert_eq!(words(&s).as_deref(), Some(&b"Bluetooth on"[..]));
    // told again as a program opens: nothing new
    s.radio_note(Note::Radios {
        wifi: false,
        bt: true,
    });
    assert_eq!(words(&s).as_deref(), Some(&b"Bluetooth on"[..]));
    // a search, the bonded headset heard during it: no "no answer"
    s.radio_note(head(false));
    s.radio_asked(Ask::Search);
    s.radio_note(head(false));
    assert_eq!(
        words(&s).as_deref(),
        Some(&b"Bluetooth: looking for devices..."[..])
    );
    s.radio_note(Note::SearchDone);
    assert_eq!(words(&s).as_deref(), Some(&b"Bluetooth: search done"[..]));
    // a connection by name, then its result
    s.radio_asked(Ask::Connect(0x80));
    assert_eq!(words(&s).as_deref(), Some(&b"Connecting to A50..."[..]));
    s.radio_note(head(true));
    assert_eq!(words(&s).as_deref(), Some(&b"A50 connected"[..]));
    // told again connected: nothing new; then dropped
    s.radio_note(head(true));
    assert_eq!(words(&s).as_deref(), Some(&b"A50 connected"[..]));
    s.radio_note(head(false));
    assert_eq!(words(&s).as_deref(), Some(&b"A50 disconnected"[..]));
    // a connection that never came: said, not left connecting
    s.radio_asked(Ask::Connect(0x80));
    s.radio_note(head(false));
    assert_eq!(words(&s).as_deref(), Some(&b"A50: no answer"[..]));
    // a fixed notice afterwards is its own words again
    s.radio_note(Note::Radios {
        wifi: true,
        bt: true,
    });
    assert_eq!(words(&s).as_deref(), Some(&b"Wi-Fi on"[..]));
}

/// R724: a network joined is said once; told again as each program opens,
/// or known from the radios' state, it says nothing.
#[test]
fn a_wifi_join_is_said_once() {
    use rp_app::radio::Note;
    let mut s = shell(false);
    s.tick(1000);
    let mut name = [0u8; 32];
    name[..4].copy_from_slice(b"Home");
    let joined = Note::WifiJoined {
        name,
        len: 4,
        addr: [0; 4],
    };
    s.radio_note(joined);
    assert_eq!(s.radio_words(), Some(&b"Wi-Fi: connected to Home"[..]));
    s.tick(1000 + 5000);
    assert_eq!(s.radio_words(), None, "gone after its time");
    s.radio_note(joined);
    assert_eq!(s.radio_words(), None, "told again: nothing said");
}

/// R733 (the photo, kit os-0020): a word's glow hugs small words and is
/// never a box behind a big one: over every font the shell and its apps
/// draw with, a word's glow is no piece taller than the limit plus its
/// feather.
#[test]
fn no_glow_is_a_box_behind_big_text() {
    // glowing fonts at the device's sizes: the caption's (a 20 px glyph)
    // up to Weather's hero (its 72 px digits, BIG_GLOW's 101 px line)
    static TALL: [Glyph; 0xB1 - 0x20] = [Glyph {
        w: 40,
        h: 72,
        left: 0,
        top: 72,
        advance: 44,
        cover: &[255; 40 * 72],
        sub: 0,
    }; 0xB1 - 0x20];
    static SMALL: [Glyph; 0xB1 - 0x20] = [Glyph {
        w: 10,
        h: 20,
        left: 0,
        top: 20,
        advance: 12,
        cover: &[255; 10 * 20],
        sub: 0,
    }; 0xB1 - 0x20];
    let font = |glyphs: &'static [Glyph], line| Font {
        line,
        ascent: line - 4,
        first: 0x20,
        glyphs,
        glow: None,
        glows: true,
        more: None,
    };
    let (big, small) = (font(&TALL, 101), font(&SMALL, 24));
    assert!(
        rp_draw::glow_ring(&small, 0xFFFF_FFFF, b"SEATTLE").is_some(),
        "a caption keeps its glow"
    );
    assert!(
        rp_draw::glow_ring(&big, 0xFFFF_FFFF, b"72").is_none(),
        "the hero's numerals have none"
    );
    // the glow is the word's glyphs moved at most 3 px: no box at any size
    for &(dx, dy, _) in &rp_draw::GLOW_RING {
        assert!(dx.abs() <= 3 && dy.abs() <= 3);
    }
}

/// R722 (the photo, kit os-0021): a glowing word drawn by the CPU renderer
/// over a mid grey changes no pixel farther than 3 px from its own ink, in
/// every font the shell and its apps draw with.
#[test]
fn a_glow_hugs_its_letters_never_a_box() {
    use rp_draw::Renderer;
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;
    let s = shell(false);
    let f = s.program_fonts();
    let (w, h) = (240u32, 60u32);
    let draw = |font: &'static Font, word: &[u8]| -> Vec<u32> {
        let (mut px, mut plane) = (
            vec![0u32; (w * h) as usize],
            vec![0u8; (w * h * 4) as usize],
        );
        {
            let mut r = CpuRenderer::new(
                Layer::new(&mut px, w, h, w as usize).unwrap(),
                &mut plane,
                w as usize * 4,
                PlaneFormat::Argb8888,
            );
            let mut fr = Frame::new();
            fr.damage(Rect::new(0, 0, w as u16, h as u16));
            fr.push(Cmd::Fill {
                r: Rect::new(0, 0, w as u16, h as u16),
                color: 0xFF80_8080,
            });
            fr.text(10, 40, font, 0xFFFF_FFFF, word);
            r.draw(&fr);
        }
        px
    };
    for (name, font) in [("ui", f.ui), ("label", f.label), ("title", f.title)] {
        let Some(twin) = font.glow.or(font.glows.then_some(font)) else {
            continue;
        };
        let plain: &'static Font = Box::leak(Box::new(Font {
            glow: None,
            glows: false,
            more: None,
            ..*twin
        }));
        for word in [&b"Contacts"[..], b"Settings", b"Weather"] {
            let (with, ink) = (draw(twin, word), draw(plain, word));
            let grey = 0xFF80_8080u32;
            let near = |x: i32, y: i32| {
                (-3..=3).any(|dy: i32| {
                    (-3..=3).any(|dx: i32| {
                        let (xx, yy) = (x + dx, y + dy);
                        xx >= 0
                            && yy >= 0
                            && (xx as u32) < w
                            && (yy as u32) < h
                            && ink[(yy as u32 * w + xx as u32) as usize] != grey
                    })
                })
            };
            let mut glowed = 0;
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    let i = (y as u32 * w + x as u32) as usize;
                    if with[i] != ink[i] {
                        glowed += 1;
                        assert!(
                            near(x, y),
                            "{name} {:?}: glow at {x},{y}, more than 3 px from ink",
                            core::str::from_utf8(word)
                        );
                    }
                }
            }
            assert!(glowed > 0, "{name}: it glows");
        }
    }
}

/// R697 (kit os-0018): no weather picture is ever drawn into the top bar
/// (the Start button, the title, the clock), on Today and on every Weather
/// page, scrolled to its top, middle, end and pulled past its top, with the
/// Start menu shut and open, and through the app's opening and closing.
/// R697, the recording and photos (kits os-0022, os-0023): the Weather
/// band's glass rode up over the top bar (the Start key and the title under
/// it) as the app opened and stayed 14 rows over it once settled. Every
/// frame of the opening, from the tap to settled, and every page: nothing
/// drawn starts inside the bar and runs on below it (the bar's own pieces
/// end at its bottom; a whole-screen background starts at row 0), and the
/// band's lift is seen to happen.
#[test]
fn nothing_crosses_the_top_bars_edge_while_weather_opens_or_after() {
    fn check(s: &mut Shell, what: &str) {
        s.dirty(Rect::new(0, 0, W, H));
        let f = drawn(s);
        for (c, clip) in f.cmds_clipped() {
            let b = c.bounds(&f).intersect(&clip);
            if b.is_empty() {
                continue;
            }
            assert!(
                !(b.y > 0 && b.y < TITLE.bottom() && b.bottom() > TITLE.bottom()),
                "{what}: {c:?} seen at {b:?}, from inside the top bar down past it"
            );
        }
    }
    let mut s = shell(true);
    s.use_planes(true);
    drawn(&mut s);
    tap(&mut s, HERO);
    assert_eq!(s.screen(), Screen::Weather);
    let (mut frames, mut lifted) = (0, 0);
    let mut t = s.now;
    while frames < 200 {
        if s.weather_lift() > 0 {
            lifted += 1;
        }
        check(&mut s, &std::format!("opening, frame {frames}"));
        t += 16;
        s.tick(t);
        frames += 1;
    }
    assert!(lifted > 0, "the opening's lift was stepped through");
    for page in 0..4u8 {
        let mut s = weather(page);
        check(&mut s, &std::format!("page {page} settled"));
    }
}

#[test]
fn no_weather_picture_reaches_the_top_bar_on_any_page_or_motion() {
    fn check(s: &mut Shell, what: &str) {
        s.dirty(Rect::new(0, 0, W, H));
        let f = drawn(s);
        for (c, clip) in f.cmds_clipped() {
            if !matches!(c, Cmd::Pic { .. } | Cmd::Cover { .. } | Cmd::Pic16 { .. }) {
                continue;
            }
            let b = c.bounds(&f).intersect(&clip);
            assert!(
                b.is_empty() || b.y >= TITLE.bottom(),
                "{what}: a picture at {b:?} reaches the top bar"
            );
            assert!(
                b.is_empty() || (b.y >= TITLE.bottom() && b.bottom() <= SOFTKEYS.y),
                "{what}: a picture at {b:?} reaches a bar"
            );
        }
        // the page's own layer (on the planes) shown inside its window,
        // clear of both bars, and down while the Start menu is open (the
        // menu is drawn on screen 0, under the layer: R697, kit os-0022)
        if let Some(v) = s.page_layer() {
            assert!(
                v.win.y >= TITLE.bottom(),
                "{what}: the page layer's window {:?} reaches the top bar",
                v.win
            );
            assert!(
                v.win.bottom() <= SOFTKEYS.y,
                "{what}: the page layer's window {:?} reaches the Start bar",
                v.win
            );
            assert!(
                !s.menu_open(),
                "{what}: the page layer {:?} up over the open Start menu",
                v.win
            );
        }
    }
    // The pages on the planes, as the X51v has them (the check of the
    // layer above never ran before: the fixtures drew on screen 0).
    let weather = |page: u8| {
        let mut s = weather(page);
        s.use_planes(true);
        s.settle();
        s
    };
    let shell = |planes: bool| {
        let mut s = shell(planes);
        s.use_planes(true);
        s
    };
    let mut layers_seen = 0;
    let mut s = shell(true);
    drawn(&mut s);
    check(&mut s, "Today");
    tap(&mut s, START);
    check(&mut s, "Today, the Start menu open");
    for page in 0..4u8 {
        let mut s = weather(page);
        let most = weather_app::max_scroll(page);
        for (i, to) in [0, most / 2, most].into_iter().enumerate() {
            let mut s2 = weather(page);
            if to > 0 {
                s2.input(Input::PenDown { x: 240, y: 600 });
                s2.input(Input::PenMove { x: 240, y: 560 });
                s2.input(Input::PenMove {
                    x: 240,
                    y: 560u16.saturating_sub(to),
                });
                s2.input(Input::PenUp {
                    x: 240,
                    y: 560u16.saturating_sub(to),
                });
                s2.settle();
            }
            check(&mut s2, &format!("page {page}, scroll step {i}"));
            layers_seen += u32::from(s2.page_layer().is_some());
            tap(&mut s2, START);
            check(
                &mut s2,
                &format!("page {page}, scroll step {i}, the Start menu open"),
            );
        }
        // pulled past the top, held
        s.input(Input::PenDown { x: 240, y: 300 });
        s.input(Input::PenMove { x: 240, y: 320 });
        s.input(Input::PenMove { x: 240, y: 460 });
        check(&mut s, &format!("page {page}, pulled past its top"));
        s.input(Input::PenUp { x: 240, y: 460 });
    }
    // the opening and closing, frame by frame
    let mut s = shell(true);
    drawn(&mut s);
    tap(&mut s, HERO);
    let t0 = s.now;
    for k in 0..40 {
        s.tick(t0 + k * 16);
        check(&mut s, &format!("opening, {} ms", k * 16));
    }
    s.settle();
    s.input(Input::Key(Key::Home));
    let t0 = s.now;
    for k in 0..40 {
        s.tick(t0 + k * 16);
        check(&mut s, &format!("closing, {} ms", k * 16));
    }
    assert!(
        layers_seen >= 6,
        "the pages were on the layer: {layers_seen}"
    );
}

#[test]
fn hourlys_patches_cover_every_pixel_a_new_hour_changes() {
    // R698 (kit os-0021): a pick patches the shown picture in place, so
    // every pixel that differs between two hours' pictures must lie in the
    // patches (the marks while the pen is held, the card and cells after).
    let mut s = weather(1);
    s.use_planes(true);
    for (from, to) in [(0u8, 1u8), (3, 9), (11, 0), (5, 17), (20, 2)] {
        let _ = s.swap_hour_pick(from);
        let a = picture_of(&mut s, 1);
        let _ = s.swap_hour_pick(to);
        let b = picture_of(&mut s, 1);
        let (rects, n) = s.hourly_patches(from, true);
        let (marks, m) = s.hourly_patches(from, false);
        let inside =
            |rs: &[Rect], x: u32, y: u32| rs.iter().any(|r| r.contains_point(x as u16, y as u16));
        let mut differ = 0;
        for (i, (p, q)) in a.iter().zip(&b).enumerate() {
            if p != q {
                differ += 1;
                let (x, y) = (i as u32 % 480, i as u32 / 480);
                assert!(
                    inside(&rects[..n], x, y),
                    "{from} -> {to}: pixel {x},{y} changed outside the patches"
                );
            }
        }
        assert!(differ > 0, "{from} -> {to}: the pictures differ");
        // the marks' patches are the graph's alone and small
        assert!(m <= 2);
        for r in &marks[..m] {
            assert!(
                u32::from(r.w) * u32::from(r.h) < 1000,
                "a mark is a thin line"
            );
        }
    }
}

/// R724 (kit os-0021): the Wireless button brings up a card over any screen
/// saying what a second press does, with the time left and each radio's
/// state; a tap or the D-pad on a radio switches that one alone; the
/// radio's words show on the card, not twice; it goes when its time is up.
#[test]
fn the_wireless_button_shows_its_card() {
    use rp_app::radio::{Ask, BtNow, Now, WifiNow};
    use wireless_key::{CARD, SHOWN_MS, radio_key};
    let mut s = shell(false);
    s.set_radios(Now {
        wifi: WifiNow::Looking,
        bt: BtNow::Off,
    });
    s.tick(10_000);
    let has = |f: &Frame, w: &[u8]| texts(f).iter().any(|t| t == w);
    assert!(!has(&drawn(&mut s), b"WIRELESS BUTTON"));
    // one press does its step at once (the cycle, kit os-0023): Wi-Fi
    // on and Bluetooth off, so Bluetooth on
    s.input(Input::Key(Key::Wireless));
    assert_eq!(s.take_radio_ask(), Some(Ask::Power(true)));
    assert_eq!(s.take_radio_ask(), None);
    let f = drawn(&mut s);
    assert!(has(&f, b"WIRELESS BUTTON"), "the card is up");
    // the radio's own words as it switches (R724), the next press's
    // once it is quiet
    assert!(has(&f, b"Bluetooth: turning on..."), "live words");
    s.set_radios(Now {
        wifi: WifiNow::Looking,
        bt: BtNow::On,
    });
    s.tick(10_100);
    let f = drawn(&mut s);
    assert!(has(&f, b"WI-FI") && has(&f, b"BLUETOOTH"));
    assert!(
        has(&f, b"ON") && !has(&f, b"OFF"),
        "each radio's state: both on"
    );
    assert!(s.notice().is_none(), "not said twice under the soft keys");
    s.set_radios(Now {
        wifi: WifiNow::Looking,
        bt: BtNow::Off,
    });
    // a tap on Bluetooth switches it alone; the card stays
    let k = radio_key(1);
    s.input(Input::PenDown {
        x: k.x + 10,
        y: k.y + 10,
    });
    s.input(Input::PenUp {
        x: k.x + 10,
        y: k.y + 10,
    });
    assert_eq!(s.take_radio_ask(), Some(Ask::Power(true)));
    assert_eq!(s.take_radio_ask(), None);
    let f = drawn(&mut s);
    assert!(has(&f, b"WIRELESS BUTTON"));
    assert!(
        has(&f, b"Bluetooth: turning on..."),
        "the radio's words on the card"
    );
    assert!(s.notice().is_none());
    // the D-pad: Right to Bluetooth, Enter switches it
    s.input(Input::Key(Key::Right));
    s.input(Input::Key(Key::Enter));
    assert_eq!(s.take_radio_ask(), Some(Ask::Power(true)));
    // quick presses go on round the cycle before the radios answer: the
    // radios still say Wi-Fi on, Bluetooth off
    s.tick(13_000);
    s.input(Input::Key(Key::Wireless));
    s.input(Input::Key(Key::Wireless));
    s.input(Input::Key(Key::Wireless));
    assert_eq!(s.take_radio_ask(), Some(Ask::Power(true)));
    assert_eq!(s.take_radio_ask(), Some(Ask::WifiPower(false)));
    assert_eq!(s.take_radio_ask(), Some(Ask::Power(false)));
    assert_eq!(s.take_radio_ask(), None);
    // gone once its time is up, the screen under it drawn again
    s.tick(13_000 + SHOWN_MS + 100);
    let f = drawn(&mut s);
    assert!(!has(&f, b"WIRELESS BUTTON"));
    assert!(f.dirty().iter().any(|d| d.intersect(&CARD) == CARD));
    // a tap off the card closes it and goes on to what is under
    s.input(Input::Key(Key::Wireless));
    s.input(Input::PenDown { x: 240, y: 500 });
    assert!(!has(&drawn(&mut s), b"WIRELESS BUTTON"));
}

/// Wi-Fi that can't start (its files not on the card) doesn't keep the
/// Wireless button from Bluetooth: with the card still up the next press
/// goes on round the cycle, and says so.
#[test]
fn the_wireless_button_goes_on_to_bluetooth_when_wi_fi_cannot_start() {
    use rp_app::radio::{Ask, BtNow, Now, WifiNow};
    use wireless_key::SHOWN_MS;
    let mut s = shell(false);
    let radios = |wifi, bt| Now { wifi, bt };
    s.set_radios(radios(WifiNow::Off, BtNow::Off));
    s.tick(10_000);
    s.input(Input::Key(Key::Wireless));
    assert_eq!(s.take_radio_ask(), Some(Ask::WifiPower(true)));
    // on its way, then off again by itself
    s.set_radios(radios(WifiNow::Looking, BtNow::Off));
    s.tick(10_100);
    s.set_radios(radios(WifiNow::Off, BtNow::Off));
    s.tick(10_300);
    s.input(Input::Key(Key::Wireless));
    assert_eq!(s.take_radio_ask(), Some(Ask::Power(true)));
    s.set_radios(radios(WifiNow::Off, BtNow::On));
    s.tick(10_600);
    // Bluetooth alone: the next one switches it off, as ever
    s.input(Input::Key(Key::Wireless));
    assert_eq!(s.take_radio_ask(), Some(Ask::Power(false)));
    s.set_radios(radios(WifiNow::Off, BtNow::Off));
    s.tick(10_900);
    // and with the card gone it begins with Wi-Fi again
    s.tick(11_000 + 2 * SHOWN_MS);
    s.input(Input::Key(Key::Wireless));
    assert_eq!(s.take_radio_ask(), Some(Ask::WifiPower(true)));
    assert_eq!(s.take_radio_ask(), None);
}

/// R746 (kit os-0023: ALL the panes): the Weather app's pages and the
/// Start menu over it, in both looks at settings away from the approved
/// ones: every panel is the settings' own glass (a pane, a key, the
/// chosen glow), none a fixed art of its own.
#[test]
fn every_weather_pane_is_the_one_glass_at_the_settings() {
    use glass::{GRID, Grid, NO_SET, Which, make};
    let sets = make(Box::leak(Box::new(Grid {
        sets: [NO_SET; GRID],
        glows: crate::glass::NO_GLOWS,
    })));
    for page in 0..4u8 {
        for light in [false, true] {
            let mut s = weather(page);
            s.give_glass(Some(sets));
            let mut sys = s.system();
            sys.tints = [20, 80];
            sys.glass = 30;
            sys.light = if light {
                rp_app::system::Light::Light
            } else {
                rp_app::system::Light::Dark
            };
            s.set_system(sys);
            s.dirty(Rect::new(0, 0, W, H));
            let f = drawn(&mut s);
            let own: Vec<*const rp_draw::PanelArt> = [
                Which::Window,
                Which::WindowPressed,
                Which::Key,
                Which::KeyDown,
                Which::On,
            ]
            .iter()
            .map(|&w| core::ptr::from_ref(s.glass.art(w, light)))
            .collect();
            let mut n = 0;
            for c in f.cmds() {
                if let Cmd::Panel { r, art, .. } = *c {
                    n += 1;
                    assert!(
                        own.contains(&core::ptr::from_ref(art)),
                        "page {page}, light {light}: the panel at {r:?} is not the settings' glass (its body {:08X}, {:?})",
                        art.rows[32],
                        art.xf
                    );
                    assert_eq!(art.xf.level, 30, "page {page}: the pane at {r:?}");
                }
            }
            assert!(n > 0 || page == 3, "page {page}: panes drawn");
        }
    }
}

/// R741: a battery too hot rests the device once and says so; not again
/// while it stays hot, and again only after it has cooled.
#[test]
fn a_hot_battery_rests_the_device_once_a_heat() {
    let mut s = shell(false);
    s.set_battery_hot(true);
    assert!(s.on_standby(), "rested");
    assert_eq!(s.notice(), Some("Battery hot: resting"));
    s.leave_standby();
    s.set_battery_hot(true);
    assert!(!s.on_standby(), "not again while still hot");
    s.set_battery_hot(false);
    assert!(!s.on_standby());
    s.set_battery_hot(true);
    assert!(s.on_standby(), "a new heat rests it again");
}

#[test]
fn settings_sounds_page_rules_the_chimes_and_asks_the_volume() {
    // R781 (Settings > Sounds & notifications): reminders' chime off shows
    // the banner silently; an alarm rings through mute unless that is off
    // too; the page's volume and mute are asked of the image as the title
    // bar's sheet asks them, and every copy of the settings says the level.
    use rp_app::system::{Change, Sounds};
    use rp_pim::date::{self, Date};
    use rp_pim::store::{Kind, tag};
    let day = date::days_from(Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    let at = |h: u8, m: u8| Time {
        hour: h,
        minute: m,
        weekday: 0,
        day: 1,
        month: 1,
    };
    let put = |s: &mut Shell, ring: u8| {
        let start = (date::start_of(day) + 15 * 60).to_le_bytes();
        s.pim()
            .unwrap()
            .put(
                Kind::Appointment,
                None,
                &[
                    (tag::TITLE, b"Dentist"),
                    (tag::START, &start),
                    (tag::REMIND, &10u32.to_le_bytes()),
                    (tag::RING, &[ring]),
                    (tag::TONE, &[1]),
                ],
            )
            .unwrap()
    };
    // a reminder, its chime off: the banner, no sound
    let mut s = organiser_at(14, 49);
    s.change_system(Change::Sounds(Sounds {
        reminders: false,
        ..Sounds::DEFAULT
    }));
    put(&mut s, 0);
    s.tick(1_000);
    s.set_time(at(14, 50));
    assert!(s.reminder_shown());
    assert!(s.take_chime().is_none(), "silent, the banner alone");
    // an alarm rings anyway, through mute too
    let mut s = organiser_at(14, 49);
    s.change_system(Change::Sounds(Sounds {
        reminders: false,
        ..Sounds::DEFAULT
    }));
    s.change_system(Change::Mute(true));
    assert_eq!(s.take_volume(), Some(crate::volume::VolAct::Level(0)));
    assert!(s.system().muted);
    put(&mut s, 1);
    s.tick(1_000);
    s.set_time(at(14, 50));
    assert!(s.take_chime().is_some(), "the alarm rings while muted");
    // the OS's own sounds (R860): never while muted, nor switched off
    assert!(!s.may_sound_itself(), "muted");
    s.change_system(Change::Mute(false));
    assert!(s.may_sound_itself());
    s.change_system(Change::Sounds(Sounds {
        start_stop: false,
        ..Sounds::DEFAULT
    }));
    assert!(!s.may_sound_itself(), "switched off");
    // unless the page says it follows mute
    let mut s = organiser_at(14, 49);
    s.change_system(Change::Sounds(Sounds {
        alarms_through_mute: false,
        ..Sounds::DEFAULT
    }));
    s.change_system(Change::Mute(true));
    put(&mut s, 1);
    s.tick(1_000);
    s.set_time(at(14, 50));
    assert!(s.reminder_shown());
    assert!(s.take_chime().is_none(), "muted, the alarm quiet as asked");
    // the volume asked as the bar's slider asks it, unmuting
    s.change_system(Change::Volume(70));
    assert_eq!(s.take_volume(), Some(crate::volume::VolAct::Level(70)));
    assert!(!s.system().muted);
    assert_eq!(s.system().volume, 70);
    // a level the image reports reaches the settings' copy
    s.set_volume_state(40, false, false);
    assert_eq!(s.system().volume, 40);
    // and the sheet's SETTINGS opens Settings on this page
    s.use_programs(true);
    assert_eq!(
        s.open_place(rp_app::system::Place::Sounds),
        Action::OpenProgram(5)
    );
    assert_eq!(s.take_intent(), rp_app::INTENT_SOUNDS);
}

/// R783 (Settings > Brightness & power): the clock face's times are the
/// ones set, on battery and on the dock; Never keeps the screen lit; the
/// open program's copy of the settings says the charge.
#[test]
fn standby_waits_the_time_brightness_and_power_sets() {
    use rp_app::system::{Change, Power};
    let mut s = shell(false);
    drawn(&mut s);
    s.set_battery(Battery {
        mv: 3_800,
        docked: false,
        level: 64,
    });
    assert_eq!(s.system().charge, Some((64, false)));
    // 30 seconds on battery
    s.change_system(Change::Power(Power {
        battery: 0,
        docked: 1,
    }));
    s.input(Input::Key(Key::Down));
    let t0 = s.now;
    s.tick(t0 + 29_000);
    assert!(!s.on_standby());
    s.tick(t0 + 30_010);
    assert!(s.on_standby(), "after the 30 seconds set");
    // Never on battery: lit as long as it is left
    s.input(Input::Key(Key::Down));
    s.change_system(Change::Power(Power {
        battery: 4,
        docked: 1,
    }));
    s.input(Input::Key(Key::Down));
    let t1 = s.now;
    s.tick(t1 + 3_600_000);
    assert!(!s.on_standby(), "Never: no clock face");
    // on the dock its own time (10 minutes)
    s.change_system(Change::Power(Power {
        battery: 4,
        docked: 2,
    }));
    s.set_battery(Battery {
        mv: 4_100,
        docked: true,
        level: 65,
    });
    assert_eq!(s.system().charge, Some((65, true)));
    s.input(Input::Key(Key::Down));
    let t2 = s.now;
    s.tick(t2 + 9 * 60_000);
    assert!(!s.on_standby());
    s.tick(t2 + 10 * 60_000 + 10);
    assert!(s.on_standby());
}

/// R783 (Settings > Buttons & input): each program button opens the
/// program set for it; its own program open, the press is the app's.
#[test]
fn a_program_button_opens_the_program_set_for_it() {
    use rp_app::system::{Buttons, Change, MUSIC};
    let mut s = shell(true);
    s.use_programs(true);
    assert_eq!(s.input(Input::Key(Key::Calendar)), Action::OpenProgram(0));
    assert_eq!(s.input(Input::Key(Key::Record)), Action::OpenProgram(3));
    assert_eq!(s.take_intent(), rp_app::INTENT_NEW, "Record: a new note");
    s.change_system(Change::Buttons(Buttons {
        apps: [MUSIC, 2, 4],
    }));
    assert_eq!(
        s.input(Input::Key(Key::Calendar)),
        Action::OpenProgram(MUSIC)
    );
    assert_eq!(s.input(Input::Key(Key::Contacts)), Action::OpenProgram(2));
    assert_eq!(s.input(Input::Key(Key::Record)), Action::OpenProgram(4));
    assert_ne!(
        s.take_intent(),
        rp_app::INTENT_NEW,
        "Calculator: just opened"
    );
}

#[test]
fn a_drag_names_no_backdrop_ahead() {
    // R777: a press may open a window (its backdrop painted ahead); once
    // the stroke moves past the slop it is a drag, and nothing is painted
    // under it; lifted, the idle guess (Weather's) is back.
    use rp_app::kit::tint;
    let mut s = shell(true);
    s.use_programs(true);
    s.use_backdrops(true);
    drawn(&mut s);
    s.input(Input::PenDown { x: 240, y: 300 });
    s.input(Input::PenMove { x: 243, y: 302 });
    assert!(!s.stroke_moved(), "inside the slop: still a press");
    s.input(Input::PenMove { x: 240, y: 360 });
    assert!(s.stroke_moved());
    assert_eq!(s.backdrop_ahead(), None, "a drag");
    s.input(Input::PenUp { x: 240, y: 360 });
    assert!(!s.stroke_moved());
    assert_eq!(s.backdrop_ahead().map(|b| b.tint), Some(tint::WEATHER));
}

/// R823: an app pressed in the Start menu names its window's backdrop, over
/// Today and over another app, with nothing left to draw or move under the
/// press (so the host can paint it before the stylus lifts); let go, the app
/// under the menu wants its own.
#[test]
fn a_press_in_the_start_menu_names_its_backdrop() {
    let fresh = |over: bool| {
        let mut s = shell(true);
        s.use_programs(true);
        s.use_backdrops(true);
        if over {
            s.open_program(Box::leak(Box::new(Plain)));
            s.settle();
        }
        drawn(&mut s);
        s.set_menu(true);
        drawn(&mut s);
        s
    };
    for over in [false, true] {
        let rows: std::vec::Vec<Target> = fresh(over).targets().collect();
        let mut named = 0;
        for t in rows {
            let mut s = fresh(over);
            let Target::Menu(i) = t else { continue };
            let r = s.rect_of(t);
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            s.input(Input::PenDown { x, y });
            let label = s.menu_label(i);
            let app = s.press_opens().is_some_and(|n| n != rp_app::system::PAGES);
            drawn(&mut s);
            assert_eq!(s.backdrop_ahead().is_some(), app, "{label}, {over}");
            if app {
                assert!(!s.needs_frame() && !s.animating(), "{label}");
                named += 1;
            }
            s.input(Input::PenMove { x, y: y + 60 });
            assert_eq!(s.backdrop_ahead(), None, "{label}: a drag");
        }
        assert!(named >= 6, "{named}");
    }
}

/// R779 M3b: for every target on Today and in the Start menu, what the
/// press predicts is exactly what its release opens (a wrong guess only
/// wastes a read, but a missed one loses the read-ahead, and the two lists
/// must never drift).
#[test]
fn a_press_predicts_exactly_the_program_its_release_opens() {
    let fresh = |menu: bool| {
        let mut s = shell(true);
        s.use_programs(true);
        drawn(&mut s);
        if menu {
            s.set_menu(true);
            drawn(&mut s);
        }
        s
    };
    let mut opened = 0;
    for menu in [false, true] {
        let all: std::vec::Vec<Target> = fresh(menu).targets().collect();
        assert!(!all.is_empty());
        for t in all {
            let mut s = fresh(menu);
            let r = s.rect_of(t);
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            s.input(Input::PenDown { x, y });
            if s.pressed != Some(t) {
                // another target lies over its middle (it's that one's test)
                continue;
            }
            let guess = s.press_opens();
            let a = s.input(Input::PenUp { x, y });
            match a {
                Action::OpenProgram(n) => {
                    opened += 1;
                    assert_eq!(guess, Some(n), "{t:?} opens program {n}");
                }
                _ => assert_eq!(guess, None, "{t:?} opens no program ({a:?})"),
            }
        }
    }
    assert!(opened >= 6, "only {opened} targets opened programs");
}

#[test]
fn the_living_sky_holds_still_under_the_carousel() {
    // K9 (os-0033 on the X51v): the sky stepped under the ring, hidden,
    // its 2D work beside the ring's 3D render on the same local memory.
    let mut s = shell(true);
    s.use_programs(true);
    s.preview_sky(true);
    let mut t = 10_000;
    s.tick(t);
    assert!(s.sky_live(), "the sky moves on Today");
    s.input(Input::PenDown { x: 400, y: 300 });
    for k in 1..=20u16 {
        t += 10;
        s.tick(t);
        s.input(Input::PenMove {
            x: 400 - 10 * k,
            y: 302,
        });
    }
    s.input(Input::PenUp { x: 200, y: 302 });
    assert!(s.carousel_view().is_some(), "the ring is up");
    assert!(!s.sky_live(), "nothing to move under the ring");
    assert_eq!(s.sky_due_in(t), None, "no wake for it either");
}

/// K9 (2026-12-15, os-0035 on the X51v: the Reveal at 20 fps, each frame
/// 283,000 pixels converted): with the engine busy, three refreshes' steps
/// pile into one frame; the shell's list, once full, put everything in one
/// rectangle, the whole window. Its edges and band stay what's drawn.
#[test]
fn a_reveal_with_steps_piled_up_draws_its_edges_not_its_window() {
    let mut s = shell(true);
    s.use_planes(true);
    drawn(&mut s);
    tap(&mut s, HERO);
    drawn(&mut s);
    let mut t = 0u32;
    let mut frames = 0;
    while s.reveal_window().is_some() {
        for _ in 0..3 {
            t += 17;
            s.tick(t);
        }
        let win = s.reveal_window();
        let f = drawn(&mut s);
        let px: u32 = f
            .dirty()
            .iter()
            .map(|d| u32::from(d.w) * u32::from(d.h))
            .sum();
        assert!(
            px <= 64_000,
            "t={t}: {px} px for its edges, {:?} in {win:?}",
            f.dirty()
        );
        frames += 1;
    }
    assert!(frames > 5, "the Reveal ran {frames} frames");
}

#[test]
fn reveal_restarted_at_its_first_frame_glides_from_the_card() {
    // K9 (os-0037-paging-9 on the X51v): a first frame that took 512 ms
    // (the app's backdrop and page made in it) left the Reveal 2 commits,
    // its time all spent. Started again where that frame was drawn, it
    // glides from the card as if the frame had been instant.
    let mut s = shell(false);
    s.use_planes(true);
    s.tick(1000);
    drawn(&mut s);
    tap(&mut s, HERO);
    s.tick(1000);
    drawn(&mut s);
    s.restart_entrance(1512);
    s.tick(1529);
    let r = s.reveal_window().expect("still revealing");
    assert!(r.y + r.h <= HERO.y + HERO.h + 8, "from the card: {r:?}");
    let mut steps = 0;
    for k in 1..60u32 {
        s.tick(1529 + k * 17);
        if s.reveal_window().is_none() {
            break;
        }
        steps += 1;
    }
    assert!(steps > 20, "a whole glide after the restart: {steps}");
    assert_eq!(s.reveal_window(), None);
}

/// LegacySync's address is asked for once each time the dock's PC is
/// there, kept where Music keeps it, and nothing but an address is (R826).
#[test]
fn the_dock_is_asked_for_legacysync_s_address_once_a_docking() {
    const LINK: &[u8] = b"http://pc:8443/link?k=00112233445566778899aabbccddeeff";
    let mut s = shell(true);
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.pim().expect("lent").load_start(None);
    let kept = |s: &mut Shell| {
        let mut b = [0u8; 200];
        rp_app::menu::load_from(s.pim().unwrap(), b"Music link", &mut b).then(|| b.to_vec())
    };
    let docked = |s: &mut Shell, body: &[u8]| {
        let mut n = 0;
        for _ in 0..4 {
            s.net_link(true);
            while let Some(q) = s.next_ask() {
                let hub = q.ask == Ask::Hub;
                assert!(!hub || q.line() == b"RPNET HUB \n");
                n += u32::from(hub);
                s.net_answer(hub, if hub { body } else { b"" });
            }
        }
        s.net_link(false);
        n
    };
    for bad in [&b"ftp://x/link"[..], b"http://pc /link", b"", &[b'h'; 300]] {
        assert_eq!(docked(&mut s, bad), 1);
        assert_eq!(kept(&mut s), None, "{bad:?}");
    }
    assert_eq!(docked(&mut s, LINK), 1);
    assert!(kept(&mut s).unwrap().starts_with(LINK));
    // the same again writes nothing
    let was = s.pim().unwrap().changes();
    assert_eq!(docked(&mut s, LINK), 1);
    assert_eq!(s.pim().unwrap().changes(), was);
}

/// R1053 (today-0265: `RPNET HUB` asked 1,705 times in the 16 s before the
/// organizer was read): nothing asked while the answer has nowhere to be
/// kept, then once.
#[test]
fn legacysync_s_address_waits_for_the_organizer_and_is_asked_once() {
    const LINK: &[u8] = b"http://pc:8443/link?k=00112233445566778899aabbccddeeff";
    let mut s = shell(true);
    let passes = |s: &mut Shell| {
        let mut n = 0;
        for _ in 0..200 {
            s.net_link(true);
            if let Some(q) = s.next_ask() {
                let hub = q.ask == Ask::Hub;
                n += u32::from(hub);
                s.net_answer(hub, if hub { LINK } else { b"" });
            }
        }
        n
    };
    assert_eq!(passes(&mut s), 0, "no organizer lent");
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    assert_eq!(passes(&mut s), 0, "lent, not read yet");
    s.pim().expect("lent").load_start(None);
    assert_eq!(passes(&mut s), 1, "read: once");
    let mut b = [0u8; 200];
    assert!(rp_app::menu::load_from(
        s.pim().unwrap(),
        b"Music link",
        &mut b
    ));
    assert!(b.starts_with(LINK));
}

/// Windows Mobile's BTTray, ours in the title bar: Bluetooth's rune shows
/// only while it is on (dim with nothing connected; in full ink with a dot
/// at each side with a device), a change redraws the bar's status, and
/// the status at its widest (docked, a device connected, 12:59 PM) still
/// leaves every title its room, inside the box the clock's redraw covers.
#[test]
fn the_title_bar_shows_bluetooth_on_and_still_fits_every_title() {
    use rp_app::radio::{BtNow, Now, WifiNow};
    let mut s = shell(true);
    s.set_time(Time {
        hour: 12,
        minute: 59,
        weekday: 1,
        day: 13,
        month: 10,
    });
    s.dock = true;
    s.screen = Screen::WeatherSettings;
    drawn(&mut s);
    let off = s.status_left.get();
    let mut dev = [0u8; 32];
    dev[..3].copy_from_slice(b"A50");
    let on = |bt| Now {
        wifi: WifiNow::Off,
        bt,
    };
    assert!(s.set_radios(on(BtNow::On)), "the rune owes a frame");
    let f = drawn(&mut s);
    assert!(
        f.dirty()
            .iter()
            .any(|d| d.intersect(&TITLE_CLOCK) == TITLE_CLOCK),
        "the bar's status redrawn"
    );
    assert!(s.status_left.get() < off, "the rune takes its room");
    let has = |f: &Frame, m: u8| {
        f.cmds()
            .any(|k| matches!(*k, Cmd::Text { text, .. } if f.text_of(text) == [m]))
    };
    assert!(has(&f, marks::RUNE) && !has(&f, marks::RUNE_LINKED));
    assert!(s.set_radios(on(BtNow::Connected { name: dev, len: 3 })));
    let f = drawn(&mut s);
    assert!(has(&f, marks::RUNE_LINKED), "a device: a dot at each side");
    let left = s.status_left.get();
    assert!(left >= TITLE_CLOCK.x, "inside the clock's redraw: {left}");
    let ui = s.fonts.ui;
    let titles = MENU.iter().chain(&[
        "Weather settings",
        "About Weather",
        "Weather alert",
        "Weather from",
        "Your station",
        "Station key",
        "Add a place",
        "Wireless",
    ]);
    // each title whole, or cut with "..." in the room the status leaves
    // (the minimize and X beside a device's status leave less, R865):
    // never under the icons
    let x = START_BOX.x + START_BOX.w + 16;
    for t in titles {
        let mut f = Frame::new();
        super::title_fitted(&mut f, x, ui, t.as_bytes(), left.saturating_sub(x + 8));
        let said = texts(&f).concat();
        let end = x + ui.width(&said);
        assert!(
            end + 8 <= left,
            "{t} ends at {end}, the status starts at {left}"
        );
        assert!(said == t.as_bytes() || said.ends_with(b"..."), "{t}");
    }
    // off: gone, its room given back
    assert!(s.set_radios(on(BtNow::Off)));
    drawn(&mut s);
    assert_eq!(s.status_left.get(), off);
}

/// Windows Mobile's "new network detected", ours: while Wi-Fi isn't
/// joined, a scan that heard joinable networks this power-on hasn't told
/// of says so at its end (by name when one, a count when more), each
/// network only once; a saved one, a hidden one or one 802.11b can't join
/// says nothing, and nothing is said while joined.
#[test]
fn new_networks_nearby_are_told_once_and_only_while_not_joined() {
    use rp_app::radio::{Lock, Note};
    let mut s = shell(true);
    let net = |n: &[u8], saved: bool, b_joins: bool| {
        let mut name = [0u8; 32];
        name[..n.len()].copy_from_slice(n);
        Note::Net {
            name,
            len: n.len() as u8,
            dbm: -60,
            lock: Lock::Wpa2,
            b_joins,
            saved,
        }
    };
    s.radio_note(net(b"Cafe", false, true));
    s.radio_note(net(b"Home", true, true));
    s.radio_note(net(b"", false, true));
    s.radio_note(net(b"Fast-5G", false, false));
    s.radio_note(Note::ScanDone);
    assert_eq!(s.radio_words(), Some(&b"Wi-Fi: Cafe is nearby"[..]));
    s.notice = None;
    // heard again: nothing new
    s.radio_note(net(b"Cafe", false, true));
    s.radio_note(Note::ScanDone);
    assert_eq!(s.radio_words(), None);
    // two new: a count
    s.radio_note(net(b"Library", false, true));
    s.radio_note(net(b"Office", false, true));
    s.radio_note(Note::ScanDone);
    assert_eq!(s.radio_words(), Some(&b"Wi-Fi: 2 new networks nearby"[..]));
    s.notice = None;
    // joined: quiet
    let mut name = [0u8; 32];
    name[..4].copy_from_slice(b"Home");
    s.radio_note(Note::WifiJoined {
        name,
        len: 4,
        addr: [10, 0, 0, 2],
    });
    s.notice = None;
    s.radio_note(net(b"Airport", false, true));
    s.radio_note(Note::ScanDone);
    assert_eq!(s.radio_words(), None);
}

/// Settings > Menus' choice: Start skips the entries left out (the rows
/// below move up, a row's label and target the entry shown), never
/// Settings; nothing left out by default.
#[test]
fn start_skips_the_entries_left_out() {
    let mut s = shell(false);
    tap(&mut s, START);
    assert_eq!(s.menu_len() as usize, MENU.len());
    s.system.start_hidden = (1 << 1) | (1 << 3); // Calendar, Tasks
    assert_eq!(s.menu_len() as usize, MENU.len() - 2);
    let rows: std::vec::Vec<_> = (0..s.menu_len()).map(|i| s.menu_label(i)).collect();
    assert_eq!(&rows[..4], ["Today", "Contacts", "Notes", "Music"]);
    assert_eq!(*rows.last().unwrap(), "Settings");
    // A test image's Back to loader stays its last.
    let mut t = shell(true);
    t.system.start_hidden = 1;
    let last = t.menu_len() - 1;
    assert_eq!(t.menu_label(last), BACK_TO_LOADER);
}

/// R868 (the user, over and over does nothing): Music's search
/// through the shell as on the X51v, the bar's keyboard button
/// tapped, frames and ticks after it: the keys stay away until it is
/// tapped again.
#[test]
fn the_keyboard_button_puts_musics_search_keys_away_and_they_stay_away() {
    let mut s = shell(true);
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    s.use_programs(true);
    let m = Box::leak(Box::new(rp_app_music::MusicApp::new(
        rp_app::system::System::DEFAULT,
    )));
    m.view().app_tab(rp_app_music::Tab::Songs);
    let n = rp_app::system::app(b"Music").expect("Music's number");
    s.open_program_n(n, m);
    drawn(&mut s);
    let f = rp_app_music::library::FIND;
    tap(
        &mut s,
        Rect::new(f.x + f.w / 2 - 1, f.y + f.h / 2 - 1, 2, 2),
    );
    drawn(&mut s);
    assert_eq!(
        s.prog_field,
        Some(rp_app::Field::Line),
        "the search's keys up"
    );
    assert!(s.targets().any(|t| t == Target::Keys));
    tap_t(&mut s, Target::Keys);
    // the panel's place redrawn in the frame after: drawn over by nothing,
    // the keys would stay on the X51v's screen though put away
    let f = drawn(&mut s);
    assert!(
        f.dirty()
            .iter()
            .any(|d| d.intersect(&keyboard::PANEL) == keyboard::PANEL),
        "the keyboard's place redrawn: {:?}",
        f.dirty()
    );
    assert!(
        !f.cmds()
            .any(|c| matches!(c, Cmd::Text { text, .. } if f.text_of(*text) == b"DONE")),
        "no DONE drawn once away"
    );
    for i in 0..30u32 {
        drawn(&mut s);
        let _ = s.tick(1000 + i * 16);
    }
    assert_eq!(s.prog_field, None, "the keys away, and they stay away");
    tap_t(&mut s, Target::Keys);
    drawn(&mut s);
    assert_eq!(s.prog_field, Some(rp_app::Field::Line), "the keys back");
}

/// 2026-12-18. Weather has both, on every one of its screens: minimize
/// leaves it where it was, opened there again; X closes it, opened fresh at
/// its first view; Back is the left softkey (R867). R860; and the way out
/// begins from Today, whatever is open.
#[test]
fn start_has_no_globe_until_it_lands_and_the_way_out_begins_from_today() {
    let mark = |f: &Frame| {
        f.cmds()
            .filter(
                |c| matches!(c, Cmd::Image { img, .. } if core::ptr::eq(*img, &start_art::MARK)),
            )
            .count()
    };
    let mut s = shell(false);
    s.start_bare(true);
    let f = drawn(&mut s);
    assert_eq!(mark(&f), 0, "empty until it lands");
    assert!(texts(&f).contains(&b"Start".to_vec()), "the button stays");
    s.start_bare(false);
    assert!(s.needs_frame());
    assert_eq!(mark(&drawn(&mut s)), 1);
    s.start_bare(false);
    assert!(!s.needs_frame(), "nothing new to draw");

    let mut s = weather(0);
    tap(&mut s, START);
    assert!(s.menu_open);
    s.leaving();
    assert!(!s.menu_open);
    assert_eq!(s.screen(), Screen::Today);
}

#[test]
fn weather_has_the_minimize_and_x_every_full_screen_app_has() {
    let mut s = weather(0);
    assert!(s.targets().any(|t| t == Target::Minimize));
    assert!(s.targets().any(|t| t == Target::CloseApp));
    assert_eq!(s.softkeys(), ("Back", "Refresh"));
    soft_right(&mut s);
    assert_eq!(s.screen(), Screen::WeatherSettings);
    assert!(
        s.targets().any(|t| t == Target::CloseApp),
        "on its settings too"
    );
    assert_eq!(s.softkeys().0, "Back");
    tap_t(&mut s, Target::Minimize);
    assert_eq!(s.screen(), Screen::Today);
    tap_t(&mut s, Target::Hero);
    assert_eq!(s.screen(), Screen::WeatherSettings, "back where it was");
    tap_t(&mut s, Target::CloseApp);
    assert_eq!(s.screen(), Screen::Today);
    tap_t(&mut s, Target::Hero);
    assert_eq!(s.screen(), Screen::Weather, "opened fresh");
    assert!(!s.targets().any(|t| t == Target::Minimize) || s.screen() != Screen::Today);
}

/// R1011 (os-slim kit, photo: Calendar's Agenda showed Today and Agenda
/// along its foot, Day, Week and Month gone; the run's log): the real
/// Calendar on a busy Agenda, hosted by the shell in both looks, fits
/// the shell's frame and keeps every foot tab's word.
#[test]
fn calendar_agenda_keeps_its_foot_tabs_in_both_looks() {
    use rp_weather::settings::Appearance;
    let (mut s, day) = reminders_shell();
    // (R1011, run today-0240: the weekly stand-ups, each with its alert
    // and its repeat marks, filled 187 of the program's commands)
    let weekly = |d: i32| {
        rp_pim::repeat::Rule {
            every: rp_pim::repeat::Every::Week,
            n: 1,
            days: 0,
            until: None,
            after: false,
        }
        .pack(d)
    };
    for d in 0..14 {
        for (h, m) in [(8, 0), (9, 30), (12, 0), (15, 0)] {
            appointment(&mut s, day + d, h, m, &[15], Some(weekly(day + d)));
        }
    }
    // (the apps' picture store, as the X51v gives it: the marks are
    // pictures there)
    let words = rp_draw::pics::Pics::words(&rp_app::kit::PIC_CLASSES);
    let block: &'static mut [u32] = Box::leak(std::vec![0; words].into_boxed_slice());
    s.give_pics(Box::leak(Box::new(rp_draw::pics::Pics::new(
        block,
        &rp_app::kit::PIC_CLASSES,
    ))));
    s.use_programs(true);
    let mut c = Box::new(rp_app_calendar::opened(day));
    c.show(rp_app_calendar::View::Agenda);
    s.open_program(Box::leak(c));
    for look in [Appearance::Dark, Appearance::Light] {
        s.wset.appearance = look;
        s.dirty(Rect::new(0, 0, W, H));
        let f = drawn(&mut s);
        std::eprintln!(
            "{look:?} at rest: {} commands, {:?}",
            f.cmds().count(),
            s.screen()
        );
        s.input(Input::PenDown { x: 240, y: 450 });
        s.input(Input::PenMove { x: 240, y: 380 });
        let g = drawn(&mut s);
        std::eprintln!(
            "{look:?} dragging: {} commands, overflowed {}",
            g.cmds().count(),
            g.overflowed()
        );
        s.input(Input::PenMove { x: 240, y: 300 });
        let g = drawn(&mut s);
        std::eprintln!(
            "{look:?} dragging more: {} commands, overflowed {}",
            g.cmds().count(),
            g.overflowed()
        );
        s.input(Input::PenUp { x: 240, y: 300 });
        for _ in 0..40 {
            s.tick(s.now + 16);
        }
        let g = drawn(&mut s);
        std::eprintln!(
            "{look:?} after: {} commands, overflowed {}",
            g.cmds().count(),
            g.overflowed()
        );
        // a quarter of the frame spare, as the shell keeps its own
        assert!(
            f.cmds().count() * 4 <= MAX_CMDS * 3,
            "{look:?}: {} commands",
            f.cmds().count()
        );
        let words: std::vec::Vec<&[u8]> = f
            .cmds()
            .filter_map(|c| match *c {
                Cmd::Text { text, .. } => Some(f.text_of(text)),
                _ => None,
            })
            .collect();
        for tab in [&b"Today"[..], b"Agenda", b"Day", b"Week", b"Month"] {
            assert!(
                words.contains(&tab),
                "{look:?}: the foot tab {:?} dropped ({} commands)",
                core::str::from_utf8(tab),
                f.cmds().count()
            );
        }
        assert!(!f.overflowed(), "{look:?}: {} commands", f.cmds().count());
    }
}

/// How many cards [`Crowd`] draws.
static CROWD: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// A program that draws [`CROWD`] cards, then its foot last (as every
/// app's tabs): more than a frame holds while the count is big (R1011).
struct Crowd;

impl rp_app::Program for Crowd {
    fn title(&self) -> &'static str {
        "Crowd"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, f: &mut Frame, _cx: &rp_app::Ctx) {
        for k in 0..CROWD.load(core::sync::atomic::Ordering::Relaxed) {
            f.push(Cmd::Fill {
                r: Rect::new((k % 40) as u16 * 12, 120 + (k / 40) as u16 * 4, 10, 3),
                color: 0xFF40_4040,
            });
        }
        f.push(Cmd::Fill {
            r: Rect::new(0, 560, W, 30),
            color: 0xFF20_6080,
        });
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// R1011 (os-slim kit: Calendar's Day, Week and Month tabs gone; its
/// log): a full frame dropped the app's last commands, its foot, and the
/// frames after it redrew only what changed, so the foot stayed missing.
/// The frame after a full one is drawn whole.
#[test]
fn after_a_full_frame_the_next_is_drawn_whole() {
    use core::sync::atomic::Ordering::Relaxed;
    let mut s = shell(true);
    s.use_programs(true);
    CROWD.store(MAX_CMDS, Relaxed);
    s.open_program(Box::leak(Box::new(Crowd)));
    for _ in 0..40 {
        drawn(&mut s);
        s.tick(s.now + 16);
    }
    s.dirty(Rect::new(0, 0, W, H));
    assert!(drawn(&mut s).overflowed(), "the crowd fills the frame");
    // It fits again; only a corner changes.
    CROWD.store(8, Relaxed);
    s.dirty(Rect::new(10, 130, 20, 20));
    let next = drawn(&mut s);
    assert!(!next.overflowed());
    assert_eq!(
        next.dirty(),
        &[Rect::new(0, 0, W, H)],
        "drawn whole after a full frame"
    );
    // A frame that fitted asks nothing more of the next.
    s.dirty(Rect::new(10, 130, 20, 20));
    assert_ne!(drawn(&mut s).dirty(), &[Rect::new(0, 0, W, H)]);
}

/// R1009 (os-slim kit: Seattle's radar didn't animate; run today-0239:
/// every frame rain in all 11 bands, 143 band slots wanted of the 36 the
/// device has, and the loop waited for every frame composed): with the
/// device full, the loop plays once every frame is in, each composed as
/// the loop comes to it, and the timeline counts every frame in.
#[test]
fn heavy_rain_plays_once_every_frame_is_in_though_not_all_fit() {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.wset.places[0].lat = 47_606;
    s.wset.places[0].lon = -122_332;
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    assert_eq!(s.next_ask().map(|q| q.ask), Some(Ask::Frames));
    let list: Vec<u8> = (0..13u32)
        .map(|k| (1_793_450_000 + 600 * k).to_string())
        .collect::<Vec<_>>()
        .join(" ")
        .into_bytes();
    s.net_answer(true, &list);
    let layers = s.next_ask().expect("the map");
    assert!(layers.line().starts_with(b"RPNET LAYERS "));
    s.net_answer(true, b"");
    while let Some(_q) = s.next_ask() {
        s.net_answer(true, b"");
    }
    assert!(s.radar_complete());
    // The device composed the three newest, then ran out of room.
    s.set_radar_ready(0b1_1100_0000_0000);
    let t = s.now;
    assert!(!s.radar_step(t + 5_000), "not full: it waits for room");
    s.set_radar_full(true);
    let f = drawn(&mut s);
    assert!(
        texts(&f).contains(&b"past 2 hours".to_vec()),
        "every frame in counts: {:?}",
        texts(&f)
    );
    let mut shown = std::collections::BTreeSet::new();
    let mut at = t + 6_000;
    for _ in 0..40 {
        at += 1_300;
        if s.radar_step(at) {
            shown.insert(s.radar_frame);
        }
    }
    assert_eq!(shown.len(), 13, "the loop comes to every frame: {shown:?}");
    // Room again (a lighter refresh): back to waiting for every frame.
    s.set_radar_full(false);
    assert!(!s.radar_step(at + 5_000));
}

/// A radar open on Seattle with its 13 frames in and `full` told.
fn radar_in(full: bool) -> Shell {
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    let list: Vec<u8> = (0..13u32)
        .map(|k| (1_793_450_000 + 600 * k).to_string())
        .collect::<Vec<_>>()
        .join(" ")
        .into_bytes();
    s.next_ask().expect("the frames");
    s.net_answer(true, &list);
    while s.next_ask().is_some() {
        s.net_answer(true, b"");
    }
    assert!(s.radar_complete());
    s.set_radar_ready(if full {
        0b1_1110_0000_0000
    } else {
        0b1_1111_1111_1111
    });
    s.set_radar_full(full);
    s
}

/// R1180, the touches on kit 20 (2026-12-25, 48 of 143 band slots).
/// Every frame was in at 8,885.0 s and the loop playing; its key showed
/// a play triangle, the user pressed it at (47, 509), and that paused
/// it; the next press landed at (58, 502) and lifted at (55, 473), a
/// pixel above the key, and did nothing; every later visit was still
/// paused.
#[test]
fn the_radar_plays_through_the_owners_touches_on_kit_20() {
    let shows_play = |s: &mut Shell| {
        texts(&drawn(s))
            .iter()
            .any(|t| t[..] == [crate::marks::PLAY])
    };
    for full in [true, false] {
        let mut s = radar_in(full);
        // Every frame in: the first step comes at once, not a hold later.
        let (t, newest) = (s.now, s.radar_frame);
        assert_eq!(newest, 12);
        s.tick(t + 1);
        assert_eq!(s.radar_frame, 0, "it plays the moment it can");
        assert!(!shows_play(&mut s), "playing, the key offers pause");
        // His first press pauses, and the key then offers play.
        s.input(Input::PenDown { x: 47, y: 509 });
        s.input(Input::PenUp { x: 53, y: 513 });
        assert!(!s.radar_play);
        assert!(shows_play(&mut s), "paused, the key offers play");
        s.tick(t + 9_000);
        assert_eq!(s.radar_frame, 0, "paused: it stays");
        // His second, lifted a pixel above the key, plays, at once.
        s.input(Input::PenDown { x: 58, y: 502 });
        s.input(Input::PenMove { x: 57, y: 488 });
        s.input(Input::PenMove { x: 55, y: 473 });
        s.input(Input::PenUp { x: 55, y: 473 });
        assert!(s.radar_play, "a press that wandered is a press");
        s.tick(t + 9_001);
        assert_eq!(s.radar_frame, 1, "no wait after the key");
        // Paused and left, it plays when opened again.
        tap_t(&mut s, Target::Play);
        assert!(!s.radar_play);
        s.set_tab(2);
        s.tick(t + 10_000);
        s.set_tab(weather_app::RADAR);
        s.tick(t + 11_000);
        assert!(s.radar_play, "a pause lasts while the page is up");
    }
}

/// A stroke past the slop still slides off its key.
#[test]
fn a_press_dragged_away_is_no_press() {
    let mut s = radar_in(false);
    s.input(Input::PenDown { x: 48, y: 500 });
    s.input(Input::PenMove { x: 48, y: 440 });
    s.input(Input::PenUp { x: 48, y: 440 });
    assert!(s.radar_play);
    // Lifted far off with no move reported between: no press either.
    s.input(Input::PenDown { x: 48, y: 500 });
    s.input(Input::PenUp { x: 48, y: 440 });
    assert!(s.radar_play);
}

/// A program whose words come by the clock (Music's lyrics): a line of its
/// own each second, its ticks answered `Wait` (nothing to draw).
struct Sung;

impl rp_app::Program for Sung {
    fn title(&self) -> &'static str {
        "Sung"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, f: &mut Frame, cx: &rp_app::Ctx) {
        f.push(Cmd::Fill {
            r: Rect::new(20, 300, 40 + (cx.ms / 1000 % 8) as u16 * 40, 8),
            color: 0xFF40_4040,
        });
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Wait
    }
}

/// R1094 (2026-12-24): a frame made for something else (the clock's
/// minute) draws the program's list again too; what changed in it since is
/// marked with it, never kept as shown while the screen has the old line.
#[test]
fn a_frame_for_the_clock_marks_what_the_program_changed() {
    let mut s = shell(true);
    s.use_programs(true);
    s.keep_lists(std::vec![0; SHOWN_WORDS].leak());
    s.open_program(Box::leak(Box::new(Sung)));
    let mut f = Frame::new();
    for _ in 0..80 {
        s.frame(&mut f);
        s.tick(s.now + 16);
    }
    s.settle();
    s.frame(&mut f);
    // the line changes; only the title bar's clock is marked
    s.now += 1_000;
    s.dirty(Rect::new(400, 4, 60, 20));
    s.frame(&mut f);
    let line = Rect::new(60, 300, 1, 1);
    let all = f.dirty().iter().any(|d| !d.intersect(&line).is_empty())
        || f.dirty().iter().any(|d| d.y <= 300 && d.bottom() >= 308);
    assert!(all, "the new line never drawn: {:?}", f.dirty());
    // nothing changed: the clock's place alone
    s.dirty(Rect::new(400, 4, 60, 20));
    s.frame(&mut f);
    assert_eq!(f.dirty(), [Rect::new(400, 4, 60, 20)]);
}

/// Tiles [`Tiler`] has still to make.
static TILES_LEFT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// A program that, told of a settings change, makes its ten tiles one a
/// frame (as Settings' App background), answering `Animate` until done.
struct Tiler;

impl rp_app::Program for Tiler {
    fn title(&self) -> &'static str {
        "Tiler"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, f: &mut Frame, _cx: &rp_app::Ctx) {
        use core::sync::atomic::Ordering::Relaxed;
        let left = TILES_LEFT.load(Relaxed).saturating_sub(1);
        TILES_LEFT.store(left, Relaxed);
        f.push(Cmd::Fill {
            r: Rect::new(20, 100 + u16::from(left) * 10, 40, 8),
            color: 0xFF40_4040,
        });
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        if TILES_LEFT.load(core::sync::atomic::Ordering::Relaxed) > 0 {
            rp_app::Reply::Animate
        } else {
            rp_app::Reply::Nothing
        }
    }
    fn system(&mut self, _s: &rp_app::system::System) -> rp_app::Reply {
        TILES_LEFT.store(10, core::sync::atomic::Ordering::Relaxed);
        rp_app::Reply::Animate
    }
}

/// R1015 (os-slim kit: after a Lightness change only the first App
/// background tile was made again, nine stand-ins left): a program's
/// `Animate` answer to a settings change gets its frames, as an event's
/// does, until it has made all it wanted.
#[test]
fn a_settings_change_that_starts_motion_gets_its_frames() {
    use core::sync::atomic::Ordering::Relaxed;
    let mut s = shell(true);
    s.use_programs(true);
    s.open_program(Box::leak(Box::new(Tiler)));
    for _ in 0..40 {
        drawn(&mut s);
        s.tick(s.now + 16);
    }
    s.change_system(rp_app::system::Change::BackdropLightness(30));
    for _ in 0..40 {
        if s.needs_frame() {
            drawn(&mut s);
        }
        s.tick(s.now + 16);
    }
    assert_eq!(TILES_LEFT.load(Relaxed), 0, "every tile made");
}

std::thread_local! {
    static HELD: core::cell::RefCell<Vec<rp_app::Event>> =
        const { core::cell::RefCell::new(Vec::new()) };
}

/// A program with a field of kind `field`, every event kept (R1026).
struct Holder(rp_app::Field);

impl rp_app::Program for Holder {
    fn title(&self) -> &'static str {
        "Holder"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "Done")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        HELD.with(|s| s.borrow_mut().push(e));
        rp_app::Reply::Redraw
    }
    fn keyboard(&self) -> Option<rp_app::Field> {
        Some(self.0)
    }
}

/// The deletes the program saw since the last call (its ticks aside,
/// nothing else).
fn deletes() -> usize {
    HELD.with(|s| {
        let v = core::mem::take(&mut *s.borrow_mut());
        let v: Vec<_> = v
            .into_iter()
            .filter(|e| *e != rp_app::Event::Tick)
            .collect();
        assert!(v.iter().all(|e| *e == rp_app::Event::Delete), "{v:?}");
        v.len()
    })
}

/// DEL held from `t0` for `ms`, the shell ticked every 10 ms; lifted on it
/// when `lift`.
fn hold_del(s: &mut Shell, t0: u32, ms: u32, lift: bool) {
    let r = cap_rect(s, keyboard::Cap::Delete);
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    s.tick(t0);
    s.input(Input::PenDown { x, y });
    let mut t = t0;
    while t < t0 + ms {
        t += 10;
        s.tick(t);
    }
    if lift {
        s.input(Input::PenUp { x, y });
    }
}

fn holder(field: rp_app::Field) -> Shell {
    let mut s = shell(true);
    s.use_programs(true);
    s.open_program(Box::leak(Box::new(Holder(field))));
    drawn(&mut s);
    HELD.with(|v| v.borrow_mut().clear());
    s
}

#[test]
fn delete_held_repeats_then_clears_a_line_and_a_tap_deletes_one() {
    // a tap: one letter, on the lift
    let mut s = holder(rp_app::Field::Name);
    assert!(s.prog_field.is_some(), "the keys up");
    hold_del(&mut s, 1_000, 100, true);
    assert_eq!(deletes(), 1, "a tap deletes one");
    // held a second: the first after DEL_HOLD_MS, then one each
    // DEL_SLOW_MS; the lift adds none
    hold_del(&mut s, 5_000, 1_000, false);
    let n = deletes();
    let want = 1 + (1_000 - DEL_HOLD_MS) / DEL_SLOW_MS;
    assert!(
        n.abs_diff(want as usize) <= 1,
        "{n} deletes in a second, {want} wanted"
    );
    assert!(s.animating(), "the device keeps ticking while it is held");
    hold_del(&mut s, 6_000, 0, true);
    let _ = deletes();
    // held past DEL_CLEAR_AFTER in a one-line field: the field emptied
    hold_del(&mut s, 10_000, DEL_CLEAR_AFTER + 100, true);
    assert!(deletes() >= usize::from(DEL_CLEAR_MAX), "the line cleared");
    assert!(!s.animating());
    // in sentences: faster, never all at once
    let mut s = holder(rp_app::Field::Sentence);
    hold_del(&mut s, 1_000, 3_000, true);
    let n = deletes();
    assert!(n > 20 && n < 60, "{n}: a fast repeat, not the whole note");
    // slid off DEL: it stops, and the lift elsewhere types nothing more
    let mut s = holder(rp_app::Field::Name);
    hold_del(&mut s, 1_000, 700, false);
    let before = deletes();
    assert!(before >= 2);
    let r = cap_rect(&s, keyboard::Cap::Delete);
    s.input(Input::PenMove {
        x: r.x + r.w / 2,
        y: r.y - 60,
    });
    for t in (1_710..3_000).step_by(10) {
        s.tick(t);
    }
    s.input(Input::PenUp {
        x: r.x + r.w / 2,
        y: r.y - 60,
    });
    let after = HELD.with(|v| core::mem::take(&mut *v.borrow_mut()));
    assert!(
        !after.contains(&rp_app::Event::Delete),
        "no delete after sliding off: {after:?}"
    );
}

/// 2026-12-24: the face's weather has its place's name over the glyph,
/// once a forecast is known.
#[test]
fn the_low_power_face_names_the_weathers_place_over_its_icon() {
    let mut s = shell(false);
    drawn(&mut s);
    let mut fc = rp_weather::sample();
    fc.place = rp_weather::Name::new("Harborview");
    s.set_forecast(fc);
    s.set_battery(Battery {
        mv: 3_800,
        docked: false,
        level: 64,
    });
    s.input(Input::Key(Key::Down));
    let t = s.now;
    s.tick(t + IDLE_BATTERY_MS + 10);
    assert!(s.on_standby());
    let f = drawn(&mut s);
    let place = f.cmds().find_map(|c| match c {
        Cmd::Text { text, baseline, .. } if f.text_of(*text) == b"Harborview" => Some(*baseline),
        _ => None,
    });
    let place_y = place.expect("the place named on the face");
    let icon_y = f
        .cmds()
        .find_map(|c| match c {
            Cmd::Pic { y, .. } => Some(*y),
            _ => None,
        })
        .unwrap_or(72);
    assert!(
        i32::from(place_y) < i32::from(icon_y),
        "over the icon: {place_y} {icon_y}"
    );
}

/// R1049 (today-0274 on the X51v: a Pause's lift waited behind its press's
/// small moves, one a pass): the pen's waiting samples go on past a frame to
/// draw, stop at something to do, and never lose it to a frame.
#[test]
fn waiting_pen_samples_stop_only_at_something_to_do() {
    use Action::{BackToLoader, Nothing, OpenProgram, Redraw};
    assert!(Nothing.takes_more() && Redraw.takes_more());
    assert!(!OpenProgram(2).takes_more() && !BackToLoader.takes_more());
    assert_eq!(Nothing.and(Redraw), Redraw);
    assert_eq!(Redraw.and(Nothing), Redraw);
    assert_eq!(Redraw.and(OpenProgram(2)), OpenProgram(2));
    assert_eq!(OpenProgram(2).and(Redraw), OpenProgram(2));
}

/// R1182: an alarm due while the standby clock is up is seen, and goes on
/// ringing, louder each time, as it does anywhere else. (Found failing on
/// 2026-12-26: one ring at 20%, none after, the face over its card.)
#[test]
fn an_alarm_under_the_standby_clock_is_seen_and_rings_on() {
    use rp_pim::date::{self, Date};
    use rp_pim::store::{Kind, tag};
    let mut s = organiser_at(14, 49);
    let day = date::days_from(Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    let start = (date::start_of(day) + 15 * 60).to_le_bytes();
    s.pim()
        .unwrap()
        .put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Dentist"),
                (tag::START, &start),
                (tag::REMIND, &10u32.to_le_bytes()),
                (tag::RING, &[1]),
                (tag::TONE, &[1]),
            ],
        )
        .unwrap();
    s.set_battery(Battery {
        mv: 3_800,
        level: 50,
        docked: false,
    });
    s.tick(1_000);
    s.tick(90_000);
    assert!(s.on_standby(), "the clock is up");
    s.set_time(Time {
        hour: 14,
        minute: 50,
        weekday: 0,
        day: 1,
        month: 1,
    });
    s.tick(90_100);
    let first = s.take_chime().expect("it rings");
    s.tick(93_000);
    let second = s.take_chime().expect("and again");
    assert!(second.level > first.level, "louder");
    let shown = texts(&drawn(&mut s));
    assert!(
        shown.iter().any(|t| t.starts_with(b"Dentist")),
        "its card on the screen: {shown:?}"
    );
}

/// An organiser at 6:59 on the battery, one appointment a minute off (its
/// ring `ring`: 1 an alarm), idle until standby is up; `app` an app open.
fn asleep_before(ring: u8, app: bool, level: u8) -> Shell {
    use rp_pim::date::{self, Date};
    let mut s = organiser_at(6, 59);
    let day = date::days_from(Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    put_ring(&mut s, b"Wake up", date::start_of(day) + 7 * 60, ring);
    s.tick(1_000);
    s.set_battery(Battery {
        mv: 3_800,
        docked: false,
        level: 64,
    });
    if app {
        s.screen = Screen::Program;
    }
    s.tick(1_000 + IDLE_BATTERY_MS);
    if level != 64 {
        s.set_battery(Battery {
            mv: 3_500,
            docked: false,
            level,
        });
    }
    assert!(s.on_standby());
    let _ = s.take_chime();
    s
}

fn put_ring(s: &mut Shell, title: &[u8], at: u32, ring: u8) {
    use rp_pim::store::{Kind, tag};
    let fields: [(u8, &[u8]); 4] = [
        (tag::TITLE, title),
        (tag::START, &at.to_le_bytes()),
        (tag::REMIND, &0u32.to_le_bytes()),
        (tag::RING, &[ring]),
    ];
    s.pim()
        .unwrap()
        .put(Kind::Appointment, None, &fields)
        .unwrap();
}

/// R1182: an alarm due on standby is seen, lit and heard until STOP: with
/// the clock face up, over an app too, and the battery empty
/// with the light off. Then standby comes back as ever.
#[test]
fn an_alarm_wakes_standby_and_rings_on_until_stopped() {
    for (app, level) in [(false, 64), (true, 64), (false, 0)] {
        let mut s = asleep_before(1, app, level);
        let t = s.now;
        s.set_time(clock(7, 0));
        assert!(!s.on_standby(), "awake (app {app}, battery {level})");
        assert_eq!(s.backlight_level(), s.system().light_level, "lit");
        assert_eq!(s.take_chime().map(|c| c.level), Some(20));
        if !app {
            let shown = texts(&drawn(&mut s));
            assert!(shown.iter().any(|w| w == b"Wake up"), "{shown:?}");
        }
        // every 2.5 s, well past the idle time, never back to standby
        let mut last = 20;
        for k in 1..100u32 {
            s.tick(t + k * 2_600);
            let c = s.take_chime().expect("it rings on");
            assert!(c.level >= last && !s.on_standby(), "ring {k}: {c:?}");
            last = c.level;
        }
        assert_eq!(last, 100);
        let (_, keys) = s.banner_layout();
        tap(&mut s, keys[0]);
        assert!(!s.reminder_shown());
        let t = s.now;
        s.tick(t + IDLE_BATTERY_MS - 1_000);
        assert!(!s.on_standby());
        s.tick(t + IDLE_BATTERY_MS + 10);
        assert!(s.on_standby(), "standby again after the idle time");
    }
}

/// R1182: the face forced up while an alarm rings (the battery too hot, or
/// just empty) goes at the next pass, the alarm ringing on; unanswered it
/// is missed after five minutes and standby returns.
#[test]
fn a_face_forced_over_a_ringing_alarm_goes_and_a_missed_one_rests() {
    let mut s = asleep_before(1, false, 64);
    let t = s.now;
    s.set_time(clock(7, 0));
    let _ = s.take_chime();
    s.set_battery_hot(true);
    assert!(s.on_standby());
    s.tick(t + 10);
    assert!(!s.on_standby());
    s.tick(t + 2_600);
    assert!(s.take_chime().is_some());
    s.tick(t + 5 * 60_000 + 10);
    s.tick(t + 7 * 60_000);
    assert!(s.on_standby(), "missed: at rest again");
    assert!(s.take_chime().is_none());
    s.leave_standby();
    let shown = texts(&drawn(&mut s));
    assert!(shown.iter().any(|w| w.starts_with(b"MISSED ALARM")));
}

/// R1182: a plain reminder wakes standby too, chimes once, and is still on
/// its banner after standby has come back.
#[test]
fn a_reminder_wakes_standby_and_waits_for_him() {
    let mut s = asleep_before(0, false, 64);
    let t = s.now;
    s.set_time(clock(7, 0));
    assert!(!s.on_standby());
    assert!(s.take_chime().is_some());
    s.tick(t + IDLE_BATTERY_MS + 10);
    assert!(s.on_standby() && s.take_chime().is_none());
    s.leave_standby();
    assert!(texts(&drawn(&mut s)).iter().any(|w| w == b"Wake up"));
}

const DOCKED: Battery = Battery {
    mv: 3_700,
    docked: true,
    level: 1,
};

/// 2026-12-26 (relayed): at 0% an alarm still rings. Dark, it lights the
/// screen and rings on until stopped.
#[test]
fn at_empty_an_alarm_still_rings() {
    let mut s = asleep_before(1, false, 0);
    s.tick(s.now + EMPTY_LIT_MS);
    assert_eq!(s.backlight_level(), 0, "dark");
    let t = s.now;
    s.set_time(clock(7, 0));
    assert!(!s.on_standby());
    assert_eq!(s.backlight_level(), s.system().light_level);
    assert!(s.take_chime().is_some());
    s.tick(t + 2_600);
    assert!(s.take_chime().is_some(), "and on");
}

/// What the sleep wakes for: at 0% the alarm, past a plain reminder before
/// it; and its snooze.
#[test]
fn at_empty_the_sleep_waits_for_the_alarm_alone() {
    for (level, first) in [(0, 10), (64, 5)] {
        let mut s = asleep_before(0, false, level);
        let now = s.minute_now();
        put_ring(&mut s, b"Plain", now + 5, 0);
        put_ring(&mut s, b"Alarm", now + 10, 1);
        s.set_time(clock(7, 0));
        assert_eq!(s.next_wake(), Some(now + first), "level {level}");
    }
    let mut s = asleep_before(1, false, 0);
    s.set_time(clock(7, 0));
    let (_, keys) = s.banner_layout();
    tap(&mut s, keys[1]);
    assert_eq!(s.next_wake(), Some(s.minute_now() + 5), "its snooze");
    assert_eq!(asleep_before(0, false, 0).next_wake(), None, "a plain one");
}

/// So does one set a few minutes ahead, by its snooze: the way a timer
/// rings (the OS has no countdown timer yet; one will ring as an alarm).
#[test]
fn at_empty_a_timed_alarm_still_rings() {
    let mut s = asleep_before(1, false, 0);
    s.set_time(clock(7, 0));
    let _ = s.take_chime();
    let (_, keys) = s.banner_layout();
    tap(&mut s, keys[1]);
    s.tick(s.now + IDLE_BATTERY_MS + 10);
    s.tick(s.now + EMPTY_LIT_MS);
    assert_eq!(s.backlight_level(), 0, "dark again");
    s.set_time(clock(7, 5));
    assert!(!s.on_standby());
    assert!(s.take_chime().is_some());
}

/// A plain reminder doesn't: no sound, no light. On the dock it comes up as
/// missed, silent.
#[test]
fn at_empty_a_reminder_waits_and_shows_as_missed_on_the_dock() {
    let mut s = asleep_before(0, false, 0);
    s.tick(s.now + EMPTY_LIT_MS);
    for m in 0..3 {
        s.set_time(clock(7, m));
        s.tick(s.now + 1_000);
        assert!(s.on_standby() && s.backlight_level() == 0, "7:0{m}");
        assert!(s.take_chime().is_none(), "7:0{m}");
    }
    s.set_battery(DOCKED);
    assert!(!s.on_standby(), "shown");
    assert!(s.take_chime().is_none(), "silent");
    let shown = texts(&drawn(&mut s));
    assert!(shown.iter().any(|w| w == b"MISSED  CALENDAR"), "{shown:?}");
    assert!(shown.iter().any(|w| w == b"Wake up"), "{shown:?}");
    // answered, it is gone; the next plain one rings as ever
    let (_, keys) = s.banner_layout();
    tap(&mut s, keys[2]);
    assert!(!s.reminder_shown());
    let at = s.minute_now() + 1;
    put_ring(&mut s, b"Next", at, 0);
    s.set_time(clock(7, 3));
    assert!(s.take_chime().is_some());
}

/// An alarm and more reminders than the banner holds, all at empty: the
/// alarm rings, stopping it sounds none of the others, none is lost.
#[test]
fn at_empty_a_full_banner_loses_nothing() {
    let mut s = asleep_before(1, false, 0);
    let day = s.minute_now() - (6 * 60 + 59);
    for k in 0..6 {
        put_ring(&mut s, b"Plain", day + 7 * 60 + 1 + k, 0);
    }
    s.set_time(clock(7, 0));
    let _ = s.take_chime();
    for m in 1..8 {
        s.set_time(clock(7, m));
    }
    assert!(s.alarm_up(), "it rings on");
    let _ = s.take_chime();
    let (_, keys) = s.banner_layout();
    tap(&mut s, keys[0]);
    assert!(s.take_chime().is_none(), "the others are plain");
    s.set_battery(DOCKED);
    let mut n = 0;
    while s.reminder_shown() {
        let (_, keys) = s.banner_layout();
        tap(&mut s, keys[2]);
        n += 1;
        s.set_time(clock(7, 8 + n));
        assert!(n < 10);
    }
    assert_eq!(n, 6, "each one shown");
}

/// The power gone before the dock: the minute it ran out is on the card, so
/// a plain reminder since, over by now, still shows as missed.
#[test]
fn a_reminder_missed_at_empty_outlives_the_power() {
    let mut s = asleep_before(0, false, 0);
    let kept = s.apps.owed.expect("owed");
    let mut b = [0u8; 4];
    assert!(rp_app::menu::load_from(
        s.pim().unwrap(),
        b"Empty battery",
        &mut b
    ));
    assert_eq!(u32::from_le_bytes(b), kept);
    // a cold start on the dock, that afternoon, on the same card
    let mut s = organiser_at(15, 0);
    let day = s.minute_now() - 15 * 60;
    put_ring(&mut s, b"Early", day + 6 * 60 + 30, 0);
    put_ring(&mut s, b"Wake up", day + 7 * 60, 0);
    put_ring(&mut s, b"Rang", day + 7 * 60 + 5, 1);
    assert_eq!(kept, day + 6 * 60 + 59);
    assert!(rp_app::menu::save_to(
        s.pim().unwrap(),
        b"Empty battery",
        &b
    ));
    s.set_battery(DOCKED);
    s.pim_loaded();
    assert!(s.take_chime().is_none());
    let shown = texts(&drawn(&mut s));
    assert!(shown.iter().any(|w| w == b"MISSED  CALENDAR"), "{shown:?}");
    assert!(shown.iter().any(|w| w == b"Wake up"), "{shown:?}");
    assert_eq!(s.apps.n_due, 1, "neither the one before nor the old alarm");
    assert!(s.apps.owed.is_none(), "shown: owed no more");
}

/// R1182: with the ring of pages open, an alarm closes it, shows its card
/// and rings on (the ring's own clock returned before the alarm's).
#[test]
fn an_alarm_rings_over_the_open_ring_of_pages() {
    use rp_pim::date::{self, Date};
    let mut s = organiser_at(6, 59);
    let day = date::days_from(Date {
        year: 2024,
        month: 1,
        day: 1,
    });
    put_ring(&mut s, b"Wake up", date::start_of(day) + 7 * 60, 1);
    s.tick(1_000);
    s.lift_ring(0, None);
    assert!(s.carousel.is_some());
    s.set_time(clock(7, 0));
    let _ = s.take_chime();
    assert!(s.carousel.is_none());
    s.tick(3_600);
    assert!(s.take_chime().is_some());
    let (_, keys) = s.banner_layout();
    tap(&mut s, keys[0]);
    assert!(!s.reminder_shown());
}

/// R1182: a snoozed alarm rings when it comes back; an alarm comes before
/// the reminders left unanswered, a full banner of them too, and one that
/// joins behind it doesn't start it again.
#[test]
fn an_alarm_is_never_behind_an_unanswered_reminder() {
    use rp_pim::date::{self, Date};
    for waiting in [1u32, 4] {
        let mut s = organiser_at(6, 50);
        let day = date::start_of(date::days_from(Date {
            year: 2024,
            month: 1,
            day: 1,
        }));
        for k in 0..waiting {
            put_ring(&mut s, b"Old", day + 6 * 60 + 51 + k, 0);
        }
        put_ring(&mut s, b"Wake up", day + 7 * 60, 1);
        put_ring(&mut s, b"Later", day + 7 * 60 + 1, 0);
        s.tick(1_000);
        for m in 51..60 {
            s.set_time(clock(6, m));
        }
        let _ = s.take_chime();
        s.set_time(clock(7, 0));
        assert!(s.banner_layout().0.h > 300, "{waiting} waiting: the alarm");
        assert_eq!(s.take_chime().map(|c| c.level), Some(20));
        s.tick(41_000);
        assert_eq!(s.take_chime().map(|c| c.level), Some(100));
        s.set_time(clock(7, 1));
        s.tick(44_000);
        assert_eq!(s.take_chime().map(|c| c.level), Some(100), "it rings on");
        // 5 MIN: back, ringing, with nothing else due
        let (_, keys) = s.banner_layout();
        tap(&mut s, keys[1]);
        let _ = s.take_chime();
        for m in 2..6 {
            s.set_time(clock(7, m));
        }
        let _ = s.take_chime();
        s.set_time(clock(7, 6));
        assert!(s.banner_layout().0.h > 300, "back from its snooze");
        assert_eq!(s.take_chime().map(|c| c.level), Some(20));
    }
}

/// R1182: the battery low, said under the clock face: seen at the wake for
/// its whole time, and not at all once docked.
#[test]
fn a_notice_under_the_face_waits_for_the_wake() {
    let low = |docked| Battery {
        mv: 3_600,
        docked,
        level: 9,
    };
    let mut s = asleep_before(0, false, 64);
    let t = s.now;
    s.set_battery(low(false));
    s.tick(t + 30_000);
    assert!(s.notice().is_some() && !s.notice_runs(), "it only waits");
    s.input(Input::Key(Key::Down));
    assert_eq!(s.notice(), Some("Battery low: dock it"));
    assert!(s.notice_runs(), "seen: its end is looked for");
    s.tick(t + 30_000 + NOTICE_MS + 10);
    assert_eq!(s.notice(), None);
    let mut s = asleep_before(0, false, 64);
    s.set_battery(low(false));
    s.set_battery(low(true));
    s.input(Input::Key(Key::Down));
    assert_eq!(s.notice(), None);
}

/// A program whose every frame is its slow roll's (the lyrics).
struct Lyrical;

impl rp_app::Program for Lyrical {
    fn title(&self) -> &'static str {
        "Lyrical"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
    fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
        rp_app::Reply::Animate
    }
    fn paced(&self) -> rp_app::Paced {
        rp_app::Paced {
            alone: true,
            ..rp_app::Paced::NONE
        }
    }
}

/// R1064: a slow roll's frame joins no movement, but only by itself: with
/// the app opening, a notice over it or another screen up, it is theirs.
#[test]
fn a_slow_rolls_frame_is_apart_only_by_itself() {
    let mut s = shell(false);
    assert!(!s.paced().alone, "Today");
    assert_eq!(s.app_seen(), None, "Today");
    s.open_program_n(
        rp_app::system::MUSIC,
        std::boxed::Box::leak(std::boxed::Box::new(Lyrical)),
    );
    if s.opening_app() {
        s.redraw_all();
        s.frame(&mut Frame::new());
        assert!(!s.paced().alone, "opening");
    }
    s.settle();
    drawn(&mut s);
    assert!(s.paced().alone, "by itself");
    assert!(!s.paced().alone, "told once a drawing");
    assert_eq!(s.app_seen(), Some("Music"));
    s.show_notice("Battery low: dock it");
    drawn(&mut s);
    assert!(!s.paced().alone, "a notice over it");
}

/// R1238: the open app's name is kept past the app (the lyrics' roll, the
/// movements' closing lines), and the app's own copy of it goes with its
/// memory: what is handed out is always the shell's.
#[test]
fn the_open_apps_name_is_never_a_pointer_into_the_app() {
    struct Titled(&'static str);
    impl rp_app::Program for Titled {
        fn title(&self) -> &'static str {
            self.0
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
        fn event(&mut self, _e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
    }
    use rp_app::system::{APPS, PAGES, RING_PAGES};
    let pages = RING_PAGES.iter().map(|&t| (PAGES, t, t));
    let apps = (0u8..).zip(APPS).map(|(n, t)| (n, t, t));
    // (a page's title that is no name of ours: the app's own)
    let odd = [(rp_app::system::MUSIC, "Now playing", "Music")];
    for (n, title, name) in apps.chain(pages).chain(odd) {
        // the app's copy, in memory of its own
        let its: &'static str = std::boxed::Box::leak(std::string::String::from(title).into());
        let mut s = shell(false);
        s.open_program_n(n, std::boxed::Box::leak(std::boxed::Box::new(Titled(its))));
        s.end_opening();
        let seen = s.app_seen().expect("an app on the screen");
        assert_eq!(seen, name);
        assert_ne!(seen.as_ptr(), its.as_ptr(), "{title}: the app's own memory");
    }
}

/// The bars' marks are one shade in either look: the X, Bluetooth, the
/// keyboard and the battery. The first three are drawn as letters
/// and the light look took them for words: black
/// beside the others' grey (kit 21's comparison with kit 20).
#[test]
fn the_bars_marks_are_one_shade_in_either_look() {
    use rp_weather::settings::Appearance;
    let mut s = contacts_shell();
    ada_to_her_number(&mut s);
    s.battery = Some(Battery {
        mv: 3_900,
        docked: false,
        level: 80,
    });
    let mut dev = [0u8; 32];
    dev[..3].copy_from_slice(b"A50");
    s.set_radios(rp_app::radio::Now {
        wifi: rp_app::radio::WifiNow::Off,
        bt: rp_app::radio::BtNow::Connected { name: dev, len: 3 },
    });
    for look in [Appearance::Dark, Appearance::Light] {
        s.wset.appearance = look;
        s.redraw_all();
        let f = drawn(&mut s);
        let mark = |m: u8| {
            f.cmds().find_map(|k| match *k {
                Cmd::Text { text, color, .. } if f.text_of(text) == [m] => Some(color),
                _ => None,
            })
        };
        // (the battery's outline is the bar's only one this size)
        let battery = f.cmds().find_map(|k| match *k {
            Cmd::Outline { r, color } if (r.y, r.w, r.h) == (12, 28, 13) => Some(color),
            _ => None,
        });
        assert!(battery.is_some(), "{look:?}: the battery");
        for m in [marks::CLOSE, marks::RUNE_LINKED, marks::KEYS_UP] {
            assert_eq!(mark(m), battery, "{look:?}: mark {m}");
        }
    }
}

/// R157: every layout of the station's gauges fits Now's page with nothing
/// to scroll, no field over another, each field opening its own chart, and
/// a station with nothing to say drawing no marker.
#[test]
fn the_stations_gauges_fit_now_and_each_opens_its_chart() {
    let storm: &[u8] = br#"{"current_conditions": {"time": 1761900000,
      "air_temperature": 20.0, "relative_humidity": 61, "dew_point": 12.2, "wind_avg": 12.9,
      "wind_gust": 33.8, "wind_direction": 315, "sea_level_pressure": 1016.4,
      "pressure_trend": "rising", "uv": 6, "solar_radiation": 420,
      "precip_accum_local_day": 3.0, "lightning_strike_count_last_3hr": 4,
      "lightning_strike_last_distance": 10}}"#;
    let mut s = weather(0);
    s.set_station_from_tempest(storm);
    assert_eq!(weather_app::max_scroll(0), 0, "Now fits its page");
    let slots: Vec<_> = Shell::now_slots().into_iter().collect();
    for (i, (a, _)) in slots.iter().enumerate() {
        assert!(a.x >= 16 && a.x + a.w <= W - 16, "{i}: {a:?}");
        assert!(a.y + a.h <= now_gauges::END, "{i}: {a:?}");
        for (b, _) in &slots[i + 1..] {
            let apart =
                a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
            assert!(apart, "{a:?} over {b:?}");
        }
    }
    // No reading twice.
    for (i, (_, r)) in slots.iter().enumerate() {
        assert!(!slots[i + 1..].iter().any(|(_, q)| q == r), "{r:?}");
    }
    let f = drawn(&mut s);
    assert!(!f.overflowed());
    // Every word inside a field's own edges, not only the page's.
    for c in f.cmds() {
        if let Cmd::Text {
            x,
            baseline,
            text,
            font,
            ..
        } = *c
            && (weather_app::CARD_Y..now_gauges::END).contains(&baseline)
        {
            let end = x + font.width(f.text_of(text));
            assert!(
                slots
                    .iter()
                    .any(|(r, _)| r.contains_point(x, baseline + 6) && end <= r.x + r.w),
                "{:?} at {x}-{end}, {baseline}",
                String::from_utf8_lossy(f.text_of(text))
            );
        }
    }
    for i in 0..now_gauges::SLOTS as u8 {
        if s.reading_shown(i) {
            let r = s.now_reading_rect(i);
            tap(&mut s, r);
            assert_eq!(s.chart.map(|c| c.reading), Some(s.reading_of(i)));
            s.close_chart();
            drawn(&mut s);
        }
    }
    // A station with no instrument answering: dashes, no crash.
    s.set_station_from_tempest(br#"{"current_conditions": {"time": 1761900000}}"#);
    assert!(!drawn(&mut s).overflowed());
}

/// R856: the headset that takes no music is said by name on any screen,
/// PLAY ON SPEAKER asks for the speaker as the volume sheet does, KEEP
/// TRYING only puts the card away, and the card goes by itself when the
/// music gets through.
#[test]
fn a_headset_that_takes_no_music_is_said_with_the_speaker_offered() {
    use crate::recorder::banner_key;
    use crate::volume::VolAct;
    let words = |s: &mut Shell| texts(&drawn(s)).concat();
    let has = |all: &[u8], w: &[u8]| all.windows(w.len()).any(|x| x == w);
    let mut s = weather(0);
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    s.radio_note(rp_app::radio::Note::Found {
        id: 1,
        name,
        len: 3,
        kind: rp_app::radio::Kind::Headset,
        paired: true,
        connected: true,
    });
    drawn(&mut s);
    s.headset_silent(true);
    assert!(s.overlay_up());
    let w = words(&mut s);
    assert!(has(&w, b"A50") && has(&w, b"PLAY ON SPEAKER"));
    tap(&mut s, banner_key(1));
    assert!(!s.headset_note_up());
    assert_eq!(s.take_volume(), None, "KEEP TRYING changes nothing");
    s.headset_silent(true);
    tap(&mut s, banner_key(0));
    assert!(!s.headset_note_up());
    assert_eq!(s.take_volume(), Some(VolAct::Speaker(true)));
    // The D-pad: Enter on the first key, Right then Enter on the other.
    s.headset_silent(true);
    s.input(Input::Key(Key::Right));
    s.input(Input::Key(Key::Enter));
    assert_eq!(s.take_volume(), None);
    s.headset_silent(true);
    s.input(Input::Key(Key::Enter));
    assert_eq!(s.take_volume(), Some(VolAct::Speaker(true)));
    // The music through after all: the card goes, a pen still down on it
    // pressing nothing under it.
    s.headset_silent(true);
    let k = banner_key(0);
    s.input(Input::PenDown {
        x: k.x + 5,
        y: k.y + 5,
    });
    s.headset_silent(false);
    assert!(!s.headset_note_up() && !has(&words(&mut s), b"PLAY ON SPEAKER"));
    let screen = s.screen();
    s.input(Input::PenUp {
        x: k.x + 5,
        y: k.y + 5,
    });
    assert_eq!((s.screen(), s.take_volume()), (screen, None));
}

/// R487's one sheet of glass holds in every picture the shell makes, not
/// only the frame shown: the Weather pages' own pictures kept the old cut,
/// so their glass changed as they slid in (found 2026-12-26 by rp-today's
/// `reveal_s_glide_on_the_planes_is_the_2d_path_s_picture_inside_the_window`).
#[test]
fn every_picture_made_beside_the_frame_has_its_glass_tinted_too() {
    use rp_weather::settings::Appearance;
    for look in [Appearance::Light, Appearance::Dark] {
        let mut f = Frame::new();
        let mut s = weather(0);
        s.wset.appearance = look;
        for tab in 0..3 {
            s.page_band(tab, &mut f, 0, weather_app::picture_rows(tab));
            assert_eq!(f.tint_the_glass(), 0, "page {tab}, {look:?}");
        }
        s.weather_after_entrance(&mut f);
        assert_eq!(f.tint_the_glass(), 0, "after the entrance");
        s.keep_today_list(vec![0; LIST_WORDS].leak());
        let _ = s.today_ahead(&mut f);
        assert!(!f.is_empty() && f.tint_the_glass() == 0, "Today ahead");
    }
}

/// An app's list as the X51v's loop drives it: each touch with its sample's
/// time, many of them handed over at once behind a slow frame (R1239).
#[test]
fn a_list_goes_with_a_swipe_the_panel_broke_and_flies_on_after_a_slow_frame() {
    use rp_app::scroll::{Answer, List};
    #[derive(Default)]
    struct Seen {
        taps: u32,
        list: List,
        ink: bool,
        lands: u32,
    }
    struct Rows(std::rc::Rc<core::cell::RefCell<Seen>>);
    impl rp_app::Program for Rows {
        fn title(&self) -> &'static str {
            "Rows"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
        fn event(&mut self, e: rp_app::Event, cx: &rp_app::Ctx) -> rp_app::Reply {
            let mut s = self.0.borrow_mut();
            s.list.fit(8000, 400);
            s.lands += u32::from(matches!(e, rp_app::Event::PenDown { .. }));
            let a = s.list.event(e, Rect::new(0, 100, 480, 400), cx.ms);
            s.taps += u32::from(matches!(a, Answer::Tap(..)));
            match a {
                Answer::Moved if s.list.moving() => rp_app::Reply::Animate,
                _ => rp_app::Reply::Nothing,
            }
        }
        fn written_on(&self) -> bool {
            self.0.borrow().ink
        }
    }
    let open = |ink| {
        let seen = std::rc::Rc::new(core::cell::RefCell::new(Seen {
            ink,
            ..Seen::default()
        }));
        let mut s = shell(true);
        s.open_program(Box::leak(Box::new(Rows(seen.clone()))));
        drawn(&mut s);
        s.tick(10_000);
        (s, seen)
    };
    let at = |s: &mut Shell, ms: u32, e: Input| {
        s.pen_at(ms);
        let _ = s.input(e);
    };
    let (down, mv, up) = (
        |y| Input::PenDown { x: 200, y },
        |y| Input::PenMove { x: 200, y },
        |y| Input::PenUp { x: 200, y },
    );
    // Lost for 30 ms as it lands, then on: no tap, the list goes with it.
    let (mut s, seen) = open(false);
    at(&mut s, 10_010, down(400));
    at(&mut s, 10_020, up(400));
    assert!(s.animating(), "the loop comes back for the lift held");
    s.tick(10_030);
    at(&mut s, 10_050, down(390));
    // the rest of it behind one slow frame, all handed over at once
    for k in 1..=8u16 {
        at(&mut s, 10_050 + 8 * u32::from(k), mv(390 - 20 * k));
    }
    at(&mut s, 10_120, up(230));
    assert_eq!((seen.borrow().taps, seen.borrow().lands), (0, 1));
    assert_eq!(seen.borrow().list.offset(), 170, "from where it landed");
    assert!(seen.borrow().list.moving(), "and flies on");
    // Broken off at its end, a part that goes nowhere is no tap either.
    at(&mut s, 10_140, down(222));
    at(&mut s, 10_170, up(221));
    s.tick(10_400);
    s.tick(10_430);
    assert_eq!(seen.borrow().taps, 0);
    // A tap acts as it lifts; one shorter than any recorded, 90 ms on.
    let (mut s, seen) = open(false);
    at(&mut s, 10_010, down(300));
    at(&mut s, 10_040, up(300));
    assert_eq!(seen.borrow().taps, 1);
    at(&mut s, 11_000, down(300));
    at(&mut s, 11_008, up(300));
    s.tick(11_020);
    assert_eq!(seen.borrow().taps, 1);
    s.tick(11_100);
    assert_eq!(seen.borrow().taps, 2);
    // A button pressed meanwhile: the tap first.
    at(&mut s, 12_000, down(300));
    at(&mut s, 12_008, up(300));
    let _ = s.input(Input::Key(Key::Down));
    assert_eq!(seen.borrow().taps, 3);
    // Written on, each touch is its own.
    let (mut s, seen) = open(true);
    for k in 0..3 {
        at(&mut s, 10_010 + 40 * k, down(300));
        at(&mut s, 10_020 + 40 * k, up(300));
    }
    assert_eq!((seen.borrow().taps, seen.borrow().lands), (3, 3));
}

/// R1146: the desktop's Radar widget has the newest frame alone until the
/// hour is wanted, then the hour; its picture had, nothing is held for it,
/// and Radar's own page gets the frames it left out.
#[test]
fn the_radar_widget_asks_for_one_frame_then_the_hour_and_gives_it_back() {
    use radar_widget::Said;
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    let list: Vec<u8> = (0..13)
        .flat_map(|k| std::format!("{} ", 1_700_000_000 + k * 600).into_bytes())
        .collect();
    (s.wset.places[0].lat, s.wset.places[0].lon) = (31_000, -97_000);
    assert_eq!(s.radar_widget_asked(b"0 0"), Said::Wait(0));
    assert!(s.radar_for_widget() && !s.radar_idle(false) && s.radar_idle(true));
    s.tick(s.now + 10);
    assert!(s.radar_map_wanted().is_some());
    s.radar_map_card(Some(9));
    s.radar_map_in();
    // Every rain frame asked for, answered; how many.
    let run = |s: &mut Shell| {
        let mut n = 0;
        while let Some(q) = s.next_ask() {
            n += u32::from(q.line().starts_with(b"RPNET RAIN "));
            let body = if q.ask == Ask::Frames { &list[..] } else { b"" };
            s.net_answer(true, body);
        }
        n
    };
    assert_eq!(run(&mut s), 1, "the newest alone");
    let Said::Rain { f, minute, n } = s.radar_widget_asked(b"0 0") else {
        panic!("no rain");
    };
    let at = (1_700_000_000 + 12 * 600) / 60 % 1440;
    assert_eq!((f, u32::from(minute), n), (12, at, 1));
    s.radar_widget_got();
    assert!(
        !s.radar_up() && s.radar_idle(false),
        "its memory given back"
    );
    // Play: the six before it, and no more.
    assert_eq!(s.radar_widget_asked(b"6 1"), Said::Wait(1));
    assert_eq!(run(&mut s), 6);
    let Said::Rain { f, n, .. } = s.radar_widget_asked(b"6 1") else {
        panic!("no hour");
    };
    assert_eq!((f, n), (6, 7));
    s.radar_widget_got();
    assert!(
        !s.radar_idle(false),
        "the hour held while it may be dragged"
    );
    // Its page left.
    assert_eq!(s.radar_widget_asked(b"off"), Said::None);
    assert!(s.radar_idle(false));
    // Radar opened before that: the frames the widget left out.
    s.set_tab(weather_app::RADAR);
    s.tick(s.now + 10);
    assert_eq!(run(&mut s), 6, "the older ones");
    assert_eq!(s.radar_have().count_ones(), 13);
}

/// The widget with no network: the kept map alone, or a word, never a wait
/// without end.
#[test]
fn the_radar_widget_with_no_network_says_so() {
    use radar_widget::Said;
    let mut s = weather(0);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    (s.wset.places[0].lat, s.wset.places[0].lon) = (31_000, -97_000);
    s.radar_widget_asked(b"0 0");
    s.tick(s.now + 10);
    s.radar_map_card(None);
    while s.next_ask().is_some() {
        s.net_answer(false, b"");
    }
    assert_eq!(s.radar_widget_asked(b"0 0"), Said::None);
    s.radar_map_in();
    assert_eq!(s.radar_widget_asked(b"0 0"), Said::Dry);
}

/// R1146: the Radio widget's stations found in the store by their place:
/// eight in each of Radio's two records, then the one played last.
#[test]
fn a_station_is_found_by_its_place_in_the_store() {
    let mut s = shell(true);
    s.give_apps(std::vec![0u8; crate::apps::MEMORY].leak());
    let mut b = [0u8; 4096];
    assert_eq!(s.station_url(0, &mut b), None, "none kept");
    {
        let p = s.pim().unwrap();
        p.load_start(None);
        let list: String = (0..8)
            .map(|k| format!("http://{k}/\tS{k}\tPop\n"))
            .collect();
        for (name, l) in [
            (&b"Music radio"[..], list.as_bytes()),
            (b"Music radio 2", b"http://8/x\n"),
            (
                b"Music station",
                b"http://last/\tLast\t\t\tradio:960cf833-0601-11e8-ae97-52543be04c81\n",
            ),
        ] {
            assert!(rp_app::menu::save_to(p, name, l));
        }
    }
    // R1050: its number in the directory, where it has one
    let id = s.station_logo(16, &mut b).unwrap();
    assert_eq!(&id, b"960cf833-0601-11e8-ae97-52543be04c81");
    assert_eq!(
        (s.station_logo(0, &mut b), s.station_logo(8, &mut b)),
        (None, None)
    );
    let mut at = |k| s.station_url(k, &mut b).map(|n| b[..n].to_vec());
    assert_eq!(at(0).unwrap(), b"http://0/");
    assert_eq!(at(7).unwrap(), b"http://7/");
    assert_eq!(at(8).unwrap(), b"http://8/x");
    assert_eq!(at(16).unwrap(), b"http://last/");
    assert_eq!((at(9), at(24)), (None, None));
}

/// A cloud's pixel read alone is the one its row has.
#[test]
fn a_cloud_s_pixel_is_its_row_s() {
    let small = sky::SKY.glyphs.iter();
    let large = sky::start_large().unwrap().iter().flat_map(|f| f.glyphs);
    for g in small.chain(large).filter(|g| g.whole()) {
        let mut row = [0u8; 256];
        for y in 0..usize::from(g.h) {
            assert!(g.row_into(y, &mut row));
            for (x, &c) in row[..usize::from(g.w)].iter().enumerate() {
                assert_eq!(g.cover_at(x, y), c, "{x} {y} {}", g.sub);
            }
        }
        assert_eq!(g.cover_at(usize::from(g.w), 0), 0);
    }
}

/// No cloud ends in a straight line at the card's sides: its last pixels
/// there are a strip of its own, each column a little thicker than the one
/// before it, the last as thick as the cloud beside it; and the clouds take
/// no strength of their own for it, so the 2D engine keeps no more glyphs.
#[test]
fn a_cloud_thins_toward_the_card_s_sides() {
    use rp_draw::pics::Pics;
    let classes = [(sky::EDGE_PIC.0, sky::EDGE_PIC.1, sky::EDGES as u8)];
    let words = Pics::words(&classes);
    let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
    let pics: &'static Pics<'static> = Box::leak(Box::new(Pics::new(block, &classes)));
    for small in [false, true] {
        let mut bare = shell(false);
        let mut s = shell(false);
        s.give_pics(pics);
        for s in [&mut bare, &mut s] {
            s.wset.small_clouds = small;
            let mut wx = s.wx;
            wx.now.sky.wmo = 3;
            wx.now.sky.cover = 90;
            s.set_forecast(wx);
            s.preview_sky(true);
        }
        let pairs = |f: &Frame| {
            let mut p: Vec<(usize, u32)> = f
                .cmds()
                .filter_map(|c| match *c {
                    Cmd::Text { font, color, .. } => {
                        Some((core::ptr::from_ref(font) as usize, color))
                    }
                    _ => None,
                })
                .collect();
            p.sort_unstable();
            p.dedup();
            p
        };
        let (mut left, mut right, mut most, mut now) = (0, 0, 0, 0);
        for _ in 0..1500 {
            now += sky::STEP_MS;
            s.tick(now);
            bare.tick(now);
            let f = drawn(&mut s);
            let (with, without) = (pairs(&f), pairs(&drawn(&mut bare)));
            assert!(with.iter().all(|p| without.contains(p)), "a new pair");
            let mut n = 0;
            let mut clip = sky::AREA;
            for c in f.cmds() {
                match *c {
                    Cmd::Clip { r } => clip = r,
                    Cmd::Text { font, .. } if sky::is_clouds(font) => {
                        assert_eq!((clip.x, clip.w), (sky::AREA.x + 24, sky::AREA.w - 48));
                    }
                    Cmd::Cover { x, pic, .. } => {
                        n += 1;
                        let at_left = x == sky::AREA.x;
                        assert!(at_left || x + 24 == sky::AREA.right());
                        *(if at_left { &mut left } else { &mut right }) += 1;
                        let col = |n: usize| {
                            let n = if at_left { n } else { 23 - n };
                            let of = |w: u32| w >> (n % 8 / 2 * 8 + (1 - n % 2) * 4) & 15;
                            pics.read(pic, |px| px.chunks(3).map(|r| of(r[n / 8])).max().unwrap())
                                .expect("a picture that is there")
                        };
                        assert_eq!(col(0), 0, "clear at the side");
                        assert!(col(4) <= 3 && col(11) <= 8);
                    }
                    _ => {}
                }
            }
            most = most.max(n);
        }
        assert!(
            left > 40 && right > 40 && most <= 6,
            "{left} {right} {most}"
        );
    }
    assert!(pics.owned(0) <= sky::EDGES);
}

/// ADR-0045 rules 1 and 7: File Explorer's door answers File Explorer, and
/// the file it handed over the app that reads such files; any other app's
/// question is refused before the device hears of it.
#[test]
fn the_door_to_the_cards_is_file_explorer_s_alone() {
    struct Curious(&'static [u8], &'static [u8]);
    impl rp_app::Program for Curious {
        fn title(&self) -> &'static str {
            "Curious"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _: &mut Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
        fn card_ask(&mut self) -> Option<rp_app::NetAsk> {
            Some(rp_app::NetAsk {
                what: self.0,
                arg: rp_app::Text::of(self.1),
            })
        }
    }
    use rp_app::system::{APPS, FILES, INSTALLER, READS_FILE};
    for n in 0..APPS.len() as u8 {
        for (what, words, may) in [
            (rp_app::door::ASK, &b"\0"[..], n == FILES),
            (rp_app::door::EDIT, b"S", n == FILES),
            (rp_app::install::ASK, b"1", n == INSTALLER),
            (b"CARDFILE", b"255 txt 0", READS_FILE.contains(&n)),
            (b"CARDFILES", b"vcf handed", READS_FILE.contains(&n)),
            (b"CARDFILES", b"vcf", true),
        ] {
            let mut s = shell(true);
            let p = Box::leak(Box::new(Curious(what, words)));
            let g = rp_app::guard::Guarded::new(p, s.guard);
            s.open_guarded(Some(n), g);
            drawn(&mut s);
            assert_eq!(
                s.card_ask().is_some(),
                may,
                "{} asks {what:?}",
                APPS[usize::from(n)]
            );
            // (and a refusal is told, for the log)
            assert_eq!((s.strays(), s.strays()), (u16::from(!may), 0));
        }
    }
}

/// ADR-0045 rule 15: the shell's own question before files are deleted. A
/// press made for the page under it answers nothing, KEEP has the D-pad, a
/// button that leaves keeps, and the program under it hears no press.
#[test]
fn deleting_is_asked_by_the_shell_itself() {
    use delete_ask::{CARD, Doomed, key};
    use std::cell::Cell;
    struct Under(&'static Cell<u32>);
    impl rp_app::Program for Under {
        fn title(&self) -> &'static str {
            "File Explorer"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("Back", "Open")
        }
        fn draw(&mut self, _: &mut Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, e: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            if matches!(e, rp_app::Event::PenDown { .. } | rp_app::Event::Key(_)) {
                self.0.set(self.0.get() + 1);
            }
            rp_app::Reply::Nothing
        }
    }
    let heard: &'static Cell<u32> = Box::leak(Box::default());
    let opened = |light| {
        let mut s = shell(light);
        let g = rp_app::guard::Guarded::new(Box::leak(Box::new(Under(heard))), s.guard);
        s.open_guarded(Some(rp_app::system::FILES), g);
        drawn(&mut s);
        s
    };
    let d = Doomed {
        name: rp_app::Text::of(b"a folder whose name is a good deal longer than the card is wide"),
        items: 3,
        files: 14,
        folders: 1,
        bytes: 7_240_000,
    };
    let up = |s: &mut Shell, at: u32| {
        s.ask_delete(d);
        s.tick(at);
        s.tick(at + recorder::BANNER_GRACE_MS);
        assert!(s.delete_up());
    };
    for light in [false, true] {
        let mut s = opened(light);
        s.ask_delete(d);
        let f = drawn(&mut s);
        let t = texts(&f);
        for want in [
            &b"DELETE FOR GOOD?"[..],
            b" and 2 more",
            b"14 files, 1 folder, 6.9 MB",
        ] {
            assert!(
                t.iter().any(|t| t == want),
                "{:?}",
                String::from_utf8_lossy(want)
            );
        }
        assert!(
            t.iter()
                .any(|t| t.starts_with(b"a folder") && t.ends_with(b"..."))
        );
        assert!(CARD.right() <= W && key(1).right() <= CARD.right());
        // pressed before it can be read: nothing, by pen or key
        s.tick(50_000);
        assert_eq!(tap(&mut s, key(0)), Action::Nothing);
        s.tick(50_000 + recorder::BANNER_GRACE_MS - 1);
        assert_eq!(tap(&mut s, key(0)), Action::Nothing);
        s.input(Input::Key(Key::Left));
        s.input(Input::Key(Key::Enter));
        assert_eq!((s.delete_said(), s.delete_up()), (None, true));
        // beside the keys: nothing; DELETE: yes, once
        s.tick(50_000 + recorder::BANNER_GRACE_MS);
        assert_eq!(tap(&mut s, Rect::new(200, 60, 10, 10)), Action::Nothing);
        assert_eq!(s.delete_said(), None);
        tap(&mut s, key(0));
        assert_eq!((s.delete_said(), s.delete_said()), (Some(true), None));
        assert!(!s.delete_up());
        // the middle key alone keeps; Left first deletes
        up(&mut s, 60_000);
        s.input(Input::Key(Key::Enter));
        assert_eq!(s.delete_said(), Some(false));
        up(&mut s, 70_000);
        s.input(Input::Key(Key::Left));
        s.input(Input::Key(Key::Enter));
        assert_eq!(s.delete_said(), Some(true));
        assert_eq!(heard.get(), 0, "nothing reached the program");
        // Home: kept
        up(&mut s, 80_000);
        s.input(Input::Key(Key::Home));
        assert!(!s.delete_up());
        assert_ne!(s.delete_said(), Some(true));
    }
    // over no other app
    let mut s = shell(true);
    s.ask_delete(d);
    assert!(!s.delete_up());
}

/// Three games begun in one minute, a port among them, and one after the
/// clock was set back: each is the last of all as it starts.
#[test]
fn the_game_started_last_has_the_latest_time() {
    use rp_app::system::{GAMES, GAMES_PLAYED, OLD_GAMES_KEPT, OLD_GAMES_PLAYED};
    let last = |s: &mut Shell| {
        let mut b = [0u8; OLD_GAMES_KEPT * 8];
        let _ = rp_app::menu::load_from(s.pim().unwrap(), OLD_GAMES_PLAYED, &mut b);
        let mut p = [0u8; GAMES.len() * 4];
        let _ = rp_app::menu::load_from(s.pim().unwrap(), GAMES_PLAYED, &mut p);
        let word = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
        let old = b.chunks(8).map(|e| (word(&e[4..]), word(&e[..4])));
        let ports = p.chunks(4).zip(0..).map(|(e, n)| (word(e), n));
        old.chain(ports).max().unwrap().1
    };
    let mut s = organiser_at(15, 0);
    for number in [0x7001, 0x7002, 0x7001] {
        s.old_game_starts(number);
        assert_eq!(last(&mut s), number);
    }
    s.game_starts(0);
    assert_eq!(last(&mut s), 0);
    s.old_game_starts(0x7002);
    assert_eq!(last(&mut s), 0x7002);
    s.set_time(Time { hour: 9, ..s.time });
    s.old_game_starts(0x7003);
    assert_eq!(last(&mut s), 0x7003);
}

/// R1495: the panel's data sheet wants no still picture for over 5 minutes:
/// the whole face takes another place each minute of the day, midnight's
/// too, farther than a stroke is wide, all of it by the same step and all of
/// it on the page; between minutes it stands still, what plays with it.
/// The panel's 8 colors have no gray: every word of the face is white there and
/// nothing fades; told on the face or off it, the face alone changes.
#[test]
fn the_face_for_eight_colors_has_no_gray_and_no_fade() {
    let mut s = shell(false);
    drawn(&mut s);
    s.set_forecast(rp_weather::sample());
    s.set_battery(Battery {
        mv: 3_800,
        docked: false,
        level: 64,
    });
    s.set_playing(b"A song whose name is a good deal longer than the page is wide, 1971");
    let words = |f: &Frame| -> std::vec::Vec<u32> {
        f.cmds()
            .filter_map(|c| match c {
                Cmd::Text { color, .. } => Some(*color & 0xFF_FFFF),
                _ => None,
            })
            .collect()
    };
    let fades = |f: &Frame| f.cmds().any(|c| matches!(c, Cmd::HGradient { .. }));
    drawn(&mut s);
    assert!(!s.needs_frame());
    s.set_eight(true);
    assert!(
        !s.needs_frame(),
        "nothing shown changes with it off the face"
    );
    s.stand_by();
    let f = drawn(&mut s);
    let eight = words(&f);
    assert!(
        eight.len() >= 8 && eight.iter().all(|&c| c == 0xFF_FFFF),
        "{eight:x?}"
    );
    assert!(!fades(&f));
    s.set_eight(true);
    assert!(!s.needs_frame());
    s.set_eight(false);
    assert!(s.needs_frame());
    let f = drawn(&mut s);
    assert!(words(&f).iter().any(|&c| c != 0xFF_FFFF) && fades(&f));
    assert_eq!(
        words(&f).len() * 2,
        eight.len(),
        "each twice, and only there"
    );
}

#[test]
fn the_low_power_face_moves_as_one_each_minute_and_stays_on_the_page() {
    let mut s = shell(false);
    drawn(&mut s);
    let mut fc = rp_weather::sample();
    fc.place = rp_weather::Name::new("Llanfairpwllgwyngyllgogerychwyrndrobwll");
    s.set_forecast(fc);
    s.set_battery(Battery {
        mv: 3_800,
        docked: false,
        level: 64,
    });
    s.set_playing(b"A song whose name is a good deal longer than the page is wide, 1971");
    s.stand_by();
    assert!(s.on_standby());
    let places = |f: &Frame| -> std::vec::Vec<(i32, i32)> {
        f.cmds()
            .filter_map(|c| match c {
                Cmd::Text { x, baseline, .. } => Some((i32::from(*x), i32::from(*baseline))),
                Cmd::HGradient { r, .. } => {
                    assert!(r.x + r.w <= W, "the fade on the page");
                    Some((i32::from(r.x), i32::from(r.y)))
                }
                _ => None,
            })
            .collect()
    };
    let mut was: Option<(u16, u16)> = None;
    let mut seen = std::collections::BTreeSet::new();
    for m in (0..1_440u16).chain(0..1) {
        let at = crate::standby::spot(m);
        assert!(at.0 <= 2 * crate::standby::MOVES && at.1 <= 2 * crate::standby::MOVES);
        if let Some(w) = was {
            assert!(at.0.abs_diff(w.0) >= 16, "minute {m}: {w:?} to {at:?}");
        }
        was = Some(at);
        seen.insert(at);
    }
    assert_eq!(seen.len(), 25);
    // (the first minute's drawing, and where it stood)
    type Face = (std::vec::Vec<(i32, i32)>, (u16, u16));
    let mut first: Option<Face> = None;
    for m in 0..25u8 {
        s.set_time(clock(10, m));
        s.standby_tick();
        assert!(!s.standby_tick(), "once a minute");
        let f = drawn(&mut s);
        let p = places(&f);
        assert!(p.len() >= 6, "{p:?}");
        for (x, y) in &p {
            assert!((0..480).contains(x) && (24..=624).contains(y), "{x} {y}");
        }
        let at = crate::standby::spot(600 + u16::from(m));
        let (p0, a0) = first.get_or_insert((p.clone(), at));
        let step = (
            i32::from(at.0) - i32::from(a0.0),
            i32::from(at.1) - i32::from(a0.1),
        );
        // (the time's own digits change its width; every other line's x)
        let (mut same, n) = (0, p.len());
        for (a, b) in p0.iter().zip(&p) {
            assert_eq!(b.1 - a.1, step.1, "minute {m}");
            same += usize::from(b.0 - a.0 == step.0);
        }
        assert!(same + 1 >= n, "minute {m}: {p0:?} {p:?}");
    }
}
