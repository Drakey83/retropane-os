//! An event changed in its server's own file (R247): only the lines of
//! the parts the user changed are written anew, every other byte stays.
//!
//! Iterate, don't imitate (rule 0): a phone's calendar (Android's sync
//! adapters, DAVx5) keeps the fields it knows and writes the whole event
//! again from them, so what it doesn't know (a guest list's answers, a
//! video call, a color, a second reminder) is lost or must be carried in
//! spare columns. Ours keeps nothing extra: the server's file, fetched
//! just before, is the carrier, and a longer text than the store holds
//! keeps the end the X51v never showed.

use crate::date;
use crate::ics::{self, Lines, Out};
use crate::vcard::Folder;
use crate::zone;

/// The parts of an event that change apart from one another.
pub mod part {
    /// Its title.
    pub const TITLE: u8 = 1;
    /// Its place.
    pub const PLACE: u8 = 2;
    /// Its notes.
    pub const NOTE: u8 = 4;
    /// When it is: start, end, zone, repeat, the days left out.
    pub const WHEN: u8 = 8;
    /// Its reminder.
    pub const REMIND: u8 = 16;
    /// Its categories.
    pub const CATEGORIES: u8 = 32;
    /// Private or not.
    pub const PRIVATE: u8 = 64;
    /// Busy or free.
    pub const BUSY: u8 = 128;
}

/// What to change.
#[derive(Clone, Copy)]
pub enum Change<'a> {
    /// These parts ([`part`]) to what the event says.
    Parts(u8, &'a Out<'a>),
    /// The one occurrence taken out (its repeat stays).
    Drop,
}

/// A line's name in capitals' own bytes, without its parameters.
fn key(line: &[u8]) -> &[u8] {
    let n = line
        .iter()
        .position(|&c| c == b':' || c == b';')
        .unwrap_or(line.len());
    &line[..n]
}

fn value(line: &[u8]) -> &[u8] {
    line.iter()
        .position(|&c| c == b':')
        .map_or(&[], |k| &line[k + 1..])
}

/// The RECURRENCE-ID of the event whose lines come next in `text` (empty:
/// it has none).
fn instance_ahead(text: &[u8], at: usize) -> crate::net::Short<20> {
    let mut lines = Lines { text, at, from: at };
    let mut buf = [0; 256];
    let mut id = crate::net::Short::new();
    while let Some(l) = lines.next_into(&mut buf) {
        match key(l) {
            b"RECURRENCE-ID" => id.push(value(l)),
            b"END" if value(l) == b"VEVENT" => break,
            _ => {}
        }
    }
    id
}

/// Whether the alarm whose lines come next is the one the store keeps (the
/// first before the start).
fn alarm_ahead(text: &[u8], at: usize) -> bool {
    let mut lines = Lines { text, at, from: at };
    let mut buf = [0; 256];
    while let Some(l) = lines.next_into(&mut buf) {
        match key(l) {
            b"TRIGGER" => return is_kept_trigger(l),
            b"END" => break,
            _ => {}
        }
    }
    false
}

fn is_kept_trigger(l: &[u8]) -> bool {
    let name = &l[..l.iter().position(|&c| c == b':').unwrap_or(0)];
    ics::param(name, b"VALUE").is_none_or(|v| v == b"DURATION")
        && ics::param(name, b"RELATED").is_none_or(|v| v == b"START")
        && ics::duration(value(l)).is_some_and(|(neg, m)| neg || m == 0)
}

/// Where in the line `raw` (folds and all) the store's copy of its text
/// ended, `room` bytes long: the rest was never shown here.
pub(crate) fn unseen(raw: &[u8], room: usize) -> &[u8] {
    let (mut text, mut k) = (0, 0);
    let (mut told, mut esc) = (false, false);
    while k < raw.len() {
        match raw[k] {
            b'\r' | b'\n' => {
                // A fold, with the blank after it.
                k += 1;
                while matches!(raw.get(k), Some(b'\n')) {
                    k += 1;
                }
                if matches!(raw.get(k), Some(b' ' | b'\t')) {
                    k += 1;
                }
                continue;
            }
            c => {
                if text == room {
                    // (never inside a character, nor after a lone `\`)
                    let mut k = k - usize::from(esc);
                    while k > 0 && raw[k] & 0xC0 == 0x80 {
                        k -= 1;
                    }
                    return &raw[k..];
                }
                if !told {
                    told = c == b':';
                } else if esc {
                    text += 1;
                    esc = false;
                } else if c == b'\\' {
                    esc = true;
                } else {
                    text += 1;
                }
            }
        }
        k += 1;
    }
    &[]
}

/// `s` without a character cut in two at its end.
pub(crate) fn whole_letters(s: &[u8]) -> &[u8] {
    match core::str::from_utf8(s) {
        Err(e) if e.error_len().is_none() => &s[..e.valid_up_to()],
        _ => s,
    }
}

