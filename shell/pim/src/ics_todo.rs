//! iCalendar to-dos (`VTODO`): a task in and out of a file with every
//! field Pocket Tasks held (docs/design/wm-compat.md W1).
//!
//! Rule 0. Windows Mobile kept a task as a row of its PIM database and
//! gave it to nothing but ActiveSync; Outlook writes a to-do's standard
//! lines and drops what the standard has no word for. Ours reads the
//! standard's lines onto the store's own fields (title, note, due,
//! priority, done, repeat, remind at) and keeps the rest (the start, the
//! state, how far along, the categories, the sensitivity) in the record's
//! one Windows Mobile field ([`crate::wm`]), so a task goes out equal to
//! how it came in, and a task that repeats from the day it was done (Pocket
//! Tasks' "regenerating", which no RRULE says) keeps that by one line of
//! our own. It wins: nothing the old side held is lost in a file trip, at
//! no store field more.

use super::{
    Folder, Lines, digits, duration, field, param, put_rule, put_shared, put_time, raw_line, rrule,
    shared_field, time, unescape,
};
use crate::date;
use crate::net::Short;
use crate::repeat::Rule;
use crate::wm::{self, Wm};

/// One to-do read from an iCalendar file, in the store's terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Todo {
    /// SUMMARY.
    pub title: Short<64>,
    /// DESCRIPTION.
    pub note: Short<256>,
    /// The day it is due (days from 1970).
    pub due: Option<i32>,
    /// 0 none, 1 low, 2 normal, 3 high (the Tasks app's flag).
    pub priority: u8,
    /// When it was completed, local minutes.
    pub done: Option<u32>,
    /// How it repeats, from its due day.
    pub rule: Option<Rule>,
    /// Remind at, local minutes.
    pub remind_at: Option<u32>,
    /// Pocket Tasks' fields with no field above: the start, the state, how
    /// far along, the categories, the sensitivity ([`crate::wm::id`]).
    pub wm: Wm,
}

impl Todo {
    const fn new() -> Self {
        Self {
            title: Short::new(),
            note: Short::new(),
            due: None,
            priority: 0,
            done: None,
            rule: None,
            remind_at: None,
            wm: Wm::new(),
        }
    }
}

/// A file's time as local minutes: a UTC one moved by `offset` (the
/// device's minutes east of UTC), any other as written.
fn local(v: &[u8], offset: i16) -> Option<u32> {
    let (t, _, utc) = time(v)?;
    let t = i64::from(t) + if utc { i64::from(offset) } else { 0 };
    u32::try_from(t).ok()
}

/// Each to-do of an iCalendar file handed to `take` as it is read, until
/// it answers false. `now` (local minutes) is when a to-do marked done
/// with no date was done; `offset` is the device's minutes east of UTC
/// (the file's UTC times are local ones in the store).
pub fn todos_each(text: &[u8], now: u32, offset: i16, mut take: impl FnMut(&Todo) -> bool) {
    each_dyn(text, now, offset, &mut take);
}

#[inline(never)]
fn each_dyn(text: &[u8], now: u32, offset: i16, take: &mut dyn FnMut(&Todo) -> bool) {
    let mut lines = Lines { text, at: 0 };
    let mut buf = [0u8; 256];
    let mut cur: Option<Todo> = None;
    let mut rr = Short::<128>::new();
    let (mut alarm, mut after, mut completed) = (false, false, false);
    // The start's day, and an alarm set so long before the due day.
    let (mut start_day, mut before) = (None::<i32>, None::<u32>);
    while let Some(line) = lines.next_into(&mut buf) {
        let Some(colon) = line.iter().position(|&c| c == b':') else {
            continue;
        };
        let (name, value) = (&line[..colon], &line[colon + 1..]);
        let key = &name[..name.iter().position(|&c| c == b';').unwrap_or(name.len())];
        if key == b"BEGIN" && value == b"VTODO" {
            cur = Some(Todo::new());
            rr = Short::new();
            (alarm, after, completed) = (false, false, false);
            (start_day, before) = (None, None);
            continue;
        }
        let Some(t) = cur.as_mut() else { continue };
        match key {
            b"BEGIN" if value == b"VALARM" => alarm = true,
            b"END" if value == b"VALARM" => alarm = false,
            b"END" if value == b"VTODO" => {
                let from = t.due.or(start_day);
                if let Some(day) = from
                    && !rr.is_empty()
                {
                    t.rule = rrule(rr.get(), day).map(|r| Rule { after, ..r });
                }
                if let (None, Some(m), Some(day)) = (t.remind_at, before, t.due) {
                    t.remind_at = date::start_of(day).checked_sub(m);
                }
                if completed && t.done.is_none() {
                    t.done = Some(now);
                }
                let whole = *t;
                cur = None;
                if !take(&whole) {
                    return;
                }
            }
            _ if alarm => {
                if key != b"TRIGGER" || t.remind_at.is_some() {
                    continue;
                }
                if param(name, b"VALUE") == Some(b"DATE-TIME") {
                    t.remind_at = local(value, offset);
                } else if before.is_none()
                    && let Some((neg, m)) = duration(value)
                    && (neg || m == 0)
                {
                    before = Some(m);
                }
            }
            b"SUMMARY" => unescape(value, b' ', &mut t.title),
            b"DESCRIPTION" => unescape(value, b'\n', &mut t.note),
            b"DUE" => t.due = local(value, offset).map(date::day_of),
            b"DTSTART" => {
                start_day = local(value, offset).map(date::day_of);
                t.wm.set(wm::id::START, value);
            }
            b"COMPLETED" => t.done = local(value, offset),
            b"PRIORITY" => {
                t.priority = match value {
                    b"1" | b"2" | b"3" | b"4" => 3,
                    b"5" => 2,
                    b"6" | b"7" | b"8" | b"9" => 1,
                    _ => 0,
                };
            }
            b"STATUS" => {
                // Done is the store's own field; the open task's state is
                // nothing kept.
                if value.eq_ignore_ascii_case(b"COMPLETED") {
                    completed = true;
                } else if !value.eq_ignore_ascii_case(b"NEEDS-ACTION") {
                    t.wm.set(wm::id::TASK_STATUS, value);
                }
            }
            b"PERCENT-COMPLETE" => {
                if value != b"0" && value != b"100" {
                    t.wm.set(wm::id::PERCENT, value);
                }
            }
            b"RRULE" => {
                rr = Short::new();
                rr.push(value);
            }
            b"X-RP-REGENERATES" => after = value == b"1",
            _ => {
                shared_field(&mut t.wm, key, value);
            }
        }
    }
}

