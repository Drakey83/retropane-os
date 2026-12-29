//! One way into every app's menu and settings (R412, the ruling of
//! 2026-11-25, design A: docs/design/design-language.md "One way into every
//! app's menu and settings").
//!
//! Iterate, don't imitate (rule 0): Windows Mobile 5 put every app's menu
//! on its right softkey (the same in each app, but the softkey lost its
//! own job) with settings under Menu > Options; Android puts three dots at
//! the top right with Settings its last row; iOS has no one rule. Before
//! this every RetroPane app had its own way in (Contacts' bare dots, Notes'
//! Menu softkey, Calendar's CALENDARS word) and Tasks and Calculator none.
//! Ours: one glass key in one place in every app and screen, its sheet of
//! rows dropping under it, the screen's own actions first and then always
//! Settings and About, so where an app's settings live is learned once.
//! The softkeys keep their Windows Mobile jobs; the D-pad reaches the key
//! as any target (an app adds [`MORE`] to its hits) and walks the rows.
//!
//! The Settings page is one layout for every app ([`settings_title`],
//! [`setting_row`]): a large title, sections, rows of name, value and
//! chevron, each change applied as it is made (no Save).

use crate::kit::{self, DIM, KeyState, TEXT};
use crate::{Cmd, Ctx, Event, Frame, Key, MARGIN, Rect, WIDE};

/// The three-dot key: the same place in every app and screen.
pub const MORE: Rect = Rect::new(MARGIN + WIDE - 52, kit::BAND_TOP + 10, 52, 40);

/// A screen's actions at most (Settings and About come after them).
pub const ACTIONS: usize = 7;

/// The Settings page's rows' height and step.
const ROW_H: u16 = 50;
const STEP: u16 = 56;
/// The menu's rows (list rows parted by hairlines, R468) and the gap
/// before Settings.
const MENU_ROW: u16 = 52;
const MENU_GAP: u16 = 6;
/// The menu: one glass panel hanging under the key, its right edge the
/// key's.
const SHEET_W: u16 = 300;
const SHEET_X: u16 = MARGIN + WIDE - SHEET_W;
const SHEET_Y: u16 = kit::BAND_TOP + kit::TITLE_BAND + 2;

/// One of a screen's actions: its word and the line under it.
#[derive(Clone, Copy, Debug)]
pub struct Action<'a> {
    /// What it does ("Import contacts").
    pub word: &'a [u8],
    /// A few words more (".vcf from the card or your PC"); may be empty.
    pub note: &'a [u8],
}

impl<'a> Action<'a> {
    /// An action and its note.
    #[must_use]
    pub const fn new(word: &'a [u8], note: &'a [u8]) -> Self {
        Self { word, note }
    }
}

/// What a pick in the menu was.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    /// The screen's action `i` (in the order the screen gave them).
    Action(u8),
    /// The app's Settings page.
    Settings,
    /// The app's About page.
    About,
}

/// The menu's answer to an event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// Not the menu's: the screen handles it.
    Not,
    /// The menu took it (opened, moved, closed): draw again.
    Redraw,
    /// The menu took it and nothing changed.
    Nothing,
    /// A row was picked (the menu has closed).
    Picked(Pick),
}

/// The menu's state: an app keeps one.
#[derive(Clone, Copy, Default, Debug)]
pub struct Menu {
    open: bool,
    /// The row in the blue glow (the D-pad's, or the one under the pen).
    chosen: u8,
    /// The screen's actions at the last draw.
    actions: u8,
    /// A pen went down on the key or the sheet (its lift is the menu's).
    down: bool,
    /// The screen shows no three-dot key: its right softkey opens the menu
    /// (Music's Now Playing, where the tonearm stands in the key's place).
    keyless: bool,
    /// The actions alone, no Settings and About after them: the menu of one
    /// thing on a page that has no settings of its own (a game, R682).
    alone: bool,
}

