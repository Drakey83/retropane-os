//! Alarms (settings-rule0.md "Clock, time zone, alarms"): a time of day,
//! the weekdays it rings on (none: once), and whether it is on.
//!
//! Found: Windows Mobile 5's Clock & Alarms kept three alarms in the
//! registry, rung by the kernel's notification database (a copy of each
//! time that the clock applet registered); iOS and Android keep their
//! clock app's alarms apart from the calendar, with a scheduler of their
//! own.
//!
//! Ours keeps each alarm as an appointment in a hidden calendar of its own
//! ("Alarms"), a minute long, reminded at its start with the alarm's ring
//! and repeated weekly on its days: the OS's one reminder scan
//! ([`crate::remind`]) finds it, and its ring rises until answered, snoozes
//! and rings through mute exactly as an appointment's alarm does, with no
//! second scheduler, list or limit of three. It keeps local wall time (no
//! zone), so a 6:30 AM alarm rings at 6:30 AM wherever the X51v is.
//! Hidden, it stays off Calendar's views until its calendar is shown.

use crate::date;
use crate::repeat::{Every, Rule};
use crate::store::{Kind, Store, tag};

/// The Alarms calendar's source (how it is found again).
pub const SOURCE: &[u8] = b"alarms";
/// Alarms kept at most (the page's room; Windows Mobile kept three).
pub const MAX: usize = 6;
/// The title an alarm rings with.
pub const TITLE: &[u8] = b"Alarm";

/// The title a desktop's timer rings with: an alarm of its own kind,
/// never one of [`list`]'s (R1146).
pub const TIMER: &[u8] = b"Timer";

/// One alarm.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Alarm {
    /// Its record (0: not kept yet).
    pub id: u32,
    /// The minute of the day it rings.
    pub minute: u16,
    /// The weekdays it rings on (bit 0 Monday .. bit 6 Sunday); 0: once.
    pub days: u8,
    /// Whether it is on.
    pub on: bool,
}

impl Alarm {
    /// A new alarm: 7:00 AM on weekdays, on.
    pub const NEW: Self = Self {
        id: 0,
        minute: 7 * 60,
        days: 0b001_1111,
        on: true,
    };
}

/// The Alarms calendar's record, if made.
#[must_use]
pub fn calendar(store: &Store<'_>) -> Option<u32> {
    store
        .all(Kind::Calendar)
        .find(|c| c.text(tag::SOURCE) == SOURCE)
        .map(|c| c.id)
}

/// The Alarms calendar, made the first time (hidden). A store with no
/// calendar yet gets the device's own first, so appointments that name
/// none still belong to it and never to the hidden one (as the Birthdays
/// calendar's first making does).
fn calendar_made(store: &mut Store<'_>) -> Option<u32> {
    if let Some(id) = calendar(store) {
        return Some(id);
    }
    if store.all(Kind::Calendar).next().is_none() {
        store
            .put(
                Kind::Calendar,
                None,
                &[(tag::NAME, b"Calendar"), (tag::COLOUR, &0u32.to_le_bytes())],
            )
            .ok()?;
    }
    store
        .put(
            Kind::Calendar,
            None,
            &[
                (tag::NAME, b"Alarms"),
                (tag::COLOUR, &5u32.to_le_bytes()),
                (tag::SOURCE, SOURCE),
                (tag::HIDDEN, &1u32.to_le_bytes()),
            ],
        )
        .ok()
}

/// The alarms kept, in their record order, into `out`: how many.
pub fn list(store: &Store<'_>, out: &mut [Alarm; MAX]) -> usize {
    let Some(cal) = calendar(store) else {
        return 0;
    };
    let mut n = 0;
    for r in store
        .all(Kind::Appointment)
        .filter(|r| r.num(tag::CAL) == Some(cal) && r.text(tag::TITLE) != TIMER)
    {
        if n == MAX {
            break;
        }
        let start = r.num(tag::START).unwrap_or(0);
        let first = date::day_of(start);
        let days = r
            .num(tag::REPEAT)
            .and_then(|v| Rule::unpack(v, first))
            .map_or(0, |rule| rule.days);
        out[n] = Alarm {
            id: r.id,
            minute: (start % date::DAY_MIN) as u16,
            days,
            on: !r.text(tag::REMIND).is_empty(),
        };
        n += 1;
    }
    n
}

/// The day alarm `a` next rings, after `minute` of `today`: the first of
/// its days (any day when it has none) whose time is still to come.
#[must_use]
pub fn next_day(a: &Alarm, today: i32, minute: u16) -> i32 {
    for d in today..today + 8 {
        let wd = date::weekday(d);
        let wanted = a.days == 0 || a.days & (1 << wd) != 0;
        if wanted && (d > today || a.minute > minute) {
            return d;
        }
    }
    today + 1
}

