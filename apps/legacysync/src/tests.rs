//! The app driven as the D-pad and the stylus drive it, the OS's answers
//! made here.

extern crate std;

use super::*;
use rp_app::{Fonts, Look, Now, PanelArt, Shapes};
use rp_draw::{Font, Image};
use std::boxed::Box;
use std::string::String;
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

fn cx() -> Ctx<'static, 'static> {
    Ctx {
        fonts: &FONTS,
        look: &LOOK,
        now: Now {
            day: 20_800,
            minute: 700,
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

fn drawn(a: &mut LegacySync, cx: &Ctx) {
    a.draw(&mut Box::new(Frame::new()), cx);
}

fn on(stage: Stage) -> Synced {
    Synced {
        stage,
        sure: true,
        waiting: Some([0, 0, 2, 1]),
        at: Some((20_800, 641)),
        name: Text::of(b"DESKTOP-PC"),
        ..Synced::default()
    }
}

fn said(s: Synced) -> [String; 3] {
    let w = LegacySync::told(s).words(&cx());
    [w.live.get(), w.over, w.line.get()].map(|b| String::from_utf8(b.to_vec()).unwrap())
}

#[test]
fn it_asks_as_it_opens_and_when_the_os_says_so_never_by_itself() {
    let cx = cx();
    let mut a = LegacySync::new();
    drawn(&mut a, &cx);
    let q = a.card_ask().expect("asked as it opens");
    assert_eq!((q.what, q.arg.get()), (&b"CARDSYNC"[..], &b""[..]));
    assert!(a.card_ask().is_none(), "one at a time");
    let s = on(Stage::Dock);
    assert_eq!(a.net_answer(true, &s.record(), &cx), Reply::Redraw);
    for _ in 0..50 {
        drawn(&mut a, &cx);
        assert!(a.card_ask().is_none(), "drawn is not asked");
    }
    // the OS's word: once, and the same answer draws nothing
    assert_eq!(a.event(Event::Tick, &cx), Reply::Nothing);
    assert!(a.card_ask().is_some());
    assert_eq!(a.net_answer(true, &s.record(), &cx), Reply::Nothing);
    assert!(a.card_ask().is_none());
    // Sync on the right softkey, though a look was asked for already
    a.event(Event::Tick, &cx);
    a.event(Event::Key(Key::SoftRight), &cx);
    assert_eq!(a.card_ask().unwrap().arg.get(), b"go");
    // an answer refused or cut short changes nothing, and it can ask again
    assert_eq!(a.net_answer(false, b"", &cx), Reply::Nothing);
    assert_eq!(a.s, s);
    a.event(Event::Tick, &cx);
    assert!(a.card_ask().is_some());
    // kept warm and opened again
    assert!(a.reopen(0));
    assert!(a.card_ask().is_some());
}

#[test]
fn each_stage_says_the_one_part_that_is_missing() {
    let lost = said(on(Stage::Lost));
    assert_eq!(lost[0], "Your PC can't be found, 3 waiting");
    assert_eq!(lost[2], "3 changes kept, sent when it's back");
    assert_eq!(said(on(Stage::Radio))[1], "RADIO PLAYING");
    assert_eq!(
        said(on(Stage::NoNet))[2],
        "3 changes kept, sent once connected"
    );
    let one = Synced {
        waiting: Some([1, 0, 0, 0]),
        ..on(Stage::Lost)
    };
    assert_eq!(said(one)[2], "1 change kept, sent when it's back");
    // not met since the start: no number made up
    let unknown = Synced {
        waiting: None,
        ..on(Stage::Lost)
    };
    assert_eq!(said(unknown)[0], "Your PC can't be found");
    assert_eq!(said(unknown)[2], "Changes are kept, sent when it's back");
    assert_eq!(LegacySync::told(unknown).tile(0).0.get(), b"Kept");
    // an older LegacySync says no name
    let old = Synced {
        name: Text::EMPTY,
        waiting: Some([0; 4]),
        ..on(Stage::Home)
    };
    assert_eq!(said(old)[2], "Your PC has everything");
    // never "up to date" before the PC has it all
    let going = Synced { sure: false, ..old };
    assert_eq!(said(going)[0], "Syncing now");
    // a time from another day isn't said as today's
    let then = Synced {
        at: Some((20_799, 641)),
        ..old
    };
    assert_eq!(said(then)[0], "Up to date");
    assert_eq!(said(old)[0], "Up to date, synced 10:41 AM");
}

#[test]
fn the_d_pad_and_the_stylus_reach_everything() {
    let cx = cx();
    let mut a = LegacySync::told(on(Stage::Dock));
    drawn(&mut a, &cx);
    let all: Vec<_> = a.hits.each().collect();
    assert_eq!(all.len(), 6);
    let mut met = Vec::new();
    // down the page, each row walked across, and back up
    let across = [Key::Right, Key::Right, Key::Right, Key::Left, Key::Left];
    let walk = [Key::Down; 6].into_iter().chain([Key::Up; 6]);
    for k in walk.flat_map(|k| [k].into_iter().chain(across)) {
        a.event(Event::Key(k), &cx);
        drawn(&mut a, &cx);
        let r = a.focus.rect().expect("something is focused");
        let hit = all.iter().find(|h| h.0 == r).unwrap().1;
        if !met.contains(&hit) {
            met.push(hit);
        }
    }
    assert_eq!(met.len(), all.len(), "{met:?}");
    for (r, hit) in all {
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        let mut a = LegacySync::told(on(Stage::Dock));
        drawn(&mut a, &cx);
        a.event(Event::PenDown { x, y }, &cx);
        let got = a.event(Event::PenUp { x, y }, &cx);
        let want = match hit {
            Hit::More => Reply::Redraw,
            Hit::App(n) => Reply::Open(Place::App(n)),
            Hit::Music => Reply::Open(Place::App(system::MUSIC)),
        };
        assert_eq!(got, want, "{hit:?}");
        assert_eq!(a.menu.is_open(), hit == Hit::More);
    }
    assert_eq!(a.event(Event::Key(Key::SoftLeft), &cx), Reply::Close);
}

#[test]
fn its_setting_steps_and_back_returns_to_the_page() {
    let cx = cx();
    let mut a = LegacySync::told(on(Stage::Dock));
    a.show_settings();
    drawn(&mut a, &cx);
    a.event(Event::Key(Key::Down), &cx);
    a.event(Event::Key(Key::Enter), &cx);
    assert_eq!(a.prefs, [1]);
    assert_eq!(a.softkeys().1, "");
    assert_eq!(a.event(Event::Key(Key::SoftLeft), &cx), Reply::Redraw);
    assert!(a.page.is_none());
}

#[test]
fn every_picture_unpacks_whole() {
    for (k, (w, h)) in art::PIECES.into_iter().enumerate() {
        let mut px = std::vec![0xAAAA_AAAAu32; usize::from(w) * usize::from(h)];
        art::unpack(k, &mut px).expect("it unpacks");
        assert!(px.iter().any(|p| p >> 24 == 255), "piece {k} shows");
    }
}