impl Menu {
    /// Closed.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            open: false,
            chosen: 0,
            actions: 0,
            down: false,
            keyless: false,
            alone: false,
        }
    }

    /// Closed, its rows the screen's actions alone.
    #[must_use]
    pub const fn alone() -> Self {
        let mut m = Self::new();
        m.alone = true;
        m
    }

    /// Settings and About, where they are.
    const fn tail(&self) -> u8 {
        if self.alone { 0 } else { 2 }
    }

    /// The sheet as this menu has it.
    const fn own_sheet(&self) -> Rect {
        let mut r = Self::sheet(self.actions);
        if self.alone {
            r.h -= 2 * MENU_ROW + MENU_GAP;
        }
        r
    }

    /// Whether the three-dot key is on this screen (at every draw).
    pub fn keyed(&mut self, yes: bool) {
        self.keyless = !yes;
    }

    /// Whether the sheet is up.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Opens it (the row chosen the first: Settings when the screen has no
    /// actions).
    pub fn open(&mut self) {
        self.open = true;
        self.chosen = 0;
    }

    /// Closes it.
    pub fn close(&mut self) {
        self.open = false;
        self.down = false;
    }

    /// Row `k`'s rectangle on the sheet, for `actions` actions (a gap
    /// before Settings).
    #[must_use]
    pub const fn row(actions: u8, k: u8) -> Rect {
        let gap = if k >= actions && actions > 0 {
            MENU_GAP
        } else {
            0
        };
        Rect::new(
            SHEET_X + 6,
            SHEET_Y + 4 + k as u16 * MENU_ROW + gap,
            SHEET_W - 12,
            MENU_ROW - 4,
        )
    }

    /// The sheet's rectangle for `actions` actions.
    #[must_use]
    pub const fn sheet(actions: u8) -> Rect {
        let rows = actions as u16 + 2;
        let gap = if actions > 0 { MENU_GAP } else { 0 };
        Rect::new(SHEET_X, SHEET_Y, SHEET_W, 8 + rows * MENU_ROW + gap)
    }

    /// The three-dot key, where every app has it: a glyph that belongs to
    /// the app's top (its card, row or band), lit with the blue glow only
    /// while pressed or open (R468, the pick A 2026-12-03: the gel key
    /// always drawn looked laid on the apps).
    pub fn key(&self, f: &mut Frame, cx: &Ctx) {
        if self.keyless {
            return;
        }
        // a glass key at all times, lit while its sheet is open
        // (2026-12-18, the picture of Music's Up Next)
        let state = if self.open || self.down {
            KeyState::On
        } else {
            KeyState::Rest
        };
        kit::key(f, cx, MORE, state);
        let x0 = MORE.x + MORE.w / 2 - 12;
        let y0 = MORE.y + MORE.h / 2 - 2;
        for k in 0..3u16 {
            f.push(Cmd::Tint {
                r: Rect::new(x0 + k * 10, y0, 5, 5),
                color: TEXT,
            });
        }
    }

    /// The menu over the screen, when up: one glass panel of rows under
    /// the key (the screen left as it is: no scrim, as Android's and iOS's
    /// menus), `actions` then Settings and About after a divider, the
    /// chosen row in the blue glow. `app` names the Settings row's note
    /// ("Contacts' own page"). Drawn last, over everything.
    pub fn draw(&mut self, f: &mut Frame, cx: &Ctx, actions: &[Action], app: &[u8]) {
        let n = actions.len().min(ACTIONS) as u8;
        self.actions = n;
        if !self.open {
            return;
        }
        self.key(f, cx);
        let sheet = self.own_sheet();
        kit::panel(f, cx, sheet);
        let mut note = [0u8; 40];
        let mut nn = 0;
        for &c in app.iter().chain(b"'s own page") {
            if nn < note.len() {
                note[nn] = c;
                nn += 1;
            }
        }
        // "Contacts' own page": a name ending in s takes the apostrophe
        // alone.
        if app.last() == Some(&b's') && nn > app.len() + 1 {
            note.copy_within(app.len() + 2..nn, app.len() + 1);
            nn -= 1;
        }
        let tail = [
            Action::new(b"Settings", &note[..nn]),
            Action::new(b"About", b"Version, credits"),
        ];
        for (k, a) in actions[..usize::from(n)]
            .iter()
            .chain(&tail[..usize::from(self.tail())])
            .enumerate()
        {
            let k = k as u8;
            let r = Self::row(n, k);
            if k == self.chosen {
                kit::key(f, cx, r, KeyState::On);
            } else if k > 0 && k != self.chosen + 1 {
                // A hairline between rows; the divider before Settings
                // stronger.
                let (y, a) = if k == n && n > 0 {
                    (r.y - MENU_GAP / 2 - 2, 0x70)
                } else {
                    (r.y - 2, 0x28)
                };
                f.push(Cmd::Tint {
                    r: Rect::new(r.x + 10, y, r.w - 20, 1),
                    color: kit::alpha(TEXT, a),
                });
            }
            if a.note.is_empty() {
                kit::text(f, r.x + 12, r.y + 30, cx.fonts.ui, TEXT, a.word);
            } else {
                kit::text(f, r.x + 12, r.y + 21, cx.fonts.ui, TEXT, a.word);
                kit::fitted(f, r.x + 12, r.y + 40, cx.fonts.label, DIM, a.note, r.w - 24);
            }
        }
    }

    fn pick(&self, k: u8) -> Pick {
        if k < self.actions {
            Pick::Action(k)
        } else if k == self.actions {
            Pick::Settings
        } else {
            Pick::About
        }
    }

    fn row_at(&self, x: u16, y: u16) -> Option<u8> {
        (0..self.actions + self.tail()).find(|&k| Self::row(self.actions, k).contains_point(x, y))
    }

    /// The menu's share of an event: the key's tap opens it; while it is
    /// up it takes every event (a row's tap picks it, a tap elsewhere or
    /// Back closes it, the D-pad walks the rows and its centre picks).
    pub fn event(&mut self, e: Event) -> Answer {
        if !self.open {
            if self.keyless {
                return Answer::Not;
            }
            return match e {
                Event::PenDown { x, y } if MORE.contains_point(x, y) => {
                    self.down = true;
                    Answer::Nothing
                }
                Event::PenUp { x, y } if self.down || MORE.contains_point(x, y) => {
                    self.down = false;
                    if MORE.contains_point(x, y) {
                        self.open();
                        Answer::Redraw
                    } else {
                        Answer::Nothing
                    }
                }
                // (a new touch elsewhere: the last one's lift was lost)
                Event::PenDown { .. } => {
                    self.down = false;
                    Answer::Not
                }
                Event::PenMove { .. } if self.down => Answer::Nothing,
                _ => Answer::Not,
            };
        }
        let last = (self.actions + self.tail()).saturating_sub(1);
        match e {
            Event::PenDown { x, y } => {
                self.down = true;
                match self.row_at(x, y) {
                    Some(k) if k != self.chosen => {
                        self.chosen = k;
                        Answer::Redraw
                    }
                    _ => Answer::Nothing,
                }
            }
            Event::PenMove { x, y } => match self.row_at(x, y) {
                Some(k) if k != self.chosen => {
                    self.chosen = k;
                    Answer::Redraw
                }
                _ => Answer::Nothing,
            },
            // A lift alone counts (the D-pad's centre taps as a lift).
            Event::PenUp { x, y } => {
                self.down = false;
                match self.row_at(x, y) {
                    Some(k) => {
                        self.close();
                        Answer::Picked(self.pick(k))
                    }
                    // The key again, or anywhere off the sheet: closed.
                    None if !self.own_sheet().contains_point(x, y) => {
                        self.close();
                        Answer::Redraw
                    }
                    None => Answer::Nothing,
                }
            }
            Event::Key(Key::Up) => {
                self.chosen = self.chosen.checked_sub(1).unwrap_or(last);
                Answer::Redraw
            }
            Event::Key(Key::Down) => {
                self.chosen = if self.chosen >= last {
                    0
                } else {
                    self.chosen + 1
                };
                Answer::Redraw
            }
            Event::Key(Key::Enter) => {
                let k = self.chosen;
                self.close();
                Answer::Picked(self.pick(k))
            }
            Event::Key(Key::SoftLeft | Key::App) => {
                self.close();
                Answer::Redraw
            }
            _ => Answer::Nothing,
        }
    }
}

