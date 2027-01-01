//! Calendar, version 2 ([calendar-rule0.md](../../../docs/design/calendar-rule0.md)):
//! an app program ([`rp_app::Program`]).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile 5 opened on an empty
//! hour grid and added through a ten-row form; Google's Schedule and
//! Fantastical answer "what's next" at a glance and add from one sentence.
//! Ours opens on the agenda under a large title and a week strip, puts the
//! forecast the device already holds on each day, sizes Day's blocks to
//! their length in their calendar's colour, zooms between month and day,
//! and highlights the words the quick-add line understood as they are
//! typed, all offline.

#![no_std]
#![forbid(unsafe_code)]

use rp_app::did;
use rp_app::kit::{self, DIM, TEXT, tint};
use rp_app::menu::{self, Menu, Setting};
use rp_app::{Argb, Ctx, Event, Field, Frame, Key, MARGIN, Pic, Program, Rect, Reply, W, WIDE};
use rp_pim::date;
use rp_pim::store::{Kind, tag};

mod files;
pub mod motion;

/// The calendars' screen's Import and Export keys (the previews tap them).
pub const IMPORT_KEY_FOR_PREVIEW: Rect = files::IMPORT_KEY;
/// See [`IMPORT_KEY_FOR_PREVIEW`].
pub const EXPORT_KEY_FOR_PREVIEW: Rect = files::EXPORT_KEY;

/// Appointments a view holds (a repeat's days count each).
pub const MAX: usize = 96;
/// The days a view's list covers, from a week before the chosen day.
const WINDOW: i32 = 49;
/// The most days the window's appointments fall on, all told: ten that
/// repeat daily.
const DAYS: usize = 512;

/// One day an appointment falls on.
#[derive(Clone, Copy, Debug)]
struct OnDay {
    day: i32,
    start: u16,
    /// Which one ([`Calendar::appts`]).
    of: u16,
}

/// A short text kept with a list's entry (the store's own bytes can't be
/// held across a change).
#[derive(Clone, Copy, Debug)]
pub struct Text {
    b: [u8; 40],
    n: u8,
}

impl Text {
    /// No text.
    pub const EMPTY: Self = Self { b: [0; 40], n: 0 };

    /// `s`, cut to 40 bytes.
    #[must_use]
    pub fn of(s: &[u8]) -> Self {
        let mut t = Self::EMPTY;
        let n = s.len().min(40);
        t.b[..n].copy_from_slice(&s[..n]);
        t.n = n as u8;
        t
    }

    /// The bytes.
    #[must_use]
    pub fn get(&self) -> &[u8] {
        &self.b[..usize::from(self.n)]
    }
}

/// One calendar: a name and its colour.
#[derive(Clone, Copy, Debug)]
pub struct Cal {
    /// Its name.
    pub name: &'static [u8],
    /// Its identity colour.
    pub colour: u32,
}

/// A calendar as the store holds it: its record, name and colour.
#[derive(Clone, Copy, Debug)]
struct CalRow {
    id: u32,
    name: Text,
    colour: u32,
    hidden: bool,
    /// The Birthdays calendar: its days are the contacts' own
    /// ([`rp_pim::birthdays`]), none of them records of its own.
    contacts: bool,
}

/// Where each hour of the Day view starts on the page.
struct HourRows {
    /// Each hour's top, and past the last the end's.
    top: [u16; 25],
    first: u16,
    last: u16,
}

impl HourRows {
    /// Hours `first` to `last` (24 at most) from `y` down to `bottom`:
    /// even ones of 30 to 60 px where they fit; else the hours `busy`
    /// says nothing of take 12 px and the others share the rest.
    fn of(first: u16, last: u16, y: u16, bottom: u16, busy: impl Fn(u16) -> bool) -> Self {
        let room = bottom - y;
        let span = last - first;
        let mut top = [y; 25];
        let n = (first..last).filter(|&h| busy(h)).count() as u16;
        let (full, bare) = if span * 30 <= room || n == 0 {
            let per = (room / span).min(60);
            (per, per)
        } else {
            let bare = 12.min(room / span);
            (((room - (span - n) * bare) / n).min(60), bare)
        };
        for h in first..last {
            let i = usize::from(h - first);
            top[i + 1] = top[i] + if busy(h) { full } else { bare };
        }
        Self { top, first, last }
    }

    /// Minute `m`'s place: inside its hour's row, the ends held.
    fn y(&self, m: u16) -> u16 {
        let m = m.clamp(self.first * 60, self.last * 60);
        let i = usize::from(m / 60 - self.first);
        let from = self.top[i];
        match self.top.get(i + 1) {
            Some(&to) if !m.is_multiple_of(60) => from + (to - from) * (m % 60) / 60,
            _ => from,
        }
    }
}

/// One appointment as a view shows it.
#[derive(Clone, Copy, Debug)]
pub struct Appt {
    /// Days since 1970.
    pub day: i32,
    /// Start, minutes from midnight.
    pub start: u16,
    /// Length in minutes (0: all day).
    pub len: u16,
    /// Its title.
    pub title: Text,
    /// Where, if anywhere.
    pub place: Text,
    /// Which calendar (an index in the view's calendars).
    pub cal: u8,
    /// It repeats.
    pub repeats: bool,
    /// What else it holds, for its row's marks ([`MARK_ALERT`] and on).
    pub marks: u8,
    /// A task due that day (Tasks' record), not an appointment.
    pub task: bool,
    /// Its record.
    pub id: u32,
}

/// An appointment's marks (Windows Mobile's icons on a row): an alert, a
/// note, attendees, private ([`Appt::marks`]; a repeat is
/// [`Appt::repeats`]).
pub const MARK_ALERT: u8 = 1;
/// It holds a note.
pub const MARK_NOTE: u8 = 2;
/// It has attendees (a meeting's, kept from its file).
pub const MARK_PEOPLE: u8 = 4;
/// It is private.
pub const MARK_PRIVATE: u8 = 8;
/// The marks' pictures, 11 x 11, a row's bits from the left (drawn as
/// runs of one colour: crisp at any look, no picture to keep).
const MARK_BELL: [u16; 11] = [
    0x020, 0x070, 0x0F8, 0x0F8, 0x0F8, 0x1FC, 0x1FC, 0x3FE, 0x000, 0x070, 0x020,
];
const MARK_LOOP: [u16; 11] = [
    0x0F8, 0x104, 0x202, 0x207, 0x202, 0x000, 0x200, 0x702, 0x202, 0x104, 0x0F8,
];
const MARK_PAGE: [u16; 11] = [
    0x3F0, 0x218, 0x214, 0x21E, 0x202, 0x2FA, 0x202, 0x2FA, 0x202, 0x202, 0x3FE,
];
const MARK_PERSON: [u16; 11] = [
    0x070, 0x0F8, 0x0F8, 0x0F8, 0x070, 0x000, 0x1FC, 0x3FE, 0x3FE, 0x3FE, 0x000,
];
const MARK_LOCK: [u16; 11] = [
    0x0F8, 0x18C, 0x104, 0x104, 0x3FE, 0x3FE, 0x3DE, 0x3DE, 0x3FE, 0x3FE, 0x000,
];

/// The marks in [`Calendar::marks`]' order.
const MARKS: [&[u16; 11]; 5] = [&MARK_LOCK, &MARK_PERSON, &MARK_PAGE, &MARK_LOOP, &MARK_BELL];

/// A mark as a coverage picture (`Cmd::Cover`, four bits a pixel, eight a
/// word: 16 x 11, 88 bytes): one command where its runs were about 13
/// (R1011: Agenda's stand-ups drew 130 runs, and the frame dropped its foot
/// tabs and its last card).
fn mark_pic(pics: &rp_app::Pics, rows: &[u16; 11]) -> Option<Pic> {
    let p = pics.alloc(2, 11)?;
    pics.write(p, |px| {
        for (k, &bits) in rows.iter().enumerate() {
            for col in 0..11usize {
                if bits & (1 << (10 - col)) != 0 {
                    // the first pixel in the high half of the first byte
                    let i = col % 8;
                    px[k * 2 + col / 8] |= 0xF << (8 * (i / 2) + if i % 2 == 0 { 4 } else { 0 });
                }
            }
        }
    });
    Some(p)
}

/// One mark drawn at (`x`, `y`), its top left, in `c`: its picture in one
/// command, else (no picture store) each row's runs, laid over what is
/// drawn (`Cmd::Tint`, R755: a translucent mark set as a fill showed the
/// wallpaper through the row under it).
fn mark(f: &mut Frame, x: u16, y: u16, (rows, pic): (&[u16; 11], Option<Pic>), c: Argb) {
    if let (Some(pic), Ok(y)) = (pic, i16::try_from(y)) {
        f.push(rp_app::Cmd::Cover {
            x,
            y,
            pic,
            color: c,
        });
        return;
    }
    for (k, &bits) in rows.iter().enumerate() {
        let mut col = 0u16;
        while col < 11 {
            if bits & (1 << (10 - col)) == 0 {
                col += 1;
                continue;
            }
            let from = col;
            while col < 11 && bits & (1 << (10 - col)) != 0 {
                col += 1;
            }
            f.push(rp_app::Cmd::Tint {
                r: Rect::new(x + from, y + k as u16, col - from, 1),
                color: c,
            });
        }
    }
}

/// An appointment's marks drawn right to left from `right` (the alert,
/// the repeat, a note, people, private): the width they took.
fn marks_draw(
    f: &mut Frame,
    pics: &[Option<Pic>; 5],
    a: &Appt,
    right: u16,
    y: u16,
    c: Argb,
) -> u16 {
    did::shown(did::w(29));
    let mut x = right;
    let on = [
        a.marks & MARK_PRIVATE != 0,
        a.marks & MARK_PEOPLE != 0,
        a.marks & MARK_NOTE != 0,
        a.repeats && !a.task,
        a.marks & MARK_ALERT != 0,
    ];
    for k in 0..MARKS.len() {
        if on[k] {
            x -= 14;
            mark(f, x, y, (MARKS[k], pics[k]), c);
        }
    }
    right - x
}

/// The views.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    /// The day's board (design-language.md version 3): the date as a
    /// hero, the day as a ribbon, what is next with its countdown, the
    /// week's load.
    Home,
    /// What is coming, day by day.
    Agenda,
    /// One day as blocks.
    Day,
    /// Seven days.
    Week,
    /// A month and the chosen day.
    Month,
    /// The quick-add sheet.
    New,
    /// The calendars, and getting online ones (calendar-rule0.md: an iCal
    /// link first, CalDAV and Google sign-in after).
    Calendars,
    /// An appointment's details as grouped cards.
    Edit,
    /// The search: every appointment kept whose title or place holds
    /// what is typed, whenever it is.
    Find,
    /// The device's time zone chosen (calendar-rule0.md "Time zones").
    Zones,
    /// A calendar file chosen to import, or where to export (".ics import
    /// and export").
    Files,
    /// The year at a glance: twelve months, the busy days lit; a day
    /// opens in Day, a month in Month.
    Year,
    /// Calendar's own Settings page (the kit's layout, R412).
    Settings,
    /// About Calendar.
    About,
}

/// The editor's text field being typed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EditText {
    Title,
    Place,
    /// The More page's note and categories.
    Note,
    Cats,
}

/// A note's most bytes in the editor (the organizer's own reading of a
/// note; a longer one from the PC is written back only when changed).
const NOTE_MAX: usize = 256;
/// The categories line's most bytes ("Business, Red Category").
const CATS_MAX: usize = 128;
/// The More page's rows for the D-pad (the copy key only where there is
/// something of this device's to copy).
fn more_rows(e: &Edit) -> &'static [Rect] {
    const ALL: [Rect; 5] = [M_NOTE, M_CATS, M_STATUS, M_PRIVATE, M_COPY];
    if e.id.is_some() && !e.read_only {
        &ALL
    } else {
        &ALL[..4]
    }
}

/// The More page's rows: the note's box, the categories line, the status
/// chips, the private switch and the copy key.
const M_NOTE: Rect = Rect::new(MARGIN, 118, WIDE, 120);
const M_CATS: Rect = Rect::new(MARGIN, 248, WIDE, 40);
const M_STATUS: Rect = Rect::new(MARGIN, 316, WIDE, 30);
const M_PRIVATE: Rect = Rect::new(MARGIN, 360, (WIDE - 8) / 2, 36);
const M_COPY: Rect = Rect::new(MARGIN + (WIDE - 8) / 2 + 8, 360, (WIDE - 8) / 2, 36);
/// The status chips, the store's order (`tag::BUSY`).
const STATUS_NAMES: [&[u8]; 4] = [b"FREE", b"TENTATIVE", b"BUSY", b"AWAY"];

/// An appointment being edited (a new one has no record yet).
#[derive(Clone, Copy, Debug)]
struct Edit {
    id: Option<u32>,
    title: [u8; 64],
    title_n: usize,
    place: [u8; 64],
    place_n: usize,
    day: i32,
    start: u16,
    len: u16,
    all_day: bool,
    /// 0 none, then Every's order: day, week, month, year.
    repeat: u8,
    /// The record's own rule and the chip it showed as: kept whole on
    /// save while that chip is chosen (every 2 weeks on Mon and Wed, the
    /// 2nd Tuesday, an end day: the chips say only "WEEKLY", "MONTHLY"),
    /// so an edit of the title never rewrites the repeat (R375).
    kept_rule: Option<(rp_pim::repeat::Rule, u8)>,
    /// The alerts on (several, calendar-rule0.md): bit k for chip k, 1 at
    /// the start, 2 15 min, 3 1 h, 4 1 day before, 5 its own lead
    /// ([`Edit::alert_other`]); none on is chip 0, NONE.
    alerts: u8,
    /// The own lead in minutes (chip 5).
    alert_other: u32,
    /// The D-pad's chip on the alert row (left and right move it, the
    /// centre turns it on or off: a row of several needs a cursor apart
    /// from what is on).
    alert_at: u8,
    /// The record's alerts as they were ([`tag::REMIND`]), kept as they
    /// are unless the alert row is changed (an imported appointment's
    /// leads the chips can't show, two of its own, are never lost by an
    /// edit of its title).
    kept: [u8; 4 * rp_pim::remind::LEADS_MAX],
    kept_n: u8,
    alerts_changed: bool,
    /// How its alerts ring (R411): 0 a chime once, 1 an alarm; its tone.
    ring: u8,
    tone: u8,
    cal: usize,
    /// From a calendar link: shown, not changed.
    read_only: bool,
    typing: Option<EditText>,
    confirm_delete: bool,
    /// The day it was opened on, shown in the device's zone (a view's
    /// row; `None` from the search): a repeat's Delete asks "This day" or
    /// "All of them" only with one (R566).
    shown: Option<i32>,
    /// "Make a task" was pressed: the task is in Tasks (the key says so
    /// and makes no second one).
    task_made: bool,
    /// The D-pad's row ([`EDIT_ROWS`]): up and down move it, left and
    /// right change its value, the centre types in it or presses it.
    row: Option<u8>,
    /// The zone its time is kept in (empty: the device's own); the editor
    /// shows and sets the time in the device's zone.
    zone: rp_pim::net::Short<40>,
    /// The More page shown (Windows Mobile's Notes tab and the fields its
    /// form had past the first screen).
    more: bool,
    /// Its note and categories (typed as "a, b"), each written back only
    /// when changed (a longer note from the PC stays whole).
    note: [u8; NOTE_MAX],
    note_n: usize,
    note_changed: bool,
    cats: [u8; CATS_MAX],
    cats_n: usize,
    cats_changed: bool,
    /// Private; its busy status (`STATUS_NAMES`' index).
    private: bool,
    busy: u8,
}

const ALERTS: [Option<u32>; 5] = [None, Some(0), Some(15), Some(60), Some(1440)];
const ALERT_NAMES: [&[u8]; 5] = [b"NONE", b"AT START", b"15 MIN", b"1 HOUR", b"1 DAY"];

impl Edit {
    /// Whether its Delete asks "This day" or "All of them" (R566): a kept
    /// repeat opened on a day.
    fn asks_day(&self) -> bool {
        self.id.is_some() && self.kept_rule.is_some() && self.repeat > 0 && self.shown.is_some()
    }

    /// The alerts' leads in minutes (none: no alert), latest first.
    fn leads(&self) -> ([u32; 5], usize) {
        let mut v = [0u32; 5];
        let mut n = 0;
        for k in (1..=5u8).rev() {
            if self.alerts & (1 << k) != 0 {
                v[n] = ALERTS
                    .get(usize::from(k))
                    .copied()
                    .flatten()
                    .unwrap_or(self.alert_other);
                n += 1;
            }
        }
        v[..n].sort_unstable_by(|a, b| b.cmp(a));
        (v, n)
    }

    /// The own lead (the sixth chip's pad) set to `lead` minutes before:
    /// a quick one lights its own chip; `None` takes the own one off.
    fn set_alert(&mut self, lead: Option<u32>) {
        self.alerts &= !(1 << 5);
        match ALERTS.iter().position(|a| *a == lead) {
            Some(0) => {}
            Some(k) => self.alerts |= 1 << k,
            None => {
                self.alerts |= 1 << 5;
                self.alert_other = lead.unwrap_or(0);
            }
        }
        self.alerts_changed = true;
    }

    /// Chip `k` of the alert row tapped: NONE takes every alert off, a
    /// quick one turns on or off.
    fn toggle_alert(&mut self, k: usize) {
        match k {
            0 => self.alerts = 0,
            1..=4 => self.alerts ^= 1 << k,
            _ => return,
        }
        self.alerts_changed = true;
    }

    /// The alerts read from a record's leads.
    fn load_alerts(&mut self, r: &rp_pim::store::Rec<'_>) {
        self.alerts = 0;
        for lead in rp_pim::remind::leads(r) {
            match ALERTS.iter().position(|a| *a == Some(lead)) {
                Some(k) => self.alerts |= 1 << k,
                None => {
                    self.alerts |= 1 << 5;
                    self.alert_other = lead;
                }
            }
        }
        let raw = r.text(tag::REMIND);
        let n = raw.len().min(self.kept.len()) / 4 * 4;
        self.kept[..n].copy_from_slice(&raw[..n]);
        self.kept_n = n as u8;
        self.alerts_changed = false;
    }
}
const REPEAT_NAMES: [&[u8]; 5] = [b"NONE", b"DAILY", b"WEEKLY", b"MONTHLY", b"YEARLY"];

/// The editor's rows (y), from under the title band.
/// The quick-add sheet.
const SHEET: Rect = Rect::new(8, 120, W - 16, 266);
const E_TITLE: u16 = 118;
const E_PLACE: u16 = 162;
const E_DAY: u16 = 216;
const E_START: u16 = 260;
const E_LEN: u16 = 304;
const E_REPEAT: u16 = 360;
const E_ALERT: u16 = 412;
const E_CAL: u16 = 464;
/// The editor's line that opens the alert picker (R411): right of the
/// ALERTS label.
const RING_LINE: Rect = Rect::new(W / 2 - 40, E_ALERT - 8, W / 2 + 40 - MARGIN, 22);
/// The alert picker's When chips: the editor's own alerts 1-4.
const PICK_WHEN: [&[u8]; 4] = [b"AT START", b"15 MIN", b"1 HOUR", b"1 DAY"];
const E_DELETE: u16 = 520;
/// The editor's rows for the D-pad: each one's top and height.
const EDIT_ROWS: [(u16, u16); 10] = [
    (E_TITLE, 40),
    (E_PLACE, 40),
    (E_DAY, 40),
    (E_START, 40),
    (E_LEN, 40),
    (E_REPEAT + 14, 30),
    (RING_LINE.y, RING_LINE.h),
    (E_ALERT + 14, 30),
    (E_CAL + 14, 30),
    (E_DELETE, 40),
];

/// The editor's last row: "Make a task" and, for an appointment of this
/// device, Delete beside it (a calendar link's is read only: Make a task
/// alone, the width of the row).
const fn edit_keys(read_only: bool) -> (Rect, Option<Rect>) {
    // Make a task at the left, More... in the middle ([`more_key`]) and,
    // for this device's, Delete at the right: the D-pad's left, centre
    // and right on the row.
    let third = (WIDE - 16) / 3;
    if read_only {
        (Rect::new(MARGIN, E_DELETE, 2 * third + 8, 40), None)
    } else {
        (
            Rect::new(MARGIN, E_DELETE, third, 40),
            Some(Rect::new(MARGIN + 2 * (third + 8), E_DELETE, third, 40)),
        )
    }
}

/// The editor's More... key: the middle third of its last row (the last
/// third of a read-only one's), or the whole row for a new appointment
/// (nothing to make a task of or delete yet).
const fn more_key(kept: bool, read_only: bool) -> Rect {
    let third = (WIDE - 16) / 3;
    match (kept, read_only) {
        (false, _) => Rect::new(MARGIN, E_DELETE, WIDE, 40),
        (true, false) => Rect::new(MARGIN + third + 8, E_DELETE, third, 40),
        (true, true) => Rect::new(MARGIN + 2 * (third + 8), E_DELETE, third, 40),
    }
}

/// The search's field.
const FIND_FIELD: Rect = Rect::new(MARGIN, 36 + kit::TITLE_BAND + 4, WIDE, 38);
/// The search field's Go key, while what is typed is a date (Windows
/// Mobile's Go to Date, here in the search's own line: "dec 25", "next
/// fri", "3/15").
const GO_KEY: Rect = Rect::new(
    FIND_FIELD.x + FIND_FIELD.w - kit::CORNER - 150,
    FIND_FIELD.y + 4,
    150,
    30,
);
/// The calendars screen's "Get calendars" key.
const GET_KEY: Rect = Rect::new(MARGIN, 540, WIDE, 44);
/// Events read from one calendar link at a time.
const PARSED: usize = 160;

/// What the calendar last asked the network.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    Nothing,
    List,
    Link(u8),
    Place,
}

/// What a stylus tap on a Calendar screen hits (2026-11-14; recorded
/// as each screen is drawn).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    /// A view's tab.
    View(View),
    /// A day chosen (the week strip, the month's grid).
    Day(i32),
    /// A day opened in Day (the week's columns).
    OpenDay(i32),
    /// An appointment opened, on the day shown (a repeat's occurrence:
    /// the day its Delete can leave out, R566).
    Appt(u32, i32),
    /// The quick-add sheet opened.
    New,
    /// The search opened (Agenda's search field).
    Find,
    /// The year opened (Month's name).
    Year,
}

/// The Calendar program.
pub struct Calendar {
    /// Online calendars: the links to read next (their numbers on the PC),
    /// whether to ask for the list, what was asked, and what to say.
    queue: [u8; 8],
    /// What the last DONE added, for the run log ([`Program::log`]).
    said: &'static str,
    n_queue: usize,
    /// The pad setting the appointment's start (0) or its alert's lead
    /// (1), if it is up.
    pad: Option<(u8, rp_app::timepad::TimePad)>,
    /// The appointment being edited, and the agenda's rows as drawn.
    edit: Option<Edit>,
    /// Where's suggestions (street and city lines), and the text last
    /// asked about.
    places: [(Text, Text); 3],
    n_places: usize,
    /// The categories line's suggestions: names already given to an
    /// appointment that start with the part being typed (Windows Mobile's
    /// list to pick from, in the keyboard's strip).
    cat_sugg: [Text; 3],
    n_cat_sugg: usize,
    place_asked: Text,
    rows_at: [(Rect, u32, bool, i32); 12],
    n_rows: usize,
    /// What a tap hits, as last drawn.
    hits: kit::Hits<Hit, 96>,
    /// The D-pad's target among them (R203).
    focus: kit::Focus,
    /// The three-dot menu (R412), the settings ([`SETTINGS`], read once),
    /// their rows, the D-pad's row on the page, a tone to play.
    menu: Menu,
    /// The agenda's kinetic scroll, its window and the day it starts from
    /// (R414: the kit's one list; a new day starts it at the top).
    agenda_scroll: rp_app::scroll::List,
    agenda_view: Rect,
    /// The calendars' list and its window (R475: the stylus scrolls it).
    cal_scroll: rp_app::scroll::List,
    cal_view: Rect,
    /// Month's list of the chosen day under the grid, its window, the day
    /// it shows and its rows (R475: past the bottom they were dropped).
    month_scroll: rp_app::scroll::List,
    month_view: Rect,
    month_day: i32,
    month_n: usize,
    agenda_day: i32,
    /// The alert picker over the editor (R411), and where its parts are.
    alert_pick: bool,
    pick_at: menu::AlertRects,
    prefs: [u8; SETTINGS.len()],
    prefs_read: bool,
    set_rows: [Rect; SETTINGS.len()],
    set_focus: Option<usize>,
    /// The Settings page's scroll (its rows outgrew the screen: R763's
    /// rule, every row reachable by drag and D-pad).
    set_scroll: rp_app::scroll::List,
    sound: Option<u8>,
    /// The search: what is typed, whether the keyboard is up, the rows
    /// on screen with their appointments, the first match shown and how
    /// many there are.
    find: [u8; 32],
    find_n: usize,
    find_typing: bool,
    /// The day the search's line names, when all of it is a date.
    goto_day: Option<i32>,
    find_rows: [(Rect, u32); 9],
    /// Each shown row's place among the matches.
    find_k: [u16; 9],
    n_find: usize,
    /// The matches, a list under the field (R475: the stylus scrolls it;
    /// it was paged by the D-pad).
    find_scroll: rp_app::scroll::List,
    find_total: u16,
    /// The calendars' rows as drawn (a tap shows or hides one).
    cal_rows: [(Rect, u32); 8],
    n_cal_rows: usize,
    want_list: bool,
    asked: Asked,
    status: &'static [u8],
    synced: u32,
    cals: [CalRow; 8],
    n_cals: usize,
    /// The window's appointments, birthdays and tasks, one each however
    /// often it repeats, and the days each falls on.
    appts: [Option<Appt>; MAX],
    n_appts: usize,
    days: [OnDay; DAYS],
    n_days: usize,
    /// The store's change count and the window's first day the list was
    /// made at (P1: made when the records change, not each frame).
    seen: Option<(u32, i32)>,
    /// The store's change count the Birthdays calendar was looked for at.
    bdays_seen: Option<u32>,
    view: View,
    /// The chosen day.
    day: i32,
    /// The quick-add line.
    line: [u8; 64],
    line_n: usize,
    /// Why the line was not added, shown while it stands as it was typed
    /// (its length then).
    refused: (usize, &'static [u8]),
    /// Pictures painted once: today's ring and the chosen day's disc.
    ring: Option<Pic>,
    chosen: Option<Pic>,
    painted: bool,
    /// The board's countdown ring: its picture, the part filled and the
    /// look it was painted for (painted again when either changes).
    gauge: Option<(Pic, u16, bool)>,
    /// The view the quick-add sheet rose over (and goes back to).
    under: View,
    /// Motion under way (motion.rs): the week strip settling, or a zoom
    /// between month, week and day.
    motion: Option<Motion>,
    /// When the motion last stepped (`Ctx::ms`); `None` before its first
    /// step.
    motion_at: Option<u32>,
    /// The week strip's offset while the pen drags it (px; 0 at rest).
    slide: i16,
    /// The pen on the week strip: where it went down, its last x, its
    /// last step, and whether it has moved far enough to drag.
    drag: Option<(u16, u16, i16, bool)>,
    /// Where the week strip was last drawn (a pen landing on it may drag
    /// it).
    strip_at: Option<Rect>,
    /// Today's ring as four 10 px slices, painted the first time the ring
    /// is partly left of the screen in a sliding strip (motion.rs).
    ring_slices: [Option<Pic>; 4],
    /// The marks' coverage pictures, painted once ([`MARKS`]' order).
    marks: [Option<Pic>; 5],
    /// The files' and zones' screens, and the device's zone.
    io: files::Io,
    /// A status line made at run time (an import's counts): shown when
    /// `status` is the mark `\x01`.
    status_text: Text,
    /// Show only these categories (none: everything): appointments and
    /// tasks holding any of them.
    only: [rp_app::Text<24>; 4],
    n_only: usize,
    /// The categories' chips on the calendars' screen, as drawn.
    cat_chips: [(Rect, rp_app::Text<24>); CAT_CHIPS],
    n_cat_chips: usize,
    /// The filter's changes, counted (the year's busy days read again).
    only_gen: u32,
    /// The year's busy days, a bit a day from its January 1, and what they
    /// were read for (the year, the store's changes, the filter's).
    busy: [u8; 46],
    busy_key: Option<(i32, u32, u32)>,
    /// The lunar months last worked out, and their calendar's setting
    /// (the astronomy once a month, not once a day).
    lunar_months: [Option<(u8, rp_pim::lunar::Month)>; 3],
}

/// The year view's months: three across, four down, a gap between.
const YEAR_GAP: u16 = 6;
const YEAR_TILE: (u16, u16) = (
    (WIDE - 2 * YEAR_GAP) / 3,
    (kit::CONTENT.h - 3 * YEAR_GAP) / 4,
);
/// A month's days in its tile: the first row's top, a day's width, a
/// week's height, a day's strip height.
const YEAR_ROW0: u16 = 28;
const YEAR_DAY: u16 = (YEAR_TILE.0 - 14) / 7;
const YEAR_WEEK: u16 = 12;
const YEAR_STRIP: u16 = 8;
/// The year's busy runs drawn one by one at most (the frame's room).
const YEAR_RUNS: u32 = 120;

/// Month `m`'s tile (0 is January).
const fn year_tile(m: u16) -> Rect {
    Rect::new(
        MARGIN + m % 3 * (YEAR_TILE.0 + YEAR_GAP),
        kit::CONTENT.y + m / 3 * (YEAR_TILE.1 + YEAR_GAP),
        YEAR_TILE.0,
        YEAR_TILE.1,
    )
}

/// Day `d`'s cell in its month's tile: `col` its weekday column, `row`
/// its week.
const fn year_cell(tile: Rect, col: u16, row: u16) -> Rect {
    Rect::new(
        tile.x + 7 + col * YEAR_DAY,
        tile.y + YEAR_ROW0 + row * YEAR_WEEK,
        YEAR_DAY,
        YEAR_STRIP,
    )
}

/// Whether a record with categories list `cats` shows under the filter
/// `only`: always when it is empty, else when it holds one (any case).
fn wanted(only: &[rp_app::Text<24>], cats: &[u8]) -> bool {
    only.is_empty()
        || rp_pim::keep::names(cats).any(|c| only.iter().any(|o| o.get().eq_ignore_ascii_case(c)))
}

/// Categories offered as chips on the calendars' screen at most.
const CAT_CHIPS: usize = 8;
/// A category chip's height, and the gap between chips.
const CHIP_H: u16 = 34;
const CHIP_GAP: u16 = 8;

/// Motion the user started (design-language.md "Motion": started only by
/// the user's own act, [`motion::FRAMES`] steps, one a refresh, timed by
/// the clock: [`motion::steps`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Motion {
    /// The week strip from `from` px to `to` px (`to` a whole strip: the
    /// week changes when it lands), frame `k`.
    Slide { from: i16, to: i16, k: u8 },
    /// A zoom from view `from` to view `to` (the view is `to` already),
    /// growing out of or shrinking into the shallower view's `cell` (the
    /// day's cell, the week's row, the day's column), frame `k`.
    Zoom {
        from: View,
        to: View,
        cell: Rect,
        k: u8,
    },
    /// Month and Week unfolding into one another (R532, 2026-12-05): `deeper`
    /// the month's row becoming the week, else the week folding back into its
    /// row; frame `k` ([`Calendar::unfold_view`]).
    Unfold { deeper: bool, k: u8 },
}

