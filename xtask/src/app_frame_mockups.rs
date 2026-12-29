//! R469: one app frame for every app (the user on R468's renders,
//! 2026-12-03). Concept screens for `cargo xtask ui-preview`, drawn with
//! the kit's own parts, so each is what the X51v draws.
//!
//! Found: design-language.md has said since version 2 that every app's
//! home opens with the large title band, and none of the five does: each
//! opens with its own first thing (a ring card, a search field, a date
//! card, a display), so the three-dot key lands somewhere different in
//! each and sits on what is there (Calendar's weather). Lists are a stack
//! of pills in one app and grouped in another; the views are foot tabs in
//! two, chips in one, absent in two; and each home packs past the foot
//! tabs, so its last cards are cut off (Notes, Calendar).
//!
//! Iterate, don't imitate (rule 0):
//! - **iOS**: every app's root is the same navigation bar (a large title,
//!   folding as it scrolls) over grouped lists, a tab bar at the foot.
//! - **Material 3**: one top app bar, cards on one 8 dp grid, a navigation
//!   bar for the views.
//! - **Windows Mobile 6**: the title bar and the softkeys are the only
//!   shared parts; each app's middle is its own (the sloppiness we have).
//! - **Ours**: the frame is the kit's, not each app's: one call draws the
//!   band (the app's name, its live line, the dots), the foot tabs and the
//!   room between, and the content gets a box it cannot draw past
//!   (anything longer is cut with "..", a list goes to its next page);
//!   a host check walks every app screen and fails on any text past its
//!   card or the frame. The same five parts in every app: the band, one
//!   hero card, a row of tiles or a strip, grouped lists (one card, rows
//!   parted by hairlines), the foot tabs.
#![allow(clippy::type_complexity, clippy::too_many_arguments)] // mock-up drawing helpers: plain tuples of words, one call per row

use std::collections::HashMap;

use rp_app::kit::{self, DIM, LATE, TEXT, tint};
use rp_app::{Argb, Cmd, Ctx, Frame, MARGIN, Program, Rect, WIDE};

/// The apps.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum App {
    /// Tasks.
    Tasks,
    /// Contacts.
    Contacts,
    /// Notes.
    Notes,
    /// Calendar.
    Calendar,
    /// Calculator.
    Calculator,
    /// Weather.
    Weather,
}

/// One concept screen.
pub struct Frame1 {
    /// The app.
    pub app: App,
    /// Whether the menu is up.
    pub open: bool,
    /// Pictures made once (rings, discs), by (kind, size, colour).
    pics: HashMap<(u8, u16, Argb), Option<rp_app::Pic>>,
    /// Weather's pictures, lent by the shell as the real app has them:
    /// the big one (Now) and two row ones (the next hours).
    pub sky: (Option<rp_app::Pic>, [Option<rp_app::Pic>; 2]),
}

impl Frame1 {
    /// `app`'s home, the menu up if `open`.
    pub fn new(app: App, open: bool) -> Self {
        Self {
            app,
            open,
            pics: HashMap::new(),
            sky: (None, [None; 2]),
        }
    }
}

/// The band's top and bottom, and the content's box.
const BAND: u16 = 36;
const TOP: u16 = BAND + kit::TITLE_BAND + 8;
const END: u16 = kit::FOOT.y - 8;
/// The three-dot key, centred on the title.
const DOTS: Rect = Rect::new(MARGIN + WIDE - 52, BAND + 10, 52, 40);
/// A row of a grouped card.
const ROW: u16 = 52;
/// Text on the pastel paper of Notes.
const INK: Argb = kit::keep(0xFF20_2A38);
/// Its second lines.
const INK_DIM: Argb = kit::keep(0xFF4E_5664);

/// A note's paper (Notes' own `paper_of`): a pastel of its colour.
const fn paper_of(c: Argb) -> Argb {
    kit::keep(kit::mix(0xFFCA_C4B6, c, 0x50))
}

