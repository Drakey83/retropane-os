//! The iCalendar reader and writer's tests: Google's, Outlook's and old
//! Thunderbird's zones, UTC and floating times, alarms, notes, round trips
//! both ways, and hostile input that must never panic.

extern crate std;
use super::*;
use std::vec::Vec;

fn all(text: &[u8]) -> Vec<Event> {
    let mut v = Vec::new();
    ics_each(text, |e| {
        v.push(*e);
        true
    });
    v
}

fn day(y: i32, m: u8, d: u8) -> i32 {
    date::days_from(Date {
        year: y,
        month: m,
        day: d,
    })
}

const ICS: &[u8] = b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Dentist\\, Dr. Lee\r\nLOCATION:410 Pine St\r\nDTSTART:20240102T230000Z\r\nDTEND:20240103T000000Z\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:Mum's bir\r\n thday\r\nDTSTART;VALUE=DATE:19600315\r\nRRULE:FREQ=YEARLY\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:Stand-up\r\nDTSTART:20240101T093000\r\nDURATION:PT15M\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=6\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

#[test]
fn utc_floating_and_all_day_events_with_folds_escapes_and_rules() {
    let ev = all(ICS);
    assert_eq!(ev.len(), 3);
    assert_eq!(ev[0].title.get(), b"Dentist, Dr. Lee");
    assert_eq!(ev[0].place.get(), b"410 Pine St");
    // Kept in UTC with its zone: the views move it to the device's.
    assert_eq!(ev[0].zone.get(), b"UTC");
    assert_eq!(ev[0].start, date::start_of(day(2024, 1, 2)) + 23 * 60);
    assert_eq!(ev[0].minutes, 60);
    assert_eq!(ev[1].title.get(), b"Mum's birthday");
    assert!(ev[1].all_day);
    assert!(ev[1].zone.is_empty());
    assert_eq!(ev[1].rule.map(|r| r.every), Some(Every::Year));
    // A floating time: no zone.
    assert!(ev[2].zone.is_empty());
    assert_eq!(ev[2].minutes, 15);
    let r = ev[2].rule.expect("weekly kept");
    assert_eq!(r.days, 0b10101);
    // Six meetings from Monday 1 January: the 6th is Friday the 12th.
    assert_eq!(r.until, Some(day(2024, 1, 12)));
}

const GOOGLE: &[u8] = b"BEGIN:VCALENDAR\r\nPRODID:-//Google Inc//Google Calendar 70.9054//EN\r\nVERSION:2.0\r\nX-WR-TIMEZONE:America/New_York\r\nBEGIN:VEVENT\r\nDTSTART;TZID=America/New_York:20261109T090000\r\nDTEND;TZID=America/New_York:20261109T093000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO\r\nSUMMARY:Team sync\r\nDESCRIPTION:Agenda:\\nfirst\\, the numbers\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:This is an event reminder\r\nTRIGGER:-P0DT0H10M0S\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

#[test]
fn a_google_event_keeps_its_zone_its_notes_and_its_alarm() {
    let e = all(GOOGLE)[0];
    assert_eq!(e.zone.get(), b"America/New_York");
    assert_eq!(e.start, date::start_of(day(2026, 11, 9)) + 9 * 60);
    assert_eq!(e.minutes, 30);
    assert_eq!(e.note.get(), b"Agenda:\nfirst, the numbers");
    assert_eq!(e.alarm, Some(10));
    assert_eq!(e.rule.map(|r| r.every), Some(Every::Week));
}