/// Where the tab views start under the band: the frame's content (R469).
const VIEW_TOP: u16 = kit::CONTENT.y;
/// The month grid's first row (the month's name 28, the weekdays 20).
const MONTH_GRID: u16 = VIEW_TOP + 48;
/// A month cell's height.
const MONTH_CH: u16 = 46;
/// The week view: the hours' column's right edge, a slim day's width.
const WEEK_X0: u16 = MARGIN + 36;
const WEEK_SLIM: u16 = 40;
/// A folded weekend day's width (the five-day week): a strip its
/// appointments still show in as slivers of their colour.
const WEEK_FOLD: u16 = 10;
/// The week view's hours: the first shown and the one after the last.
const WEEK_HOURS: (u16, u16) = (8, 21);

/// The week view's column `i` with the wide one on `lens`: its left edge
/// and width. `fold` is the columns folded to a strip (the five-day
/// week's weekend, bit `i` for column `i`): their room goes to the other
/// slim days, the wide one keeps its width, and the lens's own day is
/// never folded (a weekend day chosen opens as any other).
fn week_col(lens: u16, i: u16, fold: u8) -> (u16, u16) {
    let fold = fold & !(1 << lens) & 0x7F;
    let nf = fold.count_ones() as u16;
    let slim = (6 * WEEK_SLIM - nf * WEEK_FOLD) / (6 - nf);
    let wide = WIDE - 36 - nf * WEEK_FOLD - (6 - nf) * slim;
    let width = |j: u16| {
        if j == lens {
            wide
        } else if fold & (1 << j) != 0 {
            WEEK_FOLD
        } else {
            slim
        }
    };
    let mut x = WEEK_X0;
    let mut j = 0;
    while j < i {
        x += width(j);
        j += 1;
    }
    (x, width(i))
}

/// The week view's rows under `top`: where the hours start, and an hour's
/// height.
const fn week_rows(top: u16) -> (u16, u16) {
    let y0 = top + 46;
    (y0, (BOTTOM - y0) / (WEEK_HOURS.1 - WEEK_HOURS.0))
}

/// Where the week view draws appointment `k` of a day's `timed` list in
/// column `i`; `None` when it shows none (no length, or outside its hours).
fn week_block(timed: &[Appt], k: usize, (lens, i, fold): (u16, u16, u8), top: u16) -> Option<Rect> {
    let a = &timed[k];
    let (h0, h1) = WEEK_HOURS;
    if a.len == 0 || a.start < h0 * 60 || a.start >= h1 * 60 {
        return None;
    }
    let (cx0, cw) = week_col(lens, i, fold);
    let (y0, per) = week_rows(top);
    let over = |b: &Appt| b.len != 0 && b.start < a.start + a.len && a.start < b.start + b.len;
    let lanes = timed.iter().filter(|b| over(b)).count().max(1) as u16;
    let lane = timed[..k].iter().filter(|b| over(b)).count() as u16;
    let lw = (cw.saturating_sub(4) / lanes).max(2);
    let by = y0 + (a.start - h0 * 60) * per / 60;
    // (The glass needs its two corners' height: 24.)
    let bh = (a.len * per / 60).max(if i == lens { 30 } else { 8 });
    Some(Rect::new(
        cx0 + 2 + lane * lw,
        by + 1,
        (lw - 2).max(1),
        bh - 2,
    ))
}

/// `a` to `b`, `p` 256ths of the way.
#[inline(never)]
fn mix(a: u16, b: u16, p: i32) -> u16 {
    (i32::from(a) + (i32::from(b) - i32::from(a)) * p / 256).clamp(0, i32::from(u16::MAX)) as u16
}

/// Rectangle `a` to `b`, `p` 256ths of the way (each edge on its own).
#[inline(never)]
fn mix_rect(a: Rect, b: Rect, p: i32) -> Rect {
    let (x, y) = (mix(a.x, b.x, p), mix(a.y, b.y, p));
    let (r, bt) = (mix(a.right(), b.right(), p), mix(a.bottom(), b.bottom(), p));
    Rect::new(x, y, r.saturating_sub(x), bt.saturating_sub(y))
}

/// The views along the foot, and their words.
/// Calendar's settings (R412's one page; R411's ring and sound are the
/// default for a new appointment's alert).
const SETTINGS: [Setting; 9] = [
    Setting {
        section: b"NEW APPOINTMENTS",
        word: b"Alert",
        options: &[
            b"At the start",
            b"10 minutes before",
            b"1 hour before",
            b"1 day before",
            b"None",
        ],
        tone: false,
    },
    Setting {
        section: b"NEW APPOINTMENTS",
        word: b"Rings",
        options: &menu::RING_OPTIONS,
        tone: false,
    },
    Setting {
        section: b"NEW APPOINTMENTS",
        word: b"Sound",
        options: &menu::TONE_NAMES,
        tone: true,
    },
    // Windows Mobile's Options page, each a choice of its own: the view
    // it starts in, the week's first day (ours: the region's unless one
    // is chosen), half-hour lines in Day, and week numbers in Month.
    Setting {
        section: b"VIEWS",
        word: b"Opens on",
        options: &LABELS,
        tone: false,
    },
    Setting {
        section: b"VIEWS",
        word: b"Weeks start",
        options: &[b"As the region does", b"On Sunday", b"On Monday"],
        tone: false,
    },
    Setting {
        section: b"VIEWS",
        word: b"Half hours in Day",
        options: &[b"Not shown", b"A line each"],
        tone: false,
    },
    Setting {
        section: b"VIEWS",
        word: b"Week numbers",
        options: &[b"Not shown", b"In Month"],
        tone: false,
    },
    // Windows Mobile's 5-day week: ours folds the weekend to strips (its
    // appointments still seen) and gives the weekdays its room.
    Setting {
        section: b"VIEWS",
        word: b"Week view",
        options: &[b"Seven days", b"Five days"],
        tone: false,
    },
    // The international rule: lunar dates beside the days (rp_pim::lunar,
    // computed on each calendar's own clock).
    Setting {
        section: b"VIEWS",
        word: b"Lunar dates",
        options: &[b"Not shown", b"Chinese", b"Korean", b"Vietnamese"],
        tone: false,
    },
];
/// At the start (as quick add always did), one chime, the glass tone;
/// opens on Today, weeks as the region's, no half hours, no numbers.
const PREFS: [u8; SETTINGS.len()] = [0, 0, 0, 0, 0, 0, 0, 0, 0];
/// [`SETTINGS`]' places.
const P_OPENS: usize = 3;
const P_WEEK: usize = 4;
const P_HALF: usize = 5;
const P_NUMBERS: usize = 6;
const P_FIVE: usize = 7;
const P_LUNAR: usize = 8;

/// The ISO 8601 week number of `day`'s week (its Thursday's year counts):
/// Outlook's, and Europe's printed calendars'.
fn iso_week(day: i32) -> u8 {
    let thu = day - i32::from(date::weekday(day)) + 3;
    let jan1 = date::days_from(date::Date {
        year: date::date_of(thu).year,
        month: 1,
        day: 1,
    });
    ((thu - jan1) / 7 + 1) as u8
}
/// The Alert setting's lead, minutes (its last value: none).
const ALERT_LEADS: [u32; 4] = [0, 10, 60, 1440];
/// The tab views' three-dot menu (R412), before Settings and About.
const ACTIONS: [menu::Action; 5] = [
    // R867: the left softkey is Back in every app; going to today moved here
    menu::Action::new(b"Go to today", b"today chosen in the view shown"),
    menu::Action::new(b"Calendars", b"show or hide; import, export, online"),
    menu::Action::new(b"Find", b"any appointment, whenever it is"),
    menu::Action::new(b"Time zone", b"where this device is"),
    menu::Action::new(b"Year", b"the year at a glance"),
];

const TABS: [View; 5] = [View::Home, View::Agenda, View::Day, View::Week, View::Month];
const LABELS: [&[u8]; 5] = [b"Today", b"Agenda", b"Day", b"Week", b"Month"];
/// Where a view's content ends: the foot tabs' top.
const BOTTOM: u16 = kit::CONTENT.y + kit::CONTENT.h;
const WEEKDAYS: [&[u8]; 7] = [b"MON", b"TUE", b"WED", b"THU", b"FRI", b"SAT", b"SUN"];
const WEEKDAY_NAMES: [&[u8]; 7] = [
    b"Monday",
    b"Tuesday",
    b"Wednesday",
    b"Thursday",
    b"Friday",
    b"Saturday",
    b"Sunday",
];
const MONTHS: [&[u8]; 12] = [
    b"January",
    b"February",
    b"March",
    b"April",
    b"May",
    b"June",
    b"July",
    b"August",
    b"September",
    b"October",
    b"November",
    b"December",
];

/// Day `day`'s place in its week (0 the week's first day): Sunday starts
/// the week in the US (the region's custom), Monday elsewhere.
fn in_week(day: i32, us: bool) -> i32 {
    let w = i32::from(date::weekday(day)); // 0 Monday
    if us { (w + 1) % 7 } else { w }
}

/// The weekday's short name for column `i` of a week.
fn column_name(i: u16, us: bool) -> &'static [u8] {
    let k = if us {
        (usize::from(i) + 6) % 7
    } else {
        usize::from(i)
    };
    WEEKDAYS[k]
}

/// A small writer into a fixed buffer (no allocation).
struct Buf<const N: usize> {
    b: [u8; N],
    n: usize,
}

impl<const N: usize> Buf<N> {
    const fn new() -> Self {
        Self { b: [0; N], n: 0 }
    }
    fn s(&mut self, s: &[u8]) -> &mut Self {
        for &c in s {
            if self.n < N {
                self.b[self.n] = c;
                self.n += 1;
            }
        }
        self
    }
    fn num(&mut self, v: u32) -> &mut Self {
        let mut d = [0u8; 10];
        let mut i = d.len();
        let mut v = v;
        loop {
            i -= 1;
            d[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        let tail = d;
        self.s(&tail[i..])
    }
    /// Day `day`'s date, short month, in the region's order: "Jan 1" in
    /// the US, "1 Jan" elsewhere (R377: every date the calendar writes
    /// goes through here, so none is written one way only).
    /// A temperature, below zero with its minus.
    fn deg(&mut self, v: i32) -> &mut Self {
        if v < 0 {
            self.s(b"-");
        }
        self.num(v.unsigned_abs())
    }
    fn date(&mut self, day: i32, us: bool) -> &mut Self {
        let d = date::date_of(day);
        let month = &MONTHS[usize::from(d.month - 1)][..3];
        if us {
            self.s(month).s(b" ").num(u32::from(d.day))
        } else {
            self.num(u32::from(d.day)).s(b" ").s(month)
        }
    }
    fn get(&self) -> &[u8] {
        &self.b[..self.n]
    }
}

/// ":00" to ":59", one after another (the gauge's minutes on the 24-hour
/// clock, a slice each).
static MINUTES: [u8; 180] = {
    let mut b = [0u8; 180];
    let mut i = 0;
    while i < 60 {
        b[i * 3] = b':';
        b[i * 3 + 1] = b'0' + (i / 10) as u8;
        b[i * 3 + 2] = b'0' + (i % 10) as u8;
        i += 1;
    }
    b
};

/// A time of day in the clock chosen: "3:00 PM" or "15:00" (R383: the
/// one writer every app shares).
fn clock(m: u16, clock12: bool) -> rp_app::Text<8> {
    rp_app::clock::time(m, clock12)
}

/// Every field's start, made as a value or straight into a slot
/// (`rp_hal_mem::in_place!`): one list for [`Calendar::new`] and
/// [`Calendar::new_in`].
macro_rules! calendar_start {
    ($rows:expr, $n_cals:expr, $today:expr; $($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Calendar {
            queue: [0; 8],
            said: "",
            n_queue: 0,
            cal_rows: [(Rect::new(0, 0, 0, 0), 0); 8],
            pad: None,
            edit: None,
            places: [(Text::EMPTY, Text::EMPTY); 3],
            n_places: 0,
            cat_sugg: [Text::EMPTY; 3],
            n_cat_sugg: 0,
            place_asked: Text::EMPTY,
            rows_at: [(Rect::new(0, 0, 0, 0), 0, false, 0); 12],
            n_rows: 0,
            hits: kit::Hits::new(),
            focus: kit::Focus::default(),
            menu: Menu::new(),
            agenda_scroll: rp_app::scroll::List::new(),
            agenda_view: Rect::new(0, 0, 0, 0),
            cal_scroll: rp_app::scroll::List::new(),
            cal_view: Rect::new(0, 0, 0, 0),
            month_scroll: rp_app::scroll::List::new(),
            month_view: Rect::new(0, 0, 0, 0),
            month_day: i32::MIN,
            month_n: 0,
            agenda_day: 0,
            alert_pick: false,
            pick_at: menu::AlertRects {
                when: Rect::new(0, 0, 0, 0),
                when_n: 0,
                rings: Rect::new(0, 0, 0, 0),
                tones: [Rect::new(0, 0, 0, 0); 6],
            },
            prefs: PREFS,
            prefs_read: false,
            set_rows: [Rect::new(0, 0, 0, 0); SETTINGS.len()],
            set_focus: None,
            set_scroll: rp_app::scroll::List::new(),
            sound: None,
            find: [0; 32],
            find_n: 0,
            find_typing: false,
            goto_day: None,
            find_rows: [(Rect::new(0, 0, 0, 0), 0); 9],
            find_k: [0; 9],
            n_find: 0,
            find_scroll: rp_app::scroll::List::new(),
            find_total: 0,
            n_cal_rows: 0,
            want_list: false,
            asked: Asked::Nothing,
            status: b"",
            synced: 0,
            cals: $rows,
            n_cals: $n_cals,
            appts: @each None,
            n_appts: 0,
            days: @each OnDay { day: 0, start: 0, of: 0 },
            n_days: 0,
            seen: None,
            bdays_seen: None,
            view: View::Home,
            day: $today,
            line: [0; 64],
            line_n: 0,
            refused: (0, b""),
            ring: None,
            chosen: None,
            painted: false,
            gauge: None,
            under: View::Home,
            motion: None,
            motion_at: None,
            slide: 0,
            drag: None,
            strip_at: None,
            ring_slices: [None; 4],
            marks: [None; 5],
            io: @with files::Io::new_in,
            status_text: Text::EMPTY,
            only: [rp_app::Text::EMPTY; 4],
            n_only: 0,
            cat_chips: [(Rect::new(0, 0, 0, 0), rp_app::Text::EMPTY); CAT_CHIPS],
            n_cat_chips: 0,
            only_gen: 0,
            busy: [0; 46],
            busy_key: None,
            lunar_months: [None; 3],
        })
    };
}

/// Why the store did not take a typed appointment, for the user.
const fn not_added(e: rp_pim::store::Error) -> &'static [u8] {
    match e {
        rp_pim::store::Error::Full => b"Not added: no room, remove some first",
        rp_pim::store::Error::Loading => b"Not added yet: still reading the card",
        _ => b"Not added: try again",
    }
}

impl Calendar {
    /// A calendar on `today` showing the store's calendars, `cals` until
    /// the store holds one.
    #[must_use]
    pub fn new(cals: &'static [Cal], today: i32) -> Self {
        let mut rows = [CalRow {
            id: 0,
            name: Text::EMPTY,
            colour: kit::IDENTITY[0],
            hidden: false,
            contacts: false,
        }; 8];
        for (r, c) in rows.iter_mut().zip(cals) {
            r.name = Text::of(c.name);
            r.colour = c.colour;
        }
        calendar_start!(rows, cals.len().clamp(1, 8), today; value)
    }

