//! The to-do reader and writer's tests: a task as Outlook (and so Windows
//! Mobile 5's Tasks through ActiveSync) keeps it, round trips through the
//! store and a written file, and hostile input that must never panic.

extern crate std;
use super::*;
use crate::repeat::Every;
use std::vec::Vec;

fn all(text: &[u8], off: i32) -> Vec<Todo> {
    let mut v = Vec::new();
    each(text, off, |t| {
        v.push(*t);
        true
    });
    v
}

fn day(y: i32, m: u8, d: u8) -> i32 {
    date::days_from(date::Date {
        year: y,
        month: m,
        day: d,
    })
}

/// A task with each of WM5 Tasks' fields (wm-compat.md's table: subject,
/// priority, status, start, due, complete and date completed, reminder,
/// recurrence regenerating, sensitivity, categories, notes) and lines no
/// field here maps. **Likely** as Outlook writes them until an export from
/// the owner's PC is read.
const WM_TASKS: &[u8] = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Microsoft Corporation//Outlook 16.0 MIMEDIR//EN\r\nBEGIN:VTODO\r\nUID:task-1@contoso.example\r\nDTSTAMP:20261205T170000Z\r\nSUMMARY:File the report\r\nDESCRIPTION:Quarterly\\, with charts\\nand the appendix\r\nDTSTART;VALUE=DATE:20261201\r\nDUE;VALUE=DATE:20261210\r\nPRIORITY:1\r\nCLASS:PRIVATE\r\nPERCENT-COMPLETE:40\r\nSTATUS:IN-PROCESS\r\nCATEGORIES:Business,Quarterly\r\nRRULE:FREQ=WEEKLY;INTERVAL=2\r\nX-RETROPANE-REGENERATE:1\r\nX-MS-OLK-MILEAGE:12 miles\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;VALUE=DATE-TIME:20261209T170000Z\r\nEND:VALARM\r\nEND:VTODO\r\nBEGIN:VTODO\r\nUID:task-2@contoso.example\r\nSUMMARY:Call the bank\r\nDUE:20261206T143000\r\nPRIORITY:5\r\nSTATUS:COMPLETED\r\nCOMPLETED:20261205T180000Z\r\nRELATED-TO:task-1@contoso.example\r\nEND:VTODO\r\nBEGIN:VTODO\r\nSUMMARY:Odd rule\r\nRRULE:FREQ=MONTHLY;BYDAY=MO;BYSETPOS=-1\r\nPRIORITY:7\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";

#[test]
fn a_windows_mobile_task_reads_into_the_stores_fields_and_keeps_the_rest() {
    // The device at UTC-8 (Pacific).
    let t = all(WM_TASKS, -480);
    assert_eq!(t.len(), 3);
    let a = &t[0];
    assert_eq!(a.title.get(), b"File the report");
    assert_eq!(a.note.get(), b"Quarterly, with charts\nand the appendix");
    assert_eq!(a.start, Some(day(2026, 12, 1)));
    assert_eq!(a.due, Some(day(2026, 12, 10)));
    assert_eq!(a.priority, 3);
    assert_eq!(a.done, None);
    assert_eq!(a.categories.get(), b"Business\nQuarterly");
    let r = a.rule.unwrap();
    assert!(r.after && r.every == Every::Week && r.n == 2, "{r:?}");
    // The alarm at 17:00 UTC is 9:00 on the device.
    assert_eq!(a.at, Some(date::start_of(day(2026, 12, 9)) + 9 * 60));
    // Sensitivity private: a field of its own now, not a kept line.
    assert!(a.private && !t[1].private);
    let mut kept = Vec::new();
    keep::each_line(a.keep.get(), |l| kept.push(l.to_vec()));
    assert_eq!(
        kept,
        [
            &b"PERCENT-COMPLETE:40"[..],
            b"STATUS:IN-PROCESS",
            b"X-MS-OLK-MILEAGE:12 miles"
        ]
    );
    let b = &t[1];
    assert_eq!(b.due, Some(day(2026, 12, 6)));
    assert_eq!(b.at, Some(date::start_of(day(2026, 12, 6)) + 14 * 60 + 30));
    assert_eq!(b.priority, 0, "Outlook's Normal is no flag");
    assert_eq!(b.done, Some(date::start_of(day(2026, 12, 5)) + 10 * 60));
    assert_eq!(b.parent.get(), b"task-1@contoso.example");
    let c = &t[2];
    assert_eq!(c.rule, None);
    assert_eq!(c.priority, 1);
    assert!(
        c.keep
            .get()
            .starts_with(b"RRULE:FREQ=MONTHLY;BYDAY=MO;BYSETPOS=-1")
    );
}

