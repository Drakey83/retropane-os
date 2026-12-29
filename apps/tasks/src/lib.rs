//! Tasks, version 2 ([tasks-rule0.md](../../../docs/design/tasks-rule0.md)):
//! an app program ([`rp_app::Program`]).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile 5 had one list, a sort
//! menu and a "!" for priority; Things and Reminders open on smart lists
//! with counts and colour every list. Ours opens on smart tiles (Today,
//! Upcoming, Late, Flagged) over the user's coloured lists with progress,
//! ticks with a round box that fills, flags priority in colour and word,
//! and highlights what the typed line understood.

#![no_std]
#![forbid(unsafe_code)]

use rp_app::did;
use rp_app::kit::{self, DIM, LATE, TEXT, tint};
use rp_app::menu::{self, Menu, Setting};
use rp_app::{Ctx, Event, Field, Frame, Key, MARGIN, Pic, Program, Rect, Reply, Text, W, WIDE};
use rp_pim::date;
use rp_pim::store::{Kind, tag};

mod files;
pub use files::Screen as FilesScreen;

/// The add line under a list's title (public for the emulator's walk of
/// the apps kit's step 11, R400).
pub const ADD_LINE: Rect = Rect::new(MARGIN, kit::CONTENT.y, WIDE, 40);

/// Tasks a view holds.
pub const MAX: usize = 255;
/// The days back the done ones are counted, for the week and the streak.
const PAST: usize = 1024;

/// A list: a name and its colour.
#[derive(Clone, Copy, Debug)]
pub struct List {
    /// Its name.
    pub name: &'static [u8],
    /// Its identity colour.
    pub colour: u32,
}

/// A list as the store holds it.
#[derive(Clone, Copy, Debug)]
struct ListRow {
    id: u32,
    name: Text<24>,
    colour: u32,
}

/// One task.
#[derive(Clone, Copy, Debug)]
pub struct Task {
    /// Its record.
    pub id: u32,
    /// Its title.
    pub title: Text<48>,
    /// Due day (days from 1970), if any.
    pub due: Option<i32>,
    /// Its time that day (minutes from midnight), if it has one: the
    /// shell reminds of it then.
    pub time: Option<u16>,
    /// Priority: 0 none, 1 low, 2 medium, 3 high.
    pub flag: u8,
    /// Which list.
    pub list: u8,
    /// Done.
    pub done: bool,
    /// The day it was done (days from 1970), for the day's progress, the
    /// week's count and the streak.
    pub done_day: Option<i32>,
    /// Subtasks (done, of).
    pub steps: (u8, u8),
    /// It repeats.
    pub repeats: bool,
    /// The day it starts (days from 1970), if any: shown while ahead.
    pub start: Option<i32>,
    /// Private: its title kept to this app (`tag::PRIVATE`).
    pub private: bool,
}

/// The days a repeating task was done (`tag::DONE_LOG`), newest last.
#[derive(Clone, Copy, Debug, Default)]
pub struct Log {
    days: [u16; tag::DONE_LOG_MAX],
    n: u8,
}

impl Log {
    /// Read from the field's bytes.
    #[must_use]
    pub fn of(b: &[u8]) -> Self {
        let mut l = Self::default();
        for c in b.as_chunks::<2>().0.iter().take(tag::DONE_LOG_MAX) {
            l.days[usize::from(l.n)] = u16::from_le_bytes(*c);
            l.n += 1;
        }
        l
    }

    /// Whether it was done on `day`.
    #[must_use]
    pub fn has(&self, day: i32) -> bool {
        self.days[..usize::from(self.n)]
            .iter()
            .any(|&d| i32::from(d) == day)
    }

    /// With `day` added (the oldest dropped when full), as the field's
    /// bytes and their length.
    #[must_use]
    pub fn with(&self, day: i32) -> ([u8; 2 * tag::DONE_LOG_MAX], usize) {
        let mut out = [0u8; 2 * tag::DONE_LOG_MAX];
        let kept = &self.days[..usize::from(self.n)];
        let kept = &kept[kept.len().saturating_sub(tag::DONE_LOG_MAX - 1)..];
        let mut k = 0;
        for &d in kept.iter().chain(&[day.clamp(0, 0xFFFF) as u16]) {
            out[k..k + 2].copy_from_slice(&d.to_le_bytes());
            k += 2;
        }
        (out, k)
    }
}

/// The views.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    /// The smart tiles and the lists.
    Home,
    /// One list (index), or Today when none.
    List(Option<u8>),
    /// The lists themselves: made, renamed, recoloured, deleted.
    Lists,
}

/// Tasks' settings (R412's one page; R411's ring and sound for a task's
/// time).
const SETTINGS: [Setting; 4] = [
    Setting {
        section: b"A TASK'S TIME",
        word: b"Rings",
        options: &menu::RING_OPTIONS,
        tone: false,
    },
    Setting {
        section: b"A TASK'S TIME",
        word: b"Sound",
        options: &menu::TONE_NAMES,
        tone: true,
    },
    // Windows Mobile's "Set reminders for new items" rang every new task
    // at one fixed hour, a reminder already past included; ours picks the
    // hour and skips one that would ring at once (a task added at 3 PM
    // for today keeps no 9 AM reminder). Words, not "9:00 AM", so it reads
    // the same in a 12- or 24-hour country.
    Setting {
        section: b"NEW TASKS",
        word: b"Remind",
        options: &REMIND_NEW,
        tone: false,
    },
    // Windows Mobile sorted by status, priority, subject, start or due;
    // status is ours already (done ones after the open, folded away).
    Setting {
        section: b"THE LISTS",
        word: b"Sort",
        options: &SORTS,
        tone: false,
    },
];
/// A new task's reminder on its day ([`SETTINGS`]' third), and its
/// minute from midnight.
const REMIND_NEW: [&[u8]; 5] = [
    b"Never",
    b"At 8 in the morning",
    b"At 9 in the morning",
    b"At noon",
    b"At 5 in the evening",
];
const REMIND_MINUTE: [u16; 5] = [0, 8 * 60, 9 * 60, 12 * 60, 17 * 60];
/// The lists' orders ([`SETTINGS`]' fourth).
const SORTS: [&[u8]; 4] = [
    b"Due, then priority",
    b"Priority, then due",
    b"Name",
    b"Start date",
];
/// The opened task's start chips: none, today, tomorrow, a week on.
const STARTS: [&[u8]; 4] = [b"None", b"Today", b"Tomorrow", b"In a week"];
/// A note's most bytes (the organizer's `Todo::note`).
pub const NOTE_MAX: usize = 256;
/// The three-dot menu's actions (R412), before Settings and About.
const ACTIONS: [menu::Action; 4] = [
    menu::Action::new(b"Lists", b"make, rename, recolor"),
    menu::Action::new(b"Find", b"across every list"),
    menu::Action::new(b"Import tasks", b".ics from the card or your PC"),
    menu::Action::new(b"Export every task", b"to the card or your PC"),
];

/// The Tasks program.
pub struct Tasks {
    /// The card's and the PC's files (R506), its screen when one shows,
    /// the export under way and the to-do it reads each task into.
    files: rp_app::files::Files,
    files_screen: Option<files::Screen>,
    export: Option<files::Export>,
    work: rp_pim::todo::Todo,
    lists: [ListRow; 8],
    /// What the last DONE added, for the run log ([`Program::log`]).
    said: &'static str,
    n_lists: usize,
    /// The open ones, then the newest done, and how many done ones there
    /// was no room for.
    tasks: [Option<Task>; MAX],
    n_old: u32,
    /// The day counted from, how many were done on it and each of the six
    /// before, and a bit for each day back something was done.
    done_from: i32,
    done_week: [u16; 7],
    done_days: [u32; PAST / 32],
    /// The store's change count the lists and tasks were copied at.
    seen: Option<u32>,
    /// Where each open task's round box was drawn, to tick it by a tap.
    boxes: [(Rect, u32); 12],
    n_boxes: usize,
    /// The add line is being typed.
    typing: bool,
    /// The rows on screen (for swipes), where the pen went down, the row
    /// whose actions a left swipe showed and their keys, and a tick in
    /// motion (the task and its frame).
    rows_at: [(Rect, u32); 12],
    n_rows: usize,
    press: Option<(u16, u32)>,
    revealed: Option<u32>,
    actions: [Rect; 3],
    /// The time row of the task whose actions show (a touch sets its
    /// time), and the pad setting a task's time, if it is up.
    time_keys: [Rect; 2],
    /// The alert picker (R411) for this task, and where its parts are.
    alert_pick: Option<u32>,
    pick_at: menu::AlertRects,
    pad: Option<(u32, rp_app::timepad::TimePad)>,
    /// R402: the REPEAT row of the open task, the repeat sheet up for a
    /// task (and the D-pad's row in it), its rows as drawn, and the task a
    /// typed "every ..." line sets the repeat of (the sheet's Typed...).
    repeat_key: Rect,
    /// The open task's start chips, its note row, its private switch and
    /// its copy key.
    start_row: Rect,
    note_key: Rect,
    private_key: Rect,
    copy_key: Rect,
    /// The note being written (the task's, its bytes, how many).
    note_for: Option<u32>,
    note: [u8; NOTE_MAX],
    note_n: usize,
    repeat_pick: Option<(u32, u8)>,
    repeat_rows: [Rect; REPEAT_CHOICES],
    repeat_for: Option<u32>,
    ticking: Option<(u32, u8)>,
    view: View,
    line: [u8; 64],
    line_n: usize,
    /// Why the line was not added, shown while it stands as it was typed
    /// (its length then).
    refused: (usize, &'static [u8]),
    ring: [Option<Pic>; 8],
    full: [Option<Pic>; 8],
    painted: bool,
    /// The home's progress ring: its picture, the part filled and the look
    /// it was painted for.
    gauge: Option<(Pic, u16, bool)>,
    /// What a tap on the home hits, as last drawn.
    hits: kit::Hits<Hit, 24>,
    /// The D-pad's place among what is drawn.
    focus: kit::Focus,
    /// The three-dot menu (R412), the Settings or About page shown, the
    /// settings ([`SETTINGS`], read once), their rows, the D-pad's row on
    /// the page, a tone to play.
    menu: Menu,
    page: Option<menu::Pick>,
    prefs: [u8; SETTINGS.len()],
    prefs_read: bool,
    set_rows: [Rect; SETTINGS.len()],
    set_focus: Option<usize>,
    sound: Option<u8>,
    /// A list's page: the list it is of, the first task of it, the pages
    /// before it, the task after its last, how many the list shows;
    /// whether the done ones are shown under the open ones, the row that
    /// says how many are done, and where the stylus went down (a drag up
    /// or down turns the page).
    listed: Option<Option<u8>>,
    first: u8,
    /// A list's kinetic scroll and its window (R414: the kit's one list).
    rows_scroll: rp_app::scroll::List,
    list_view: Rect,
    n_pages: usize,
    next: u8,
    total: u8,
    show_done: bool,
    /// The list shown is the search: every list's tasks, the done ones
    /// too, whose title holds what is typed in the line.
    find: bool,
    done_row: Option<Rect>,
    down_y: Option<u16>,
    /// The lists' screen: the list being renamed (the line holds its
    /// name), the one Delete was pressed on once, and its keys on screen
    /// (the list and what the key does: 0 open, 1 colour, 2 name, 3
    /// delete).
    renaming: Option<u8>,
    ask_delete: Option<u8>,
    list_keys: [(Rect, u8, u8); 32],
    n_keys: usize,
    /// The steps of the task whose actions show, on screen: each one's
    /// record and whether it is done.
    steps_at: [(Rect, u32, bool); 6],
    n_steps: usize,
}

/// What a stylus tap on the home hits (design-language.md version 3:
/// everything drawn answers the stylus; the version 2 home answered none).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    /// The three-dot key (R412: the menu takes its taps first).
    More,
    /// The lists' own screen opened.
    Lists,
    /// A list opened (`None`: Today).
    List(Option<u8>),
    /// A task ticked.
    Tick(u32),
    /// A task opened in Today's list: its actions, time and steps.
    Open(u32),
}

/// The views along the foot (R469): today's home and the lists. A
/// search across every list is the menu's Find.
const TABS: [&[u8]; 2] = [b"Today", b"Lists"];

/// Whether `hay` holds `needle`, accents and capitals the same (an empty
/// one: always).
fn holds(hay: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || rp_app::words::find(hay, needle).is_some()
}

/// The repeat sheet's rows (R402, tasks-rule0.md): Never, every day, every
/// weekday, each week on the task's day, each month on its date, each year
/// on its date, and Typed... for any phrase the add line reads.
const REPEAT_CHOICES: usize = 7;

/// The rule of the repeat sheet's row `k` for a task due on `day` (`None`:
/// Never, or Typed..., which the line answers).
fn repeat_choice(k: usize) -> Option<rp_pim::repeat::Rule> {
    use rp_pim::repeat::{Every, Rule};
    let rule = |every, days| Rule {
        every,
        n: 1,
        days,
        until: None,
        after: false,
    };
    match k {
        1 => Some(rule(Every::Day, 0)),
        2 => Some(rule(Every::Week, 0b001_1111)),
        3 => Some(rule(Every::Week, 0)),
        4 => Some(rule(Every::MonthDate, 0)),
        5 => Some(rule(Every::Year, 0)),
        _ => None,
    }
}

