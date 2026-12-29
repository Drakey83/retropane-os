//! iCalendar to-dos (RFC 5545 VTODO) read and written: Tasks' records as
//! Outlook, Windows Mobile's Tasks (through ActiveSync's Outlook) and
//! every CalDAV server keep them (docs/design/wm-compat.md W1).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile wrote no file of its
//! tasks (ActiveSync carried them to Outlook); Outlook exports a task only
//! inside a meeting request; Apple Reminders and Thunderbird write VTODO
//! but drop what they don't show. Ours reads and writes VTODO in the same
//! one pass with a 256-byte line as events ([`crate::ics`]), maps what the
//! store keeps (title, notes, due day and time, start day, priority,
//! done, repeats, "after done", categories, a step's task) and keeps every
//! other line whole ([`crate::keep`]), so a task from Outlook or a WM
//! device goes out again with all it came with. **Why ours wins:** the
//! others lose fields on a round trip; ours loses none, in a few hundred
//! bytes of code and no allocation.
//!
//! Every file is hostile input (security.md): bounded lines, no count or
//! offset trusted, a malformed to-do left out, never a panic.

use crate::date;
use crate::ics::{Lines, digits, put_rule, put_time, rrule, time, unescape};
use crate::keep::{self, Kept};
use crate::net::Short;
use crate::repeat::Rule;
use crate::store::{Kind, Store, tag};
use crate::vcard::Folder;

/// One to-do read from a file, or to be written as one. Times are the
/// device's wall time, minutes from 1970 (a time in UTC is moved by the
/// offset the reader is given).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Todo {
    /// SUMMARY.
    pub title: Short<64>,
    /// DESCRIPTION.
    pub note: Short<256>,
    /// The day it is due (DUE's date).
    pub due: Option<i32>,
    /// The time it is due, when DUE had one, or an alarm at a set time
    /// (the store's remind-at: a task's time is its reminder).
    pub at: Option<u32>,
    /// The day it starts (DTSTART).
    pub start: Option<i32>,
    /// Tasks' flag: 0 none, 1 low, 2 medium, 3 high ([`priority_of`]).
    pub priority: u8,
    /// When it was completed (STATUS:COMPLETED with its COMPLETED time).
    pub done: Option<u32>,
    /// How it repeats; [`Rule::after`] for Windows Mobile's "regenerate"
    /// (after done).
    pub rule: Option<Rule>,
    /// Its UID.
    pub uid: Short<96>,
    /// The UID of the task it is a step of (RELATED-TO).
    pub parent: Short<96>,
    /// Categories, one name a line.
    pub categories: Short<128>,
    /// Private (CLASS PRIVATE or CONFIDENTIAL; written back as PRIVATE,
    /// the one private Windows Mobile and Outlook's tasks know).
    pub private: bool,
    /// The lines the store doesn't map (percent done, a rule it can't
    /// hold), kept whole.
    pub keep: Kept,
}

impl Default for Todo {
    fn default() -> Self {
        Self::new()
    }
}

impl Todo {
    /// An empty to-do.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            title: Short::new(),
            note: Short::new(),
            due: None,
            at: None,
            start: None,
            priority: 0,
            done: None,
            rule: None,
            uid: Short::new(),
            parent: Short::new(),
            categories: Short::new(),
            private: false,
            keep: Kept::new(),
        }
    }
}

/// The X- line that marks a repeat as "after done" (Windows Mobile's and
/// Exchange ActiveSync's Regenerate; iCal has no word for it).
const REGENERATE: &[u8] = b"X-RETROPANE-REGENERATE";

/// iCal's PRIORITY as Tasks' flag. RFC 5545 has 1-4 high, 5 medium, 6-9
/// low; Outlook and Windows Mobile write 5 for "Normal" on every task, so
/// 5 is no flag here (else every imported task would show one), and Tasks'
/// own medium is written as 4 (read back as medium). Claude's call: a task
/// from Outlook shows as Outlook showed it, and every flag of ours comes
/// back as it went out.
#[must_use]
pub fn priority_of(v: &[u8]) -> u8 {
    match v {
        [b'1'..=b'3'] => 3,
        b"4" => 2,
        [b'6'..=b'9'] => 1,
        _ => 0,
    }
}