/// The frame: the band (name, live line, dots), the foot tabs. Returns
/// the content's top.
fn frame(
    f: &mut Frame,
    cx: &Ctx,
    name: &[u8],
    live: &[u8],
    c: Argb,
    tabs: &[&[u8]],
    open: bool,
) -> u16 {
    f.push(Cmd::HGradient {
        r: Rect::new(0, BAND, rp_app::W, kit::TITLE_BAND),
        left: kit::alpha(0xFF0A_0E14, 0xB0),
        right: kit::alpha(0xFF0A_0E14, 0x20),
    });
    f.push(Cmd::Fill {
        r: Rect::new(MARGIN, BAND + 8, 4, 30),
        color: c,
    });
    kit::text(f, MARGIN + 14, BAND + 37, cx.fonts.title, TEXT, name);
    kit::fitted(
        f,
        MARGIN + 14,
        BAND + 64,
        cx.fonts.ui,
        DIM,
        live,
        WIDE - 14 - DOTS.w - 8,
    );
    if open {
        kit::key(f, cx, DOTS, kit::KeyState::On);
    }
    let x0 = DOTS.x + DOTS.w / 2 - 12;
    let y0 = DOTS.y + DOTS.h / 2 - 2;
    for k in 0..3u16 {
        f.push(Cmd::Fill {
            r: Rect::new(x0 + k * 10, y0, 5, 5),
            color: TEXT,
        });
    }
    if !tabs.is_empty() {
        kit::foot_tabs(f, cx, tabs, 0, c);
    }
    TOP
}

/// A grouped card at `y`: one panel, `rows` rows parted by hairlines. Each
/// row is `lead(k, rect)` then its title and note and a value at the right
/// (`late` in the late colour). Returns the y under it.
fn grouped(
    f: &mut Frame,
    cx: &Ctx,
    x: u16,
    y: u16,
    w: u16,
    rows: &[(&[u8], &[u8], &[u8], bool)],
    lead: u16,
    mut paint: impl FnMut(&mut Frame, usize, Rect),
) -> u16 {
    let h = rows.len() as u16 * ROW + 8;
    kit::panel(f, cx, Rect::new(x, y, w, h));
    for (k, &(title, note, value, late)) in rows.iter().enumerate() {
        let r = Rect::new(x, y + 4 + k as u16 * ROW, w, ROW);
        if k > 0 {
            f.push(Cmd::Fill {
                r: Rect::new(r.x + 12 + lead, r.y, r.w - 24 - lead, 1),
                color: kit::alpha(TEXT, 0x28),
            });
        }
        paint(f, k, r);
        let vw = if value.is_empty() {
            0
        } else {
            cx.fonts.label.width(value) + 12
        };
        let tx = r.x + 12 + lead;
        let tw = r.w - 24 - lead - vw;
        if note.is_empty() {
            kit::fitted(f, tx, r.y + 32, cx.fonts.ui, TEXT, title, tw);
        } else {
            kit::fitted(f, tx, r.y + 23, cx.fonts.ui, TEXT, title, tw);
            kit::fitted(f, tx, r.y + 43, cx.fonts.label, DIM, note, tw);
        }
        if !value.is_empty() {
            kit::right(
                f,
                r.x + r.w - 12,
                r.y + 31,
                cx.fonts.label,
                if late { LATE } else { DIM },
                value,
            );
        }
    }
    y + h
}

impl Frame1 {
    /// A ring (kind 0) or glossy disc (kind 1) picture, made once.
    fn pic(&mut self, cx: &Ctx, kind: u8, size: u16, c: Argb, part: u16) -> Option<rp_app::Pic> {
        let pics = cx.pics?;
        *self.pics.entry((kind, size, c)).or_insert_with(|| {
            if kind == 0 {
                kit::ring(pics, size, 9, part, kit::painted(cx, c), kit::track(cx))
            } else {
                kit::gloss_disc(pics, size, kit::painted(cx, c))
            }
        })
    }

    /// A ring of `size` at (x, y) with `big` in it and `small` under.
    fn ring(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        x: u16,
        y: u16,
        c: Argb,
        part: u16,
        big: &[u8],
        small: &[u8],
    ) {
        if let Some(pic) = self.pic(cx, 0, 96, c, part) {
            f.push(Cmd::Pic {
                x,
                y: y as i16,
                pic,
            });
        }
        let r = Rect::new(x, y, 96, 96);
        kit::centred(f, r, y + 54, cx.fonts.num, TEXT, big);
        kit::centred(f, r, y + 74, cx.fonts.label, DIM, small);
    }

