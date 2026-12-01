//! One way into every app's menu and settings (R412), and reminders that
//! ring like an alarm with a sound the user picks (R411). Concept screens
//! for `cargo xtask ui-preview`, drawn by the shell and the image's own 2D
//! renderer with the kit's pieces only (glass panels, gel keys, the blue
//! glow), so each is what the X51v can draw.
//!
//! The owner on the X51v, run today-0015 and today-0016: "none of these
//! Menu or settings options have a universal setup in these apps ... they
//! should share a 3 dot menu button or something that lets you know how to
//! access it universally, study how other modern apps address this"; and
//! "the notification chime should be editable and be more like an alarm
//! not just a one time chime, see how other mobile OS handle things like
//! this".
//!
//! Iterate, don't imitate (rule 0). How others do the menu:
//! - **Windows Mobile 5/6**: every app's right softkey is "Menu", a list
//!   rising from the bottom right; settings are Menu > Options. The same in
//!   every app (its strength), but it costs the softkey a job.
//! - **Android (Material 3)**: a "more" key (three dots) at the top right
//!   of the app bar on every screen; Settings is its last row. Learned
//!   once, found everywhere.
//! - **iOS**: no one rule: a "..." key at the top right opening a pull-down
//!   menu in many apps; settings in the app or in the system's Settings.
//! - **Windows 11**: "..." (See more) at the top right; Settings a gear.
//! - **Ours today**: Contacts has three dots with no word beside its
//!   search; Notes' Menu is its right softkey; Calendar's CALENDARS is a
//!   word in its corner; Tasks and Calculator have none.
//!
//! Ours: one kit part, the same in every app and on every screen: the
//! three-dot glass key at the top right (where Contacts' is), its menu a
//! glass sheet of rows: the screen's own actions first, then always
//! **Settings** (the app's own page, one layout for every app) and
//! **About**, so where settings live is learned once. The D-pad reaches it
//! as any key; the softkeys keep their Windows Mobile jobs. Three ways it
//! could open (A, B, C) for the owner's pick.
//!
//! How others ring a reminder:
//! - **Windows Mobile 5**: Sounds & Notifications, per kind of event:
//!   play a sound (a .wav), **repeat** it, vibrate, flash the light,
//!   show a message; one setting for all reminders.
//! - **iOS**: Calendar and Reminders chime once; the Clock's alarms ring
//!   until stopped, a tone picked per alarm, snooze 9 minutes; iOS 26's
//!   AlarmKit lets an app's reminder ring as an alarm.
//! - **Android**: a sound per notification channel; Samsung and Google
//!   Calendar offer an alarm-style reminder that rings until dismissed.
//!
//! Ours: each alert chooses how it rings, Chime (once) or Alarm (rings
//! until STOP or SNOOZE, soft at first and rising over 30 s so it never
//! startles, the notification light flashing as Windows Mobile's did,
//! stopping by itself after 5 minutes and saying it was missed), and its
//! sound from tones our synthesizer makes (rp_audio::chime: no sound
//! files, any tone, 0 bytes stored, each played as it is tapped). The
//! default for each app in its Settings; any alert may differ.

use rp_app::kit::{self, DIM, KeyState, TEXT, tint};
use rp_app::{Argb, Cmd, Ctx, Frame, MARGIN, Program, Rect, WIDE};

/// The three-dot key: the same place in every app (Contacts' today).
const MORE: Rect = Rect::new(MARGIN + WIDE - 52, 44, 52, 40);

/// The three dots on a key.
fn dots(f: &mut Frame, r: Rect) {
    for k in 0..3u16 {
        f.push(Cmd::Fill {
            r: Rect::new(r.x + 16 + k * 8, r.y + 18, 4, 4),
            color: TEXT,
        });
    }
}

/// The screen behind: a Contacts list (search, the three-dot key, rows).
fn behind(f: &mut Frame, cx: &Ctx, on: bool) {
    let search = Rect::new(MARGIN, 44, WIDE - 60, 40);
    kit::panel(f, cx, search);
    kit::text(f, search.x + 14, search.y + 26, cx.fonts.ui, DIM, b"Search");
    kit::key(f, cx, MORE, if on { KeyState::On } else { KeyState::Rest });
    dots(f, MORE);
    let names: [&[u8]; 8] = [
        b"Ada Kit",
        b"Alan Kit",
        b"Edsger Kit",
        b"Grace Kit",
        b"Katherine Johnson",
        b"Margaret Hamilton",
        b"Tim Berners-Lee",
        b"Zoe Muller",
    ];
    for (k, n) in names.iter().enumerate() {
        let r = Rect::new(MARGIN, 96 + k as u16 * 56, WIDE, 50);
        kit::panel(f, cx, r);
        kit::text(f, r.x + 60, r.y + 31, cx.fonts.ui, TEXT, n);
        f.push(Cmd::Fill {
            r: Rect::new(r.x + 12, r.y + 9, 32, 32),
            color: kit::alpha(tint::CONTACTS, 0xC0),
        });
    }
}