fn write_all(t: &[Todo], off: i32) -> Vec<u8> {
    let mut b = Vec::new();
    crate::ics::head(&[], |s| b.extend_from_slice(s));
    for (k, x) in t.iter().enumerate() {
        write(x, k as u32 + 1, 29_000_000, off, |s| b.extend_from_slice(s));
    }
    crate::ics::tail(|s| b.extend_from_slice(s));
    b
}

fn store_mem() -> Vec<u8> {
    std::vec![0u8; 64 * 1024 + crate::store::INDEX_BYTES]
}

#[test]
fn tasks_go_through_the_store_and_a_written_file_unchanged() {
    use crate::store::{Kind, Store};
    let read = all(WM_TASKS, -480);
    let mut m = store_mem();
    let mut s = Store::sized(&mut m, 64);
    s.load_start(None);
    let mut back = Vec::new();
    for t in &read {
        let f = Fields::of(t);
        let id = s.put(Kind::Task, None, &f.list(t)).unwrap();
        let mut b = Todo::new();
        read_into(&s.get(id).unwrap(), &mut b);
        b.parent = t.parent;
        assert_eq!(&b, t, "through the store");
        back.push(b);
    }
    let file = write_all(&back, -480);
    let mut again = all(&file, -480);
    let text = std::string::String::from_utf8_lossy(&file);
    // A to-do that came with no UID goes out with one made from its id
    // (so a calendar that reads the file twice updates it, not doubles it).
    assert_eq!(again[2].uid.get(), b"3@retropane.local");
    again[2].uid.clear();
    assert_eq!(again.len(), read.len());
    for (a, r) in again.iter().zip(&read) {
        assert!(
            a == r,
            "{:?} changed:
{text}",
            r.title
        );
    }
    // Done says so itself: the kept "in process" isn't written beside it.
    let mut done = read[0];
    done.done = Some(date::start_of(day(2026, 12, 8)));
    let file = write_all(&[done], -480);
    let text = std::string::String::from_utf8_lossy(&file);
    assert!(
        text.contains("STATUS:COMPLETED\r\nCOMPLETED:20261208T080000Z\r\n"),
        "{text}"
    );
    assert!(
        !text.contains("IN-PROCESS") && !text.contains("PERCENT"),
        "{text}"
    );
    assert!(text.contains("CLASS:PRIVATE"), "{text}");
}

#[test]
fn every_flag_of_ours_comes_back_as_it_went_out() {
    for flag in 0..=3u8 {
        let w = priority_word(flag);
        assert_eq!(w.map_or(0, priority_of), flag);
    }
}

#[test]
fn hostile_files_never_panic() {
    // Cut at every byte, and junk.
    for k in 0..WM_TASKS.len() {
        let _ = all(&WM_TASKS[..k], 0);
    }
    let mut x = 0x2545_f491u32;
    for _ in 0..200 {
        let junk: Vec<u8> = (0..400)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                b"BEGIN:VTODO\r\nEND:DUE;:RRULE=X-\\,\n "[(x % 33) as usize]
            })
            .collect();
        let _ = all(&junk, 840);
    }
    // A to-do never ended, a line of a megabyte, an UNTIL in year 9999.
    let mut big = b"BEGIN:VTODO\r\nSUMMARY:".to_vec();
    big.extend(std::iter::repeat_n(b'x', 1 << 20));
    big.extend_from_slice(b"\r\nRRULE:FREQ=DAILY;UNTIL=99991231\r\nDUE:99991231T235959Z\r\n");
    assert!(all(&big, 840).is_empty());
}