/// The Settings page's title (one layout for every app): where its first
/// section goes.
pub fn settings_title(f: &mut Frame, cx: &Ctx, app: &[u8], tint: crate::Argb) -> u16 {
    let mut s = [0u8; 48];
    let mut n = 0;
    for &c in app.iter().chain(b": applied as you change them") {
        if n < s.len() {
            s[n] = c;
            n += 1;
        }
    }
    // R663: what the page is, said again: gone in the plain look
    let sum: &[u8] = if kit::plain() { b"" } else { &s[..n] };
    kit::large_title(f, cx, 36, b"Settings", sum, tint) + 12
}

/// Where [`settings_title`] ends (every app's: one title).
pub const SETTINGS_TOP: u16 = 36 + kit::TITLE_BAND + 12;

/// A section's label on the Settings page at `y`: where its rows start.
pub fn setting_section(f: &mut Frame, cx: &Ctx, y: u16, label: &[u8], tint: crate::Argb) -> u16 {
    kit::section(f, cx, y, label, tint);
    y + 26
}

/// One setting at `y`: its name, its value and a chevron (a tap steps or
/// opens it). Its rectangle, for the screen's hits; the next row's `y` is
/// `y + ROW_STEP`.
pub fn setting_row(
    f: &mut Frame,
    cx: &Ctx,
    y: u16,
    word: &[u8],
    value: &[u8],
    focused: bool,
) -> Rect {
    let r = Rect::new(MARGIN, y, WIDE, ROW_H);
    if focused {
        kit::key(f, cx, r, KeyState::On);
    } else {
        kit::panel(f, cx, r);
    }
    kit::text(f, r.x + 14, r.y + 31, cx.fonts.ui, TEXT, word);
    kit::right(f, r.right() - 30, r.y + 31, cx.fonts.ui, DIM, value);
    kit::text(f, r.right() - 20, r.y + 31, cx.fonts.ui, DIM, b">");
    r
}

