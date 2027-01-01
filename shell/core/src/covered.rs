//! Nothing asks the loop to wake for what isn't seen (R659).
//!
//! Kit 21 on the X51v, 2026-12-26: behind the standby clock the loop woke
//! ~285 times a second for the sky's next step, never taken there. Each
//! thing that comes up over Today is tried here by the draw list itself: if
//! waking is asked for, a second of it must change what is seen, so what
//! lies wholly under a solid fill doesn't count (the app switcher's stage).

use crate::switcher::tests::Plain;
use crate::tests::{drawn, shell};
use crate::*;

/// Today with rain falling, off the dock.
fn raining() -> Shell {
    let mut s = shell(true);
    s.use_programs(true);
    s.set_battery(Battery {
        mv: 3_800,
        docked: false,
        level: 64,
    });
    let mut wx = s.wx;
    wx.now.sky.wmo = 63;
    s.set_forecast(wx);
    s.preview_sky(true);
    s.tick(10_000);
    s.input(Input::Key(Key::Down));
    drawn(&mut s);
    s
}

/// The commands of `f` that can be seen: from the last solid fill over the
/// whole weather card on.
fn seen(f: &Frame) -> std::vec::Vec<&Cmd> {
    let all: std::vec::Vec<_> = f.cmds().collect();
    // (a kept color's alpha is a hair under solid)
    let hides = |c: &&Cmd| {
        matches!(c, Cmd::Fill { r, color }
            if color >> 24 >= 0xFC && r.intersect(&sky::AREA) == sky::AREA)
    };
    let from = all.iter().rposition(hides).unwrap_or(0);
    all[from..].to_vec()
}

fn list(f: &Frame) -> std::string::String {
    std::format!("{:?}", seen(f))
}

/// The runs of rain that can be seen in `f`.
fn rain_in(f: &Frame) -> usize {
    seen(f)
        .iter()
        .filter(|c| matches!(c, Cmd::Text { font, .. } if core::ptr::eq(*font, &sky::SKY)))
        .count()
}

/// The app switcher up over a rainy Today, one app open.
fn switcher_up(s: &mut Shell) {
    s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
    s.end_opening();
    s.go_today();
    s.end_opening();
    assert_eq!(s.open_switcher(), Action::Redraw);
}

/// The clock up by itself.
fn clock_up(s: &mut Shell) {
    s.tick(s.now + standby::IDLE_BATTERY_MS + 10);
    assert!(s.on_standby());
}

/// A second of the loop: the wakes asked for sooner than its own look, and
/// how many of its frames drew something else than the one before.
fn second(s: &mut Shell) -> (u32, u32) {
    let mut last = list(&drawn(s));
    let (mut woken, mut changed) = (0, 0);
    let end = s.now + 1_000;
    while s.now < end {
        let due = if s.animating() {
            Some(1)
        } else {
            s.sky_due_in(s.now)
        };
        woken += u32::from(due.is_some_and(|d| d < 50));
        s.tick(s.now + due.unwrap_or(50).min(50));
        if s.needs_frame() {
            let now = list(&drawn(s));
            changed += u32::from(now != last);
            last = now;
        }
    }
    (woken, changed)
}

