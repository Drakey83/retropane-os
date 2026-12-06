//! The days a repeating appointment leaves out (R525: a file's EXDATE, an
//! occurrence deleted on a PC or a phone), kept in their own store field
//! ([`crate::store::tag::LEFT_OUT`]) as the appointment's own wall days.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's Pocket Outlook kept
//! a repeat's exceptions in its database as whole records; Android's
//! calendar provider keeps EXDATE as the text it came in and parses it at
//! every query; iOS expands a rule against a set of dates. Ours reads each
//! EXDATE value once, on the way in, as the day it leaves out of the
//! appointment's own calendar (a UTC or other-zone value moved into the
//! start's zone first, where its day can be the one before or after), and
//! keeps two bytes a day. **Why ours wins:** the question every view,
//! the agenda and the reminders ask beside the rule ("is this day left
//! out?") is a scan of a few bytes with no parsing and no zone sums, the
//! file is written back as one EXDATE line of the start's own kind (what
//! RFC 5545 asks), and 64 days cost 128 bytes.

use crate::net::Short;

/// The days one appointment can leave out.
pub const MAX: usize = 64;

/// The bytes of [`MAX`] days (two each).
pub const BYTES: usize = MAX * 2;

/// The days a stored field leaves out, as they were named.
pub fn days(field: &[u8]) -> impl Iterator<Item = i32> + '_ {
    field
        .as_chunks::<2>()
        .0
        .iter()
        .map(|d| i32::from(u16::from_le_bytes(*d)))
}

/// Whether an appointment whose [`crate::store::tag::LEFT_OUT`] is
/// `field` leaves `day` out (its own wall day, days from 1970). Asked
/// beside [`crate::repeat::Rule::occurs`] wherever a repeat is laid out:
/// Calendar's views, Today's agenda, the reminders.
#[must_use]
pub fn left_out(field: &[u8], day: i32) -> bool {
    let Ok(day) = u16::try_from(day) else {
        return false;
    };
    field
        .as_chunks::<2>()
        .0
        .iter()
        .any(|d| u16::from_le_bytes(*d) == day)
}

/// One appointment's days left out, as they are gathered (a file read, a
/// day deleted).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct LeftOut(Short<BYTES>);

impl LeftOut {
    /// None.
    #[must_use]
    pub const fn new() -> Self {
        Self(Short::new())
    }

    /// The days as a stored field holds them.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.0.get()
    }

    /// Whether it leaves none out.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `day` (the appointment's own wall day) added; once however often it
    /// is named. `false` when there is no room or the day is outside what
    /// two bytes hold: nothing changed.
    pub fn leave_out(&mut self, day: i32) -> bool {
        let Ok(d) = u16::try_from(day) else {
            return false;
        };
        if left_out(self.bytes(), day) {
            return true;
        }
        if self.0.get().len() + 2 > BYTES {
            return false;
        }
        self.0.push(&d.to_le_bytes());
        true
    }

    /// The days left out, first named first.
    pub fn days(&self) -> impl Iterator<Item = i32> + '_ {
        days(self.bytes())
    }

    /// Emptied.
    pub const fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_kept_once_each_and_never_past_room_or_range() {
        let mut l = LeftOut::new();
        assert!(l.leave_out(20_000) && l.leave_out(20_000) && l.leave_out(20_007));
        assert!(left_out(l.bytes(), 20_007) && !left_out(l.bytes(), 20_001));
        assert!(!left_out(l.bytes(), -1) && !left_out(l.bytes(), 70_000));
        for d in 0..200 {
            l.leave_out(21_000 + d);
        }
        assert_eq!(l.days().count(), MAX);
        assert!(!l.leave_out(-1) && !l.leave_out(70_000));
        // A damaged field's odd last byte is no day.
        assert_eq!(days(&[1, 0, 9]).collect::<std::vec::Vec<_>>(), [1]);
    }
}