/// A Settings row's step.
pub const ROW_STEP: u16 = STEP;

/// The About page, one layout for every app: the app's name, its version
/// and its credits (lines).
pub fn about(f: &mut Frame, cx: &Ctx, app: &[u8], tint: crate::Argb, lines: &[&[u8]]) {
    let y = kit::large_title(f, cx, 36, app, b"RetroPane OS", tint) + 20;
    let mut v = [0u8; 32];
    let mut n = 0;
    for &c in b"Version "
        .iter()
        .chain(env!("CARGO_PKG_VERSION").as_bytes())
    {
        if n < v.len() {
            v[n] = c;
            n += 1;
        }
    }
    let h = 40 + lines.len() as u16 * 26;
    kit::panel(f, cx, Rect::new(MARGIN, y, WIDE, h));
    kit::text(f, MARGIN + 14, y + 28, cx.fonts.ui, TEXT, &v[..n]);
    for (k, l) in lines.iter().enumerate() {
        kit::fitted(
            f,
            MARGIN + 14,
            y + 54 + k as u16 * 26,
            cx.fonts.label,
            DIM,
            l,
            WIDE - 28,
        );
    }
}

/// An app's settings, kept in the store as a `Data` record named
/// `settings:<app>` holding one byte a setting (so a later version that
/// adds a setting reads an older record: the bytes past its end are the
/// defaults). Read into `vals` (left as they are when there is no record):
/// whether there was one.
pub fn load(cx: &Ctx, app: &[u8], vals: &mut [u8]) -> bool {
    let Some(cell) = cx.pim else {
        return asked(app, vals);
    };
    let Ok(guard) = cell.try_borrow() else {
        return false;
    };
    let Some(store) = guard.as_ref() else {
        return false;
    };
    load_from(store, app, vals)
}

/// [`load`] from the store itself (the OS's own loop: R763's music
/// buttons read where the button is pressed, the app never needed open).
pub fn load_from(store: &rp_pim::store::Store, app: &[u8], vals: &mut [u8]) -> bool {
    use rp_pim::store::{Kind, tag};
    let mut name = [0u8; 32];
    let n = settings_name(app, &mut name);
    let Some(r) = store
        .all(Kind::Data)
        .find(|r| r.text(tag::NAME) == &name[..n])
    else {
        return false;
    };
    let t = r.text(tag::TEXT);
    let k = t.len().min(vals.len());
    vals[..k].copy_from_slice(&t[..k]);
    true
}

