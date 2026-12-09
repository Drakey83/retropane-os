//! Wireless driven as the D-pad and the stylus drive it (the owner's rule
//! of 2026-12-03: every screen by both), in both layouts.

extern crate std;

use super::*;
use rp_app::{Fonts, Look, Now, PanelArt, Shapes, Text};
use rp_draw::{Font, Image};
use std::boxed::Box;
use std::vec::Vec;

static FONT: Font = Font {
    line: 20,
    ascent: 16,
    first: 32,
    glyphs: &[],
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
};

fn ctx() -> Ctx<'static> {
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
    }
}

fn draw(w: &mut Wireless) {
    let mut f = Box::new(Frame::new());
    w.draw(&mut f, &ctx());
}

fn tap_hit(w: &mut Wireless, h: Hit) -> Reply {
    draw(w);
    if w.hits.find(h).is_none() {
        let r = w.nav.find(h).expect("on the page");
        w.list.scroll.set(i32::from(r.y) - 40);
        draw(w);
    }
    let r = w.hits.find(h).expect("drawn");
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    let cx = ctx();
    w.event(Event::PenDown { x, y }, &cx);
    w.event(Event::PenUp { x, y }, &cx)
}

/// Every target the D-pad reaches walking the page.
fn walk(w: &mut Wireless) -> Vec<Hit> {
    draw(w);
    let mut seen = Vec::new();
    for _ in 0..40 {
        for k in [Key::Down, Key::Right, Key::Left] {
            // layout B's left and right change the page: walk it by up
            // and down only
            if w.layout == Layout::Tabs && k != Key::Down {
                continue;
            }
            w.event(Event::Key(k), &ctx());
            draw(w);
            if let Some(p) = w.focus.point()
                && let Some(h) = w.nav.at(p.0, p.1)
                && !seen.contains(&h)
            {
                assert!(w.hits.find(h).is_some(), "{h:?} focused off screen");
                seen.push(h);
            }
        }
    }
    seen
}

fn every_target(w: &Wireless, radios: &[Radio]) -> Vec<Hit> {
    let mut all = Vec::new();
    for r in radios {
        all.push(Hit::Switch(*r));
        match r {
            Radio::WiFi => {
                all.push(Hit::Dock);
                for (i, n) in w.nets.iter().enumerate() {
                    if n.is_some() {
                        all.push(Hit::Net(i as u8));
                    }
                }
            }
            Radio::Bluetooth => {
                all.push(Hit::Pair);
                for (i, d) in w.devs.iter().enumerate() {
                    if d.is_some() {
                        all.push(Hit::Dev(i as u8));
                    }
                }
            }
        }
    }
    all
}

#[test]
fn every_row_on_one_page_is_reached_by_the_d_pad() {
    let mut w = Wireless::sample(Layout::OnePage);
    let seen = walk(&mut w);
    for h in every_target(&w, &[Radio::WiFi, Radio::Bluetooth]) {
        assert!(seen.contains(&h), "{h:?} out of the D-pad's reach");
    }
}

#[test]
fn every_row_of_each_tab_is_reached_by_the_d_pad_and_left_right_change_tab() {
    let mut w = Wireless::sample(Layout::Tabs);
    let seen = walk(&mut w);
    for h in every_target(&w, &[Radio::WiFi]) {
        assert!(seen.contains(&h), "Wi-Fi: {h:?} out of reach");
    }
    w.event(Event::Key(Key::Right), &ctx());
    assert_eq!(w.tab, Radio::Bluetooth);
    let seen = walk(&mut w);
    for h in every_target(&w, &[Radio::Bluetooth]) {
        assert!(seen.contains(&h), "Bluetooth: {h:?} out of reach");
    }
    w.event(Event::Key(Key::Left), &ctx());
    assert_eq!(w.tab, Radio::WiFi);
}

#[test]
fn every_row_is_reached_by_the_stylus_and_the_switches_work() {
    let mut w = Wireless::sample(Layout::OnePage);
    for h in every_target(&w, &[Radio::WiFi, Radio::Bluetooth]) {
        assert_eq!(tap_hit(&mut w, h), Reply::Redraw, "{h:?}");
        // the radios back on for the next row
        w.wifi = true;
        w.bt = true;
    }
    let mut w = Wireless::sample(Layout::OnePage);
    tap_hit(&mut w, Hit::Switch(Radio::WiFi));
    assert!(!w.wifi);
    draw(&mut w);
    assert!(w.nav.find(Hit::Net(0)).is_none(), "no networks while off");
    let mut b = Wireless::sample(Layout::Tabs);
    tap_hit(&mut b, Hit::Chip(Radio::Bluetooth));
    assert_eq!(b.tab, Radio::Bluetooth);
    assert_eq!(b.softkeys(), ("Find", "Done"));
}

#[test]
fn a_network_tapped_opens_its_details_and_again_closes_them() {
    let mut w = Wireless::sample(Layout::OnePage);
    w.open = None;
    tap_hit(&mut w, Hit::Net(4));
    assert_eq!(w.open, Some(4));
    tap_hit(&mut w, Hit::Net(4));
    assert_eq!(w.open, None);
}

#[test]
fn the_joined_and_saved_networks_come_first_then_by_signal() {
    let mut w = Wireless::sample(Layout::OnePage);
    w.open = None;
    draw(&mut w);
    let mut ys: Vec<(u16, u8)> = (0..NETS as u8)
        .filter_map(|i| w.nav.find(Hit::Net(i)).map(|r| (r.y, i)))
        .collect();
    ys.sort_unstable();
    let order: Vec<u8> = ys.iter().map(|x| x.1).collect();
    // Home (joined), Office (saved), then 3 bars (Neighbors, Fast-5G),
    // 2 (Cafe), 1 (Old router)
    assert_eq!(order, [0, 2, 1, 4, 3, 5]);
}

#[test]
fn the_right_softkey_closes() {
    let mut w = Wireless::sample(Layout::OnePage);
    assert_eq!(w.event(Event::Key(Key::SoftRight), &ctx()), Reply::Close);
}
