//! Tasks' files (R506; wm-compat.md W1): an iCalendar file of to-dos read
//! from the card or the PC into a list, and every task written out as one
//! `.ics`, through the apps' shared file list ([`rp_app::files`]).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile wrote no file of its
//! tasks (ActiveSync carried them to Outlook); Outlook exports a task only
//! inside a meeting request; Apple Reminders imports into the list the
//! user is in and keeps doubles. Ours reads the chosen file into a list
//! named after it (made if there is room, its own colour: shown, kept or
//! deleted as one), leaves out a task already kept (the same UID, or with
//! none the same title and due day) and says how many, joins each step to
//! its task by `RELATED-TO` (a file's order doesn't matter), and keeps
//! every line it doesn't show whole for the way back (`rp_pim::todo`).
//! The export is written a piece at a time from the store, never held.

use rp_app::did;
use rp_app::files::{self, Files, From, Got};
use rp_app::kit::tint;
use rp_app::{Ctx, Event, Frame, Key, Rect, Reply, Text};
use rp_pim::date;
use rp_pim::store::{Kind, Store, tag};
use rp_pim::todo::{self, Fields, Todo};

use super::Tasks;

/// The files' screen shown over the tasks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    /// The card's and the PC's `.ics` files, one to read.
    Import,
    /// Where to write every task.
    Export,
}

/// The export under way: how far it has been sent (the record and the
/// byte it starts at), the store's change count it was counted at (a
/// change in between stops it), its moment.
#[derive(Clone, Copy, Debug)]
pub struct Export {
    rec: usize,
    rec_at: usize,
    changes: u32,
    stamp: i64,
}

/// The file list's foot.
const FOOT: u16 = 520;

/// What a list made from a file is called: the file's name without its
/// `.ics`, cut to a list name's 24 bytes.
fn list_name(file: &[u8]) -> &[u8] {
    let stem = file
        .len()
        .checked_sub(4)
        .filter(|&k| file[k..].eq_ignore_ascii_case(b".ics"))
        .map_or(file, |k| &file[..k]);
    &stem[..stem.len().min(24)]
}

/// The record holding a task with this UID, if one is kept.
fn by_uid(store: &Store<'_>, uid: &[u8]) -> Option<u32> {
    if uid.is_empty() {
        return None;
    }
    store
        .all(Kind::Task)
        .find(|r| r.text(tag::UID) == uid)
        .map(|r| r.id)
}

/// Whether `t` is kept already: its UID, or with none its title and due
/// day.
fn kept(store: &Store<'_>, t: &Todo) -> bool {
    if !t.uid.get().is_empty() {
        return by_uid(store, t.uid.get()).is_some();
    }
    let due = t.due.map(|d| d as u32);
    store
        .all(Kind::Task)
        .any(|r| r.text(tag::TITLE) == t.title.get() && r.num(tag::DUE) == due)
}

/// Every task as a file, from record `from` (0: the calendar's head
/// first), into `sink` (the record to start from to write these bytes
/// again, `usize::MAX` for the end, and the bytes) until it answers
/// false; the end after the last.
fn emit_from(
    store: &Store<'_>,
    work: &mut Todo,
    from: usize,
    stamp: i64,
    utc_offset: i32,
    sink: &mut dyn FnMut(usize, &[u8]) -> bool,
) {
    let mut go = true;
    if from == 0 {
        rp_pim::ics::head(&[], |b| go = go && sink(0, b));
    }
    for (k, r) in store.all(Kind::Task).enumerate().skip(from) {
        if !go {
            return;
        }
        todo::read_into(&r, work);
        // Its list goes out as a category too (Outlook's way of filing
        // it), unless one of its categories names it already.
        if let Some(l) = r.num(tag::LIST).and_then(|l| store.get(l)) {
            let name = l.text(tag::NAME);
            let has = work
                .categories
                .get()
                .split(|&b| b == b'\n')
                .any(|c| c.eq_ignore_ascii_case(name));
            if !name.is_empty() && !has {
                if !work.categories.is_empty() {
                    work.categories.push(b"\n");
                }
                work.categories.push(name);
            }
        }
        // A step's task, by the task's UID (or the one its id gives it).
        if let Some(p) = r.num(tag::PARENT).and_then(|p| store.get(p)) {
            let u = p.text(tag::UID);
            if u.is_empty() {
                let mut d = [0u8; 10];
                let n = digits(p.id, &mut d);
                work.parent.push(&d[10 - n..]);
                work.parent.push(b"@retropane.local");
            } else {
                work.parent.push(u);
            }
        }
        todo::write(work, r.id, stamp, utc_offset, |b| go = go && sink(k, b));
    }
    if go {
        rp_pim::ics::tail(|b| {
            sink(usize::MAX, b);
        });
    }
}