const OUTLOOK: &[u8] = b"BEGIN:VCALENDAR\r\nPRODID:-//Microsoft Corporation//Outlook 16.0 MIMEDIR//EN\r\nVERSION:2.0\r\nBEGIN:VTIMEZONE\r\nTZID:Pacific Standard Time\r\nBEGIN:STANDARD\r\nDTSTART:16011104T020000\r\nRRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=11\r\nTZOFFSETFROM:-0700\r\nTZOFFSETTO:-0800\r\nEND:STANDARD\r\nBEGIN:DAYLIGHT\r\nDTSTART:16010311T020000\r\nRRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3\r\nTZOFFSETFROM:-0800\r\nTZOFFSETTO:-0700\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\nBEGIN:VTIMEZONE\r\nTZID:Strange Island Time\r\nBEGIN:STANDARD\r\nDTSTART:16010101T000000\r\nTZOFFSETFROM:+0517\r\nTZOFFSETTO:+0517\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nDTSTART;TZID=\"Pacific Standard Time\":20260704T120000\r\nDTEND;TZID=\"Pacific Standard Time\":20260704T150000\r\nSUMMARY:Picnic\r\nBEGIN:VALARM\r\nTRIGGER;RELATED=END:-PT5M\r\nEND:VALARM\r\nBEGIN:VALARM\r\nTRIGGER:-PT1H\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;TZID=Strange Island Time:20260101T051700\r\nSUMMARY:Odd\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;TZID=/mozilla.org/20050126_1/Europe/Berlin:20260601T100000\r\nSUMMARY:Thunderbird\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;TZID=Nowhere/Special:20260601T100000\r\nSUMMARY:Unknown zone\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

#[test]
fn outlook_zones_are_matched_to_their_tzdata_names() {
    let ev = all(OUTLOOK);
    assert_eq!(ev.len(), 4);
    // "Pacific Standard Time" has Los Angeles's rule.
    assert_eq!(ev[0].zone.get(), b"America/Los_Angeles");
    assert_eq!(ev[0].start, date::start_of(day(2026, 7, 4)) + 12 * 60);
    assert_eq!(ev[0].minutes, 180);
    // The alarm before the end is not one before the start: the next is.
    assert_eq!(ev[0].alarm, Some(60));
    // A zone no tzdata name has: kept in UTC (+5:17 off).
    assert_eq!(ev[1].zone.get(), b"UTC");
    assert_eq!(ev[1].start, date::start_of(day(2026, 1, 1)));
    // Thunderbird's old path names.
    assert_eq!(ev[2].zone.get(), b"Europe/Berlin");
    // A zone named but never defined: a floating time, never refused.
    assert!(ev[3].zone.is_empty());
    assert_eq!(ev[3].title.get(), b"Unknown zone");
}

fn out<'a>(e: &'a Event, id: u32) -> Out<'a> {
    Out {
        id,
        title: e.title.get(),
        place: e.place.get(),
        note: e.note.get(),
        start: e.start,
        minutes: e.minutes,
        all_day: e.all_day,
        rule: e.rule,
        zone: e.zone.get(),
        alarm: e.alarm,
        wm: e.wm.bytes(),
    }
}

fn write_all(ev: &[Event]) -> Vec<u8> {
    let mut b = Vec::new();
    let zones: Vec<&[u8]> = ev
        .iter()
        .map(|e| e.zone.get())
        .filter(|z| !z.is_empty())
        .collect();
    head(&zones, |s| b.extend_from_slice(s));
    for (k, e) in ev.iter().enumerate() {
        event(&out(e, k as u32 + 1), 29_000_000, |s| {
            b.extend_from_slice(s)
        });
    }
    tail(|s| b.extend_from_slice(s));
    b
}

