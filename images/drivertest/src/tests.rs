//! The five parts driven as the user would, and as the user might get them
//! wrong.

extern crate std;

use super::*;
use rp_app::{Argb, Fonts, Image, Look, Now, PanelArt, Shapes, Text};
use std::boxed::Box;
use std::string::{String, ToString};
use std::vec::Vec;

static FONT: rp_app::Font = rp_app::Font {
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

struct Bench {
    t: Test,
    ms: u32,
    log: Vec<String>,
}

impl Bench {
    fn cx(ms: u32) -> Ctx<'static, 'static> {
        std::thread_local! {
            static KEPT: (&'static Shapes, &'static core::cell::RefCell<Text<64>>) = (
                Box::leak(Box::new(Shapes::new())),
                Box::leak(Box::new(core::cell::RefCell::new(Text::EMPTY))),
            );
        }
        let (shapes, clip) = KEPT.with(|k| *k);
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
            shapes,
            clip,
            pim: None,
            ms,
            levels: None,
            motion: rp_app::system::Motion::Full,
        }
    }
    fn give(&mut self, e: Event) -> Reply {
        let cx = Self::cx(self.ms);
        let r = self.t.event(e, &cx);
        // (nothing asked to be drawn: the page is as it was)
        if r != Reply::Wait {
            let mut f = Box::new(Frame::new());
            self.t.draw(&mut f, &cx);
        }
        // (after a tick too, as the drivers' test build does)
        {
            let mut b = [0; 96];
            let n = self.t.log(&mut b);
            if n > 0 {
                self.log.push(String::from_utf8_lossy(&b[..n]).to_string());
            }
        }
        r
    }
    fn down(&mut self, x: i32, y: i32) {
        self.give(Event::PenDown {
            x: x as u16,
            y: y as u16,
        });
    }
    fn go(&mut self, x: i32, y: i32) {
        self.give(Event::PenMove {
            x: x as u16,
            y: y as u16,
        });
    }
    fn up(&mut self) -> Reply {
        self.give(Event::PenUp { x: 0, y: 0 })
    }
    fn tap(&mut self) -> Reply {
        self.down(240, 550);
        self.wait(60);
        self.up()
    }
    fn wait(&mut self, ms: u32) {
        for _ in 0..ms / 30 {
            self.ms += 30;
            self.give(Event::Tick);
        }
    }
    fn at(part: usize) -> Self {
        let mut b = Self {
            t: Test::new(),
            ms: 1000,
            log: Vec::new(),
        };
        b.t.part = part;
        b.t.at = At::Ready;
        b.tap();
        assert_eq!(b.t.at, At::Run);
        b
    }
    fn said(&mut self, what: &str) -> bool {
        // the lines still waiting come with the next events
        for _ in 0..3 {
            self.give(Event::Done);
        }
        self.log.iter().any(|l| l.starts_with(what))
    }
    fn answer(&mut self, body: &[u8]) {
        let ms = self.ms;
        let cx = Self::cx(ms);
        let _ = self.t.net_answer(true, body, &cx);
    }
    fn press(&mut self, n: u32, every: u32) {
        for _ in 0..n {
            self.wait(every);
            self.give(Event::Key(Key::Enter));
        }
        self.wait(900);
    }
}