/// The repeat sheet's row `k` named from the task's day (`day`, days from
/// 1970): "Every Friday", "Every month on the 4th", "Every year on Dec 4".
fn repeat_name(k: usize, day: i32, out: &mut [u8; 40]) -> usize {
    let mut n = 0;
    let mut put = |b: &[u8], n: &mut usize| {
        for &c in b {
            if *n < out.len() {
                out[*n] = c;
                *n += 1;
            }
        }
    };
    let d = date::date_of(day);
    let mut num = [0u8; 4];
    let digits = |v: u8, num: &mut [u8; 4]| -> usize {
        if v >= 10 {
            num[0] = b'0' + v / 10;
            num[1] = b'0' + v % 10;
            2
        } else {
            num[0] = b'0' + v;
            1
        }
    };
    match k {
        0 => put(b"Never", &mut n),
        1 => put(b"Every day", &mut n),
        2 => put(b"Every weekday", &mut n),
        3 => {
            put(b"Every ", &mut n);
            put(
                DAY_NAMES[usize::from(date::weekday(day))].as_bytes(),
                &mut n,
            );
        }
        4 => {
            put(b"Every month on the ", &mut n);
            let k = digits(d.day, &mut num);
            put(&num[..k], &mut n);
            let th: &[u8] = match (d.day % 10, d.day / 10) {
                (_, 1) => b"th",
                (1, _) => b"st",
                (2, _) => b"nd",
                (3, _) => b"rd",
                _ => b"th",
            };
            put(th, &mut n);
        }
        5 => {
            put(b"Every year on ", &mut n);
            put(date::MONTHS[usize::from(d.month - 1)].as_bytes(), &mut n);
            put(b" ", &mut n);
            let k = digits(d.day, &mut num);
            put(&num[..k], &mut n);
        }
        _ => put(b"Typed...", &mut n),
    }
    n
}

/// The weekdays' whole names, Monday first.
const DAY_NAMES: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

const FLAGS: [u32; 4] = [0, kit::IDENTITY[4], kit::AMBER, LATE];

/// `m` minutes from midnight in the clock chosen: "3:05 PM" or "15:05"
/// (R383: the one writer every app shares).
fn clock(m: u16, clock12: bool, out: &mut [u8; 8]) -> usize {
    let t = rp_app::clock::time(m, clock12);
    let n = t.get().len();
    out[..n].copy_from_slice(t.get());
    n
}

fn num(out: &mut [u8], v: u32) -> usize {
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
    let n = d.len() - i;
    out[..n].copy_from_slice(&d[i..]);
    n
}

/// The lists a new Tasks starts with, as rows.
fn first_rows(lists: &'static [List]) -> [ListRow; 8] {
    let mut rows = [ListRow {
        id: 0,
        name: Text::EMPTY,
        colour: kit::IDENTITY[4],
    }; 8];
    for (r, l) in rows.iter_mut().zip(lists) {
        r.name = Text::of(l.name);
        r.colour = l.colour;
    }
    rows
}

/// Every field's start, made as a value or straight into a slot
/// (`rp_hal_mem::in_place!`, the stack rule: the file list is 3.6 KB):
/// one list for [`Tasks::new`] and [`Tasks::new_in`].
macro_rules! tasks_start {
    ($lists:expr, $($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Tasks {
            files: @with |s| rp_app::files::Files::new_in(s, b"ics"),
            files_screen: None,
            export: None,
            work: rp_pim::todo::Todo::new(),
            lists: first_rows($lists),
            said: "",
            n_lists: $lists.len().clamp(1, 8),
            tasks: @each None,
            n_old: 0,
            done_from: 0,
            done_week: [0; 7],
            done_days: [0; PAST / 32],
            seen: None,
            boxes: [(Rect::new(0, 0, 0, 0), 0); 12],
            n_boxes: 0,
            typing: false,
            rows_at: [(Rect::new(0, 0, 0, 0), 0); 12],
            n_rows: 0,
            press: None,
            revealed: None,
            actions: [Rect::new(0, 0, 0, 0); 3],
            time_keys: [Rect::new(0, 0, 0, 0); 2],
            alert_pick: None,
            pick_at: menu::AlertRects {
                when: Rect::new(0, 0, 0, 0),
                when_n: 0,
                rings: Rect::new(0, 0, 0, 0),
                tones: [Rect::new(0, 0, 0, 0); 6],
            },
            pad: None,
            repeat_key: Rect::new(0, 0, 0, 0),
            start_row: Rect::new(0, 0, 0, 0),
            note_key: Rect::new(0, 0, 0, 0),
            private_key: Rect::new(0, 0, 0, 0),
            copy_key: Rect::new(0, 0, 0, 0),
            note_for: None,
            note: [0; NOTE_MAX],
            note_n: 0,
            repeat_pick: None,
            repeat_rows: [Rect::new(0, 0, 0, 0); REPEAT_CHOICES],
            repeat_for: None,
            ticking: None,
            view: View::Home,
            line: [0; 64],
            line_n: 0,
            refused: (0, b""),
            ring: [None; 8],
            full: [None; 8],
            painted: false,
            gauge: None,
            hits: kit::Hits::new(),
            focus: kit::Focus::default(),
            menu: Menu::new(),
            page: None,
            prefs: [0; SETTINGS.len()],
            prefs_read: false,
            set_rows: [Rect::new(0, 0, 0, 0); SETTINGS.len()],
            set_focus: None,
            sound: None,
            listed: None,
            first: 0,
            n_pages: 0,
            rows_scroll: rp_app::scroll::List::new(),
            list_view: Rect::new(0, 0, 0, 0),
            next: 0,
            total: 0,
            show_done: false,
            find: false,
            done_row: None,
            down_y: None,
            renaming: None,
            ask_delete: None,
            list_keys: [(Rect::new(0, 0, 0, 0), 0, 0); 32],
            n_keys: 0,
            steps_at: [(Rect::new(0, 0, 0, 0), 0, false); 6],
            n_steps: 0,
        })
    };
}

/// Why the store did not take a typed task, for the user.
const fn not_added(e: rp_pim::store::Error) -> &'static [u8] {
    match e {
        rp_pim::store::Error::Full => b"Not added: no room, remove some first",
        rp_pim::store::Error::Loading => b"Not added yet: still reading the card",
        _ => b"Not added: try again",
    }
}

impl Tasks {
    /// No tasks yet.
    #[must_use]
    pub fn new(lists: &'static [List]) -> Self {
        tasks_start!(lists, value)
    }

