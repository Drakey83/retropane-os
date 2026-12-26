//! R476: a day's own page in Weather (weather-flows.md: "a day's row opens
//! that day (its hours, sunrise and sunset)", "A day opens its hours"),
//! three ways for the owner's pick. Drawn for `cargo xtask ui-preview` with
//! the kit's own parts and the Weather app's own pictures, so each is what
//! the X51v draws (the band, glass cards, the foot tabs, 40 px row icons,
//! fills for the graph). Concepts; nothing ships from this file.
//!
//! Iterate, don't imitate (rule 0):
//! - **Windows Mobile 5**: no weather program; HTC's and SPB's later ones
//!   opened a day as a pop-up of its high, low and words, no hours.
//! - **iOS 17 Weather**: a day opens a sheet with a week strip of day
//!   chips across its top (swipe between days), the day's condition and
//!   range, a temperature chart with an icon an hour above it, a menu for
//!   other measures (rain, wind, UV), and a written summary.
//! - **Android (Pixel Weather)**: the day's row opens in place in the
//!   list, its hours below it; no new screen.
//! - **Ours**: each option is the forecast the X51v already holds, drawn
//!   with parts it already draws; the hours come as three-hourly steps for
//!   days past tomorrow (the source's hourly data, kept at 8 a day: 80
//!   readings for 10 days, ~1 KB, where 240 hourly ones would be 3 KB), so
//!   no day page waits on the network. Every option is moved through by
//!   the D-pad (left and right a day, up and down the page) as by the
//!   stylus (a tap on a chip or a row), and Back returns to 10 Day.

use std::collections::HashMap;

use rp_app::kit::{self, DIM, TEXT, tint};
use rp_app::{Argb, Cmd, Ctx, Frame, MARGIN, Pic, Program, Rect, WIDE};

/// The three ways.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// A: a week strip over the day, its hours as one graph.
    Strip,
    /// B: the day as a stack: its hours as tiles, its measures as stats.
    Tiles,
    /// C: no new screen: the day's row opens in place in 10 Day.
    InPlace,
}

/// One concept screen.
pub struct DayPage {
    /// The way shown.
    pub way: Way,
    /// The Weather app's pictures, lent by the shell: the day's card-size
    /// one and the row-size ones by icon id.
    pub card: Option<Pic>,
    pub rows: HashMap<u8, Option<Pic>>,
}

impl DayPage {
    #[must_use]
    pub fn new(way: Way) -> Self {
        Self {
            way,
            card: None,
            rows: HashMap::new(),
        }
    }
}

/// The icon ids the sample uses (rp_weather::Icon's numbering).
pub const ICONS: [u8; 6] = [3, 5, 6, 9, 10, 13];

/// The sample day: Thursday, rain in the afternoon (degrees F).
const HI: i16 = 61;
const LO: i16 = 48;
/// Its 24 hours from midnight: temperature, chance of rain (%).
const HOURS: [(i16, u8); 24] = [
    (50, 5),
    (49, 5),
    (49, 5),
    (48, 5),
    (48, 10),
    (48, 10),
    (49, 10),
    (50, 15),
    (52, 15),
    (55, 20),
    (57, 30),
    (59, 45),
    (60, 60),
    (61, 75),
    (60, 80),
    (59, 80),
    (57, 70),
    (55, 55),
    (54, 40),
    (53, 30),
    (52, 20),
    (51, 15),
    (50, 10),
    (50, 10),
];
/// Three-hourly steps from 6 AM: label, icon, temperature.
const STEPS: [(&[u8], u8, &[u8]); 8] = [
    (b"6 AM", 6, b"49\x7F"),
    (b"9 AM", 5, b"55\x7F"),
    (b"Noon", 9, b"60\x7F"),
    (b"3 PM", 10, b"60\x7F"),
    (b"6 PM", 9, b"54\x7F"),
    (b"9 PM", 6, b"51\x7F"),
    (b"12 AM", 13, b"50\x7F"),
    (b"3 AM", 6, b"48\x7F"),
];
/// 10 Day's rows around it: name, icon, low, high.
const DAYS: [(&[u8], u8, i16, i16); 4] = [
    (b"Today", 3, 47, 58),
    (b"Thu", 10, LO, HI),
    (b"Fri", 9, 46, 55),
    (b"Sat", 5, 44, 57),
];
/// The week's range (10 Day's shared scale).
const RANGE: (i16, i16) = (40, 66);

/// Under the band, and above the foot tabs.
const TOP: u16 = kit::CONTENT.y;
const END: u16 = kit::CONTENT.y + kit::CONTENT.h;

fn hairline(f: &mut Frame, x: u16, y: u16, w: u16) {
    f.push(Cmd::Tint {
        r: Rect::new(x, y, w, 1),
        color: kit::alpha(TEXT, 0x28),
    });
}

impl DayPage {
    fn pic(f: &mut Frame, pic: Option<Pic>, x: u16, y: u16) {
        if let Some(pic) = pic {
            f.push(Cmd::Pic {
                x,
                y: y as i16,
                pic,
            });
        }
    }