/// Keeps `vals` as app `app`'s settings (a change applied as it is made):
/// whether the store took it.
pub fn save(cx: &Ctx, app: &[u8], vals: &[u8]) -> bool {
    let Some(cell) = cx.pim else {
        return asked_to_keep(app, vals);
    };
    let Ok(mut guard) = cell.try_borrow_mut() else {
        return false;
    };
    let Some(store) = guard.as_mut() else {
        return false;
    };
    // an app that may only read the records (Pages, the Music card's
    // saves: a fault once, kit os-0041) asks the OS, which writes them
    // once the call is over (R844)
    if store.read_only() {
        return asked_to_keep(app, vals);
    }
    save_to(store, app, vals)
}

/// [`save`] to the store itself (the OS answering an app that isn't given
/// the organizer).
pub fn save_to(store: &mut rp_pim::store::Store, app: &[u8], vals: &[u8]) -> bool {
    use rp_pim::store::{Kind, tag};
    let mut name = [0u8; 32];
    let n = settings_name(app, &mut name);
    let had = store
        .all(Kind::Data)
        .find(|r| r.text(tag::NAME) == &name[..n]);
    // (kept already: Music and its card both keep the song playing, and a
    // record written again is a card written again)
    if had.as_ref().is_some_and(|r| r.text(tag::TEXT) == vals) {
        return true;
    }
    let id = had.map(|r| r.id);
    store
        .put(
            Kind::Data,
            id,
            &[(tag::NAME, &name[..n]), (tag::TEXT, vals)],
        )
        .is_ok()
}

/// [`load`] by an app that isn't given the organizer: the OS is asked.
fn asked(app: &[u8], vals: &mut [u8]) -> bool {
    #[cfg(target_os = "none")]
    return rp_hal_user::app::kept_load(app, vals);
    #[cfg(not(target_os = "none"))]
    {
        let _ = (app, vals);
        false
    }
}

/// [`save`] by such an app.
fn asked_to_keep(app: &[u8], vals: &[u8]) -> bool {
    #[cfg(target_os = "none")]
    return rp_hal_user::app::kept_save(app, vals);
    #[cfg(not(target_os = "none"))]
    {
        let _ = (app, vals);
        false
    }
}

/// `settings:<app>` into `out`: its length.
pub fn settings_name(app: &[u8], out: &mut [u8; 32]) -> usize {
    let mut n = 0;
    for &c in b"settings:".iter().chain(app) {
        if n < out.len() {
            out[n] = c;
            n += 1;
        }
    }
    n
}

/// How an alert rings (R411): a byte of an app's settings and of an
/// alert's record (`tag::RING`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ring {
    /// One chime.
    Chime = 0,
    /// Rising, until STOP or a snooze; missed after 5 minutes.
    Alarm = 1,
}

impl Ring {
    /// From its byte (anything else: a chime).
    #[must_use]
    pub const fn of(b: u8) -> Self {
        if b == 1 { Self::Alarm } else { Self::Chime }
    }
}

/// The six tones' names, in `rp_audio::chime::TONES`' order.
pub const TONE_NAMES: [&[u8]; 6] = [
    b"Glass chime",
    b"Morning bells",
    b"Soft marimba",
    b"Rising pulse",
    b"Old phone",
    b"Classic beep",
];

/// One setting of an app's Settings page: its section, its name and the
/// values a tap steps through (its byte in the app's settings is the
/// value's index).
#[derive(Clone, Copy, Debug)]
pub struct Setting {
    /// The section it is listed under ("BIRTHDAY REMINDERS").
    pub section: &'static [u8],
    /// Its name ("Rings").
    pub word: &'static [u8],
    /// Its values, in the order a tap steps them.
    pub options: &'static [&'static [u8]],
    /// A tone's setting: a tap plays the tone chosen (R411: tap to hear).
    pub tone: bool,
}

/// The Ring setting's values (R411).
pub const RING_OPTIONS: [&[u8]; 2] = [b"Chime once", b"As an alarm, until I stop it"];