    /// [`Calendar::new`] made straight into `slot` (the program's, in
    /// `.bss`), a field at a time: made on the stack and moved it was a
    /// 22 KB frame (the stack rule, P6: 4 KB).
    pub fn new_in<'s>(
        slot: &'s mut core::mem::MaybeUninit<Self>,
        cals: &'static [Cal],
        today: i32,
    ) -> &'s mut Self {
        let rows = Self::rows_of(cals);
        calendar_start!(rows, cals.len().clamp(1, 8), today; slot,)
    }

    /// The calendars' rows before the store has any.
    fn rows_of(cals: &'static [Cal]) -> [CalRow; 8] {
        let mut rows = [CalRow {
            id: 0,
            name: Text::EMPTY,
            colour: kit::IDENTITY[0],
            hidden: false,
            contacts: false,
        }; 8];
        for (r, c) in rows.iter_mut().zip(cals) {
            r.name = Text::of(c.name);
            r.colour = c.colour;
        }
        rows
    }

    /// The list made again from the store when its records changed or
    /// the chosen day left the window: the calendars, then every
    /// appointment in the window, a repeating one on each day it occurs.
    fn refresh(&mut self, cx: &Ctx) {
        let Some(cell) = cx.pim else { return };
        let Ok(guard) = cell.try_borrow() else { return };
        let Some(store) = guard.as_ref() else { return };
        let from = self.day - 7;
        let changes = store.changes();
        if self
            .seen
            .is_some_and(|(c, f)| c == changes && self.day >= f + 7 && self.day < f + WINDOW - 7)
        {
            return;
        }
        self.seen = Some((changes, from));
        (self.io.device, self.io.guessed) = files::device_zone(store, cx);
        let device = self.io.device;
        let mut n_cals = 0;
        for r in store.all(Kind::Calendar) {
            if n_cals < self.cals.len() {
                self.cals[n_cals] = CalRow {
                    id: r.id,
                    name: Text::of(r.text(tag::NAME)),
                    colour: kit::IDENTITY[(r.num(tag::COLOUR).unwrap_or(0) % 8) as usize],
                    hidden: r.num(tag::HIDDEN) == Some(1),
                    contacts: r.text(tag::SOURCE) == rp_pim::birthdays::SOURCE,
                };
                n_cals += 1;
            }
        }
        if n_cals > 0 {
            self.n_cals = n_cals;
        }
        self.appts = [None; MAX];
        self.n_appts = 0;
        self.n_days = 0;
        for r in store.all(Kind::Appointment) {
            let start = r.num(tag::START).unwrap_or(0);
            let first = date::day_of(start);
            let minute = (start % date::DAY_MIN) as u16;
            let len = if r.num(tag::ALL_DAY) == Some(1) {
                0
            } else {
                r.num(tag::MINUTES).unwrap_or(60).clamp(1, 24 * 60) as u16
            };
            let cal = r
                .num(tag::CAL)
                .and_then(|id| self.cals[..self.n_cals].iter().position(|c| c.id == id))
                .unwrap_or(0) as u8;
            // A hidden calendar's appointments stay out of every view.
            if self.cals[usize::from(cal)].hidden || !self.wanted(r.text(tag::CATEGORIES)) {
                continue;
            }
            let rule = r
                .num(tag::REPEAT)
                .and_then(|v| rp_pim::repeat::Rule::unpack(v, first));
            // A time kept in another zone, shown in the device's: each
            // occurrence moved on its own day (a clock change between
            // them moves one and not the other).
            let zone = r.text(tag::ZONE);
            let at = |day: i32| {
                let wall = date::start_of(day) + u32::from(minute);
                if len == 0 {
                    (day, minute)
                } else {
                    let s = files::shown(device, zone, wall);
                    (date::day_of(s), (s % date::DAY_MIN) as u16)
                }
            };
            // Its marks: an alert, a note, people (a file's attendees kept
            // whole), private.
            let marks = (if r.text(tag::REMIND).is_empty() {
                0
            } else {
                MARK_ALERT
            }) | (if r.text(tag::NOTE).is_empty() {
                0
            } else {
                MARK_NOTE
            }) | (if r.text(tag::KEEP).windows(9).any(|w| {
                w.eq_ignore_ascii_case(b"\nATTENDEE") || w.eq_ignore_ascii_case(b"ATTENDEE;")
            }) || r.text(tag::KEEP).starts_with(b"ATTENDEE")
            {
                MARK_PEOPLE
            } else {
                0
            }) | (if r.num(tag::PRIVATE).is_some() {
                MARK_PRIVATE
            } else {
                0
            });
            let make = |day: i32| Appt {
                day: at(day).0,
                start: at(day).1,
                len,
                title: Text::of(r.text(tag::TITLE)),
                place: Text::of(r.text(tag::PLACE)),
                cal,
                repeats: rule.is_some(),
                marks,
                task: false,
                id: r.id,
            };
            let inside = |day: i32| {
                let d = at(day).0;
                d >= from && d < from + WINDOW
            };
            match rule {
                None if inside(first) => self.keep(make(first), true),
                None => {}
                Some(rule) => {
                    // A day either side: a zone's day can be the device's
                    // day before or after.
                    let mut new = true;
                    for day in (from - 1).max(first)..from + WINDOW + 1 {
                        // (A day the appointment leaves out is no
                        // occurrence: R525.)
                        if rule.occurs(first, day)
                            && !rp_pim::left_out::left_out(r.text(tag::LEFT_OUT), day)
                            && inside(day)
                        {
                            self.keep(make(day), new);
                            new = false;
                        }
                    }
                }
            }
        }
        // The Birthdays calendar: the contacts' birthdays and anniversaries
        // on their days, all day, unless it is hidden. Its rows carry the
        // contact's id: the editor opens appointments only.
        if let Some(b) = self.cals[..self.n_cals]
            .iter()
            .position(|c| c.contacts && !c.hidden)
        {
            rp_pim::birthdays::all(store, from, WINDOW, |e| {
                let Some(r) = store.get(e.id) else { return };
                let mut t = [0u8; 40];
                let n = rp_pim::birthdays::title(&r, &e, &mut t);
                did::shown(did::w(31));
                let row = Appt {
                    day: e.day,
                    start: 0,
                    len: 0,
                    title: Text::of(&t[..n]),
                    place: Text::EMPTY,
                    cal: b as u8,
                    repeats: true,
                    marks: 0,
                    task: false,
                    id: e.id,
                };
                self.keep(row, true);
            });
        }
        // Tasks on their due days (calendar-rule0.md, tasks-rule0.md: the
        // tie-in), the open ones, in the tasks' blue; a repeating one on
        // each of its days to come as well (Fantastical shows repeating
        // reminders once; the agenda is where the week is planned). An
        // "after done" task shows on its due day only: its next day is
        // not known until it is done.
        let (only, n_only) = (self.only, self.n_only);
        for r in store.all(Kind::Task).filter(|r| {
            r.num(tag::DONE).is_none()
                && r.num(tag::PARENT).is_none()
                && wanted(&only[..n_only], r.text(tag::CATEGORIES))
        }) {
            let Some(due) = r.num(tag::DUE).map(|d| d as i32) else {
                continue;
            };
            let rule = r
                .num(tag::REPEAT)
                .and_then(|v| rp_pim::repeat::Rule::unpack(v, due));
            let mut new = true;
            for day in due.max(from)..from + WINDOW {
                if day != due && !rule.is_some_and(|x| x.occurs(due, day)) {
                    if rule.is_none() {
                        break;
                    }
                    continue;
                }
                let row = Appt {
                    day,
                    start: 0,
                    len: 0,
                    title: Text::of(r.text(tag::TITLE)),
                    place: Text::EMPTY,
                    cal: 0,
                    repeats: rule.is_some(),
                    marks: 0,
                    task: true,
                    id: r.id,
                };
                self.keep(row, new);
                did::shown(did::w(32));
                new = false;
            }
        }
    }

    /// One day of an appointment kept for the views: `new` the first time
    /// it comes, its words held once and its other days pointing at them.
    /// (Each day held its own words: two that repeat daily filled the
    /// window, and whatever came after them was in no view.)
    fn keep(&mut self, a: Appt, new: bool) {
        if new {
            if self.n_appts >= MAX {
                return;
            }
            self.appts[self.n_appts] = Some(a);
            self.n_appts += 1;
        }
        // (None yet: its first day found no room.)
        let Some(of) = self.n_appts.checked_sub(1) else {
            return;
        };
        if self.appts[of].is_none_or(|x| x.id != a.id) || self.n_days >= DAYS {
            return;
        }
        self.days[self.n_days] = OnDay {
            day: a.day,
            start: a.start,
            of: of as u16,
        };
        self.n_days += 1;
    }

    /// The Birthdays calendar's record made the first time a contact has a
    /// birthday or an anniversary (in the eighth colour, the previews'
    /// Birthdays calendar's; shown and hidden as any calendar). A store
    /// with no calendar yet keeps this device's own first, so appointments
    /// with none still belong to it. Looked at once per change of the
    /// store.
    fn ensure_birthdays(&mut self, cx: &Ctx) {
        let Some(cell) = cx.pim else { return };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        if self.bdays_seen == Some(store.changes()) {
            return;
        }
        self.bdays_seen = Some(store.changes());
        if rp_pim::birthdays::calendar(store).is_some() || !rp_pim::birthdays::any(store) {
            return;
        }
        if store.all(Kind::Calendar).next().is_none() {
            let first = &self.cals[0];
            let c = kit::IDENTITY
                .iter()
                .position(|&x| x == first.colour)
                .unwrap_or(0) as u32;
            let _ = store.put(
                Kind::Calendar,
                None,
                &[
                    (tag::NAME, first.name.get()),
                    (tag::COLOUR, &c.to_le_bytes()),
                ],
            );
        }
        let _ = store.put(
            Kind::Calendar,
            None,
            &[
                (tag::NAME, b"Birthdays"),
                (tag::COLOUR, &7u32.to_le_bytes()),
                (tag::SOURCE, rp_pim::birthdays::SOURCE),
            ],
        );
        self.bdays_seen = Some(store.changes());
        self.seen = None;
    }

    /// Opens appointment `id` (or a new one from the quick-add line) in the
    /// editor.
    /// A kept appointment opened from a view's row on `day` (shown in the
    /// device's zone): its editor, knowing the day a repeat's Delete can
    /// leave out (R566).
    fn open_on(&mut self, cx: &Ctx, id: u32, day: i32) {
        self.open_edit(cx, Some(id));
        if let Some(e) = self.edit.as_mut() {
            e.shown = Some(day);
        }
    }

    /// The repeat `id`'s occurrence shown on `shown` left out (R566): its
    /// own wall day found (a zone's day can be the device's day before or
    /// after, as the views place it) and added to its days left out, the
    /// rest of the repeat kept. Nothing changes if none falls there.
    fn leave_out(cx: &Ctx, device: Option<rp_pim::zone::Zone>, id: u32, shown: i32) {
        let Some(cell) = cx.pim else { return };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        let Some(r) = store.get(id) else { return };
        let start = r.num(tag::START).unwrap_or(0);
        let first = date::day_of(start);
        let minute = start % date::DAY_MIN;
        let all_day = r.num(tag::ALL_DAY) == Some(1);
        let Some(rule) = r
            .num(tag::REPEAT)
            .and_then(|v| rp_pim::repeat::Rule::unpack(v, first))
        else {
            return;
        };
        let zone = r.text(tag::ZONE);
        let own = (shown - 1..=shown + 1).find(|&d| {
            let s = date::start_of(d) + minute;
            let on = if all_day {
                d
            } else {
                date::day_of(files::shown(device, zone, s))
            };
            on == shown && rule.occurs(first, d)
        });
        let Some(own) = own else { return };
        let mut out = rp_pim::left_out::LeftOut::new();
        for d in rp_pim::left_out::days(r.text(tag::LEFT_OUT)) {
            out.leave_out(d);
        }
        if out.leave_out(own) && store.change(id, &[(tag::LEFT_OUT, out.bytes())]).is_ok() {
            did::did(did::w(18));
        }
    }

    fn open_edit(&mut self, cx: &Ctx, id: Option<u32>) {
        let mut e = Edit {
            id,
            title: [0; 64],
            title_n: 0,
            place: [0; 64],
            place_n: 0,
            day: self.day,
            start: 9 * 60,
            len: 60,
            all_day: false,
            repeat: 0,
            kept_rule: None,
            // At its time (it was a quarter of an hour before: the user on
            // the X51v, 2026-11-15, set one a few minutes off, the alert's
            // time was past as it was made, and; run today-0150 has no
            // reminder in 814 s).
            alerts: 1 << 1,
            alert_other: 0,
            alert_at: 1,
            kept: [0; 4 * rp_pim::remind::LEADS_MAX],
            kept_n: 0,
            alerts_changed: true,
            ring: self.prefs[1],
            tone: self.prefs[2],
            cal: 0,
            read_only: false,
            typing: None,
            confirm_delete: false,
            shown: None,
            task_made: false,
            row: None,
            zone: rp_pim::net::Short::new(),
            more: false,
            note: [0; NOTE_MAX],
            note_n: 0,
            note_changed: false,
            cats: [0; CATS_MAX],
            cats_n: 0,
            cats_changed: false,
            private: false,
            busy: 2,
        };
        match id {
            Some(id) => {
                let Some(cell) = cx.pim else { return };
                let Ok(guard) = cell.try_borrow() else { return };
                let Some(store) = guard.as_ref() else { return };
                let Some(r) = store.get(id) else { return };
                // A birthday's row is its contact: nothing to edit here.
                if r.kind != Kind::Appointment {
                    return;
                }
                let t = r.text(tag::TITLE);
                e.title_n = t.len().min(64);
                e.title[..e.title_n].copy_from_slice(&t[..e.title_n]);
                let pl = r.text(tag::PLACE);
                e.place_n = pl.len().min(64);
                e.place[..e.place_n].copy_from_slice(&pl[..e.place_n]);
                e.all_day = r.num(tag::ALL_DAY) == Some(1);
                e.zone.push(r.text(tag::ZONE));
                let at = r.num(tag::START).unwrap_or(0);
                let at = if e.all_day {
                    at
                } else {
                    files::shown(self.io.device, e.zone.get(), at)
                };
                e.day = date::day_of(at);
                e.start = (at % date::DAY_MIN) as u16;
                e.len = r.num(tag::MINUTES).unwrap_or(60).min(24 * 60) as u16;
                let rule = r
                    .num(tag::REPEAT)
                    .and_then(|v| rp_pim::repeat::Rule::unpack(v, e.day));
                e.repeat = rule.map_or(0, |r| match r.every {
                    rp_pim::repeat::Every::Day => 1,
                    rp_pim::repeat::Every::Week => 2,
                    rp_pim::repeat::Every::MonthDate | rp_pim::repeat::Every::MonthWeekday => 3,
                    rp_pim::repeat::Every::Year => 4,
                });
                e.kept_rule = rule.map(|r| (r, e.repeat));
                e.load_alerts(&r);
                if let Some(&v) = r.text(tag::RING).first() {
                    e.ring = v.min(1);
                }
                if let Some(&v) = r.text(tag::TONE).first() {
                    e.tone = v.min(5);
                }
                let cal = r.num(tag::CAL);
                e.cal = cal
                    .and_then(|c| self.cals[..self.n_cals].iter().position(|x| x.id == c))
                    .unwrap_or(0);
                e.read_only = cal
                    .and_then(|c| store.get(c))
                    .is_some_and(|c| c.text(tag::SOURCE).starts_with(b"ical:"));
                let n = r.text(tag::NOTE);
                e.note_n = n.len().min(NOTE_MAX);
                e.note[..e.note_n].copy_from_slice(&n[..e.note_n]);
                // One name a line, typed as "a, b".
                let mut k = 0;
                for (i, c) in r.text(tag::CATEGORIES).split(|&b| b == b'\n').enumerate() {
                    for &b in if i > 0 { &b", "[..] } else { b"" }.iter().chain(c) {
                        if k < CATS_MAX {
                            e.cats[k] = b;
                            k += 1;
                        }
                    }
                }
                e.cats_n = k;
                e.private = r.num(tag::PRIVATE).is_some();
                e.busy = r.num(tag::BUSY).map_or(2, |v| v.min(3) as u8);
            }
            None => {
                // A new one is kept in the device's zone: it stays at its
                // moment if the device later moves to another.
                if let Some(z) = self.io.device {
                    let mut b = [0u8; 40];
                    let n = z.name(&mut b);
                    e.zone.push(&b[..n]);
                }
                // From the quick-add line: what the parser understood.
                let line = &self.line[..self.line_n];
                let mut title = [0u8; rp_pim::quick::TITLE_MAX];
                let (q, tn) = rp_pim::quick::parse(line, cx.now.day, cx.us, &mut title);
                e.title_n = tn.min(64);
                e.title[..e.title_n].copy_from_slice(&title[..e.title_n]);
                e.day = q.day.unwrap_or(cx.now.day);
                match q.time {
                    Some(t) => e.start = t,
                    None => e.all_day = true,
                }
                e.len = q.minutes.unwrap_or(60);
            }
        }
        self.edit = Some(e);
        self.view = View::Edit;
    }

    /// The editor kept to the store (a new appointment added), back to
    /// the agenda.
    fn save_edit(&mut self, cx: &Ctx) -> bool {
        let Some(e) = self.edit else { return false };
        if e.read_only || e.title_n == 0 {
            return false;
        }
        let le = |v: u32| v.to_le_bytes();
        let start = date::start_of(e.day) + if e.all_day { 0 } else { u32::from(e.start) };
        // The device's time typed, kept as the time of the appointment's
        // own zone.
        let start = if e.all_day {
            start
        } else {
            files::kept(self.io.device, e.zone.get(), start)
        };
        let (st, mi, one) = (le(start), le(u32::from(e.len.max(5))), le(1));
        let cal = le(self.cals[e.cal.min(self.n_cals - 1)].id);
        let rule = (e.repeat > 0).then(|| {
            use rp_pim::repeat::{Every, Rule};
            // Its own rule while its chip is chosen; a chip changed is the
            // plain rule it names.
            if let Some((r, _)) = e.kept_rule.filter(|&(_, c)| c == e.repeat) {
                return le(r.pack(e.day));
            }
            let every =
                [Every::Day, Every::Week, Every::MonthDate, Every::Year][usize::from(e.repeat - 1)];
            le(Rule {
                every,
                n: 1,
                days: 0,
                until: None,
                after: false,
            }
            .pack(e.day))
        });
        // Several alerts (rp_pim::remind): the chips' leads, or the
        // record's own as they were when the row wasn't changed.
        let mut alert = [0u8; 4 * rp_pim::remind::LEADS_MAX];
        let alert_n = if e.alerts_changed {
            let (v, n) = e.leads();
            rp_pim::remind::pack(&v[..n], &mut alert)
        } else {
            let n = usize::from(e.kept_n);
            alert[..n].copy_from_slice(&e.kept[..n]);
            n
        };
        let (ring, tone) = ([e.ring], [e.tone]);
        // The categories line back to one name a line.
        let mut cats = [0u8; CATS_MAX];
        let mut cn = 0;
        for c in e.cats[..e.cats_n]
            .split(|&b| b == b',')
            .map(<[u8]>::trim_ascii)
            .filter(|c| !c.is_empty())
        {
            for &b in if cn > 0 { &b"\n"[..] } else { b"" }.iter().chain(c) {
                if cn < CATS_MAX {
                    cats[cn] = b;
                    cn += 1;
                }
            }
        }
        let busy = le(u32::from(e.busy));
        let mut more: [(u8, &[u8]); 4] = [
            (tag::PRIVATE, if e.private { &one } else { &[] }),
            // Busy is the store's absent value: only the others kept.
            (tag::BUSY, if e.busy == 2 { &[] } else { &busy }),
            (0, &[]),
            (0, &[]),
        ];
        let mut nm = 2;
        if e.note_changed || e.id.is_none() {
            more[nm] = (tag::NOTE, &e.note[..e.note_n]);
            nm += 1;
        }
        if e.cats_changed || e.id.is_none() {
            more[nm] = (tag::CATEGORIES, &cats[..cn]);
            nm += 1;
        }
        let mut fields: [(u8, &[u8]); 15] = [(0, &[]); 15];
        fields[11..11 + nm].copy_from_slice(&more[..nm]);
        let n_fields = 11 + nm;
        let base: [(u8, &[u8]); 11] = [
            (tag::RING, &ring),
            (tag::TONE, &tone),
            (tag::TITLE, &e.title[..e.title_n]),
            (tag::PLACE, &e.place[..e.place_n]),
            (tag::START, &st),
            (tag::MINUTES, &mi),
            (tag::CAL, &[]),
            (tag::ALL_DAY, &[]),
            (tag::REPEAT, &[]),
            (tag::REMIND, &[]),
            (tag::ZONE, if e.all_day { &[] } else { e.zone.get() }),
        ];
        fields[..11].copy_from_slice(&base);
        if self.cals[e.cal.min(self.n_cals - 1)].id != 0 {
            fields[6].1 = &cal;
        }
        if e.all_day {
            fields[7].1 = &one;
        }
        if let Some(r) = &rule {
            fields[8].1 = r;
        }
        if alert_n > 0 {
            fields[9].1 = &alert[..alert_n];
        }
        let Some(cell) = cx.pim else { return false };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(store) = guard.as_mut() else {
            return false;
        };
        // An edit changes the editor's fields only (an empty one removed):
        // the store keeps the rest (its calendar, a synced id, later tags).
        let fields = &fields[..n_fields];
        let ok = match e.id {
            Some(id) => store.change(id, fields).is_ok(),
            None => store.put(Kind::Appointment, None, fields).is_ok(),
        };
        if ok {
            self.seen = None;
            self.day = e.day;
            self.line_n = 0;
            let new = e.id.is_none();
            for (row, on) in [
                (did::w(9), new),
                (did::b(9), true),
                (did::w(10), rule.is_some()),
                (did::w(11), alert_n > 0 && e.alerts_changed),
                (did::w(12), cn > 0 && e.cats_changed),
                (did::w(13), e.busy != 2),
                (did::w(14), e.private),
                (did::w(15), e.note_changed && e.note_n > 0),
            ] {
                if on {
                    did::kept(row);
                }
            }
        }
        ok
    }

    /// "Make a task" (tasks-rule0.md: the tie-in with Calendar): a task in
    /// Tasks' first list with the appointment's title, due on its day (a
    /// repeating one's next day from the one shown), and a note saying
    /// where it came from: when and where the appointment is. Fantastical
    /// copies the title alone; the note keeps the time and place with the
    /// task, so it reads on its own in Tasks. True once it is kept.
    fn make_task(cx: &Ctx, e: &Edit) -> bool {
        let Some(cell) = cx.pim else { return false };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(store) = guard.as_mut() else {
            return false;
        };
        let rule =
            e.id.and_then(|id| store.get(id))
                .and_then(|r| r.num(tag::REPEAT))
                .and_then(|v| rp_pim::repeat::Rule::unpack(v, e.day));
        let due = match rule {
            Some(r) => {
                let from = e.day.max(cx.now.day);
                (from..from + 1462)
                    .find(|&d| r.occurs(e.day, d))
                    .unwrap_or(e.day)
            }
            None => e.day,
        };
        let mut note = Buf::<96>::new();
        note.s(b"From Calendar: ")
            .s(date::WEEKDAYS[usize::from(date::weekday(due))].as_bytes())
            .s(b" ")
            .date(due, cx.us);
        if !e.all_day {
            note.s(b", ").s(clock(e.start, cx.clock12).get());
        }
        if e.place_n > 0 {
            note.s(b", ").s(&e.place[..e.place_n]);
        }
        let list = store.all(Kind::List).next().map(|l| l.id.to_le_bytes());
        let day = (due.max(0) as u32).to_le_bytes();
        let mut fields: [(u8, &[u8]); 4] = [
            (tag::TITLE, &e.title[..e.title_n]),
            (tag::DUE, &day),
            (tag::NOTE, note.get()),
            (tag::LIST, &[]),
        ];
        let n = match &list {
            Some(l) => {
                fields[3].1 = l;
                4
            }
            None => 3,
        };
        let ok = e.title_n > 0 && store.put(Kind::Task, None, &fields[..n]).is_ok();
        if ok {
            did::did(did::b(16));
        }
        ok
    }

    /// The calendars an appointment can be put in (the editor's chips,
    /// four at most): every one but Birthdays, whose days are the
    /// contacts'.
    fn chip_cals(&self) -> ([usize; 4], usize) {
        let mut ix = [0; 4];
        let mut n = 0;
        for (i, c) in self.cals[..self.n_cals].iter().enumerate() {
            if !c.contacts && n < ix.len() {
                ix[n] = i;
                n += 1;
            }
        }
        (ix, n)
    }

    /// The editor's grouped cards.
    #[inline(never)]
    fn edit_view(&self, f: &mut Frame, cx: &Ctx) {
        let Some(e) = &self.edit else { return };
        if e.more {
            return Self::more_view(f, cx, e);
        }
        // More... (the note, categories, status, private, a copy).
        let mk = more_key(e.id.is_some(), e.read_only);
        kit::key(f, cx, mk, kit::KeyState::Rest);
        kit::centred(f, mk, mk.y + 27, cx.fonts.ui, TEXT, b"More...");
        let field = |f: &mut Frame, y: u16, label: &[u8], value: &[u8], on: bool| {
            let r = Rect::new(MARGIN, y, WIDE, 40);
            kit::panel(f, cx, r);
            kit::text(f, r.x + 12, r.y + 26, cx.fonts.label, DIM, label);
            if on {
                let at = Rect::new(r.x + 82, r.y, r.w - 82, r.h);
                kit::typed(f, cx, at, value, b"", true);
            } else {
                kit::fitted(f, r.x + 96, r.y + 27, cx.fonts.ui, TEXT, value, r.w - 108);
            }
        };
        field(
            f,
            E_TITLE,
            b"WHAT",
            &e.title[..e.title_n],
            e.typing == Some(EditText::Title),
        );
        field(
            f,
            E_PLACE,
            b"WHERE",
            &e.place[..e.place_n],
            e.typing == Some(EditText::Place),
        );
        // When: steppers with Aero keys at either end.
        let stepper = |f: &mut Frame, y: u16, label: &[u8], value: &[u8]| {
            let r = Rect::new(MARGIN, y, WIDE, 40);
            kit::panel(f, cx, r);
            kit::text(f, r.x + 12, r.y + 26, cx.fonts.label, DIM, label);
            for (x, w) in [(r.x + 120, b"<"), (r.right() - 52, b">")] {
                let k = Rect::new(x, r.y + 4, 44, 32);
                kit::key(f, cx, k, kit::KeyState::Rest);
                kit::centred(f, k, k.y + 22, cx.fonts.ui, TEXT, w);
            }
            kit::centred(
                f,
                Rect::new(r.x + 164, 0, r.w - 216, 1),
                r.y + 27,
                cx.fonts.ui,
                TEXT,
                value,
            );
        };
        let mut d = Buf::<32>::new();
        d.s(WEEKDAYS[usize::from(date::weekday(e.day))])
            .s(b" ")
            .date(e.day, cx.us);
        stepper(f, E_DAY, b"DAY", d.get());
        if e.all_day {
            stepper(f, E_START, b"STARTS", b"All day");
        } else {
            stepper(f, E_START, b"STARTS", clock(e.start, cx.clock12).get());
            // A time kept in another zone says where it is from, under
            // the row: "9:00 AM in New York".
            let device_name = self.io.device.map(|z| {
                let mut b = [0u8; 40];
                let n = z.name(&mut b);
                (b, n)
            });
            let other =
                !e.zone.is_empty() && device_name.is_none_or(|(b, n)| &b[..n] != e.zone.get());
            if other {
                let wall = files::kept(
                    self.io.device,
                    e.zone.get(),
                    date::start_of(e.day) + u32::from(e.start),
                );
                if let Some(note) = files::zone_note(e.zone.get(), wall, cx.clock12) {
                    kit::right(
                        f,
                        MARGIN + WIDE - 14,
                        E_LEN + 53,
                        cx.fonts.label,
                        tint::CALENDAR,
                        note.get(),
                    );
                }
            }
        }
        let mut l = Buf::<16>::new();
        if e.len >= 60 && e.len % 60 == 0 {
            l.num(u32::from(e.len / 60))
                .s(if e.len == 60 { b" hour" } else { b" hours" });
        } else {
            l.num(u32::from(e.len)).s(b" min");
        }
        stepper(f, E_LEN, b"LASTS", l.get());
        let chips_row = |f: &mut Frame, y: u16, label: &[u8], names: &[&[u8]], chosen: usize| {
            kit::text(f, MARGIN + 4, y - 4, cx.fonts.label, DIM, label);
            kit::chips(
                f,
                cx,
                Rect::new(MARGIN, y, WIDE, 30),
                names,
                chosen,
                tint::CALENDAR,
            );
        };
        chips_row(
            f,
            E_REPEAT + 14,
            b"REPEAT",
            &REPEAT_NAMES,
            usize::from(e.repeat),
        );
        // A rule the chip says only part of, in words beside the label
        // ("Every 2 weeks on Mon, Wed until Mar 3"): what is kept on save.
        if let Some((r, _)) = e
            .kept_rule
            .filter(|&(r, c)| c == e.repeat && !r.plain(e.day))
        {
            let mut w = [0u8; 64];
            let n = r.words(e.day, cx.us, &mut w);
            let x = MARGIN + 4 + cx.fonts.label.width(b"REPEAT") + 10;
            kit::text(f, x, E_REPEAT + 10, cx.fonts.label, tint::CALENDAR, &w[..n]);
        }
        // The quick leads, and any other to the minute (the sixth chip
        // brings the pad: a number and its unit, as Google Calendar's
        // custom alert; 2026-11-15).
        let mut other = Buf::<10>::new();
        if e.alerts & (1 << 5) != 0 {
            let m = e.alert_other;
            if m.is_multiple_of(1440) {
                other.num(m / 1440).s(b" DAY");
            } else if m.is_multiple_of(60) {
                other.num(m / 60).s(b" HR");
            } else {
                other.num(m).s(b" MIN");
            }
        } else {
            other.s(b"OTHER");
        }
        let alerts: [&[u8]; 6] = [
            ALERT_NAMES[0],
            b"START",
            ALERT_NAMES[2],
            ALERT_NAMES[3],
            ALERT_NAMES[4],
            other.get(),
        ];
        // Several on at once (each lit), NONE lit when none is; the
        // D-pad's chip ringed while the row is chosen.
        kit::text(f, MARGIN + 4, E_ALERT + 10, cx.fonts.label, DIM, b"ALERTS");
        // How they ring, and the way into the picker (R411).
        let mut rings = Buf::<48>::new();
        rings
            .s(if e.ring == 1 { b"ALARM, " } else { b"CHIME, " })
            .s(menu::TONE_NAMES[usize::from(e.tone.min(5))])
            .s(b"  >");
        let mut up = [0u8; 48];
        let n = rings.get().len();
        for (o, c) in up.iter_mut().zip(rings.get()) {
            *o = c.to_ascii_uppercase();
        }
        kit::right(
            f,
            RING_LINE.right(),
            E_ALERT + 10,
            cx.fonts.label,
            tint::CALENDAR,
            &up[..n],
        );
        let row = Rect::new(MARGIN, E_ALERT + 14, WIDE, 30);
        for (k, word) in alerts.iter().enumerate() {
            let on = if k == 0 {
                e.alerts == 0
            } else {
                e.alerts & (1 << k) != 0
            };
            kit::gel(f, cx, kit::chip(row, alerts.len(), k), word, on);
        }
        if e.row == Some(7) {
            f.push(rp_app::Cmd::Outline {
                r: kit::chip(row, alerts.len(), usize::from(e.alert_at)),
                color: TEXT,
            });
        }
        let mut names: [&[u8]; 4] = [b""; 4];
        let (ix, n) = self.chip_cals();
        for (k, &i) in ix[..n].iter().enumerate() {
            names[k] = self.cals[i].name.get();
        }
        chips_row(
            f,
            E_CAL + 14,
            b"CALENDAR",
            &names[..n],
            ix[..n].iter().position(|&i| i == e.cal).unwrap_or(0),
        );
        // A kept appointment (a calendar link's too) makes a task in
        // Tasks; one of this device's can be deleted beside it.
        if e.id.is_some() {
            let (made, delete) = edit_keys(e.read_only);
            kit::key(f, cx, made, kit::KeyState::Rest);
            kit::centred(
                f,
                made,
                made.y + 27,
                cx.fonts.ui,
                if e.task_made { tint::TASKS } else { TEXT },
                if e.task_made {
                    b"Task made in Tasks"
                } else {
                    b"Make a task"
                },
            );
            if let Some(r) = delete {
                kit::key(f, cx, r, kit::KeyState::Down);
                kit::centred(
                    f,
                    r,
                    r.y + 27,
                    cx.fonts.ui,
                    kit::LATE,
                    match (e.confirm_delete, e.asks_day()) {
                        (false, _) => b"Delete",
                        (true, false) => b"Tap again",
                        (true, true) => b"All of them",
                    },
                );
            }
            // A repeat's delete asked (R566): the key beside it leaves out
            // only the day it was opened on, as Delete's own "Tap again"
            // asks once (the kit's keys, nothing new to learn).
            if e.confirm_delete && e.asks_day() {
                kit::key(f, cx, made, kit::KeyState::Down);
                kit::centred(f, made, made.y + 27, cx.fonts.ui, kit::LATE, b"This day");
            }
        }
        if e.read_only {
            kit::text(
                f,
                MARGIN + 4,
                E_DELETE + 64,
                cx.fonts.ui,
                DIM,
                b"From a calendar link: read only",
            );
        }
        if let Some(&(top, h)) = e.row.and_then(|r| EDIT_ROWS.get(usize::from(r))) {
            kit::focus_ring(
                f,
                if e.row == Some(6) {
                    RING_LINE
                } else {
                    Rect::new(MARGIN, top, WIDE, h)
                },
            );
        }
    }

    /// The editor's More page: the note (wrapped, typed in sentences), the
    /// categories as one typed line, the status chips, private, and a copy
    /// (Windows Mobile's Notes tab and the rows past its form's first
    /// screen; ours one page, every row a tap).
    fn more_view(f: &mut Frame, cx: &Ctx, e: &Edit) {
        let typing = |t: EditText| e.typing == Some(t);
        kit::panel(f, cx, M_NOTE);
        kit::text(
            f,
            M_NOTE.x + 12,
            M_NOTE.y + 22,
            cx.fonts.label,
            DIM,
            b"NOTE",
        );
        let (mut y, mut end) = (M_NOTE.y + 46, M_NOTE.x + 12);
        let mut rows = 0u16;
        let note = &e.note[..e.note_n];
        if note.is_empty() && !typing(EditText::Note) {
            kit::text(f, M_NOTE.x + 12, y, cx.fonts.ui, DIM, b"None");
        }
        for line in note.split(|&b| b == b'\n') {
            kit::wrap(cx.fonts.ui, line, M_NOTE.w - 24, &mut |piece| {
                if rows < 4 {
                    kit::text(f, M_NOTE.x + 12, y, cx.fonts.ui, TEXT, piece);
                    end = M_NOTE.x + 12 + cx.fonts.ui.width(piece);
                    y += 22;
                }
                rows += 1;
            });
        }
        if typing(EditText::Note) {
            let y = if note.is_empty() { y } else { y - 22 };
            rp_app::typed::cursor(f, end + 1, y.saturating_sub(17), 22, cx.look.light);
        }
        kit::panel(f, cx, M_CATS);
        kit::text(
            f,
            M_CATS.x + 12,
            M_CATS.y + 26,
            cx.fonts.label,
            DIM,
            b"CATEGORIES",
        );
        let (cats, col): (&[u8], _) = if e.cats_n > 0 {
            (&e.cats[..e.cats_n], TEXT)
        } else {
            (b"None", DIM)
        };
        if typing(EditText::Cats) {
            let r = Rect::new(M_CATS.x + 114, M_CATS.y, M_CATS.w - 114, M_CATS.h);
            kit::typed(f, cx, r, &e.cats[..e.cats_n], b"", true);
        } else {
            kit::fitted(
                f,
                M_CATS.x + 120,
                M_CATS.y + 27,
                cx.fonts.ui,
                col,
                cats,
                M_CATS.w - 132,
            );
        }
        kit::text(
            f,
            MARGIN + 4,
            M_STATUS.y - 4,
            cx.fonts.label,
            DIM,
            b"STATUS",
        );
        kit::chips(
            f,
            cx,
            M_STATUS,
            &STATUS_NAMES,
            usize::from(e.busy),
            tint::CALENDAR,
        );
        kit::gel(f, cx, M_PRIVATE, b"PRIVATE", e.private);
        if e.id.is_some() && !e.read_only {
            kit::key(f, cx, M_COPY, kit::KeyState::Rest);
            kit::centred(f, M_COPY, M_COPY.y + 24, cx.fonts.ui, TEXT, b"Copy");
        }
        if let Some(r) = e
            .row
            .and_then(|r| more_rows(e).get(usize::from(r)).copied())
        {
            kit::focus_ring(f, r);
        }
    }

    /// The categories' suggestions for the part of the line being typed:
    /// every name given to an appointment, once, that starts with it (any
    /// case) and isn't on the line already.
    fn suggest_cats(&mut self, cx: &Ctx) {
        self.n_cat_sugg = 0;
        let Some(e) = self.edit.filter(|e| e.typing == Some(EditText::Cats)) else {
            return;
        };
        let line = &e.cats[..e.cats_n];
        let part = line
            .rsplit(|&b| b == b',')
            .next()
            .unwrap_or(line)
            .trim_ascii_start();
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return;
        };
        let Some(store) = guard.as_ref() else { return };
        for r in store.all(Kind::Appointment) {
            for name in r.text(tag::CATEGORIES).split(|&b| b == b'\n') {
                let fits = !name.is_empty()
                    && name.len() >= part.len()
                    && name[..part.len()].eq_ignore_ascii_case(part)
                    && !line
                        .split(|&b| b == b',')
                        .any(|c| c.trim_ascii().eq_ignore_ascii_case(name));
                let seen = self.cat_sugg[..self.n_cat_sugg]
                    .iter()
                    .any(|t| t.get().eq_ignore_ascii_case(name));
                if fits && !seen && self.n_cat_sugg < 3 {
                    self.cat_sugg[self.n_cat_sugg] = Text::of(name);
                    self.n_cat_sugg += 1;
                }
            }
        }
    }

    /// A tap on the More page (a read-only appointment's only shows).
    fn more_tap(&mut self, x: u16, y: u16) -> Reply {
        let Some(e) = self.edit.as_mut() else {
            return Reply::Nothing;
        };
        if e.read_only {
            return Reply::Nothing;
        }
        if M_NOTE.contains_point(x, y) {
            e.typing = Some(EditText::Note);
            did::did(did::w(15));
        } else if M_CATS.contains_point(x, y) {
            e.typing = Some(EditText::Cats);
            did::did(did::w(12));
        } else if M_STATUS.contains_point(x, y) {
            did::did(did::w(13));
            e.busy = (0..STATUS_NAMES.len())
                .find(|&k| kit::chip(M_STATUS, STATUS_NAMES.len(), k).contains_point(x, y))
                .unwrap_or(2) as u8;
        } else if M_PRIVATE.contains_point(x, y) {
            e.private = !e.private;
            did::did(did::w(14));
        } else if e.id.is_some() && M_COPY.contains_point(x, y) {
            // Windows Mobile's Copy and Paste in one: the editor becomes a
            // new appointment with everything this one has (its note and
            // categories too), on the first page to step its day; Done
            // adds it, the original left as it was.
            did::did(did::w(19));
            e.id = None;
            e.more = false;
            e.note_changed = true;
            e.cats_changed = true;
            e.task_made = false;
            e.confirm_delete = false;
            e.shown = None;
            e.row = None;
            e.typing = None;
        } else {
            e.typing = None;
        }
        Reply::Redraw
    }

    /// The D-pad on the More page: up and down from row to row, left and
    /// right along the status chips, the centre the row's tap.
    fn more_key(&mut self, k: Key) -> Reply {
        let Some(e) = self.edit.as_mut() else {
            return Reply::Nothing;
        };
        let rows = more_rows(e);
        let last = (rows.len() - 1) as u8;
        match (k, e.row) {
            (Key::Down, None) => e.row = Some(0),
            (Key::Up, None) => e.row = Some(last),
            (Key::Down, Some(r)) => e.row = Some((r + 1).min(last)),
            (Key::Up, Some(r)) => e.row = Some(r.saturating_sub(1)),
            (Key::Left | Key::Right, Some(2)) if !e.read_only => {
                e.busy = if k == Key::Right {
                    (e.busy + 1).min(3)
                } else {
                    e.busy.saturating_sub(1)
                };
                did::did(did::w(13));
            }
            (Key::Enter, Some(r)) => {
                let t = rows[usize::from(r)];
                let x = if r == 2 {
                    kit::chip(M_STATUS, STATUS_NAMES.len(), usize::from(e.busy)).x + 4
                } else {
                    t.x + t.w / 2
                };
                return self.more_tap(x, t.y + t.h / 2);
            }
            _ => return Reply::Nothing,
        }
        e.typing = None;
        Reply::Redraw
    }

    /// The D-pad in the editor (R203): up and down move from row to row;
    /// left and right change the row's value (the day, the start, the
    /// length a step; a row of chips to the one beside the chosen); the
    /// centre types in the title or the place and presses Delete. Each is
    /// the tap the stylus would make, so the two never differ. Windows
    /// Mobile's editor walks its fields in tab order and opens a picker
    /// for each.
    fn edit_key(&mut self, cx: &Ctx, k: Key) -> Reply {
        if self.edit.is_some_and(|e| e.more) {
            return self.more_key(k);
        }
        let (ix, n_cals) = self.chip_cals();
        let Some(e) = self.edit.as_mut() else {
            return Reply::Nothing;
        };
        let last = 9;
        let to = match (k, e.row) {
            (Key::Down, None) => 0,
            (Key::Up, None) => last,
            (Key::Down, Some(r)) => (r + 1).min(last),
            (Key::Up, Some(r)) => r.saturating_sub(1),
            (_, None) => return Reply::Nothing,
            (_, Some(r)) => {
                let (top, h) = EDIT_ROWS[usize::from(r)];
                let right = k != Key::Left;
                if r == 6 {
                    // How it rings: the centre opens the picker (R689: only
                    // the stylus could).
                    let (x, y) = (RING_LINE.x + RING_LINE.w / 2, top + h / 2);
                    return if k == Key::Enter {
                        self.edit_tap(cx, x, y)
                    } else {
                        Reply::Nothing
                    };
                }
                if r == 7 {
                    let row = Rect::new(MARGIN, E_ALERT + 14, WIDE, 30);
                    if k == Key::Enter {
                        let c = kit::chip(row, 6, usize::from(e.alert_at));
                        return self.edit_tap(cx, c.x + c.w / 2, c.y + c.h / 2);
                    }
                    e.alert_at = if right {
                        (e.alert_at + 1).min(5)
                    } else {
                        e.alert_at.saturating_sub(1)
                    };
                    return Reply::Redraw;
                }
                let x = match r {
                    // (The centre on the start: its time pad.)
                    0 | 1 | 3 if k == Key::Enter => W / 2,
                    // The last row: Make a task on the left, More... at the
                    // centre, Delete on the right (a new one's: More...).
                    9 => {
                        let (made, delete) = edit_keys(e.read_only);
                        let mk = more_key(e.id.is_some(), e.read_only);
                        match (k, delete) {
                            _ if e.id.is_none() => mk.x + mk.w / 2,
                            (Key::Right, Some(d)) => d.x + d.w / 2,
                            (Key::Left, _) => made.x + made.w / 2,
                            _ => mk.x + mk.w / 2,
                        }
                    }
                    2..=4 if k != Key::Enter => {
                        if right {
                            W - MARGIN - 30
                        } else {
                            W / 4
                        }
                    }
                    5 | 8 if k != Key::Enter => {
                        let (n, at) = match r {
                            5 => (5, usize::from(e.repeat)),
                            _ => (
                                n_cals,
                                ix[..n_cals].iter().position(|&i| i == e.cal).unwrap_or(0),
                            ),
                        };
                        if n == 0 {
                            return Reply::Nothing;
                        }
                        let chip = if right {
                            (at + 1).min(n - 1)
                        } else {
                            at.saturating_sub(1)
                        } as u16;
                        let n = n as u16;
                        MARGIN + chip * WIDE / n + WIDE / (2 * n)
                    }
                    _ => return Reply::Nothing,
                };
                return self.edit_tap(cx, x, top + h / 2);
            }
        };
        // (Up on the first row: nothing higher, the shell takes it.)
        if e.row == Some(to) {
            return Reply::Nothing;
        }
        e.row = Some(to);
        e.typing = None;
        e.confirm_delete = false;
        Reply::Redraw
    }

    /// The alert's pad up on `lead` minutes (the previews: on the device
    /// the editor's sixth alert chip brings it).
    pub fn show_alert_pad(&mut self, lead: u32) {
        self.pad = Some((1, rp_app::timepad::TimePad::before(Some(lead))));
    }

    /// A tap in the editor.
    fn edit_tap(&mut self, cx: &Ctx, x: u16, y: u16) -> Reply {
        if self.edit.is_some_and(|e| e.more) {
            return self.more_tap(x, y);
        }
        let (ix, n_cals) = self.chip_cals();
        let Some(e) = self.edit.as_mut() else {
            return Reply::Nothing;
        };
        if more_key(e.id.is_some(), e.read_only).contains_point(x, y) {
            e.more = true;
            e.typing = None;
            e.row = None;
            e.confirm_delete = false;
            return Reply::Redraw;
        }
        let hit = |top: u16, h: u16| y >= top && y < top + h;
        let chip = |n: usize| usize::from((x.saturating_sub(MARGIN)) * n as u16 / WIDE).min(n - 1);
        let (made, delete) = edit_keys(e.read_only);
        if !e.read_only && RING_LINE.contains_point(x, y) {
            self.alert_pick = true;
            self.focus.clear();
            return Reply::Redraw;
        }
        if e.id.is_some() && made.contains_point(x, y) && e.confirm_delete && e.asks_day() {
            // This day only (R566): left out of the repeat, the rest kept.
            let (id, day) = (e.id, e.shown);
            self.edit = None;
            self.view = View::Agenda;
            if let (Some(id), Some(day)) = (id, day) {
                Self::leave_out(cx, self.io.device, id, day);
            }
            self.seen = None;
            return Reply::Redraw;
        }
        if e.id.is_some() && made.contains_point(x, y) {
            e.confirm_delete = false;
            if !e.task_made {
                let e = *e;
                if let Some(ed) = self.edit.as_mut() {
                    ed.task_made = Self::make_task(cx, &e);
                }
            }
            return Reply::Redraw;
        }
        if e.read_only {
            return Reply::Nothing;
        }
        let on_delete = delete.is_some_and(|d| d.contains_point(x, y));
        if !on_delete {
            e.confirm_delete = false;
        }
        if hit(E_TITLE, 40) {
            e.typing = Some(EditText::Title);
        } else if hit(E_PLACE, 40) {
            e.typing = Some(EditText::Place);
        } else if hit(E_DAY, 40) {
            e.day += if x < W / 2 { -1 } else { 1 };
        } else if hit(E_START, 40) {
            // The arrows step five minutes (iOS's wheel); a touch on the
            // time itself brings the pad, to the minute.
            if e.all_day {
                e.all_day = false;
            } else if x < MARGIN + 164 {
                e.start = e.start.saturating_sub(5);
            } else if x >= W - MARGIN - 56 {
                e.start = (e.start + 5).min(23 * 60 + 59);
            } else {
                self.pad = Some((
                    0,
                    rp_app::timepad::TimePad::clock(Some(e.start), cx.clock12),
                ));
            }
        } else if hit(E_LEN, 40) {
            let step = if e.len >= 60 { 30 } else { 15 };
            e.len = if x < W / 2 {
                e.len.saturating_sub(step).max(15)
            } else {
                (e.len + step).min(24 * 60)
            };
        } else if hit(E_REPEAT + 14, 30) {
            e.repeat = chip(5) as u8;
            did::did(did::w(10));
        } else if hit(E_ALERT + 14, 30) {
            let k = chip(6);
            e.alert_at = k as u8;
            if k == 5 {
                let lead = (e.alerts & (1 << 5) != 0).then_some(e.alert_other);
                self.pad = Some((1, rp_app::timepad::TimePad::before(lead)));
            } else {
                e.toggle_alert(k);
                did::did(did::w(11));
            }
        } else if hit(E_CAL + 14, 30) && n_cals > 0 {
            e.cal = ix[chip(n_cals)];
        } else if on_delete && e.id.is_some() {
            if e.confirm_delete {
                let id = e.id;
                self.edit = None;
                self.view = View::Agenda;
                if let (Some(id), Some(cell)) = (id, cx.pim)
                    && let Ok(mut g) = cell.try_borrow_mut()
                    && let Some(store) = g.as_mut()
                    && store.remove(id).is_ok()
                {
                    did::did(did::w(18));
                }
                self.seen = None;
            } else {
                e.confirm_delete = true;
            }
        } else {
            e.typing = None;
            return Reply::Redraw;
        }
        Reply::Redraw
    }

    /// The calendars and how to get online ones.
    #[inline(never)]
    fn calendars_view(&mut self, f: &mut Frame, cx: &Ctx, top: u16) {
        self.n_cal_rows = 0;
        let guard = cx.pim.and_then(|c| c.try_borrow().ok());
        let store = guard.as_ref().and_then(|g| g.as_ref());
        // The calendars and the link's note, a list in the window above
        // the time zone's row and the file keys (R475: eight calendars
        // fit four; the rest were dropped, out of reach). Rows are kept
        // where they are drawn, outside the window too, so the D-pad
        // steps onto one and the list brings it in.
        let view = Rect::new(0, top, W, files::ZONE_ROW.y - 4 - top);
        self.cal_view = view;
        let n = self.n_cals;
        let chips_h = self.lay_chips(cx, store, i32::from(top) + n as i32 * 56);
        self.cal_scroll.fit((n * 56 + 92) as u16 + chips_h, view.h);
        let base = i32::from(top) - self.cal_scroll.offset();
        let outer = self.cal_scroll.window(f, view);
        for (k, c) in self.cals[..n].iter().enumerate() {
            let ry = base + k as i32 * 56;
            if ry < 0 {
                continue;
            }
            let r = Rect::new(MARGIN, ry as u16, WIDE, 52);
            if self.n_cal_rows < self.cal_rows.len() {
                self.cal_rows[self.n_cal_rows] = (r, c.id);
                self.n_cal_rows += 1;
            }
            if !self.cal_scroll.shows(view, ry, 52) {
                continue;
            }
            kit::tinted(f, cx, r, c.colour, 0x40);
            kit::fitted(
                f,
                r.x + 22,
                r.y + 22,
                cx.fonts.ui,
                if c.hidden { DIM } else { TEXT },
                c.name.get(),
                300,
            );
            kit::right(
                f,
                r.right() - 14,
                r.y + 22,
                cx.fonts.label,
                if c.hidden { DIM } else { kit::DONE },
                if c.hidden { b"HIDDEN" } else { b"SHOWN" },
            );
            let src = store.and_then(|s| s.get(c.id)).map(|r| {
                let t = r.text(tag::SOURCE);
                t.starts_with(b"ical:")
            });
            let from: &[u8] = if src == Some(true) {
                b"From a link on your PC \x80 read only"
            } else {
                b"On this device"
            };
            kit::text(f, r.x + 22, r.y + 44, cx.fonts.ui, DIM, from);
        }
        // The categories: a chip each, chosen ones lit.
        self.draw_chips(f, cx, view);
        // The way to a link, the list's last.
        let ny = base + n as i32 * 56 + 4 + i32::from(chips_h);
        if ny >= 0 && self.cal_scroll.shows(view, ny, 84) {
            Self::link_note(f, cx, Rect::new(MARGIN, ny as u16, WIDE, 84));
        }
        self.cal_scroll.close(f, cx, view, outer);
        drop(guard);
        self.files_rows(f, cx);
        let status = if self.status == b"\x01" {
            self.status_text.get()
        } else {
            self.status
        };
        if !status.is_empty() {
            kit::text(
                f,
                MARGIN + 6,
                GET_KEY.y - 5,
                cx.fonts.ui,
                kit::FOCUS,
                status,
            );
        }
        kit::key(f, cx, GET_KEY, kit::KeyState::On);
        kit::centred(
            f,
            GET_KEY,
            GET_KEY.y + 29,
            cx.fonts.ui,
            TEXT,
            b"Get calendars and sync",
        );
    }

    /// How to get a calendar's link, on the calendars' screen.
    fn link_note(f: &mut Frame, cx: &Ctx, note: Rect) {
        kit::panel(f, cx, note);
        kit::text(
            f,
            note.x + 14,
            note.y + 24,
            cx.fonts.ui,
            TEXT,
            b"Google, Outlook, iCloud: on your PC,",
        );
        kit::text(
            f,
            note.x + 14,
            note.y + 48,
            cx.fonts.ui,
            TEXT,
            b"copy the calendar's secret iCal",
        );
        kit::text(
            f,
            note.x + 14,
            note.y + 72,
            cx.fonts.ui,
            DIM,
            b"address, then touch the key below",
        );
    }

    /// Calendar `id` shown or hidden (its record kept with HIDDEN set or
    /// left out).
    /// Whether a record with this categories list shows: always with no
    /// filter, else when it holds one of the chosen (any case).
    fn wanted(&self, cats: &[u8]) -> bool {
        wanted(&self.only[..self.n_only], cats)
    }

    /// Chip `k` chosen or let go (four at most chosen: a fifth takes the
    /// first's place); the views read again.
    fn toggle_only(&mut self, k: usize) {
        let name = self.cat_chips[k].1;
        if let Some(i) = self.only[..self.n_only]
            .iter()
            .position(|o| o.get() == name.get())
        {
            self.only.copy_within(i + 1..self.n_only, i);
            self.n_only -= 1;
        } else {
            if self.n_only == self.only.len() {
                self.only.copy_within(1.., 0);
                self.n_only -= 1;
            }
            self.only[self.n_only] = name;
            self.n_only += 1;
        }
        did::did(did::w(22));
        self.seen = None;
        self.only_gen = self.only_gen.wrapping_add(1);
    }

    /// The categories in use on appointments and tasks (by name, first
    /// seen, at most [`CAT_CHIPS`]) laid out as chips from `y` (the
    /// list's own place, before its scroll), flowing onto a second line:
    /// the height they take (0: none in use, no section).
    fn lay_chips(&mut self, cx: &Ctx, store: Option<&rp_pim::store::Store<'_>>, y: i32) -> u16 {
        self.n_cat_chips = 0;
        let Some(store) = store else { return 0 };
        let mut names = [rp_app::Text::<24>::EMPTY; CAT_CHIPS];
        let mut n = 0;
        for r in store.all(Kind::Appointment).chain(store.all(Kind::Task)) {
            for c in rp_pim::keep::names(r.text(tag::CATEGORIES)) {
                if n < CAT_CHIPS && !names[..n].iter().any(|t| t.get().eq_ignore_ascii_case(c)) {
                    names[n] = rp_app::Text::of(c);
                    n += 1;
                }
            }
        }
        // A chosen category no longer in use stays a chip, to be let go.
        for o in &self.only[..self.n_only] {
            if n < CAT_CHIPS && !names[..n].iter().any(|t| t.get() == o.get()) {
                names[n] = *o;
                n += 1;
            }
        }
        if n == 0 {
            return 0;
        }
        let scroll = self.cal_scroll.offset();
        let row0 = y + 30 - scroll;
        let (mut x, mut line) = (MARGIN, 0i32);
        for name in &names[..n] {
            let w = (cx.fonts.ui.width(name.get()) + 28).clamp(64, WIDE);
            if x + w > MARGIN + WIDE {
                x = MARGIN;
                line += 1;
            }
            let ry = row0 + line * i32::from(CHIP_H + CHIP_GAP);
            if ry >= 0 {
                self.cat_chips[self.n_cat_chips] = (Rect::new(x, ry as u16, w, CHIP_H), *name);
                self.n_cat_chips += 1;
            }
            x += w + CHIP_GAP;
        }
        30 + (line as u16 + 1) * (CHIP_H + CHIP_GAP) + 4
    }

    /// The categories' section: its heading and chips, inside the list's
    /// window.
    fn draw_chips(&self, f: &mut Frame, cx: &Ctx, view: Rect) {
        let Some(first) = self.cat_chips[..self.n_cat_chips].first() else {
            return;
        };
        let hy = i32::from(first.0.y) - 10;
        if hy >= i32::from(view.y) + 14 && (hy as u16) < view.bottom() {
            kit::text(
                f,
                MARGIN + 4,
                hy as u16,
                cx.fonts.label,
                DIM,
                if self.n_only == 0 {
                    b"SHOW ONLY: TAP A CATEGORY"
                } else {
                    b"SHOWING ONLY THE LIT CATEGORIES"
                },
            );
        }
        for (r, name) in &self.cat_chips[..self.n_cat_chips] {
            if r.intersect(&view).h < r.h {
                continue;
            }
            let on = self.only[..self.n_only]
                .iter()
                .any(|o| o.get() == name.get());
            kit::key(
                f,
                cx,
                *r,
                if on {
                    kit::KeyState::On
                } else {
                    kit::KeyState::Rest
                },
            );
            kit::fitted(
                f,
                r.x + 14,
                r.y + 23,
                cx.fonts.ui,
                if on { TEXT } else { DIM },
                name.get(),
                r.w - 20,
            );
        }
    }

    /// The chosen day's year's busy days read again when the store, the
    /// filter or the year changed: every shown appointment on each day it
    /// occurs that year (repeats and the days they leave out), and the
    /// open tasks due.
    fn read_busy(&mut self, cx: &Ctx) {
        let Some(cell) = cx.pim else { return };
        let Ok(guard) = cell.try_borrow() else { return };
        let Some(store) = guard.as_ref() else { return };
        let year = date::date_of(self.day).year;
        let key = (year, store.changes(), self.only_gen);
        if self.busy_key == Some(key) {
            return;
        }
        self.busy_key = Some(key);
        self.busy = [0; 46];
        let y0 = date::days_from(date::Date {
            year,
            month: 1,
            day: 1,
        });
        let y1 = date::days_from(date::Date {
            year: year + 1,
            month: 1,
            day: 1,
        });
        let busy = &mut self.busy;
        let mut mark = |d: i32| {
            if (y0..y1).contains(&d) {
                let k = (d - y0) as usize;
                busy[k / 8] |= 1 << (k % 8);
            }
        };
        for r in store.all(Kind::Appointment) {
            let cal = r
                .num(tag::CAL)
                .and_then(|id| self.cals[..self.n_cals].iter().position(|c| c.id == id))
                .unwrap_or(0);
            if self.cals[cal].hidden || !wanted(&self.only[..self.n_only], r.text(tag::CATEGORIES))
            {
                continue;
            }
            let first = date::day_of(r.num(tag::START).unwrap_or(0));
            match r
                .num(tag::REPEAT)
                .and_then(|v| rp_pim::repeat::Rule::unpack(v, first))
            {
                None => mark(first),
                Some(rule) => {
                    for d in first.max(y0)..y1 {
                        if rule.occurs(first, d)
                            && !rp_pim::left_out::left_out(r.text(tag::LEFT_OUT), d)
                        {
                            mark(d);
                        }
                    }
                }
            }
        }
        for r in store.all(Kind::Task) {
            if r.num(tag::DONE).is_none()
                && r.num(tag::PARENT).is_none()
                && wanted(&self.only[..self.n_only], r.text(tag::CATEGORIES))
                && let Some(due) = r.num(tag::DUE)
            {
                mark(due as i32);
            }
        }
    }

    /// Whether day `d` of the year starting `y0` is busy.
    fn busy_on(&self, y0: i32, d: i32) -> bool {
        let k = (d - y0) as usize;
        d >= y0 && k < 366 && self.busy[k / 8] & (1 << (k % 8)) != 0
    }

    /// Month `m`'s first day, and its leading cells (its first day's
    /// weekday column).
    fn year_month(&self, year: i32, m: u16, us: bool) -> (i32, u16, u16) {
        let first = date::days_from(date::Date {
            year,
            month: m as u8 + 1,
            day: 1,
        });
        let days = u16::from(date::days_in_month(year, m as u8 + 1));
        (first, in_week(first, us) as u16, days)
    }

    /// The year at a glance: the year in the band with its busy days
    /// counted, then each month a glass tile, its name, its busy days, and
    /// its weeks as strips with the busy days lit in the tint, today
    /// ringed and the chosen day white. A week's runs are one fill each
    /// (a frame holds 256 commands: 365 numbers would not fit).
    fn year_view(&mut self, f: &mut Frame, cx: &Ctx) {
        self.read_busy(cx);
        let us = self.sunday(cx);
        let year = date::date_of(self.day).year;
        let y0 = date::days_from(date::Date {
            year,
            month: 1,
            day: 1,
        });
        let total: u32 = self.busy.iter().map(|b| b.count_ones()).sum();
        let mut t = Buf::<8>::new();
        t.num(year as u32);
        let mut sum = Buf::<48>::new();
        sum.num(total).s(if total == 1 {
            b" day with something on it" as &[u8]
        } else {
            b" days with something on them"
        });
        kit::large_title(f, cx, kit::BAND_TOP, t.get(), sum.get(), tint::CALENDAR);
        // The busy runs, counted: past what the frame has room for (the
        // tiles, names, counts and strips take about 110 of its 256), each
        // week's busy days are one span from its first to its last.
        let mut runs = 0;
        let mut was = false;
        for d in y0..y0 + 366 {
            let b = self.busy_on(y0, d);
            if b && (!was || in_week(d, us) == 0 || date::date_of(d).day == 1) {
                runs += 1;
            }
            was = b;
        }
        let fine = runs <= YEAR_RUNS;
        for m in 0..12u16 {
            let tile = year_tile(m);
            kit::panel(f, cx, tile);
            let (first, lead, days) = self.year_month(year, m, us);
            let this = date::date_of(cx.now.day);
            let now_month = this.year == year && u16::from(this.month) == m + 1;
            kit::text(
                f,
                tile.x + 8,
                tile.y + 18,
                cx.fonts.label,
                if now_month { tint::CALENDAR } else { TEXT },
                &MONTHS[usize::from(m)][..3],
            );
            let n = (0..i32::from(days))
                .filter(|&d| self.busy_on(y0, first + d))
                .count();
            if n > 0 {
                let mut b = Buf::<4>::new();
                b.num(n as u32);
                kit::right(
                    f,
                    tile.right() - 8,
                    tile.y + 18,
                    cx.fonts.label,
                    DIM,
                    b.get(),
                );
            }
            // Each week: its strip, then its busy runs over it.
            let mut d = 0u16;
            let mut row = 0u16;
            while d < days {
                let col0 = if d == 0 { lead } else { 0 };
                let cols = (7 - col0).min(days - d);
                let a = year_cell(tile, col0, row);
                f.push(rp_app::Cmd::Tint {
                    r: Rect::new(a.x, a.y, cols * YEAR_DAY - 1, YEAR_STRIP),
                    color: kit::alpha(TEXT, 0x22),
                });
                let mut c = 0;
                while c < cols {
                    if !self.busy_on(y0, first + i32::from(d + c)) {
                        c += 1;
                        continue;
                    }
                    let from = c;
                    if fine {
                        while c < cols && self.busy_on(y0, first + i32::from(d + c)) {
                            c += 1;
                        }
                    } else {
                        c = (from..cols)
                            .rfind(|&k| self.busy_on(y0, first + i32::from(d + k)))
                            .unwrap_or(from)
                            + 1;
                    }
                    let r = year_cell(tile, col0 + from, row);
                    f.push(rp_app::Cmd::Fill {
                        r: Rect::new(r.x, r.y, (c - from) * YEAR_DAY - 1, YEAR_STRIP),
                        color: tint::CALENDAR,
                    });
                }
                d += cols;
                row += 1;
            }
            // Today ringed, the chosen day white.
            for (day, chosen) in [(cx.now.day, false), (self.day, true)] {
                let k = day - first;
                if (0..i32::from(days)).contains(&k) {
                    let at = k as u16 + lead;
                    let r = year_cell(tile, at % 7, at / 7);
                    let r = Rect::new(r.x, r.y, YEAR_DAY - 1, YEAR_STRIP);
                    if chosen {
                        f.push(rp_app::Cmd::Fill { r, color: TEXT });
                    } else {
                        f.push(rp_app::Cmd::Outline {
                            r: Rect::new(r.x - 1, r.y - 2, r.w + 2, r.h + 4),
                            color: tint::CALENDAR,
                        });
                    }
                }
            }
        }
    }

    /// The day of the year at a tap, if one: its month's tile and its cell
    /// (a week's height, the strip's gap included).
    fn year_day_at(&self, x: u16, y: u16, us: bool) -> Option<(u16, Option<i32>)> {
        let year = date::date_of(self.day).year;
        let m = (0..12u16).find(|&m| year_tile(m).contains_point(x, y))?;
        let tile = year_tile(m);
        let (first, lead, days) = self.year_month(year, m, us);
        let gx = x.checked_sub(tile.x + 7)? / YEAR_DAY;
        let gy = y.checked_sub(tile.y + YEAR_ROW0 - 2).map(|v| v / YEAR_WEEK);
        let day = gy.and_then(|gy| {
            let k = (gy * 7 + gx).checked_sub(lead)?;
            (gx < 7 && k < days).then_some(first + i32::from(k))
        });
        Some((m, day))
    }

    /// The year's keys and taps: a day opens in Day; a month's name (or
    /// the centre on it) opens it in Month; the arrows walk the months;
    /// Back to Month, Today to this year with today chosen; the Calendar
    /// button on to Today's board.
    fn year_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let us = self.sunday(cx);
        match e {
            Event::Key(Key::SoftLeft) => {
                self.view = View::Month;
                self.focus.clear();
                Reply::Redraw
            }
            Event::Key(Key::App) => {
                self.view = View::Home;
                self.focus.clear();
                Reply::Redraw
            }
            Event::Key(k @ (Key::Up | Key::Down | Key::Left | Key::Right)) => {
                let mut focus = self.focus;
                let moved = focus.step(k, self.targets());
                self.focus = focus;
                if moved { Reply::Redraw } else { Reply::Nothing }
            }
            Event::Key(Key::Enter) => match self.focus.rect() {
                Some(r) => {
                    let (x, y) = (r.x + 8, r.y + 8);
                    self.open_year_month(x, y, us)
                }
                None => Reply::Nothing,
            },
            Event::PenUp { x, y } => match self.year_day_at(x, y, us) {
                Some((_, Some(d))) => {
                    did::did(did::w(5));
                    self.day = d;
                    self.view = View::Day;
                    self.focus.clear();
                    Reply::Redraw
                }
                Some(_) => self.open_year_month(x, y, us),
                None => Reply::Nothing,
            },
            _ => Reply::Nothing,
        }
    }

    /// The month at (`x`, `y`) opened in Month, on the chosen day's date
    /// in it (its last day when it is shorter).
    fn open_year_month(&mut self, x: u16, y: u16, us: bool) -> Reply {
        let Some((m, _)) = self.year_day_at(x, y, us) else {
            return Reply::Nothing;
        };
        let year = date::date_of(self.day).year;
        let (first, _, days) = self.year_month(year, m, us);
        let keep = u16::from(date::date_of(self.day).day) - 1;
        self.day = first + i32::from(keep.min(days - 1));
        self.view = View::Month;
        did::did(did::w(5));
        self.focus.clear();
        Reply::Redraw
    }

    /// Day `day`'s lunar date in the calendar Settings chose, if any:
    /// from the months kept, else worked out and kept (the oldest let go).
    fn lunar(&mut self, day: i32) -> Option<rp_pim::lunar::Lunar> {
        use rp_pim::lunar::{Calendar as Lc, month_of};
        let which = self.prefs[P_LUNAR];
        let cal = match which {
            1 => Lc::Chinese,
            2 => Lc::Korean,
            3 => Lc::Vietnamese,
            _ => return None,
        };
        for (w, m) in self.lunar_months.iter().flatten() {
            if *w == which
                && let Some(l) = m.date(day)
            {
                return Some(l);
            }
        }
        let m = month_of(day, cal);
        self.lunar_months.copy_within(0..2, 1);
        self.lunar_months[0] = Some((which, m));
        m.date(day)
    }

    /// A lunar date's words: "3/15", a leap month's "L3/15".
    fn lunar_words(l: rp_pim::lunar::Lunar) -> Buf<8> {
        let mut b = Buf::<8>::new();
        if l.leap {
            b.s(b"L");
        }
        did::shown(did::w(6));
        b.num(u32::from(l.month)).s(b"/").num(u32::from(l.day));
        b
    }

    fn toggle_hidden(&mut self, cx: &Ctx, id: u32) {
        let Some(cell) = cx.pim else { return };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        let Some(r) = store.get(id) else { return };
        // HIDDEN only: the store keeps the name, colour, source and the rest.
        let one = 1u32.to_le_bytes();
        let hidden: &[u8] = if r.num(tag::HIDDEN) == Some(1) {
            &[]
        } else {
            &one
        };
        if store.change(id, &[(tag::HIDDEN, hidden)]).is_ok() {
            did::did(did::b(10));
            self.seen = None;
        }
    }

    /// The PC's list of calendar links (`n|Name` lines): a calendar each
    /// in the store (its SOURCE `ical:n`), and each queued to read.
    fn take_list(&mut self, body: &[u8], cx: &Ctx) {
        let Some(cell) = cx.pim else { return };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        self.n_queue = 0;
        for line in body.split(|&c| c == b'\n') {
            let Some(bar) = line.iter().position(|&c| c == b'|') else {
                continue;
            };
            let (num, name) = (&line[..bar], &line[bar + 1..]);
            let Some(n) = num.iter().try_fold(0u8, |v, &c| {
                c.is_ascii_digit()
                    .then(|| v.saturating_mul(10).saturating_add(c - b'0'))
            }) else {
                continue;
            };
            let mut source = [0u8; 8];
            source[..5].copy_from_slice(b"ical:");
            let sl = 5 + usize::from(n > 9);
            if n > 9 {
                source[5] = b'0' + n / 10;
            }
            source[sl] = b'0' + n % 10;
            let source = &source[..=sl];
            let known = store
                .all(Kind::Calendar)
                .any(|r| r.text(tag::SOURCE) == source);
            if !known {
                // The first colour no calendar has yet.
                let used = store
                    .all(Kind::Calendar)
                    .fold(0u8, |m, r| m | 1 << (r.num(tag::COLOUR).unwrap_or(0) % 8));
                let colour = (0..8u32)
                    .find(|&k| used & (1 << k) == 0)
                    .unwrap_or(5)
                    .to_le_bytes();
                let name = &name[..name.len().min(40)];
                let _ = store.put(
                    Kind::Calendar,
                    None,
                    &[
                        (tag::NAME, name),
                        (tag::COLOUR, &colour),
                        (tag::SOURCE, source),
                    ],
                );
            }
            if self.n_queue < self.queue.len() {
                self.queue[self.n_queue] = n;
                self.n_queue += 1;
            }
        }
        self.status = if self.n_queue == 0 {
            b"No iCal address copied on your PC yet"
        } else {
            b"Reading your calendars..."
        };
        self.seen = None;
    }

    /// Calendar link `n`'s file: its events replace that calendar's in the
    /// store (a link is read only: the copy here is the link's).
    fn take_link(&mut self, n: u8, body: &[u8], cx: &Ctx) {
        let Some(cell) = cx.pim else { return };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        let mut want = [0u8; 8];
        want[..5].copy_from_slice(b"ical:");
        let sl = 5 + usize::from(n > 9);
        if n > 9 {
            want[5] = b'0' + n / 10;
        }
        want[sl] = b'0' + n % 10;
        let Some(cal) = store
            .all(Kind::Calendar)
            .find(|r| r.text(tag::SOURCE) == &want[..=sl])
            .map(|r| r.id)
        else {
            return;
        };
        // The old copy out (ids gathered first: the store changes as they go).
        let mut old = [0u32; 256];
        let mut k = 0;
        for r in store
            .all(Kind::Appointment)
            .filter(|r| r.num(tag::CAL) == Some(cal))
        {
            if k < old.len() {
                old[k] = r.id;
                k += 1;
            }
        }
        for id in &old[..k] {
            let _ = store.remove(*id);
        }
        let mut put = 0;
        let mut full = false;
        // Each event put as the reader hands it over (no array of them on
        // the stack), at most PARSED a link.
        rp_pim::ics::ics_each(body, |e| {
            let fields = rp_pim::ics::Fields::of(e, cal);
            if store.put(Kind::Appointment, None, &fields.list()).is_ok() {
                put += 1;
                put < PARSED as u32
            } else {
                full = true;
                false
            }
        });
        if full {
            self.status = b"The calendar store is full";
        }
        self.synced += put;
        self.seen = None;
        if self.n_queue == 0 && self.status != b"The calendar store is full" {
            self.status = b"Synced";
        }
    }

    /// The quick-add line kept as an appointment in the store: what the
    /// parser understood, an hour long and reminded 15 minutes before
    /// unless the line says otherwise, in the first calendar.
    fn add_typed(&mut self, cx: &Ctx) -> bool {
        let line = &self.line[..self.line_n];
        let mut title = [0u8; rp_pim::quick::TITLE_MAX];
        let (q, tn) = rp_pim::quick::parse(line, cx.now.day, cx.us, &mut title);
        if tn == 0 {
            self.said = "nothing added: no title typed";
            return false;
        }
        let day = q.day.unwrap_or(cx.now.day);
        let start = date::start_of(day) + u32::from(q.time.unwrap_or(0));
        let all_day: u32 = u32::from(q.time.is_none());
        let minutes = u32::from(q.minutes.unwrap_or(60));
        let cal = self.cals[0].id;
        let n = |v: u32| v.to_le_bytes();
        // The alert, ring and tone from Settings (R411, R412).
        let lead = ALERT_LEADS.get(usize::from(self.prefs[0])).copied();
        let (s, m, a, rmd, c) = (
            n(start),
            n(minutes),
            n(all_day),
            n(lead.unwrap_or(0)),
            n(cal),
        );
        let (ring, tone) = ([self.prefs[1]], [self.prefs[2]]);
        let mut fields: [(u8, &[u8]); 8] = [
            (tag::TITLE, &title[..tn]),
            (tag::START, &s),
            (tag::MINUTES, &m),
            (tag::REMIND, &rmd),
            (tag::ALL_DAY, &[]),
            (tag::CAL, &[]),
            (tag::RING, &ring),
            (tag::TONE, &tone),
        ];
        if lead.is_none() {
            fields[3].1 = &[];
        }
        if all_day == 1 {
            fields[4].1 = &a;
        }
        if cal != 0 {
            fields[5].1 = &c;
        }
        self.said = "not added: no store (the card not read)";
        let Some(cell) = cx.pim else { return false };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            self.said = "not added: the store busy";
            return false;
        };
        let Some(store) = guard.as_mut() else {
            return false;
        };
        let put = store.put(Kind::Appointment, None, &fields);
        let ok = put.is_ok();
        self.refused = (self.line_n, put.err().map_or(b"", not_added));
        self.said = if ok {
            "added"
        } else {
            "not added: the store refused it (full, or still reading the card)"
        };
        if ok {
            did::did(did::b(8));
            did::kept(did::w(9));
            self.day = day;
            self.seen = None;
            self.line_n = 0;
        }
        ok
    }

    /// The alert picker's events (R411): its chips and tones change the
    /// appointment being edited; Back or Done goes back to the editor.
    fn pick_event(&mut self, e: Event) -> Reply {
        match e {
            Event::Key(Key::SoftLeft | Key::SoftRight | Key::App) => {
                self.alert_pick = false;
                self.focus.clear();
                Reply::Redraw
            }
            _ => {
                let t = match self.pick_at.event(e, &mut self.focus) {
                    Ok(t) => t,
                    Err(r) => return r,
                };
                let Some(ed) = self.edit.as_mut() else {
                    return Reply::Nothing;
                };
                match t {
                    menu::AlertTap::When(k) => ed.toggle_alert(usize::from(k) + 1),
                    menu::AlertTap::Ring(r) => {
                        ed.ring = r;
                        did::did(did::b(13));
                    }
                    menu::AlertTap::Tone(k) => {
                        ed.tone = k;
                        self.sound = Some(k);
                    }
                }
                Reply::Redraw
            }
        }
    }

    /// A pick in the three-dot menu (R412).
    fn picked(&mut self, p: menu::Pick, cx: &Ctx) -> Reply {
        use menu::Pick;
        self.focus.clear();
        match p {
            Pick::Action(0) => {
                self.day = cx.now.day;
                did::did(did::w(7));
            }
            Pick::Action(1) => self.view = View::Calendars,
            Pick::Action(2) => {
                self.view = View::Find;
                self.find_typing = true;
                self.find_scroll = rp_app::scroll::List::new();
            }
            Pick::Action(4) => self.view = View::Year,
            Pick::Action(_) => {
                // As the calendars' screen's time zone row opens it.
                let r = files::ZONE_ROW;
                self.files_tap(r.x + 1, r.y + 1);
            }
            Pick::Settings => {
                self.set_focus = None;
                self.set_scroll = rp_app::scroll::List::new();
                self.view = View::Settings;
            }
            Pick::About => self.view = View::About,
        }
        Reply::Redraw
    }

    /// The Settings and About pages' events: a row's tap steps it (kept at
    /// once), Back to the Agenda.
    fn settings_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let n = SETTINGS.len();
        let tap = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.view = View::Agenda;
                return Reply::Redraw;
            }
            Event::PenDown { .. } | Event::PenMove { .. } | Event::PenUp { .. } | Event::Tick
                if self.view == View::Settings =>
            {
                // the stylus takes over from the D-pad's focus
                if matches!(e, Event::PenDown { .. }) {
                    self.set_focus = None;
                }
                match menu::settings_scroll(&mut self.set_scroll, e, cx.ms) {
                    Some(Some(p)) => Some(p),
                    Some(None) if self.set_scroll.moving() => return Reply::Animate,
                    Some(None) => return Reply::Redraw,
                    None => return Reply::Nothing,
                }
            }
            Event::Key(Key::Enter) => self
                .set_focus
                .map(|k| (self.set_rows[k].x + 4, self.set_rows[k].y + 4)),
            Event::Key(Key::Down) if self.view == View::Settings => {
                self.set_focus = Some(self.set_focus.map_or(0, |k| (k + 1).min(n - 1)));
                return Reply::Redraw;
            }
            Event::Key(Key::Up) if self.view == View::Settings => {
                self.set_focus = Some(self.set_focus.map_or(0, |k| k.saturating_sub(1)));
                return Reply::Redraw;
            }
            _ => None,
        };
        let Some((x, y)) = tap else {
            return Reply::Nothing;
        };
        let Some(k) = menu::settings_tap(&SETTINGS, &mut self.prefs, &self.set_rows, x, y) else {
            return Reply::Nothing;
        };
        if SETTINGS[k].tone {
            self.sound = Some(self.prefs[k]);
        }
        if menu::save(cx, b"Calendar", &self.prefs) {
            did::did(match k {
                0..=2 => did::w(28),
                3 => did::w(23),
                4 => did::w(24),
                5 => did::w(26),
                6 => did::w(27),
                7 => did::w(25),
                _ => did::w(6),
            });
        }
        Reply::Redraw
    }

    /// Shows `view`.
    pub fn show(&mut self, view: View) {
        self.view = view;
    }

    /// The previews' frame of a motion: the strip dragged `off` px, or
    /// frame `k` of a zoom from `from` to the view shown (the pick of the
    /// looks is made from these, drawn by this code).
    pub fn mock_motion(&mut self, off: i16, zoom: Option<(View, u8)>, us: bool) {
        self.slide = off;
        if let Some((from, k)) = zoom {
            let to = self.view;
            self.motion = Some(Motion::Zoom {
                from,
                to,
                cell: self.zoom_cell(from, to, us),
                k,
            });
        }
    }

    /// The previews' frame `k` of Month unfolding into Week (`deeper`) or
    /// Week folding back (drawn by this code).
    pub fn mock_unfold(&mut self, deeper: bool, k: u8) {
        self.motion = Some(Motion::Unfold { deeper, k });
    }

    /// Chooses `day`.
    pub fn choose(&mut self, day: i32) {
        self.day = day;
    }

    /// Sets the quick-add line (the previews type it).
    pub fn set_line(&mut self, s: &[u8]) {
        let n = s.len().min(self.line.len());
        self.line[..n].copy_from_slice(&s[..n]);
        self.line_n = n;
    }

    /// The day's appointments in time order (all-day first).
    #[inline(never)]
    fn on(&self, day: i32) -> ([Appt; 16], usize) {
        let mut out = [Appt {
            day: 0,
            start: 0,
            len: 0,
            title: Text::EMPTY,
            place: Text::EMPTY,
            cal: 0,
            repeats: false,
            marks: 0,
            task: false,
            id: 0,
        }; 16];
        let mut n = 0;
        for d in self.days[..self.n_days].iter().filter(|d| d.day == day) {
            if n < out.len()
                && let Some(a) = self.appts[usize::from(d.of)]
            {
                out[n] = Appt {
                    day,
                    start: d.start,
                    ..a
                };
                n += 1;
            }
        }
        out[..n].sort_unstable_by_key(|a| (a.len != 0, a.start));
        (out, n)
    }

    /// Whether weeks start on Sunday: the setting's choice, else the
    /// region's (the US and Canada's Sunday, Monday elsewhere).
    fn fold(&self, cx: &Ctx) -> u8 {
        self.fold_for(self.sunday(cx))
    }

    /// The week's columns folded (the five-day week): Saturday and
    /// Sunday, wherever the week's start puts them.
    fn fold_for(&self, us: bool) -> u8 {
        match (self.prefs[P_FIVE], us) {
            (0, _) => 0,
            (_, true) => 0b100_0001,
            (_, false) => 0b110_0000,
        }
    }

    fn sunday(&self, cx: &Ctx) -> bool {
        match self.prefs[P_WEEK] {
            1 => true,
            2 => false,
            _ => cx.us,
        }
    }

    fn colour(&self, a: &Appt) -> u32 {
        if a.task {
            return tint::TASKS;
        }
        self.cals[..self.n_cals]
            .get(usize::from(a.cal))
            .map_or(kit::IDENTITY[0], |c| c.colour)
    }

    fn paint(&mut self, cx: &Ctx) {
        if self.painted {
            return;
        }
        if let Some(p) = cx.pics {
            self.ring = kit::disc(p, 40, 0x0000_0000, Some(tint::CALENDAR));
            self.chosen = kit::disc(p, 40, tint::CALENDAR, None);
            self.marks = MARKS.map(|rows| mark_pic(p, rows));
        }
        self.painted = true;
    }

    /// The title band: the weekday and date, and what today holds.
    fn title(&self, f: &mut Frame, cx: &Ctx) -> u16 {
        let today = cx.now.day;
        let mut t = Buf::<32>::new();
        t.s(WEEKDAY_NAMES[usize::from(date::weekday(self.day))])
            .s(b", ")
            .date(self.day, cx.us);
        let (list, n) = self.on(today);
        let mut sum = Buf::<64>::new();
        // A filter on says so first: nothing is hidden without a word.
        if self.n_only > 0 {
            sum.s(b"Only ").s(self.only[0].get());
            if self.n_only > 1 {
                sum.s(b" +").num((self.n_only - 1) as u32);
            }
            sum.s(b" \x80 ");
        }
        let next = list[..n]
            .iter()
            .find(|a| a.len != 0 && a.start + a.len > cx.now.minute);
        match (n, next) {
            (0, _) => sum.s(b"Nothing today"),
            (n, Some(a)) => sum
                .num(n as u32)
                .s(b" today \x80 next ")
                .s(clock(a.start, cx.clock12).get())
                .s(b" ")
                .s(a.title.get()),
            (n, None) => sum.num(n as u32).s(b" today \x80 nothing more"),
        };
        kit::large_title(f, cx, kit::BAND_TOP, t.get(), sum.get(), tint::CALENDAR)
    }

    /// The week strip: the chosen day's week, today ringed, the chosen day
    /// filled, a colour tick per appointment (three at most). While the
    /// pen drags it or it settles (motion.rs) the weeks either side slide
    /// in, clipped to the strip's band: only the band is drawn again (the
    /// draw-list difference), never the view under it.
    #[inline(never)]
    fn strip(&mut self, f: &mut Frame, cx: &Ctx, y: u16) {
        let band = Rect::new(MARGIN, y, WIDE, 62);
        self.strip_at = Some(band);
        let off = self.strip_offset();
        let first = self.day - in_week(self.day, self.sunday(cx));
        if off == 0 {
            self.week_cells(f, cx, y, first, i32::from(MARGIN), true);
            return;
        }
        let outer = f.clip_now();
        f.push(rp_app::Cmd::Clip {
            r: band.intersect(&outer),
        });
        let w = i32::from(motion::STRIP_W);
        for k in -1i32..=1 {
            let x0 = i32::from(MARGIN) + i32::from(off) + k * w;
            if x0 + w <= i32::from(MARGIN) || x0 >= i32::from(W - MARGIN) {
                continue;
            }
            self.week_cells(f, cx, y, first + 7 * k, x0, false);
        }
        f.push(rp_app::Cmd::Clip { r: outer });
        {
            // The week nearest the middle: its dates on a glass chip over
            // the weekday names (the pick B, 2026-11-23: crossing a month
            // is never a guess).
            let w = i32::from(motion::STRIP_W);
            let shift = (-i32::from(off) + w / 2).div_euclid(w);
            let a = date::date_of(first + 7 * shift);
            let b = date::date_of(first + 7 * shift + 6);
            // In the region's order (R383): "Jan 29 - Feb 4", or
            // "29 Jan - 4 Feb"; one month named once ("Jan 1 - 7", "1 - 7 Jan").
            let mut t = Buf::<24>::new();
            let (ma, mb) = (
                &MONTHS[usize::from(a.month - 1)][..3],
                &MONTHS[usize::from(b.month - 1)][..3],
            );
            let crosses = b.month != a.month;
            if cx.us {
                t.s(ma).s(b" ").num(u32::from(a.day)).s(b" - ");
                if crosses {
                    t.s(mb).s(b" ");
                }
                t.num(u32::from(b.day));
            } else {
                t.num(u32::from(a.day));
                if crosses {
                    t.s(b" ").s(ma);
                }
                t.s(b" - ").num(u32::from(b.day)).s(b" ").s(mb);
            }
            let tw = cx.fonts.label.width(t.get()) + 28;
            let chip = Rect::new((W - tw) / 2, y - 6, tw, 24);
            kit::key(f, cx, chip, kit::KeyState::On);
            kit::centred(f, chip, chip.y + 17, cx.fonts.label, TEXT, t.get());
        }
    }

    /// The strip's offset now: the pen's drag, or the settling motion's
    /// frame.
    fn strip_offset(&self) -> i16 {
        match self.motion {
            Some(Motion::Slide { from, to, k }) => motion::lerp(from.into(), to.into(), k) as i16,
            _ => self.slide,
        }
    }

    /// One week of the strip from `first`, its left edge at `x0` (left of
    /// the screen while it slides out: every part placed by
    /// [`motion::span`] and [`motion::on_screen`], so what shows is exactly
    /// what a strip drawn further right would show there). The chosen
    /// day's weekday is lit in every week shown, so nothing appears or
    /// vanishes as a week lands.
    #[inline(never)]
    fn week_cells(&mut self, f: &mut Frame, cx: &Ctx, y: u16, first: i32, x0: i32, hits: bool) {
        let lit = in_week(self.day, self.sunday(cx));
        for i in 0..7u16 {
            let d = first + i32::from(i);
            let x = x0 + i32::from(i) * 64;
            if x + 64 <= 0 || x >= i32::from(W) {
                continue;
            }
            if hits && let Some((l, w)) = motion::span(x, 64) {
                self.hits.add(Rect::new(l, y, w, 62), Hit::Day(d));
            }
            let name = column_name(i, self.sunday(cx));
            let tx = x + i32::from(64u16.saturating_sub(cx.fonts.label.width(name)) / 2);
            if let Some((px, from)) = motion::on_screen(cx.fonts.label, tx, name) {
                kit::text(f, px, y + 14, cx.fonts.label, DIM, &name[from..]);
            }
            if i32::from(i) == lit {
                if let Some((l, w)) = motion::span(x + 10, 44) {
                    kit::key(f, cx, Rect::new(l, y + 18, w, 40), kit::KeyState::On);
                }
            } else if d == cx.now.day {
                self.ring_at(f, cx, x + 12, y + 18);
            }
            let mut b = Buf::<4>::new();
            b.num(u32::from(date::date_of(d).day));
            let tx = x + i32::from(64u16.saturating_sub(cx.fonts.ui.width(b.get())) / 2);
            if let Some((px, from)) = motion::on_screen(cx.fonts.ui, tx, b.get()) {
                kit::text(f, px, y + 45, cx.fonts.ui, TEXT, &b.get()[from..]);
            }
            let (list, n) = self.on(d);
            for (k, a) in list[..n.min(3)].iter().enumerate() {
                if let Some((l, w)) = motion::span(x + 17 + k as i32 * 11, 8) {
                    f.push(rp_app::Cmd::Fill {
                        r: Rect::new(l, y + 59, w, 3),
                        color: self.colour(a),
                    });
                }
            }
        }
    }

    /// Today's ring at `x` (left of the screen while a strip slides: its
    /// four 10 px slices, each placed whole or not at all; a slice left of
    /// the screen lies inside the strip's clipped 16 px margin).
    fn ring_at(&mut self, f: &mut Frame, cx: &Ctx, x: i32, y: u16) {
        if let Ok(x) = u16::try_from(x) {
            kit::dot(f, self.ring, x, y);
            return;
        }
        if self.ring_slices[0].is_none()
            && let (Some(p), Some(ring)) = (cx.pics, self.ring)
        {
            for (s, slot) in self.ring_slices.iter_mut().enumerate() {
                let Some(pic) = p.alloc(10, 40) else { break };
                let _ = p.read(ring, |src| {
                    p.write(pic, |dst| {
                        for row in 0..40 {
                            let from = row * 40 + s * 10;
                            dst[row * 10..row * 10 + 10].copy_from_slice(&src[from..from + 10]);
                        }
                    })
                });
                *slot = Some(pic);
            }
        }
        for (s, pic) in self.ring_slices.iter().enumerate() {
            if let Ok(sx) = u16::try_from(x + s as i32 * 10) {
                kit::dot(f, *pic, sx, y);
            }
        }
    }

    /// The shallower view's cell a zoom between `a` and `b` grows from or
    /// shrinks into, for the chosen day: its day's cell in the month, its
    /// week's row in the month, or its column in the week (the same
    /// geometry `month_view` and `week_view` draw, checked by a test).
    fn zoom_cell(&self, a: View, b: View, us: bool) -> Rect {
        if a != View::Month && b != View::Month {
            let lens = in_week(self.day, us) as u16;
            let (x, w) = week_col(lens, lens, self.fold_for(us));
            return Rect::new(x, VIEW_TOP, w, BOTTOM - VIEW_TOP);
        }
        let (_, start, lead, _) = self.month_shape(us);
        let at = (self.day - start + lead) as u16;
        Rect::new(
            MARGIN + at % 7 * 64,
            MONTH_GRID + at / 7 * MONTH_CH,
            64,
            MONTH_CH,
        )
    }

    /// The day before or after (the D-pad): into another week, the strip
    /// slides it in from that side (the motion's whole frame list drawn,
    /// as a drag's).
    fn step_day(&mut self, by: i32, cx: &Ctx) -> Reply {
        let sun = self.sunday(cx);
        let week = |d: i32| d - in_week(d, sun);
        let before = week(self.day);
        self.day += by;
        if week(self.day) == before || !matches!(self.view, View::Day | View::Agenda) {
            return Reply::Redraw;
        }
        if !cx.moves(rp_app::system::Cause::Hand) {
            return Reply::Redraw;
        }
        self.motion = Some(Motion::Slide {
            from: if by < 0 {
                -motion::STRIP_W
            } else {
                motion::STRIP_W
            },
            to: 0,
            k: 1,
        });
        Reply::Animate
    }

    /// Goes to view `to`: between month, week and day as a zoom (motion.rs:
    /// deeper grows out of the chosen day's cell, shallower shrinks back
    /// into it), any other change at once.
    fn go(&mut self, to: View, cx: &Ctx) -> Reply {
        let from = self.view;
        self.view = to;
        self.focus.clear();
        match to {
            View::Agenda => did::did(did::w(1)),
            View::Day => did::did(did::w(2)),
            View::Week => {
                did::did(did::w(3));
                if self.prefs[P_FIVE] == 1 {
                    did::did(did::w(25));
                }
            }
            View::Month => did::did(did::w(4)),
            _ => {}
        }
        if !cx.moves(rp_app::system::Cause::Hand) {
            self.land();
            return Reply::Redraw;
        }
        match (motion::level(from), motion::level(to)) {
            // Month and Week unfold into one another, from the first
            // frame (R532: no capture, nothing scaled).
            (Some(a), Some(b)) if a + b == 1 => {
                self.drag = None;
                self.slide = 0;
                self.motion = Some(Motion::Unfold {
                    deeper: b > a,
                    k: 1,
                });
                Reply::Animate
            }
            (Some(a), Some(b)) if a != b => {
                self.drag = None;
                self.slide = 0;
                // Frame 0 captures the arriving view (motion.rs, pick D).
                self.motion = Some(Motion::Zoom {
                    from,
                    to,
                    cell: self.zoom_cell(from, to, self.sunday(cx)),
                    k: 0,
                });
                Reply::Animate
            }
            _ => Reply::Redraw,
        }
    }

    /// A zoom's frame (the pick D, 2026-11-23): the arriving view drawn whole, and what
    /// the renderer does with it. Frames 0 and 1 capture it into the renderer's layer B,
    /// a half each (the screen stays as it was, kept in layer A); the next
    /// [`motion::FRAMES`] show the shallower view's picture whole and the deeper one's
    /// scaled into the card growing out of the chosen day's cell (or shrinking back into
    /// it), two 16-bit copies on the 2D engine (`rp_draw::LayerOp`); one frame more lands
    /// the captured view as the screen's, nothing drawn again. A renderer without layers
    /// draws the arriving view: the change at once.
    #[inline(never)]
    fn zoom_frame(&mut self, f: &mut Frame, cx: &Ctx, from: View, to: View, cell: Rect, k: u8) {
        self.scene(f, cx, to);
        let deeper = motion::level(to) > motion::level(from);
        let page = rp_app::CONTENT;
        // Frames 0 and 1 capture (a part each), 2 to FRAMES + 1 show the
        // motion's frames 1 to FRAMES, then the landing.
        let op = if k < 2 {
            rp_app::LayerOp::Capture { part: k, of: 2 }
        } else if k > motion::FRAMES + 1 {
            rp_app::LayerOp::Land
        } else {
            let k = k - 1;
            rp_app::LayerOp::Show {
                card: if deeper {
                    motion::grow(cell, page, k)
                } else {
                    motion::grow(page, cell, k)
                },
                from: page,
                arriving_in_card: deeper,
                band: 0,
            }
        };
        f.push(rp_app::Cmd::Layers { op });
    }

    /// A motion's next frame at `ms`, or its landing: the last one is
    /// always shown, however late.
    fn step_motion(&mut self, ms: u32) -> Reply {
        let by = motion::steps(self.motion_at.replace(ms), ms);
        match self.motion {
            Some(Motion::Slide { from, to, k }) if k < motion::FRAMES => {
                let k = (k + by).min(motion::FRAMES);
                self.motion = Some(Motion::Slide { from, to, k });
                Reply::Animate
            }
            // (A zoom's frame past the last lands the captured view; its
            // two captures are frames of their own, however long they took.)
            Some(Motion::Zoom { from, to, cell, k }) if k <= motion::FRAMES + 1 => {
                let last = motion::FRAMES + 1;
                let k = if k < 2 || k == last {
                    k + 1
                } else {
                    (k + by).min(last)
                };
                self.motion = Some(Motion::Zoom { from, to, cell, k });
                Reply::Animate
            }
            Some(Motion::Unfold { deeper, k }) if k < motion::FRAMES => {
                let k = (k + by).min(motion::FRAMES);
                self.motion = Some(Motion::Unfold { deeper, k });
                Reply::Animate
            }
            Some(_) => {
                self.land();
                Reply::Redraw
            }
            None => Reply::Nothing,
        }
    }

    /// A motion under way put at its end (its last frame, or any input
    /// while it moves: the pen never waits for a motion).
    fn land(&mut self) {
        self.motion_at = None;
        if let Some(Motion::Slide { to, .. }) = self.motion.take() {
            self.day += 7 * motion::weeks(to);
        }
        self.slide = 0;
    }

    /// The pen and the ticks for motion, before anything else sees them:
    /// `Some` when they were the motion's.
    fn motion_event(&mut self, e: Event, cx: &Ctx) -> Option<Reply> {
        if e == Event::Tick {
            return self.motion.map(|_| self.step_motion(cx.ms));
        }
        if self.motion.is_some() {
            self.land();
            if !matches!(e, Event::PenDown { .. }) {
                return None;
            }
        }
        let on_strip = |x: u16, y: u16| {
            matches!(self.view, View::Day | View::Agenda)
                && self.strip_at.is_some_and(|r| r.contains_point(x, y))
        };
        match e {
            Event::PenDown { x, y } => {
                self.drag = on_strip(x, y).then_some((x, x, 0, false));
                None
            }
            Event::PenMove { x, .. } => {
                let (x0, last, _, moving) = self.drag?;
                let dx = i32::from(x) - i32::from(x0);
                let moving = moving || dx.unsigned_abs() >= u32::from(motion::DRAG_START);
                let step = (i32::from(x) - i32::from(last)) as i16;
                self.drag = Some((x0, x, step, moving));
                if !moving {
                    return Some(Reply::Nothing);
                }
                let w = i32::from(motion::STRIP_W);
                self.slide = dx.clamp(-w, w) as i16;
                Some(Reply::Redraw)
            }
            Event::PenUp { x, .. } => {
                let (x0, last, step, moving) = self.drag.take()?;
                if !moving {
                    return None;
                }
                let w = i32::from(motion::STRIP_W);
                let dx = (i32::from(x) - i32::from(x0)).clamp(-w, w) as i16;
                let step = if x == last {
                    step
                } else {
                    (i32::from(x) - i32::from(last)) as i16
                };
                self.slide = 0;
                self.motion = Some(Motion::Slide {
                    from: dx,
                    to: motion::settle(dx, step),
                    k: 1,
                });
                if !cx.moves(rp_app::system::Cause::Hand) {
                    self.land();
                    return Some(Reply::Redraw);
                }
                Some(Reply::Animate)
            }
            _ => None,
        }
    }

    /// A tab view whole: its title (or the day's board), the view, the
    /// views along the foot.
    #[inline(never)]
    fn scene(&mut self, f: &mut Frame, cx: &Ctx, shown: View) {
        if shown == View::Home {
            self.home(f, cx);
        } else {
            let under = self.title(f, cx);
            self.menu.key(f, cx);
            let y = VIEW_TOP.max(under + 8);
            match shown {
                View::Day => {
                    self.strip(f, cx, y);
                    self.day_view(f, cx, y + 70);
                }
                View::Week | View::Month => match self.motion {
                    Some(Motion::Unfold { deeper, k }) => {
                        let e = i32::from(motion::ease(k));
                        self.unfold_view(f, cx, y, if deeper { e } else { 256 - e }, deeper);
                    }
                    _ if shown == View::Week => self.week_view(f, cx, y),
                    _ => self.month_view(f, cx, y),
                },
                _ => {
                    self.strip(f, cx, y);
                    // The way into the search: a field over the agenda.
                    let field = Rect::new(MARGIN, y + 68, WIDE, 34);
                    kit::panel(f, cx, field);
                    kit::text(
                        f,
                        field.x + 14,
                        field.y + 23,
                        cx.fonts.ui,
                        DIM,
                        b"Search every appointment",
                    );
                    self.hits.add(field, Hit::Find);
                    self.agenda(f, cx, y + 108);
                }
            }
        }
        // The views along the foot (as Weather's tabs), each a target.
        let chosen = TABS.iter().position(|v| *v == shown).unwrap_or(0);
        kit::foot_tabs(f, cx, &LABELS, chosen, tint::CALENDAR);
        for (k, v) in TABS.into_iter().enumerate() {
            self.hits.add(kit::foot_tab(TABS.len(), k), Hit::View(v));
        }
    }

    /// The forecast for `day`, if the device holds it.
    fn weather(cx: &Ctx, day: i32) -> Option<rp_app::DayWeather> {
        cx.forecast.iter().copied().find(|w| w.day == day)
    }

    /// The day's board (design-language.md version 3, "Every app's home
    /// has"): the chosen day as a hero with its weather and its hours as
    /// a ribbon; what is next with a countdown ring and what can be done
    /// about it; the week's load; what comes later. Everything drawn is
    /// a target.
    /// The colours of a day's first four appointments (the board's week
    /// load). Its own frame: a second day's list beside the board's own
    /// made the board a 5.1 KB frame, over the stack rule.
    #[inline(never)]
    fn colours_on(&self, day: i32) -> ([u32; 4], usize) {
        let (list, n) = self.on(day);
        let mut out = [0; 4];
        let n = n.min(4);
        for (o, a) in out.iter_mut().zip(&list[..n]) {
            *o = self.colour(a);
        }
        (out, n)
    }

    // Its own frame: drawn into `draw`, the views together were a 5.2 KB
    // frame, over the stack rule.
    #[inline(never)]
    fn home(&mut self, f: &mut Frame, cx: &Ctx) {
        let t = tint::CALENDAR;
        let (ui, label) = (cx.fonts.ui, cx.fonts.label);
        let today = cx.now.day;
        let (list, n) = self.on(self.day);
        // The band (R469: every app screen opens with it, as the other
        // views here): the day, what it holds; the dots at its right.
        let top = self.title(f, cx) + 8;
        // What is next (today: from now; another day: its first), with the
        // day's weather in the card's corner.
        let card = Rect::new(MARGIN, top, WIDE, 112);
        kit::card(f, cx, card, b"", t);
        let next = list[..n].iter().find(|a| {
            !a.task && a.len != 0 && (self.day != today || a.start + a.len > cx.now.minute)
        });
        let (part, big, small): (u16, Buf<4>, &[u8]) = match next {
            Some(a) if self.day == today => {
                let mut b = Buf::<4>::new();
                if a.start <= cx.now.minute {
                    b.s(b"0");
                    (256, b, b"NOW")
                } else {
                    let m = a.start - cx.now.minute;
                    if m < 100 {
                        b.num(u32::from(m));
                        (((60u16.saturating_sub(m)) * 256 / 60).max(12), b, b"MIN")
                    } else {
                        b.num(u32::from((m + 30) / 60));
                        (12, b, b"HR")
                    }
                }
            }
            Some(a) => {
                // Another day: the hour it starts, the ring the day so far;
                // under it AM or PM, or on the 24-hour clock its minutes
                // ("15" over ":30").
                let mut b = Buf::<4>::new();
                let h = a.start / 60 % 24;
                let under: &[u8] = if cx.clock12 {
                    b.num(u32::from((h + 11) % 12 + 1));
                    if h < 12 { b"AM" } else { b"PM" }
                } else {
                    b.num(u32::from(h));
                    let m = usize::from(a.start % 60);
                    &MINUTES[m * 3..m * 3 + 3]
                };
                ((u32::from(a.start) * 256 / 1440) as u16, b, under)
            }
            None => (0, Buf::<4>::new(), b""),
        };
        if self
            .gauge
            .is_none_or(|(_, p, l)| p != part || l != cx.look.light)
            && let Some(pics) = cx.pics
        {
            if let Some((old, _, _)) = self.gauge.take() {
                pics.free(old);
            }
            self.gauge = kit::ring(pics, 96, 9, part, kit::painted(cx, t), kit::track(cx))
                .map(|p| (p, part, cx.look.light));
        }
        let dial = Rect::new(card.x + 8, card.y + 8, 96, 96);
        if let Some((p, _, _)) = self.gauge {
            f.push(rp_app::Cmd::Pic {
                x: dial.x,
                y: dial.y as i16,
                pic: p,
            });
        }
        // The weather: the day's icon and its high and low at the right.
        let mut room = card.w - 132;
        if let Some(w) = Self::weather(cx, self.day) {
            did::shown(did::b(3));
            if let Some(p) = w.icon {
                f.push(rp_app::Cmd::Pic {
                    x: card.right() - 52,
                    y: (card.y + 6) as i16,
                    pic: p,
                });
            }
            let mut wx = Buf::<16>::new();
            wx.deg(w.high.into())
                .s(b"\x7F/")
                .deg(w.low.into())
                .s(b"\x7F");
            kit::right(f, card.right() - 12, card.y + 64, label, DIM, wx.get());
            room -= 64;
        }
        let tx = card.x + 120;
        let first: &[u8] = if self.day == today {
            b"NEXT UP"
        } else {
            b"FIRST UP"
        };
        kit::text(f, tx, card.y + 26, label, t, first);
        match next {
            Some(a) => {
                kit::centred(f, dial, dial.y + 58, cx.fonts.num, TEXT, big.get());
                kit::centred(f, dial, dial.y + 76, label, DIM, small);
                kit::fitted(f, tx, card.y + 50, ui, TEXT, a.title.get(), room);
                let mut when = Buf::<48>::new();
                when.s(clock(a.start, cx.clock12).get());
                if !a.place.get().is_empty() {
                    when.s(b" \x80 ").s(a.place.get());
                }
                kit::fitted(f, tx, card.y + 72, label, DIM, when.get(), room);
                let open = Rect::new(tx, card.y + 80, 84, 26);
                kit::gel(f, cx, open, b"OPEN", true);
                self.hits.add(
                    Rect::new(card.x, card.y, card.w, 76),
                    Hit::Appt(a.id, a.day),
                );
                self.hits.add(open, Hit::Appt(a.id, a.day));
                let day = Rect::new(tx + 92, card.y + 80, 108, 26);
                kit::gel(f, cx, day, b"DAY VIEW", false);
                self.hits.add(day, Hit::View(View::Day));
            }
            None => {
                kit::centred(f, dial, dial.y + 54, label, DIM, b"FREE");
                kit::fitted(
                    f,
                    tx,
                    card.y + 50,
                    ui,
                    TEXT,
                    if n == 0 {
                        b"A free day"
                    } else {
                        b"Nothing more"
                    },
                    room,
                );
                kit::fitted(f, tx, card.y + 72, label, DIM, b"ADD SOMETHING TO IT", room);
                let new = Rect::new(tx, card.y + 80, 84, 26);
                kit::gel(f, cx, new, b"NEW", true);
                self.hits.add(new, Hit::New);
            }
        }

        // The week: how full each day is; a tap shows that day's board.
        let wy = card.y + card.h + 8;
        kit::section(f, cx, wy, b"THIS WEEK", t);
        let first = self.day - in_week(self.day, self.sunday(cx));
        let cell = (WIDE - 6 * 7) / 7;
        for i in 0..7u16 {
            let day = first + i32::from(i);
            let r = Rect::new(MARGIN + i * (cell + 7), wy + 26, cell, 64);
            self.hits.add(r, Hit::Day(day));
            if day == self.day {
                kit::key(f, cx, r, kit::KeyState::On);
            } else {
                kit::panel(f, cx, r);
            }
            kit::centred(
                f,
                r,
                r.y + 20,
                label,
                if day == self.day {
                    TEXT
                } else if day == today {
                    t
                } else {
                    DIM
                },
                column_name(i, self.sunday(cx)),
            );
            let mut b = Buf::<4>::new();
            b.num(u32::from(date::date_of(day).day));
            kit::centred(f, r, r.y + 42, ui, TEXT, b.get());
            let (load, m) = self.colours_on(day);
            for (k, &c) in load[..m.min(3)].iter().enumerate() {
                f.push(rp_app::Cmd::Fill {
                    r: Rect::new(r.x + 10, r.y + 48 + k as u16 * 4, r.w - 20, 2),
                    color: c | 0xFF00_0000,
                });
            }
        }

        // What else the day holds: one grouped card, three rows; the
        // last says how many more (a tap: the agenda).
        let ly = wy + 26 + 64 + 8;
        kit::section(
            f,
            cx,
            ly,
            if self.day == today {
                b"LATER TODAY"
            } else {
                b"THAT DAY"
            },
            t,
        );
        let next_id = next.map(|a| a.id);
        let rest = list[..n]
            .iter()
            .filter(|a| Some(a.id) != next_id)
            .filter(|a| self.day != today || a.len == 0 || a.start + a.len > cx.now.minute);
        let more = rest.clone().count();
        let room = (kit::CONTENT.y + kit::CONTENT.h - (ly + 26 + 8)) / kit::ROW;
        let rows = more.min(usize::from(room)) as u16;
        if rows == 0 {
            let g = kit::group(f, cx, MARGIN, ly + 26, WIDE, 1, 0);
            kit::row_words(
                f,
                cx,
                kit::group_row(g, 0),
                0,
                b"Nothing else",
                b"",
                b"",
                DIM,
            );
            return;
        }
        let g = kit::group(f, cx, MARGIN, ly + 26, WIDE, rows, 14);
        for (k, a) in rest.take(usize::from(rows)).enumerate() {
            let r = kit::group_row(g, k as u16);
            f.push(rp_app::Cmd::Fill {
                r: Rect::new(r.x + 12, r.y + 10, 4, r.h - 20),
                color: self.colour(a) | 0xFF00_0000,
            });
            let mut when = Buf::<40>::new();
            if a.len == 0 {
                when.s(b"ALL DAY");
            } else {
                when.s(clock(a.start, cx.clock12).get());
            }
            if !a.place.get().is_empty() {
                when.s(b" \x80 ").s(a.place.get());
            }
            let last = k + 1 == usize::from(rows) && more > usize::from(rows);
            let mut plus = Buf::<12>::new();
            if last {
                plus.s(b"+")
                    .num((more - usize::from(rows)) as u32)
                    .s(b" MORE");
                self.hits.add(
                    Rect::new(r.x + r.w - 100, r.y, 100, r.h),
                    Hit::View(View::Agenda),
                );
            }
            kit::row_words(f, cx, r, 14, a.title.get(), when.get(), plus.get(), t);
            if !a.task {
                self.hits.add(r, Hit::Appt(a.id, a.day));
            }
        }
    }

    #[inline(never)]
    fn agenda(&mut self, f: &mut Frame, cx: &Ctx, top: u16) {
        self.n_rows = 0;
        let bottom = BOTTOM;
        // The next 30 days as one list (R414), drawn at the list's offset
        // and clipped to its window; what lies wholly outside is skipped.
        if self.agenda_day != self.day {
            self.agenda_day = self.day;
            self.agenda_scroll.top();
        }
        let view = Rect::new(0, top, W, bottom - top);
        self.agenda_view = view;
        let outer = self.agenda_scroll.window(f, view);
        // Any part of a row inside the window, cut at its edge (R471).
        let scroll = self.agenda_scroll;
        let vis = |y: i32, h: i32| scroll.shows(view, y, h) && y >= 0;
        let mut at: i32 = i32::from(top) - self.agenda_scroll.offset();
        let mut day = self.day;
        while day < self.day + 30 {
            let (list, n) = self.on(day);
            if n > 0 && !vis(at, 26) {
                at += 26;
            } else if n > 0 {
                let y = at as u16;
                let mut l = Buf::<32>::new();
                if day == cx.now.day {
                    l.s(b"TODAY");
                } else if day == cx.now.day + 1 {
                    l.s(b"TOMORROW");
                } else {
                    l.s(WEEKDAYS[usize::from(date::weekday(day))])
                        .s(b" ")
                        .date(day, cx.us);
                }
                if let Some(lu) = self.lunar(day) {
                    l.s(b" \x80 ").s(Self::lunar_words(lu).get());
                }
                let c = if day == cx.now.day {
                    tint::CALENDAR
                } else {
                    DIM
                };
                kit::text(f, MARGIN + 4, y + 17, cx.fonts.label, c, l.get());
                if let Some(w) = Self::weather(cx, day) {
                    let mut t = Buf::<16>::new();
                    t.deg(w.high.into())
                        .s(b"\x7F / ")
                        .deg(w.low.into())
                        .s(b"\x7F");
                    kit::right(f, W - MARGIN - 4, y + 18, cx.fonts.ui, DIM, t.get());
                    if let Some(icon) = w.icon {
                        let tw = cx.fonts.ui.width(t.get());
                        f.push(rp_app::Cmd::Pic {
                            x: W - MARGIN - 4 - tw - icon.w - 6,
                            y: (y + 13) as i16 - (icon.h / 2) as i16,
                            pic: icon,
                        });
                    }
                }
                at += 26;
            }
            if n > 0 {
                for a in &list[..n] {
                    if !vis(at, 52) {
                        at += 56;
                        continue;
                    }
                    let y = at as u16;
                    let r = Rect::new(MARGIN, y, WIDE, 52);
                    // Its target: the part inside the window.
                    let hit = r.intersect(&view);
                    if self.n_rows < self.rows_at.len() {
                        self.rows_at[self.n_rows] = (hit, a.id, a.task, a.day);
                        self.n_rows += 1;
                    }
                    if !a.task {
                        self.hits.add(hit, Hit::Appt(a.id, a.day));
                    }
                    kit::panel(f, cx, r);
                    kit::colour_bar(f, r, self.colour(a));
                    if a.task {
                        kit::text(f, MARGIN + 20, y + 32, cx.fonts.label, tint::TASKS, b"TASK");
                    } else if a.len == 0 {
                        kit::text(f, MARGIN + 20, y + 32, cx.fonts.ui, DIM, b"All day");
                    } else {
                        kit::text(
                            f,
                            MARGIN + 20,
                            y + 22,
                            cx.fonts.ui,
                            TEXT,
                            clock(a.start, cx.clock12).get(),
                        );
                        kit::text(
                            f,
                            MARGIN + 20,
                            y + 44,
                            cx.fonts.ui,
                            DIM,
                            clock(a.start + a.len, cx.clock12).get(),
                        );
                    }
                    // Its marks at the right of the title's line, the
                    // title cut short of them.
                    let mw = marks_draw(f, &self.marks, a, MARGIN + WIDE - 10, y + 12, DIM);
                    kit::fitted(
                        f,
                        MARGIN + 122,
                        y + 22,
                        cx.fonts.ui,
                        TEXT,
                        a.title.get(),
                        WIDE - 130 - mw,
                    );
                    if !a.place.get().is_empty() {
                        kit::fitted(
                            f,
                            MARGIN + 122,
                            y + 44,
                            cx.fonts.ui,
                            DIM,
                            a.place.get(),
                            WIDE - 130,
                        );
                    }
                    at += 56;
                }
                at += 4;
            }
            day += 1;
        }
        let content = at + self.agenda_scroll.offset() - i32::from(top) + 8;
        self.agenda_scroll
            .fit(content.clamp(0, 60_000) as u16, view.h);
        self.agenda_scroll.close(f, cx, view, outer);
    }

    #[inline(never)]
    fn day_view(&mut self, f: &mut Frame, cx: &Ctx, top: u16) {
        let (list, n) = self.on(self.day);
        let mut y = top;
        // All-day items in a strip: four rows at most, side by side past
        // that (a row each ran off the page from the fifteenth).
        let strip = || list[..n].iter().filter(|a| a.len == 0);
        let n_strip = strip().count() as u16;
        let across = n_strip.div_ceil(4).max(1);
        let each = (WIDE - 52) / across;
        for (k, a) in strip().enumerate() {
            let k = k as u16;
            let gap = if across > 1 { 4 } else { 0 };
            let r = Rect::new(
                MARGIN + 52 + k % across * each,
                y + k / across * 34,
                each - gap,
                30,
            );
            if !a.task {
                self.hits.add(r, Hit::Appt(a.id, a.day));
            }
            kit::tinted(f, cx, r, self.colour(a), 0x70);
            kit::fitted(
                f,
                r.x + 12,
                r.y + 21,
                cx.fonts.ui,
                TEXT,
                a.title.get(),
                r.w - 20,
            );
        }
        y += n_strip.div_ceil(across) * 34;
        let timed = || list[..n].iter().filter(|a| a.len != 0);
        let first_h = timed().map(|a| a.start / 60).min().unwrap_or(8).min(20);
        let last_h = timed()
            .map(|a| (a.start + a.len).div_ceil(60))
            .max()
            .unwrap_or(18)
            .clamp(first_h + 4, 24);
        // The whole day on the page: even hours down to 30 px, and on a
        // longer day the hours with nothing in them fold to a sliver, so
        // the ones that hold something keep their room.
        let rows = HourRows::of(first_h, last_h, y, BOTTOM, |h| {
            timed().any(|a| a.start < (h + 1) * 60 && a.start + a.len > h * 60)
        });
        let mut labeled = 0;
        for h in first_h..last_h {
            let (hy, per) = (rows.y(h * 60), rows.y((h + 1) * 60) - rows.y(h * 60));
            if hy >= labeled {
                kit::right(
                    f,
                    MARGIN + 46,
                    hy + 6,
                    cx.fonts.label,
                    DIM,
                    rp_app::clock::hour(h, cx.clock12).get(),
                );
                labeled = hy + 18;
            }
            f.push(rp_app::Cmd::Tint {
                r: Rect::new(MARGIN + 52, hy, WIDE - 52, 1),
                color: kit::alpha(TEXT, 0x30),
            });
            // Its half hour, fainter (Windows Mobile's half-hour slots).
            if self.prefs[P_HALF] == 1 && per >= 24 {
                did::shown(did::w(26));
                f.push(rp_app::Cmd::Tint {
                    r: Rect::new(MARGIN + 52, hy + per / 2, WIDE - 52, 1),
                    color: kit::alpha(TEXT, 0x18),
                });
            }
        }
        // Blocks sized to their length; overlaps side by side.
        let items = timed();
        let all: [Option<&Appt>; 16] = {
            let mut a = [None; 16];
            for (i, x) in items.enumerate().take(16) {
                a[i] = Some(x);
            }
            a
        };
        for (i, a) in all.iter().enumerate() {
            let Some(a) = a else { continue };
            let lanes = all
                .iter()
                .flatten()
                .filter(|b| b.start < a.start + a.len && a.start < b.start + b.len)
                .count() as u16;
            let lane = all[..i]
                .iter()
                .flatten()
                .filter(|b| b.start < a.start + a.len && a.start < b.start + b.len)
                .count() as u16;
            let x0 = MARGIN + 56;
            let wide = (WIDE - 60) / lanes.max(1);
            // (The last minutes of the day: a whole block, up from its end.)
            let by = rows.y(a.start).min(BOTTOM - 28);
            let bh = rows.y(a.start + a.len).saturating_sub(by).max(28);
            let r = Rect::new(x0 + lane * wide, by + 1, wide - 4, bh - 2);
            if !a.task {
                self.hits.add(r, Hit::Appt(a.id, a.day));
            }
            kit::tinted(f, cx, r, self.colour(a), 0x80);
            kit::colour_bar(f, r, self.colour(a));
            // Its marks at the block's top right, when the block is wide
            // enough to keep its title readable beside them.
            let mw = if r.w >= 150 {
                marks_draw(f, &self.marks, a, r.right() - 6, r.y + 10, DIM)
            } else {
                0
            };
            kit::fitted(
                f,
                r.x + 16,
                r.y + 20,
                cx.fonts.ui,
                TEXT,
                a.title.get(),
                r.w - 22 - mw,
            );
            if bh > 48 {
                let mut t = Buf::<24>::new();
                t.s(clock(a.start, cx.clock12).get()).s(b" - ").s(clock(
                    a.start + a.len,
                    cx.clock12,
                )
                .get());
                kit::fitted(f, r.x + 16, r.y + 42, cx.fonts.ui, DIM, t.get(), r.w - 22);
            }
        }
        // The now line.
        if self.day == cx.now.day {
            let m = cx.now.minute;
            if m >= first_h * 60 && m < last_h * 60 {
                let ny = rows.y(m);
                f.push(rp_app::Cmd::Fill {
                    r: Rect::new(MARGIN + 48, ny, WIDE - 48, 2),
                    color: tint::CALENDAR,
                });
                f.push(rp_app::Cmd::Fill {
                    r: Rect::new(MARGIN + 44, ny - 3, 8, 8),
                    color: tint::CALENDAR,
                });
            }
        }
    }

    /// The week with a lens on the chosen day: its column is wide enough
    /// to read (titles and times), the other six are slim, their
    /// appointments bars of colour: the week's shape at a glance. Seven
    /// equal columns on 480 pixels (Windows Mobile's, and the first
    /// version here) are 58 px each, where a title is three letters
    /// ("Lunc.."). A tap on a slim day moves the lens to it; on the wide
    /// one, opens its day.
    #[inline(never)]
    fn week_view(&mut self, f: &mut Frame, cx: &Ctx, top: u16) {
        let first = self.day - in_week(self.day, self.sunday(cx));
        let lens = (self.day - first) as u16;
        // Column `i`: its left edge and width.
        let fold = self.fold(cx);
        let col = |i: u16| week_col(lens, i, fold);
        let (h0, h1) = WEEK_HOURS;
        let (y0, per) = week_rows(top);
        self.unfold_hits(cx, top, true);
        // The lens's column is a pane of the window's glass.
        let (lx, lw) = col(lens);
        kit::panel(f, cx, Rect::new(lx, top, lw, y0 + per * (h1 - h0) - top));
        self.week_head(f, cx, (top, 0), 256);
        Self::week_hours(f, cx, top, 255);
        for i in 0..7u16 {
            let d = first + i32::from(i);
            let (cx0, cw) = col(i);
            if d == cx.now.day && i != lens {
                f.push(rp_app::Cmd::Outline {
                    r: Rect::new(cx0, y0, cw, per * (h1 - h0)),
                    color: kit::alpha(tint::CALENDAR, 0xA0),
                });
            }
            // Its blocks: the unfolding's, at its end.
            self.unfold_day(f, cx, d, (i, lens), (0, 0, top), 256);
        }
    }

    /// A month cell's bars: its day's first three, in their colours (its
    /// own function: with the day's list in the month view's frame beside
    /// the chosen day's, the frame was 5,016 bytes, past the stack rule).
    #[inline(never)]
    fn day_bars(&self, f: &mut Frame, day: i32, x: u16, cy: u16, a: u8) {
        let (list, n) = self.on(day);
        for (k, ap) in list[..n.min(3)].iter().enumerate() {
            let (r, color) = (
                Rect::new(x + 8, cy + 25 + k as u16 * 6, 46, 4),
                self.colour(ap),
            );
            // Fading (Month into Week) it lies over the week's lines: a
            // see-through fill showed the wallpaper through them (R755).
            f.push(if a == 255 {
                rp_app::Cmd::Fill { r, color }
            } else {
                let color = kit::alpha(color, a);
                rp_app::Cmd::Tint { r, color }
            });
        }
    }

    #[inline(never)]
    fn month_view(&mut self, f: &mut Frame, cx: &Ctx, top: u16) {
        let (d, start, lead, rows) = self.month_shape(self.sunday(cx));
        self.unfold_hits(cx, top, false);
        let mut y = top;
        Self::month_name(f, cx, d, top, TEXT);
        self.hits.add(Rect::new(MARGIN, top, 220, 28), Hit::Year);
        y += 28;
        for (i, w) in (0..7u16)
            .map(|i| column_name(i, self.sunday(cx)))
            .enumerate()
        {
            kit::centred(
                f,
                Rect::new(MARGIN + i as u16 * 64, y, 64, 18),
                y + 14,
                cx.fonts.label,
                DIM,
                w,
            );
        }
        y += 20;
        let ch = 46u16;
        for r in 0..rows {
            for c in 0..7u16 {
                let day = start - lead + i32::from(r * 7 + c);
                let x = MARGIN + c * 64;
                let cy = y + r * ch;
                let dd = date::date_of(day);
                let inside = dd.month == d.month;
                if day == self.day {
                    kit::key(
                        f,
                        cx,
                        Rect::new(x + 2, cy + 1, 60, ch - 2),
                        kit::KeyState::On,
                    );
                } else if day == cx.now.day {
                    f.push(rp_app::Cmd::Outline {
                        r: Rect::new(x + 2, cy + 1, 60, ch - 2),
                        color: tint::CALENDAR,
                    });
                }
                let mut b = Buf::<4>::new();
                b.num(u32::from(dd.day));
                let col = if inside { TEXT } else { kit::alpha(DIM, 0x70) };
                kit::text(f, x + 8, cy + 19, cx.fonts.ui, col, b.get());
                self.day_bars(f, day, x, cy, 255);
                // A lunar month's first day and its full moon (the 15th)
                // marked in the cell's corner: a few a month, not one a
                // day, so the grid stays in the frame's room.
                // (The first column's corner is the week number's when
                // it is shown.)
                if !(c == 0 && self.prefs[P_NUMBERS] == 1)
                    && let Some(lu) = self.lunar(day)
                    && (lu.day == 1 || lu.day == 15)
                {
                    let w = Self::lunar_words(lu);
                    let c = if lu.day == 1 { tint::CALENDAR } else { DIM };
                    kit::right(f, x + 58, cy + 15, cx.fonts.label, c, w.get());
                }
                // The row's week number in its first cell's corner (its
                // Monday's ISO week, whichever day the row starts on).
                if c == 0 && self.prefs[P_NUMBERS] == 1 {
                    let monday = day + i32::from(self.sunday(cx));
                    let mut w = Buf::<4>::new();
                    did::shown(did::w(27));
                    w.num(u32::from(iso_week(monday)));
                    kit::right(f, x + 58, cy + 15, cx.fonts.label, tint::CALENDAR, w.get());
                }
            }
        }
        y += rows * ch + 6;
        let (list, n) = self.on(self.day);
        // The day's appointments, a list in the window under the grid
        // (R475, 2026-12-03: every screen by D-pad and stylus; past the
        // bottom they were dropped, out of reach). A tap only inside it;
        // the D-pad walks it a row at a time.
        let view = self.month_list(y, n);
        let base = i32::from(y) - self.month_scroll.offset();
        let outer = self.month_scroll.window(f, view);
        for (k, a) in list[..n].iter().enumerate() {
            let ry = base + k as i32 * 42;
            if ry < 0 || !self.month_scroll.shows(view, ry, 38) {
                continue;
            }
            let y = ry as u16;
            let r = Rect::new(MARGIN, y, WIDE, 38);
            let seen = r.intersect(&view);
            if !a.task && !seen.is_empty() {
                self.hits.add(seen, Hit::Appt(a.id, a.day));
            }
            self.month_row(f, cx, a, y);
        }
        self.month_scroll.fit((n * 42) as u16, view.h);
        self.month_scroll.close(f, cx, view, outer);
    }

    /// The chosen day's month: its date, its first day, the cells before
    /// that in the first row, and its rows.
    fn month_shape(&self, us: bool) -> (date::Date, i32, i32, u16) {
        let d = date::date_of(self.day);
        let start = date::days_from(date::Date {
            year: d.year,
            month: d.month,
            day: 1,
        });
        let lead = in_week(start, us);
        let rows = ((lead + i32::from(date::days_in_month(d.year, d.month)) + 6) / 7) as u16;
        (d, start, lead, rows)
    }

    /// The chosen week's seven weekday names and dates, `p` 256ths of the
    /// way from over the month's grid and in its row at `row_y` to the
    /// week's header (256: Week's own header; the slim columns keep the
    /// name's first letter).
    #[inline(never)]
    fn week_head(&self, f: &mut Frame, cx: &Ctx, (top, row_y): (u16, u16), p: i32) {
        let lens = in_week(self.day, self.sunday(cx)) as u16;
        let fold = self.fold(cx);
        for i in 0..7u16 {
            let day = self.day - i32::from(lens) + i32::from(i);
            let (wx, ww) = week_col(lens, i, fold);
            // A folded day's strip holds no words (they go as the week
            // lands from the month).
            if ww < 20 && p > 192 {
                continue;
            }
            let mx = MARGIN + i * 64;
            let name = column_name(i, self.sunday(cx));
            let name = if i == lens || p < 128 {
                name
            } else {
                &name[..1]
            };
            let today = day == cx.now.day;
            let nw = cx.fonts.label.width(name);
            kit::text(
                f,
                mix(
                    mx + 64u16.saturating_sub(nw) / 2,
                    wx + ww.saturating_sub(nw) / 2,
                    p,
                ),
                mix(top + 42, top + 14, p),
                cx.fonts.label,
                if today { tint::CALENDAR } else { DIM },
                name,
            );
            let mut b = Buf::<4>::new();
            b.num(u32::from(date::date_of(day).day));
            let dw = cx.fonts.ui.width(b.get());
            kit::text(
                f,
                mix(mx + 8, wx + ww.saturating_sub(dw) / 2, p),
                mix(row_y + 19, top + 36, p),
                cx.fonts.ui,
                if today { tint::CALENDAR } else { TEXT },
                b.get(),
            );
        }
    }

    /// The month's name and year over its grid.
    #[inline(never)]
    fn month_name(f: &mut Frame, cx: &Ctx, d: date::Date, top: u16, ink: u32) {
        let mut name = Buf::<24>::new();
        name.s(MONTHS[usize::from(d.month - 1)])
            .s(b" ")
            .num(d.year as u32);
        kit::text(f, MARGIN + 4, top + 20, cx.fonts.ui, ink, name.get());
    }

    /// The week view's hour lines and their numbers at strength `a`.
    fn week_hours(f: &mut Frame, cx: &Ctx, top: u16, a: u8) {
        let (h0, h1) = WEEK_HOURS;
        let (y0, per) = week_rows(top);
        for h in 0..(h1 - h0) {
            let hy = y0 + h * per;
            let mut b = Buf::<4>::new();
            // The hour as the clock chosen counts it (R383): 3, or 15.
            let hh = h0 + h;
            b.num(u32::from(if cx.clock12 { (hh + 11) % 12 + 1 } else { hh }));
            let dim = if a == 255 { DIM } else { kit::alpha(DIM, a) };
            kit::right(f, WEEK_X0 - 4, hy + 6, cx.fonts.label, dim, b.get());
            f.push(rp_app::Cmd::Tint {
                r: Rect::new(WEEK_X0, hy, WIDE - 36, 1),
                color: kit::alpha(TEXT, (u16::from(a) * 0x28 / 255) as u8),
            });
        }
    }

    /// Month's list of the day: its window from `y` down, for `n` rows.
    fn month_list(&mut self, y: u16, n: usize) -> Rect {
        let view = Rect::new(0, y, W, BOTTOM.saturating_sub(y));
        self.month_view = view;
        self.month_n = n;
        if self.month_day != self.day {
            self.month_day = self.day;
            self.month_scroll = rp_app::scroll::List::new();
        }
        self.month_scroll.fit((n * 42) as u16, view.h);
        view
    }

    /// What the arriving view answers to while it unfolds (a key or a tap
    /// mid-motion lands it and is answered by the view it lands on, so its
    /// targets are those of that view from the first frame): Week's
    /// columns, or Month's days and its list.
    #[inline(never)]
    fn unfold_hits(&mut self, cx: &Ctx, top: u16, week: bool) {
        if week {
            let first = self.day - in_week(self.day, self.sunday(cx));
            let lens = (self.day - first) as u16;
            let fold = self.fold(cx);
            for i in 0..7u16 {
                let d = first + i32::from(i);
                let (x, w) = week_col(lens, i, fold);
                // A slim column moves the lens to its day; the wide one
                // opens its day (its blocks, added later, open themselves).
                self.hits.add(
                    Rect::new(x, top, w, BOTTOM - top),
                    if i == lens {
                        Hit::OpenDay(d)
                    } else {
                        Hit::Day(d)
                    },
                );
            }
            return;
        }
        let (_, start, lead, rows) = self.month_shape(self.sunday(cx));
        for r in 0..rows {
            for c in 0..7u16 {
                self.hits.add(
                    Rect::new(MARGIN + c * 64, top + 48 + r * MONTH_CH, 64, MONTH_CH),
                    Hit::Day(start - lead + i32::from(r * 7 + c)),
                );
            }
        }
    }

    /// A row of Month's list of the day at `y`.
    fn month_row(&self, f: &mut Frame, cx: &Ctx, a: &Appt, y: u16) {
        let r = Rect::new(MARGIN, y, WIDE, 38);
        kit::panel(f, cx, r);
        kit::colour_bar(f, r, self.colour(a));
        let t = if a.len == 0 {
            rp_app::Text::EMPTY
        } else {
            clock(a.start, cx.clock12)
        };
        kit::text(
            f,
            MARGIN + 20,
            y + 26,
            cx.fonts.ui,
            DIM,
            if a.len == 0 { b"All day" } else { t.get() },
        );
        kit::fitted(
            f,
            MARGIN + 122,
            y + 26,
            cx.fonts.ui,
            TEXT,
            a.title.get(),
            WIDE - 130,
        );
    }

    /// Month and Week unfolding into one another, `p` 256ths of the way
    /// from the month to the week (R532; 2026-12-05).
    ///
    /// Iterate, don't imitate (rule 0):
    /// - **Theirs.** Microsoft's calendar (patent EP3008557A2): the chosen
    ///   week "smoothly expand[s] while the view of the other weeks ...
    ///   decrease[s] in size", each day showing more as it grows; iOS 18's
    ///   month pinches through densities the same way. Both lay the whole
    ///   page out again every frame on a GPU. Our first take (pick D)
    ///   scaled a captured picture of the arriving view out of the row:
    ///   two frames' wait, then text stretched.
    /// - **Ours.** The week stays one object with no layout pass: both
    ///   views' geometry is closed-form ([`week_col`], [`week_block`], the
    ///   month's 64 x 46 cells), so a frame is each part drawn once between
    ///   its two places: the week's dates glide from their cells to the
    ///   header, each day's bar grows into its block at its hour, the
    ///   chosen day's glass grows into the wide column, the other rows part
    ///   and fade, the hours come in. Numbers moved and rectangles resized:
    ///   every frame is sharp, and it starts on the tap (no capture).
    /// - **Why it wins.** The same continuity as theirs for a few dozen
    ///   fills and glyph runs a frame, the 2D engine's cheapest work; the
    ///   ends are the views' own pictures (`p` 0 and 256 draw them), so
    ///   nothing pops when it lands.
    #[inline(never)]
    fn unfold_view(&mut self, f: &mut Frame, cx: &Ctx, top: u16, p: i32, week: bool) {
        if p <= 0 {
            return self.month_view(f, cx, top);
        }
        if p >= 256 {
            return self.week_view(f, cx, top);
        }
        self.unfold_hits(cx, top, week);
        let out = (256 - p).clamp(0, 255) as u8; // the month's parts' strength
        let into = p.clamp(0, 255) as u8; // the week's
        let (d, start, lead, rows) = self.month_shape(self.sunday(cx));
        let at = (self.day - start + lead) as u16;
        let (row, lens) = (at / 7, at % 7);
        let grid = top + 48;
        let row_y = grid + row * MONTH_CH;
        let first = self.day - i32::from(lens);
        let (y0, per) = week_rows(top);
        let (h0, h1) = WEEK_HOURS;
        // The chosen day's glass grows into the week's wide column.
        let (lx, lw) = week_col(lens, lens, self.fold(cx));
        kit::panel(
            f,
            cx,
            mix_rect(
                Rect::new(MARGIN + lens * 64 + 2, row_y + 1, 60, MONTH_CH - 2),
                Rect::new(lx, top, lw, y0 + per * (h1 - h0) - top),
                p,
            ),
        );
        // The hours come in where the rows below were.
        if into >= 48 {
            Self::week_hours(f, cx, top, into);
        }
        // The month's name fades where it stands.
        Self::month_name(f, cx, d, top, kit::alpha(TEXT, out));
        self.week_head(f, cx, (top, row_y), p);
        for i in 0..7u16 {
            let day = first + i32::from(i);
            let mx = MARGIN + i * 64;
            self.unfold_day(f, cx, day, (i, lens), (mx, row_y, top), p);
        }
        // The other weeks part: those above lift away, those below drop,
        // each fading as it goes.
        for r in (0..rows).filter(|&r| r != row) {
            let cy = i32::from(grid + r * MONTH_CH);
            let cy = if r < row {
                cy - i32::from(row_y - top) * p / 256
            } else {
                cy + i32::from(BOTTOM - row_y - MONTH_CH) * p / 256
            };
            if cy < i32::from(top) || cy + i32::from(MONTH_CH) > i32::from(BOTTOM) {
                continue;
            }
            let cy = cy as u16;
            for c in 0..7u16 {
                let day = start - lead + i32::from(r * 7 + c);
                let x = MARGIN + c * 64;
                let dd = date::date_of(day);
                let mut b = Buf::<4>::new();
                b.num(u32::from(dd.day));
                let inside = dd.month == d.month;
                let a = if inside { out } else { out / 2 };
                kit::text(f, x + 8, cy + 19, cx.fonts.ui, kit::alpha(TEXT, a), b.get());
                if out >= 128 {
                    self.day_bars(f, day, x, cy, out);
                }
            }
        }
        // The day's list drops away with them (whole rows only: a glass
        // row has no half).
        let list_y =
            i32::from(grid + rows * MONTH_CH + 6) + i32::from(BOTTOM - row_y - MONTH_CH) * p / 256;
        let (list, n) = self.on(self.day);
        let at = grid + rows * MONTH_CH + 6;
        let view = self.month_list(at, n);
        for (k, a) in list[..n].iter().enumerate() {
            let y = list_y + k as i32 * 42;
            if y + 38 <= i32::from(BOTTOM) {
                self.month_row(f, cx, a, y as u16);
            }
            let r = Rect::new(MARGIN, at + k as u16 * 42, WIDE, 38).intersect(&view);
            if !week && !a.task && !r.is_empty() {
                self.hits.add(r, Hit::Appt(a.id, a.day));
            }
        }
    }

    /// One day of the unfolding week: each appointment between its bar in
    /// the month's cell (at `mx`, `row_y`) and its block in the week's
    /// column `i` (the wide one `lens`), `p` 256ths of the way. One the
    /// week does not show fades with the cell; one the month has no bar
    /// for (its fourth on) grows from the cell's foot.
    #[inline(never)]
    fn unfold_day(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        day: i32,
        (i, lens): (u16, u16),
        (mx, row_y, top): (u16, u16, u16),
        p: i32,
    ) {
        let (list, n) = self.on(day);
        let timed = &list[..n];
        for (k, a) in timed.iter().enumerate() {
            let colour = self.colour(a) | 0xFF00_0000;
            let bar = if k < 3 {
                Rect::new(mx + 8, row_y + 25 + k as u16 * 6, 46, 4)
            } else {
                Rect::new(mx + 8, row_y + MONTH_CH - 3, 46, 1)
            };
            let Some(block) = week_block(timed, k, (lens, i, self.fold(cx)), top) else {
                if k < 3 && p < 192 {
                    f.push(rp_app::Cmd::Tint {
                        r: bar,
                        color: kit::alpha(colour, (255 - p * 255 / 192) as u8),
                    });
                }
                continue;
            };
            let r = mix_rect(bar, block, p);
            if r.w == 0 || r.h == 0 {
                continue;
            }
            // The wide column's blocks are glass with their words: the
            // glass from the size its corners need, the colour thinning
            // over it, the title once it has its room.
            let landed = p >= 256;
            if i == lens && (landed || (r.h >= 24 && r.w >= 48)) {
                kit::tinted(f, cx, r, colour, 0x40);
                if !landed {
                    f.push(rp_app::Cmd::Tint {
                        r,
                        color: kit::alpha(colour, ((256 - p) * 3 / 4).clamp(0, 255) as u8),
                    });
                }
                if p >= 208 {
                    kit::fitted(
                        f,
                        r.x + 14,
                        r.y + 17,
                        cx.fonts.ui,
                        kit::alpha(TEXT, ((p - 208) * 6).clamp(0, 255) as u8),
                        a.title.get(),
                        r.w.saturating_sub(18),
                    );
                }
                // Landed, it is Week's own block: it answers a tap, and
                // shows its time where it has the room.
                if landed && !a.task {
                    self.hits.add(r, Hit::Appt(a.id, a.day));
                }
                if landed && r.h >= 40 {
                    kit::fitted(
                        f,
                        r.x + 14,
                        r.y + 35,
                        cx.fonts.label,
                        DIM,
                        clock(a.start, cx.clock12).get(),
                        r.w.saturating_sub(18),
                    );
                }
            } else {
                f.push(rp_app::Cmd::Fill { r, color: colour });
            }
        }
    }

    /// The quick-add sheet: the line with the understood words in the
    /// tint, and the preview card of what will be added.
    #[inline(never)]
    fn new_sheet(&self, f: &mut Frame, cx: &Ctx) {
        f.push(rp_app::Cmd::Tint {
            r: Rect::new(0, 36, W, 356),
            color: 0x8000_0000,
        });
        kit::panel(f, cx, SHEET);
        kit::text(
            f,
            28,
            150,
            cx.fonts.label,
            tint::CALENDAR,
            b"NEW APPOINTMENT",
        );
        let field = Rect::new(24, 162, W - 48, 44);
        kit::panel(f, cx, field);
        let line = &self.line[..self.line_n];
        let mut title = [0u8; rp_pim::quick::TITLE_MAX];
        let (q, tn) = rp_pim::quick::parse(line, cx.now.day, cx.us, &mut title);
        // Each word: in the tint when the parser took it (it isn't in the
        // title, in order), else plain.
        let taken = |at: usize| {
            let (mut ti, mut from) = (0, 0);
            for w in line.split(|&b| b == b' ') {
                // (the title's first letter is made a capital)
                let said = title[ti..tn].get(..w.len());
                let in_title = !w.is_empty() && said.is_some_and(|s| s.eq_ignore_ascii_case(w));
                if from == at {
                    return (!in_title).then_some(tint::CALENDAR);
                }
                if in_title {
                    ti = (ti + w.len() + 1).min(tn);
                }
                from += w.len() + 1;
            }
            None
        };
        kit::typed_words(
            f,
            cx,
            field,
            line,
            b"Lunch with Ada tomorrow at noon",
            true,
            &taken,
        );
        // The preview card.
        let card = Rect::new(24, 216, W - 48, 96);
        kit::tinted(f, cx, card, self.cals[0].colour, 0x50);
        kit::colour_bar(f, card, self.cals[0].colour);
        kit::fitted(
            f,
            card.x + 20,
            card.y + 28,
            cx.fonts.title,
            TEXT,
            &title[..tn],
            card.w - 30,
        );
        let day = q.day.unwrap_or(cx.now.day);
        let mut when = Buf::<48>::new();
        when.s(WEEKDAYS[usize::from(date::weekday(day))])
            .s(b" ")
            .date(day, cx.us);
        if let Some(t) = q.time {
            let len = q.minutes.unwrap_or(60);
            when.s(b"  ")
                .s(clock(t, cx.clock12).get())
                .s(b" - ")
                .s(clock(t + len, cx.clock12).get());
        } else {
            when.s(b"  All day");
        }
        kit::text(f, card.x + 20, card.y + 58, cx.fonts.ui, TEXT, when.get());
        let mut cal = Buf::<48>::new();
        cal.s(self.cals[0].name.get()).s(b" \x80 alert at its time");
        let refused =
            self.line_n > 0 && self.refused.0 == self.line_n && !self.refused.1.is_empty();
        let (words, color) = if refused {
            (self.refused.1, kit::LATE)
        } else {
            (cal.get(), DIM)
        };
        kit::text(f, card.x + 20, card.y + 82, cx.fonts.ui, color, words);
        let more = Rect::new(24, 322, W - 48, 44);
        kit::panel(f, cx, more);
        kit::text(
            f,
            more.x + 14,
            more.y + 29,
            cx.fonts.ui,
            TEXT,
            b"Repeat, alerts, calendar, notes",
        );
        kit::right(f, more.right() - 14, more.y + 29, cx.fonts.ui, DIM, b">");
    }
}