/// Alarm `a` kept (made, or its record changed), its first ring the next
/// to come after `minute` of `today`: its record's id.
pub fn keep(store: &mut Store<'_>, a: &Alarm, today: i32, minute: u16) -> Option<u32> {
    let cal = calendar_made(store)?;
    let first = next_day(a, today, minute);
    let start = (first as u32) * date::DAY_MIN + u32::from(a.minute);
    let repeat = (a.days != 0).then(|| {
        Rule {
            every: Every::Week,
            n: 1,
            days: a.days & 0x7F,
            until: None,
            after: false,
        }
        .pack(first)
    });
    let zero = 0u32.to_le_bytes();
    let remind: &[u8] = if a.on { &zero } else { &[] };
    let id = (a.id != 0 && store.get(a.id).is_some()).then_some(a.id);
    // Its own tone, if Calendar gave it one, carried.
    let tone = id
        .and_then(|i| store.get(i))
        .and_then(|r| r.text(tag::TONE).first().copied());
    let tone_v = [tone.unwrap_or(0)];
    let tone_b: &[u8] = if tone.is_some() { &tone_v } else { &[] };
    let start_b = start.to_le_bytes();
    let repeat_b = repeat.unwrap_or(0).to_le_bytes();
    let one = 1u32.to_le_bytes();
    let cal_b = cal.to_le_bytes();
    let fields: [(u8, &[u8]); 8] = [
        (tag::TITLE, TITLE),
        (tag::START, &start_b),
        (tag::MINUTES, &one),
        (tag::CAL, &cal_b),
        (tag::REMIND, remind),
        (tag::RING, &[1]),
        (tag::REPEAT, if repeat.is_some() { &repeat_b } else { &[] }),
        (tag::TONE, tone_b),
    ];
    store.put(Kind::Appointment, id, &fields).ok()
}

/// When the timer rings (minutes from 1970, the device's time), while that
/// is after `now`.
#[must_use]
pub fn timer(store: &Store<'_>, now: u32) -> Option<u32> {
    let cal = calendar(store)?;
    store
        .all(Kind::Appointment)
        .filter(|r| r.num(tag::CAL) == Some(cal) && r.text(tag::TITLE) == TIMER)
        .filter_map(|r| r.num(tag::START))
        .find(|&at| at > now)
}

/// The timer set to ring at `at`, or (`None`) stopped; the one before it
/// goes. It is an alarm like any other, so it rings from standby and
/// through mute, and nothing counts while it waits.
pub fn set_timer(store: &mut Store<'_>, at: Option<u32>) -> bool {
    while let Some(id) = calendar(store).and_then(|cal| {
        store
            .all(Kind::Appointment)
            .find(|r| r.num(tag::CAL) == Some(cal) && r.text(tag::TITLE) == TIMER)
            .map(|r| r.id)
    }) {
        if store.remove(id).is_err() {
            return false;
        }
    }
    let Some(at) = at else { return true };
    let Some(cal) = calendar_made(store) else {
        return false;
    };
    let zero = 0u32.to_le_bytes();
    let fields: [(u8, &[u8]); 6] = [
        (tag::TITLE, TIMER),
        (tag::START, &at.to_le_bytes()),
        (tag::MINUTES, &1u32.to_le_bytes()),
        (tag::CAL, &cal.to_le_bytes()),
        (tag::REMIND, &zero),
        (tag::RING, &[1]),
    ];
    store.put(Kind::Appointment, None, &fields).is_ok()
}

/// Alarm `id` taken away.
pub fn remove(store: &mut Store<'_>, id: u32) -> bool {
    store.remove(id).is_ok()
}