    /// [`Tasks::new`] made in its slot.
    pub fn new_in<'a>(
        slot: &'a mut core::mem::MaybeUninit<Self>,
        lists: &'static [List],
    ) -> &'a mut Self {
        tasks_start!(lists, slot,)
    }

    /// The lists and tasks copied again from the store when its records
    /// changed: a task's steps are counted from the tasks naming it as
    /// their parent.
    fn refresh(&mut self, cx: &Ctx) {
        let Some(cell) = cx.pim else { return };
        let Ok(guard) = cell.try_borrow() else { return };
        let Some(store) = guard.as_ref() else { return };
        if self.seen == Some(store.changes()) && self.done_from == cx.now.day {
            return;
        }
        self.seen = Some(store.changes());
        let mut n = 0;
        for r in store.all(Kind::List) {
            if n < self.lists.len() {
                self.lists[n] = ListRow {
                    id: r.id,
                    name: Text::of(r.text(tag::NAME)),
                    colour: kit::IDENTITY[(r.num(tag::COLOUR).unwrap_or(4) % 8) as usize],
                };
                n += 1;
            }
        }
        if n > 0 {
            self.n_lists = n;
        }
        self.tasks.fill(None);
        self.n_old = 0;
        self.done_from = cx.now.day;
        self.done_week = [0; 7];
        self.done_days = [0; PAST / 32];
        let mut n = 0;
        // The open ones first, whatever has been done over the years; then
        // the done ones, the oldest giving way.
        for want_done in [false, true] {
            for r in store.all(Kind::Task) {
                let done = r.num(tag::DONE).map(|m| (m / 1440) as i32);
                if r.num(tag::PARENT).is_some() || done.is_some() != want_done {
                    continue;
                }
                // A repeating task moves on to its next day when ticked:
                // its log has the days it was done.
                let log = Log::of(r.text(tag::DONE_LOG));
                for d in done
                    .filter(|&d| !log.has(d))
                    .into_iter()
                    .chain(log.days[..usize::from(log.n)].iter().map(|&d| i32::from(d)))
                {
                    let back = usize::try_from(cx.now.day - d).unwrap_or(PAST);
                    if back < PAST {
                        self.done_days[back / 32] |= 1 << (back % 32);
                    }
                    if let Some(w) = self.done_week.get_mut(back) {
                        *w += 1;
                    }
                }
                let k = if n < MAX {
                    n += 1;
                    n - 1
                } else {
                    self.n_old += 1;
                    let old = (0..MAX)
                        .filter(|&k| self.tasks[k].is_some_and(|t| t.done))
                        .min_by_key(|&k| self.tasks[k].and_then(|t| t.done_day));
                    match old {
                        Some(k) if self.tasks[k].and_then(|t| t.done_day) < done => k,
                        _ => continue,
                    }
                };
                let list = r
                    .num(tag::LIST)
                    .and_then(|id| self.lists[..self.n_lists].iter().position(|l| l.id == id))
                    .unwrap_or(0) as u8;
                self.tasks[k] = Some(Task {
                    id: r.id,
                    title: Text::of(r.text(tag::TITLE)),
                    due: r.num(tag::DUE).map(|d| d as i32),
                    time: r.num(tag::REMIND_AT).map(|m| (m % date::DAY_MIN) as u16),
                    flag: r.num(tag::PRIORITY).unwrap_or(0).min(3) as u8,
                    list,
                    done: done.is_some(),
                    done_day: done,
                    steps: (0, 0),
                    repeats: r.num(tag::REPEAT).is_some(),
                    start: r.num(tag::START_DAY).map(|d| d as i32),
                    private: r.num(tag::PRIVATE).is_some(),
                });
            }
        }
        // Their steps, counted in one pass.
        for c in store.all(Kind::Task) {
            if let Some(up) = c.num(tag::PARENT)
                && let Some(t) = self.tasks.iter_mut().flatten().find(|t| t.id == up)
            {
                t.steps.1 = t.steps.1.saturating_add(1);
                if c.num(tag::DONE).is_some() {
                    t.steps.0 = t.steps.0.saturating_add(1);
                }
            }
        }
    }

    /// The typed line kept as a task: the quick parser's date and "!"
    /// priority (`!1` high.. `!3` low, as Todoist writes them; a bare `!`
    /// high), `#list` names a list.
    fn add_typed(&mut self, cx: &Ctx) -> bool {
        // The repeat first ("every mon wed", "every 3 days after done"):
        // its words out of the line before the date words are read, so a
        // weekday in it is a repeat and not a due date.
        let (rest, rest_n, repeat) = Self::take_repeat(&self.line[..self.line_n]);
        // The repeat sheet's Typed...: the line sets that task's repeat.
        if let Some(id) = self.repeat_for.take() {
            self.said = match repeat {
                Some(r) => {
                    self.set_repeat(cx, id, Some(r));
                    "repeat set"
                }
                None => "no repeat read: type every and when",
            };
            self.line_n = 0;
            return repeat.is_some();
        }
        let line = &rest[..rest_n];
        let mut title = [0u8; rp_pim::quick::TITLE_MAX];
        let (mut q, tn) = rp_pim::quick::parse(line, cx.now.day, cx.us, &mut title);
        // Weekly on named days with no date typed: due on the first of
        // them from today.
        if let Some(r) = repeat
            && q.day.is_none()
            && r.every == rp_pim::repeat::Every::Week
            && r.days != 0
        {
            q.day = (cx.now.day..cx.now.day + 7).find(|&d| r.days & (1 << date::weekday(d)) != 0);
        }
        // The title without "#list" and "!n" words the parser left in.
        let mut clean = [0u8; rp_pim::quick::TITLE_MAX];
        let mut cn = 0;
        let mut flag = q.priority.map_or(0u32, |p| if p >= 2 { 3 } else { 1 });
        // The list it is typed in (it went to the first list whatever
        // list was open, unless "#name" said otherwise).
        let open = match self.view {
            View::List(Some(i)) => usize::from(i),
            _ => 0,
        };
        let mut list_id = self.lists[open.min(self.n_lists.saturating_sub(1))].id;
        for w in title[..tn].split(|&b| b == b' ').filter(|w| !w.is_empty()) {
            if let Some(name) = w.strip_prefix(b"#") {
                if let Some(l) = self.lists[..self.n_lists]
                    .iter()
                    .find(|l| l.name.get().eq_ignore_ascii_case(name))
                {
                    list_id = l.id;
                }
                continue;
            }
            if w.len() == 2 && w[0] == b'!' && (b'1'..=b'3').contains(&w[1]) {
                flag = u32::from(b'4' - w[1]);
                continue;
            }
            for &c in w.iter().chain(b" ") {
                if cn < clean.len() {
                    clean[cn] = c;
                    cn += 1;
                }
            }
        }
        let cn = cn.saturating_sub(1);
        if cn == 0 {
            self.said = "nothing added: no title typed";
            return false;
        }
        let n = |v: u32| v.to_le_bytes();
        let (due, fl, li) = (n(q.day.unwrap_or(cx.now.day) as u32), n(flag), n(list_id));
        let due_day = q.day.unwrap_or(cx.now.day);
        let rep = repeat.map(|r| r.pack(due_day).to_le_bytes());
        // A time typed ("3pm", "15:30"): the task's time that day, and
        // when the shell's banner reminds of it.
        let remind = REMIND_MINUTE[usize::from(self.prefs[2]).min(REMIND_MINUTE.len() - 1)];
        let at = q
            .time
            .or_else(|| {
                (remind > 0 && (due_day > cx.now.day || remind > cx.now.minute)).then_some(remind)
            })
            .map(|t| (date::start_of(due_day) + u32::from(t)).to_le_bytes());
        let mut fields: [(u8, &[u8]); 6] = [
            (tag::TITLE, &clean[..cn]),
            (tag::DUE, &due),
            (tag::PRIORITY, &[]),
            (tag::LIST, &[]),
            (tag::REPEAT, &[]),
            (tag::REMIND_AT, &[]),
        ];
        if let Some(a) = &at {
            fields[5].1 = a;
        }
        if let Some(r) = &rep {
            fields[4].1 = r;
        }
        if flag > 0 {
            fields[2].1 = &fl;
        }
        if list_id != 0 {
            fields[3].1 = &li;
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
        // A step of the task whose actions show: its title and its task.
        let parent = self.revealed.map(u32::to_le_bytes);
        let put = match &parent {
            Some(p) => store.put(
                Kind::Task,
                None,
                &[(tag::TITLE, &clean[..cn]), (tag::PARENT, p)],
            ),
            None => store.put(Kind::Task, None, &fields),
        };
        let ok = put.is_ok();
        self.refused = (self.line_n, put.err().map_or(b"", not_added));
        self.said = if ok {
            "added"
        } else {
            "not added: the store refused it (full, or still reading the card)"
        };
        if ok && parent.is_some() {
            did::stored(did::b(7));
        } else if ok {
            for (row, yes) in [
                (did::w(1), true),
                (did::b(3), q.day.is_some() || repeat.is_some() || flag > 0),
                (did::w(2), flag > 0),
                (did::b(6), flag > 0),
                (did::w(3), q.day.is_some()),
                (did::w(5), repeat.is_some()),
                (did::b(8), repeat.is_some()),
                (did::w(6), at.is_some()),
                (did::w(7), at.is_some() && q.time.is_none()),
                (did::w(10), list_id != 0),
            ] {
                if yes {
                    did::stored(row);
                }
            }
        }
        if ok {
            self.seen = None;
            self.line_n = 0;
        }
        ok
    }

    /// A pick in the three-dot menu (R412).
    fn picked(&mut self, p: menu::Pick) -> Reply {
        self.focus.clear();
        match p {
            menu::Pick::Action(0) => {
                self.view = View::Lists;
                self.line_n = 0;
                self.typing = false;
                self.renaming = None;
                self.ask_delete = None;
            }
            menu::Pick::Action(2) => self.open_files(files::Screen::Import),
            menu::Pick::Action(3) => self.open_files(files::Screen::Export),
            menu::Pick::Action(_) => {
                self.find = true;
                self.typing = true;
                self.line_n = 0;
                self.listed = None;
                self.view = View::List(None);
            }
            page => {
                self.page = Some(page);
                self.set_focus = None;
            }
        }
        Reply::Redraw
    }

    /// The Settings and About pages' events: a row's tap steps it (kept at
    /// once), Back to the view under them.
    fn settings_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let n = SETTINGS.len();
        let on_settings = self.page == Some(menu::Pick::Settings);
        let tap = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.page = None;
                return Reply::Redraw;
            }
            Event::PenUp { x, y } if on_settings => Some((x, y)),
            Event::Key(Key::Enter) => self
                .set_focus
                .map(|k| (self.set_rows[k].x + 4, self.set_rows[k].y + 4)),
            Event::Key(Key::Down) if on_settings => {
                self.set_focus = Some(self.set_focus.map_or(0, |k| (k + 1).min(n - 1)));
                return Reply::Redraw;
            }
            Event::Key(Key::Up) if on_settings => {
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
        let _ = menu::save(cx, b"Tasks", &self.prefs);
        Reply::Redraw
    }

    /// The line with its repeat phrase ("every" and the words
    /// [`rp_pim::repeat::phrase`] reads after it) taken out, and the rule.
    fn take_repeat(line: &[u8]) -> ([u8; 64], usize, Option<rp_pim::repeat::Rule>) {
        let cut = Self::repeat_words(line);
        let words = line.split(|&b| b == b' ').filter(|w| !w.is_empty());
        let mut out = [0u8; 64];
        let mut k = 0;
        for (i, w) in words.enumerate() {
            if cut.is_some_and(|(a, b, _)| i >= a && i <= b) {
                continue;
            }
            for &c in w.iter().chain(b" ") {
                if k < out.len() {
                    out[k] = c;
                    k += 1;
                }
            }
        }
        (out, k.saturating_sub(1), cut.map(|(_, _, r)| r))
    }

    /// Where the line's repeat phrase lies: its first and last word (the
    /// "every" and the last word [`rp_pim::repeat::phrase`] took), and the
    /// rule. The add line highlights exactly these words.
    fn repeat_words(line: &[u8]) -> Option<(usize, usize, rp_pim::repeat::Rule)> {
        let mut words: [&[u8]; 16] = [b""; 16];
        let mut n = 0;
        for w in line.split(|&b| b == b' ').filter(|w| !w.is_empty()) {
            if n < words.len() {
                words[n] = w;
                n += 1;
            }
        }
        (0..n).find_map(|i| {
            if !words[i].eq_ignore_ascii_case(b"every") {
                return None;
            }
            rp_pim::repeat::phrase(&words[i + 1..n]).map(|(rule, used)| (i, i + used, rule))
        })
    }

    /// The lists kept in the store, if they were only the ones a new
    /// device shows (no records yet): a list needs its record before it
    /// can be renamed or a task can name it.
    fn ensure_lists(&mut self, cx: &Ctx) {
        if self.lists[..self.n_lists].iter().any(|l| l.id != 0) {
            return;
        }
        if let Some(mut guard) = cx.pim.and_then(|c| c.try_borrow_mut().ok())
            && let Some(store) = guard.as_mut()
        {
            for l in &self.lists[..self.n_lists] {
                let c = kit::IDENTITY
                    .iter()
                    .position(|&x| x == l.colour)
                    .unwrap_or(4) as u32;
                let _ = store.put(
                    Kind::List,
                    None,
                    &[(tag::NAME, l.name.get()), (tag::COLOUR, &c.to_le_bytes())],
                );
            }
        }
        self.seen = None;
        self.refresh(cx);
    }

    /// The line kept on the lists' screen: the new name of the list
    /// being renamed, or a new list (eight at most).
    fn keep_list(&mut self, cx: &Ctx) {
        let renaming = self.renaming.take();
        self.typing = false;
        if self.line_n == 0 {
            return;
        }
        self.ensure_lists(cx);
        let (name, n) = (self.line, self.line_n.min(24));
        if let Some(mut guard) = cx.pim.and_then(|c| c.try_borrow_mut().ok())
            && let Some(store) = guard.as_mut()
        {
            match renaming.and_then(|i| self.lists.get(usize::from(i))) {
                Some(l) => {
                    if store.change(l.id, &[(tag::NAME, &name[..n])]).is_ok() {
                        did::stored(did::b(2));
                    }
                }
                None if self.n_lists < self.lists.len() => {
                    let c = (self.n_lists as u32 % 8).to_le_bytes();
                    let _ = store.put(
                        Kind::List,
                        None,
                        &[(tag::NAME, &name[..n]), (tag::COLOUR, &c)],
                    );
                }
                None => {}
            }
        }
        self.line_n = 0;
        self.seen = None;
    }

    /// A key of the lists' screen pressed on list `i`: 0 opens it, 1
    /// gives it the next colour, 2 renames it, 3 deletes it (asked twice;
    /// its tasks go to another list, and the last list stays).
    fn list_key(&mut self, cx: &Ctx, i: u8, what: u8) {
        if what != 3 {
            self.ask_delete = None;
        }
        match what {
            0 => {
                self.view = View::List(Some(i));
                self.focus.clear();
            }
            2 => {
                let name = self.lists[usize::from(i)].name;
                self.set_line(name.get());
                self.renaming = Some(i);
                self.typing = true;
            }
            3 if self.ask_delete != Some(i) => {
                if self.n_lists > 1 {
                    self.ask_delete = Some(i);
                }
            }
            _ => {
                self.ensure_lists(cx);
                let Some(l) = self.lists.get(usize::from(i)).copied() else {
                    return;
                };
                if let Some(mut guard) = cx.pim.and_then(|c| c.try_borrow_mut().ok())
                    && let Some(store) = guard.as_mut()
                {
                    if what == 1 {
                        let c = kit::IDENTITY
                            .iter()
                            .position(|&x| x == l.colour)
                            .unwrap_or(4);
                        let c = ((c + 1) % 8) as u32;
                        let _ = store.change(l.id, &[(tag::COLOUR, &c.to_le_bytes())]);
                    } else if let Some(to) =
                        self.lists[..self.n_lists].iter().find(|o| o.id != l.id)
                    {
                        // Its tasks first (one at a time: an id list of
                        // them all would be a second copy of the store's).
                        let to = to.id.to_le_bytes();
                        loop {
                            let next = store
                                .all(Kind::Task)
                                .find(|r| r.num(tag::LIST) == Some(l.id))
                                .map(|r| r.id);
                            match next {
                                Some(id) if store.change(id, &[(tag::LIST, &to)]).is_ok() => {}
                                _ => break,
                            }
                        }
                        let _ = store.remove(l.id);
                    }
                }
                self.ask_delete = None;
                self.seen = None;
            }
        }
    }

    /// The lists' own screen (the first version showed four lists a
    /// build gave it and let none be made or named): every list a row,
    /// its name opening it, its keys changing it; the line makes a new
    /// one or renames. Windows Mobile's Tasks has categories in a menu
    /// of a menu; a phone's keeps list editing behind a long press.
    #[inline(never)]
    fn lists_view(&mut self, f: &mut Frame, cx: &Ctx) {
        self.n_keys = 0;
        let (ui, label) = (cx.fonts.ui, cx.fonts.label);
        kit::large_title(
            f,
            cx,
            36,
            b"Lists",
            kit::tagline(b"A name opens its list; the keys change it"),
            tint::TASKS,
        );
        kit::panel(f, cx, ADD_LINE);
        let line = &self.line[..self.line_n];
        {
            let hint: &[u8] = if self.renaming.is_some() {
                b"Its new name"
            } else if self.n_lists == self.lists.len() {
                b"Eight lists at most"
            } else {
                b"+ New list: its name"
            };
            kit::typed(f, cx, ADD_LINE, line, hint, self.typing);
        }
        // Every list a row of one grouped card (R469; eight fit above the
        // foot tabs: 46 px rows).
        const STEP: u16 = 46;
        let top = ADD_LINE.y + ADD_LINE.h + 8;
        if self.n_lists > 0 {
            let card = Rect::new(MARGIN, top, WIDE, self.n_lists as u16 * STEP + 8);
            kit::panel(f, cx, card);
        }
        for i in 0..self.n_lists {
            let l = self.lists[i];
            let r = Rect::new(MARGIN, top + 4 + i as u16 * STEP, WIDE, STEP);
            if i > 0 {
                f.push(rp_app::Cmd::Tint {
                    r: Rect::new(r.x + 24, r.y, r.w - 36, 1),
                    color: kit::alpha(TEXT, 0x28),
                });
            }
            f.push(rp_app::Cmd::Fill {
                r: Rect::new(r.x + 10, r.y + 9, 4, r.h - 18),
                color: l.colour | 0xFF00_0000,
            });
            let left = self
                .tasks
                .iter()
                .flatten()
                .filter(|t| usize::from(t.list) == i && !t.done)
                .count() as u32;
            let keys = r.w - 3 * 76 - 8;
            kit::fitted(f, r.x + 24, r.y + 20, ui, TEXT, l.name.get(), keys - 30);
            let mut b = [0u8; 16];
            let mut bn = num(&mut b, left);
            for &c in b" LEFT" {
                b[bn] = c;
                bn += 1;
            }
            kit::text(f, r.x + 24, r.y + 39, label, DIM, &b[..bn]);
            let mut hit = |r: Rect, what: u8| {
                if self.n_keys < self.list_keys.len() {
                    self.list_keys[self.n_keys] = (r, i as u8, what);
                    self.n_keys += 1;
                }
            };
            hit(Rect::new(r.x, r.y, keys, r.h), 0);
            let asked = self.ask_delete == Some(i as u8);
            let words: [&[u8]; 3] = [b"COLOR", b"NAME", if asked { b"SURE?" } else { b"DELETE" }];
            for (k, w) in words.iter().enumerate() {
                let a = Rect::new(r.x + keys + k as u16 * 76, r.y + 7, 72, r.h - 14);
                // The COLOR key is the list's colour itself, so a press
                // shows (a 4 px bar changing between two soft colours read
                // as nothing happening: the user on the X51v, 2026-11-15).
                if k == 0 {
                    kit::round_rect(f, cx, a, l.colour);
                    kit::centred(f, a, a.y + 21, label, kit::keep(0xFF10_1418), w);
                    hit(a, 1);
                    continue;
                }
                kit::key(
                    f,
                    cx,
                    a,
                    if k == 2 {
                        kit::KeyState::Down
                    } else {
                        kit::KeyState::Rest
                    },
                );
                kit::centred(
                    f,
                    a,
                    a.y + 21,
                    label,
                    if k == 2 { kit::LATE } else { TEXT },
                    w,
                );
                hit(a, k as u8 + 1);
            }
        }
        // The views along the foot (R469): this is Lists.
        kit::foot_tabs(f, cx, &TABS, 1, tint::TASKS);
    }

    /// An event on the lists' screen.
    fn lists_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        match e {
            Event::PenDown { .. } => {
                self.focus.clear();
                Reply::Nothing
            }
            Event::PenUp { x, y } => {
                if ADD_LINE.contains_point(x, y) {
                    self.typing = true;
                    return Reply::Redraw;
                }
                // The Today tab (R469): the home again.
                if !self.typing && kit::foot_tab(TABS.len(), 0).contains_point(x, y) {
                    self.view = View::Home;
                    self.ask_delete = None;
                    self.renaming = None;
                    self.focus.clear();
                    return Reply::Redraw;
                }
                let hit = self.list_keys[..self.n_keys]
                    .iter()
                    .find(|k| k.0.contains_point(x, y))
                    .map(|k| (k.1, k.2));
                match hit {
                    Some((i, what)) => self.list_key(cx, i, what),
                    None => self.ask_delete = None,
                }
                Reply::Redraw
            }
            Event::Char(c) if self.typing => {
                rp_app::words::put(&mut self.line[..24], &mut self.line_n, c);
                Reply::Redraw
            }
            Event::Delete if self.typing => {
                rp_app::words::rub(&self.line, &mut self.line_n);
                Reply::Redraw
            }
            Event::Done => {
                self.keep_list(cx);
                Reply::Redraw
            }
            Event::Key(Key::SoftRight) => {
                if self.typing {
                    self.keep_list(cx);
                } else {
                    self.typing = true;
                    self.renaming = None;
                    self.line_n = 0;
                }
                Reply::Redraw
            }
            Event::Key(Key::SoftLeft) => {
                if self.typing {
                    self.typing = false;
                    self.renaming = None;
                    self.line_n = 0;
                } else {
                    self.ask_delete = None;
                    self.view = View::Home;
                    self.focus.clear();
                }
                Reply::Redraw
            }
            Event::Key(Key::Enter) => match self.focus.point() {
                Some((x, y)) => self.lists_event(Event::PenUp { x, y }, cx),
                None => Reply::Nothing,
            },
            Event::Key(k) if !self.typing => {
                let mut focus = self.focus;
                let moved = focus.step(
                    k,
                    core::iter::once(ADD_LINE)
                        .chain(self.list_keys[..self.n_keys].iter().map(|k| k.0)),
                );
                self.focus = focus;
                if moved { Reply::Redraw } else { Reply::Nothing }
            }
            _ => Reply::Nothing,
        }
    }

    /// Task `id` ticked done (its record kept with the minute it was
    /// done), or opened again.
    /// Task `id`'s record kept with field `which` set to `value` (or
    /// left out for `None`), every other field as it was.
    fn set_field(&mut self, cx: &Ctx, id: u32, which: u8, value: Option<&[u8]>) {
        let Some(cell) = cx.pim else { return };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        // Only this field changes; the store keeps every other one whole
        // (a copy here cut each to 64 bytes and dropped fields it didn't
        // list: a long note was truncated by a tick, 2026-11-14).
        if which == 0 {
            return;
        }
        if store.change(id, &[(which, value.unwrap_or(&[]))]).is_ok() {
            self.seen = None;
            for (field, row) in [
                (tag::DONE, did::w(8)),
                (tag::DONE, did::b(4)),
                (tag::DUE, did::w(3)),
                (tag::START_DAY, did::w(4)),
                (tag::REPEAT, did::w(5)),
                (tag::REPEAT, did::b(8)),
                (tag::REMIND_AT, did::w(6)),
                (tag::PRIVATE, did::w(12)),
                (tag::NOTE, did::w(13)),
            ] {
                if field == which {
                    did::stored(row);
                }
            }
        }
    }

    /// Task `id` ticked done (with the minute), or opened again. A
    /// repeating one moves on to its next day instead, today added to its
    /// log and its steps opened again (Things resets a checklist the same
    /// way); once its rule has ended it is done like any other.
    fn tick(&mut self, cx: &Ctx, id: u32) {
        let (done, repeats) = cx
            .pim
            .and_then(|c| c.try_borrow().ok())
            .and_then(|g| {
                g.as_ref()
                    .and_then(|s| s.get(id))
                    .map(|r| (r.num(tag::DONE).is_some(), r.num(tag::REPEAT).is_some()))
            })
            .unwrap_or((false, false));
        let minute = (date::start_of(cx.now.day) + u32::from(cx.now.minute)).to_le_bytes();
        if !done && repeats && self.roll(cx, id) {
            return;
        }
        self.set_field(cx, id, tag::DONE, (!done).then_some(&minute[..]));
    }

    /// Repeating task `t` done today: moved to its next day. False when
    /// its rule has ended (or the store is busy): then it is done.
    fn roll(&mut self, cx: &Ctx, id: u32) -> bool {
        let Some(cell) = cx.pim else { return false };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(store) = guard.as_mut() else {
            return false;
        };
        if !rp_pim::todo::roll(store, id, cx.now.day) {
            return false;
        }
        self.seen = None;
        did::stored(did::w(8));
        did::stored(did::w(5));
        true
    }

    /// A swipe's action on task `id`: 0 tomorrow, 1 next week, 2 delete.
    fn act(&mut self, cx: &Ctx, id: u32, a: u8) {
        if a == 2 {
            if let Some(cell) = cx.pim
                && let Ok(mut g) = cell.try_borrow_mut()
                && let Some(store) = g.as_mut()
            {
                // Its steps go with it.
                loop {
                    let step = store
                        .all(Kind::Task)
                        .find(|r| r.num(tag::PARENT) == Some(id))
                        .map(|r| r.id);
                    match step {
                        Some(s) if store.remove(s).is_ok() => {}
                        _ => break,
                    }
                }
                if store.remove(id).is_ok() {
                    self.seen = None;
                    did::stored(did::w(15));
                }
            }
            return;
        }
        let day = cx.now.day
            + if a == 0 {
                1
            } else {
                7 - i32::from(date::weekday(cx.now.day))
            };
        self.set_field(cx, id, tag::DUE, Some(&(day as u32).to_le_bytes()));
        // Its time goes with it to the new day.
        if let Some(t) = self
            .tasks
            .iter()
            .flatten()
            .find(|t| t.id == id)
            .and_then(|t| t.time)
        {
            let at = (date::start_of(day) + u32::from(t)).to_le_bytes();
            self.set_field(cx, id, tag::REMIND_AT, Some(&at));
        }
    }

    /// Shows `view`.
    pub fn show(&mut self, view: View) {
        self.view = view;
    }

    /// Sets the typed line (the previews).
    pub fn set_line(&mut self, s: &[u8]) {
        let n = s.len().min(self.line.len());
        self.line[..n].copy_from_slice(&s[..n]);
        self.line_n = n;
    }

    fn paint(&mut self, cx: &Ctx) {
        if self.painted {
            return;
        }
        if let Some(p) = cx.pics {
            for k in 0..8 {
                self.ring[k] = kit::disc(p, 24, 0, Some(kit::IDENTITY[k]));
                self.full[k] = kit::disc(p, 24, kit::IDENTITY[k], None);
            }
        }
        self.painted = true;
    }

    fn colour_index(&self, list: u8) -> usize {
        let c = self
            .lists
            .get(usize::from(list))
            .map_or(kit::IDENTITY[4], |l| l.colour);
        kit::IDENTITY.iter().position(|&x| x == c).unwrap_or(4)
    }

    fn counts(&self, today: i32) -> (u32, u32, u32, u32) {
        let open = || self.tasks.iter().flatten().filter(|t| !t.done);
        let today_n = open().filter(|t| t.due.is_some_and(|d| d <= today)).count() as u32;
        let up = open().filter(|t| t.due.is_some_and(|d| d > today)).count() as u32;
        let late = open().filter(|t| t.due.is_some_and(|d| d < today)).count() as u32;
        let flagged = open().filter(|t| t.flag >= 3).count() as u32;
        (today_n, up, late, flagged)
    }

    /// The home (design-language.md version 3, "Every app's home has"):
    /// today's progress as a ring, three numbers, the lists as tiles with
    /// their own progress, today's tasks with their boxes. Everything
    /// drawn is a target.
    fn home(&mut self, f: &mut Frame, cx: &Ctx) {
        self.hits.clear();
        did::shown(did::b(1));
        let t = tint::TASKS;
        let (ui, label) = (cx.fonts.ui, cx.fonts.label);
        let today = cx.now.day;
        let (due, _, late, _) = self.counts(today);
        let done_today = u32::from(self.done_week[0]);
        let of = due + done_today;
        let week: u32 = self.done_week.iter().map(|&n| u32::from(n)).sum();
        // The streak: days in a row with something done, up to today (or
        // yesterday, while today is still open).
        let on = |back: usize| self.done_days[back / 32] & 1 << (back % 32) != 0;
        let from = usize::from(done_today == 0);
        let streak = (from..PAST).take_while(|&k| on(k)).count().min(999) as u32;
        // Today's open ones: the late first (the hero names the next, the
        // grouped card holds three).
        let mut open = [None; 3];
        let mut n_open = 0;
        for want_late in [true, false] {
            for task in self.tasks.iter().flatten() {
                let is_late = task.due.is_some_and(|d| d < today);
                if !task.done
                    && task.due.is_some_and(|d| d <= today)
                    && is_late == want_late
                    && n_open < open.len()
                {
                    open[n_open] = Some(*task);
                    n_open += 1;
                }
            }
        }
        // The band (R469: every app screen opens with it, the dots at its
        // right): the name and the live line.
        let mut s = [0u8; 40];
        let mut k = num(&mut s, due);
        for &c in b" to do \x80 " {
            s[k] = c;
            k += 1;
        }
        k += num(&mut s[k..], late);
        for &c in b" late" {
            s[k] = c;
            k += 1;
        }
        kit::large_title(f, cx, kit::BAND_TOP, b"Tasks", &s[..k], t);
        // The hero.
        let hero = Rect::new(MARGIN, kit::CONTENT.y, WIDE, 112);
        kit::card(f, cx, hero, b"", t);
        self.hits.add(hero, Hit::List(None));
        let part = (done_today * 256).checked_div(of).unwrap_or(0) as u16;
        if self
            .gauge
            .is_none_or(|(_, p, l)| p != part || l != cx.look.light)
            && let Some(pics) = cx.pics
        {
            if let Some((old, _, _)) = self.gauge.take() {
                pics.free(old);
            }
            self.gauge = kit::ring(pics, 96, 10, part, kit::painted(cx, t), kit::track(cx))
                .map(|p| (p, part, cx.look.light));
        }
        let dial = Rect::new(hero.x + 8, hero.y + 8, 96, 96);
        if let Some((p, _, _)) = self.gauge {
            f.push(rp_app::Cmd::Pic {
                x: dial.x,
                y: dial.y as i16,
                pic: p,
            });
        }
        let mut b = [0u8; 24];
        let n = num(&mut b, done_today);
        kit::centred(f, dial, dial.y + 58, cx.fonts.num, TEXT, &b[..n]);
        let mut k = 0;
        for &c in b"OF " {
            b[k] = c;
            k += 1;
        }
        k += num(&mut b[k..], of);
        kit::centred(f, dial, dial.y + 76, label, DIM, &b[..k]);
        let (tx, tw) = (hero.x + 120, hero.w - 132);
        kit::text(f, tx, hero.y + 26, label, t, b"TODAY");
        let words: &[u8] = match (done_today, of) {
            (_, 0) => b"Nothing due today",
            (d, o) if d == o => b"All done",
            (0, _) => b"A fresh start",
            (d, o) if d * 2 >= o => b"More than halfway",
            _ => b"Under way",
        };
        kit::fitted(f, tx, hero.y + 52, ui, TEXT, words, tw);
        if let Some(next) = open[0] {
            let mut s = [0u8; 72];
            let mut k = 0;
            for &c in b"Next: ".iter().chain(next.title.get()) {
                if k < s.len() {
                    s[k] = c;
                    k += 1;
                }
            }
            kit::fitted(f, tx, hero.y + 76, ui, DIM, &s[..k], tw);
        }
        if streak > 0 {
            let mut k = num(&mut s, streak);
            for &c in b"-DAY STREAK" {
                s[k] = c;
                k += 1;
            }
            kit::fitted(f, tx, hero.y + 98, label, kit::AMBER, &s[..k], tw);
        }
        // Three numbers.
        let y = hero.y + hero.h + 8;
        let tile = (WIDE - 16) / 3;
        for (i, (name, n, c)) in [
            (&b"DUE TODAY"[..], due, t),
            (b"LATE", late, LATE),
            (b"DONE, 7 DAYS", week, kit::DONE),
        ]
        .iter()
        .enumerate()
        {
            let r = Rect::new(MARGIN + i as u16 * (tile + 8), y, tile, 72);
            let mut b = [0u8; 10];
            let bn = num(&mut b, *n);
            kit::stat(f, cx, r, name, &b[..bn], *c);
            self.hits.add(r, Hit::List(None));
        }
        // Today's, in one grouped card: a box ticks, the row opens Today.
        let top = y + 80;
        kit::section(f, cx, top, b"TODAY", t);
        if n_open == 0 {
            let g = kit::group(f, cx, MARGIN, top + 26, WIDE, 1, 0);
            kit::row_words(
                f,
                cx,
                kit::group_row(g, 0),
                0,
                b"Nothing due. Enjoy it.",
                b"",
                b"",
                DIM,
            );
        } else {
            let g = kit::group(f, cx, MARGIN, top + 26, WIDE, n_open as u16, 34);
            for (k, task) in open.iter().flatten().enumerate() {
                let r = kit::group_row(g, k as u16);
                let c = self.colour_index(task.list);
                kit::round_check(f, cx, r.x + 10, r.y + 14, self.ring[c], self.full[c], false);
                let mut w = [0u8; 16];
                let (wn, is_late) = Self::due_words(task.due, today, &mut w);
                let mut caps = [0u8; 16];
                for (d, s) in caps.iter_mut().zip(&w[..wn]) {
                    *d = s.to_ascii_uppercase();
                }
                let list = self
                    .lists
                    .get(usize::from(task.list))
                    .map_or(&b""[..], |l| l.name.get());
                kit::row_words(
                    f,
                    cx,
                    r,
                    34,
                    task.title.get(),
                    list,
                    &caps[..wn],
                    if is_late { LATE } else { DIM },
                );
                self.hits.add(r, Hit::Open(task.id));
                self.hits
                    .add(Rect::new(r.x, r.y, 44, r.h), Hit::Tick(task.id));
            }
        }
        // The views along the foot (R469).
        kit::foot_tabs(f, cx, &TABS, 0, t);
        self.hits.add(kit::foot_tab(TABS.len(), 1), Hit::Lists);
    }

    fn due_words(due: Option<i32>, today: i32, out: &mut [u8; 16]) -> (usize, bool) {
        let Some(d) = due else { return (0, false) };
        let w: &[u8] = match d - today {
            0 => b"Today",
            1 => b"Tomorrow",
            x if x < 0 => {
                let mut n = 0;
                for &c in b"Late " {
                    out[n] = c;
                    n += 1;
                }
                n += num(&mut out[n..], (-x) as u32);
                for &c in if x == -1 { &b" day"[..] } else { &b" days"[..] } {
                    out[n] = c;
                    n += 1;
                }
                return (n, true);
            }
            2..=6 => [&b"Mon"[..], b"Tue", b"Wed", b"Thu", b"Fri", b"Sat", b"Sun"]
                [((d + 3).rem_euclid(7)) as usize],
            _ => b"Later",
        };
        out[..w.len()].copy_from_slice(w);
        (w.len(), false)
    }

    /// The order of two tasks in a list by the Sort setting: due then
    /// priority (urgency), priority then due, name, or start day; a task
    /// with none of the thing sorted by goes after those with one.
    fn order(sort: u8, a: &Task, b: &Task) -> core::cmp::Ordering {
        let due = |t: &Task| t.due.unwrap_or(i32::MAX);
        let pri = |t: &Task| 3 - i32::from(t.flag);
        match sort {
            1 => (pri(a), due(a)).cmp(&(pri(b), due(b))),
            2 => rp_app::words::order(a.title.get(), b.title.get()).then(due(a).cmp(&due(b))),
            3 => (a.start.unwrap_or(i32::MAX), due(a)).cmp(&(b.start.unwrap_or(i32::MAX), due(b))),
            _ => (due(a), pri(a)).cmp(&(due(b), pri(b))),
        }
    }

    /// The open task's start, note, and private and copy rows from `y`
    /// (Windows Mobile's Starts field, Notes tab, Sensitivity and Create
    /// Copy, which took an edit page and a menu each; here one tap each,
    /// in the task itself): where the next row goes.
    fn detail_rows(&mut self, f: &mut Frame, cx: &Ctx, t: &Task, mut y: u16) -> u16 {
        let today = cx.now.day;
        // STARTS: the chips pick today, tomorrow or a week on; a start
        // from a file on any other day lights none and the list says it.
        let sr = Rect::new(MARGIN + 30, y, WIDE - 30, 40);
        kit::panel(f, cx, sr);
        kit::text(f, sr.x + 12, sr.y + 26, cx.fonts.label, DIM, b"STARTS");
        let chips = Rect::new(sr.x + 80, sr.y + 4, sr.w - 80 - kit::CORNER, 32);
        let lit = match t.start.map(|s| s - today) {
            None => 0,
            Some(0) => 1,
            Some(1) => 2,
            Some(7) => 3,
            Some(_) => usize::MAX,
        };
        kit::chips(f, cx, chips, &STARTS, lit, tint::TASKS);
        self.start_row = chips;
        y += 44;
        // NOTE: its first words; a touch writes it.
        let nr = Rect::new(MARGIN + 30, y, WIDE - 30, 40);
        kit::panel(f, cx, nr);
        kit::text(f, nr.x + 12, nr.y + 26, cx.fonts.label, DIM, b"NOTE");
        let mut nb = [0u8; 64];
        let note = cx
            .pim
            .and_then(|c| c.try_borrow().ok())
            .and_then(|g| {
                g.as_ref().and_then(|s| s.get(t.id)).map(|r| {
                    let n = r.text(tag::NOTE);
                    // The first line, as the row has room for.
                    let n = n.split(|&b| b == b'\n').next().unwrap_or(n);
                    let k = n.len().min(nb.len());
                    nb[..k].copy_from_slice(&n[..k]);
                    k
                })
            })
            .unwrap_or(0);
        let (shown, col): (&[u8], _) = if note > 0 {
            (&nb[..note], TEXT)
        } else {
            (b"None", DIM)
        };
        let a = Rect::new(nr.right() - kit::CORNER - 108, nr.y + 4, 108, 32);
        kit::fitted(
            f,
            nr.x + 70,
            nr.y + 27,
            cx.fonts.ui,
            col,
            shown,
            a.x - nr.x - 78,
        );
        kit::key(f, cx, a, kit::KeyState::Rest);
        kit::centred(f, a, a.y + 21, cx.fonts.label, TEXT, b"WRITE...");
        self.note_key = nr;
        y += 44;
        // PRIVATE (its title kept to Tasks: Today, the reminder and the
        // lock screen say "Private task") and COPY (opened at once, its
        // steps with it, all open).
        let pr = Rect::new(MARGIN + 30, y, WIDE - 30, 40);
        kit::panel(f, cx, pr);
        // inset by the corner as COPY is: a key in the glass's rounded cut
        // isn't on the glass, and its list drags by the 2D path
        let g = Rect::new(pr.x + kit::CORNER, pr.y + 4, 150, 32);
        kit::gel(f, cx, g, b"PRIVATE", t.private);
        self.private_key = g;
        let c = Rect::new(pr.right() - kit::CORNER - 108, pr.y + 4, 108, 32);
        kit::key(f, cx, c, kit::KeyState::Rest);
        kit::centred(f, c, c.y + 21, cx.fonts.label, TEXT, b"COPY");
        self.copy_key = c;
        y + 44
    }

    /// Task `id` copied (Windows Mobile's Create Copy): every field but
    /// its done day, done log and UID (the copy is a task of its own), its
    /// steps copied open under it; the copy opened. Whether it was made.
    fn copy(&mut self, cx: &Ctx, id: u32) -> bool {
        let Some(cell) = cx.pim else { return false };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(store) = guard.as_mut() else {
            return false;
        };
        const KEPT: [u8; 13] = [
            tag::TITLE,
            tag::NOTE,
            tag::DUE,
            tag::REMIND_AT,
            tag::START_DAY,
            tag::PRIORITY,
            tag::REPEAT,
            tag::LIST,
            tag::CATEGORIES,
            tag::PRIVATE,
            tag::RING,
            tag::TONE,
            tag::KEEP,
        ];
        // Its fields copied out first: the store moves as it is written.
        let mut buf = [0u8; 1024];
        let mut spans = [(0u8, 0usize, 0usize); KEPT.len()];
        let mut used = 0;
        {
            let Some(r) = store.get(id) else { return false };
            for (k, &tg) in KEPT.iter().enumerate() {
                let v = r.text(tg);
                let end = (used + v.len()).min(buf.len());
                let take = end - used;
                buf[used..end].copy_from_slice(&v[..take]);
                spans[k] = (tg, used, end);
                used = end;
            }
        }
        let mut fields: [(u8, &[u8]); KEPT.len()] = [(0, &[]); KEPT.len()];
        for (k, &(tg, a, b)) in spans.iter().enumerate() {
            fields[k] = (tg, &buf[a..b]);
        }
        let Ok(new) = store.put(Kind::Task, None, &fields) else {
            return false;
        };
        // Its steps, open, under the copy.
        let mut steps = [0u32; 16];
        let mut ns = 0;
        for c in store
            .all(Kind::Task)
            .filter(|c| c.num(tag::PARENT) == Some(id))
        {
            if ns < steps.len() {
                steps[ns] = c.id;
                ns += 1;
            }
        }
        let p = new.to_le_bytes();
        for &s in &steps[..ns] {
            let mut title = [0u8; 64];
            let n = store.get(s).map_or(0, |r| {
                let t = r.text(tag::TITLE);
                let k = t.len().min(title.len());
                title[..k].copy_from_slice(&t[..k]);
                k
            });
            let _ = store.put(
                Kind::Task,
                None,
                &[(tag::TITLE, &title[..n]), (tag::PARENT, &p)],
            );
        }
        self.seen = None;
        self.revealed = Some(new);
        self.said = "copied";
        did::stored(did::w(14));
        true
    }

    /// The note page: the task's note as written, wrapped, its caret at
    /// the end, over the keyboard.
    fn note_page(&mut self, f: &mut Frame, cx: &Ctx, id: u32) {
        let title = self
            .tasks
            .iter()
            .flatten()
            .find(|t| t.id == id)
            .map(|t| t.title)
            .unwrap_or(Text::EMPTY);
        let top = kit::CONTENT.y;
        kit::section(f, cx, top, b"NOTE", tint::TASKS);
        kit::fitted(f, MARGIN, top + 44, cx.fonts.ui, TEXT, title.get(), WIDE);
        let box_ = Rect::new(MARGIN, top + 56, WIDE, 236);
        kit::panel(f, cx, box_);
        let font = cx.fonts.ui;
        let (mut y, mut last_end) = (box_.y + 28, box_.x + 12);
        let mut rows = 0u16;
        for line in self.note[..self.note_n].split(|&b| b == b'\n') {
            kit::wrap(font, line, box_.w - 24, &mut |piece| {
                if rows < 9 {
                    kit::text(f, box_.x + 12, y, font, TEXT, piece);
                    last_end = box_.x + 12 + font.width(piece);
                    y += 24;
                }
                rows += 1;
            });
        }
        // The caret after the last letter.
        let cy = y.saturating_sub(24 + 17);
        rp_app::typed::cursor(f, last_end + 1, cy, 22, cx.look.light);
    }

    /// The note page's keys: letters and Return write, Delete takes one
    /// whole letter back, Done or the right soft key keeps it, the left
    /// one leaves it as it was.
    fn note_event(&mut self, e: Event, cx: &Ctx, id: u32) -> Reply {
        match e {
            Event::Char(c) => {
                let c = if c == '\r' { '\n' } else { c };
                rp_app::words::put(&mut self.note, &mut self.note_n, c);
                Reply::Redraw
            }
            Event::Delete => {
                rp_app::words::rub(&self.note, &mut self.note_n);
                Reply::Redraw
            }
            Event::Done | Event::Key(Key::SoftRight) => {
                let n = self.note_n;
                let note = self.note;
                self.set_field(cx, id, tag::NOTE, Some(&note[..n]));
                self.note_for = None;
                Reply::Redraw
            }
            Event::Key(Key::SoftLeft | Key::App) => {
                self.note_for = None;
                Reply::Redraw
            }
            _ => Reply::Nothing,
        }
    }

    /// The note page opened on task `id`'s note.
    fn write_note(&mut self, cx: &Ctx, id: u32) {
        self.note_n = cx
            .pim
            .and_then(|c| c.try_borrow().ok())
            .and_then(|g| {
                g.as_ref().and_then(|s| s.get(id)).map(|r| {
                    let n = r.text(tag::NOTE);
                    let k = n.len().min(NOTE_MAX);
                    self.note[..k].copy_from_slice(&n[..k]);
                    k
                })
            })
            .unwrap_or(0);
        self.note_for = Some(id);
    }

    fn list(&mut self, f: &mut Frame, cx: &Ctx, which: Option<u8>) {
        let today = cx.now.day;
        self.n_boxes = 0;
        self.n_rows = 0;
        self.n_steps = 0;
        self.done_row = None;
        // Another list: from its first page, the done ones folded away.
        if self.listed != Some(which) {
            self.listed = Some(which);
            self.first = 0;
            self.n_pages = 0;
            self.show_done = false;
            self.rows_scroll.top();
        }
        let (name, colour): (&[u8], u32) = match which {
            Some(i) => self
                .lists
                .get(usize::from(i))
                .map_or((b"List", tint::TASKS), |l| (l.name.get(), l.colour)),
            None => (b"Today", tint::TASKS),
        };
        let find = self.find;
        // No line under the title: both only said what the page is (R663,
        // the community's useless subtitles/taglines; 2026-12-11). (Why a
        // typed line was refused is no tagline: it is said there.)
        let (name, sub): (&[u8], &[u8]) = if find {
            (b"Search", b"")
        } else if self.line_n > 0 && self.refused.0 == self.line_n {
            (name, self.refused.1)
        } else {
            (name, b"")
        };
        // (A copy: the line is read while the rows are recorded.)
        let (typed, typed_n) = (self.line, self.line_n);
        let q = &typed[..typed_n];
        kit::large_title(f, cx, kit::BAND_TOP, name, sub, colour);
        // The add line, the understood words in the tint.
        let field = ADD_LINE;
        kit::panel(f, cx, field);
        let hint: &[u8] = if find {
            b"A word of the task"
        } else if self.revealed.is_some() {
            b"+ Add a step to this task"
        } else {
            b"+ Add a task: Pay rent every fri 3pm !"
        };
        let rep = Self::repeat_words(q);
        let understood = |at: usize| {
            let i = q[..at]
                .split(|&b| b == b' ')
                .filter(|w| !w.is_empty())
                .count();
            let w = q[at..].split(|&b| b == b' ').next().unwrap_or(b"");
            let days = [
                &b"today"[..],
                b"tomorrow",
                b"mon",
                b"tue",
                b"wed",
                b"thu",
                b"fri",
                b"sat",
                b"sun",
            ];
            (!find
                && (rep.is_some_and(|(a, b, _)| i >= a && i <= b)
                    || w.starts_with(b"!")
                    || w.starts_with(b"#")
                    || days.contains(&w)))
            .then_some(colour)
        };
        kit::typed_words(
            f,
            cx,
            field,
            q,
            hint,
            self.typing || self.line_n > 0,
            &understood,
        );
        let y = field.y + field.h + 8;
        let mine = |t: &&Task| match which {
            _ if find => holds(t.title.get(), q),
            Some(i) => t.list == i,
            None => t.due.is_some_and(|d| d <= today),
        };
        // The open tasks as indices, sorted by urgency (a copy of the
        // tasks themselves was 6 KB on the stack, which the programs share
        // with the shell).
        let mut open = [0u8; MAX];
        let mut n = 0;
        for (k, t) in self.tasks.iter().enumerate() {
            if t.as_ref().is_some_and(|t| mine(&t) && !t.done) {
                open[n] = k as u8;
                n += 1;
            }
        }
        let sort = self.prefs[3];
        open[..n].sort_unstable_by(|a, b| {
            let (Some(a), Some(b)) = (self.tasks[usize::from(*a)], self.tasks[usize::from(*b)])
            else {
                return core::cmp::Ordering::Equal;
            };
            Self::order(sort, &a, &b)
        });
        // The done ones after them, once asked for (a task ticked by
        // mistake could not be seen again, so never unticked).
        if self.show_done || find {
            for (k, t) in self.tasks.iter().enumerate() {
                if t.as_ref().is_some_and(|t| mine(&t) && t.done) {
                    open[n] = k as u8;
                    n += 1;
                }
            }
        }
        // A page of them (a list with more than fit was cut off at the
        // screen's foot: the rest out of the stylus's reach and the
        // D-pad's): a drag or the D-pad turns the page.
        if usize::from(self.first) >= n {
            self.first = 0;
            self.n_pages = 0;
        }
        self.total = n as u8;
        let next = n;
        let mut late_said = false;
        let mut done_said = false;
        // One continuous list under the add line (R414: it turned pages),
        // moved by the stylus and flung; rows drawn at the list's offset,
        // clipped to its window, the rows far outside it skipped.
        let view_top = y;
        let view = Rect::new(0, view_top, W, 556 - view_top);
        self.list_view = view;
        let outer = self.rows_scroll.window(f, view);
        let mut at: i32 = i32::from(view_top) - self.rows_scroll.offset();
        for &k in &open[..n] {
            let Some(t) = self.tasks[usize::from(k)] else {
                continue;
            };
            let t = &t;
            let head = (!late_said && !t.done && t.due.is_some_and(|d| d < today))
                || (!done_said && t.done);
            let extra = if self.revealed == Some(t.id) {
                5 * 44 + 38 * i32::from(t.steps.1)
            } else {
                0
            };
            let h = 50 + if head { 22 } else { 0 } + extra;
            if !self.rows_scroll.shows(view, at, h) || !(0..556).contains(&at) {
                if !late_said && !t.done && t.due.is_some_and(|d| d < today) {
                    late_said = true;
                }
                if !done_said && t.done {
                    done_said = true;
                }
                at += h;
                continue;
            }
            let mut y = at as u16;
            if !late_said && !t.done && t.due.is_some_and(|d| d < today) {
                kit::section(f, cx, y, b"LATE", LATE);
                y += 22;
                late_said = true;
            }
            if !done_said && t.done {
                kit::section(f, cx, y, b"DONE", DIM);
                y += 22;
                done_said = true;
            }
            let r = Rect::new(MARGIN, y, WIDE, 46);
            kit::panel(f, cx, r);
            if find && typed_n > 0 {
                did::did(did::b(13));
                did::did(did::w(17));
            }
            if self.prefs[3] != 0 {
                did::shown(did::w(11));
            }
            let ci = self.colour_index(t.list);
            // A tick in motion: the box fills over five frames (150 ms),
            // then the task moves to the done group.
            let frame = self.ticking.filter(|(id, _)| *id == t.id).map(|(_, k)| k);
            kit::round_check(
                f,
                cx,
                r.x + 12,
                r.y + 11,
                self.ring[ci],
                self.full[ci],
                t.done || frame.is_some_and(|k| k >= 3),
            );
            if let Some(k) = frame.filter(|&k| k < 3) {
                let d = 4 + u16::from(k) * 5;
                f.push(rp_app::Cmd::Fill {
                    r: Rect::new(r.x + 24 - d / 2, r.y + 23 - d / 2, d, d),
                    color: kit::IDENTITY[ci],
                });
            }
            if self.n_rows < self.rows_at.len() {
                self.rows_at[self.n_rows] = (r, t.id);
                self.n_rows += 1;
            }
            if self.n_boxes < self.boxes.len() {
                // The box's target: the row's left 44 px, a stylus' width.
                self.boxes[self.n_boxes] = (Rect::new(r.x, r.y, 44, r.h), t.id);
                self.n_boxes += 1;
            }
            let ink = if t.done { DIM } else { TEXT };
            kit::fitted(f, r.x + 48, r.y + 21, cx.fonts.ui, ink, t.title.get(), 250);
            // The match in the title, in the system accent.
            if find && let Some(m) = rp_app::words::find(t.title.get(), q) {
                let title = t.title.get();
                let x = r.x + 48 + cx.fonts.ui.width(&title[..m.start]);
                if x < r.x + 48 + 250 {
                    kit::text(f, x, r.y + 21, cx.fonts.ui, kit::FOCUS, &title[m]);
                }
            }
            if self.revealed == Some(t.id) {
                let words: [&[u8]; 3] = [b"TOMORROW", b"NEXT WEEK", b"DELETE"];
                for (k, w) in words.iter().enumerate() {
                    // clear of the card's rounded corner (R705; on the glass,
                    // so the list scrolls by the 3D core, R702)
                    let a = Rect::new(
                        r.right() - kit::CORNER - 3 * 98 + 4 + k as u16 * 98,
                        r.y + 4,
                        94,
                        r.h - 8,
                    );
                    kit::key(
                        f,
                        cx,
                        a,
                        if k == 2 {
                            kit::KeyState::Down
                        } else {
                            kit::KeyState::Rest
                        },
                    );
                    kit::centred(
                        f,
                        a,
                        a.y + a.h / 2 + 6,
                        cx.fonts.label,
                        if k == 2 { kit::LATE } else { TEXT },
                        w,
                    );
                    self.actions[k] = a;
                }
                y += 50;
                // Its time (typed "3pm" in the line was the only way, and
                // a task already made had none: the user on the X51v,
                // 2026-11-15; then keys a quarter of an hour apart). The
                // shell reminds of it then.
                let tr = Rect::new(MARGIN + 30, y, WIDE - 30, 40);
                kit::panel(f, cx, tr);
                kit::text(f, tr.x + 12, tr.y + 26, cx.fonts.label, DIM, b"TIME");
                let mut tb = [0u8; 8];
                let (shown, col): (&[u8], _) = match t.time {
                    Some(m) => {
                        let n = clock(m, cx.clock12, &mut tb);
                        (&tb[..n], TEXT)
                    }
                    None => (b"None", DIM),
                };
                kit::text(f, tr.x + 70, tr.y + 27, cx.fonts.ui, col, shown);
                // The whole row is the key: a touch brings the time pad
                // (to the minute, typed: timepad.rs says whose design).
                let a = Rect::new(tr.right() - kit::CORNER - 108, tr.y + 4, 108, 32);
                kit::key(f, cx, a, kit::KeyState::Rest);
                kit::centred(f, a, a.y + 21, cx.fonts.label, TEXT, b"SET TIME");
                self.time_keys[0] = tr;
                // How it rings, beside it: the alert picker (R411).
                self.time_keys[1] = Rect::new(0, 0, 0, 0);
                if t.time.is_some() {
                    let b = Rect::new(a.x - 104, a.y, 96, 32);
                    let alarm = cx
                        .pim
                        .and_then(|c| c.try_borrow().ok())
                        .and_then(|g| {
                            g.as_ref()
                                .and_then(|s| s.get(t.id))
                                .map(|r| r.text(tag::RING).first() == Some(&1))
                        })
                        .unwrap_or(self.prefs[0] == 1);
                    kit::key(f, cx, b, kit::KeyState::Rest);
                    kit::centred(
                        f,
                        b,
                        b.y + 21,
                        cx.fonts.label,
                        TEXT,
                        if alarm { b"ALARM" } else { b"CHIME" },
                    );
                    self.time_keys[1] = b;
                }
                y += 44;
                // How it repeats (R402: only an "every ..." typed with the
                // task made one, and a task already made couldn't): the
                // row names the rule, a touch brings the repeat sheet.
                let rr = Rect::new(MARGIN + 30, y, WIDE - 30, 40);
                kit::panel(f, cx, rr);
                kit::text(f, rr.x + 12, rr.y + 26, cx.fonts.label, DIM, b"REPEAT");
                let mut wb = [0u8; 48];
                let rule = cx
                    .pim
                    .and_then(|c| c.try_borrow().ok())
                    .and_then(|g| {
                        g.as_ref()
                            .and_then(|s| s.get(t.id))
                            .and_then(|r| r.num(tag::REPEAT))
                    })
                    .and_then(|v| rp_pim::repeat::Rule::unpack(v, t.due.unwrap_or(cx.now.day)));
                let (shown, col): (&[u8], _) = match rule {
                    Some(r) => {
                        let n = r.words(t.due.unwrap_or(cx.now.day), cx.us, &mut wb);
                        (&wb[..n], TEXT)
                    }
                    None => (b"Never", DIM),
                };
                kit::fitted(
                    f,
                    rr.x + 86,
                    rr.y + 27,
                    cx.fonts.ui,
                    col,
                    shown,
                    rr.w - 86 - 128,
                );
                let a = Rect::new(rr.right() - kit::CORNER - 108, rr.y + 4, 108, 32);
                kit::key(f, cx, a, kit::KeyState::Rest);
                kit::centred(f, a, a.y + 21, cx.fonts.label, TEXT, b"REPEAT...");
                self.repeat_key = rr;
                y += 44;
                y = self.detail_rows(f, cx, t, y);
                // Its steps, each with its own circle (the row said and
                // there was no way to make or tick one); the line above
                // adds one.
                if let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok())
                    && let Some(store) = guard.as_ref()
                {
                    for c in store
                        .all(Kind::Task)
                        .filter(|c| c.num(tag::PARENT) == Some(t.id))
                    {
                        if self.n_steps == self.steps_at.len() || y + 38 > 556 {
                            break;
                        }
                        let sr = Rect::new(MARGIN + 30, y, WIDE - 30, 34);
                        let done = c.num(tag::DONE).is_some();
                        kit::panel(f, cx, sr);
                        kit::round_check(
                            f,
                            cx,
                            sr.x + 8,
                            sr.y + 5,
                            self.ring[ci],
                            self.full[ci],
                            done,
                        );
                        kit::fitted(
                            f,
                            sr.x + 42,
                            sr.y + 23,
                            cx.fonts.ui,
                            if done { DIM } else { TEXT },
                            c.text(tag::TITLE),
                            sr.w - 56,
                        );
                        self.steps_at[self.n_steps] = (sr, c.id, done);
                        self.n_steps += 1;
                        y += 38;
                    }
                }
                // The next task under the open one's rows (it was drawn
                // over them: the list's place never moved past them).
                at = i32::from(y);
                continue;
            }
            let mut w = [0u8; 16];
            let (wn, late) = Self::due_words(t.due, today, &mut w);
            let mut sub = [0u8; 48];
            let mut sn = 0;
            for &c in &w[..wn] {
                sub[sn] = c;
                sn += 1;
            }
            // Its time after its day: "Today 3:00 PM".
            if let Some(m) = t.time {
                let mut tb = [0u8; 8];
                let tn = clock(m, cx.clock12, &mut tb);
                let gap = usize::from(sn > 0);
                for &c in b" "[..gap].iter().chain(&tb[..tn]) {
                    sub[sn] = c;
                    sn += 1;
                }
            }
            if t.steps.1 > 0 {
                for &c in if sn > 0 { &b" \x80 "[..] } else { &b""[..] } {
                    sub[sn] = c;
                    sn += 1;
                }
                sn += num(&mut sub[sn..], u32::from(t.steps.0));
                for &c in b" of " {
                    sub[sn] = c;
                    sn += 1;
                }
                sn += num(&mut sub[sn..], u32::from(t.steps.1));
            }
            if t.repeats {
                for &c in b" \x80 repeats" {
                    sub[sn] = c;
                    sn += 1;
                }
            }
            // A start still ahead ("starts Dec 21"; Windows Mobile's
            // "Show start and due dates"), and private.
            let mut extra = [0u8; 24];
            let mut en = 0;
            if let Some(s) = t.start.filter(|&s| s > today) {
                let d = date::date_of(s);
                let mut db = [0u8; 3];
                let dn = num(&mut db, u32::from(d.day));
                let mon = date::MONTHS[usize::from(d.month - 1)].as_bytes();
                let (a, b): (&[u8], &[u8]) = if cx.us {
                    (mon, &db[..dn])
                } else {
                    (&db[..dn], mon)
                };
                for &c in b"starts ".iter().chain(a).chain(b" ").chain(b) {
                    extra[en] = c;
                    en += 1;
                }
            }
            if t.private {
                for &c in if en > 0 {
                    &b" \x80 private"[..]
                } else {
                    b"private"
                } {
                    if en < extra.len() {
                        extra[en] = c;
                        en += 1;
                    }
                }
            }
            if en > 0 {
                for &c in b" \x80 "[..if sn > 0 { 3 } else { 0 }]
                    .iter()
                    .chain(&extra[..en])
                {
                    if sn < sub.len() {
                        sub[sn] = c;
                        sn += 1;
                    }
                }
            }
            kit::text(
                f,
                r.x + 48,
                r.y + 40,
                cx.fonts.ui,
                if late { LATE } else { DIM },
                &sub[..sn],
            );
            if t.flag > 0 {
                let fr = Rect::new(r.right() - 26, r.y + 12, 6, 22);
                f.push(rp_app::Cmd::Fill {
                    r: fr,
                    color: FLAGS[usize::from(t.flag.min(3))],
                });
                f.push(rp_app::Cmd::Fill {
                    r: Rect::new(fr.x + 6, fr.y, 10, 10),
                    color: FLAGS[usize::from(t.flag.min(3))],
                });
            }
            y += 50;
            at = i32::from(y);
        }
        let content = (at + self.rows_scroll.offset() - i32::from(view_top) + 8).clamp(0, 60_000);
        self.rows_scroll.fit(content as u16, view.h);
        self.rows_scroll.close(f, cx, view, outer);
        self.next = next as u8;
        // The foot: how many are done (a tap shows or folds them away),
        // and where this page sits.
        let done = self
            .tasks
            .iter()
            .flatten()
            .filter(mine)
            .filter(|t| t.done)
            .count();
        let foot = Rect::new(MARGIN, 560, WIDE, 36);
        let mut b = [0u8; 40];
        if done > 0 && !find {
            kit::panel(f, cx, foot);
            let ci = self.colour_index(which.unwrap_or(0));
            kit::round_check(
                f,
                cx,
                foot.x + 12,
                foot.y + 6,
                self.ring[ci],
                self.full[ci],
                true,
            );
            let mut bn = num(&mut b, done as u32);
            for &c in b" done".iter().chain(if self.show_done {
                &b" \x80 hide"[..]
            } else {
                b" \x80 show"
            }) {
                b[bn] = c;
                bn += 1;
            }
            kit::text(f, foot.x + 48, foot.y + 25, cx.fonts.ui, DIM, &b[..bn]);
            self.done_row = Some(foot);
        }
        if next < n || self.first > 0 {
            let mut bn = num(&mut b, u32::from(self.first) + 1);
            b[bn] = b'-';
            bn += 1;
            bn += num(&mut b[bn..], next as u32);
            for &c in b" of " {
                b[bn] = c;
                bn += 1;
            }
            bn += num(&mut b[bn..], n as u32);
            kit::right(
                f,
                foot.right() - 14,
                foot.y + 24,
                cx.fonts.label,
                DIM,
                &b[..bn],
            );
        }
    }
}