#[test]
fn the_whole_test_runs_from_the_list_to_the_end() {
    // (the light told as it opens, as the program's own start does)
    let mut b = Bench {
        t: Test::with_light(60),
        ms: 1000,
        log: Vec::new(),
    };
    // nobody touches it: the sounds, then every level of the light, the back
    b.give(Event::Tick);
    b.t.battery = true;
    b.wait(START_MS + 60);
    assert_eq!(b.t.at, At::Sounds);
    let (mut tones, mut levels) = (Vec::new(), Vec::new());
    for _ in 0..(FIRSTS * QUIET_MS + (NEXTS + 1) * NEXT_MS + LONG_MS + 101 * (LIGHT_MS + 30)) / 30 {
        b.wait(30);
        if b.t.sound().is_some() {
            tones.push(b.ms);
        }
        if let Some(Change::LightLevel(l)) = b.t.change() {
            levels.push(l);
        }
    }
    let apart: Vec<u32> = tones.windows(2).map(|w| w[1] - w[0]).collect();
    // (the long one the last)
    assert_eq!(apart.len(), 8);
    assert!(apart[..2].iter().all(|&a| a >= QUIET_MS), "{apart:?}");
    assert!(apart[3..].iter().all(|&a| a < 800), "{apart:?}");
    assert_eq!((levels.len(), levels[0], levels[98]), (100, 100, 2));
    assert_eq!(levels[99], 60, "his own back");
    // each card's rounds, one asked at a time; one never answered is passed
    assert_eq!(b.t.at, At::Cards);
    let mut asked = Vec::new();
    while b.t.at == At::Cards {
        b.wait(30);
        if let Some(a) = b.t.card_ask() {
            asked.push(a.arg.get().to_vec());
            b.wait(3_000);
            assert!(b.t.card_ask().is_none(), "one at a time");
            if asked.len() != 5 {
                b.answer(b"k");
            }
        }
        assert!(b.ms < 400_000);
    }
    assert_eq!(asked, ROUNDS);
    assert!(b.said("round 5 never answered"), "{:?}", b.log);
    // Wi-Fi's part: begun once, then asked until the OS says it is over
    assert_eq!(b.t.at, At::Air);
    let mut asked = 0;
    while b.t.at == At::Air {
        b.wait(500);
        if let Some(a) = b.t.card_ask() {
            asked += 1;
            assert_eq!(a.arg.get().starts_with(b"bench wifi go"), asked == 1);
            if asked == 5 {
                b.answer(b"k");
            }
        }
        assert!(asked <= 5);
    }
    assert!(b.said("wi-fi done"), "{:?}", b.log);
    // the battery's run: both radios off, one ask, then not a tick wanted
    // until its answer
    assert_eq!(b.t.at, At::Draws);
    b.wait(60_000);
    assert!(b.t.radio_ask().is_none(), "not before his tap");
    b.tap();
    let mut asks = Vec::new();
    for _ in 0..300 {
        b.wait(30);
        asks.extend(b.t.radio_ask());
    }
    assert_eq!(asks, [Ask::WifiPower(false), Ask::Power(false)]);
    let ask = b.t.card_ask().expect("the battery's run asked");
    assert_eq!(
        (ask.what, ask.arg.get()),
        (&b"CARDFILE"[..], &b"bench draw"[..])
    );
    assert!(b.t.card_ask().is_none());
    assert_eq!(b.give(Event::Tick), Reply::Nothing);
    b.wait(720_000);
    assert_eq!(b.t.at, At::Draws);
    b.answer(b"k");
    b.wait(30);
    assert_eq!(b.t.at, At::Radio);
    // Wi-Fi off, then Bluetooth off, on, off
    let mut asks = Vec::new();
    for _ in 0..(3 * RADIO_MS + JOIN_MS + 14_000) / 30 {
        b.wait(30);
        asks.extend(b.t.radio_ask());
    }
    assert_eq!(
        asks,
        [
            Ask::WifiPower(false),
            Ask::Power(true),
            Ask::Power(false),
            Ask::Power(true),
            Ask::Power(false),
            Ask::WifiPower(true)
        ]
    );
    assert_eq!((b.t.at, b.t.part), (At::Ready, 0));
    b.tap();
    for k in 0..10 {
        let (x, y) = AT[k % 5];
        b.wait(600);
        b.down(x + 3, y);
        b.go(x + 3, y + 4);
        b.wait(300);
        b.up();
    }
    assert_eq!((b.t.at, b.t.part), (At::Ready, 1));
    assert!(
        b.said("BENCH touch_miss 5 px (most 5 of 10)"),
        "{:?}",
        b.log
    );
    b.tap();
    for &(x, y) in &AT[..3] {
        b.wait(600);
        b.down(x, y);
        b.wait(2_000);
        b.go(x + 2, y);
        b.wait(3_400);
        assert_eq!(b.t.at, At::Lift);
        b.up();
    }
    assert_eq!((b.t.at, b.t.part), (At::Ready, 2));
    assert!(b.said("BENCH touch_wander 2 px"), "{:?}", b.log);
    b.tap();
    b.down(240, 300);
    for i in 0..800 {
        b.ms += 5;
        b.go(140 + (i % 100) * 2, 300);
    }
    assert_eq!(b.t.at, At::Lift);
    b.up();
    assert_eq!((b.t.at, b.t.part), (At::Ready, 3));
    assert!(b.said("BENCH touch_rate 200 per second"), "{:?}", b.log);
    b.tap();
    b.press(20, 900);
    b.tap();
    b.press(40, 150);
    assert_eq!((b.t.at, b.t.part), (At::Ready, 5));
    assert!(
        b.said("button_fast program 40, other keys 0"),
        "{:?}",
        b.log
    );
    // Hold: nothing reaches it, then two that did
    b.tap();
    b.wait(3_000);
    b.tap();
    assert!(b.said("BENCH hold_presses 0"), "{:?}", b.log);
    b.tap();
    b.wait(WIRELESS * WIRELESS_MS + 60);
    assert_eq!((b.t.at, b.t.part), (At::Ready, 7));
    b.tap();
    b.wait(DOCKS * DOCK_MS + 60);
    // the film by its row among the card's
    assert_eq!(b.t.at, At::Film);
    assert!(b.t.card_ask().is_some());
    b.answer(b"3 0 1\n2|+|60|320|240|25|Trip\n0|-|?|clip-mute\n1|-|30|320|240|30|clip");
    let mut last = Reply::Nothing;
    for _ in 0..FILM_MS / 30 + 5 {
        b.ms += 30;
        let r = b.give(Event::Tick);
        if matches!(r, Reply::Open(_)) {
            last = r;
        }
    }
    assert_eq!(last, Reply::Open(Place::Film(2)));
    assert_eq!((b.t.at, b.tap()), (At::Done, Reply::Close));
}