#[test]
fn events_round_trip_through_a_written_file() {
    let mut ev = all(GOOGLE);
    ev.extend(all(OUTLOOK));
    ev.extend(all(ICS).into_iter().skip(1));
    let mut long = Event::new();
    long.title.push(b"A title; with, every \\ escape");
    long.note.push(b"Line one\nline two of a note long enough to fold past seventy-five bytes, twice over, for sure");
    long.start = date::start_of(day(2026, 12, 31)) + 23 * 60 + 30;
    long.minutes = 90;
    long.zone.push(b"Australia/Sydney");
    long.rule = Some(Rule {
        every: Every::MonthWeekday,
        n: 2,
        days: 0,
        until: Some(day(2027, 12, 31)),
        after: false,
    });
    ev.push(long);
    let file = write_all(&ev);
    for line in file.split(|&c| c == b'\n') {
        assert!(line.len() <= 76);
    }
    let back = all(&file);
    assert_eq!(back.len(), ev.len());
    for (a, b) in ev.iter().zip(&back) {
        assert_eq!(a.title, b.title);
        assert_eq!(a.place, b.place);
        assert_eq!(a.note, b.note);
        assert_eq!(a.start, b.start, "{:?}", a.title);
        assert_eq!(a.minutes, b.minutes, "{:?}", a.title);
        assert_eq!(a.all_day, b.all_day);
        assert_eq!(a.zone, b.zone, "{:?}", a.title);
        assert_eq!(a.alarm, b.alarm);
        match (a.rule, b.rule) {
            (Some(x), Some(y)) => {
                assert_eq!(x.every, y.every);
                assert_eq!(x.n, y.n);
                assert_eq!(x.days, y.days);
                assert_eq!(x.until, y.until, "{:?}", a.title);
            }
            (None, None) => {}
            other => panic!("{other:?}"),
        }
    }
    // The written zones read back as the same rules (the file's own
    // VTIMEZONE is matched, the TZID found by name as well).
    let mut zones = [None; FILE_ZONES];
    file_zones(&file, &mut zones);
    let ny = zones
        .iter()
        .flatten()
        .find(|z| z.tzid.get() == b"America/New_York")
        .unwrap();
    assert_eq!(
        ny.rule,
        crate::zone::find(b"America/New_York").unwrap().rule()
    );
    let syd = zones
        .iter()
        .flatten()
        .find(|z| z.tzid.get() == b"Australia/Sydney")
        .unwrap();
    assert_eq!(
        syd.rule,
        crate::zone::find(b"Australia/Sydney").unwrap().rule()
    );
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u8 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (self.0 >> 33) as u8
    }
}

#[test]
fn hostile_files_never_panic() {
    assert!(all(b"").is_empty());
    assert!(all(b"BEGIN:VEVENT\nDTSTART:2024XX01\nEND:VEVENT\n").is_empty());
    assert!(all(b"BEGIN:VEVENT\nDTSTART:20240101T996000\nEND:VEVENT\n").is_empty());
    for file in [ICS, GOOGLE, OUTLOOK] {
        for cut in 0..file.len() {
            let _ = all(&file[..cut]);
        }
    }
    let mut r = Lcg(11);
    for _ in 0..300 {
        let mut f = OUTLOOK.to_vec();
        for _ in 0..20 {
            let at = usize::from(r.next()) * f.len() / 256;
            f[at] = r.next();
        }
        let _ = all(&f);
    }
    // Huge numbers, a megabyte line, a thousand zones.
    let _ = all(b"BEGIN:VEVENT\nDTSTART:20240101T100000\nDURATION:P99999999999W\nRRULE:FREQ=DAILY;INTERVAL=999999;COUNT=99999999999\nEND:VEVENT\n");
    let mut big = b"BEGIN:VEVENT\nSUMMARY:".to_vec();
    big.extend(std::iter::repeat_n(b'x', 1 << 20));
    big.extend_from_slice(b"\nDTSTART:20240101T100000\nEND:VEVENT\n");
    for _ in 0..1000 {
        big.extend_from_slice(b"BEGIN:VTIMEZONE\nTZID:Z\nBEGIN:STANDARD\nTZOFFSETTO:+0100\nEND:STANDARD\nEND:VTIMEZONE\n");
    }
    let ev = all(&big);
    assert_eq!(ev.len(), 1);
    assert!(ev[0].title.is_full());
    assert_eq!(utc_offset(b"+9999"), None);
    assert_eq!(utc_offset(b"0100"), None);
}

