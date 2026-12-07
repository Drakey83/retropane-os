//! R586: every setting in one place (the owner, run os-0011, 2026-12-07:
//! "there are too many settings locations, we need to think of a smart way
//! to condense these all down a bit and to add the system settings all
//! into one place while maintaining the modern look and functionality.
//! give me some choices to choose from. I like the modern and classic
//! heroes"). Concept screens for `cargo xtask ui-preview`, drawn with the
//! kit's own parts and the Settings app's own hero picture
//! ([`rp_app_settings::desktop_mark`]), so each is what the X51v draws.
//!
//! Where settings live today: the Settings app (Themes & desktop,
//! Wallpaper, App background, nine applets not built), the ring's System
//! page (the look, the motion, the three glass sliders, the desktop), the
//! shade (Light and Dark), Start's Align screen, Wallpaper compare and Sky
//! test, and each app's own settings page (Weather, Contacts, Calendar).
//!
//! Iterate, don't imitate (rule 0):
//! - **Windows Mobile 5**: one Settings app, three tabs of applet icons
//!   (Personal, System, Connections); every app's options inside the app.
//! - **iOS**: one Settings app; every app's settings also listed in it, at
//!   the foot; Control Center for the few quick ones.
//! - **Android**: Settings plus the Quick Settings shade; a search line.
//! - **Windows 11**: a home of hero cards ("Recommended settings"), then
//!   categories down the side; Quick Settings in a flyout.
//! - **Ours**: the choices below. In each, one home holds everything (every
//!   other place is a shortcut into it, drawn by the same code), the
//!   heroes lead it, and the look and glass are live on its first screen.
//!
//! - **A, One Settings**: Settings is the home of everything, the heroes
//!   then the look and glass live at its top, every applet and every app's
//!   settings in grouped cards below; the ring's System page keeps its
//!   status keys and a key into Settings; Start's three tools go into
//!   Screen & region.
//! - **B, System is Settings**: the ring's System page becomes Settings
//!   (Start > Settings turns the ring there): status, the heroes and the
//!   look on its first screen, the glass and every applet below, each
//!   opening in place.
//! - **C, Tiles and a quick shade**: Settings' home is the heroes over
//!   eight category tiles (Windows 11's home, our glass); the shade keeps
//!   the quick ones (Light and Dark) and the System page goes back to
//!   status only.
#![allow(clippy::too_many_lines)] // mock-up drawing: one screen a function

use rp_app::kit::{self, DIM, KeyState, TEXT, tint};
use rp_app::{Cmd, Ctx, Frame, MARGIN, Program, Rect, WIDE};

/// The three choices.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Settings holds everything.
    One,
    /// The ring's System page is Settings.
    System,
    /// Category tiles, the shade for the quick ones.
    Tiles,
}

/// One concept screen: a choice, its first screen or its second.
pub struct Concept {
    /// The choice.
    pub choice: Choice,
    /// Its second screen (further down, or a category opened).
    pub second: bool,
}

/// The content's window: under the band, over the softkeys.
const VIEW: Rect = Rect::new(0, 112, rp_app::W, 488);
/// The screen.
const FULL: Rect = Rect::new(0, 0, rp_app::W, rp_app::H);

/// A section head at `y`; the y under it.
fn head(f: &mut Frame, cx: &Ctx, y: u16, s: &[u8]) -> u16 {
    kit::section(f, cx, y, s, DIM);
    y + 24
}

/// The two heroes (Settings' Themes keys), Modern picked, `h` tall: 126
/// as Settings draws them (the picture, the name, the line), or short, the
/// words alone; the y under them.
fn heroes(f: &mut Frame, cx: &Ctx, y: u16, h: u16) -> u16 {
    let half = (WIDE - 12) / 2;
    for (k, (name, what)) in [
        (&b"Modern"[..], &b"THE LIVING SKY"[..]),
        (b"Classic", b"ICONS AND START"),
    ]
    .iter()
    .enumerate()
    {
        let r = Rect::new(MARGIN + k as u16 * (half + 12), y, half, h);
        kit::key(f, cx, r, if k == 0 { KeyState::On } else { KeyState::Rest });
        if h >= 126 {
            rp_app_settings::desktop_mark(
                f,
                cx,
                k == 1,
                Rect::new(r.x + (r.w - 64) / 2, r.y + 10, 64, 48),
            );
        }
        kit::centred(f, r, r.y + h - 36, cx.fonts.title, TEXT, name);
        kit::centred(f, r, r.y + h - 14, cx.fonts.label, DIM, what);
    }
    y + h + 12
}

/// Chips across `r`, the first picked.
fn chips(f: &mut Frame, cx: &Ctx, r: Rect, words: &[&[u8]]) {
    kit::chips(f, cx, r, words, 0, tint::WEATHER);
}