/// One occurrence's name as an EXDATE of its repeat, the line it came in.
fn put_exdate(f: &mut Folder<'_>, instance: &[u8]) {
    f.put(b"EXDATE");
    let params = &instance[..instance.iter().position(|&c| c == b':').unwrap_or(0)];
    f.put(&params[key(params).len()..]);
    f.put(b":");
    f.put(value(instance));
    f.end();
}

/// The server's file `text` with the event of RECURRENCE-ID `which`
/// (empty: the repeat itself, or the one event) changed, written to `out`;
/// `stamp` is now, in minutes UTC. `false`: no such event in it (what was
/// written is of no use).
#[inline(never)]
pub fn patch(
    text: &[u8],
    which: &[u8],
    change: Change<'_>,
    stamp: i64,
    out: &mut dyn FnMut(&[u8]),
) -> bool {
    let mut lines = Lines {
        text,
        at: 0,
        from: 0,
    };
    let mut buf = [0; 256];
    let (parts, new) = match change {
        Change::Parts(p, e) => (p, Some(e)),
        Change::Drop => (0, None),
    };
    // A moved repeat's own exceptions name days it no longer has.
    let moved = which.is_empty() && new.is_some() && start_moves(text, parts, new);
    let mut f = Folder { out, col: 0 };
    let (mut found, mut inside, mut zoned) = (false, false, false);
    let mut alarm_done = false;
    // Inside a component that is left out, or kept as it is.
    let mut skip: Option<&'static [u8]> = None;
    let mut kept: Option<&'static [u8]> = None;
    let mut rule_kept = false;
    // The texts whose line was met.
    let mut texts = 0;
    while let Some(l) = lines.next_into(&mut buf) {
        let raw = lines.raw();
        let whole = |f: &mut Folder<'_>| {
            (f.out)(raw);
            f.end();
        };
        if let Some(end) = skip {
            if key(l) == b"END" && value(l) == end {
                skip = None;
            }
            continue;
        }
        if let Some(end) = kept {
            if key(l) == b"END" && value(l) == end {
                kept = None;
            }
            // (the kept alarm's new time)
            if key(l) == b"TRIGGER" && inside && end == b"VALARM" && !alarm_done {
                alarm_done = true;
                if parts & part::REMIND != 0
                    && let Some(m) = new.and_then(|e| e.alarm)
                {
                    ics::put_trigger(&mut f, m);
                    continue;
                }
            }
            whole(&mut f);
            continue;
        }
        match (key(l), value(l)) {
            (b"BEGIN", b"VTIMEZONE") => {
                kept = Some(b"VTIMEZONE");
                whole(&mut f);
            }
            (b"BEGIN", b"VEVENT") => {
                let id = instance_ahead(text, lines.at);
                let this = id.get() == which;
                let dropped = this && new.is_none() || moved && !id.is_empty();
                if let Some(e) = new
                    && parts & part::WHEN != 0
                    && !core::mem::replace(&mut zoned, true)
                    && !has_zone(text, e.zone)
                {
                    ics::put_zones(&[e.zone], &mut f);
                }
                if dropped {
                    skip = Some(b"VEVENT");
                    found |= this;
                    continue;
                }
                whole(&mut f);
                if this {
                    found = true;
                    inside = true;
                    alarm_done = false;
                    rule_kept = false;
                    texts = 0;
                } else if new.is_none() && id.is_empty() {
                    // The repeat an occurrence is taken out of.
                    if let Some(i) = instance_line(text, which) {
                        put_exdate(&mut f, i);
                    }
                }
            }
            (b"BEGIN", b"VALARM") if inside => {
                let ours = !alarm_done && alarm_ahead(text, lines.at);
                if !ours {
                    // (another alarm is never ours to touch)
                    copy_to(&mut lines, &mut buf, b"VALARM", raw, &mut f);
                } else if parts & part::REMIND != 0 && new.is_some_and(|e| e.alarm.is_none()) {
                    alarm_done = true;
                    skip = Some(b"VALARM");
                } else {
                    kept = Some(b"VALARM");
                    whole(&mut f);
                }
            }
            (b"END", b"VEVENT") => {
                if core::mem::take(&mut inside)
                    && let Some(e) = new
                {
                    let of = [
                        (part::TITLE, &b"SUMMARY:"[..], e.title),
                        (part::PLACE, b"LOCATION:", e.place),
                        (part::NOTE, b"DESCRIPTION:", e.note),
                    ];
                    for (p, key, v) in of {
                        if parts & !texts & p != 0 && !v.is_empty() {
                            ics::put_text(&mut f, key, v);
                        }
                    }
                    put_parts(&mut f, e, parts, alarm_done, rule_kept);
                }
                whole(&mut f);
            }
            (k, v) if inside => {
                let Some(e) = new else { continue };
                let of = match k {
                    b"SUMMARY" => part::TITLE,
                    b"LOCATION" => part::PLACE,
                    b"DESCRIPTION" => part::NOTE,
                    b"DTSTART" | b"DTEND" | b"DURATION" | b"EXDATE" => part::WHEN,
                    b"RRULE" => {
                        // One the store can't hold stays, unless the user
                        // gave it another.
                        rule_kept =
                            e.rule.is_none() && ics::rrule(v, date::day_of(e.start)).is_none();
                        if rule_kept { 0 } else { part::WHEN }
                    }
                    b"CATEGORIES" => part::CATEGORIES,
                    b"CLASS" => part::PRIVATE,
                    b"TRANSP" | b"X-MICROSOFT-CDO-BUSYSTATUS" => part::BUSY,
                    b"DTSTAMP" => {
                        f.put(b"DTSTAMP:");
                        ics::put_time(&mut f, stamp, true);
                        f.put(b"Z");
                        f.end();
                        continue;
                    }
                    _ => 0,
                };
                if parts & of == 0 {
                    whole(&mut f);
                    continue;
                }
                let (room, new) = match of {
                    part::TITLE => (64, e.title),
                    part::PLACE => (64, e.place),
                    part::NOTE => (256, e.note),
                    _ => continue,
                };
                // The text here, then what of the old one never showed.
                let rest = unseen(raw, room);
                if !new.is_empty() || !rest.is_empty() || of == part::TITLE {
                    f.put(k);
                    f.put(b":");
                    f.escaped(if rest.is_empty() {
                        new
                    } else {
                        whole_letters(new)
                    });
                    let mut r = rest;
                    while !r.is_empty() {
                        // (its folds undone: it folds anew)
                        let n = r
                            .iter()
                            .position(|&c| c == b'\r' || c == b'\n')
                            .unwrap_or(r.len());
                        f.put(&r[..n]);
                        r = &r[n..];
                        while let [b'\r' | b'\n', more @ ..] = r {
                            r = more;
                        }
                        if let [b' ' | b'\t', more @ ..] = r {
                            r = if n < rest.len() { more } else { r };
                        }
                    }
                    f.end();
                }
                texts |= of;
            }
            _ => whole(&mut f),
        }
    }
    found
}

