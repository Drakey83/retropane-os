//! R843: Bluetooth and Wi-Fi one tap away, designed again (the owner,
//! 2026-12-25, on the first three: "i don't like any of these, they are all
//! terrible layout, research better designs"). Those were rows of equal
//! dark keys with nothing drawn. Findings and reasons:
//! docs/design/wireless-quick.md.
//!
//! - **D, Tiles**: the two signal rings he picked for Wireless ("ring 1"),
//!   large; the ring switches, the tile opens its list; the headset under.
//! - **E, List**: one list hung from the bar's mark: devices, networks, one
//!   tap connects.
//! - **F, Map**: the X51v in the middle, a lit line to each thing it is
//!   connected to; a tap on one connects or drops it.
#![allow(
    clippy::too_many_lines,
    clippy::type_complexity,
    clippy::cast_precision_loss,
    clippy::many_single_char_names
)] // mock-up drawing: one sheet a function; pictures painted on the PC

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use rp_app::kit::{self, AMBER, DIM, DONE, FOCUS, TEXT, tint};
use rp_app::{Argb, Cmd, Ctx, Event, Frame, Program, Rect, Reply};
use rp_draw::Image;

use crate::app_frame_mockups::{App, Frame1};
use crate::sync_mockups::{Paint, axim, image};

/// The three layouts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// D: two tiles and the headset.
    Tiles,
    /// E: one list.
    List,
    /// F: the map.
    Map,
}

/// A sheet over an app's page (Calendar), as it opens anywhere.
pub struct Quick {
    layout: Layout,
    behind: Frame1,
}

impl Quick {
    /// `layout` over Calendar.
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            behind: Frame1::new(App::Calendar, false),
        }
    }
}

/// What a round picture shows.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Mark {
    WiFi,
    Rune,
    Headset,
    Pad,
    Pc,
}

/// The distance to a line from `a` to `b`.
fn seg(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - a.0 - dx * t).hypot(y - a.1 - dy * t)
}

/// The distance to a rounded box about `c`, half sizes `h`, corner `r`.
fn bx(x: f32, y: f32, c: (f32, f32), h: (f32, f32), r: f32) -> f32 {
    let dx = ((x - c.0).abs() - h.0 + r).max(0.0);
    let dy = ((y - c.1).abs() - h.1 + r).max(0.0);
    dx.hypot(dy) - r
}

/// `m`'s distance about the middle, in a well 80 across.
fn mark(m: Mark, x: f32, y: f32) -> f32 {
    match m {
        Mark::WiFi => {
            let (dx, dy) = (x, y - 12.0);
            let d = dx.hypot(dy);
            let mut best = d - 4.5;
            for r in [13.0f32, 24.0] {
                let e = r * 0.707;
                let a = if -dy >= dx.abs() {
                    (d - r).abs()
                } else {
                    (dx.abs() - e).hypot(dy + e)
                };
                best = best.min(a - 3.0);
            }
            best
        }
        Mark::Rune => {
            let p = [
                (-9., -9.),
                (9., 9.),
                (0., 18.),
                (0., -18.),
                (9., -9.),
                (-9., 9.),
            ];
            (0..5)
                .map(|k| seg(x, y, p[k], p[k + 1]))
                .fold(f32::MAX, f32::min)
                - 2.6
        }
        Mark::Headset => {
            let arc = if y <= 2.0 {
                (x.hypot(y - 2.0) - 17.0).abs() - 2.6
            } else {
                f32::MAX
            };
            arc.min(bx(x.abs(), y, (16.0, 8.0), (5.0, 9.0), 3.5))
        }
        Mark::Pad => {
            let body =
                bx(x, y, (0.0, 0.0), (17.0, 9.0), 8.0).min((x.abs() - 15.0).hypot(y - 6.0) - 8.0);
            let holes = seg(x, y, (-13.5, 0.), (-6.5, 0.))
                .min(seg(x, y, (-10., -3.5), (-10., 3.5)))
                .min((x - 10.0).hypot(y) - 1.5)
                - 1.4;
            body.max(-holes)
        }
        Mark::Pc => bx(x, y, (0.0, -4.0), (20.0, 13.0), 3.0)
            .max(-bx(x, y, (0.0, -4.0), (16.5, 9.5), 1.0))
            .min(bx(x, y, (0.0, 12.0), (3.0, 4.0), 0.5))
            .min(bx(x, y, (0.0, 17.0), (11.0, 2.0), 1.5)),
    }
}