/// `v`'s digits at the end of `out`, how many.
fn digits(mut v: u32, out: &mut [u8; 10]) -> usize {
    let mut n = 0;
    loop {
        n += 1;
        out[10 - n] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            return n;
        }
    }
}

impl Tasks {
    /// The files' screen opened from the menu.
    pub(crate) fn open_files(&mut self, s: Screen) {
        self.files_screen = Some(s);
        self.focus.clear();
        match s {
            Screen::Import => self.files.list(),
            Screen::Export => self.files.status = Text::EMPTY,
        }
    }

    /// The files' screen drawn.
    pub(crate) fn files_draw(&mut self, f: &mut Frame, cx: &Ctx, s: Screen) {
        match s {
            Screen::Import => {
                self.files.draw(
                    f,
                    cx,
                    b"Import tasks",
                    rp_app::kit::tagline(b".ics files on the card and your PC"),
                    tint::TASKS,
                    &[
                        b"No .ics file on the card or the PC yet.",
                        b"Put one in the card's RetroPane folder,",
                        b"or in Documents\\RetroPane on your PC.",
                    ],
                    FOOT,
                );
                self.focus.ring(f, self.files.targets());
            }
            Screen::Export => {
                let name = files::export_name(b"Tasks", cx.now.day, b"ics");
                self.files.draw_export(
                    f,
                    cx,
                    b"Export tasks",
                    rp_app::kit::tagline(b"every task, as an iCalendar file"),
                    tint::TASKS,
                    name.get(),
                );
                self.focus
                    .ring(f, [files::TO_CARD, files::TO_PC].into_iter());
            }
        }
    }

    /// An event on the files' screen: Back leaves it, the D-pad walks its
    /// rows or keys (the centre taps), the stylus scrolls and taps.
    pub(crate) fn files_event(&mut self, e: Event, cx: &Ctx, s: Screen) -> Reply {
        if let Event::Key(k) = e {
            if matches!(k, Key::SoftLeft | Key::App) {
                self.files_screen = None;
                self.focus.clear();
                return Reply::Redraw;
            }
            let moved = match s {
                Screen::Import => self.focus.step(k, self.files.targets()),
                Screen::Export => self
                    .focus
                    .step(k, [files::TO_CARD, files::TO_PC].into_iter()),
            };
            if moved {
                return Reply::Redraw;
            }
            if k == Key::Enter
                && let Some((x, y)) = self.focus.point()
            {
                self.files_event(Event::PenDown { x, y }, cx, s);
                return self.files_event(Event::PenUp { x, y }, cx, s);
            }
            return Reply::Nothing;
        }
        match s {
            Screen::Import => self.files.event(e, cx).unwrap_or(Reply::Nothing),
            Screen::Export => match e {
                Event::PenUp { x, y } => match Files::export_tap(x, y) {
                    Some(to) if self.files.putting().is_none() => {
                        self.start_export(cx, to);
                        Reply::Redraw
                    }
                    _ => Reply::Nothing,
                },
                _ => Reply::Nothing,
            },
        }
    }