/// The calendars a first opening shows (the store's own come with the
/// records).
pub static FIRST_CALS: [Cal; 1] = [Cal {
    name: b"Calendar",
    colour: kit::IDENTITY[0],
}];

impl Calendar {
    /// Straight to the settings page (Settings' YOUR APPS opened it:
    /// [`rp_app::INTENT_SETTINGS`]); Back leaves it for the calendar.
    pub fn show_settings(&mut self) {
        self.set_focus = None;
        self.view = View::Settings;
    }
}

/// Calendar as it first opens on `today`: the program's entry and the PC's
/// model both make it here, so the two agree.
#[must_use]
pub fn opened(today: i32) -> Calendar {
    Calendar::new(&FIRST_CALS, today)
}

/// [`opened`] made straight into the program's slot.
pub fn opened_in(slot: &mut core::mem::MaybeUninit<Calendar>, today: i32) -> &mut Calendar {
    Calendar::new_in(slot, &FIRST_CALS, today)
}

impl Program for Calendar {
    /// Kept warm (R779 M5b): a plain opening carries on where it was;
    /// Settings' YOUR APPS goes straight to its settings page, as a fresh
    /// opening does.
    fn reopen(&mut self, intent: u8) -> bool {
        match intent {
            0 => true,
            rp_app::INTENT_SETTINGS => {
                self.show_settings();
                true
            }
            // (File Explorer's file: on the import page, a tap reads it in)
            rp_app::INTENT_FILE => {
                self.set_focus = None;
                self.ask_handed();
                true
            }
            _ => false,
        }
    }
    fn accent(&self) -> Option<rp_app::Argb> {
        Some(rp_app::kit::tint::CALENDAR)
    }