#[test]
fn nothing_over_today_keeps_the_loop_awake_for_what_is_hidden() {
    let (woken, changed) = second(&mut raining());
    assert!(
        woken >= 29 && changed >= 29,
        "rain on Today itself: {woken} wakes, {changed} frames changed"
    );
    type Up = fn(&mut Shell);
    let over: [(&str, Up); 10] = [
        ("the standby clock", clock_up),
        ("the clock, the battery empty", |s| {
            s.set_battery(Battery {
                mv: 3_500,
                docked: false,
                level: 0,
            });
            s.tick(s.now + standby::EMPTY_LIT_MS);
            assert!(s.light_off());
        }),
        ("the PIN page", |s| s.lock_up(lock::Mode::New)),
        ("the PIN page under the clock", |s| {
            s.lock_up(lock::Mode::New);
            clock_up(s);
        }),
        ("a letter held as the clock came", |s| {
            s.kb_since = Some(s.now);
            s.enter_standby();
        }),
        ("Weather's page arriving as the clock came", |s| {
            s.open(Screen::Weather);
            s.anim = Some(s.now);
            s.enter_standby();
        }),
        ("Weather's settings", |s| s.open(Screen::WeatherSettings)),
        ("the app switcher", switcher_up),
        ("the shade", |s| s.set_shade(true)),
        ("the Start menu", |s| s.menu_open = true),
    ];
    let mut bad = std::vec::Vec::new();
    for (name, up) in over {
        let mut s = raining();
        up(&mut s);
        // (whatever brings it in is over)
        for _ in 0..100 {
            s.tick(s.now + 16);
            drawn(&mut s);
        }
        let (woken, changed) = second(&mut s);
        // half the wakes at least must show
        if woken > 2 * changed {
            bad.push(std::format!("{name}: {woken} wakes, {changed} seen"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("; "));
}

#[test]
fn whatever_leaves_today_the_first_frame_of_it_has_the_rain() {
    // The sky isn't drawn while it is held: the frame that uncovers the
    // card must have it, not one dry frame before it.
    type Do = fn(&mut Shell);
    let ways: [(&str, Do, Do); 8] = [
        ("the clock, a key", clock_up, |s| {
            s.input(Input::Key(Key::Down));
        }),
        ("the clock, a touch", clock_up, |s| {
            s.input(Input::PenDown { x: 20, y: 620 });
            s.input(Input::PenUp { x: 20, y: 620 });
        }),
        ("the clock, an alarm", clock_up, Shell::wake_for_alert),
        (
            "the PIN page",
            |s| s.lock_up(lock::Mode::New),
            |s| s.lock_done(""),
        ),
        ("the switcher, Home", switcher_up, |s| {
            s.input(Input::Key(Key::Home));
        }),
        ("the switcher, its last app closed", switcher_up, |s| {
            let (x, y) = (SOFT_RIGHT.x + 20, SOFT_RIGHT.y + 10);
            s.input(Input::PenDown { x, y });
            s.input(Input::PenUp { x, y });
        }),
        (
            "the switcher under the PIN page",
            |s| {
                switcher_up(s);
                s.lock_up(lock::Mode::New);
            },
            |s| s.lock_done(""),
        ),
        (
            "an app opened from the switcher, and left",
            |s| {
                switcher_up(s);
                drawn(s);
                s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
                s.end_opening();
            },
            |s| {
                s.go_today();
                s.end_opening();
            },
        ),
    ];
    for (name, up, away) in ways {
        let mut s = raining();
        up(&mut s);
        for _ in 0..100 {
            s.tick(s.now + 16);
            assert_eq!(rain_in(&drawn(&mut s)), 0, "{name}: hidden");
        }
        away(&mut s);
        let mut f = drawn(&mut s);
        // (a cover that takes a few frames to go: the first without it)
        for _ in 0..200 {
            if s.switcher().is_none() && s.lock.is_none() && !s.on_standby() {
                break;
            }
            assert_eq!(rain_in(&f), 0, "{name}: still hidden");
            s.tick(s.now + 16);
            f = drawn(&mut s);
        }
        assert!(rain_in(&f) >= 10, "{name}: {} runs of rain", rain_in(&f));
        // and what is drawn again takes them in
        for c in seen(&f) {
            if let Cmd::Text {
                x,
                baseline: y,
                font,
                ..
            } = *c
                && core::ptr::eq(font, &sky::SKY)
                && sky::AREA.contains_point(x, y)
            {
                assert!(
                    f.dirty().iter().any(|d| d.contains_point(x, y)),
                    "{name}: rain at {x}, {y} not drawn"
                );
            }
        }
    }
}

#[test]
fn today_drawn_ahead_behind_an_app_has_the_rain() {
    // The picture a closing app shows Today from.
    let mut s = raining();
    s.keep_today_list(std::vec![0; LIST_WORDS].leak());
    switcher_up(&mut s);
    drawn(&mut s);
    s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
    s.end_opening();
    // (the loop's next pass puts the switcher away; the picture is drawn
    // ahead a second after the last movement)
    s.tick(s.now + 1_000);
    assert!(s.switcher().is_none());
    drawn(&mut s);
    let mut f = Frame::new();
    assert!(s.today_ahead(&mut f).is_some(), "a list kept");
    assert!(rain_in(&f) >= 10, "{} runs of rain", rain_in(&f));
}

#[test]
fn a_movement_the_clock_cut_off_is_over_when_it_goes() {
    // A page arriving as the clock comes: after the waking key its first
    // frame is the page in its place.
    let at_rest = {
        let mut s = raining();
        s.open(Screen::Weather);
        s.settle();
        clock_up(&mut s);
        s.input(Input::Key(Key::Down));
        list(&drawn(&mut s))
    };
    let mut s = raining();
    s.open(Screen::Weather);
    s.anim = Some(s.now + standby::IDLE_BATTERY_MS);
    clock_up(&mut s);
    s.input(Input::Key(Key::Down));
    assert!(!s.animating());
    assert!(list(&drawn(&mut s)) == at_rest, "part of the way");
    // The switcher's cards coming in: on, and there within a step.
    let mut s = raining();
    switcher_up(&mut s);
    assert!(s.animating(), "the cards come in");
    s.enter_standby();
    assert!(!s.animating());
    s.tick(s.now + 5_000);
    s.input(Input::Key(Key::Down));
    s.tick(s.now + 16);
    s.tick(s.now + 16);
    assert!(s.switcher().is_some_and(|u| !u.moving()), "in their places");
}

/// An app that always moves, and counts what reaches it.
struct Busy(&'static core::cell::RefCell<std::vec::Vec<rp_app::Event>>);

impl rp_app::Program for Busy {
    fn title(&self) -> &'static str {
        "Busy"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "")
    }
    fn draw(&mut self, f: &mut Frame, _: &rp_app::Ctx) {
        f.push(Cmd::Fill {
            r: Rect::new(100, 200, 50, 50),
            color: 0xFF12_3456,
        });
    }
    fn event(&mut self, e: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
        self.0.borrow_mut().push(e);
        rp_app::Reply::Animate
    }
}

/// kit 21, the radio playing in Music off the dock. The clock is over an
/// open app, which goes on without drawing and is back at the first touch.
#[test]
fn the_clock_comes_over_an_open_app_and_a_touch_brings_it_back() {
    let got: &'static core::cell::RefCell<std::vec::Vec<rp_app::Event>> =
        std::boxed::Box::leak(std::boxed::Box::default());
    let mut s = raining();
    s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Busy(got))));
    s.end_opening();
    s.input(Input::Key(Key::Down));
    for _ in 0..10 {
        s.tick(s.now + 20);
        drawn(&mut s);
    }
    let before = list(&drawn(&mut s));
    let square = |f: &Frame| {
        seen(f)
            .iter()
            .any(|c| matches!(c, Cmd::Fill { color, .. } if *color == 0xFF12_3456))
    };
    assert!(square(&drawn(&mut s)), "the app's own square: {before}");

    clock_up(&mut s);
    let face = drawn(&mut s);
    assert!(!square(&face), "the clock, not the app: {}", list(&face));
    assert_eq!(s.backlight_level(), STANDBY_LIGHT);
    got.borrow_mut().clear();
    // ten seconds: ticked once a second, no frame, no wake asked for
    for _ in 0..200 {
        s.tick(s.now + 50);
        assert!(!s.needs_frame() && !s.animating() && s.on_standby());
        assert_eq!(s.sky_due_in(s.now), None);
    }
    let n = got.borrow().len();
    assert!((9..=11).contains(&n), "{n} ticks in 10 s");
    assert!(got.borrow().iter().all(|e| *e == rp_app::Event::Tick));

    // the first touch: the app as it was, and nothing of it reaches it
    got.borrow_mut().clear();
    assert_eq!(s.input(Input::PenDown { x: 120, y: 220 }), Action::Redraw);
    assert!(!s.on_standby() && s.needs_frame(), "as it lands");
    assert_eq!(s.input(Input::PenMove { x: 60, y: 300 }), Action::Nothing);
    assert_eq!(s.input(Input::PenUp { x: 60, y: 300 }), Action::Nothing);
    assert!(got.borrow().is_empty(), "the waking touch is no tap");
    assert!(list(&drawn(&mut s)) == before, "back as it was");
    // the next one is the app's again, and so is its clock
    s.input(Input::PenDown { x: 120, y: 220 });
    assert!(matches!(got.borrow()[..], [rp_app::Event::PenDown { .. }]));
    s.input(Input::PenUp { x: 120, y: 220 });
    got.borrow_mut().clear();
    for _ in 0..50 {
        s.tick(s.now + 20);
    }
    assert!(
        got.borrow().len() > 10,
        "{} ticks awake",
        got.borrow().len()
    );
}