/// An app's Settings page: one layout for every app. Its rows' rectangles
/// go into `rows` (one a setting, for taps and the D-pad), `focus` the row
/// the D-pad is on.
// Every app's page is these eight: the layout's inputs, none grouped
// elsewhere.
#[allow(clippy::too_many_arguments)]
pub fn settings_page(
    f: &mut Frame,
    cx: &Ctx,
    app: &[u8],
    tint: crate::Argb,
    list: &[Setting],
    vals: &[u8],
    focus: Option<usize>,
    rows: &mut [Rect],
) {
    let mut y = settings_title(f, cx, app, tint);
    let mut section: &[u8] = b"";
    for (k, s) in list.iter().enumerate().take(rows.len()) {
        if s.section != section {
            section = s.section;
            y = setting_section(f, cx, y, section, tint);
        }
        let v = usize::from(vals.get(k).copied().unwrap_or(0)).min(s.options.len() - 1);
        rows[k] = setting_row(f, cx, y, s.word, s.options[v], focus == Some(k));
        y += ROW_STEP;
    }
    // R763: Music's eight rows ran past the foot, its last out of reach:
    // a page that can't fit says so in every app's tests (it takes
    // [`settings_page_in`], which scrolls)
    debug_assert!(
        y <= kit::FOOT.y + kit::FOOT.h,
        "{}'s Settings run past the screen: use settings_page_in",
        core::str::from_utf8(app).unwrap_or("?")
    );
}

/// The Settings page in a list that scrolls under its fixed title (R763:
/// any number of rows, every one reachable by the stylus's drag and by
/// the D-pad, whose focus is kept in view). `rows` are the rows' hits on
/// screen, cut to the list's window (empty when out of it). The caller
/// passes its touches to [`settings_scroll`] first.
#[allow(clippy::too_many_arguments)]
pub fn settings_page_in(
    f: &mut Frame,
    cx: &Ctx,
    app: &[u8],
    tint: crate::Argb,
    list: &[Setting],
    vals: &[u8],
    focus: Option<usize>,
    rows: &mut [Rect],
    sl: &mut crate::scroll::List,
) {
    let y0 = settings_title(f, cx, app, tint);
    let view = settings_view(y0);
    // the content's height, and the focused row's place in it
    let (mut h, mut section, mut at) = (0i32, &b""[..], None);
    for (k, s) in list.iter().enumerate().take(rows.len()) {
        if s.section != section {
            section = s.section;
            h += 26;
        }
        if focus == Some(k) {
            at = Some(h);
        }
        h += i32::from(ROW_STEP);
    }
    sl.fit(h as u16 + 8, view.h);
    if let Some(a) = at {
        sl.show(a, i32::from(ROW_H), i32::from(view.h));
    }
    let outer = sl.window(f, view);
    let top = i32::from(view.y) - sl.offset();
    let (mut c, mut section) = (0i32, &b""[..]);
    let on = |y: i32| (0..640 - i32::from(ROW_H)).contains(&y).then_some(y as u16);
    for (k, s) in list.iter().enumerate().take(rows.len()) {
        if s.section != section {
            section = s.section;
            if let Some(y) = on(top + c) {
                setting_section(f, cx, y, section, tint);
            }
            c += 26;
        }
        let v = usize::from(vals.get(k).copied().unwrap_or(0)).min(s.options.len() - 1);
        rows[k] = match on(top + c) {
            Some(y) => {
                setting_row(f, cx, y, s.word, s.options[v], focus == Some(k)).intersect(&view)
            }
            None => Rect::new(0, 0, 0, 0),
        };
        c += i32::from(ROW_STEP);
    }
    sl.close(f, cx, view, outer);
}

/// The scrolling Settings list's window, under a title ending at `y0`.
fn settings_view(y0: u16) -> Rect {
    Rect::new(0, y0, crate::W, kit::FOOT.y + kit::FOOT.h - y0)
}

/// A touch for [`settings_page_in`]'s list: a drag scrolls it
/// (`Some(None)`: draw, and animate while it moves), a tap comes back as
/// its point (`Some(Some)`) for [`settings_tap`]; `None`: not the list's.
pub fn settings_scroll(
    sl: &mut crate::scroll::List,
    e: crate::Event,
    ms: u32,
) -> Option<Option<(u16, u16)>> {
    // the title's height is the same on every page: its end, as drawn
    let view = settings_view(SETTINGS_TOP);
    match sl.event(e, view, ms) {
        crate::scroll::Answer::Not => None,
        crate::scroll::Answer::Tap(x, y) => Some(Some((x, y))),
        crate::scroll::Answer::Nothing | crate::scroll::Answer::Moved => Some(None),
    }
}

