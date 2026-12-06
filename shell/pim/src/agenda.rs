//! A day's agenda from the one store: the appointments and birthdays that
//! fall on it (repeats, time zones and hidden calendars as Calendar shows
//! them) and the open tasks due by it. One walk shared by every reader
//! (the Today screen's panel, the ring's Agenda page), so the two can
//! never disagree about what today holds.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's Today plug-ins and
//! SPB's Agenda page each walked Pocket Outlook's database their own way
//! (and could disagree: a repeat shown in one and not the other); ours is
//! one function the readers filter, so a fix here is a fix everywhere.

use crate::repeat::Rule;
use crate::store::{Kind, Store, tag};
use crate::{birthdays, date, zone};

/// One occurrence on the day asked or the next.
#[derive(Clone, Copy, Debug)]
pub struct Occ<'a> {
    /// The record (a birthday's: the contact's).
    pub id: u32,
    /// 0: the day asked; 1: the day after.
    pub off: u8,
    /// Its start in the device's time (minutes from midnight); `None` all
    /// day (birthdays too).
    pub at: Option<u16>,
    /// Its length in minutes (all day: 1440).
    pub len: u16,
    /// Its title (a birthday's written out: "Ada's birthday").
    pub title: &'a [u8],
    /// Its calendar record, if any (its colour).
    pub cal: Option<u32>,
    /// A birthday rather than an appointment.
    pub birthday: bool,
}

impl Occ<'_> {
    /// Whether it has ended by `minute` of the day asked (all day: never
    /// before the day ends).
    #[must_use]
    pub fn ended(&self, minute: u16) -> bool {
        self.off == 0 && self.at.is_some_and(|at| at + self.len <= minute)
    }
}

/// Whether calendar record `cal` is hidden (its appointments stay off
/// every view).
fn hidden(s: &Store<'_>, cal: Option<u32>) -> bool {
    cal.and_then(|c| s.get(c))
        .is_some_and(|c| c.num(tag::HIDDEN) == Some(1))
}