/// Tasks' flag as iCal's PRIORITY ([`priority_of`]); none for no flag.
#[must_use]
pub fn priority_word(flag: u8) -> Option<&'static [u8]> {
    match flag {
        1 => Some(b"9"),
        2 => Some(b"4"),
        3.. => Some(b"1"),
        0 => None,
    }
}

/// A time of the file as the device's wall minutes: a UTC one moved by
/// `utc_offset` (minutes east).
fn wall(v: &[u8], utc_offset: i32) -> Option<(u32, bool)> {
    let (t, date_only, utc) = time(v)?;
    let t = if utc {
        u32::try_from(i64::from(t) + i64::from(utc_offset)).ok()?
    } else {
        t
    };
    Some((t, date_only))
}

/// Each to-do of `text` handed to `take` until it answers false; times in
/// UTC moved by `utc_offset` (minutes east of UTC) to wall time.
pub fn each(text: &[u8], utc_offset: i32, mut take: impl FnMut(&Todo) -> bool) {
    each_dyn(text, utc_offset, &mut take);
}

#[inline(never)]
fn each_dyn(text: &[u8], utc_offset: i32, take: &mut dyn FnMut(&Todo) -> bool) {
    let mut lines = Lines {
        text,
        at: 0,
        from: 0,
    };
    let mut buf = [0u8; 256];
    let mut cur: Option<Todo> = None;
    let mut rr: Short<128> = Short::new();
    let mut rr_raw: &[u8] = &[];
    let mut regenerate = false;
    let mut completed = false;
    let mut stamp: Option<u32> = None;
    let mut alarm = false;
    while let Some(line) = lines.next_into(&mut buf) {
        let Some(colon) = line.iter().position(|&c| c == b':') else {
            continue;
        };
        let (name, value) = (&line[..colon], &line[colon + 1..]);
        let key = &name[..name.iter().position(|&c| c == b';').unwrap_or(name.len())];
        if key == b"BEGIN" && value == b"VTODO" {
            cur = Some(Todo::new());
            rr.clear();
            rr_raw = &[];
            (regenerate, completed, stamp, alarm) = (false, false, None, false);
            continue;
        }
        let Some(t) = cur.as_mut() else {
            continue;
        };
        match key {
            b"BEGIN" if value == b"VALARM" => alarm = true,
            b"END" if value == b"VALARM" => alarm = false,
            b"END" if value == b"VTODO" => {
                let mut t = cur.take().unwrap_or_default();
                if completed && t.done.is_none() {
                    // Done, no time said: done when the file was made.
                    t.done = Some(stamp.unwrap_or(0));
                }
                if !rr.is_empty() {
                    let from = t.due.or(t.start).unwrap_or(0);
                    t.rule = rrule(rr.get(), from).map(|mut r| {
                        if regenerate {
                            r.after = true;
                            r.days = 0;
                        }
                        r
                    });
                    if t.rule.is_none() {
                        let _ = keep::carry(&mut t.keep, rr_raw);
                    }
                }
                if (!t.title.is_empty() || !t.note.is_empty() || t.due.is_some()) && !take(&t) {
                    return;
                }
            }
            _ if alarm => {
                // An alarm at a set time is the store's remind-at; one
                // relative to the due time is the due time's own.
                if key == b"TRIGGER"
                    && crate::ics::param(name, b"VALUE") == Some(b"DATE-TIME")
                    && let Some((m, false)) = wall(value, utc_offset)
                    && t.at.is_none()
                {
                    t.at = Some(m);
                }
            }
            b"SUMMARY" => unescape(value, b' ', &mut t.title),
            b"DESCRIPTION" => unescape(value, b'\n', &mut t.note),
            b"DUE" => {
                if let Some((m, date_only)) = wall(value, utc_offset) {
                    t.due = Some(date::day_of(m));
                    if !date_only {
                        t.at = Some(m);
                    }
                }
            }
            b"DTSTART" => {
                if let Some((m, _)) = wall(value, utc_offset) {
                    t.start = Some(date::day_of(m));
                }
            }
            b"PRIORITY" => t.priority = priority_of(value),
            b"STATUS" if value == b"COMPLETED" => completed = true,
            b"COMPLETED" => {
                if let Some((m, _)) = wall(value, utc_offset) {
                    t.done = Some(m);
                    completed = true;
                }
            }
            b"DTSTAMP" => stamp = wall(value, utc_offset).map(|(m, _)| m),
            b"RRULE" => {
                rr.clear();
                rr.push(value);
                rr_raw = lines.raw();
            }
            k if k == REGENERATE => regenerate = value == b"1",
            b"UID" if t.uid.is_empty() => unescape(value, b' ', &mut t.uid),
            b"RELATED-TO"
                if t.parent.is_empty()
                    && crate::ics::param(name, b"RELTYPE").is_none_or(|v| v == b"PARENT") =>
            {
                unescape(value, b' ', &mut t.parent);
            }
            b"CATEGORIES" => keep::categories_read(value, &mut t.categories),
            b"CLASS" => t.private = matches!(value, b"PRIVATE" | b"CONFIDENTIAL"),
            // Everything else (percent done, Outlook's own
            // lines) kept as it came (wm-compat.md rule 1).
            _ => {
                let _ = keep::carry(&mut t.keep, lines.raw());
            }
        }
    }
}