/// A meeting as Outlook on a Windows Mobile partner could hold it: every
/// field `IAppointment` has that our screens don't show.
const WM_EVENT: &[u8] = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n\
UID:1@x\r\nDTSTART:20261207T090000Z\r\nDTEND:20261207T100000Z\r\nSUMMARY:Budget\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO\r\n\
TRANSP:OPAQUE\r\nX-MICROSOFT-CDO-BUSYSTATUS:TENTATIVE\r\nCLASS:CONFIDENTIAL\r\n\
CATEGORIES:Business,Budget\\, 2027\r\nSTATUS:CONFIRMED\r\n\
ORGANIZER;CN=Ada Lovelace:mailto:ada@example.org\r\n\
ATTENDEE;CN=Grace Hopper;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED:mailto:grace@example.org\r\n\
ATTENDEE;CN=Alan Turing;ROLE=OPT-PARTICIPANT;PARTSTAT=NEEDS-ACTION:mailto:alan@example.org\r\n\
EXDATE:20261214T090000Z\r\nEXDATE:20261221T090000Z,20261228T090000Z\r\n\
BEGIN:VALARM\r\nACTION:AUDIO\r\nATTACH:Alarm2.wav\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";

fn event_file(e: &Event) -> Vec<u8> {
    let mut file = Vec::new();
    head(&[], |b| file.extend_from_slice(b));
    event(&out(e, 1), 0, |b| file.extend_from_slice(b));
    tail(|b| file.extend_from_slice(b));
    file
}

#[test]
fn every_windows_mobile_appointment_field_comes_in_and_goes_out_equal() {
    use crate::wm::id;
    let mut ev = [Event::new(); 2];
    assert_eq!(ics(WM_EVENT, &mut ev), 1);
    let e = ev[0];
    for (i, want) in [
        (id::BUSY, &b"1"[..]),
        (id::SENSITIVITY, b"3"),
        (id::CATEGORIES, b"Business,Budget\\, 2027"),
        (id::STATUS, b"CONFIRMED"),
        (id::ORGANISER, b";CN=Ada Lovelace:mailto:ada@example.org"),
        (
            id::ATTENDEES,
            b";CN=Grace Hopper;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED:mailto:grace@example.org\n;CN=Alan Turing;ROLE=OPT-PARTICIPANT;PARTSTAT=NEEDS-ACTION:mailto:alan@example.org",
        ),
        (id::SOUND, b"Alarm2.wav"),
    ] {
        assert_eq!(e.wm.get(i), want, "id {i}");
    }
    // The three Mondays left out, as the event's own days.
    let out_days: Vec<i32> = e.wm.days_left_out().collect();
    assert_eq!(
        out_days,
        [day(2026, 12, 14), day(2026, 12, 21), day(2026, 12, 28)]
    );
    assert!(crate::wm::left_out(e.wm.bytes(), day(2026, 12, 21)));
    assert!(!crate::wm::left_out(e.wm.bytes(), day(2026, 12, 7)));
    assert_eq!(e.alarm, Some(15));
    // Out and in again: the same event, and a second trip changes no byte.
    let file = event_file(&e);
    let mut again = [Event::new(); 2];
    assert_eq!(ics(&file, &mut again), 1);
    assert_eq!(again[0], e, "{}", String::from_utf8_lossy(&file));
    assert_eq!(event_file(&again[0]), file);
    let has = |line: &[u8]| file.windows(line.len()).any(|w| w == line);
    assert!(has(b"X-MICROSOFT-CDO-BUSYSTATUS:TENTATIVE\r\n"));
    assert!(has(b"ACTION:AUDIO\r\nATTACH:Alarm2.wav\r\n"));
    assert!(has(
        b"EXDATE:20261214T090000Z,20261221T090000Z,20261228T090000Z\r\n"
    ));
    // Each "shown as": free is the standard's TRANSPARENT; busy, the
    // default, writes nothing.
    for (cdo, want) in [("FREE", &b"0"[..]), ("BUSY", b""), ("OOF", b"3")] {
        let text = String::from_utf8_lossy(WM_EVENT).replace("TENTATIVE", cdo);
        let mut one = [Event::new(); 1];
        assert_eq!(ics(text.as_bytes(), &mut one), 1);
        assert_eq!(one[0].wm.get(id::BUSY), want, "{cdo}");
        let mut back = [Event::new(); 1];
        assert_eq!(ics(&event_file(&one[0]), &mut back), 1);
        assert_eq!(back[0], one[0], "{cdo}");
    }
    let plain =
        b"BEGIN:VEVENT\nDTSTART:20261207T090000Z\nSUMMARY:x\nTRANSP:TRANSPARENT\nEND:VEVENT\n";
    let mut one = [Event::new(); 1];
    assert_eq!(ics(plain, &mut one), 1);
    assert_eq!(one[0].wm.get(id::BUSY), b"0");
    // An event with none of them is written as before.
    let mut bare = one[0];
    bare.wm.clear();
    let file = event_file(&bare);
    for name in [
        "TRANSP",
        "CLASS",
        "CATEGORIES",
        "STATUS",
        "ORGANIZER",
        "ATTENDEE",
        "EXDATE",
    ] {
        assert!(!String::from_utf8_lossy(&file).contains(name), "{name}");
    }
}