    fn tasks(&mut self, f: &mut Frame, cx: &Ctx) {
        let c = tint::TASKS;
        let y = frame(
            f,
            cx,
            b"Tasks",
            b"3 to do \x80 1 late",
            c,
            &[b"Today", b"Lists", b"Done"],
            self.open,
        );
        let hero = Rect::new(MARGIN, y, WIDE, 112);
        kit::panel(f, cx, hero);
        self.ring(f, cx, hero.x + 8, hero.y + 8, c, 50, b"3", b"OF 6");
        let tx = hero.x + 120;
        let tw = hero.w - 132;
        kit::text(f, tx, hero.y + 26, cx.fonts.label, c, b"TODAY");
        kit::fitted(
            f,
            tx,
            hero.y + 52,
            cx.fonts.ui,
            TEXT,
            b"More than halfway",
            tw,
        );
        kit::fitted(
            f,
            tx,
            hero.y + 76,
            cx.fonts.ui,
            DIM,
            b"Next: Renew passport",
            tw,
        );
        kit::text(
            f,
            tx,
            hero.y + 98,
            cx.fonts.label,
            kit::AMBER,
            b"1-DAY STREAK",
        );
        let y = hero.y + hero.h + 8;
        let tw3 = (WIDE - 16) / 3;
        for (i, (l, v, t)) in [
            (b"DUE TODAY" as &[u8], b"3" as &[u8], c),
            (b"LATE", b"1", LATE),
            (b"DONE, 7 DAYS", b"3", kit::DONE),
        ]
        .into_iter()
        .enumerate()
        {
            kit::stat(
                f,
                cx,
                Rect::new(MARGIN + i as u16 * (tw3 + 8), y, tw3, 72),
                l,
                v,
                t,
            );
        }
        let y = y + 80;
        kit::section(f, cx, y, b"TODAY", c);
        let rows: [(&[u8], &[u8], &[u8], bool); 3] = [
            (b"Renew passport", b"Errands", b"2 DAYS LATE", true),
            (b"Pay rent", b"Home", b"TODAY", false),
            (b"Call the bank", b"Home", b"TODAY", false),
        ];
        grouped(f, cx, MARGIN, y + 26, WIDE, &rows, 34, |f, _, r| {
            kit::round_rect(
                f,
                cx,
                Rect::new(r.x + 12, r.y + 14, 24, 24),
                kit::alpha(TEXT, 0x50),
            );
        });
    }

    fn contacts(&mut self, f: &mut Frame, cx: &Ctx) {
        let c = tint::CONTACTS;
        let y = frame(
            f,
            cx,
            b"Contacts",
            b"9 people \x80 4 favorites",
            c,
            &[b"All", b"Favorites", b"Groups"],
            self.open,
        );
        // The letters index down the right, beside every card.
        let w = WIDE - 26;
        let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let step = (END - y) / letters.len() as u16;
        for (i, l) in letters.iter().enumerate() {
            kit::centred(
                f,
                Rect::new(MARGIN + w + 4, 0, 22, 0),
                y + 12 + i as u16 * step,
                cx.fonts.label,
                if *l == b'D' { c } else { DIM },
                core::slice::from_ref(l),
            );
        }
        let search = Rect::new(MARGIN, y, w, 44);
        kit::panel(f, cx, search);
        kit::text(
            f,
            search.x + 14,
            search.y + 28,
            cx.fonts.ui,
            DIM,
            b"Search 9 people",
        );
        let fav = Rect::new(MARGIN, y + 52, w, 118);
        kit::panel(f, cx, fav);
        kit::text(f, fav.x + 14, fav.y + 22, cx.fonts.label, c, b"FAVORITES");
        let cell = w / 4;
        let people: [(&[u8], Argb); 4] = [
            (b"Grace", kit::IDENTITY[2]),
            (b"Katherine", kit::IDENTITY[3]),
            (b"Ada", kit::IDENTITY[4]),
            (b"Alan", kit::IDENTITY[5]),
        ];
        for (i, (name, col)) in people.into_iter().enumerate() {
            let x = fav.x + i as u16 * cell + (cell - 64) / 2;
            let pic = self.pic(cx, 1, 64, col, 0);
            kit::avatar(f, cx, pic, x, fav.y + 30, 64, cx.fonts.ui, name);
            let r = Rect::new(fav.x + i as u16 * cell, 0, cell, 0);
            kit::centred(f, r, fav.y + 110, cx.fonts.label, TEXT, name);
        }
        let y = fav.y + fav.h + 8;
        kit::section(f, cx, y, b"D \x80 H \x80 J \x80 K", c);
        let rows: [(&[u8], &[u8], &[u8], bool); 4] = [
            (b"Edsger Dijkstra", b"", b"(206) 555-0133", false),
            (b"Margaret Hamilton", b"MIT", b"(617) 555-0111", false),
            (b"Grace Hopper", b"US Navy", b"(703) 555-0107", false),
            (
                b"Katherine Johnson",
                b"NASA Langley",
                b"(757) 555-0116",
                false,
            ),
        ];
        let cols = [
            kit::IDENTITY[0],
            kit::IDENTITY[1],
            kit::IDENTITY[2],
            kit::IDENTITY[3],
        ];
        let names = [
            b"Edsger Dijkstra" as &[u8],
            b"Margaret Hamilton",
            b"Grace Hopper",
            b"Katherine Johnson",
        ];
        let mut discs = [None; 4];
        for (k, col) in cols.into_iter().enumerate() {
            discs[k] = self.pic(cx, 1, 40, col, 0);
        }
        grouped(f, cx, MARGIN, y + 26, w, &rows, 48, |f, k, r| {
            kit::avatar(
                f,
                cx,
                discs[k],
                r.x + 10,
                r.y + 6,
                40,
                cx.fonts.label,
                names[k],
            );
        });
    }

