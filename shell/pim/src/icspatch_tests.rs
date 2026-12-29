use super::*;
use crate::ics::{Event, Fields, ics};
use crate::repeat::{Every, Rule};
use crate::store::{Kind, Store};
use std::string::String;
use std::vec::Vec;

const FILE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTIMEZONE\r\nTZID:America/New_York\r\n\
BEGIN:STANDARD\r\nDTSTART:19701101T020000\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nEND:STANDARD\r\n\
END:VTIMEZONE\r\nBEGIN:VEVENT\r\nDTSTART;TZID=America/New_York:20270104T090000\r\n\
DTEND;TZID=America/New_York:20270104T093000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO\r\n\
EXDATE;TZID=America/New_York:20270111T090000\r\nDTSTAMP:20261225T000000Z\r\nUID:abc@google.com\r\n\
ATTENDEE;PARTSTAT=ACCEPTED;CN=Ada:mailto:ada@exa\r\n mple.com\r\nSUMMARY:Stand-up\\, daily\r\n\
X-GOOGLE-CONFERENCE:https://meet.example/x\r\nBEGIN:VALARM\r\nACTION:EMAIL\r\nDESCRIPTION:mine\r\n\
TRIGGER:-P1D\r\nEND:VALARM\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART;TZID=America/New_York:20270118T140000\r\nDTEND;TZID=America/New_York:20270118T143000\r\n\
UID:abc@google.com\r\nRECURRENCE-ID;TZID=America/New_York:20270118T090000\r\nSUMMARY:Stand-up late\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";

fn out(e: &Event) -> Out<'_> {
    Out {
        id: 1,
        title: e.title.get(),
        place: e.place.get(),
        note: e.note.get(),
        start: e.start,
        minutes: e.minutes,
        all_day: e.all_day,
        rule: e.rule,
        zone: e.zone.get(),
        alarm: e.alarm,
        uid: e.uid.get(),
        categories: e.categories.get(),
        private: e.private,
        busy: e.busy,
        keep: &[],
        left_out: e.left_out.bytes(),
    }
}

fn run(file: &str, which: &str, c: Change<'_>) -> Option<String> {
    let mut b = Vec::new();
    patch(file.as_bytes(), which.as_bytes(), c, 29_000_000, &mut |s| {
        b.extend_from_slice(s);
    })
    .then(|| String::from_utf8(b).unwrap())
}

fn first(file: &str) -> Event {
    let mut e = [blank(); 4];
    assert!(ics(file.as_bytes(), &mut e) > 0);
    e[0]
}

fn blank() -> Event {
    let mut e = None;
    crate::ics::ics_each(b"BEGIN:VEVENT\nDTSTART:20270101\nEND:VEVENT\n", |v| {
        e.replace(*v).is_none()
    });
    e.unwrap()
}

/// Every line of `a` in `b` too but those starting with one of `but`.
fn others_stay(a: &str, b: &str, but: &[&str]) {
    for l in a.split("\r\n") {
        if !but.iter().any(|x| l.starts_with(x)) {
            assert!(b.contains(l), "{l} lost in\n{b}");
        }
    }
}

#[test]
fn a_new_title_changes_its_line_and_no_other() {
    let mut e = first(FILE);
    e.title.clear();
    e.title.push(b"Stand-up; short");
    let o = out(&e);
    let got = run(FILE, "", Change::Parts(part::TITLE, &o)).unwrap();
    let want = FILE
        .replace("Stand-up\\, daily", "Stand-up\\; short")
        .replacen("20261225T000000Z", "20250220T053000Z", 1);
    let stamp = |s: &str| {
        let i = s.find("DTSTAMP:").unwrap();
        std::format!("{}{}", &s[..i], &s[i + 24..])
    };
    assert_eq!(stamp(&got), stamp(&want));
}

#[test]
fn a_new_time_keeps_guests_and_reminders_and_brings_its_zone() {
    let mut e = first(FILE);
    assert_eq!(e.left_out.days().count(), 1);
    e.start += 60;
    e.zone.clear();
    e.zone.push(b"Europe/Paris");
    e.rule = Some(Rule {
        n: 2,
        ..e.rule.unwrap()
    });
    let o = out(&e);
    let got = run(FILE, "", Change::Parts(part::WHEN, &o)).unwrap();
    others_stay(
        &FILE[..FILE
            .find("BEGIN:VEVENT\r\nDTSTART;TZID=America/New_York:20270118")
            .unwrap()],
        &got,
        &["DTSTART", "DTEND", "RRULE", "EXDATE", "DTSTAMP"],
    );
    assert!(got.contains("TZID:Europe/Paris\r\n"), "its VTIMEZONE");
    assert!(!got.contains("RECURRENCE-ID"), "no day of the old time");
    let mut n = first(&got);
    n.keep = e.keep;
    assert_eq!(n, e);
}