/// Any part begins from the first page, and one nobody comes to is left out.
#[test]
fn a_rerun_begins_anywhere_and_never_waits_for_ever() {
    for (k, name) in BEGIN.iter().enumerate() {
        let mut b = Bench {
            t: Test::new(),
            ms: 1000,
            log: Vec::new(),
        };
        b.give(Event::Tick);
        let r = place(k);
        b.down(i32::from(r.x) + 40, i32::from(r.y) + 20);
        b.up();
        assert_ne!(b.t.at, At::Intro, "{name}");
        assert!(b.said(&std::format!("begun at {name}")));
        if (6..14).contains(&k) {
            assert_eq!((b.t.at, b.t.part), (At::Ready, k - 6));
        }
        // nobody there: to the end by itself, the light back
        b.wait(3_700_000 + ORDERS as u32 * round_ms(CARDS + 1));
        assert_eq!(b.t.at, At::Done, "{name}");
    }
}

/// The visit's build: the battery's run never asked for, the radios off, then
/// their own readings.
#[test]
fn the_visits_build_goes_past_the_battery_run() {
    let mut b = Bench {
        t: Test::new(),
        ms: 1000,
        log: Vec::new(),
    };
    b.t.battery = false;
    b.give(Event::Tick);
    let r = place(4);
    b.down(i32::from(r.x) + 40, i32::from(r.y) + 20);
    b.up();
    assert_eq!(b.t.at, At::Draws);
    b.wait(3_000);
    assert!(b.t.radio_ask().is_none(), "not before his tap");
    b.tap();
    let mut asks = Vec::new();
    while b.t.at == At::Draws {
        b.wait(30);
        asks.extend(b.t.radio_ask());
        assert!(b.t.card_ask().is_none(), "the battery's run isn't built in");
        assert!(b.ms < 60_000);
    }
    assert_eq!(asks, [Ask::WifiPower(false), Ask::Power(false)]);
    assert_eq!(b.t.at, At::Radio);
    assert!(b.said("no battery run in this build"));
}