/// One to-do written as a VTODO (between [`crate::ics::head`] and
/// [`crate::ics::tail`]); `id` makes its UID when it came with none;
/// `stamp` the export's moment and `utc_offset` the device's (minutes
/// east), for the times iCal wants in UTC.
pub fn write(t: &Todo, id: u32, stamp: i64, utc_offset: i32, mut out: impl FnMut(&[u8])) {
    write_dyn(t, id, stamp, utc_offset, &mut out);
}

#[inline(never)]
fn write_dyn(t: &Todo, id: u32, stamp: i64, utc_offset: i32, out: &mut dyn FnMut(&[u8])) {
    let mut f = Folder { out, col: 0 };
    f.put(b"BEGIN:VTODO");
    f.end();
    f.put(b"UID:");
    if t.uid.is_empty() {
        digits(&mut f, id, 1);
        f.put(b"@retropane.local");
    } else {
        f.escaped(t.uid.get());
    }
    f.end();
    f.put(b"DTSTAMP:");
    put_time(&mut f, stamp, true);
    f.put(b"Z");
    f.end();
    f.put(b"SUMMARY:");
    f.escaped(t.title.get());
    f.end();
    if !t.note.is_empty() {
        f.put(b"DESCRIPTION:");
        f.escaped(t.note.get());
        f.end();
    }
    if let Some(s) = t.start {
        f.put(b"DTSTART;VALUE=DATE:");
        put_time(&mut f, i64::from(s) * 1440, false);
        f.end();
    }
    // The due time when the task has one on its due day; else the day.
    let at_due = match (t.due, t.at) {
        (Some(d), Some(m)) if date::day_of(m) == d => Some(m),
        _ => None,
    };
    if let Some(d) = t.due {
        match at_due {
            Some(m) => {
                f.put(b"DUE:");
                put_time(&mut f, i64::from(m), true);
            }
            None => {
                f.put(b"DUE;VALUE=DATE:");
                put_time(&mut f, i64::from(d) * 1440, false);
            }
        }
        f.end();
    }
    if let Some(p) = priority_word(t.priority) {
        f.put(b"PRIORITY:");
        f.put(p);
        f.end();
    }
    if let Some(r) = t.rule {
        let from = t.due.or(t.start).unwrap_or(0);
        put_rule(
            &mut f,
            Rule { after: false, ..r },
            date::start_of(from),
            true,
            None,
        );
        if r.after {
            f.put(REGENERATE);
            f.put(b":1");
            f.end();
        }
    }
    if let Some(m) = t.done {
        f.put(b"STATUS:COMPLETED");
        f.end();
        f.put(b"COMPLETED:");
        put_time(&mut f, i64::from(m) - i64::from(utc_offset), true);
        f.put(b"Z");
        f.end();
    }
    if !t.parent.is_empty() {
        f.put(b"RELATED-TO;RELTYPE=PARENT:");
        f.escaped(t.parent.get());
        f.end();
    }
    crate::vcard::categories(&mut f, t.categories.get());
    if t.private {
        f.put(b"CLASS:PRIVATE");
        f.end();
    }
    // A kept status or percent left as it came only while the task is
    // open: done says so itself above.
    keep::each_line(t.keep.get(), |line| {
        let done_says = |w: &[u8]| {
            line.len() > w.len()
                && line[..w.len()].eq_ignore_ascii_case(w)
                && matches!(line[w.len()], b':' | b';')
        };
        if t.done.is_some() && (done_says(b"STATUS") || done_says(b"PERCENT-COMPLETE")) {
            return;
        }
        (f.out)(line);
        f.end();
    });
    if let Some(m) = t.at
        && at_due.is_none()
    {
        for l in [
            &b"BEGIN:VALARM"[..],
            b"ACTION:DISPLAY",
            b"DESCRIPTION:Reminder",
        ] {
            f.put(l);
            f.end();
        }
        f.put(b"TRIGGER;VALUE=DATE-TIME:");
        put_time(&mut f, i64::from(m) - i64::from(utc_offset), true);
        f.put(b"Z");
        f.end();
        f.put(b"END:VALARM");
        f.end();
    }
    f.put(b"END:VTODO");
    f.end();
}