/// A to-do to write: the store's task as the Tasks app keeps it.
#[derive(Clone, Copy, Debug)]
pub struct TodoOut<'a> {
    /// The record's id (its UID, the same on every export).
    pub id: u32,
    /// Title.
    pub title: &'a [u8],
    /// Notes.
    pub note: &'a [u8],
    /// The day it is due.
    pub due: Option<i32>,
    /// 0 none, 1 low, 2 normal, 3 high.
    pub priority: u8,
    /// When it was completed, local minutes.
    pub done: Option<u32>,
    /// How it repeats.
    pub rule: Option<Rule>,
    /// Remind at, local minutes.
    pub remind_at: Option<u32>,
    /// The record's Windows Mobile fields (the store's `WM`, as kept).
    pub wm: &'a [u8],
}

/// `t` written as a `VTODO`, a piece at a time to `out`, between
/// [`super::head`] and [`super::tail`]. `stamp` is now in UTC minutes;
/// `offset` the device's minutes east of UTC (the times the standard
/// wants in UTC are written so).
pub fn todo(t: &TodoOut<'_>, stamp: i64, offset: i16, mut out: impl FnMut(&[u8])) {
    todo_dyn(t, stamp, offset, &mut out);
}

#[inline(never)]
fn todo_dyn(t: &TodoOut<'_>, stamp: i64, offset: i16, out: &mut dyn FnMut(&[u8])) {
    let mut f = Folder { out, col: 0 };
    f.put(b"BEGIN:VTODO");
    f.end();
    f.put(b"UID:");
    digits(&mut f, t.id, 1);
    f.put(b"@retropane.local");
    f.end();
    let utc = |f: &mut Folder<'_>, head: &[u8], local: i64| {
        f.put(head);
        put_time(f, local, true);
        f.put(b"Z");
        f.end();
    };
    utc(&mut f, b"DTSTAMP:", stamp);
    f.put(b"SUMMARY:");
    f.escaped(t.title);
    f.end();
    if !t.note.is_empty() {
        f.put(b"DESCRIPTION:");
        f.escaped(t.note);
        f.end();
    }
    // The start as it was read: a day alone, or a time.
    let start = field(t.wm, wm::id::START);
    raw_line(
        &mut f,
        if start.len() == 8 {
            b"DTSTART;VALUE=DATE:"
        } else {
            b"DTSTART:"
        },
        start,
    );
    if let Some(day) = t.due {
        f.put(b"DUE;VALUE=DATE:");
        put_time(&mut f, i64::from(day) * 1440, false);
        f.end();
    }
    raw_line(
        &mut f,
        b"PRIORITY:",
        match t.priority {
            0 => b"",
            1 => b"9",
            2 => b"5",
            _ => b"1",
        },
    );
    let percent = field(t.wm, wm::id::PERCENT);
    if let Some(done) = t.done {
        raw_line(&mut f, b"STATUS:", b"COMPLETED");
        utc(&mut f, b"COMPLETED:", i64::from(done) - i64::from(offset));
        raw_line(&mut f, b"PERCENT-COMPLETE:", b"100");
    } else {
        raw_line(&mut f, b"STATUS:", field(t.wm, wm::id::TASK_STATUS));
        raw_line(&mut f, b"PERCENT-COMPLETE:", percent);
    }
    put_shared(&mut f, t.wm);
    if let (Some(r), Some(day)) = (t.rule, t.due) {
        put_rule(&mut f, r, day, true, None);
        if r.after {
            raw_line(&mut f, b"X-RP-REGENERATES:", b"1");
        }
    }
    if let Some(at) = t.remind_at {
        for l in [
            &b"BEGIN:VALARM"[..],
            b"ACTION:DISPLAY",
            b"DESCRIPTION:Reminder",
        ] {
            f.put(l);
            f.end();
        }
        utc(
            &mut f,
            b"TRIGGER;VALUE=DATE-TIME:",
            i64::from(at) - i64::from(offset),
        );
        f.put(b"END:VALARM");
        f.end();
    }
    f.put(b"END:VTODO");
    f.end();
}