/// The days' words: "Every day", "Weekdays", "Weekends", "Once", or the
/// days themselves ("Mon Wed Fri") into `out`: its length.
pub fn days_words(days: u8, out: &mut [u8; 28]) -> usize {
    let fixed: Option<&[u8]> = match days & 0x7F {
        0 => Some(b"Once"),
        0x7F => Some(b"Every day"),
        0b001_1111 => Some(b"Weekdays"),
        0b110_0000 => Some(b"Weekends"),
        _ => None,
    };
    if let Some(w) = fixed {
        out[..w.len()].copy_from_slice(w);
        return w.len();
    }
    const NAMES: [&[u8]; 7] = [b"Mon", b"Tue", b"Wed", b"Thu", b"Fri", b"Sat", b"Sun"];
    let mut n = 0;
    for (k, name) in NAMES.iter().enumerate() {
        if days & (1 << k) != 0 {
            if n > 0 {
                out[n] = b' ';
                n += 1;
            }
            out[n..n + 3].copy_from_slice(name);
            n += 3;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remind;

    fn with_store(f: impl FnOnce(&mut Store<'_>)) {
        let mut s = Store::new(std::vec![0u8; crate::store::MEMORY].leak());
        s.load_start(None);
        f(&mut s);
    }

    // Wednesday, December 16, 2026.
    const WED: i32 = 20_803;

    #[test]
    fn an_alarm_is_kept_listed_changed_and_taken_away() {
        with_store(|s| {
            assert_eq!(date::weekday(WED), 2);
            let mut out = [Alarm::NEW; MAX];
            assert_eq!(list(s, &mut out), 0);
            let id = keep(s, &Alarm::NEW, WED, 8 * 60).unwrap();
            // The device's own calendar first, then the hidden Alarms.
            let cals: std::vec::Vec<_> = s.all(Kind::Calendar).map(|c| c.id).collect();
            assert_eq!(cals.len(), 2);
            assert_eq!(s.get(cals[0]).unwrap().text(tag::NAME), b"Calendar");
            assert_eq!(calendar(s), Some(cals[1]));
            assert_eq!(s.get(cals[1]).unwrap().num(tag::HIDDEN), Some(1));
            assert_eq!(list(s, &mut out), 1);
            assert_eq!(out[0], Alarm { id, ..Alarm::NEW });
            // Past 7 AM on a Wednesday: Thursday is its first ring.
            let r = s.get(id).unwrap();
            assert_eq!(date::day_of(r.num(tag::START).unwrap()), WED + 1);
            // Off, then on again at 6:30 every day.
            keep(
                s,
                &Alarm {
                    id,
                    on: false,
                    ..Alarm::NEW
                },
                WED,
                8 * 60,
            );
            list(s, &mut out);
            assert!(!out[0].on);
            let a = Alarm {
                id,
                minute: 6 * 60 + 30,
                days: 0x7F,
                on: true,
            };
            assert_eq!(keep(s, &a, WED, 8 * 60), Some(id));
            assert_eq!(list(s, &mut out), 1);
            assert_eq!(out[0], a);
            assert!(remove(s, id));
            assert_eq!(list(s, &mut out), 0);
            // The calendars stay, one Alarms calendar however many alarms.
            keep(s, &Alarm::NEW, WED, 0);
            keep(s, &Alarm::NEW, WED, 0);
            assert_eq!(s.all(Kind::Calendar).count(), 2);
        });
    }

    #[test]
    fn a_store_with_a_calendar_keeps_it_first() {
        with_store(|s| {
            let mine = s
                .put(Kind::Calendar, None, &[(tag::NAME, b"Work")])
                .unwrap();
            keep(s, &Alarm::NEW, WED, 0);
            let cals: std::vec::Vec<_> = s.all(Kind::Calendar).map(|c| c.id).collect();
            assert_eq!(cals[0], mine);
            assert_eq!(cals.len(), 2);
        });
    }

    #[test]
    fn the_one_reminder_scan_rings_it_on_its_days_only() {
        with_store(|s| {
            // 6:30 AM, Monday Wednesday Friday.
            let a = Alarm {
                id: 0,
                minute: 390,
                days: 0b001_0101,
                on: true,
            };
            let id = keep(s, &a, WED, 8 * 60).unwrap();
            let r = s.get(id).unwrap();
            let mut rings = std::vec::Vec::new();
            let from = (WED as u32) * date::DAY_MIN;
            remind::alerts(&r, from, from + 8 * date::DAY_MIN, &mut |al| {
                rings.push(al.at)
            });
            rings.sort_unstable();
            let days: std::vec::Vec<_> = rings
                .iter()
                .map(|&m| date::weekday(date::day_of(m)))
                .collect();
            // Friday, Monday, Wednesday (today's 6:30 already gone).
            assert_eq!(days, [4, 0, 2]);
            assert!(rings.iter().all(|m| m % date::DAY_MIN == 390));
            // Off: no ring at all.
            keep(s, &Alarm { id, on: false, ..a }, WED, 8 * 60);
            let r = s.get(id).unwrap();
            let mut any = false;
            remind::alerts(&r, from, from + 7 * date::DAY_MIN, &mut |_| any = true);
            assert!(!any);
        });
    }

    #[test]
    fn a_once_alarm_rings_at_its_next_time() {
        let once = Alarm {
            days: 0,
            minute: 9 * 60,
            ..Alarm::NEW
        };
        assert_eq!(next_day(&once, WED, 8 * 60), WED);
        assert_eq!(next_day(&once, WED, 9 * 60), WED + 1);
        let weekend = Alarm {
            days: 0b110_0000,
            ..once
        };
        assert_eq!(next_day(&weekend, WED, 0), WED + 3);
    }

    #[test]
    fn the_days_read_as_words() {
        let mut b = [0u8; 28];
        let w = |d: u8, b: &mut [u8; 28]| {
            let n = days_words(d, b);
            std::string::String::from_utf8(b[..n].to_vec()).unwrap()
        };
        assert_eq!(w(0, &mut b), "Once");
        assert_eq!(w(0x7F, &mut b), "Every day");
        assert_eq!(w(0b001_1111, &mut b), "Weekdays");
        assert_eq!(w(0b110_0000, &mut b), "Weekends");
        assert_eq!(w(0b001_0101, &mut b), "Mon Wed Fri");
        assert_eq!(w(0b101_1011, &mut b), "Mon Tue Thu Fri Sun");
    }
}