/// A tap on the Settings page at (`x`, `y`): the setting tapped stepped to
/// its next value. Which one, if any.
pub fn settings_tap(
    list: &[Setting],
    vals: &mut [u8],
    rows: &[Rect],
    x: u16,
    y: u16,
) -> Option<usize> {
    let k = rows
        .iter()
        .take(list.len())
        .position(|r| r.contains_point(x, y))?;
    let n = list[k].options.len() as u8;
    if let Some(v) = vals.get_mut(k) {
        *v = (*v + 1) % n.max(1);
    }
    Some(k)
}

/// Where the alert picker's parts are, as drawn ([`alert_page`]): the
/// When chips (if shown), the two Rings chips, the six tones.
#[derive(Clone, Copy, Default, Debug)]
pub struct AlertRects {
    /// The When row (empty when not shown).
    pub when: Rect,
    /// How many When chips.
    pub when_n: u8,
    /// The Rings row.
    pub rings: Rect,
    /// The tones' keys.
    pub tones: [Rect; 6],
}

/// What a tap on the alert picker hit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AlertTap {
    /// When chip `k`.
    When(u8),
    /// Rings: 0 a chime once, 1 an alarm.
    Ring(u8),
    /// Tone `k` (play it).
    Tone(u8),
}

impl AlertRects {
    /// What a tap at (`x`, `y`) hits.
    #[must_use]
    pub fn at(&self, x: u16, y: u16) -> Option<AlertTap> {
        if self.when_n > 0 && self.when.contains_point(x, y) {
            let k = (x.saturating_sub(self.when.x)) * u16::from(self.when_n) / self.when.w.max(1);
            return Some(AlertTap::When((k as u8).min(self.when_n - 1)));
        }
        if self.rings.contains_point(x, y) {
            return Some(AlertTap::Ring(u8::from(
                x >= self.rings.x + self.rings.w / 2,
            )));
        }
        self.tones
            .iter()
            .position(|r| r.contains_point(x, y))
            .map(|k| AlertTap::Tone(k as u8))
    }

    /// Every key on the picker, as drawn, for the D-pad.
    pub fn targets(&self) -> impl Iterator<Item = Rect> + '_ {
        let n = usize::from(self.when_n);
        (0..n)
            .map(move |k| kit::chip(self.when, n, k))
            .chain((0..2).map(|k| kit::chip(self.rings, 2, k)))
            .chain(self.tones)
    }

    /// An event on the picker, by the stylus or the D-pad alike (R689: the
    /// D-pad reached nothing here): what was pressed, or whether to draw
    /// the ring's move.
    pub fn event(&self, e: Event, focus: &mut kit::Focus) -> Result<AlertTap, crate::Reply> {
        let at = match e {
            Event::PenDown { .. } => {
                focus.clear();
                None
            }
            Event::PenUp { x, y } => Some((x, y)),
            Event::Key(Key::Enter) => focus.point(),
            Event::Key(k) if focus.step(k, self.targets()) => return Err(crate::Reply::Redraw),
            _ => None,
        };
        at.and_then(|(x, y)| self.at(x, y))
            .ok_or(crate::Reply::Nothing)
    }
}

