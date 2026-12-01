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

use rp_app::menu::{Action, Menu};
use rp_app::{Argb, Ctx, Event, Frame, MARGIN, Program, Rect, Reply};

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
/// The opened task's REPEAT row as Tasks draws it (R402, built), tapped to
/// bring its sheet.
pub const REPEAT_ROW: Rect = Rect::new(MARGIN + 60, TIME_ROW_Y + 50, 120, 30);
/// The first task's row in the sample list (tapped to open it).
pub const TASK_ROW: Rect = Rect::new(MARGIN + 60, 240, 200, 36);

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