/// The glass's three sliders in one card (as System's and Settings'
/// wallpaper page have them), with the look's chips as its first row when
/// `look`; the y under it.
fn glass(f: &mut Frame, cx: &Ctx, y: u16, look: bool) -> u16 {
    let rows = if look { 4 } else { 3 };
    let g = kit::group(f, cx, MARGIN, y, WIDE, rows, 0);
    let mut k = 0;
    if look {
        let r = kit::group_row(g, 0);
        kit::text(f, r.x + 12, r.y + 32, cx.fonts.ui, TEXT, b"Look");
        chips(
            f,
            cx,
            Rect::new(r.x + 150, r.y + 8, r.w - 162, 36),
            &[b"Auto", b"Light", b"Dark"],
        );
        k = 1;
    }
    for (name, v) in [(&b"Shade"[..], 50), (b"Transparency", 50), (b"Streaks", 50)] {
        let r = kit::group_row(g, k);
        kit::text(f, r.x + 12, r.y + 32, cx.fonts.ui, TEXT, name);
        kit::slider(
            f,
            cx,
            Rect::new(r.x + 190, r.y + r.h / 2 - 2, r.w - 190 - 24, 4),
            v,
        );
        k += 1;
    }
    g.y + g.h + 12
}

/// A grouped card of rows (title, note, value), each with its ">"; the y
/// under it.
fn rows(f: &mut Frame, cx: &Ctx, y: u16, list: &[(&[u8], &[u8], &[u8])]) -> u16 {
    let g = kit::group(f, cx, MARGIN, y, WIDE, list.len() as u16, 0);
    for (k, &(title, note, value)) in list.iter().enumerate() {
        let r = kit::group_row(g, k as u16);
        kit::row_words(f, cx, r, 0, title, note, value, DIM);
    }
    g.y + g.h + 12
}

/// The ring's page dots over the softkeys, System's lit.
fn dots(f: &mut Frame) {
    for k in 0..8u16 {
        let x = 240 - 4 * 22 + k * 22 + 4;
        f.push(Cmd::Fill {
            r: Rect::new(x, 578, 8, 8),
            color: if k == 7 {
                kit::FOCUS
            } else {
                kit::alpha(TEXT, 0x60)
            },
        });
    }
}

/// The status keys (System's): name over its state.
fn status(f: &mut Frame, cx: &Ctx, y: u16) -> u16 {
    let r = Rect::new(MARGIN, y, WIDE, 52);
    for (i, (name, state)) in [
        (&b"Battery"[..], &b"82%"[..]),
        (b"Wi-Fi", b"OFF"),
        (b"Bluetooth", b"OFF"),
        (b"Sound", b"5%"),
    ]
    .iter()
    .enumerate()
    {
        let c = kit::chip(r, 4, i);
        kit::key(f, cx, c, KeyState::Rest);
        kit::centred(f, c, c.y + 21, cx.fonts.label, TEXT, name);
        kit::centred(f, c, c.y + 41, cx.fonts.label, DIM, state);
    }
    y + 52 + 12
}

/// A category tile: a tint bar, the name, the line under it.
fn tile(f: &mut Frame, cx: &Ctx, r: Rect, c: rp_app::Argb, name: &[u8], note: &[u8]) {
    kit::key(f, cx, r, KeyState::Rest);
    kit::colour_bar(f, r, c);
    kit::fitted(f, r.x + 20, r.y + 32, cx.fonts.ui, TEXT, name, r.w - 28);
    kit::fitted(f, r.x + 20, r.y + 56, cx.fonts.label, DIM, note, r.w - 28);
}

impl Concept {
    fn one(&self, f: &mut Frame, cx: &Ctx) {
        kit::large_title(
            f,
            cx,
            kit::BAND_TOP,
            b"Settings",
            b"Everything, in one place",
            tint::WEATHER,
        );
        f.push(Cmd::Clip { r: VIEW });
        if self.second {
            // Further down: every applet, then every app's own settings.
            let mut y = VIEW.y + 6;
            y = head(f, cx, y, b"PERSONAL");
            y = rows(
                f,
                cx,
                y,
                &[
                    (b"Wallpaper", b"Your picture under the glass", b"Sunset >"),
                    (b"App background", b"Behind every app", b"Ribbons >"),
                    (b"Buttons & input", b"The buttons' jobs, the keyboard", b">"),
                    (b"Owner & lock", b"Who it belongs to, a PIN", b">"),
                ],
            );
            y = head(f, cx, y, b"SYSTEM");
            y = rows(
                f,
                cx,
                y,
                &[
                    (b"Sounds & notifications", b"Event sounds and volumes", b">"),
                    (b"Brightness & power", b"The light, the battery", b">"),
                    (b"Screen & region", b"Align screen, units, dates", b">"),
                ],
            );
            y = head(f, cx, y, b"YOUR APPS");
            rows(
                f,
                cx,
                y,
                &[
                    (b"Weather", b"Places, units, the radar", b">"),
                    (b"Contacts", b"Sorting, birthdays", b">"),
                ],
            );
        } else {
            let mut y = VIEW.y + 6;
            y = head(f, cx, y, b"DESKTOP");
            y = heroes(f, cx, y, 126);
            y = head(f, cx, y, b"LOOK AND GLASS");
            y = glass(f, cx, y, true);
            let _ = head(f, cx, y, b"PERSONAL");
        }
        f.push(Cmd::Clip { r: FULL });
    }