// ---- The store -----------------------------------------------------------

/// A yes field's bytes (a flag present means yes: `tag::PRIVATE`).
const YES: [u8; 4] = 1u32.to_le_bytes();

/// A to-do's numbers made ready for the store's fields.
pub struct Fields {
    due: [u8; 4],
    at: [u8; 4],
    start: [u8; 4],
    flag: [u8; 4],
    done: [u8; 4],
    rule: [u8; 4],
    has: [bool; 7],
}

impl Fields {
    /// `t`'s numbers (its repeat packed from its due day, as Tasks does).
    #[must_use]
    pub fn of(t: &Todo) -> Self {
        let le = |v: u32| v.to_le_bytes();
        let from = t.due.or(t.start).unwrap_or(0);
        Self {
            due: le(t.due.unwrap_or(0) as u32),
            at: le(t.at.unwrap_or(0)),
            start: le(t.start.unwrap_or(0) as u32),
            flag: le(u32::from(t.priority.min(3))),
            done: le(t.done.unwrap_or(0)),
            rule: le(t.rule.map_or(0, |r| r.pack(from))),
            has: [
                t.due.is_some(),
                t.at.is_some(),
                t.start.is_some(),
                t.priority > 0,
                t.done.is_some(),
                t.rule.is_some(),
                t.private,
            ],
        }
    }

    /// The store's task fields for `t` (after [`Fields::of`] with the
    /// same to-do), empty where it has none. Its step-of (`PARENT`) is
    /// the caller's: a UID found among the store's tasks.
    #[must_use]
    pub fn list<'a>(&'a self, t: &'a Todo) -> [(u8, &'a [u8]); 12] {
        use crate::store::tag;
        let n = |k: usize, b: &'a [u8; 4]| if self.has[k] { &b[..] } else { &[][..] };
        [
            (tag::TITLE, t.title.get()),
            (tag::NOTE, t.note.get()),
            (tag::DUE, n(0, &self.due)),
            (tag::REMIND_AT, n(1, &self.at)),
            (tag::START_DAY, n(2, &self.start)),
            (tag::PRIORITY, n(3, &self.flag)),
            (tag::DONE, n(4, &self.done)),
            (tag::REPEAT, n(5, &self.rule)),
            (tag::UID, t.uid.get()),
            (tag::CATEGORIES, t.categories.get()),
            (tag::PRIVATE, n(6, &YES)),
            (tag::KEEP, t.keep.get()),
        ]
    }
}