/// The screen behind dimmed while a menu is up.
fn dim(f: &mut Frame, r: Rect) {
    f.push(Cmd::HGradient {
        r,
        left: kit::alpha(0xFF00_0000, 0x90),
        right: kit::alpha(0xFF00_0000, 0x90),
    });
}

/// The menu's rows: the screen's actions, then Settings and About always
/// last. `at`: the sheet's top-left; `chosen`: the row in the blue glow.
fn sheet(f: &mut Frame, cx: &Ctx, x: u16, y: u16, w: u16, chosen: usize) -> u16 {
    let rows: [(&[u8], &[u8]); 6] = [
        (b"Import contacts", b".vcf from the card or your PC"),
        (b"Export everyone", b"to the card or your PC"),
        (b"Find doubles", b"2 people may be the same"),
        (b"Sort by", b"First name"),
        (b"Settings", b"Contacts' own page"),
        (b"About", b"Version, credits"),
    ];
    let h = 12 + rows.len() as u16 * 56 + 10;
    kit::panel(f, cx, Rect::new(x, y, w, h));
    for (k, (word, note)) in rows.iter().enumerate() {
        let ry = y + 8 + k as u16 * 56 + if k >= 4 { 8 } else { 0 };
        if k == 4 {
            f.push(Cmd::Fill {
                r: Rect::new(x + 14, ry - 6, w - 28, 1),
                color: kit::alpha(TEXT, 0x50),
            });
        }
        let r = Rect::new(x + 8, ry, w - 16, 50);
        kit::key(
            f,
            cx,
            r,
            if k == chosen {
                KeyState::On
            } else {
                KeyState::Rest
            },
        );
        kit::text(f, r.x + 14, r.y + 22, cx.fonts.ui, TEXT, word);
        kit::text(f, r.x + 14, r.y + 42, cx.fonts.label, DIM, note);
    }
    h
}

/// A: the three-dot key opens its menu under it, at the top right (as
/// Android's and iOS's pull-down menus): the key and its rows together.
#[derive(Default)]
pub struct MenuDrop;

impl Program for MenuDrop {
    fn title(&self) -> &'static str {
        "Contacts"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "New")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::CONTACTS)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        behind(f, cx, true);
        dim(f, Rect::new(0, 88, 480, 552));
        sheet(f, cx, 120, 90, 344, 4);
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// B: the same key opens its menu from the foot, full width over the
/// softkeys (as Windows Mobile's menu rose from the bottom), under the
/// thumb and the stylus's rest.
#[derive(Default)]
pub struct MenuFoot;

impl Program for MenuFoot {
    fn title(&self) -> &'static str {
        "Contacts"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "New")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::CONTACTS)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        behind(f, cx, true);
        dim(f, Rect::new(0, 0, 480, 640));
        let h = 12 + 6 * 56 + 10 + 30;
        let y = 590 - h;
        kit::text(f, MARGIN + 6, y - 4, cx.fonts.label, DIM, b"CONTACTS");
        sheet(f, cx, MARGIN, y + 6, WIDE, 4);
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// C: Windows Mobile's way: the right softkey is Menu in every app, its
/// list rising from the bottom right; the app's New moves onto the screen.
#[derive(Default)]
pub struct MenuSoftkey;

impl Program for MenuSoftkey {
    fn title(&self) -> &'static str {
        "Contacts"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("New", "Menu")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::CONTACTS)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        behind(f, cx, false);
        dim(f, Rect::new(0, 0, 480, 640));
        let h = 12 + 6 * 56 + 10;
        sheet(f, cx, 150, 588 - h, 314, 4);
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// The app's own Settings page, one layout for every app: sections of
/// rows, a change applied as it is made (design-language.md). Contacts'
/// shown, with the reminders' ring and sound (R411) for the birthdays.
#[derive(Default)]
pub struct AppSettings;

impl Program for AppSettings {
    fn title(&self) -> &'static str {
        "Contacts"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::CONTACTS)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let mut y = kit::large_title(
            f,
            cx,
            36,
            b"Settings",
            b"Contacts: applied as you change them",
            tint::CONTACTS,
        ) + 12;
        kit::section(f, cx, y, b"THE LIST", tint::CONTACTS);
        y += 26;
        for (word, value) in [
            (&b"Sort by"[..], &b"First name"[..]),
            (b"Show", b"Name, then company"),
        ] {
            row(f, cx, y, word, value);
            y += 56;
        }
        kit::section(f, cx, y, b"BIRTHDAY REMINDERS", tint::CONTACTS);
        y += 26;
        for (word, value) in [
            (&b"Remind me"[..], &b"The day before, 9:00 AM"[..]),
            (b"Rings", b"As an alarm, until I stop it"),
            (b"Sound", b"Morning bells"),
        ] {
            row(f, cx, y, word, value);
            y += 56;
        }
        kit::section(f, cx, y, b"IMPORT AND EXPORT", tint::CONTACTS);
        y += 26;
        row(f, cx, y, b"vCard version", b"3.0 (Outlook, every phone)");
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// A settings row: its name, its value, a chevron.
fn row(f: &mut Frame, cx: &Ctx, y: u16, word: &[u8], value: &[u8]) {
    let r = Rect::new(MARGIN, y, WIDE, 50);
    kit::panel(f, cx, r);
    kit::text(f, r.x + 14, r.y + 31, cx.fonts.ui, TEXT, word);
    kit::right(f, r.right() - 30, r.y + 31, cx.fonts.ui, DIM, value);
    kit::text(f, r.right() - 20, r.y + 31, cx.fonts.ui, DIM, b">");
}