    fn notes(&mut self, f: &mut Frame, cx: &Ctx) {
        let c = tint::NOTES;
        let y = frame(
            f,
            cx,
            b"Notes",
            b"6 notes \x80 1 pinned",
            c,
            &[b"All", b"Pinned", b"Lists", b"Ink"],
            self.open,
        );
        let search = Rect::new(MARGIN, y, WIDE, 44);
        kit::panel(f, cx, search);
        kit::text(
            f,
            search.x + 14,
            search.y + 28,
            cx.fonts.ui,
            DIM,
            b"Search 6 notes",
        );
        // The notes as paper, each its own pastel (the agreed Notes look),
        // inside the frame's grid.
        let paper = |f: &mut Frame, r: Rect, col: Argb, lines: &[(&[u8], bool)]| {
            kit::round_rect(f, cx, r, col);
            let mut y = r.y + 26;
            for (k, &(s, title)) in lines.iter().enumerate() {
                let font = if title { cx.fonts.ui } else { cx.fonts.label };
                kit::fitted(
                    f,
                    r.x + 14,
                    y,
                    font,
                    if k == 0 || title { INK } else { INK_DIM },
                    s,
                    r.w - 28,
                );
                y += if title { 26 } else { 22 };
            }
        };
        let pin = Rect::new(MARGIN, y + 52, WIDE, 114);
        paper(
            f,
            pin,
            paper_of(tint::NOTES),
            &[
                (b"PINNED", false),
                (b"Portland trip", true),
                (b"Flight Thu 7:15 AM, gate B4", false),
                (b"Book the hotel \x80 Rain jacket", false),
            ],
        );
        let half = (WIDE - 8) / 2;
        let notes: [(Argb, &[(&[u8], bool)]); 4] = [
            (
                paper_of(kit::IDENTITY[7]),
                &[
                    (b"Ideas for the garden", true),
                    (b"Tomatoes by the fence", false),
                    (b"Ask about mulch", false),
                ],
            ),
            (
                paper_of(tint::CALCULATOR),
                &[
                    (b"Shopping", true),
                    (b"Milk \x80 Coffee beans", false),
                    (b"Stamps", false),
                ],
            ),
            (
                paper_of(tint::WEATHER),
                &[
                    (b"Wi-Fi at the library", true),
                    (b"Network: Library-Guest", false),
                    (b"No password", false),
                ],
            ),
            (
                paper_of(tint::CALENDAR),
                &[
                    (b"Book club", true),
                    (b"Next: The Left Hand of Darkness", false),
                    (b"Bring the cheese board", false),
                ],
            ),
        ];
        let top = pin.y + pin.h + 8;
        let h = (END - top - 8) / 2;
        for (i, (col, lines)) in notes.into_iter().enumerate() {
            let r = Rect::new(
                MARGIN + (i as u16 % 2) * (half + 8),
                top + (i as u16 / 2) * (h + 8),
                half,
                h,
            );
            paper(f, r, col, lines);
        }
    }