    fn title(&self) -> &'static str {
        "Calendar"
    }

    fn sound(&mut self) -> Option<u8> {
        self.sound.take()
    }

    fn log(&mut self, out: &mut [u8]) -> usize {
        let said = core::mem::take(&mut self.said).as_bytes();
        let n = said.len().min(out.len());
        out[..n].copy_from_slice(&said[..n]);
        n
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        match self.view {
            // R867: Back left in every screen, the main action right
            _ if self.pad.is_some() => ("Back", "Done"),
            View::New => ("Back", "Save"),
            View::Calendars | View::Files => ("Back", ""),
            View::Zones | View::Settings | View::About => ("Back", ""),
            View::Edit if self.alert_pick => ("Back", "Done"),
            View::Find => ("Back", "Find"),
            View::Year => ("Back", ""),
            View::Edit if self.edit.is_some_and(|e| e.more && e.read_only) => ("Back", ""),
            View::Edit if self.edit.is_some_and(|e| e.more) => ("Back", "Done"),
            View::Edit if self.edit.is_some_and(|e| e.read_only) => ("Back", ""),
            View::Edit => ("Back", "Save"),
            _ => ("Back", "New"),
        }
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.paint(cx);
        self.ensure_birthdays(cx);
        self.refresh(cx);
        self.hits.clear();
        if let Some((which, pad)) = &self.pad {
            pad.draw(f, cx, if *which == 0 { b"STARTS" } else { b"ALERT" });
            return;
        }
        if self.view == View::Edit && self.alert_pick {
            if let Some(e) = self.edit {
                let on = (e.alerts >> 1) & 0x0F;
                let mut what = Buf::<64>::new();
                what.s(&e.title[..e.title_n]);
                self.pick_at = menu::alert_page(
                    f,
                    cx,
                    tint::CALENDAR,
                    what.get(),
                    Some((&PICK_WHEN, on)),
                    e.ring,
                    e.tone,
                );
                self.focus.ring(f, self.pick_at.targets());
            }
            return;
        }
        if self.view == View::Edit {
            self.suggest_cats(cx);
            self.title(f, cx);
            self.edit_view(f, cx);
            return;
        }
        if self.view == View::Calendars {
            let under = self.title(f, cx);
            self.calendars_view(f, cx, under + 4);
            self.focus.ring(f, self.targets());
            return;
        }
        if self.view == View::Files {
            self.files_view(f, cx);
            self.focus.ring(f, self.targets());
            return;
        }
        if self.view == View::Zones {
            self.zones_view(f, cx);
            self.focus.ring(f, self.targets());
            return;
        }
        if !self.prefs_read {
            self.prefs_read = true;
            menu::load(cx, b"Calendar", &mut self.prefs);
            // The view it opens on (a fresh opening is on Today).
            if self.view == View::Home
                && let Some(&v) = TABS.get(usize::from(self.prefs[P_OPENS]))
            {
                self.view = v;
            }
        }
        if self.view == View::Settings {
            menu::settings_page_in(
                f,
                cx,
                b"Calendar",
                tint::CALENDAR,
                &SETTINGS,
                &self.prefs,
                self.set_focus,
                &mut self.set_rows,
                &mut self.set_scroll,
            );
            return;
        }
        if self.view == View::About {
            menu::about(
                f,
                cx,
                b"Calendar",
                tint::CALENDAR,
                &[
                    b"Calendar, version 3 (calendar-rule0.md)",
                    b"Time zones: the IANA tz database",
                    b"Weather on the days: the Weather app's forecast",
                ],
            );
            return;
        }
        if self.view == View::Find {
            self.find_view(f, cx);
            self.focus.ring(f, self.targets());
            return;
        }
        if self.view == View::Year {
            self.year_view(f, cx);
            self.focus.ring(f, self.targets());
            return;
        }
        // The quick-add sheet rises over the view it came from.
        let shown = if self.view == View::New {
            self.under
        } else {
            self.view
        };
        if let Some(Motion::Zoom { from, to, cell, k }) = self.motion {
            self.zoom_frame(f, cx, from, to, cell, k);
        } else {
            // Under the new appointment's sheet, which reaches the keyboard,
            // nothing shows: it isn't drawn (it took the commands the sheet
            // needed, R1140).
            let keys = f.clip_now().bottom();
            let covered = self.view == View::New && keys <= SHEET.bottom() + 8;
            let was = f.hide_below(None);
            f.hide_below(if covered { Some(SHEET.y) } else { was });
            self.scene(f, cx, shown);
            f.hide_below(was);
        }
        if self.view == View::New {
            self.new_sheet(f, cx);
        }
        self.focus.ring(f, self.targets());
        if self.motion.is_none() && TABS.contains(&self.view) {
            if self.view == View::Home {
                self.menu.key(f, cx);
            }
            self.menu.draw(f, cx, &ACTIONS, b"Calendar");
        }
    }

    fn quick(&self) -> bool {
        self.motion.is_some()
            || self.agenda_scroll.moving()
            || self.cal_scroll.moving()
            || self.io.zone_scroll.moving()
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let _by = did::by(&e);
        if TABS.contains(&self.view) && self.motion.is_none() && self.pad.is_none() {
            match self.menu.event(e) {
                menu::Answer::Not => {}
                menu::Answer::Nothing => return Reply::Nothing,
                menu::Answer::Redraw => return Reply::Redraw,
                menu::Answer::Picked(p) => return self.picked(p, cx),
            }
        }
        if matches!(self.view, View::Settings | View::About) {
            return self.settings_event(e, cx);
        }
        // The agenda follows the stylus up and down and flies on (R414).
        if self.view == View::Agenda
            && self.motion.is_none()
            && self.pad.is_none()
            && self.agenda_scroll.event(e, self.agenda_view, cx.ms) == rp_app::scroll::Answer::Moved
        {
            return if self.agenda_scroll.moving() {
                Reply::Animate
            } else {
                Reply::Redraw
            };
        }
        // So does Month's list of the day (R475).
        if self.view == View::Month
            && self.month_scroll.event(e, self.month_view, cx.ms) == rp_app::scroll::Answer::Moved
        {
            return if self.month_scroll.moving() {
                Reply::Animate
            } else {
                Reply::Redraw
            };
        }
        // The calendars' list follows the stylus too (R475).
        if self.view == View::Calendars
            && self.cal_scroll.event(e, self.cal_view, cx.ms) == rp_app::scroll::Answer::Moved
        {
            return if self.cal_scroll.moving() {
                Reply::Animate
            } else {
                Reply::Redraw
            };
        }
        if self.view == View::Edit && self.alert_pick {
            return self.pick_event(e);
        }
        // The files' and zones' screens: the D-pad walks their rows, the
        // centre takes one; the rest is theirs.
        if matches!(self.view, View::Files | View::Zones) {
            if self.view == View::Zones
                && let Event::Key(k @ (Key::Up | Key::Down)) = e
                && let Some(r) = self.zone_step(k)
            {
                self.focus.set(r);
                return Reply::Redraw;
            }
            if let Event::Key(k @ (Key::Up | Key::Down | Key::Left | Key::Right)) = e {
                let mut focus = self.focus;
                let moved = focus.step(k, self.targets());
                self.focus = focus;
                if moved {
                    return Reply::Redraw;
                }
            }
            if e == Event::Key(Key::Enter)
                && let Some((x, y)) = self.focus.point()
            {
                return self.files_event(Event::PenUp { x, y }, cx);
            }
            if matches!(e, Event::PenDown { .. }) {
                self.focus.clear();
            }
            return self.files_event(e, cx);
        }
        // The time pad takes everything while it is up.
        if let Some((which, mut pad)) = self.pad {
            use rp_app::timepad::Answer;
            return match pad.event(e) {
                Answer::Set(v) => {
                    self.pad = None;
                    if let Some(ed) = self.edit.as_mut() {
                        match (which, v) {
                            (0, Some(m)) => {
                                ed.start = m as u16;
                                ed.all_day = false;
                            }
                            (0, None) => ed.all_day = true,
                            (_, lead) => ed.set_alert(lead),
                        }
                    }
                    Reply::Redraw
                }
                Answer::Cancel => {
                    self.pad = None;
                    Reply::Redraw
                }
                Answer::Redraw => {
                    self.pad = Some((which, pad));
                    Reply::Redraw
                }
                Answer::Nothing => Reply::Nothing,
            };
        }
        // The week strip's drag and the motions' frames (motion.rs).
        if let Some(r) = self.motion_event(e, cx) {
            return r;
        }
        // The stylus takes over from the D-pad (the centre key's tap is
        // a lift only).
        if matches!(e, Event::PenDown { .. }) {
            self.focus.clear();
            if let Some(ed) = self.edit.as_mut() {
                ed.row = None;
            }
        }
        if self.view == View::Edit {
            match e {
                Event::PenUp { x, y } => return self.edit_tap(cx, x, y),
                Event::Key(k @ (Key::Up | Key::Down | Key::Left | Key::Right | Key::Enter)) => {
                    return self.edit_key(cx, k);
                }
                Event::Key(Key::SoftLeft) => {
                    // Back from More to the first page; else cancel.
                    if let Some(ed) = self.edit.as_mut().filter(|e| e.more) {
                        ed.more = false;
                        ed.typing = None;
                        ed.row = None;
                        return Reply::Redraw;
                    }
                    self.edit = None;
                    self.view = View::Agenda;
                    return Reply::Redraw;
                }
                Event::Key(Key::SoftRight) => {
                    if self.save_edit(cx) || self.edit.is_some_and(|e| e.read_only) {
                        self.edit = None;
                        self.view = View::Agenda;
                    }
                    return Reply::Redraw;
                }
                Event::Char(_) | Event::Delete | Event::Done | Event::Suggestion(_) => {
                    if let Some(ed) = self.edit.as_mut() {
                        // The More page's note and categories.
                        if matches!(ed.typing, Some(EditText::Note | EditText::Cats)) {
                            let note = ed.typing == Some(EditText::Note);
                            let (buf, n): (&mut [u8], &mut usize) = if note {
                                ed.note_changed = true;
                                (&mut ed.note, &mut ed.note_n)
                            } else {
                                ed.cats_changed = true;
                                (&mut ed.cats, &mut ed.cats_n)
                            };
                            match e {
                                Event::Char(c) => {
                                    let c = if c == '\r' { '\n' } else { c };
                                    rp_app::words::put(buf, n, c);
                                }
                                // A suggested category in place of the part
                                // being typed, the line ready for the next.
                                Event::Suggestion(k)
                                    if !note && usize::from(k) < self.n_cat_sugg =>
                                {
                                    let name = self.cat_sugg[usize::from(k)];
                                    let cut = buf[..*n]
                                        .iter()
                                        .rposition(|&b| b == b',')
                                        .map_or(0, |p| p + 1);
                                    *n = cut;
                                    for &b in if cut > 0 { &b" "[..] } else { b"" }
                                        .iter()
                                        .chain(name.get())
                                        .chain(b", ")
                                    {
                                        if *n < buf.len() {
                                            buf[*n] = b;
                                            *n += 1;
                                        }
                                    }
                                }
                                Event::Delete => rp_app::words::rub(buf, n),
                                Event::Done => ed.typing = None,
                                _ => {}
                            }
                            return Reply::Redraw;
                        }
                        let (buf, n): (&mut [u8; 64], &mut usize) = match ed.typing {
                            Some(EditText::Title) => (&mut ed.title, &mut ed.title_n),
                            Some(EditText::Place) => (&mut ed.place, &mut ed.place_n),
                            _ => return Reply::Nothing,
                        };
                        match e {
                            Event::Char(c) => {
                                rp_app::words::put(buf, n, c);
                            }
                            Event::Delete => rp_app::words::rub(buf, n),
                            Event::Done => ed.typing = None,
                            // A suggested place: street and city in Where.
                            Event::Suggestion(k)
                                if ed.typing == Some(EditText::Place)
                                    && usize::from(k) < self.n_places =>
                            {
                                let (st, ci) = self.places[usize::from(k)];
                                let mut t = Buf::<64>::new();
                                t.s(st.get());
                                if !ci.get().is_empty() {
                                    t.s(b", ").s(ci.get());
                                }
                                buf[..t.get().len()].copy_from_slice(t.get());
                                *n = t.get().len();
                                self.n_places = 0;
                                self.place_asked = Text::of(&buf[..*n]);
                            }
                            _ => {}
                        }
                    }
                    return Reply::Redraw;
                }
                _ => return Reply::Nothing,
            }
        }
        if self.view == View::New
            && let Event::PenUp { x: _, y } = e
            && (322..366).contains(&y)
        {
            self.open_edit(cx, None);
            return Reply::Redraw;
        }
        // Whatever was drawn where the pen lifted (the tabs, the days, the
        // appointments in every view).
        if let Event::PenUp { x, y } = e
            && TABS.contains(&self.view)
            && let Some(h) = self.hits.at(x, y)
        {
            match h {
                Hit::View(v) => return self.go(v, cx),
                // The chosen day tapped again in the month zooms into it
                // (calendar-rule0.md "The design": Month).
                Hit::Day(d) if self.view == View::Month && d == self.day => {
                    return self.go(View::Day, cx);
                }
                Hit::Day(d) => self.day = d,
                Hit::OpenDay(d) => {
                    self.day = d;
                    return self.go(View::Day, cx);
                }
                Hit::Appt(id, day) => self.open_on(cx, id, day),
                Hit::New => {
                    self.under = self.view;
                    self.view = View::New;
                }
                Hit::Year => {
                    self.view = View::Year;
                    self.focus.clear();
                    return Reply::Redraw;
                }
                Hit::Find => {
                    self.view = View::Find;
                    self.find_typing = true;
                    self.find_scroll = rp_app::scroll::List::new();
                    self.focus.clear();
                }
            }
            return Reply::Redraw;
        }
        // The D-pad (R203) reaches everything a stylus can tap in a view.
        // Windows Mobile's Calendar: left and right change the day, up
        // and down move among the day's appointments, the centre opens
        // one; its views are in a menu. Ours keeps those and adds the
        // rest: up and down walk the screen's targets (appointments, the
        // days of a week or a month, New), the nearest one the arrow
        // points at; up from nothing goes to the views' tabs, where left
        // and right choose the view; a tab or a day is chosen as the
        // focus lands on it; the centre taps the target (with none on the
        // board, it opens what is next).
        if self.view == View::Year {
            return self.year_event(e, cx);
        }
        // The Calendar button, pressed in Calendar, steps through the
        // views (Windows Mobile's does; ours from any of its screens):
        // Month to the year, as Windows Mobile's went on to Year.
        if e == Event::Key(Key::App) && self.view == View::Month {
            self.view = View::Year;
            self.focus.clear();
            return Reply::Redraw;
        }
        if e == Event::Key(Key::App) {
            did::did(did::b(22));
            let i = TABS.iter().position(|v| *v == self.view);
            return self.go(TABS[i.map_or(0, |i| (i + 1) % TABS.len())], cx);
        }
        if self.view == View::Find {
            // The matches follow the stylus (R475).
            if self.find_scroll.event(e, Self::matches_view(), cx.ms)
                == rp_app::scroll::Answer::Moved
            {
                return if self.find_scroll.moving() {
                    Reply::Animate
                } else {
                    Reply::Redraw
                };
            }
            match e {
                Event::Char(c) => {
                    rp_app::words::put(&mut self.find, &mut self.find_n, c);
                    self.find_scroll = rp_app::scroll::List::new();
                    return Reply::Redraw;
                }
                Event::Delete => {
                    rp_app::words::rub(&self.find, &mut self.find_n);
                    self.find_scroll = rp_app::scroll::List::new();
                    return Reply::Redraw;
                }
                Event::Done => {
                    self.find_typing = false;
                    if let Some(d) = self.goto_day {
                        return self.go_to_day(d);
                    }
                    return Reply::Redraw;
                }
                Event::Key(Key::SoftRight) => {
                    self.find_typing = !self.find_typing;
                    return Reply::Redraw;
                }
                Event::Key(Key::SoftLeft) => {
                    self.view = View::Agenda;
                    self.find_typing = false;
                    self.focus.clear();
                    return Reply::Redraw;
                }
                Event::PenUp { x, y } => {
                    if let Some(d) = self.goto_day
                        && GO_KEY.contains_point(x, y)
                    {
                        return self.go_to_day(d);
                    }
                    if FIND_FIELD.contains_point(x, y) {
                        self.find_typing = true;
                        return Reply::Redraw;
                    }
                    let hit = self.find_rows[..self.n_find]
                        .iter()
                        .find(|(r, _)| {
                            r.contains_point(x, y) && Self::matches_view().contains_point(x, y)
                        })
                        .map(|t| t.1);
                    if let Some(id) = hit {
                        did::did(did::b(18));
                        self.find_typing = false;
                        self.open_edit(cx, Some(id));
                        return Reply::Redraw;
                    }
                    return Reply::Nothing;
                }
                // The arrows walk the field and the matches a row at a
                // time, the list bringing each in (R475).
                Event::Key(k @ (Key::Up | Key::Down)) => {
                    if let Some(r) = self.focus.rect()
                        && let Some(j) = self.find_rows[..self.n_find].iter().position(|t| t.0 == r)
                    {
                        let at = self.find_k[j];
                        let to = if k == Key::Down {
                            Some(at + 1).filter(|&t| t < self.find_total)
                        } else {
                            at.checked_sub(1)
                        };
                        if let Some(to) = to {
                            let v = Self::matches_view();
                            self.find_scroll
                                .show(i32::from(to) * 50, 46, i32::from(v.h));
                            let y = i32::from(v.y) - self.find_scroll.offset() + i32::from(to) * 50;
                            self.focus
                                .set(Rect::new(MARGIN, y.max(0) as u16, WIDE, 46).intersect(&v));
                            return Reply::Redraw;
                        }
                        if k == Key::Down {
                            return Reply::Nothing;
                        }
                    }
                    let mut focus = self.focus;
                    let moved = focus.step(k, self.targets());
                    self.focus = focus;
                    return if moved { Reply::Redraw } else { Reply::Nothing };
                }
                Event::Key(Key::Enter) => {
                    return match self.focus.point() {
                        Some((x, y)) => self.event(Event::PenUp { x, y }, cx),
                        None => Reply::Nothing,
                    };
                }
                _ => return Reply::Nothing,
            }
        }
        let tabs = TABS.contains(&self.view);
        let walked = tabs || matches!(self.view, View::Calendars | View::New);
        if let Event::Key(k @ (Key::Up | Key::Down | Key::Left | Key::Right)) = e
            && walked
        {
            let fresh = self.focus.point().is_none();
            // (The calendars' list and the quick-add sheet have no days
            // to step: every arrow walks their targets.)
            let sideways = tabs && matches!(k, Key::Left | Key::Right);
            if tabs && fresh && k == Key::Up {
                let i = TABS.iter().position(|v| *v == self.view).unwrap_or(0);
                self.focus.set(kit::foot_tab(TABS.len(), i));
                return Reply::Redraw;
            }
            // Month's list of the day a row at a time, brought in (R475).
            if self.view == View::Month
                && matches!(k, Key::Up | Key::Down)
                && let Some(r) = self.focus.rect()
                && r.x == MARGIN
                && r.w == WIDE
                && !r.intersect(&self.month_view).is_empty()
            {
                let v = self.month_view;
                let off = self.month_scroll.offset();
                // The row's place in the list (its rect may be cut at the top).
                let bottom = i32::from(r.y) + i32::from(r.h);
                let j = ((bottom - 38 - i32::from(v.y) + off + 21).max(0) / 42) as usize;
                let to = if k == Key::Down {
                    j + 1
                } else {
                    j.wrapping_sub(1)
                };
                if to < self.month_n {
                    self.month_scroll.show(to as i32 * 42, 38, i32::from(v.h));
                    let y = i32::from(v.y) - self.month_scroll.offset() + to as i32 * 42;
                    let row = Rect::new(MARGIN, y.max(0) as u16, WIDE, 38).intersect(&v);
                    self.focus.set(row);
                    return Reply::Redraw;
                }
            }
            if self.view == View::Calendars
                && matches!(k, Key::Up | Key::Down)
                && let Some(r) = self.focus.rect()
                && let Some(i) = self.cal_rows[..self.n_cal_rows]
                    .iter()
                    .position(|c| c.0 == r)
            {
                // Rows are skipped only above the screen: row i is
                // calendar i plus those.
                let j = i + (self.n_cals - self.n_cal_rows);
                let to = if k == Key::Down {
                    j + 1
                } else {
                    j.wrapping_sub(1)
                };
                if to < self.n_cals {
                    // The next calendar, the list brought to it.
                    self.cal_scroll
                        .show(to as i32 * 56, 52, i32::from(self.cal_view.h));
                    let y = i32::from(self.cal_view.y) - self.cal_scroll.offset() + to as i32 * 56;
                    self.focus.set(Rect::new(MARGIN, y as u16, WIDE, 52));
                    return Reply::Redraw;
                }
            }
            if !(fresh && sideways) {
                let mut focus = self.focus;
                let moved = focus.step(k, self.targets());
                self.focus = focus;
                if moved
                    && self.view == View::Calendars
                    && let Some(r) = self.focus.rect()
                    && self.cal_rows[..self.n_cal_rows].iter().any(|c| c.0 == r)
                {
                    let d = self.cal_scroll.reveal(r, self.cal_view);
                    if d != 0 {
                        self.focus
                            .set(Rect::new(r.x, (i32::from(r.y) - d) as u16, r.w, r.h));
                    }
                }
                if moved {
                    match self.focus.point().and_then(|(x, y)| self.hits.at(x, y)) {
                        Some(Hit::View(v)) => {
                            let focus = self.focus;
                            let r = self.go(v, cx);
                            self.focus = focus;
                            return r;
                        }
                        Some(Hit::Day(d)) => self.day = d,
                        _ => {}
                    }
                    return Reply::Redraw;
                }
                if !sideways {
                    return Reply::Nothing;
                }
                // Nothing that way: the day before or after (below).
                self.focus.clear();
            }
        }
        if e == Event::Key(Key::Enter)
            && walked
            && let Some(r) = self.focus.rect()
            && self.targets().any(|t| t == r)
            && let Some((x, y)) = self.focus.point()
        {
            return self.event(Event::PenUp { x, y }, cx);
        }
        if e == Event::Key(Key::Enter) && self.view == View::Home {
            let (list, n) = self.on(self.day);
            let next = list[..n].iter().find(|a| {
                !a.task && a.len != 0 && (self.day != cx.now.day || a.start + a.len > cx.now.minute)
            });
            if let Some(a) = next {
                self.open_on(cx, a.id, a.day);
                return Reply::Redraw;
            }
        }
        if let Event::PenUp { x, y } = e
            && matches!(self.view, View::Agenda)
            && let Some(&(_, id, task, day)) = self.rows_at[..self.n_rows]
                .iter()
                .find(|(r, ..)| r.contains_point(x, y))
            && !task
        {
            self.open_on(cx, id, day);
            return Reply::Redraw;
        }
        match e {
            Event::PenUp { x, y }
                if self.view == View::Calendars
                    && self.cal_view.contains_point(x, y)
                    && self.cal_rows[..self.n_cal_rows]
                        .iter()
                        .any(|(r, _)| r.contains_point(x, y)) =>
            {
                if let Some(&(_, id)) = self.cal_rows[..self.n_cal_rows]
                    .iter()
                    .find(|(r, _)| r.contains_point(x, y))
                {
                    self.toggle_hidden(cx, id);
                }
                return Reply::Redraw;
            }
            Event::PenUp { x, y }
                if self.view == View::Calendars
                    && self.cal_view.contains_point(x, y)
                    && let Some(k) = self.cat_chips[..self.n_cat_chips]
                        .iter()
                        .position(|(r, _)| r.contains_point(x, y)) =>
            {
                self.toggle_only(k);
                return Reply::Redraw;
            }
            Event::PenUp { x, y } if self.view == View::Calendars && self.files_tap(x, y) => {
                self.focus.clear();
                return Reply::Redraw;
            }
            Event::PenUp { x, y }
                if self.view == View::Calendars && GET_KEY.contains_point(x, y) =>
            {
                self.want_list = true;
                self.status = b"Asking your PC for its calendars...";
                return Reply::Redraw;
            }
            Event::Key(Key::SoftLeft) if self.view == View::Calendars => {
                self.view = View::Agenda;
                return Reply::Redraw;
            }
            Event::PenUp { x, y }
                if TABS.contains(&self.view) && menu::MORE.contains_point(x, y) =>
            {
                self.menu.open();
                return Reply::Redraw;
            }
            _ => {}
        }
        match e {
            Event::Key(Key::SoftLeft) => {
                if self.view == View::New {
                    self.view = self.under;
                    Reply::Redraw
                } else {
                    // Back on the app's main screen: minimized (R867)
                    Reply::Close
                }
            }
            Event::Key(Key::SoftRight) | Event::Done if self.view == View::New => {
                if self.add_typed(cx) {
                    self.view = self.under;
                }
                Reply::Redraw
            }
            Event::Key(Key::SoftRight) => {
                self.under = self.view;
                self.view = View::New;
                Reply::Redraw
            }
            Event::Char(c) if self.view == View::New => {
                rp_app::words::put(&mut self.line, &mut self.line_n, c);
                Reply::Redraw
            }
            Event::Delete if self.view == View::New && self.line_n > 0 => {
                rp_app::words::rub(&self.line, &mut self.line_n);
                Reply::Redraw
            }
            Event::Key(Key::Left) if tabs => self.step_day(-1, cx),
            Event::Key(Key::Right) if tabs => self.step_day(1, cx),
            _ => Reply::Nothing,
        }
    }

    fn keyboard(&self) -> Option<Field> {
        match (self.view, self.edit.and_then(|e| e.typing)) {
            (View::New, _) => Some(Field::Line),
            (View::Find, _) if self.find_typing => Some(Field::Line),
            (View::Zones, _) if self.io.typing => Some(Field::Line),
            (View::Edit, Some(EditText::Title)) => Some(Field::Name),
            (View::Edit, Some(EditText::Place)) => Some(Field::Address),
            (View::Edit, Some(EditText::Note)) => Some(Field::Sentence),
            (View::Edit, Some(EditText::Cats)) => Some(Field::Name),
            _ => None,
        }
    }

    fn suggestions(&self) -> [&[u8]; 3] {
        let st = |k: usize| {
            if k < self.n_places {
                self.places[k].0.get()
            } else {
                &b""[..]
            }
        };
        let ca = |k: usize| {
            if k < self.n_cat_sugg {
                self.cat_sugg[k].get()
            } else {
                &b""[..]
            }
        };
        match self.edit.and_then(|e| e.typing) {
            Some(EditText::Place) => [st(0), st(1), st(2)],
            Some(EditText::Cats) => [ca(0), ca(1), ca(2)],
            _ => [&[], &[], &[]],
        }
    }

    /// The online calendars: the PC's list first, then each link in turn;
    /// Where's address suggestions as it is typed.
    fn net_ask(&mut self) -> Option<rp_app::NetAsk> {
        if let Some(a) = self.files_net_ask() {
            return Some(a);
        }
        if let Some(e) = self.edit
            && e.typing == Some(EditText::Place)
            && e.place_n >= 3
            && self.place_asked.get() != &e.place[..e.place_n]
        {
            self.place_asked = Text::of(&e.place[..e.place_n]);
            self.asked = Asked::Place;
            return Some(rp_app::NetAsk {
                what: b"ADDR",
                arg: rp_app::Text::of(&e.place[..e.place_n]),
            });
        }
        if self.want_list {
            self.want_list = false;
            self.asked = Asked::List;
            return Some(rp_app::NetAsk {
                what: b"ICALS",
                arg: rp_app::Text::EMPTY,
            });
        }
        if self.n_queue > 0 {
            self.n_queue -= 1;
            let n = self.queue[self.n_queue];
            self.asked = Asked::Link(n);
            let digits = [b'0' + n / 10, b'0' + n % 10];
            let arg = if n > 9 { &digits[..] } else { &digits[1..] };
            return Some(rp_app::NetAsk {
                what: b"ICAL",
                arg: rp_app::Text::of(arg),
            });
        }
        None
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        if self.files_asking() {
            return self.files_answer(ok, body, cx);
        }
        let asked = core::mem::replace(&mut self.asked, Asked::Nothing);
        if asked == Asked::Place {
            let mut found = [rp_pim::net::Place::EMPTY; 3];
            let n = if ok {
                rp_pim::net::photon(body, &mut found)
            } else {
                0
            };
            for (slot, p) in self.places.iter_mut().zip(&found[..n]) {
                *slot = (Text::of(p.street.get()), Text::of(p.city.get()));
            }
            self.n_places = n;
            return Reply::Redraw;
        }
        if !ok {
            self.status = b"No connection (the dock carries it)";
            self.n_queue = 0;
            return Reply::Redraw;
        }
        match asked {
            Asked::List => self.take_list(body, cx),
            Asked::Link(n) => self.take_link(n, body, cx),
            Asked::Nothing | Asked::Place => {}
        }
        Reply::Redraw
    }

    fn card_ask(&mut self) -> Option<rp_app::NetAsk> {
        self.files_card_ask()
    }

    fn net_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        self.files_body(at, out, cx)
    }
}