    fn system_page(&self, f: &mut Frame, cx: &Ctx) {
        kit::large_title(
            f,
            cx,
            kit::BAND_TOP,
            b"System",
            b"Settings: swipe right from Today",
            tint::WEATHER,
        );
        let view = Rect::new(0, VIEW.y, VIEW.w, 452);
        f.push(Cmd::Clip { r: view });
        let mut y = view.y + 6;
        if self.second {
            y = head(f, cx, y, b"GLASS");
            y = glass(f, cx, y, false);
            y = head(f, cx, y, b"EVERYTHING ELSE, OPENED HERE");
            rows(
                f,
                cx,
                y,
                &[
                    (b"Wallpaper & app background", b"Pictures, ribbons", b">"),
                    (b"Sounds & notifications", b"Event sounds and volumes", b">"),
                    (b"Screen, power & region", b"Align screen, units", b">"),
                    (b"Your apps", b"Weather, Contacts, Calendar", b">"),
                ],
            );
        } else {
            y = head(f, cx, y, b"STATUS");
            y = status(f, cx, y);
            y = head(f, cx, y, b"DESKTOP");
            y = heroes(f, cx, y, 126);
            y = head(f, cx, y, b"LOOK");
            chips(
                f,
                cx,
                Rect::new(MARGIN, y, WIDE, 44),
                &[b"Auto", b"Light", b"Dark"],
            );
            y += 56;
            y = head(f, cx, y, b"MOTION");
            chips(
                f,
                cx,
                Rect::new(MARGIN, y, WIDE, 44),
                &[b"Full", b"Calm", b"None"],
            );
        }
        f.push(Cmd::Clip { r: FULL });
        dots(f);
    }

    fn tiles(&self, f: &mut Frame, cx: &Ctx) {
        if self.second {
            // A tile opened: Look & glass, every control live.
            kit::large_title(
                f,
                cx,
                kit::BAND_TOP,
                b"Look & glass",
                b"Light and Dark are in the shade too",
                tint::WEATHER,
            );
            f.push(Cmd::Clip { r: VIEW });
            let mut y = VIEW.y + 6;
            y = head(f, cx, y, b"DESKTOP");
            y = heroes(f, cx, y, 126);
            y = head(f, cx, y, b"LOOK");
            chips(
                f,
                cx,
                Rect::new(MARGIN, y, WIDE, 44),
                &[b"Auto", b"Light", b"Dark"],
            );
            y += 56;
            y = head(f, cx, y, b"GLASS");
            let _ = glass(f, cx, y, false);
            f.push(Cmd::Clip { r: FULL });
            return;
        }
        kit::large_title(
            f,
            cx,
            kit::BAND_TOP,
            b"Settings",
            b"Pick a part",
            tint::WEATHER,
        );
        f.push(Cmd::Clip { r: VIEW });
        let mut y = VIEW.y + 6;
        y = heroes(f, cx, y, 64);
        let half = (WIDE - 12) / 2;
        for (k, (c, name, note)) in [
            (
                tint::WEATHER,
                &b"Look & glass"[..],
                &b"Light, Dark, the sliders"[..],
            ),
            (tint::CALENDAR, b"Wallpaper", b"Pictures, backgrounds"),
            (tint::NOTES, b"Sounds", b"Events and volumes"),
            (tint::CONTACTS, b"Screen & power", b"Light, battery, align"),
            (tint::TASKS, b"Buttons & lock", b"Keys, keyboard, PIN"),
            (tint::CALCULATOR, b"Connections", b"Wi-Fi, Bluetooth, PC"),
            (tint::CONTACTS, b"Your apps", b"Weather, Contacts..."),
            (tint::NOTES, b"About", b"Version, memory"),
        ]
        .iter()
        .enumerate()
        {
            let r = Rect::new(
                MARGIN + (k as u16 % 2) * (half + 12),
                y + (k as u16 / 2) * 86,
                half,
                78,
            );
            tile(f, cx, r, *c, name, note);
        }
        y += 4 * 86;
        let _ = y;
        f.push(Cmd::Clip { r: FULL });
    }
}

impl Program for Concept {
    fn title(&self) -> &'static str {
        match self.choice {
            Choice::System => "System",
            _ => "Settings",
        }
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        match self.choice {
            Choice::System => ("Agenda", "Today"),
            _ => ("Back", ""),
        }
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        match self.choice {
            Choice::One => self.one(f, cx),
            Choice::System => self.system_page(f, cx),
            Choice::Tiles => self.tiles(f, cx),
        }
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}