/// The glass well `size` across: its ring lit to `pct`, `m` inside.
fn well(m: Mark, size: u16, pct: u8, on: bool, light: bool) -> &'static Image {
    type Kept = Mutex<HashMap<(Mark, u16, u8, bool, bool), &'static Image>>;
    static W: OnceLock<Kept> = OnceLock::new();
    let mut kept = W.get_or_init(Mutex::default).lock().expect("the wells");
    kept.entry((m, size, pct, on, light)).or_insert_with(|| {
        let (s, mid) = (f32::from(size) / 80.0, f32::from(size) / 2.0);
        let mut p = Paint::new(size.into(), size.into());
        let lit = if light {
            [0.08, 0.42, 0.72, 1.]
        } else {
            [0.5, 0.86, 1., 1.]
        };
        let off = if light {
            [0.2, 0.25, 0.3, 0.35]
        } else {
            [1., 1., 1., 0.3]
        };
        let r = |x: f32, y: f32| ((x - mid) / s).hypot((y - mid) / s);
        let glass = if light {
            [1., 1., 1., 0.45]
        } else {
            [0.6, 0.75, 0.9, 0.2]
        };
        p.shape(glass, |x, y| (r(x, y) - 39.0) * s);
        if on {
            // the glow of a thing in use
            for k in 0..4u8 {
                let c = [lit[0], lit[1], lit[2], 0.09];
                p.shape(c, |x, y| (r(x, y) - 14.0 - 6.0 * f32::from(k)) * s);
            }
        }
        p.shape(off, |x, y| ((r(x, y) - 36.5).abs() - 2.5) * s);
        let part = f32::from(pct) / 100.0;
        if pct > 0 {
            p.shape(lit, |x, y| {
                let t = ((x - mid).atan2(mid - y) / std::f32::consts::TAU).rem_euclid(1.0);
                let past = if t <= part { -9.0 } else { 9.0 };
                (((r(x, y) - 36.5).abs() - 2.5) * s).max(past)
            });
        }
        p.shape([1., 1., 1., if light { 0.5 } else { 0.18 }], |x, y| {
            let e = ((x - mid) / s / 1.7).hypot((y - mid) / s + 19.0) - 14.0;
            e * s
        });
        let ink = if on {
            lit
        } else {
            [off[0], off[1], off[2], 0.7]
        };
        p.shape(ink, |x, y| mark(m, (x - mid) / s, (y - mid) / s) * s);
        p.done()
    })
}

/// The sheet's glass, hung from the bar's mark at `at`.
fn sheet(f: &mut Frame, cx: &Ctx, r: Rect, at: u16) {
    // its soft shadow, then the glass dark enough for words over any page
    for k in 1..=5u16 {
        f.push(Cmd::Tint {
            r: Rect::new(r.x.saturating_sub(k), r.y, r.w + 2 * k, r.h + 2 * k),
            color: kit::keep(0x0C00_0000),
        });
    }
    f.push(Cmd::Fill {
        r: Rect::new(r.x + 3, r.y + 3, r.w - 6, r.h - 6),
        color: kit::alpha(kit::GLASS, 0xF4),
    });
    kit::panel(f, cx, r);
    for k in 0..8u16 {
        f.push(Cmd::Tint {
            r: Rect::new(at - k, r.y - 8 + k, 2 * k + 1, 1),
            color: kit::alpha(TEXT, 0xA0),
        });
    }
}

/// A switch: a glass track, the knob at its lit end.
fn switch(f: &mut Frame, cx: &Ctx, r: Rect, on: bool) {
    kit::key(
        f,
        cx,
        r,
        if on {
            kit::KeyState::On
        } else {
            kit::KeyState::Rest
        },
    );
    let k = Rect::new(
        if on { r.x + r.w - 27 } else { r.x + 3 },
        r.y + 3,
        24,
        r.h - 6,
    );
    kit::round_rect(f, cx, k, kit::keep(0xFFF4_F7FA));
}

fn line(f: &mut Frame, x: u16, y: u16, w: u16) {
    f.push(Cmd::Tint {
        r: Rect::new(x, y, w, 1),
        color: kit::alpha(TEXT, 0x30),
    });
}

/// A device's battery: the word and a small bar.
fn battery(f: &mut Frame, cx: &Ctx, x: u16, y: u16, pct: u16) {
    let word = format!("{pct}%");
    kit::text(f, x, y, cx.fonts.label, DIM, word.as_bytes());
    let w = cx.fonts.label.width(word.as_bytes());
    let t = Rect::new(x + w + 8, y - 8, 44, 6);
    f.push(Cmd::Tint {
        r: t,
        color: kit::alpha(TEXT, 0x38),
    });
    f.push(Cmd::Fill {
        r: Rect::new(t.x, t.y, t.w * pct / 100, t.h),
        color: DONE,
    });
}