impl Calendar {
    /// Everything on the view a stylus can tap, for the D-pad: what was
    /// drawn (`hits`), Agenda's task rows (ticked by a tap) and the
    /// Calendars key; in the calendars' list its rows and the key that
    /// asks the PC; on the quick-add sheet its way to the full editor.
    /// The search's matches' window (under the field, to the content's
    /// foot).
    const fn matches_view() -> Rect {
        let top = FIND_FIELD.y + FIND_FIELD.h + 8;
        Rect::new(0, top, W, BOTTOM - top)
    }

    fn targets(&self) -> impl Iterator<Item = Rect> + '_ {
        use core::iter::once;
        let view = self.view;
        let tabs = TABS.contains(&view);
        let tasks = self.rows_at[..self.n_rows]
            .iter()
            .filter(move |r| r.2 && view == View::Agenda)
            .map(|r| r.0);
        let key = once(menu::MORE).filter(move |_| tabs);
        let cal_view = self.cal_view;
        let cals = self.cal_rows[..self.n_cal_rows]
            .iter()
            .map(|r| r.0)
            .chain(self.cat_chips[..self.n_cat_chips].iter().map(|c| c.0))
            .filter(move |r| !r.intersect(&cal_view).is_empty())
            .chain([files::ZONE_ROW, files::IMPORT_KEY, files::EXPORT_KEY])
            .chain(once(GET_KEY))
            .filter(move |_| view == View::Calendars);
        let io = self.io.targets(view);
        let new = once(Rect::new(MARGIN, 322, WIDE, 44)).filter(move |_| view == View::New);
        let year = (0..12u16)
            .map(year_tile)
            .filter(move |_| view == View::Year);
        let found = once(FIND_FIELD)
            .chain(once(GO_KEY).filter(|_| self.goto_day.is_some()))
            .chain(self.find_rows[..self.n_find].iter().map(|r| r.0))
            .filter(move |_| view == View::Find);
        self.hits
            .rects()
            .filter(move |_| tabs)
            .chain(tasks)
            .chain(key)
            .chain(cals)
            .chain(new)
            .chain(year)
            .chain(found)
            .chain(io)
    }

    /// The search's Go key: that day in Day, the line cleared.
    fn go_to_day(&mut self, d: i32) -> Reply {
        did::did(did::w(8));
        self.day = d;
        self.view = View::Day;
        self.find_typing = false;
        self.find_n = 0;
        self.goto_day = None;
        self.focus.clear();
        self.seen = None;
        Reply::Redraw
    }

    /// The search (Windows Mobile's Calendar has none; a phone's lists
    /// matches by day): every appointment kept whose title or place holds
    /// what is typed, soonest first, read from the store's records (not
    /// from the window of days the views hold), the match in the system
    /// accent; a row opens its appointment.
    #[inline(never)]
    fn find_view(&mut self, f: &mut Frame, cx: &Ctx) {
        self.n_find = 0;
        kit::large_title(
            f,
            cx,
            36,
            b"Search",
            kit::tagline(b"Every appointment kept, or a date to go to"),
            tint::CALENDAR,
        );
        kit::panel(f, cx, FIND_FIELD);
        let q = &self.find[..self.find_n];
        // A line that is all date words (dec 25, tomorrow): a key to go
        // there, beside the matches of the words as a title.
        let mut title = [0u8; rp_pim::quick::TITLE_MAX];
        let (said, tn) = rp_pim::quick::parse(q, cx.now.day, cx.us, &mut title);
        self.goto_day = said.day.filter(|_| tn == 0 && !q.is_empty());
        if let Some(d) = self.goto_day {
            kit::key(f, cx, GO_KEY, kit::KeyState::Rest);
            let mut w = Buf::<32>::new();
            w.s(b"Go to ")
                .s(date::WEEKDAYS[usize::from(date::weekday(d))].as_bytes())
                .s(b" ")
                .date(d, cx.us);
            kit::centred(f, GO_KEY, GO_KEY.y + 21, cx.fonts.label, TEXT, w.get());
        }
        let (ui, label) = (cx.fonts.ui, cx.fonts.label);
        let at = |hay: &[u8]| rp_app::words::find(hay, q);
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return;
        };
        let Some(store) = guard.as_ref() else { return };
        // The matches' starts and ids, soonest first (kept in order as
        // they come: the store gives none).
        let mut found = [(0u32, 0u32); MAX];
        let mut n = 0;
        if !q.is_empty() {
            for r in store.all(Kind::Appointment) {
                if at(r.text(tag::TITLE)).is_none() && at(r.text(tag::PLACE)).is_none() {
                    continue;
                }
                let key = (r.num(tag::START).unwrap_or(0), r.id);
                let to = found[..n].iter().position(|k| *k > key).unwrap_or(n);
                if n < MAX {
                    found.copy_within(to..n, to + 1);
                    found[to] = key;
                    n += 1;
                }
            }
        }
        self.find_total = n as u16;
        // The matches, a list under the field the stylus drags and the
        // D-pad walks a row at a time (R475, 2026-12-03: every screen by
        // D-pad and stylus; they were pages turned by the D-pad).
        let view = Self::matches_view();
        self.find_scroll.fit((n * 50) as u16, view.h);
        let base = i32::from(view.y) - self.find_scroll.offset();
        let outer = self.find_scroll.window(f, view);
        for (k, &(start, id)) in found[..n].iter().enumerate() {
            let y = base + k as i32 * 50;
            if y < 0 || !self.find_scroll.shows(view, y, 46) || self.n_find >= self.find_rows.len()
            {
                continue;
            }
            let Some(r) = store.get(id) else { continue };
            let row = Rect::new(MARGIN, y as u16, WIDE, 46);
            kit::panel(f, cx, row);
            let d = date::date_of(date::day_of(start));
            let mut when = Buf::<24>::new();
            when.date(date::day_of(start), cx.us)
                .s(b", ")
                .num(d.year.unsigned_abs());
            kit::text(f, row.x + 14, row.y + 20, label, DIM, when.get());
            if r.num(tag::ALL_DAY) != Some(1) {
                kit::text(
                    f,
                    row.x + 14,
                    row.y + 40,
                    label,
                    DIM,
                    clock((start % date::DAY_MIN) as u16, cx.clock12).get(),
                );
            }
            let (title, place) = (r.text(tag::TITLE), r.text(tag::PLACE));
            let x = row.x + 130;
            for (text, ty, col) in [(title, row.y + 20, TEXT), (place, row.y + 40, DIM)] {
                kit::fitted(f, x, ty, ui, col, text, row.w - 144);
                if let Some(m) = at(text) {
                    let mx = x + ui.width(&text[..m.start]);
                    if mx < x + row.w - 144 {
                        kit::text(f, mx, ty, ui, kit::FOCUS, &text[m]);
                    }
                }
            }
            self.find_rows[self.n_find] = (row.intersect(&view), id);
            self.find_k[self.n_find] = k as u16;
            self.n_find += 1;
        }
        self.find_scroll.close(f, cx, view, outer);
        let mut b = Buf::<24>::new();
        if q.is_empty() {
            b.s(b"Type to search");
        } else if n == 0 {
            b.s(b"Nothing holds that");
        } else {
            b.num(n as u32).s(b" found");
        }
        // the words short of the Go key, or of what was found
        let end = if self.goto_day.is_some() {
            GO_KEY.x
        } else {
            let end = FIND_FIELD.right() - 14;
            kit::right(f, end, FIND_FIELD.y + 24, label, DIM, b.get());
            end - label.width(b.get())
        };
        let mut r = FIND_FIELD;
        r.w = end - r.x;
        let hint = b"A word of its title or place";
        kit::typed(f, cx, r, q, hint, self.find_typing);
    }
}

#[cfg(test)]
mod tests;