/// A task as Outlook writes one, with every field Pocket Tasks held.
const WM_TODO: &[u8] = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:1\r\nSUMMARY:File the\\, report\r\nDESCRIPTION:Two copies\\nsigned\r\nDTSTART;VALUE=DATE:20261201\r\nDUE;VALUE=DATE:20261211\r\nPRIORITY:1\r\nSTATUS:IN-PROCESS\r\nPERCENT-COMPLETE:40\r\nCLASS:PRIVATE\r\nCATEGORIES:Business,Year end\r\nRRULE:FREQ=WEEKLY;INTERVAL=2\r\nX-RP-REGENERATES:1\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;VALUE=DATE-TIME:20261210T170000Z\r\nEND:VALARM\r\nEND:VTODO\r\nBEGIN:VTODO\r\nSUMMARY:Done one\r\nDUE:20261205T120000Z\r\nSTATUS:COMPLETED\r\nCOMPLETED:20261204T200000Z\r\nPRIORITY:9\r\nEND:VTODO\r\nBEGIN:VTODO\r\nSUMMARY:Ticked\\; no date\r\nSTATUS:COMPLETED\r\nBEGIN:VALARM\r\nTRIGGER:-PT30M\r\nEND:VALARM\r\nEND:VTODO\r\nBEGIN:VEVENT\r\nSUMMARY:Not a task\r\nDTSTART:20261205T120000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

fn todos(text: &[u8], now: u32, offset: i16) -> Vec<Todo> {
    let mut v = Vec::new();
    todos_each(text, now, offset, |t| {
        v.push(*t);
        true
    });
    v
}