    fn calendar(&mut self, f: &mut Frame, cx: &Ctx) {
        let c = tint::CALENDAR;
        let y = frame(
            f,
            cx,
            b"Calendar",
            b"Monday, January 1 \x80 5 planned \x80 54\x7F",
            c,
            &[b"Today", b"Agenda", b"Day", b"Week", b"Month"],
            self.open,
        );
        let hero = Rect::new(MARGIN, y, WIDE, 112);
        kit::panel(f, cx, hero);
        self.ring(f, cx, hero.x + 8, hero.y + 8, c, 70, b"30", b"MIN");
        let tx = hero.x + 120;
        let tw = hero.w - 132;
        kit::text(f, tx, hero.y + 26, cx.fonts.label, c, b"NEXT UP");
        kit::fitted(f, tx, hero.y + 50, cx.fonts.ui, TEXT, b"Lunch with Sam", tw);
        kit::fitted(
            f,
            tx,
            hero.y + 72,
            cx.fonts.label,
            DIM,
            b"12:30 PM \x80 CAFE VITA",
            tw,
        );
        kit::gel(f, cx, Rect::new(tx, hero.y + 80, 88, 26), b"OPEN", true);
        kit::gel(
            f,
            cx,
            Rect::new(tx + 96, hero.y + 80, 110, 26),
            b"DIRECTIONS",
            false,
        );
        let y = hero.y + hero.h + 8;
        kit::section(f, cx, y, b"THIS WEEK", c);
        let y = y + 26;
        let days: [(&[u8], &[u8], u8); 7] = [
            (b"SUN", b"31", 0),
            (b"MON", b"1", 3),
            (b"TUE", b"2", 2),
            (b"WED", b"3", 2),
            (b"THU", b"4", 1),
            (b"FRI", b"5", 1),
            (b"SAT", b"6", 0),
        ];
        let cw = (WIDE - 6 * 7) / 7;
        for (i, (d, n, busy)) in days.into_iter().enumerate() {
            let r = Rect::new(MARGIN + i as u16 * (cw + 7), y, cw, 64);
            kit::key(
                f,
                cx,
                r,
                if i == 1 {
                    kit::KeyState::On
                } else {
                    kit::KeyState::Rest
                },
            );
            kit::centred(f, r, r.y + 20, cx.fonts.label, DIM, d);
            kit::centred(f, r, r.y + 44, cx.fonts.ui, TEXT, n);
            for k in 0..u16::from(busy) {
                f.push(Cmd::Fill {
                    r: Rect::new(r.x + 10, r.y + 50 + k * 4, r.w - 20, 2),
                    color: kit::IDENTITY[(i + k as usize) % 8],
                });
            }
        }
        let y = y + 72;
        kit::section(f, cx, y, b"LATER TODAY", c);
        let rows: [(&[u8], &[u8], &[u8], bool); 3] = [
            (b"Dentist", b"3:00 PM \x80 45 MIN", b"", false),
            (b"Review with Jo", b"3:30 PM \x80 WORK", b"", false),
            (b"Book club", b"7:00 PM \x80 LIBRARY", b"", false),
        ];
        let cols = [kit::IDENTITY[1], kit::IDENTITY[5], kit::IDENTITY[3]];
        grouped(f, cx, MARGIN, y + 26, WIDE, &rows, 14, |f, k, r| {
            f.push(Cmd::Fill {
                r: Rect::new(r.x + 12, r.y + 10, 4, r.h - 20),
                color: cols[k],
            });
        });
    }

    fn calculator(&mut self, f: &mut Frame, cx: &Ctx) {
        let c = tint::CALCULATOR;
        let y = frame(
            f,
            cx,
            b"Calculator",
            b"Basic \x80 3 on the tape",
            c,
            &[b"Basic", b"Scientific", b"Units", b"Tip"],
            self.open,
        );
        let disp = Rect::new(MARGIN, y, WIDE, 104);
        kit::panel(f, cx, disp);
        let right = disp.x + disp.w - 16;
        kit::right(
            f,
            right,
            disp.y + 24,
            cx.fonts.ui,
            DIM,
            b"1,250 x 12 = 15,000",
        );
        kit::right(
            f,
            right,
            disp.y + 46,
            cx.fonts.ui,
            DIM,
            b"15,000 - 8% = 13,800",
        );
        f.push(Cmd::Fill {
            r: Rect::new(disp.x + 16, disp.y + 56, disp.w - 32, 1),
            color: kit::alpha(TEXT, 0x30),
        });
        kit::text(f, disp.x + 16, disp.y + 90, cx.fonts.ui, c, b"13,800 / 4");
        kit::right(f, right, disp.y + 94, cx.fonts.num, TEXT, b"3,450");
        let keys: [[&[u8]; 4]; 5] = [
            [b"AC", b"+/-", b"%", b"/"],
            [b"7", b"8", b"9", b"x"],
            [b"4", b"5", b"6", b"-"],
            [b"1", b"2", b"3", b"+"],
            [b"0", b"", b".", b"="],
        ];
        let top = disp.y + disp.h + 8;
        let kh = (END - top - 4 * 8) / 5;
        let kw = (WIDE - 3 * 8) / 4;
        for (row, line) in keys.iter().enumerate() {
            for (col, &cap) in line.iter().enumerate() {
                if cap.is_empty() {
                    continue;
                }
                let wide = cap == b"0";
                let r = Rect::new(
                    MARGIN + col as u16 * (kw + 8),
                    top + row as u16 * (kh + 8),
                    if wide { kw * 2 + 8 } else { kw },
                    kh,
                );
                let op = col == 3;
                kit::key(
                    f,
                    cx,
                    r,
                    if cap == b"=" {
                        kit::KeyState::On
                    } else {
                        kit::KeyState::Rest
                    },
                );
                if op && cap != b"=" {
                    kit::colour_bar(f, r, c);
                }
                let font = if cap == b"AC" {
                    cx.fonts.ui
                } else {
                    cx.fonts.num
                };
                kit::centred(f, r, r.y + r.h / 2 + 12, font, TEXT, cap);
            }
        }
    }