/// The parts written at the event's end, all but its texts (a text's line
/// is changed where it stands).
fn put_parts(f: &mut Folder<'_>, e: &Out<'_>, parts: u8, alarmed: bool, rule_kept: bool) {
    if parts & part::WHEN != 0 {
        ics::put_when(f, e, !rule_kept);
    }
    if parts & part::REMIND != 0
        && !alarmed
        && let Some(a) = e.alarm
    {
        ics::put_alarm(f, a);
    }
    if parts & part::CATEGORIES != 0 {
        crate::vcard::categories(f, e.categories);
    }
    if parts & part::PRIVATE != 0 && e.private {
        f.put(b"CLASS:PRIVATE");
        f.end();
    }
    if parts & part::BUSY != 0
        && let Some(b) = e.busy
    {
        ics::put_busy(f, b);
    }
}

/// The component being read written whole to its end.
fn copy_to(
    lines: &mut Lines<'_>,
    buf: &mut [u8; 256],
    end: &[u8],
    first: &[u8],
    f: &mut Folder<'_>,
) {
    (f.out)(first);
    f.end();
    while let Some(l) = lines.next_into(buf) {
        let over = key(l) == b"END" && value(l) == end;
        (f.out)(lines.raw());
        f.end();
        if over {
            break;
        }
    }
}

/// The RECURRENCE-ID line of the occurrence `which`.
fn instance_line<'a>(text: &'a [u8], which: &[u8]) -> Option<&'a [u8]> {
    let mut lines = Lines {
        text,
        at: 0,
        from: 0,
    };
    let mut buf = [0; 256];
    while let Some(l) = lines.next_into(&mut buf) {
        if key(l) == b"RECURRENCE-ID" && value(l) == which {
            return Some(lines.raw());
        }
    }
    None
}

/// Whether the file has a VTIMEZONE of `zone` (or needs none).
fn has_zone(text: &[u8], zone: &[u8]) -> bool {
    if zone.is_empty() || zone == b"UTC" || zone == b"Etc/UTC" || crate::zone::find(zone).is_none()
    {
        return true;
    }
    let mut lines = Lines {
        text,
        at: 0,
        from: 0,
    };
    let mut buf = [0; 256];
    while let Some(l) = lines.next_into(&mut buf) {
        if key(l) == b"TZID" && value(l) == zone {
            return true;
        }
    }
    false
}

/// Whether the repeat's own start changes.
fn start_moves(text: &[u8], parts: u8, new: Option<&Out<'_>>) -> bool {
    let (Some(e), true) = (new, parts & part::WHEN != 0) else {
        return false;
    };
    let mut same = true;
    ics::ics_each(text, |o| {
        if o.instance.is_empty() {
            same = o.start == e.start
                && o.all_day == e.all_day
                && zone::find(o.zone.get()) == zone::find(e.zone);
            return false;
        }
        true
    });
    !same
}

#[cfg(test)]
#[path = "icspatch_tests.rs"]
mod tests;