/// R411 A: an alert's ring and sound, chosen on the alert itself (an
/// appointment's, a task's): Chime or Alarm, and the tone, each played as
/// it is tapped.
#[derive(Default)]
pub struct AlarmPick;

impl Program for AlarmPick {
    fn title(&self) -> &'static str {
        "Calendar"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Cancel", "Done")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::CALENDAR)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let mut y = kit::large_title(
            f,
            cx,
            36,
            b"Alert",
            b"Dentist, Thursday 10:30 AM",
            tint::CALENDAR,
        ) + 12;
        kit::section(f, cx, y, b"WHEN", tint::CALENDAR);
        y += 26;
        kit::chips(
            f,
            cx,
            Rect::new(MARGIN, y, WIDE, 44),
            &[b"AT START", b"10 MIN", b"1 HOUR", b"1 DAY"],
            2,
            tint::CALENDAR,
        );
        y += 60;
        kit::section(f, cx, y, b"RINGS", tint::CALENDAR);
        y += 26;
        kit::chips(
            f,
            cx,
            Rect::new(MARGIN, y, WIDE, 44),
            &[b"CHIME ONCE", b"AS AN ALARM"],
            1,
            tint::CALENDAR,
        );
        kit::text(
            f,
            MARGIN + 4,
            y + 66,
            cx.fonts.label,
            DIM,
            b"SOFT, THEN LOUDER, UNTIL STOP OR SNOOZE",
        );
        y += 84;
        kit::section(f, cx, y, b"SOUND (TAP TO HEAR)", tint::CALENDAR);
        y += 26;
        let tones: [&[u8]; 6] = [
            b"Glass chime",
            b"Morning bells",
            b"Soft marimba",
            b"Rising pulse",
            b"Old phone",
            b"Classic beep",
        ];
        for (k, t) in tones.iter().enumerate() {
            let (col, rowi) = ((k % 2) as u16, (k / 2) as u16);
            let r = Rect::new(
                MARGIN + col * (WIDE / 2 + 4),
                y + rowi * 54,
                WIDE / 2 - 4,
                48,
            );
            kit::key(f, cx, r, if k == 1 { KeyState::On } else { KeyState::Rest });
            kit::text(f, r.x + 14, r.y + 30, cx.fonts.ui, TEXT, t);
        }
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// R411 B: an alarm ringing: over any screen, larger than the chime's
/// banner, STOP and three snoozes; the light flashing, the sound rising.
#[derive(Default)]
pub struct AlarmRinging;

impl Program for AlarmRinging {
    fn title(&self) -> &'static str {
        "Today"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Snooze", "Stop")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::CALENDAR)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        behind(f, cx, false);
        dim(f, Rect::new(0, 0, 480, 640));
        let p = Rect::new(MARGIN, 120, WIDE, 360);
        kit::panel(f, cx, p);
        f.push(Cmd::Fill {
            r: Rect::new(p.x + 18, p.y + 22, 4, 40),
            color: tint::CALENDAR,
        });
        kit::text(
            f,
            p.x + 32,
            p.y + 40,
            cx.fonts.label,
            DIM,
            b"ALARM  -  CALENDAR",
        );
        kit::text(
            f,
            p.x + 32,
            p.y + 64,
            cx.fonts.ui,
            DIM,
            b"In 1 hour, 10:30 AM",
        );
        kit::centred(f, p, p.y + 140, cx.fonts.big, TEXT, b"9:30");
        kit::centred(f, p, p.y + 186, cx.fonts.title, TEXT, b"Dentist");
        kit::centred(
            f,
            p,
            p.y + 214,
            cx.fonts.ui,
            DIM,
            b"Morning bells, getting louder",
        );
        kit::gel(
            f,
            cx,
            Rect::new(p.x + 16, p.y + 238, p.w - 32, 56),
            b"STOP",
            true,
        );
        let w = (p.w - 32 - 16) / 3;
        for (k, s) in [&b"5 MIN"[..], b"10 MIN", b"15 MIN"].iter().enumerate() {
            kit::gel(
                f,
                cx,
                Rect::new(p.x + 16 + k as u16 * (w + 8), p.y + 302, w, 44),
                s,
                false,
            );
        }
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}