/// D: a tile for each radio, the headset's card, the way to the pages.
fn tiles(f: &mut Frame, cx: &Ctx, light: bool) {
    let c = Rect::new(8, 46, 464, 350);
    sheet(f, cx, c, 274);
    let tw = (c.w - 24 - 8) / 2;
    let radios: [(Mark, u8, &[u8], &[u8], &[u8]); 2] = [
        (Mark::WiFi, 84, b"WI-FI", b"Home", b"Strong signal"),
        (Mark::Rune, 62, b"BLUETOOTH", b"A50", b"1 connected"),
    ];
    for (k, (m, pct, label, name, note)) in radios.into_iter().enumerate() {
        let t = Rect::new(c.x + 12 + k as u16 * (tw + 8), c.y + 12, tw, 196);
        kit::panel(f, cx, t);
        image(f, t.x + 12, t.y + 12, well(m, 96, pct, true, light));
        switch(f, cx, Rect::new(t.x + tw - 12 - 60, t.y + 14, 60, 32), true);
        kit::text(f, t.x + 14, t.y + 128, cx.fonts.label, tint::WEATHER, label);
        kit::fitted(f, t.x + 14, t.y + 158, cx.fonts.title, TEXT, name, tw - 40);
        kit::fitted(f, t.x + 14, t.y + 182, cx.fonts.label, DIM, note, tw - 40);
        chevron(f, t.x + tw - 26, t.y + 166);
    }
    let h = Rect::new(c.x + 12, c.y + 216, c.w - 24, 72);
    kit::panel(f, cx, h);
    image(
        f,
        h.x + 10,
        h.y + 8,
        well(Mark::Headset, 56, 0, true, light),
    );
    kit::text(f, h.x + 80, h.y + 32, cx.fonts.ui, TEXT, b"A50");
    battery(f, cx, h.x + 80, h.y + 55, 70);
    kit::gel(
        f,
        cx,
        Rect::new(h.x + h.w - 140, h.y + 16, 128, 40),
        b"DISCONNECT",
        false,
    );
    kit::gel(
        f,
        cx,
        Rect::new(c.x + 12, c.y + 298, c.w - 24, 40),
        b"ALL WIRELESS SETTINGS",
        false,
    );
}

/// A small mark that says "opens".
fn chevron(f: &mut Frame, x: u16, y: u16) {
    for k in 0..12u16 {
        let d = if k < 6 { k } else { 11 - k };
        f.push(Cmd::Tint {
            r: Rect::new(x + d, y - 6 + k, 3, 1),
            color: TEXT,
        });
    }
}

/// E: devices and networks in one list, one tap connects.
fn list(f: &mut Frame, cx: &Ctx, light: bool) {
    let c = Rect::new(72, 46, 400, 484);
    sheet(f, cx, c, 274);
    let (x, w) = (c.x + 14, c.w - 28);
    let head = |f: &mut Frame, y: u16, s: &[u8]| {
        kit::text(f, x, y + 27, cx.fonts.ui, TEXT, s);
        switch(f, cx, Rect::new(x + w - 60, y + 6, 60, 32), true);
    };
    let row = |f: &mut Frame,
               y: u16,
               m: Mark,
               on: bool,
               pct: u8,
               name: &[u8],
               note: &[u8],
               word: &[u8]| {
        let r = Rect::new(c.x + 6, y, c.w - 12, 58);
        if on {
            kit::key(f, cx, r, kit::KeyState::On);
        }
        // on the blue glow the dark look's white ring reads in both looks
        image(f, r.x + 8, y + 5, well(m, 48, pct, on, light && !on));
        kit::fitted(f, r.x + 68, y + 28, cx.fonts.ui, TEXT, name, 190);
        kit::fitted(
            f,
            r.x + 68,
            y + 48,
            cx.fonts.label,
            if on { TEXT } else { DIM },
            note,
            190,
        );
        let ww = cx.fonts.label.width(word);
        kit::text(
            f,
            r.x + r.w - 14 - ww,
            y + 35,
            cx.fonts.label,
            if on { TEXT } else { FOCUS },
            word,
        );
    };
    head(f, c.y + 8, b"Bluetooth");
    row(
        f,
        c.y + 52,
        Mark::Headset,
        true,
        0,
        b"A50",
        b"Headset, 70%",
        b"CONNECTED",
    );
    row(
        f,
        c.y + 114,
        Mark::Pad,
        false,
        0,
        b"PS4 controller",
        b"Not connected",
        b"CONNECT",
    );
    row(
        f,
        c.y + 172,
        Mark::Rune,
        false,
        0,
        b"New device",
        b"Look for one to pair",
        b"PAIR",
    );
    line(f, x, c.y + 238, w);
    head(f, c.y + 244, b"Wi-Fi");
    row(
        f,
        c.y + 288,
        Mark::WiFi,
        true,
        84,
        b"Home",
        b"Strong signal",
        b"CONNECTED",
    );
    row(
        f,
        c.y + 350,
        Mark::WiFi,
        false,
        48,
        b"Library-Guest",
        b"Open, saved",
        b"CONNECT",
    );
    line(f, x, c.y + 418, w);
    kit::gel(
        f,
        cx,
        Rect::new(x, c.y + 430, w, 40),
        b"ALL WIRELESS SETTINGS",
        false,
    );
}