    fn row(&self, id: u8) -> Option<Pic> {
        self.rows.get(&id).copied().flatten()
    }

    /// The day's card: its name, the range, the words, the sun.
    fn day_card(&self, f: &mut Frame, cx: &Ctx, r: Rect, c: Argb) {
        kit::card(f, cx, r, b"THURSDAY, DECEMBER 10", c);
        Self::pic(f, self.card, r.x + r.w - 82, r.y + 30);
        kit::text(
            f,
            r.x + 16,
            r.y + 66,
            cx.fonts.title,
            TEXT,
            b"High 61\xC2\xB0  Low 48\xC2\xB0",
        );
        kit::text(
            f,
            r.x + 16,
            r.y + 94,
            cx.fonts.ui,
            TEXT,
            b"Rain from noon to 5 PM",
        );
        kit::text(
            f,
            r.x + 16,
            r.y + 120,
            cx.fonts.ui,
            DIM,
            b"Sunrise 7:51 AM  Sunset 4:19 PM",
        );
    }

    /// A: the strip of days, the day, its hours as one graph, the rest as
    /// a grouped list.
    fn strip(&self, f: &mut Frame, cx: &Ctx, c: Argb) {
        kit::chips(
            f,
            cx,
            Rect::new(MARGIN, TOP, WIDE, 40),
            &[b"Wed", b"Thu", b"Fri", b"Sat", b"Sun"],
            1,
            c,
        );
        let day = Rect::new(MARGIN, TOP + 48, WIDE, 134);
        self.day_card(f, cx, day, c);
        // The hours: temperature as a line over rain as bars, midnight to
        // midnight; the hour's icons every six hours above.
        let g = Rect::new(MARGIN, day.y + day.h + 8, WIDE, 168);
        kit::card(f, cx, g, b"HOURS", c);
        let (x0, w) = (g.x + 16, g.w - 32);
        let (top, h) = (g.y + 76, 58u16);
        let ys = |t: i16| top + h - ((t - LO + 2) as u16 * h / (HI - LO + 4) as u16);
        let step = w / 23;
        for (k, &(t, rain)) in HOURS.iter().enumerate() {
            let x = x0 + k as u16 * step;
            let bar = u16::from(rain) * 26 / 100;
            if bar > 0 {
                f.push(Cmd::Tint {
                    r: Rect::new(x, g.y + g.h - 30 - bar, step - 3, bar),
                    color: kit::alpha(kit::FOCUS, 0x90),
                });
            }
            if let Some(&(n, _)) = HOURS.get(k + 1) {
                // The line to the next hour in three runs (a frame holds
                // a few hundred commands: a run each 6 px, not a pixel).
                let (a, b) = (i32::from(ys(t)), i32::from(ys(n)));
                for i in 0..3 {
                    let y = (a + (b - a) * (2 * i + 1) / 6) as u16;
                    f.push(Cmd::Fill {
                        r: Rect::new(x + i as u16 * step / 3, y, step / 3 + 1, 3),
                        color: kit::AMBER,
                    });
                }
            }
        }
        for (k, (label, id)) in [
            (b"12 AM" as &[u8], 6u8),
            (b"6 AM", 6),
            (b"Noon", 9),
            (b"6 PM", 9),
        ]
        .into_iter()
        .enumerate()
        {
            let x = x0 + k as u16 * 6 * step;
            Self::pic(f, self.row(id), x, g.y + 26);
            kit::text(f, x, g.y + g.h - 10, cx.fonts.label, DIM, label);
        }
        kit::right(
            f,
            g.x + g.w - 16,
            g.y + 22,
            cx.fonts.label,
            DIM,
            b"RAIN 80%  0.4 IN",
        );
        let l = Rect::new(MARGIN, g.y + g.h + 8, WIDE, END - (g.y + g.h + 8));
        kit::panel(f, cx, l);
        kit::text(f, l.x + 16, l.y + 32, cx.fonts.ui, TEXT, b"Wind");
        kit::right(
            f,
            l.x + l.w - 16,
            l.y + 32,
            cx.fonts.ui,
            DIM,
            b"SW 12 mph, gusts 24",
        );
    }