/// The face agreed is the one there is, whatever lies under it: over an app
/// it is over Today's to the command, in both looks.
#[test]
fn the_clock_over_an_app_is_the_clock_over_today() {
    for light in [false, true] {
        let face = |app: bool| {
            let mut s = raining();
            s.set_look(if light {
                rp_weather::settings::Appearance::Light
            } else {
                rp_weather::settings::Appearance::Dark
            });
            // (an app in its own window, as on the X51v)
            s.use_backdrops(true);
            if app {
                s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
                s.end_opening();
                drawn(&mut s);
            }
            clock_up(&mut s);
            let f = drawn(&mut s);
            let all: std::vec::Vec<_> = f.cmds().collect();
            std::format!("{all:?}")
        };
        assert!(face(false) == face(true), "light look: {light}");
    }
}

/// The pick (2026-12-26): what plays on one quiet line, drawn again only
/// when it changes, gone when nothing plays.
#[test]
fn the_clock_names_what_plays_and_draws_it_only_as_it_changes() {
    let says = |f: &Frame, what: &[u8]| {
        f.cmds()
            .any(|c| matches!(c, Cmd::Text { text, .. } if f.text_of(*text) == what))
    };
    let fades = |f: &Frame| {
        f.cmds()
            .filter(|c| matches!(c, Cmd::HGradient { .. }))
            .count()
    };
    let mut s = raining();
    clock_up(&mut s);
    let bare = list(&drawn(&mut s));
    assert!(s.set_playing(b"Ferry Lane Jazz") && s.needs_frame());
    let f = drawn(&mut s);
    assert!(says(&f, b"Ferry Lane Jazz") && fades(&f) == 0);
    // (the line's own rows only, not the whole screen, wherever the minute
    // has them)
    assert!(
        f.dirty()
            .iter()
            .all(|d| d.y >= 454 && d.bottom() <= 530 && d.h <= 44)
    );
    for _ in 0..100 {
        assert!(!s.set_playing(b"Ferry Lane Jazz"));
        s.tick(s.now + 50);
        assert!(!s.needs_frame(), "the same name draws nothing");
    }
    // longer than the line: cut, and its end fades
    let long = [b'W'; 90];
    assert!(s.set_playing(&long));
    let f = drawn(&mut s);
    assert_eq!(fades(&f), 1);
    for c in f.cmds() {
        if let Cmd::Text { x, font, text, .. } = c {
            assert!(x + font.width(f.text_of(*text)) <= W, "off the screen");
        }
    }
    // nothing plays: the clock as agreed
    assert!(s.set_playing(b"") && s.needs_frame());
    assert!(list(&drawn(&mut s)) == bare);
}