/// Every appointment and birthday on `today` and the day after (in the
/// store's order, not sorted), with the device `utc_offset` minutes from
/// UTC and the clock at `minute` (for the device's zone's rules).
pub fn each(
    s: &Store<'_>,
    today: i32,
    minute: u16,
    utc_offset: i32,
    mut out: impl FnMut(&Occ<'_>),
) {
    let local = i64::from(today) * 1440 + i64::from(minute);
    let device = zone::device(s, local, utc_offset).0;
    for r in s.all(Kind::Appointment) {
        let cal = r.num(tag::CAL);
        if hidden(s, cal) {
            continue;
        }
        let start = r.num(tag::START).unwrap_or(0);
        let first = date::day_of(start);
        let wall = (start % date::DAY_MIN) as u16;
        let all_day = r.num(tag::ALL_DAY) == Some(1);
        let len = r.num(tag::MINUTES).unwrap_or(60).clamp(1, 24 * 60) as u16;
        let rule = r.num(tag::REPEAT).and_then(|v| Rule::unpack(v, first));
        // A time kept in another zone shows in the device's, as Calendar
        // shows it (zone::shown, one occurrence at a time: a clock change
        // between two moves one and not the other); a shift can bring
        // yesterday's occurrence into today or push one past it.
        let tz = r.text(tag::ZONE);
        for occ in today - 1..today + 2 {
            let on = match rule {
                Some(x) => {
                    x.occurs(first, occ) && !crate::left_out::left_out(r.text(tag::LEFT_OUT), occ)
                }
                None => first == occ,
            };
            if !on {
                continue;
            }
            let (day, at) = if all_day || tz.is_empty() {
                (occ, wall)
            } else {
                let t = zone::shown(device, tz, date::start_of(occ) + u32::from(wall));
                (date::day_of(t), (t % date::DAY_MIN) as u16)
            };
            let Ok(off) = u8::try_from(day - today) else {
                continue;
            };
            if off > 1 {
                continue;
            }
            out(&Occ {
                id: r.id,
                off,
                at: (!all_day).then_some(at),
                len: if all_day { 24 * 60 } else { len },
                title: r.text(tag::TITLE),
                cal,
                birthday: false,
            });
        }
    }
    // The Birthdays calendar's days, unless it is hidden.
    let bcal = birthdays::calendar(s);
    if !hidden(s, bcal) {
        birthdays::all(s, today, 2, |e| {
            let Some(r) = s.get(e.id) else { return };
            let mut t = [0u8; 48];
            let n = birthdays::title(&r, &e, &mut t);
            out(&Occ {
                id: e.id,
                off: (e.day - today) as u8,
                at: None,
                len: 24 * 60,
                title: &t[..n],
                cal: bcal,
                birthday: true,
            });
        });
    }
}

/// Every open task (steps aside) due on `today` or before: its id, title
/// and whether it is late (due before today), in the store's order.
pub fn due(s: &Store<'_>, today: i32, mut out: impl FnMut(u32, &[u8], bool)) {
    for r in s.all(Kind::Task) {
        if r.num(tag::DONE).is_some() || r.num(tag::PARENT).is_some() {
            continue;
        }
        let Some(d) = r.num(tag::DUE).map(|d| d as i32) else {
            continue;
        };
        if d <= today {
            out(r.id, r.text(tag::TITLE), d < today);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    const TODAY: i32 = 19_723;

    fn store() -> Store<'static> {
        let mem = std::vec![0u8; crate::store::MEMORY].leak();
        let mut s = Store::new(mem);
        s.load_start(None);
        s
    }

    fn appt(s: &mut Store<'_>, title: &[u8], day: i32, at: u32, len: u32) {
        let st = (date::start_of(day) + at).to_le_bytes();
        let ln = len.to_le_bytes();
        s.put(
            Kind::Appointment,
            None,
            &[(tag::TITLE, title), (tag::START, &st), (tag::MINUTES, &ln)],
        )
        .unwrap();
    }

    /// R525: a repeat's day left out is no occurrence.
    #[test]
    fn a_repeat_s_day_left_out_is_not_on_the_agenda() {
        use crate::repeat::{Every, Rule};
        let mut s = store();
        let st = (date::start_of(TODAY - 3) + 630).to_le_bytes();
        let rule = Rule {
            every: Every::Day,
            n: 1,
            days: 0,
            until: None,
            after: false,
        }
        .pack(TODAY - 3)
        .to_le_bytes();
        let mut wm = crate::left_out::LeftOut::new();
        assert!(wm.leave_out(TODAY));
        s.put(
            Kind::Appointment,
            None,
            &[
                (tag::TITLE, b"Standup"),
                (tag::START, &st),
                (tag::MINUTES, &30u32.to_le_bytes()),
                (tag::REPEAT, &rule),
                (tag::LEFT_OUT, wm.bytes()),
            ],
        )
        .unwrap();
        let mut got = Vec::new();
        each(&s, TODAY, 0, 0, |o| got.push(o.off));
        // Tomorrow's only: today's is left out.
        assert_eq!(got, [1]);
    }

    #[test]
    fn today_and_tomorrow_come_and_nothing_else() {
        let mut s = store();
        appt(&mut s, b"Yesterday", TODAY - 1, 600, 60);
        appt(&mut s, b"Dentist", TODAY, 630, 60);
        appt(&mut s, b"Lunch", TODAY, 780, 60);
        appt(&mut s, b"Gym", TODAY + 1, 480, 60);
        appt(&mut s, b"Later", TODAY + 2, 480, 60);
        let mut got = Vec::new();
        each(&s, TODAY, 700, 0, |o| {
            got.push((o.title.to_vec(), o.off, o.at))
        });
        got.sort();
        assert_eq!(
            got,
            [
                (b"Dentist".to_vec(), 0, Some(630)),
                (b"Gym".to_vec(), 1, Some(480)),
                (b"Lunch".to_vec(), 0, Some(780)),
            ]
        );
    }

    #[test]
    fn an_occurrence_has_ended_only_once_its_end_is_past_today() {
        let o = Occ {
            id: 1,
            off: 0,
            at: Some(600),
            len: 60,
            title: b"",
            cal: None,
            birthday: false,
        };
        assert!(!o.ended(659));
        assert!(o.ended(660));
        assert!(!Occ { off: 1, ..o }.ended(1439));
        assert!(!Occ { at: None, ..o }.ended(1439));
    }

    #[test]
    fn open_tasks_due_by_today_come_with_late_ones_marked() {
        let mut s = store();
        let due = |d: i32| (d as u32).to_le_bytes();
        let (a, b, c, d) = (due(TODAY), due(TODAY - 2), due(TODAY + 1), due(TODAY));
        s.put(Kind::Task, None, &[(tag::TITLE, b"Today"), (tag::DUE, &a)])
            .unwrap();
        s.put(Kind::Task, None, &[(tag::TITLE, b"Late"), (tag::DUE, &b)])
            .unwrap();
        s.put(Kind::Task, None, &[(tag::TITLE, b"Soon"), (tag::DUE, &c)])
            .unwrap();
        let one = 1u32.to_le_bytes();
        s.put(
            Kind::Task,
            None,
            &[(tag::TITLE, b"Done"), (tag::DUE, &d), (tag::DONE, &one)],
        )
        .unwrap();
        let mut got = Vec::new();
        super::due(&s, TODAY, |_, t, late| got.push((t.to_vec(), late)));
        got.sort();
        assert_eq!(got, [(b"Late".to_vec(), true), (b"Today".to_vec(), false)]);
    }
}