#[test]
fn a_reminder_changes_goes_and_comes() {
    let mut e = first(FILE);
    // The first before the start is the one the store shows: a day.
    assert_eq!(e.alarm, Some(1440));
    e.alarm = Some(30);
    let got = run(FILE, "", Change::Parts(part::REMIND, &out(&e))).unwrap();
    assert!(got.contains("ACTION:EMAIL\r\nDESCRIPTION:mine\r\nTRIGGER:-PT30M\r\n"));
    assert!(got.contains("TRIGGER:-PT10M"), "the second is the server's");
    e.alarm = None;
    let got = run(FILE, "", Change::Parts(part::REMIND, &out(&e))).unwrap();
    assert!(!got.contains("ACTION:EMAIL") && got.contains("TRIGGER:-PT10M"));
    let late = "20270118T090000";
    e.alarm = Some(5);
    let got = run(FILE, late, Change::Parts(part::REMIND, &out(&e))).unwrap();
    let at = got.find("RECURRENCE-ID").unwrap();
    assert!(got[at..].contains("TRIGGER:-PT5M") && !got[..at].contains("PT5M"));
}

#[test]
fn an_occurrence_is_changed_alone_and_taken_out_alone() {
    let mut e = first(FILE);
    e.place.push(b"Room 2");
    let o = out(&e);
    let got = run(FILE, "20270118T090000", Change::Parts(part::PLACE, &o)).unwrap();
    assert_eq!(got.matches("LOCATION:Room 2").count(), 1);
    assert!(got.find("LOCATION").unwrap() > got.find("RECURRENCE-ID").unwrap());
    others_stay(FILE, &got, &["DTSTAMP"]);
    let got = run(FILE, "20270118T090000", Change::Drop).unwrap();
    assert!(!got.contains("RECURRENCE-ID") && !got.contains("late"));
    assert!(got.contains("EXDATE;TZID=America/New_York:20270118T090000\r\n"));
    assert_eq!(first(&got).left_out.days().count(), 2);
    assert!(run(FILE, "20300101T000000", Change::Drop).is_none());
}

/// A text longer than the store shows: the user's change to what they saw,
/// and the rest as it was.
#[test]
fn the_end_of_a_long_text_is_never_lost() {
    let long: String = (0..90).map(|i| std::format!("w\u{f6}rd{i}\\, ")).collect();
    let mut folded = String::from("DESCRIPTION:");
    folded.push_str(&long);
    let mut b = Vec::new();
    let mut put = |s: &[u8]| b.extend_from_slice(s);
    let mut f = Folder {
        out: &mut put,
        col: 0,
    };
    f.put(folded.as_bytes());
    f.end();
    let file = FILE.replacen(
        "UID:abc",
        &std::format!("{}UID:abc", String::from_utf8(b).unwrap()),
        1,
    );
    let mut e = first(&file);
    let shown = whole_letters(e.note.get()).to_vec();
    assert!(shown.len() > 200 && shown.starts_with("w\u{f6}rd0, ".as_bytes()));
    e.note.clear();
    e.note.push(b"NEW");
    e.note.push(&shown[6..]);
    let got = run(&file, "", Change::Parts(part::NOTE, &out(&e))).unwrap();
    let plain = got.replace("\r\n ", "");
    assert!(
        plain.contains(&std::format!("DESCRIPTION:NEW{}", &long[6..])),
        "{plain}"
    );
    assert!(got.split("\r\n").all(|l| l.len() <= 78));
}

#[test]
fn a_rule_the_store_cannot_hold_outlives_a_new_time() {
    let file = FILE.replace(
        "RRULE:FREQ=WEEKLY;BYDAY=MO",
        "RRULE:FREQ=MONTHLY;BYDAY=MO;BYSETPOS=2",
    );
    let mut e = first(&file);
    assert_eq!(e.rule, None);
    e.minutes = 45;
    let got = run(&file, "", Change::Parts(part::WHEN, &out(&e))).unwrap();
    assert!(got.contains("BYSETPOS=2") && got.contains("T094500"));
    e.rule = Some(Rule {
        every: Every::Day,
        n: 1,
        days: 0,
        until: None,
        after: false,
    });
    let got = run(&file, "", Change::Parts(part::WHEN, &out(&e))).unwrap();
    assert!(!got.contains("BYSETPOS") && got.contains("FREQ=DAILY"));
}

#[test]
fn damaged_files_never_panic() {
    let mut mem = std::vec![0; crate::store::MEMORY];
    let mut s = Store::new(&mut mem);
    s.load_start(None);
    let mut e = first(FILE);
    s.put(Kind::Appointment, None, &Fields::of(&e, 1).list())
        .unwrap();
    e.note.push(b"a\nb");
    let o = out(&e);
    let mut x = 9u32;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as usize
    };
    for _ in 0..2000 {
        let mut b = FILE.as_bytes().to_vec();
        for _ in 0..next() % 8 {
            let k = next() % b.len();
            b[k] = b"\r\n :;\\\xC3\xB6E"[next() % 9];
        }
        b.truncate(next() % (b.len() + 1));
        for c in [Change::Drop, Change::Parts(next() as u8, &o)] {
            patch(&b, b"20270118T090000", c, 0, &mut |_| {});
            patch(&b, b"", c, 0, &mut |_| {});
        }
    }
}