#[test]
fn a_part_that_can_t_be_judged_says_why_and_is_offered_again() {
    let why = |b: &Bench| match b.t.at {
        At::NotQuite(w) => w,
        a => panic!("{a:?}"),
    };
    // a cross far from its mark
    let mut b = Bench::at(0);
    for k in 0..10 {
        let (x, y) = AT[k % 5];
        b.down(if k == 4 { 20 } else { x }, y);
        b.wait(300);
        b.up();
    }
    // (the fifth cross is the middle one)
    assert_eq!(why(&b), "Some presses were away from the cross.");
    assert!(!b.said("BENCH"));
    b.down(100, 550);
    b.up();
    assert_eq!((b.t.at, b.t.part, b.t.tries), (At::Ready, 0, 2));
    // nobody there
    let mut b = Bench::at(0);
    b.wait(21_000);
    assert_eq!(why(&b), "Not every cross was pressed.");
    b.down(300, 550);
    b.up();
    assert_eq!((b.t.at, b.t.part), (At::Ready, 1));
    // holds lifted too early, six times
    let mut b = Bench::at(1);
    for _ in 0..6 {
        b.down(48, 64);
        b.wait(1_000);
        b.up();
    }
    assert_eq!(why(&b), "The stylus lifted too early.");
    // a drag: small, stopped, lifted
    for (wide, stop, lift, said) in [
        (10, false, false, "The circles were very small."),
        (100, true, false, "The stylus stopped on the way."),
        (100, false, true, "The stylus lifted."),
    ] {
        let mut b = Bench::at(2);
        b.down(240, 300);
        for i in 0..800 {
            b.ms += if stop && i == 300 { 200 } else { 5 };
            b.go(140 + (i % 10) * wide / 5, 300);
            if lift && i == 300 {
                break;
            }
        }
        b.up();
        assert_eq!(why(&b), said);
        assert!(!b.said("BENCH"));
    }
    // too few presses, too many, two buttons
    let mut b = Bench::at(3);
    b.press(5, 900);
    b.wait(21_000);
    assert_eq!(why(&b), "There were too few presses.");
    let mut b = Bench::at(4);
    b.press(51, 150);
    assert_eq!(why(&b), "There were too many presses.");
    let mut b = Bench::at(4);
    b.give(Event::Key(Key::Left));
    b.press(40, 150);
    assert_eq!(why(&b), "More than one button was pressed.");
}

/// Every word of `rp-wmredo`'s five parts is in this one too: the owner does
/// the same thing on both systems.
#[test]
fn the_words_are_windows_mobile_s() {
    // (C's strings go on over a line's end: the pieces joined)
    let mut c = String::new();
    let mut open = false;
    for l in include_str!("../../../tools/wmbench/rp-wmdrivers.c").lines() {
        let l = l.trim();
        let l = l.strip_prefix("L\"").filter(|_| open).unwrap_or(l);
        open = l.ends_with('"');
        c.push_str(l.strip_suffix('"').unwrap_or(l));
    }
    for p in &PARTS[..5] {
        assert!(c.contains(p.head), "{}", p.head);
        for w in p.what {
            assert!(c.contains(w), "{w}");
        }
    }
}

/// The bus timings not yet run in the OS are asked for by their own key
/// alone, and nothing follows them.
#[test]
fn the_new_speeds_run_only_when_tapped() {
    assert!(EXTRA.iter().all(|e| !ROUNDS.contains(e)));
    let mut b = Bench {
        t: Test::new(),
        ms: 1000,
        log: Vec::new(),
    };
    b.give(Event::Tick);
    let r = place(15);
    b.down(i32::from(r.x) + 40, i32::from(r.y) + 20);
    b.up();
    let mut asked = Vec::new();
    while b.t.at == At::Cards {
        b.wait(30);
        if let Some(a) = b.t.card_ask() {
            asked.push(a.arg.get().to_vec());
            b.answer(b"k");
        }
        assert!(b.ms < 60_000);
    }
    assert_eq!(asked, EXTRA);
    assert_eq!(b.t.at, At::Done);
}

/// Every key of the first page above the bar at the foot (its last row lay
/// under it: found in the emulator, 2026-12-28).
#[test]
fn the_first_pages_keys_all_show() {
    for (k, key) in BEGIN.iter().enumerate() {
        let r = place(k);
        assert!(r.y + r.h <= H - 40 && r.y >= 210, "{key}");
    }
}
