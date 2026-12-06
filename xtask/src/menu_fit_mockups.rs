//! R468: the three-dot menu designed into every app instead of laid on it
//! (the owner on the X51v, 2026-12-03: "the implementation looks forced
//! and not like it was naturally designed to fit into these apps
//! seamlessly ... build any new apps with that design language moving
//! forward"). Concept screens for `cargo xtask ui-preview`, drawn with the
//! kit's own parts (glass panels, the blue glow, the title band), so each
//! is what the X51v draws.
//!
//! Why R412 as built looks forced: a saturated blue gel key at one fixed
//! place whatever the app has there (over Tasks' TODAY card, beside
//! Contacts' search, under Notes' title), the only saturated thing on the
//! screen; its menu a stack of separate gel buttons.
//!
//! Iterate, don't imitate (rule 0). How others make it belong:
//! - **Android (Material 3)**: the dots are a plain icon in the top app
//!   bar, with the screen's title; no key shape until pressed (a ripple).
//!   The menu is one surface of list rows, no buttons.
//! - **iOS 26**: the "..." sits in the navigation bar beside the title,
//!   a glass circle that lights when pressed; its menu one glass sheet.
//! - **Windows Mobile 5/6**: the menu is the right softkey (the title bar
//!   holds only the app's name).
//! - **Windows 11**: "See more" is a plain glyph at the right of the
//!   command bar, lit on hover.
//!
//! The common rule: the dots belong to the bar that names the screen, are
//! drawn as a glyph, not a button, and their menu is one surface.
//!
//! Ours, three ways to pick from (the owner's look), each the same on every
//! app and screen:
//! - **A, in the title band**: every app screen opens with the kit's title
//!   band (its name, a live line, the tint mark: design language v2); the
//!   dots are a glyph at the band's right, lit with the blue glow only
//!   while pressed or open; the menu hangs from the band's edge.
//! - **B, in the top bar**: the dots beside the app's name in the bar at
//!   the top of the screen (WM's title bar), so no app gives up any room;
//!   the menu drops from the bar.
//! - **C, a matched key**: the key stays at the top right but is clear
//!   glass the height of the app's first row (its search or place field),
//!   the dots in the text colour; the menu hangs under it.
//!
//! The menu, the same in all three: one glass panel of list rows (a word,
//! a line under it) parted by hairlines, the chosen row in the blue glow,
//! Settings and About after a divider.

use rp_app::kit::{self, DIM, TEXT, tint};
use rp_app::{Argb, Cmd, Ctx, Frame, MARGIN, Program, Rect, W, WIDE};

/// Which way (A, B, C).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// In the title band.
    Band,
    /// In the top bar.
    Bar,
    /// A matched key.
    Matched,
}

/// Which app is behind.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum App {
    /// Tasks' home.
    Tasks,
    /// Weather's Now page.
    Weather,
}

/// One concept screen.
pub struct Fit {
    /// The way.
    pub way: Way,
    /// The app behind.
    pub app: App,
    /// Whether the menu is up.
    pub open: bool,
}

/// The three dots as a glyph, centred in `r`, lit (the blue glow under
/// them) while `on`.
fn dots(f: &mut Frame, cx: &Ctx, r: Rect, on: bool) {
    if on {
        kit::key(f, cx, r, kit::KeyState::On);
    }
    let x0 = r.x + r.w / 2 - 12;
    let y0 = r.y + r.h / 2 - 2;
    for k in 0..3u16 {
        f.push(Cmd::Fill {
            r: Rect::new(x0 + k * 10, y0, 5, 5),
            color: TEXT,
        });
    }
}

