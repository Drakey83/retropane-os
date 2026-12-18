//! The notification shade with its Light | Dark switch (R448; the owner's
//! pick of look sheet item 10, A, 2026-12-01, after his yes to a one-tap
//! toggle in the shade, item 8).
//!
//! Opened by a tap on the status bar (the title bar outside Start), over
//! any screen (Classic's C10 as recommended: no pull gesture under
//! Classic). It holds only what is built: the time and date, the look as
//! a two-way switch (as Weather settings' Appearance switch, so one control
//! is learned once) with what Auto does in words, and the reminders
//! waiting. A tap on LIGHT or DARK sets that look (Auto off: Weather
//! settings brings it back) through the 250 ms cross-fade, the shade left
//! open so the change is seen; the grip, the bar or a tap outside closes it
//! (that tap does nothing else). The D-pad opens it from the status bar,
//! a focus stop Right of Start, by Enter (R555). Open: Left and Right pick the look,
//! Enter or Up close; Home and the program buttons close it and go on. While it is open the touch
//! is the shade's alone, before the banner or an app.
//!
//! **All settings** (One Settings, the owner's pick A for R586,
//! 2026-12-07): a key beside the time opens Settings' home, the shade
//! closed. The D-pad reaches it by Up from the switch (it sits above it);
//! Up again closes, Down goes back to the switch, Enter opens Settings.
//! Shown only where the shell opens programs.
//!
//! **Rule 0:** Android's and iOS's shades are pulled down by a gesture and
//! hold a grid of tiles; Windows Mobile 5 had none (its bubbles took the
//! keys). A grid of tiles for one control promises controls that don't
//! exist yet; the switch shows both looks at once (a tile shows one state
//! and hides the other), and a tap on the bar is the one way a stylus
//! can't miss.

use rp_draw::{Cmd, Frame, Rect};
use rp_weather::Line;
use rp_weather::settings::Appearance;

use super::{Action, DIM, FOCUS, Input, Key, ON_TEXT, START, Shell, TEXT, W, panel};

/// Settings in [`rp_app::system::APPS`] (checked by the shell's tests).
pub(crate) const SETTINGS_APP: u8 = 5;

/// The shade's sheet: from under the title bar down, the screen's width.
pub const SHEET: Rect = Rect::new(0, 36, W, 348);
/// The status bar a tap opens it from (Start keeps its own).
pub const BAR: Rect = Rect::new(START.w, 0, W - START.w, 36);
/// The switch's halves' width and row.
const SEG_W: u16 = (W - 40) / 2;
const ROW_Y: u16 = SHEET.y + 124;
/// The grip at the sheet's foot (taller to tap than it looks).
pub const GRIP: Rect = Rect::new((W - 120) / 2, SHEET.y + SHEET.h - 28, 120, 28);

/// The open apps' row: its height, and its key under the look's switch (and
/// the recorder's row, where that shows).
pub const APPS_H: u16 = 72;
/// See [`APPS_H`].
#[must_use]
pub const fn apps_key(rec: bool) -> Rect {
    let under = if rec { super::recorder::ROW_H } else { 0 };
    Rect::new(20, SHEET.y + 224 + under, W - 40, 52)
}

/// The All settings key, right of the time (the time keeps the left half).
pub const SETTINGS_KEY: Rect = Rect::new(W - 20 - 160, SHEET.y + 40, 160, 48);

/// What a touch on the open shade went down on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    /// LIGHT (0) or DARK (1).
    Look(u8),
    /// The screen recorder's key (R554).
    Rec,
    /// All settings.
    Settings,
    /// The open apps: the task switcher (R479).
    Apps,
    /// The grip, the bar, or outside the sheet: closes.
    Close,
    /// The sheet elsewhere: nothing.
    Sheet,
}

/// The switch's half `i` (0 LIGHT, 1 DARK).
#[must_use]
pub const fn segment(i: u8) -> Rect {
    Rect::new(20 + i as u16 * SEG_W, ROW_Y, SEG_W, 52)
}

/// How much taller the sheet is for the rows shown.
const fn extra(rec: bool, apps: bool) -> u16 {
    (if rec { super::recorder::ROW_H } else { 0 }) + (if apps { APPS_H } else { 0 })
}

/// The sheet's foot moved down by `extra` (the recorder's row).
const fn lowered(r: Rect, extra: u16) -> Rect {
    Rect::new(r.x, r.y + extra, r.w, r.h)
}

fn part_at(x: u16, y: u16, rec: bool, settings: bool, apps: bool) -> Part {
    let extra = extra(rec, apps);
    let sheet = Rect::new(SHEET.x, SHEET.y, SHEET.w, SHEET.h + extra);
    if settings && SETTINGS_KEY.contains_point(x, y) {
        Part::Settings
    } else if segment(0).contains_point(x, y) {
        Part::Look(0)
    } else if segment(1).contains_point(x, y) {
        Part::Look(1)
    } else if rec && super::recorder::KEY.contains_point(x, y) {
        Part::Rec
    } else if apps && apps_key(rec).contains_point(x, y) {
        Part::Apps
    } else if sheet.contains_point(x, y) && !lowered(GRIP, extra).contains_point(x, y) {
        Part::Sheet
    } else {
        Part::Close
    }
}

