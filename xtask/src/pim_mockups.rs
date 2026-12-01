//! R401-R404 (the apps kit's steps that couldn't be followed, R400): the
//! ways each row names, for the owner's answer to question 7. Each is the
//! real app drawn by its own code with the concept's part drawn over it by
//! the kit (glass panels, gel keys, the blue glow), so what is shown is
//! what the X51v draws; R401 and R404 are the apps as built (R412's
//! three-dot menu already reaches both).
//!
//! Iterate, don't imitate (rule 0):
//! - **A repeat (R402).** Windows Mobile 5's Tasks: Edit > Occurs, a full
//!   form (Once, Every week, Every month, Every year; "Edit pattern" for
//!   the rest). Microsoft To Do and Google Tasks: a "Repeat" row in the
//!   task's details (Daily, Weekdays, Weekly, Monthly, Yearly, Custom).
//!   Apple Reminders: typed in the quick line ("every Tuesday") and a
//!   Repeat row in the details. Ours: both doors, as Apple does but
//!   cheaper: the typed phrase stays (`rp_pim::repeat::phrase`, 0 taps)
//!   and the hint says so; the opened row gets REPEAT beside TIME, one tap
//!   to a glass sheet of the five common patterns (each named from the
//!   task's own day: "Every Friday", not "Weekly") with "Typed..." for
//!   any other the phrase reader takes. No new form, no new storage: the
//!   same rule the phrase writes.
//! - **Import on Notes' home (R403).** Windows Mobile 5's Notes: none
//!   (files came in by ActiveSync). Google Keep and Apple Notes: Import
//!   lives in the app's menu on its home, making new notes. Ours: the
//!   home's three-dot menu (R412's one way in) gets New note and Import,
//!   Import making a new note from the file, so nothing is ever typed
//!   over by an import.

use rp_app::kit::{self, DIM, KeyState, TEXT};
use rp_app::menu::{Action, Menu};
use rp_app::{Argb, Ctx, Event, Frame, MARGIN, Program, Rect, Reply, WIDE};

/// The real app with a concept part drawn over it.
pub struct Concept<P: Program> {
    pub inner: P,
    pub over: fn(&mut Frame, &Ctx),
}

impl<P: Program> Program for Concept<P> {
    fn title(&self) -> &'static str {
        self.inner.title()
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        self.inner.softkeys()
    }
    fn accent(&self) -> Option<Argb> {
        self.inner.accent()
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.inner.draw(f, cx);
        (self.over)(f, cx);
    }
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.inner.event(e, cx)
    }
}

/// Where the opened task's TIME row sits in the preview (the first task's,
/// revealed by a tap: [`TASK_ROW`]).
const TIME_ROW_Y: u16 = 288;
/// The first task's row in the sample list (tapped to open it).
pub const TASK_ROW: Rect = Rect::new(MARGIN + 60, 240, 200, 36);

/// R402 A: REPEAT under TIME in an opened task, its value named from the
/// task's own day.
pub fn repeat_row(f: &mut Frame, cx: &Ctx) {
    let r = Rect::new(MARGIN + 30, TIME_ROW_Y + 44, WIDE - 30, 40);
    kit::panel(f, cx, r);
    kit::text(f, r.x + 12, r.y + 26, cx.fonts.label, DIM, b"REPEAT");
    kit::text(f, r.x + 86, r.y + 27, cx.fonts.ui, TEXT, b"Every Friday");
    let a = Rect::new(r.right() - 112, r.y + 4, 108, 32);
    kit::key(f, cx, a, KeyState::On);
    kit::centred(f, a, a.y + 21, cx.fonts.label, TEXT, b"REPEAT...");
}

/// R402 B: the repeat sheet up from REPEAT..., the five common patterns
/// named from the task's day, "Typed..." for any other phrase.
pub fn repeat_sheet(f: &mut Frame, cx: &Ctx) {
    repeat_row(f, cx);
    let rows: [(&[u8], &[u8]); 7] = [
        (b"Never", b"once, on its day"),
        (b"Every day", b""),
        (b"Every weekday", b"Monday to Friday"),
        (b"Every Friday", b"its own day, each week"),
        (b"Every month on the 4th", b"its own date"),
        (b"Every year on Dec 4", b""),
        (b"Typed...", b"\"every other mon\", \"every 3 days\""),
    ];
    let (x, w) = (MARGIN + 40, WIDE - 40);
    let y = 150u16;
    let h = 14 + rows.len() as u16 * 52;
    f.push(rp_app::Cmd::HGradient {
        r: Rect::new(0, 36, 480, 568),
        left: kit::alpha(0xFF00_0000, 0x70),
        right: kit::alpha(0xFF00_0000, 0x70),
    });
    kit::panel(f, cx, Rect::new(x, y, w, h));
    for (k, (word, note)) in rows.iter().enumerate() {
        let r = Rect::new(x + 8, y + 8 + k as u16 * 52, w - 16, 46);
        kit::key(f, cx, r, if k == 3 { KeyState::On } else { KeyState::Rest });
        let ty = if note.is_empty() { r.y + 29 } else { r.y + 20 };
        kit::text(f, r.x + 14, ty, cx.fonts.ui, TEXT, word);
        if !note.is_empty() {
            kit::text(f, r.x + 14, r.y + 39, cx.fonts.label, DIM, note);
        }
    }
}

/// R402 C: the add line's hint naming "every" (the typed way).
pub fn repeat_hint(f: &mut Frame, cx: &Ctx) {
    // Over the add line as the app draws it (its panel and words).
    let r = Rect::new(MARGIN, 117, WIDE, 38);
    kit::panel(f, cx, r);
    kit::fitted(
        f,
        r.x + 12,
        r.y + 25,
        cx.fonts.ui,
        TEXT,
        b"+ Add a task: Pay rent every fri 3pm !",
        WIDE - 24,
    );
}

/// R403: Notes' home menu with New note and Import (a new note from the
/// file), then Settings and About as in every app.
pub fn notes_home_menu(f: &mut Frame, cx: &Ctx) {
    let actions = [
        Action::new(b"New note", b"typed or written by pen"),
        Action::new(b"Import a file", b"from the card, as a new note"),
    ];
    let mut m = Menu::default();
    m.open();
    m.draw(f, cx, &actions, b"Notes");
}