/// The list a first opening shows.
pub static FIRST_LISTS: [List; 1] = [List {
    name: b"Tasks",
    colour: kit::IDENTITY[4],
}];

/// Tasks as it first opens (the program's entry and the PC's model).
#[must_use]
pub fn opened(_today: i32) -> Tasks {
    Tasks::new(&FIRST_LISTS)
}

/// Tasks made in the program's slot (the shell's call: off the stack).
pub fn opened_in(slot: &mut core::mem::MaybeUninit<Tasks>, _today: i32) -> &mut Tasks {
    Tasks::new_in(slot, &FIRST_LISTS)
}

impl Tasks {
    /// Straight to the settings page (Settings' YOUR APPS opened it:
    /// [`rp_app::INTENT_SETTINGS`], R775); Back leaves it for the app.
    pub fn show_settings(&mut self) {
        self.set_focus = None;
        self.page = Some(menu::Pick::Settings);
    }
}

impl Program for Tasks {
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
            _ => false,
        }
    }
    fn accent(&self) -> Option<rp_app::Argb> {
        Some(rp_app::kit::tint::TASKS)
    }

    // The files' questions and answers (R506): the card's and the PC's.
    fn net_ask(&mut self) -> Option<rp_app::NetAsk> {
        self.files.net_ask()
    }

    fn card_ask(&mut self) -> Option<rp_app::NetAsk> {
        self.files.card_ask()
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        if self.files.asking() {
            return self.files_answer(ok, body, cx);
        }
        Reply::Nothing
    }

    fn net_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        self.files_body(at, out, cx)
    }

    fn title(&self) -> &'static str {
        "Tasks"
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
            _ if self.files_screen.is_some() => ("Back", ""),
            _ if self.pad.is_some() => ("Back", "Done"),
            _ if self.page.is_some() => ("Back", ""),
            _ if self.alert_pick.is_some() => ("Back", "Done"),
            _ if self.note_for.is_some() => ("Back", "Save"),
            _ if self.repeat_pick.is_some() => ("Back", ""),
            View::Home => ("Back", "New"),
            View::List(_) if self.find => ("Back", "Find"),
            View::List(_) => ("Back", "New"),
            View::Lists => ("Back", "New"),
        }
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.paint(cx);
        self.refresh(cx);
        if let Some((_, pad)) = &self.pad {
            pad.draw(f, cx, b"TIME");
            return;
        }
        if let Some(id) = self.note_for {
            return self.note_page(f, cx, id);
        }
        if let Some(id) = self.alert_pick {
            let (title, ring, tone) = {
                let g = cx.pim.and_then(|c| c.try_borrow().ok());
                let r = g.as_ref().and_then(|g| g.as_ref()).and_then(|s| s.get(id));
                let mut t = Text::<64>::EMPTY;
                let (mut ring, mut tone) = (self.prefs[0], self.prefs[1]);
                if let Some(r) = r {
                    t = Text::of(r.text(tag::TITLE));
                    ring = r.text(tag::RING).first().copied().unwrap_or(ring);
                    tone = r.text(tag::TONE).first().copied().unwrap_or(tone);
                }
                (t, ring, tone.min(5))
            };
            self.pick_at = menu::alert_page(f, cx, tint::TASKS, title.get(), None, ring, tone);
            self.focus.ring(f, self.pick_at.targets());
            return;
        }
        if !self.prefs_read {
            self.prefs_read = true;
            menu::load(cx, b"Tasks", &mut self.prefs);
        }
        if let Some(s) = self.files_screen {
            return self.files_draw(f, cx, s);
        }
        match self.page {
            Some(menu::Pick::About) => {
                return menu::about(
                    f,
                    cx,
                    b"Tasks",
                    tint::TASKS,
                    &[
                        b"Tasks, version 2 (tasks-rule0.md)",
                        b"Quick add reads dates, times, repeats, #lists, !priority",
                    ],
                );
            }
            Some(_) => {
                return menu::settings_page(
                    f,
                    cx,
                    b"Tasks",
                    tint::TASKS,
                    &SETTINGS,
                    &self.prefs,
                    self.set_focus,
                    &mut self.set_rows,
                );
            }
            None => {}
        }
        match self.view {
            // (the home screen's ring after the three-dot key, below)
            View::Home => self.home(f, cx),
            View::List(w) => {
                self.list(f, cx, w);
                let (t, n) = self.list_targets();
                self.focus.ring(f, t[..n].iter().copied());
            }
            View::Lists => {
                self.lists_view(f, cx);
                self.focus.ring(
                    f,
                    core::iter::once(ADD_LINE)
                        .chain(self.list_keys[..self.n_keys].iter().map(|k| k.0))
                        .chain(core::iter::once(menu::MORE))
                        .chain(core::iter::once(kit::foot_tab(TABS.len(), 0))),
                );
            }
        }
        if !self.typing {
            // The key is a target too (the home screen's D-pad walks hits).
            self.hits.add(menu::MORE, Hit::More);
            self.menu.key(f, cx);
        }
        // The home screen's ring once every target is in (the key joins
        // above), over the key's glass, under the menu's sheet (R775's
        // conformance check: the D-pad reached the key with no ring on it).
        if matches!(self.view, View::Home) {
            self.focus.ring(f, self.hits.rects());
        }
        if !self.typing {
            self.menu.draw(f, cx, &ACTIONS, b"Tasks");
        }
        if let Some((id, at)) = self.repeat_pick {
            self.repeat_sheet(f, cx, id, at);
        }
    }

    fn quick(&self) -> bool {
        self.rows_scroll.moving() && self.ticking.is_none()
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let _by = did::by(&e);
        // A repeat waiting for its typed phrase (the sheet's Typed...) is
        // dropped once the keyboard is put away without it: the next line
        // typed is a new task again, not that task's repeat.
        if !self.typing {
            self.repeat_for = None;
        }
        // The time pad takes everything while it is up.
        if let Some((id, mut pad)) = self.pad {
            use rp_app::timepad::Answer;
            return match pad.event(e) {
                Answer::Set(v) => {
                    self.pad = None;
                    self.set_time(cx, id, v.map(|m| m as u16));
                    Reply::Redraw
                }
                Answer::Cancel => {
                    self.pad = None;
                    Reply::Redraw
                }
                Answer::Redraw => {
                    self.pad = Some((id, pad));
                    Reply::Redraw
                }
                Answer::Nothing => Reply::Nothing,
            };
        }
        if self.page.is_some() {
            return self.settings_event(e, cx);
        }
        if let Some(s) = self.files_screen {
            return self.files_event(e, cx, s);
        }
        if let Some((id, at)) = self.repeat_pick {
            return self.repeat_event(e, cx, id, at);
        }
        if let Some(id) = self.note_for {
            return self.note_event(e, cx, id);
        }
        if let Some(id) = self.alert_pick {
            return match e {
                Event::Key(Key::SoftLeft | Key::SoftRight | Key::App) => {
                    self.alert_pick = None;
                    self.focus.clear();
                    Reply::Redraw
                }
                _ => match self.pick_at.event(e, &mut self.focus) {
                    Ok(menu::AlertTap::Ring(r)) => {
                        self.set_field(cx, id, tag::RING, Some(&[r]));
                        Reply::Redraw
                    }
                    Ok(menu::AlertTap::Tone(k)) => {
                        self.set_field(cx, id, tag::TONE, Some(&[k]));
                        self.sound = Some(k);
                        Reply::Redraw
                    }
                    Ok(menu::AlertTap::When(_)) => Reply::Nothing,
                    Err(r) => r,
                },
            };
        }
        if !self.typing {
            match self.menu.event(e) {
                menu::Answer::Not => {}
                menu::Answer::Nothing => return Reply::Nothing,
                menu::Answer::Redraw => return Reply::Redraw,
                menu::Answer::Picked(p) => return self.picked(p),
            }
        }
        if self.view == View::Lists {
            return self.lists_event(e, cx);
        }
        // The D-pad (R203): the arrows walk what is drawn, the centre taps
        // it (kit::Focus); typing keeps the keys.
        if let Event::Key(k) = e
            && !(self.typing && matches!(self.view, View::List(_)))
        {
            let list = matches!(self.view, View::List(_));
            let (t, n) = self.list_targets();
            // The first arrow lands on the screen's own things, not the
            // three-dot key above them (up from them reaches it, R412).
            let first = self.focus.rect().is_none();
            let not_more = |r: &Rect| !(first && *r == menu::MORE);
            let moved = match self.view {
                View::Home => self.focus.step(k, self.hits.rects().filter(not_more)),
                _ => self.focus.step(k, t[..n].iter().copied().filter(not_more)),
            };
            if moved {
                return Reply::Redraw;
            }
            // Past the rows shown: the list moves a row (R414), and the
            // next arrow finds the row that came in.
            if list && matches!(k, Key::Down | Key::Up) {
                let off = self.rows_scroll.offset();
                self.rows_scroll
                    .scroll
                    .set(if k == Key::Down { off + 50 } else { off - 50 });
                if self.rows_scroll.offset() != off {
                    return Reply::Redraw;
                }
            }
            // The centre on a task's row shows its actions (as a swipe
            // left does), which then take the arrows; on anything else it
            // taps.
            if k == Key::Enter
                && list
                && self.revealed.is_none()
                && let Some(&(_, id)) = self.rows_at[..self.n_rows]
                    .iter()
                    .find(|(r, _)| Some(*r) == self.focus.rect())
            {
                self.revealed = Some(id);
                self.focus.clear();
                return Reply::Redraw;
            }
            if k == Key::Enter
                && let Some((x, y)) = self.focus.point()
            {
                self.event(Event::PenDown { x, y }, cx);
                return self.event(Event::PenUp { x, y }, cx);
            }
        }
        match (e, self.view) {
            // The list follows the stylus up and down and flies on (R414);
            // a sideways swipe stays the row's.
            (Event::PenMove { .. } | Event::Tick, View::List(_))
                if self.rows_scroll.event(e, self.list_view, cx.ms)
                    == rp_app::scroll::Answer::Moved =>
            {
                if self.rows_scroll.moving() {
                    Reply::Animate
                } else {
                    Reply::Redraw
                }
            }
            (Event::PenDown { x, y }, View::List(_)) => {
                let _ = self.rows_scroll.event(e, self.list_view, cx.ms);
                self.focus.clear();
                self.down_y = Some(y);
                self.press = self.rows_at[..self.n_rows]
                    .iter()
                    .find(|(r, _)| r.contains_point(x, y))
                    .map(|&(_, id)| (x, id));
                Reply::Nothing
            }
            (Event::Tick, View::List(_)) => match self.ticking {
                Some((id, k)) if k >= 5 => {
                    self.ticking = None;
                    self.tick(cx, id);
                    Reply::Redraw
                }
                Some((id, k)) => {
                    self.ticking = Some((id, k + 1));
                    Reply::Animate
                }
                None => Reply::Nothing,
            },
            (Event::PenUp { x, y }, View::List(_)) => {
                if self.rows_scroll.event(e, self.list_view, cx.ms) == rp_app::scroll::Answer::Moved
                {
                    self.press = None;
                    self.down_y = None;
                    return if self.rows_scroll.moving() {
                        Reply::Animate
                    } else {
                        Reply::Redraw
                    };
                }
                let press = self.press.take();
                // A revealed row's actions.
                if let Some(id) = self.revealed {
                    // A step ticked, or the line to add one: the task
                    // stays open. An action, or a tap elsewhere, closes it.
                    let step = self.steps_at[..self.n_steps]
                        .iter()
                        .find(|s| s.0.contains_point(x, y))
                        .map(|s| (s.1, s.2));
                    if let Some((step, done)) = step {
                        let minute =
                            (date::start_of(cx.now.day) + u32::from(cx.now.minute)).to_le_bytes();
                        self.set_field(cx, step, tag::DONE, (!done).then_some(&minute[..]));
                        return Reply::Redraw;
                    }
                    if ADD_LINE.contains_point(x, y) {
                        self.typing = true;
                        return Reply::Redraw;
                    }
                    if self.repeat_key.contains_point(x, y) {
                        self.repeat_pick = Some((id, 0));
                        return Reply::Redraw;
                    }
                    if self.start_row.contains_point(x, y) {
                        if let Some(k) = (0..STARTS.len()).find(|&k| {
                            kit::chip(self.start_row, STARTS.len(), k).contains_point(x, y)
                        }) {
                            let day = [None, Some(0), Some(1), Some(7)][k]
                                .map(|d| ((cx.now.day + d) as u32).to_le_bytes());
                            self.set_field(cx, id, tag::START_DAY, day.as_ref().map(|d| &d[..]));
                        }
                        return Reply::Redraw;
                    }
                    if self.note_key.contains_point(x, y) {
                        self.write_note(cx, id);
                        return Reply::Redraw;
                    }
                    if self.private_key.contains_point(x, y) {
                        let on = self.tasks.iter().flatten().any(|t| t.id == id && t.private);
                        let yes = 1u32.to_le_bytes();
                        self.set_field(cx, id, tag::PRIVATE, (!on).then_some(&yes[..]));
                        return Reply::Redraw;
                    }
                    if self.copy_key.contains_point(x, y) {
                        if !self.copy(cx, id) {
                            self.said = "not copied: the store refused it";
                        }
                        return Reply::Redraw;
                    }
                    if self.time_keys[1].contains_point(x, y) {
                        self.alert_pick = Some(id);
                        self.focus.clear();
                        return Reply::Redraw;
                    }
                    if self.time_keys[0].contains_point(x, y) {
                        let time = self
                            .tasks
                            .iter()
                            .flatten()
                            .find(|t| t.id == id)
                            .and_then(|t| t.time);
                        self.pad = Some((id, rp_app::timepad::TimePad::clock(time, cx.clock12)));
                        return Reply::Redraw;
                    }
                    self.revealed = None;
                    self.typing = false;
                    self.line_n = 0;
                    if let Some(a) = self.actions.iter().position(|r| r.contains_point(x, y)) {
                        self.act(cx, id, a as u8);
                        did::did(did::b(5));
                    }
                    return Reply::Redraw;
                }
                self.down_y = None;
                // The done ones shown, or folded away.
                if self.done_row.is_some_and(|r| r.contains_point(x, y)) {
                    self.show_done = !self.show_done;
                    did::did(did::w(9));
                    self.first = 0;
                    self.n_pages = 0;
                    return Reply::Redraw;
                }
                // A swipe: right ticks, left shows the row's actions.
                if let Some((x0, id)) = press {
                    let dx = i32::from(x) - i32::from(x0);
                    if dx >= 70 {
                        did::did(did::b(5));
                        self.ticking = Some((id, 0));
                        return Reply::Animate;
                    }
                    if dx <= -70 {
                        self.revealed = Some(id);
                        return Reply::Redraw;
                    }
                }
                if ADD_LINE.contains_point(x, y) {
                    self.typing = true;
                    return Reply::Redraw;
                }
                let hit = self.boxes[..self.n_boxes]
                    .iter()
                    .find(|(r, _)| r.contains_point(x, y));
                if let Some(&(_, id)) = hit {
                    let done = self.tasks.iter().flatten().any(|t| t.id == id && t.done);
                    if done {
                        self.tick(cx, id);
                        return Reply::Redraw;
                    }
                    self.ticking = Some((id, 0));
                    return Reply::Animate;
                }
                // A touch on a task itself opens it: its actions, its time
                // and its steps (they opened only by a swipe to the left
                // or the D-pad's centre, which nothing on the screen said:
                // the user on the X51v, 2026-11-15, after the TIME row was
                // built).
                if let Some((_, id)) = press {
                    self.revealed = Some(id);
                    return Reply::Redraw;
                }
                Reply::Nothing
            }
            (Event::Key(Key::SoftRight) | Event::Done, View::List(_)) if self.typing => {
                if self.find {
                    self.typing = false;
                } else {
                    self.add_typed(cx);
                    // The keyboard's DONE puts it away, as its word says
                    // (R409: run today-0015's DONE added the task and left
                    // the keyboard up, so it seemed to do nothing); the Add
                    // softkey keeps it up for the next task.
                    if e == Event::Done {
                        self.typing = false;
                    }
                }
                Reply::Redraw
            }
            (Event::Key(Key::SoftRight), View::List(_)) => {
                self.typing = true;
                Reply::Redraw
            }
            (Event::PenUp { x, y }, View::Home) => match self.hits.at(x, y) {
                Some(Hit::More) => {
                    self.menu.open();
                    Reply::Redraw
                }
                Some(Hit::Lists) => {
                    self.view = View::Lists;
                    self.line_n = 0;
                    self.typing = false;
                    self.renaming = None;
                    self.ask_delete = None;
                    self.focus.clear();
                    Reply::Redraw
                }
                Some(Hit::List(which)) => {
                    self.view = View::List(which);
                    Reply::Redraw
                }
                Some(Hit::Tick(id)) => {
                    self.tick(cx, id);
                    Reply::Redraw
                }
                Some(Hit::Open(id)) => {
                    self.view = View::List(None);
                    self.revealed = Some(id);
                    Reply::Redraw
                }
                None => Reply::Nothing,
            },
            // The D-pad's centre opens Today (R203: the D-pad works in
            // every app).
            (Event::Key(Key::Enter), View::Home) => {
                self.view = View::List(None);
                Reply::Redraw
            }
            (Event::Key(Key::SoftLeft), View::Home) => Reply::Close,
            (Event::Key(Key::SoftLeft), _) => {
                if self.typing {
                    // (The search keeps its word: only the keyboard goes.)
                    self.typing = false;
                    if !self.find {
                        self.line_n = 0;
                    }
                } else {
                    if self.find {
                        self.find = false;
                        self.line_n = 0;
                    }
                    self.view = View::Home;
                }
                Reply::Redraw
            }
            (Event::Key(Key::SoftRight), View::Home) => {
                self.view = View::List(None);
                Reply::Redraw
            }
            (Event::Char(c), View::List(_)) => {
                rp_app::words::put(&mut self.line, &mut self.line_n, c);
                (self.first, self.n_pages) = (0, 0);
                Reply::Redraw
            }
            (Event::Delete, View::List(_)) if self.line_n > 0 => {
                rp_app::words::rub(&self.line, &mut self.line_n);
                (self.first, self.n_pages) = (0, 0);
                Reply::Redraw
            }
            _ => Reply::Nothing,
        }
    }

    fn keyboard(&self) -> Option<Field> {
        if self.note_for.is_some() {
            return Some(Field::Sentence);
        }
        match self.view {
            View::Lists => self.typing,
            View::List(_) => self.typing || (self.line_n > 0 && !self.find),
            View::Home => false,
        }
        .then_some(Field::Line)
    }
}