/// F: the X51v in the middle and all it is, or could be, connected to.
fn map(f: &mut Frame, cx: &Ctx, light: bool) {
    let c = Rect::new(8, 46, 464, 408);
    sheet(f, cx, c, 274);
    let (mx, my) = (c.x + c.w / 2, c.y + 170);
    // each: its middle, mark, share of its ring, name, state, in use
    type Node = ((u16, u16), Mark, u8, &'static [u8], &'static [u8], bool);
    let nodes: [Node; 4] = [
        (
            (c.x + 76, c.y + 72),
            Mark::WiFi,
            84,
            b"Home",
            b"Wi-Fi, strong",
            true,
        ),
        (
            (c.x + c.w - 76, c.y + 72),
            Mark::Headset,
            70,
            b"A50",
            b"Headset, 70%",
            true,
        ),
        (
            (c.x + 76, c.y + 232),
            Mark::Pc,
            100,
            b"The dock",
            b"DESKTOP-PC",
            true,
        ),
        (
            (c.x + c.w - 76, c.y + 232),
            Mark::Pad,
            0,
            b"PS4 pad",
            b"Tap to connect",
            false,
        ),
    ];
    // the ways: out from the X51v's side, then up or down to the thing
    for (k, &((nx, ny), _, _, _, _, on)) in nodes.iter().enumerate() {
        let left = k % 2 == 0;
        let a = if left { nx + 40 } else { mx + 42 };
        let b = if left { mx - 42 } else { nx - 40 };
        let elbow = u16::midpoint(a, b);
        let ty = if ny < my { my - 34 } else { my + 30 };
        let (y0, y1) = (ny.min(ty), ny.max(ty));
        let (near, far) = if left {
            ((elbow, b), (a, elbow))
        } else {
            ((a, elbow), (elbow, b))
        };
        let parts = [
            Rect::new(far.0, ny, far.1 - far.0 + 2, 2),
            Rect::new(elbow, y0, 2, y1 - y0),
            Rect::new(near.0, ty, near.1 - near.0 + 2, 2),
        ];
        for r in parts {
            if on {
                for (d, al) in [(3u16, 0x28), (1, 0x60)] {
                    f.push(Cmd::Tint {
                        r: Rect::new(r.x - d, r.y - d, r.w + 2 * d, r.h + 2 * d),
                        color: kit::alpha(FOCUS, al),
                    });
                }
            }
            f.push(Cmd::Tint {
                r,
                color: if on { FOCUS } else { kit::alpha(TEXT, 0x50) },
            });
        }
    }
    image(f, mx - 42, my - 72, axim());
    for ((nx, ny), m, pct, name, note, on) in nodes {
        image(f, nx - 40, ny - 40, well(m, 80, pct, on, light));
        let r = Rect::new(nx - 72, 0, 144, 0);
        kit::centred(
            f,
            r,
            ny + 62,
            cx.fonts.ui,
            if on { TEXT } else { DIM },
            name,
        );
        kit::centred(
            f,
            r,
            ny + 82,
            cx.fonts.label,
            if on { DIM } else { AMBER },
            note,
        );
    }
    let y = c.y + 336;
    line(f, c.x + 14, y - 10, c.w - 28);
    kit::text(f, c.x + 16, y + 28, cx.fonts.ui, TEXT, b"Wi-Fi");
    switch(f, cx, Rect::new(c.x + 72, y + 6, 60, 32), true);
    kit::text(f, c.x + 150, y + 28, cx.fonts.ui, TEXT, b"Bluetooth");
    switch(f, cx, Rect::new(c.x + 242, y + 6, 60, 32), true);
    kit::gel(
        f,
        cx,
        Rect::new(c.x + c.w - 142, y + 2, 128, 40),
        b"SETTINGS",
        false,
    );
}

impl Program for Quick {
    fn title(&self) -> &'static str {
        "Calendar"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "New")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::CALENDAR)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.behind.draw(f, cx);
        let light = cx.look.light;
        match self.layout {
            Layout::Tiles => tiles(f, cx, light),
            Layout::List => list(f, cx, light),
            Layout::Map => map(f, cx, light),
        }
    }
    fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
        Reply::Nothing
    }
}