    /// An answer to the files' question.
    pub(crate) fn files_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        if let Got::File(b) = self.files.answer(ok, body) {
            self.import(b, cx);
        }
        Reply::Redraw
    }

    /// The list a file's tasks go into: one of its name, else a new one
    /// (eight at most: then the first). Its record.
    fn list_for(&mut self, store: &mut Store<'_>, name: &[u8]) -> Option<u32> {
        if let Some(r) = store.all(Kind::List).find(|r| r.text(tag::NAME) == name) {
            return Some(r.id);
        }
        let n = store.all(Kind::List).count();
        if n < self.lists.len() && !name.is_empty() {
            let c = (n as u32 % 8).to_le_bytes();
            if let Ok(id) = store.put(Kind::List, None, &[(tag::NAME, name), (tag::COLOUR, &c)]) {
                return Some(id);
            }
        }
        store.all(Kind::List).next().map(|r| r.id)
    }

    /// A file read in: every to-do not kept already into the file's list,
    /// then each step joined to its task by UID.
    pub(crate) fn import(&mut self, body: &[u8], cx: &Ctx) {
        self.ensure_lists(cx);
        let Some(mut guard) = cx.pim.and_then(|c| c.try_borrow_mut().ok()) else {
            self.files.status = Text::of(b"The tasks are busy: try again");
            return;
        };
        let Some(store) = guard.as_mut() else {
            self.files.status = Text::of(b"No tasks store (the card not read)");
            return;
        };
        let chosen = self.files.chosen;
        let list = self.list_for(store, list_name(chosen.get()));
        let li = list.map(u32::to_le_bytes);
        let (mut added, mut had, mut refused) = (0usize, 0usize, 0usize);
        todo::each(body, cx.utc_offset, |t| {
            if kept(store, t) {
                had += 1;
                return true;
            }
            let f = Fields::of(t);
            let l = f.list(t);
            // A category naming one of the lists files it there (Outlook
            // and Windows Mobile's categories are our coloured lists);
            // else the list the file was read into.
            let by_cat = t
                .categories
                .get()
                .split(|&b| b == b'\n')
                .filter(|c| !c.is_empty())
                .find_map(|c| {
                    store
                        .all(Kind::List)
                        .find(|r| r.text(tag::NAME).eq_ignore_ascii_case(c))
                        .map(|r| r.id.to_le_bytes())
                });
            let mut all: [(u8, &[u8]); 13] = [(tag::LIST, &[]); 13];
            all[..12].copy_from_slice(&l);
            if let Some(li) = by_cat.as_ref().or(li.as_ref()) {
                all[12] = (tag::LIST, li);
            }
            match store.put(Kind::Task, None, &all) {
                Ok(_) => added += 1,
                Err(_) => refused += 1,
            }
            true
        });
        // The steps: each to-do naming a task, joined once both are kept.
        todo::each(body, cx.utc_offset, |t| {
            if t.parent.get().is_empty() {
                return true;
            }
            if let (Some(child), Some(parent)) =
                (by_uid(store, t.uid.get()), by_uid(store, t.parent.get()))
                && child != parent
            {
                let _ = store.change(child, &[(tag::PARENT, &parent.to_le_bytes())]);
            }
            true
        });
        drop(guard);
        self.seen = None;
        let mut s = Text::<48>::EMPTY;
        let mut d = [0u8; 10];
        let mut num = |s: &mut Text<48>, v: usize| {
            let n = digits(v as u32, &mut d);
            s.push(&d[10 - n..]);
        };
        num(&mut s, added);
        s.push(if added == 1 {
            b" task added"
        } else {
            b" tasks added"
        });
        if had > 0 {
            s.push(b", ");
            num(&mut s, had);
            s.push(b" kept already");
        }
        if refused > 0 {
            s.push(b", ");
            num(&mut s, refused);
            s.push(b" refused (full)");
        }
        self.files.status = s;
        if added > 0 {
            did::stored(did::w(18));
        }
        self.said = if refused > 0 {
            "import: some refused"
        } else {
            "import: done"
        };
    }

    /// Every task counted and sent to `to`.
    fn start_export(&mut self, cx: &Ctx, to: From) {
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return;
        };
        let Some(store) = guard.as_ref() else { return };
        let stamp = i64::from(date::start_of(cx.now.day)) + i64::from(cx.now.minute);
        let mut len = 0;
        emit_from(
            store,
            &mut self.work,
            0,
            stamp,
            cx.utc_offset,
            &mut |_, b| {
                len += b.len();
                true
            },
        );
        self.export = Some(Export {
            rec: 0,
            rec_at: 0,
            changes: store.changes(),
            stamp,
        });
        drop(guard);
        let name = files::export_name(b"Tasks", cx.now.day, b"ics");
        self.files.put(to, len, name.get());
    }

    /// The export's bytes from `at` into `out` ([`rp_app::Program::net_body`]).
    pub(crate) fn files_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        let (Some(mut x), Some(len)) = (self.export, self.files.putting()) else {
            return 0;
        };
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return 0;
        };
        let Some(store) = guard.as_ref() else {
            return 0;
        };
        if store.changes() != x.changes || at >= len {
            return 0;
        }
        if at < x.rec_at {
            x.rec = 0;
            x.rec_at = 0;
        }
        let room = out.len();
        let (mut n, mut pos, mut first) = (0, x.rec_at, (x.rec, x.rec_at));
        emit_from(
            store,
            &mut self.work,
            x.rec,
            x.stamp,
            cx.utc_offset,
            &mut |k, b| {
                if pos < at && k > first.0 && k != usize::MAX {
                    first = (k, pos);
                }
                for &c in b {
                    if pos >= at && pos - at < room {
                        out[pos - at] = c;
                        n = n.max(pos - at + 1);
                    }
                    pos += 1;
                }
                pos < at + room
            },
        );
        x.rec = first.0;
        x.rec_at = first.1;
        self.export = Some(x);
        n
    }

    /// The files' screen's targets, for the emulator's walk.
    pub fn files_targets_for_test(&self) -> impl Iterator<Item = Rect> + '_ {
        self.files.targets()
    }
}

#[cfg(test)]
mod tests {
    use super::list_name;

    #[test]
    fn a_files_list_is_named_after_it() {
        assert_eq!(list_name(b"Work.ics"), b"Work");
        assert_eq!(list_name(b"home.ICS"), b"home");
        assert_eq!(list_name(b"notes"), b"notes");
        assert_eq!(list_name(b".ics"), b"");
        assert_eq!(list_name(b"a very long file name indeed.ics").len(), 24);
    }
}