#[test]
fn every_windows_mobile_task_field_comes_in_is_stored_and_goes_out_equal() {
    use crate::store::{Kind, Store, tag};
    use crate::wm::id;
    // Seattle in winter: 8 hours behind UTC.
    let (now, offset) = (date::start_of(day(2026, 12, 5)) + 600, -480i16);
    let got = todos(WM_TODO, now, offset);
    assert_eq!(got.len(), 3, "the event is no task");
    let t = got[0];
    assert_eq!(t.title.get(), b"File the, report");
    assert_eq!(t.note.get(), b"Two copies\nsigned");
    assert_eq!(t.due, Some(day(2026, 12, 11)));
    assert_eq!(t.priority, 3);
    assert_eq!(t.done, None);
    // Every two weeks from the day it was done (regenerating).
    let r = t.rule.unwrap();
    assert_eq!((r.every, r.n, r.after), (Every::Week, 2, true));
    // 17:00 UTC is 9:00 that morning on the device.
    assert_eq!(
        t.remind_at,
        Some(date::start_of(day(2026, 12, 10)) + 9 * 60)
    );
    for (i, want) in [
        (id::START, &b"20261201"[..]),
        (id::TASK_STATUS, b"IN-PROCESS"),
        (id::PERCENT, b"40"),
        (id::SENSITIVITY, b"2"),
        (id::CATEGORIES, b"Business,Year end"),
    ] {
        assert_eq!(t.wm.get(i), want, "field {i}");
    }
    // Done, with its date (noon UTC is still the 5th; done 12:00 the 4th
    // local), and low priority.
    let d = got[1];
    assert_eq!(d.due, Some(day(2026, 12, 5)));
    assert_eq!(d.done, Some(date::start_of(day(2026, 12, 4)) + 12 * 60));
    assert_eq!(d.priority, 1);
    assert!(d.wm.is_empty());
    // Ticked with no date: done now; an alarm before a due day it hasn't
    // got is left.
    assert_eq!(got[2].title.get(), b"Ticked; no date");
    assert_eq!((got[2].done, got[2].remind_at), (Some(now), None));

    // Into the store as the Tasks app keeps a task, and out of it.
    let mut m = std::vec![0u8; 64 * 1024 + crate::store::INDEX_BYTES];
    let mut s = Store::sized(&mut m, 64);
    s.load_start(None);
    let n = |v: u32| v.to_le_bytes();
    let (due, at, pri) = (
        n(t.due.unwrap() as u32),
        n(t.remind_at.unwrap()),
        n(u32::from(t.priority)),
    );
    let rep = n(r.pack(t.due.unwrap()));
    let rec = s
        .put(
            Kind::Task,
            None,
            &[
                (tag::TITLE, t.title.get()),
                (tag::NOTE, t.note.get()),
                (tag::DUE, &due),
                (tag::PRIORITY, &pri),
                (tag::REPEAT, &rep),
                (tag::REMIND_AT, &at),
                (tag::WM, t.wm.bytes()),
            ],
        )
        .unwrap();
    // An edit that names other fields keeps the Windows Mobile ones.
    s.change(rec, &[(tag::TITLE, b"File the, report")]).unwrap();
    let k = s.get(rec).unwrap();
    let out = TodoOut {
        id: k.id,
        title: k.text(tag::TITLE),
        note: k.text(tag::NOTE),
        due: k.num(tag::DUE).map(|d| d as i32),
        priority: k.num(tag::PRIORITY).unwrap_or(0) as u8,
        done: k.num(tag::DONE),
        rule: k
            .num(tag::REPEAT)
            .and_then(|v| Rule::unpack(v, t.due.unwrap())),
        remind_at: k.num(tag::REMIND_AT),
        wm: k.text(tag::WM),
    };
    let write = |o: &TodoOut<'_>| {
        let mut file = Vec::new();
        head(&[], |b| file.extend_from_slice(b));
        todo(o, 0, offset, |b| file.extend_from_slice(b));
        tail(|b| file.extend_from_slice(b));
        file
    };
    let file = write(&out);
    let text = std::str::from_utf8(&file).unwrap();
    for line in [
        "SUMMARY:File the\\, report\r\n",
        "DTSTART;VALUE=DATE:20261201\r\n",
        "DUE;VALUE=DATE:20261211\r\n",
        "PRIORITY:1\r\n",
        "STATUS:IN-PROCESS\r\n",
        "PERCENT-COMPLETE:40\r\n",
        "CLASS:PRIVATE\r\n",
        "CATEGORIES:Business,Year end\r\n",
        "RRULE:FREQ=WEEKLY;INTERVAL=2\r\n",
        "X-RP-REGENERATES:1\r\n",
        "TRIGGER;VALUE=DATE-TIME:20261210T170000Z\r\n",
    ] {
        assert!(text.contains(line), "{line:?} missing from:\n{text}");
    }
    // Read again it is the same task, and a second trip changes no byte.
    let back = todos(&file, now, offset);
    assert_eq!(back, [t]);
    // The done one: its date out in UTC, in again the same.
    let done = TodoOut {
        id: 2,
        title: d.title.get(),
        note: d.note.get(),
        due: d.due,
        priority: d.priority,
        done: d.done,
        rule: d.rule,
        remind_at: d.remind_at,
        wm: d.wm.bytes(),
    };
    let file = write(&done);
    let text = std::str::from_utf8(&file).unwrap();
    assert!(text.contains("STATUS:COMPLETED\r\nCOMPLETED:20261204T200000Z\r\n"));
    assert!(text.contains("PRIORITY:9\r\n"));
    assert_eq!(todos(&file, now, offset), [d]);
    // Events read from a file of tasks: none; tasks from the event
    // reader: none either.
    assert_eq!(all(&file).len(), 0);
}