/// One alert's picker (R411, the pick `r411-alarm-pick`): what it is for
/// under the title, When (chips, several on, when the app has them), Rings
/// (Chime once or As an alarm) and the six tones, each played as it is
/// tapped.
pub fn alert_page(
    f: &mut Frame,
    cx: &Ctx,
    tint: crate::Argb,
    what: &[u8],
    when: Option<(&[&[u8]], u8)>,
    ring: u8,
    tone: u8,
) -> AlertRects {
    let mut out = AlertRects::default();
    let mut y = kit::large_title(f, cx, 36, b"Alert", what, tint) + 12;
    if let Some((words, on)) = when {
        kit::section(f, cx, y, b"WHEN", tint);
        y += 26;
        let r = Rect::new(MARGIN, y, WIDE, 44);
        for (k, w) in words.iter().enumerate() {
            kit::gel(f, cx, kit::chip(r, words.len(), k), w, on & (1 << k) != 0);
        }
        out.when = r;
        out.when_n = words.len() as u8;
        y += 60;
    }
    kit::section(f, cx, y, b"RINGS", tint);
    y += 26;
    let r = Rect::new(MARGIN, y, WIDE, 44);
    kit::chips(
        f,
        cx,
        r,
        &[b"CHIME ONCE", b"AS AN ALARM"],
        usize::from(ring.min(1)),
        tint,
    );
    out.rings = r;
    kit::text(
        f,
        MARGIN + 4,
        y + 66,
        cx.fonts.label,
        DIM,
        if ring == 1 {
            b"SOFT, THEN LOUDER, UNTIL STOP OR SNOOZE"
        } else {
            b"ONE CHIME, THEN THE BANNER WAITS"
        },
    );
    y += 84;
    kit::section(f, cx, y, b"SOUND (TAP TO HEAR)", tint);
    y += 26;
    for (k, name) in TONE_NAMES.iter().enumerate() {
        let (col, row) = ((k % 2) as u16, (k / 2) as u16);
        let r = Rect::new(
            MARGIN + col * (WIDE / 2 + 4),
            y + row * 54,
            WIDE / 2 - 4,
            46,
        );
        kit::key(
            f,
            cx,
            r,
            if k == usize::from(tone) {
                KeyState::On
            } else {
                KeyState::Rest
            },
        );
        kit::text(f, r.x + 14, r.y + 29, cx.fonts.ui, TEXT, name);
        out.tones[k] = r;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(m: &mut Menu, r: Rect) -> Answer {
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        let _ = m.event(Event::PenDown { x, y });
        m.event(Event::PenUp { x, y })
    }

    #[test]
    fn the_key_opens_it_a_row_picks_and_settings_and_about_come_last() {
        let mut m = Menu::new();
        m.actions = 2;
        assert_eq!(tap(&mut m, MORE), Answer::Redraw);
        assert!(m.is_open());
        assert_eq!(
            tap(&mut m, Menu::row(2, 1)),
            Answer::Picked(Pick::Action(1))
        );
        assert!(!m.is_open());
        m.open();
        let r = Menu::row(2, 2);
        let (x, y) = (r.x + 4, r.y + 4);
        m.event(Event::PenDown { x, y });
        assert_eq!(
            m.event(Event::PenUp { x, y }),
            Answer::Picked(Pick::Settings)
        );
        m.open();
        let r = Menu::row(2, 3);
        let (x, y) = (r.x + 4, r.y + 4);
        m.event(Event::PenDown { x, y });
        assert_eq!(m.event(Event::PenUp { x, y }), Answer::Picked(Pick::About));
    }

    #[test]
    fn a_tap_off_the_sheet_or_back_closes_it_and_the_screen_never_sees_it() {
        let mut m = Menu::new();
        m.actions = 0;
        m.open();
        assert_eq!(
            m.event(Event::PenDown { x: 40, y: 500 }),
            Answer::Nothing,
            "the screen under it gets nothing"
        );
        assert_eq!(m.event(Event::PenUp { x: 40, y: 500 }), Answer::Redraw);
        assert!(!m.is_open());
        m.open();
        assert_eq!(m.event(Event::Key(Key::SoftLeft)), Answer::Redraw);
        assert!(!m.is_open());
        // Closed, the screen's own events pass.
        assert_eq!(m.event(Event::PenDown { x: 40, y: 500 }), Answer::Not);
        assert_eq!(m.event(Event::Key(Key::SoftLeft)), Answer::Not);
    }

    #[test]
    fn the_d_pad_walks_round_the_rows_and_its_centre_picks() {
        let mut m = Menu::new();
        m.actions = 1;
        m.open();
        m.event(Event::Key(Key::Down));
        assert_eq!(
            m.event(Event::Key(Key::Enter)),
            Answer::Picked(Pick::Settings)
        );
        m.open();
        m.event(Event::Key(Key::Up));
        assert_eq!(m.event(Event::Key(Key::Enter)), Answer::Picked(Pick::About));
    }

    #[test]
    fn every_row_fits_on_the_sheet_and_the_sheet_above_the_softkeys() {
        for n in 0..=ACTIONS as u8 {
            let s = Menu::sheet(n);
            assert!(s.y + s.h <= 600, "{n} actions");
            for k in 0..n + 2 {
                let r = Menu::row(n, k);
                assert!(r.y >= s.y && r.y + r.h <= s.y + s.h, "{n} {k}");
            }
        }
    }
}