    fn weather(&mut self, f: &mut Frame, cx: &Ctx) {
        let c = tint::WEATHER;
        let y = frame(
            f,
            cx,
            b"Weather",
            b"Seattle \x80 updated 12:00 PM",
            c,
            &[b"Now", b"Hourly", b"10 Day"],
            self.open,
        );
        // The Now card holds the big picture whole (250 px, its own
        // margin of sky inside), the reading at its left.
        let hero = Rect::new(MARGIN, y, WIDE, 250);
        kit::panel(f, cx, hero);
        if let Some(pic) = self.sky.0 {
            f.push(Cmd::Pic {
                x: hero.x + hero.w - 250,
                y: hero.y as i16,
                pic,
            });
        }
        kit::text(f, hero.x + 16, hero.y + 26, cx.fonts.label, c, b"NOW");
        kit::text(f, hero.x + 16, hero.y + 120, cx.fonts.big, TEXT, b"68;");
        kit::text(
            f,
            hero.x + 16,
            hero.y + 196,
            cx.fonts.ui,
            TEXT,
            b"Partly cloudy",
        );
        kit::text(
            f,
            hero.x + 16,
            hero.y + 224,
            cx.fonts.ui,
            DIM,
            b"High 75\x7F  Low 52\x7F",
        );
        let y = hero.y + hero.h + 8;
        let tw3 = (WIDE - 16) / 3;
        for (i, (l, v)) in [
            (b"WIND, MPH" as &[u8], b"8" as &[u8]),
            (b"HUMIDITY", b"61%"),
            (b"RAIN", b"10%"),
        ]
        .into_iter()
        .enumerate()
        {
            kit::stat(
                f,
                cx,
                Rect::new(MARGIN + i as u16 * (tw3 + 8), y, tw3, 72),
                l,
                v,
                c,
            );
        }
        let y = y + 80;
        let rows: [(&[u8], &[u8], &[u8], bool); 1] =
            [(b"1 PM \x80 Partly cloudy", b"NEXT HOUR", b"70\x7F", false)];
        let icons = self.sky.1;
        grouped(f, cx, MARGIN, y, WIDE, &rows, 44, |f, k, r| {
            if let Some(pic) = icons[k] {
                f.push(Cmd::Pic {
                    x: r.x + 8,
                    y: (r.y + 6) as i16,
                    pic,
                });
            }
        });
    }
}

impl Program for Frame1 {
    fn title(&self) -> &'static str {
        match self.app {
            App::Tasks => "Tasks",
            App::Contacts => "Contacts",
            App::Notes => "Notes",
            App::Calendar => "Calendar",
            App::Calculator => "Calculator",
            App::Weather => "Weather",
        }
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        match self.app {
            App::Weather => ("Refresh", "Places"),
            App::Calculator => ("History", "Copy"),
            App::Calendar => ("Today", "New"),
            _ => ("Back", "New"),
        }
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        match self.app {
            App::Tasks => self.tasks(f, cx),
            App::Contacts => self.contacts(f, cx),
            App::Notes => self.notes(f, cx),
            App::Calendar => self.calendar(f, cx),
            App::Calculator => self.calculator(f, cx),
            App::Weather => self.weather(f, cx),
        }
        if self.open {
            crate::menu_fit_mockups::menu(
                f,
                cx,
                if self.app == App::Weather {
                    crate::menu_fit_mockups::App::Weather
                } else {
                    crate::menu_fit_mockups::App::Tasks
                },
                MARGIN + WIDE,
                BAND + kit::TITLE_BAND + 2,
            );
        }
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}