/// A button that wakes the clock is only that, held and let go too, and so
/// is one let go under the clock or beside the touch that wakes it.
#[test]
fn what_follows_a_waking_button_or_touch_does_nothing() {
    let got: &'static core::cell::RefCell<std::vec::Vec<rp_app::Event>> =
        std::boxed::Box::leak(std::boxed::Box::default());
    let mut s = raining();
    s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Busy(got))));
    s.end_opening();
    clock_up(&mut s);
    assert_eq!(s.input(Input::Lifted(Key::Enter)), Action::Nothing);
    assert_eq!(s.input(Input::Held(Key::Enter)), Action::Nothing);
    assert!(s.on_standby(), "let go under the clock: it stays");
    got.borrow_mut().clear();
    s.input(Input::Key(Key::Enter));
    assert!(!s.on_standby());
    drawn(&mut s);
    assert_eq!(s.input(Input::Held(Key::Enter)), Action::Nothing);
    assert_eq!(s.input(Input::Lifted(Key::Enter)), Action::Nothing);
    clock_up(&mut s);
    s.input(Input::PenDown { x: 120, y: 220 });
    drawn(&mut s);
    assert_eq!(s.input(Input::Lifted(Key::Enter)), Action::Nothing);
    s.input(Input::PenUp { x: 120, y: 220 });
    assert!(got.borrow().iter().all(|e| *e == rp_app::Event::Tick));
    // the next press is the app's
    s.input(Input::Key(Key::Enter));
    assert!(got.borrow().iter().any(|e| *e != rp_app::Event::Tick));
}

/// (R659, approval to live weather that rests) About a minute with no touch
/// and no button: the rain slows to a stand, nothing asks for a frame, and
/// the next button starts it from the very picture it stood at.
#[test]
fn the_sky_rests_after_a_minute_and_goes_on_from_where_it_stood() {
    let mut s = raining();
    s.set_battery(Battery {
        mv: 4_100,
        docked: true,
        level: 99,
    });
    s.preview_sky(false);
    for _ in 0..6 {
        s.next_sky_test();
        if s.sky_now().wmo == 95 {
            break;
        }
    }
    s.input(Input::Key(Key::Up));
    let from = s.now;
    let rain = |s: &mut Shell| {
        let f = drawn(s);
        std::format!(
            "{:?}",
            f.cmds()
                .filter(|c| matches!(c, Cmd::Text { font, .. } if core::ptr::eq(*font, &sky::SKY)))
                .collect::<std::vec::Vec<_>>()
        )
    };
    let mut frames = [0u32; 3];
    let mut stood = std::string::String::new();
    while s.now.wrapping_sub(from) < 180_000 {
        let left = s.sky_due_in(s.now).unwrap_or(250);
        let now = s.now + left;
        if s.tick(now) == Action::Redraw {
            let k = match now - from {
                0..50_000 => 0,
                50_000..56_000 => 1,
                _ => 2,
            };
            frames[k] += 1;
            stood = rain(&mut s);
        }
    }
    assert!(frames[0] > 1_400 && frames[1] > 100, "{frames:?}");
    // (the page's own minute may draw it whole; the sky asks for none)
    assert!(frames[2] <= 3, "at rest: {frames:?}");
    assert_eq!(s.sky_due_in(s.now), None);
    assert_eq!(rain(&mut s), stood, "the picture it stands at");
    s.input(Input::Key(Key::Down));
    assert!(s.sky_due_in(s.now).is_some(), "a button starts it");
    let t = s.now + 33;
    s.tick(t);
    assert_eq!(rain(&mut s), stood, "from where it stood, no jump");
    for k in 2..60 {
        s.tick(t + 33 * k);
    }
    assert_ne!(rain(&mut s), stood);
}