impl Tasks {
    /// What a stylus can tap in a list, for the D-pad: a row's actions
    /// while they show; else the add line, the rows, their tick boxes and
    /// the done row.
    fn list_targets(&self) -> ([Rect; 36], usize) {
        let mut t = [Rect::new(0, 0, 0, 0); 36];
        let mut n = 0;
        let mut add = |r: Rect| {
            if n < t.len() {
                t[n] = r;
                n += 1;
            }
        };
        if !self.typing {
            add(menu::MORE);
        }
        if self.revealed.is_some() {
            add(ADD_LINE);
            self.actions.iter().for_each(|&r| add(r));
            self.time_keys
                .iter()
                .filter(|r| r.w > 0)
                .for_each(|&r| add(r));
            add(self.repeat_key);
            (0..STARTS.len()).for_each(|k| add(kit::chip(self.start_row, STARTS.len(), k)));
            add(self.note_key);
            add(self.private_key);
            add(self.copy_key);
            self.steps_at[..self.n_steps].iter().for_each(|r| add(r.0));
        } else {
            add(ADD_LINE);
            self.rows_at[..self.n_rows].iter().for_each(|r| add(r.0));
            self.boxes[..self.n_boxes].iter().for_each(|r| add(r.0));
            if let Some(r) = self.done_row {
                add(r);
            }
        }
        (t, n)
    }