/// The menu: one glass panel of rows under `top`, its right edge at
/// `right`.
pub(crate) fn menu(f: &mut Frame, cx: &Ctx, app: App, right: u16, top: u16) {
    let rows: &[(&[u8], &[u8])] = match app {
        App::Tasks => &[
            (b"Lists", b"make, rename, recolor"),
            (b"Find", b"across every list"),
            (b"Settings", b"Tasks' own page"),
            (b"About", b"Version, credits"),
        ],
        App::Weather => &[
            (b"Places", b"add, order, remove"),
            (b"Refresh", b"the forecast now"),
            (b"Radar", b"the rain's last two hours"),
            (b"Settings", b"Weather's own page"),
            (b"About", b"Version, credits"),
        ],
    };
    const ROW: u16 = 52;
    let actions = rows.len() - 2;
    let w = 300;
    let h = rows.len() as u16 * ROW + 8 + 6;
    let x = right - w;
    kit::panel(f, cx, Rect::new(x, top, w, h));
    for (k, (word, note)) in rows.iter().enumerate() {
        let y = top + 4 + k as u16 * ROW + if k >= actions { 6 } else { 0 };
        if k == 0 {
            // The chosen row: the blue glow, inset.
            kit::key(
                f,
                cx,
                Rect::new(x + 6, y + 2, w - 12, ROW - 4),
                kit::KeyState::On,
            );
        } else {
            let line = if k == actions { 0x70 } else { 0x28 };
            f.push(Cmd::Fill {
                r: Rect::new(x + 16, y - if k == actions { 3 } else { 0 }, w - 32, 1),
                color: kit::alpha(TEXT, line),
            });
        }
        kit::text(f, x + 18, y + 23, cx.fonts.ui, TEXT, word);
        kit::text(f, x + 18, y + 43, cx.fonts.label, DIM, note);
    }
}

/// Tasks' rows under `y`.
fn tasks_rows(f: &mut Frame, cx: &Ctx, mut y: u16) {
    kit::section(f, cx, y, b"TODAY", tint::TASKS);
    y += 28;
    let rows: [(&[u8], &[u8]); 5] = [
        (b"Call the dentist", b"9:30 AM"),
        (b"Pay the water bill", b"due today"),
        (b"Pick up the dry cleaning", b"5 PM"),
        (b"Order printer paper", b"Work"),
        (b"Water the plants", b"every 3 days"),
    ];
    for (title, note) in rows {
        let r = Rect::new(MARGIN, y, WIDE, 56);
        kit::panel(f, cx, r);
        kit::round_rect(
            f,
            cx,
            Rect::new(r.x + 14, r.y + 16, 24, 24),
            kit::alpha(TEXT, 0x50),
        );
        kit::text(f, r.x + 52, r.y + 25, cx.fonts.ui, TEXT, title);
        kit::text(f, r.x + 52, r.y + 46, cx.fonts.label, DIM, note);
        y += 62;
    }
}

/// Weather's Now page under `y` (the hero card and two tiles).
fn weather_page(f: &mut Frame, cx: &Ctx, y: u16) {
    let hero = Rect::new(MARGIN, y, WIDE, 190);
    kit::panel(f, cx, hero);
    kit::text(f, hero.x + 20, hero.y + 30, cx.fonts.label, DIM, b"SEATTLE");
    kit::text(
        f,
        hero.x + 20,
        hero.y + 100,
        cx.fonts.title,
        TEXT,
        b"68\xB0",
    );
    kit::text(
        f,
        hero.x + 20,
        hero.y + 136,
        cx.fonts.ui,
        TEXT,
        b"Partly cloudy",
    );
    kit::text(
        f,
        hero.x + 20,
        hero.y + 166,
        cx.fonts.ui,
        DIM,
        b"High 75\xB0  Low 52\xB0",
    );
    let a = Rect::new(MARGIN, y + 200, WIDE / 2 - 4, 70);
    let b = Rect::new(MARGIN + WIDE / 2 + 4, y + 200, WIDE / 2 - 4, 70);
    kit::stat(f, cx, a, b"WIND", b"8 mph NW", tint::WEATHER);
    kit::stat(f, cx, b, b"HUMIDITY", b"61%", tint::WEATHER);
}