#[test]
fn a_to_do_file_cut_anywhere_or_of_junk_never_panics() {
    for cut in 0..WM_TODO.len() {
        todos(&WM_TODO[..cut], 0, 0);
        todos(&WM_TODO[cut..], u32::MAX, i16::MIN);
    }
    let junk = b"BEGIN:VTODO\r\nDUE:99999999\r\nCOMPLETED:19000101T000000Z\r\nPRIORITY:\r\nRRULE:FREQ=\r\nDTSTART:\r\nBEGIN:VALARM\r\nTRIGGER;VALUE=DATE-TIME:00000000T999999Z\r\nTRIGGER:-P99999999999W\r\nEND:VTODO\r\n";
    assert_eq!(todos(junk, 0, i16::MAX).len(), 1);
}

#[test]
fn a_day_left_out_is_the_events_own_day_whatever_zone_the_file_names_it_in() {
    // A weekly 9 pm New York meeting; the file leaves one out in UTC,
    // where it is already the next day (02:00 the 15th), one by its zone
    // and one as a bare date.
    let text = b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART;TZID=America/New_York:20261207T210000\r\nDTEND;TZID=America/New_York:20261207T220000\r\nSUMMARY:Late call\r\nRRULE:FREQ=WEEKLY\r\nEXDATE:20261215T020000Z\r\nEXDATE;TZID=America/New_York:20261221T210000\r\nEXDATE;VALUE=DATE:20261228\r\nEXDATE:junk,20261214T210000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let e = all(text)[0];
    assert_eq!(e.zone.get(), b"America/New_York");
    let days: Vec<i32> = e.wm.days_left_out().collect();
    // The 14th twice (UTC's 15th, and the floating one): kept once.
    assert_eq!(
        days,
        [day(2026, 12, 14), day(2026, 12, 21), day(2026, 12, 28)]
    );
    // Written in the start's zone, and read back the same.
    let file = event_file(&e);
    // (Unfolded: the line is longer than a file's 75 columns.)
    let s = String::from_utf8_lossy(&file).replace("\r\n ", "");
    assert!(
        s.contains(
            "EXDATE;TZID=America/New_York:20261214T210000,20261221T210000,20261228T210000\r\n"
        ),
        "{s}"
    );
    assert_eq!(all(&file)[0], e);
    // An all-day repeat writes dates.
    let text = b"BEGIN:VEVENT\nDTSTART;VALUE=DATE:20261207\nRRULE:FREQ=DAILY\nSUMMARY:x\nEXDATE;VALUE=DATE:20261209,20261210\nEND:VEVENT\n";
    let e = all(text)[0];
    let file = event_file(&e);
    assert!(String::from_utf8_lossy(&file).contains("EXDATE;VALUE=DATE:20261209,20261210\r\n"));
    assert_eq!(all(&file)[0], e);
    // More days than an entry holds: the first kept, none half-written.
    let mut w = crate::wm::Wm::new();
    for d in 0..200 {
        w.leave_out(20_000 + d);
    }
    assert_eq!(w.days_left_out().count(), crate::wm::LEFT_OUT_MAX);
    assert!(!w.leave_out(-1) && !w.leave_out(70_000));
}