    /// The repeat sheet over the open task (R402): its rows named from the
    /// task's day, the rule it has lit, the D-pad's row ringed.
    fn repeat_sheet(&mut self, f: &mut Frame, cx: &Ctx, id: u32, at: u8) {
        let task = self.tasks.iter().flatten().find(|t| t.id == id).copied();
        let day = task.and_then(|t| t.due).unwrap_or(cx.now.day);
        let lit = cx
            .pim
            .and_then(|c| c.try_borrow().ok())
            .and_then(|g| {
                g.as_ref()
                    .and_then(|s| s.get(id))
                    .and_then(|r| r.num(tag::REPEAT))
            })
            .and_then(|v| rp_pim::repeat::Rule::unpack(v, day));
        let (x, w) = (MARGIN + 40, WIDE - 40);
        let top = 150u16;
        let h = 14 + REPEAT_CHOICES as u16 * 52;
        f.push(rp_app::Cmd::HGradient {
            r: Rect::new(0, 36, W, 568),
            left: kit::alpha(0xFF00_0000, 0x70),
            right: kit::alpha(0xFF00_0000, 0x70),
        });
        kit::panel(f, cx, Rect::new(x, top, w, h));
        for (k, slot) in self.repeat_rows.iter_mut().enumerate() {
            let r = Rect::new(x + 8, top + 8 + k as u16 * 52, w - 16, 46);
            let on = match (k, lit) {
                (0, None) => true,
                (k, Some(l)) => repeat_choice(k).is_some_and(|c| {
                    c.every == l.every && c.days == l.days && l.n == 1 && !l.after
                }),
                _ => false,
            };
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
            let mut name = [0u8; 40];
            let n = repeat_name(k, day, &mut name);
            let note: &[u8] = match k {
                0 => b"once, on its day",
                2 => b"Monday to Friday",
                3 => b"its own day, each week",
                4 => b"its own date",
                6 => b"\"every other mon\", \"every 3 days\"",
                _ => b"",
            };
            let ty = if note.is_empty() { r.y + 29 } else { r.y + 20 };
            kit::text(f, r.x + 14, ty, cx.fonts.ui, TEXT, &name[..n]);
            if !note.is_empty() {
                kit::text(f, r.x + 14, r.y + 39, cx.fonts.label, DIM, note);
            }
            *slot = r;
        }
        self.focus
            .ring(f, core::iter::once(self.repeat_rows[usize::from(at)]));
    }