/// (R659) Weather's settings, Sky left alone: Stops as it comes, the row's
/// tap and its key change it, it is kept, and set to Moves the rain goes on
/// while Today shows, with the battery's clock over it when it was.
#[test]
fn the_sky_keeps_moving_left_alone_only_when_chosen() {
    let row = |s: &Shell| {
        (0..s.rows())
            .find(|&k| {
                s.item(k)
                    .is_some_and(|(i, _)| i == super::weather_settings::Item::SkyRest)
            })
            .unwrap()
    };
    // the steps of the sky in the third minute left alone, docked
    let steps = |keeps: bool| {
        let mut s = raining();
        s.set_battery(Battery {
            mv: 4_100,
            docked: true,
            level: 99,
        });
        s.preview_sky(false);
        for _ in 0..6 {
            s.next_sky_test();
            if s.sky_now().wmo == 63 {
                break;
            }
        }
        assert!(!s.wset.sky_keeps, "it comes with Stops");
        s.wset.sky_keeps = keeps;
        s.input(Input::Key(Key::Up));
        let from = s.now;
        let mut n = 0;
        while s.now.wrapping_sub(from) < 180_000 {
            let now = s.now + s.sky_due_in(s.now).unwrap_or(250);
            if s.tick(now) == Action::Redraw {
                n += u32::from(now - from >= 120_000);
                drawn(&mut s);
            }
        }
        (n, s.sky_due_in(s.now).is_some())
    };
    let (rest, due) = steps(false);
    assert!(rest <= 3 && !due, "{rest} frames at rest");
    let (moves, due) = steps(true);
    assert!(moves > 1_500 && due, "{moves} frames in a minute");

    // on the battery the clock comes over it as it did, and it asks nothing
    let mut s = raining();
    s.preview_sky(false);
    s.next_sky_test();
    s.wset.sky_keeps = true;
    s.input(Input::Key(Key::Up));
    s.tick(s.now + standby::IDLE_BATTERY_MS - 1_000);
    assert!(!s.on_standby() && s.sky_due_in(s.now).is_some());
    clock_up(&mut s);
    assert_eq!(s.sky_due_in(s.now), None);

    // the row, by the pen and by the keys, with one to three places kept
    for places in 1..=3u8 {
        let mut s = shell(true);
        while s.wset.n_places < places {
            let mut p = s.wset.place();
            p.name = rp_weather::Name::new(["Second", "Third"][usize::from(s.wset.n_places) - 1]);
            assert!(s.wset.add_place(p));
        }
        s.open(Screen::WeatherSettings);
        let k = row(&s);
        let last = s.item(s.rows() - 1).unwrap().1;
        assert!(
            last.y + last.h <= H - 40,
            "{places}: past the bar: {last:?}"
        );
        let r = s.item(k).unwrap().1;
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        s.input(Input::PenDown { x, y });
        s.input(Input::PenUp { x, y });
        assert!(s.wset.sky_keeps, "{places}: tapped");
        let kept = rp_weather::store::encode(&s.wset);
        let back = rp_weather::store::decode(&kept, rp_weather::settings::Secret::NONE);
        assert!(back.sky_keeps, "kept across a restart");
        for _ in 0..40 {
            if s.focus == Some(Target::Row(k)) {
                break;
            }
            s.input(Input::Key(Key::Down));
        }
        assert_eq!(
            s.focus,
            Some(Target::Row(k)),
            "{places}: reached by the keys"
        );
        s.input(Input::Key(Key::Enter));
        assert!(!s.wset.sky_keeps, "{places}: by the key");
    }
}