/// The repeating task `id` done on day `today`: moved to its next day,
/// today added to its log and its steps opened again. False when it
/// doesn't repeat, its rule has ended or the store is full: then it is
/// done like any other.
pub fn roll(store: &mut Store<'_>, id: u32, today: i32) -> bool {
    let Some(r) = store.get(id) else { return false };
    let due = r.num(tag::DUE).map_or(today, |d| d as i32);
    let time = r.num(tag::REMIND_AT).map(|m| m % date::DAY_MIN);
    let rule = r.num(tag::REPEAT).and_then(|v| Rule::unpack(v, due));
    let Some((rule, next)) = rule.and_then(|u| Some((u, u.next_after(due, due, today)?))) else {
        return false;
    };
    // The rule kept from its new day (its end stays the same day: `pack`
    // counts it from the day it is given). The new day is one of its days,
    // so the every-N beat stays the same. On its last day it is a plain
    // task (an end on the start day packs as none).
    let packed = rule.pack(next).to_le_bytes();
    let packed: &[u8] = if rule.until == Some(next) {
        &[]
    } else {
        &packed
    };
    // The log, its oldest day dropped when it is full.
    let (mut log, mut n) = ([0u8; 2 * tag::DONE_LOG_MAX], 0);
    let had = r.text(tag::DONE_LOG).as_chunks::<2>().0;
    let had = &had[had.len().saturating_sub(tag::DONE_LOG_MAX - 1)..];
    for d in had
        .iter()
        .chain(&[(today.clamp(0, 0xFFFF) as u16).to_le_bytes()])
    {
        log[n..n + 2].copy_from_slice(d);
        n += 2;
    }
    let day = (next as u32).to_le_bytes();
    let at = time.map(|m| (date::start_of(next) + m).to_le_bytes());
    let fields = [
        (tag::DUE, &day[..]),
        (tag::REPEAT, packed),
        (tag::DONE_LOG, &log[..n]),
        (tag::REMIND_AT, at.as_ref().map_or(&[], |a| &a[..])),
    ];
    if store.change(id, &fields).is_err() {
        return false;
    }
    // Its steps open again for the next time.
    while let Some(s) = {
        store
            .all(Kind::Task)
            .find(|r| r.num(tag::PARENT) == Some(id) && r.num(tag::DONE).is_some())
            .map(|r| r.id)
    } {
        if store.change(s, &[(tag::DONE, &[])]).is_err() {
            break;
        }
    }
    true
}

/// A kept task as a to-do, into `t` (its `parent` left empty: the
/// caller's, from the parent task's UID).
pub fn read_into(r: &crate::store::Rec<'_>, t: &mut Todo) {
    use crate::store::tag;
    *t = Todo::new();
    t.title.push(r.text(tag::TITLE));
    t.note.push(r.text(tag::NOTE));
    t.due = r.num(tag::DUE).map(|d| d as i32);
    t.at = r.num(tag::REMIND_AT);
    t.start = r.num(tag::START_DAY).map(|d| d as i32);
    t.priority = r.num(tag::PRIORITY).map_or(0, |p| p.min(3) as u8);
    t.done = r.num(tag::DONE);
    let from = t.due.or(t.start).unwrap_or(0);
    t.rule = r.num(tag::REPEAT).and_then(|v| Rule::unpack(v, from));
    t.uid.push(r.text(tag::UID));
    t.categories.push(r.text(tag::CATEGORIES));
    t.private = r.num(tag::PRIVATE).is_some();
    keep::each_line(r.text(tag::KEEP), |l| {
        let _ = keep::carry(&mut t.keep, l);
    });
}

#[cfg(test)]
#[path = "todo_tests.rs"]
mod tests;