impl Shell {
    /// Whether the shade is open.
    #[must_use]
    pub const fn shade_open(&self) -> bool {
        self.shade
    }

    pub(crate) fn set_shade(&mut self, open: bool) {
        if open != self.shade {
            self.shade = open;
            self.shade_down = None;
            self.shade_settings_focus = false;
            self.rec_key_focus(false);
            self.shade_apps_focus = false;
            if open {
                self.set_menu(false);
                self.place_menu = false;
                self.weather_menu = false;
                self.look_sheet = false;
                self.time_pick = None;
                self.set_focus(None);
            }
            // The whole screen: the page layer steps aside while it is
            // open (`layer_tab`), and back after.
            self.dirty(Rect::new(0, 0, W, super::H));
        }
    }

    /// The look set from the shade: fixed, Auto off.
    fn shade_look(&mut self, dark: bool) {
        let a = if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        if a != self.wset.appearance {
            self.set_look(a);
            self.settings_changed(false);
        }
        self.dirty(Rect::new(0, 0, W, super::H));
    }

    /// The All settings key pressed (a tap or Enter): the shade closed,
    /// Settings opened on its home.
    fn shade_settings(&mut self) -> Action {
        self.set_shade(false);
        Action::OpenProgram(SETTINGS_APP)
    }

    /// Whether the open apps' row shows: an app is open.
    fn apps_row(&self) -> bool {
        self.programs && !self.open_apps().apps().is_empty()
    }

    /// The D-pad's focus on the open apps' key.
    fn set_apps_focus(&mut self, on: bool) {
        if on != self.shade_apps_focus {
            self.shade_apps_focus = on;
            self.dirty(apps_key(self.rec_shown()));
            for i in 0..2 {
                self.dirty(segment(i));
            }
        }
    }

    /// The D-pad's focus on the All settings key.
    fn shade_settings_focus(&mut self, on: bool) {
        if on != self.shade_settings_focus {
            self.shade_settings_focus = on;
            self.dirty(SETTINGS_KEY);
            for i in 0..2 {
                self.dirty(segment(i));
            }
        }
    }

    /// A touch or key for the shade: all of them while it is open, a tap on
    /// the status bar while it is shut. `None`: not the shade's.
    pub(crate) fn shade_input(&mut self, e: Input) -> Option<Action> {
        if !self.shade {
            return match e {
                Input::PenDown { x, y } if BAR.contains_point(x, y) && !self.on_caption(x, y) => {
                    self.shade_down = Some(Part::Close);
                    Some(Action::Nothing)
                }
                Input::PenMove { .. } if self.shade_down.is_some() => Some(Action::Nothing),
                Input::PenUp { x, y } if self.shade_down.take().is_some() => {
                    if BAR.contains_point(x, y) {
                        self.set_shade(true);
                    }
                    Some(Action::Redraw)
                }
                _ => None,
            };
        }
        let rec = self.rec_shown();
        let keyed = self.programs;
        let on_key = self.rec_key_focused();
        let on_settings = self.shade_settings_focus;
        let apps = self.apps_row();
        let on_apps = self.shade_apps_focus;
        let at = |x, y| part_at(x, y, rec, keyed, apps);
        match e {
            Input::PenDown { x, y } => self.shade_down = Some(at(x, y)),
            Input::PenUp { x, y } => match self.shade_down.take() {
                Some(Part::Look(i)) if at(x, y) == Part::Look(i) => {
                    self.shade_look(i == 1);
                }
                Some(Part::Rec) if at(x, y) == Part::Rec => return Some(self.rec_key()),
                Some(Part::Apps) if at(x, y) == Part::Apps => {
                    return Some(self.open_switcher());
                }
                Some(Part::Settings) if at(x, y) == Part::Settings => {
                    return Some(self.shade_settings());
                }
                Some(Part::Close) if at(x, y) == Part::Close => self.set_shade(false),
                _ => {}
            },
            // All settings (above the switch): Up to it, Enter opens,
            // Down back to the switch, Up again closes.
            Input::Key(Key::Enter) if on_settings => return Some(self.shade_settings()),
            Input::Key(Key::Down) if on_settings => self.shade_settings_focus(false),
            Input::Key(Key::Left | Key::Right) if on_settings => {}
            Input::Key(Key::Up) if keyed && !on_key && !on_settings && !on_apps => {
                self.shade_settings_focus(true);
            }
            // The open apps (R479), the last row: Down to it, Up back to
            // the row above, Enter opens the switcher.
            Input::Key(Key::Enter) if on_apps => return Some(self.open_switcher()),
            Input::Key(Key::Up) if on_apps => {
                self.set_apps_focus(false);
                self.rec_key_focus(true);
            }
            Input::Key(Key::Left | Key::Right | Key::Down) if on_apps => {}
            Input::Key(Key::Down) if apps && (on_key || !rec) => {
                self.rec_key_focus(false);
                self.set_apps_focus(true);
            }
            // The record key (R554): Down from the switch, Up back to it.
            Input::Key(Key::Down) => self.rec_key_focus(true),
            Input::Key(Key::Up) if on_key => self.rec_key_focus(false),
            Input::Key(Key::Enter) if on_key => return Some(self.rec_key()),
            Input::Key(Key::Left | Key::Right) if on_key => {}
            Input::Key(Key::Left) => self.shade_look(false),
            Input::Key(Key::Right) => self.shade_look(true),
            Input::Key(Key::Enter | Key::Up) => self.set_shade(false),
            // Home and the program buttons close it and go on.
            Input::Key(Key::Home | Key::Calendar | Key::Contacts | Key::Record) => {
                self.set_shade(false);
                return None;
            }
            _ => {}
        }
        Some(Action::Redraw)
    }