/// Weather's place row: the place, and room at its right end of `right`.
fn place_row(f: &mut Frame, cx: &Ctx, y: u16, right: u16) {
    kit::text(f, MARGIN + 4, y + 26, cx.fonts.ui, TEXT, b"Seattle");
    kit::text(f, MARGIN + 130, y + 26, cx.fonts.label, DIM, b"LIVE");
    let _ = right;
}

impl Program for Fit {
    fn title(&self) -> &'static str {
        match self.app {
            App::Tasks => "Tasks",
            App::Weather => "Weather",
        }
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        match self.app {
            App::Tasks => ("Back", "New"),
            App::Weather => ("Refresh", "Places"),
        }
    }
    fn accent(&self) -> Option<Argb> {
        Some(match self.app {
            App::Tasks => tint::TASKS,
            App::Weather => tint::WEATHER,
        })
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        // Where the dots are, and where their menu hangs from.
        let (key, hang) = match (self.way, self.app) {
            (Way::Band, App::Tasks) => {
                let y = kit::large_title(f, cx, 36, b"Tasks", b"3 due today, 1 late", tint::TASKS);
                tasks_rows(f, cx, y + 8);
                (
                    Rect::new(W - MARGIN - 48, 36 + 14, 48, 44),
                    36 + kit::TITLE_BAND,
                )
            }
            (Way::Band, App::Weather) => {
                // Weather's bar is its place row: the band's job there.
                f.push(Cmd::HGradient {
                    r: Rect::new(0, 36, W, 44),
                    left: kit::alpha(0xFF0A_0E14, 0xB0),
                    right: kit::alpha(0xFF0A_0E14, 0x20),
                });
                place_row(f, cx, 38, W - MARGIN - 52);
                weather_page(f, cx, 90);
                (Rect::new(W - MARGIN - 48, 38, 48, 40), 80)
            }
            (Way::Bar, App::Tasks) => {
                let y = kit::large_title(f, cx, 36, b"Tasks", b"3 due today, 1 late", tint::TASKS);
                tasks_rows(f, cx, y + 8);
                let x = 114 + cx.fonts.ui.width(b"Tasks") + 8;
                (Rect::new(x, 2, 44, 32), 36)
            }
            (Way::Bar, App::Weather) => {
                place_row(f, cx, 38, W - MARGIN);
                weather_page(f, cx, 90);
                let x = 114 + cx.fonts.ui.width(b"Weather") + 8;
                (Rect::new(x, 2, 44, 32), 36)
            }
            (Way::Matched, App::Tasks) => {
                let search = Rect::new(MARGIN, 44, WIDE - 58, 44);
                kit::panel(f, cx, search);
                kit::text(
                    f,
                    search.x + 14,
                    search.y + 28,
                    cx.fonts.ui,
                    DIM,
                    b"Search tasks",
                );
                tasks_rows(f, cx, 98);
                let k = Rect::new(MARGIN + WIDE - 50, 44, 50, 44);
                if !self.open {
                    kit::panel(f, cx, k);
                }
                (k, 92)
            }
            (Way::Matched, App::Weather) => {
                let place = Rect::new(MARGIN, 42, WIDE - 58, 40);
                kit::panel(f, cx, place);
                place_row(f, cx, 42, place.x + place.w);
                weather_page(f, cx, 92);
                let k = Rect::new(MARGIN + WIDE - 50, 42, 50, 40);
                if !self.open {
                    kit::panel(f, cx, k);
                }
                (k, 86)
            }
        };
        // No scrim: a menu leaves the screen as it is (Android's and
        // iOS's menus; R412's scrim hid the app instead of dimming it).
        if self.open && self.way == Way::Matched {
            kit::panel(f, cx, key);
        }
        dots(f, cx, key, self.open);
        if self.open {
            let right = if self.way == Way::Bar {
                key.x + key.w + 160
            } else {
                MARGIN + WIDE
            };
            menu(f, cx, self.app, right.min(MARGIN + WIDE), hang + 2);
        }
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}