    /// The repeat sheet's events: a row picked by the stylus or the D-pad,
    /// Back closes it.
    fn repeat_event(&mut self, e: Event, cx: &Ctx, id: u32, at: u8) -> Reply {
        let last = REPEAT_CHOICES as u8 - 1;
        let k = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.repeat_pick = None;
                return Reply::Redraw;
            }
            Event::Key(Key::Down) => {
                self.repeat_pick = Some((id, (at + 1).min(last)));
                return Reply::Redraw;
            }
            Event::Key(Key::Up) => {
                self.repeat_pick = Some((id, at.saturating_sub(1)));
                return Reply::Redraw;
            }
            Event::Key(Key::Enter) => usize::from(at),
            Event::PenUp { x, y } => {
                match self.repeat_rows.iter().position(|r| r.contains_point(x, y)) {
                    Some(k) => k,
                    None => return Reply::Nothing,
                }
            }
            _ => return Reply::Nothing,
        };
        self.repeat_pick = None;
        if k == REPEAT_CHOICES - 1 {
            // Typed...: the add line with "every " in it, for this task.
            let start = b"every ";
            self.line[..start.len()].copy_from_slice(start);
            self.line_n = start.len();
            self.typing = true;
            self.repeat_for = Some(id);
        } else {
            self.set_repeat(cx, id, repeat_choice(k));
        }
        Reply::Redraw
    }

    /// Task `id`'s repeat set to `rule` (`None`: it doesn't repeat),
    /// counted from its day; a task with no day is today's from then.
    fn set_repeat(&mut self, cx: &Ctx, id: u32, rule: Option<rp_pim::repeat::Rule>) {
        let Some(t) = self.tasks.iter().flatten().find(|t| t.id == id).copied() else {
            return;
        };
        let Some(r) = rule else {
            self.set_field(cx, id, tag::REPEAT, None);
            return;
        };
        let day = t.due.unwrap_or(cx.now.day);
        if t.due.is_none() {
            self.set_field(cx, id, tag::DUE, Some(&(day as u32).to_le_bytes()));
        }
        self.set_field(cx, id, tag::REPEAT, Some(&r.pack(day).to_le_bytes()));
    }

    /// The time pad up on `minutes`, on the 12- or 24-hour clock (the
    /// previews: on the device a touch on a task's TIME row brings it).
    pub fn show_time_pad(&mut self, minutes: Option<u16>, clock12: bool) {
        self.pad = Some((0, rp_app::timepad::TimePad::clock(minutes, clock12)));
    }

    /// Task `id`'s time set to `minutes` from midnight (`None`: no time).
    /// A task with no day is today's from then.
    fn set_time(&mut self, cx: &Ctx, id: u32, minutes: Option<u16>) {
        let Some(t) = self.tasks.iter().flatten().find(|t| t.id == id).copied() else {
            return;
        };
        let Some(m) = minutes else {
            self.set_field(cx, id, tag::REMIND_AT, None);
            return;
        };
        let day = t.due.unwrap_or(cx.now.day);
        if t.due.is_none() {
            self.set_field(cx, id, tag::DUE, Some(&(day as u32).to_le_bytes()));
        }
        let at = (date::start_of(day) + u32::from(m)).to_le_bytes();
        self.set_field(cx, id, tag::REMIND_AT, Some(&at));
        // How it rings, from Settings (R411).
        self.set_field(cx, id, tag::RING, Some(&[self.prefs[0]]));
        self.set_field(cx, id, tag::TONE, Some(&[self.prefs[1]]));
    }
}

#[cfg(test)]
mod tests;