    /// The shade over whatever is up (drawn last but the Start menu,
    /// which it closes).
    pub(crate) fn shade_scene(&self, f: &mut Frame) {
        if !self.shade {
            return;
        }
        let (ui, label, big) = (self.fonts.ui, self.fonts.label, self.fonts.big);
        let light = self.light();
        // The screen recorder's row in the previews (R554, recorder.rs).
        let rec = self.rec_shown();
        let apps = self.apps_row();
        let s = Rect::new(SHEET.x, SHEET.y, SHEET.w, SHEET.h + extra(rec, apps));
        // The banner's colour under the glass (it reads over any screen),
        // tinted over the screen rather than filled: a translucent fill
        // would set the wallpaper behind it (R755's fill audit).
        f.push(Cmd::Tint {
            r: s,
            color: super::APP_TITLE_LEFT,
        });
        panel::draw(f, s, self.glass, light);
        // The time large, the date under it.
        let t = self.time;
        let now = self.region.time(t.hour, t.minute, true);
        f.text(s.x + 20, s.y + 74, big, TEXT, now.as_bytes());
        let mut buf = [0u8; 32];
        let date = super::date_line(&mut buf, t, true);
        f.text(s.x + 22, s.y + 102, label, DIM, date);
        // The switch: LIGHT | DARK, the look on lit.
        for (i, name) in [&b"LIGHT"[..], b"DARK"].into_iter().enumerate() {
            let r = segment(i as u8);
            let lit = (i == 0) == light;
            self.segment(f, r, lit);
            let w = label.width(name);
            f.text(
                r.x + (r.w - w) / 2,
                r.y + 31,
                label,
                if lit { ON_TEXT } else { DIM },
                name,
            );
        }
        // All settings, right of the time.
        if self.programs {
            let k = SETTINGS_KEY;
            // The switch's unlit half: one key look on the sheet.
            self.segment(f, k, false);
            if self.shade_settings_focus {
                f.push(Cmd::Outline { r: k, color: FOCUS });
            }
            let name = b"ALL SETTINGS";
            let w = label.width(name);
            f.text(k.x + (k.w - w) / 2, k.y + 30, label, TEXT, name);
        }
        // What Auto does, in words.
        let at = |m: u16| self.region.time((m / 60) as u8, (m % 60) as u8, true);
        let (light_at, dark_at) = self.wset.schedule(self.wx.sun);
        let auto = if self.wset.appearance != Appearance::Auto {
            Line::new().push(b"AUTO IS OFF (WEATHER SETTINGS)")
        } else if self.night() {
            Line::new()
                .push(b"AUTO: LIGHT AT ")
                .push(at(light_at).as_bytes())
        } else {
            Line::new()
                .push(b"AUTO: DARK AT ")
                .push(at(dark_at).as_bytes())
        };
        f.text(s.x + 22, ROW_Y + 76, label, DIM, auto.as_bytes());
        if rec {
            self.rec_row(f);
        }
        if apps {
            let k = apps_key(rec);
            self.segment(f, k, false);
            if self.shade_apps_focus {
                f.push(Cmd::Outline { r: k, color: FOCUS });
            }
            f.text(k.x + 18, k.y + 32, label, TEXT, b"OPEN APPS");
            let open = self.open_apps();
            let n = open.apps().len();
            // the last used named, and how many more
            let last = open.apps().first().and_then(|&a| {
                rp_app::system::APPS
                    .get(usize::from(a))
                    .map(|s| s.as_bytes())
            });
            let mut note = Line::new().push(last.unwrap_or(b""));
            if n > 1 {
                note = note.push(b" + ").push(&[b'0' + (n as u8 - 1) % 10]);
            }
            let w = label.width(note.as_bytes());
            f.text(k.x + k.w - 18 - w, k.y + 32, label, DIM, note.as_bytes());
        }
        // The reminders waiting.
        let y = s.y + 232 + extra(rec, apps);
        f.push(Cmd::Tint {
            r: Rect::new(s.x + 20, y, s.w - 40, 1),
            color: DIM,
        });
        f.text(s.x + 22, y + 26, label, FOCUS, b"REMINDERS");
        self.shade_reminders(f, s.x + 22, y + 56, s.w - 44, ui, label);
        // The grip.
        f.push(Cmd::Tint {
            r: Rect::new(s.x + (s.w - 56) / 2, s.y + s.h - 12, 56, 4),
            color: DIM,
        });
    }
}