    /// B: the day, its hours as eight tiles, its measures as stats.
    fn tiles(&self, f: &mut Frame, cx: &Ctx, c: Argb) {
        let day = Rect::new(MARGIN, TOP, WIDE, 134);
        self.day_card(f, cx, day, c);
        let tw = (WIDE - 24) / 4;
        for (k, &(label, id, t)) in STEPS.iter().enumerate() {
            let (i, j) = (k as u16 % 4, k as u16 / 4);
            let r = Rect::new(MARGIN + i * (tw + 8), day.y + day.h + 8 + j * 100, tw, 92);
            kit::panel(f, cx, r);
            kit::centred(f, r, r.y + 22, cx.fonts.label, DIM, label);
            Self::pic(f, self.row(id), r.x + (r.w - 40) / 2, r.y + 28);
            kit::centred(f, r, r.y + 86, cx.fonts.ui, TEXT, t);
        }
        let y = day.y + day.h + 8 + 200;
        let w3 = (WIDE - 16) / 3;
        for (i, (l, v)) in [
            (b"RAIN" as &[u8], b"80%" as &[u8]),
            (b"WIND, MPH", b"12"),
            (b"UV", b"1"),
        ]
        .into_iter()
        .enumerate()
        {
            kit::stat(
                f,
                cx,
                Rect::new(MARGIN + i as u16 * (w3 + 8), y, w3, (END - y).min(72)),
                l,
                v,
                c,
            );
        }
    }

    /// C: 10 Day with Thursday's row opened in place.
    fn in_place(&self, f: &mut Frame, cx: &Ctx, _c: Argb) {
        const OPEN: u16 = kit::ROW + 170;
        let h = (DAYS.len() as u16 - 1) * kit::ROW + OPEN + 8;
        let card = Rect::new(MARGIN, TOP, WIDE, h);
        kit::panel(f, cx, card);
        let mut y = card.y + 4;
        let (bx, bw) = (card.x + 236, 150u16);
        let at = |t: i16| bx + ((t - RANGE.0) as u16 * bw / (RANGE.1 - RANGE.0) as u16);
        for (k, &(name, id, lo, hi)) in DAYS.iter().enumerate() {
            if k > 0 {
                hairline(f, card.x + 12, y, card.w - 24);
            }
            let open = k == 1;
            if open {
                // The opened row glows as the focus does.
                kit::key(
                    f,
                    cx,
                    Rect::new(card.x + 4, y + 2, card.w - 8, kit::ROW - 4),
                    kit::KeyState::On,
                );
            }
            Self::pic(f, self.row(id), card.x + 64, y + 6);
            kit::text(f, card.x + 12, y + 33, cx.fonts.ui, TEXT, name);
            let mut lo_s = [0u8; 8];
            let mut hi_s = [0u8; 8];
            let lo_t = deg(lo, &mut lo_s);
            let hi_t = deg(hi, &mut hi_s);
            kit::right(f, bx - 8, y + 33, cx.fonts.ui, DIM, lo_t);
            f.push(Cmd::Tint {
                r: Rect::new(bx, y + 24, bw, 4),
                color: kit::alpha(TEXT, 0x30),
            });
            f.push(Cmd::HGradient {
                r: Rect::new(at(lo), y + 24, at(hi) - at(lo), 4),
                left: kit::FOCUS,
                right: kit::AMBER,
            });
            kit::text(f, bx + bw + 8, y + 33, cx.fonts.ui, TEXT, hi_t);
            y += kit::ROW;
            if open {
                // Its hours, three-hourly, and its sun, under the row.
                let tw = (card.w - 24 - 5 * 6) / 6;
                for (i, &(label, id, t)) in STEPS.iter().take(6).enumerate() {
                    let r = Rect::new(card.x + 12 + i as u16 * (tw + 6), y + 4, tw, 92);
                    kit::centred(f, r, r.y + 18, cx.fonts.label, DIM, label);
                    Self::pic(f, self.row(id), r.x + (r.w - 40) / 2, r.y + 24);
                    kit::centred(f, r, r.y + 86, cx.fonts.ui, TEXT, t);
                }
                kit::text(
                    f,
                    card.x + 12,
                    y + 128,
                    cx.fonts.ui,
                    TEXT,
                    b"Rain from noon to 5 PM, 80%",
                );
                kit::text(
                    f,
                    card.x + 12,
                    y + 154,
                    cx.fonts.ui,
                    DIM,
                    b"Sunrise 7:51 AM  Sunset 4:19 PM",
                );
                y += OPEN - kit::ROW;
            }
        }
    }
}

/// `t` with its degree mark, in `buf`.
fn deg(t: i16, buf: &mut [u8; 8]) -> &[u8] {
    let s = format!("{t}\x7F");
    let n = s.len().min(8);
    buf[..n].copy_from_slice(&s.as_bytes()[..n]);
    &buf[..n]
}

impl Program for DayPage {
    fn title(&self) -> &'static str {
        "Weather"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Refresh", "Back")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::WEATHER)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let c = tint::WEATHER;
        let (title, live): (&[u8], &[u8]) = match self.way {
            Way::InPlace => (b"10 Day", b"Seattle \x80 updated 12:00 PM"),
            _ => (b"Thursday", b"Seattle \x80 rain from noon to 5 PM"),
        };
        kit::large_title(f, cx, kit::BAND_TOP, title, live, c);
        match self.way {
            Way::Strip => self.strip(f, cx, c),
            Way::Tiles => self.tiles(f, cx, c),
            Way::InPlace => self.in_place(f, cx, c),
        }
        kit::foot_tabs(f, cx, &[b"Now", b"Hourly", b"10 Day"], 2, c);
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}
