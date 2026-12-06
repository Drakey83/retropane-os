//! Windows Mobile's fields that no screen of ours shows yet, kept whole
//! (docs/design/wm-compat.md, W1; the owner, 2026-12-04: "all of the apps
//! that we are building now work with and are compatible with all of the
//! information that would work with there WM counterparts").
//!
//! Iterate, don't imitate (rule 0). Windows Mobile 5 gave each of a
//! contact's ~60 properties its own column of `pim.vol` (a database
//! engine); Palm's conduits dropped what the handheld lacked; Android
//! keeps a row per datum in a `data` table (SQLite). The store here holds
//! 24 fields a record at most and no engine, and a card is read on a
//! program's stack. Ours: **one field** ([`crate::store::tag::WM`]) of
//! small entries, each an id from the fixed list below, a length and the
//! text. A record without such fields pays nothing; one with all of them
//! pays their text and two bytes each; an edit on the device carries the
//! field whole (`Store::change` keeps what the caller doesn't name); and
//! ActiveSync's and LegacySync's mappers find a property by its id, with
//! no parsing of names. What a file brings in goes out again
//! (`rp_pim::vcard`, `rp_pim::ics`).
//!
//! The ids are the store's format: never renumbered, new ones added at
//! the end of their range. Sources (likely, until checked against a real
//! WM5 device's records: wm-compat.md): POOM's `IContact`, `IAppointment`
//! and `ITask` properties, and `[MS-ASCNTC]`, `[MS-ASCAL]`, `[MS-ASTASK]`.

/// The room the entries of one record have. A contact with every field
/// below at an ordinary length takes about 300 bytes.
pub const BYTES: usize = 400;

/// The longest text one entry keeps (its length is one byte).
pub const VALUE_MAX: usize = 255;

/// What each entry is.
pub mod id {
    // A contact's (1-39).
    /// The name's prefix ("Dr."): POOM `Title`.
    pub const PREFIX: u8 = 1;
    /// The middle name.
    pub const MIDDLE: u8 = 2;
    /// The name's suffix ("Jr.").
    pub const SUFFIX: u8 = 3;
    /// The nickname.
    pub const NICKNAME: u8 = 4;
    /// The department of the company.
    pub const DEPARTMENT: u8 = 5;
    /// The office's location.
    pub const OFFICE: u8 = 6;
    /// The instant-messaging address.
    pub const IM: u8 = 7;
    /// The spouse's name.
    pub const SPOUSE: u8 = 8;
    /// The children's names.
    pub const CHILDREN: u8 = 9;
    /// The assistant's name.
    pub const ASSISTANT: u8 = 10;
    /// The manager's name.
    pub const MANAGER: u8 = 11;
    /// The ringtone's file.
    pub const RINGTONE: u8 = 12;
    /// The account name.
    pub const ACCOUNT: u8 = 13;
    /// The customer id.
    pub const CUSTOMER: u8 = 14;
    /// Which address the record's own one is: `H` home, `W` work, `O`
    /// other (absent: home).
    pub const ADR_KIND: u8 = 15;
    /// A second address: its kind's letter, then its seven parts as a
    /// vCard writes them (`;` apart, escapes kept).
    pub const ADR2: u8 = 16;
    /// A third, as [`ADR2`].
    pub const ADR3: u8 = 17;

    // An appointment's (40-59).
    /// Shown as: `0` free, `1` tentative, `2` busy, `3` out of office
    /// (absent: busy).
    pub const BUSY: u8 = 40;
    /// The meeting's state as iCalendar's STATUS word (`TENTATIVE`,
    /// `CONFIRMED`, `CANCELLED`).
    pub const STATUS: u8 = 41;
    /// The organiser, as iCalendar's ORGANIZER line after its name
    /// (parameters and address).
    pub const ORGANISER: u8 = 42;
    /// The attendees, each as its ATTENDEE line after the name, a line
    /// break between two; [`ATTENDEES_MORE`] goes on.
    pub const ATTENDEES: u8 = 43;
    /// More attendees, as [`ATTENDEES`].
    pub const ATTENDEES_MORE: u8 = 44;
    /// The days a repeating appointment leaves out (a file's EXDATE, an
    /// occurrence deleted): the appointment's own wall days, two bytes
    /// each (days from 1970, little-endian), [`super::LEFT_OUT_MAX`] at
    /// most ([`super::left_out`], [`super::Wm::leave_out`]).
    pub const EXDATES: u8 = 45;
    /// The reminder's sound file.
    pub const SOUND: u8 = 46;

    // A task's (60-79).
    /// The day it starts, as iCalendar's DTSTART value.
    pub const START: u8 = 60;
    /// The state as iCalendar's STATUS word (`NEEDS-ACTION`, `IN-PROCESS`,
    /// `COMPLETED`, `CANCELLED`).
    pub const TASK_STATUS: u8 = 61;
    /// How far along it is, 0 to 100, as text.
    pub const PERCENT: u8 = 62;
    /// `1` when its repeat counts from the day it was done (a
    /// regenerating task), not from a fixed day.
    pub const REGENERATES: u8 = 63;

    // Shared by the three (100-).
    /// The categories, as a vCard or iCalendar writes the list (a comma
    /// between two, a comma in a name escaped).
    pub const CATEGORIES: u8 = 100;
    /// The sensitivity: `0` normal, `1` personal, `2` private, `3`
    /// confidential (absent: normal).
    pub const SENSITIVITY: u8 = 101;
}

/// The days a stored field leaves out, as they were named.
pub fn days_left_out(field: &[u8]) -> impl Iterator<Item = i32> + '_ {
    entries(field)
        .find(|e| e.0 == id::EXDATES)
        .map_or(&[][..], |e| e.1)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|d| i32::from(u16::from_le_bytes(*d)))
}

/// The days one appointment can leave out (two bytes each in an entry).
pub const LEFT_OUT_MAX: usize = VALUE_MAX / 2;

/// Whether a repeating appointment leaves `day` out (its own wall day,
/// days from 1970): `field` is its stored [`crate::store::tag::WM`].
/// Asked beside [`crate::repeat::Rule::occurs`] wherever a repeat is laid
/// out (R525: Calendar's views, Today's agenda, the reminders).
#[must_use]
pub fn left_out(field: &[u8], day: i32) -> bool {
    let Ok(day) = u16::try_from(day) else {
        return false;
    };
    entries(field)
        .find(|e| e.0 == id::EXDATES)
        .is_some_and(|e| {
            e.1.as_chunks::<2>()
                .0
                .iter()
                .any(|d| u16::from_le_bytes(*d) == day)
        })
}

/// One record's entries. Its calls are built once each (an app built for
/// speed inlined them at every field of the vCard reader: Contacts' file
/// grew 6.6 KB, past the shell's program buffer).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wm {
    b: [u8; BYTES],
    n: usize,
}

impl Default for Wm {
    fn default() -> Self {
        Self::new()
    }
}

/// The entries of a stored field: each id with its text. A damaged tail
/// (a length past the end) ends the list.
pub fn entries(mut b: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    core::iter::from_fn(move || {
        let [id, len, rest @ ..] = b else { return None };
        let v = rest.get(..usize::from(*len))?;
        b = &rest[v.len()..];
        Some((*id, v))
    })
}

impl Wm {
    /// None.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            b: [0; BYTES],
            n: 0,
        }
    }

    /// A stored field's entries (what doesn't fit, or a damaged tail, is
    /// left out).
    #[must_use]
    #[inline(never)]
    pub fn of(field: &[u8]) -> Self {
        let mut w = Self::new();
        for (id, v) in entries(field) {
            let _ = w.set(id, v);
        }
        w
    }

    /// Emptied (its bytes too: two empty ones are equal).
    pub const fn clear(&mut self) {
        *self = Self::new();
    }

    /// Whether it holds nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// The field to store.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.b[..self.n]
    }

    /// Entry `id`'s text (empty: none).
    #[must_use]
    #[inline(never)]
    pub fn get(&self, id: u8) -> &[u8] {
        entries(self.bytes())
            .find(|e| e.0 == id)
            .map_or(&[], |e| e.1)
    }

    /// Entry `id` set to `value` (cut at [`VALUE_MAX`], on a character's
    /// edge; empty takes the entry out). Entries are kept in the order of
    /// their ids, so the same fields are the same bytes however they
    /// came. `false` when there is no room: nothing changed.
    #[inline(never)]
    pub fn set(&mut self, id: u8, value: &[u8]) -> bool {
        let mut end = value.len().min(VALUE_MAX);
        while end > 0 && end < value.len() && value[end] & 0xC0 == 0x80 {
            end -= 1;
        }
        let value = &value[..end];
        // Where the entry is now (and its whole length), or where it
        // goes: before the first one of a higher id.
        let mut at = 0;
        let mut old_len = 0;
        while at + 2 <= self.n && self.b[at] <= id {
            let len = 2 + usize::from(self.b[at + 1]);
            if self.b[at] == id {
                old_len = len;
                break;
            }
            at += len;
        }
        let new_len = if value.is_empty() { 0 } else { 2 + value.len() };
        if self.n - old_len + new_len > BYTES {
            return false;
        }
        self.b.copy_within(at + old_len..self.n, at + new_len);
        if new_len != 0 {
            self.b[at] = id;
            self.b[at + 1] = value.len() as u8;
            self.b[at + 2..at + new_len].copy_from_slice(value);
        }
        let n = self.n - old_len + new_len;
        // The freed tail zeroed: equal contents are equal values.
        self.b[n..self.n.max(n)].fill(0);
        self.n = n;
        true
    }

    /// `day` (the appointment's own wall day) added to the days it leaves
    /// out; once however often it is named. `false` when there is no room
    /// or the day is outside what two bytes hold: nothing changed.
    pub fn leave_out(&mut self, day: i32) -> bool {
        let Ok(d) = u16::try_from(day) else {
            return false;
        };
        if left_out(self.bytes(), day) {
            return true;
        }
        if self.get(id::EXDATES).len() / 2 >= LEFT_OUT_MAX {
            return false;
        }
        self.add(id::EXDATES, b"", &d.to_le_bytes())
    }

    /// The days left out, oldest named first.
    pub fn days_left_out(&self) -> impl Iterator<Item = i32> + '_ {
        days_left_out(self.bytes())
    }

    /// `value` added to entry `id` after `sep` (or set, when the entry is
    /// empty). `false` when it doesn't fit: nothing changed.
    #[inline(never)]
    pub fn add(&mut self, id: u8, sep: &[u8], value: &[u8]) -> bool {
        if value.is_empty() {
            return true;
        }
        let mut all = [0u8; VALUE_MAX];
        let had = self.get(id);
        let lead = if had.is_empty() { 0 } else { sep.len() };
        let n = had.len() + lead + value.len();
        if n > VALUE_MAX {
            return false;
        }
        all[..had.len()].copy_from_slice(had);
        all[had.len()..had.len() + lead].copy_from_slice(&sep[..lead]);
        all[had.len() + lead..n].copy_from_slice(value);
        self.set(id, &all[..n])
    }

    /// Every entry `other` has and this lacks, taken (a merge of two
    /// records of one person). How many found no room.
    #[inline(never)]
    pub fn take_missing(&mut self, other: &Self) -> u16 {
        let mut lost = 0;
        for (id, v) in entries(other.bytes()) {
            if self.get(id).is_empty() && !self.set(id, v) {
                lost += 1;
            }
        }
        lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_set_replaced_and_taken_out_in_place() {
        let mut w = Wm::new();
        assert!(w.is_empty() && w.get(id::MIDDLE).is_empty());
        assert!(w.set(id::MIDDLE, b"Quincy"));
        assert!(w.set(id::SPOUSE, b"Abigail"));
        assert!(w.set(id::CATEGORIES, b"Family,Business"));
        assert_eq!(w.get(id::SPOUSE), b"Abigail");
        // Longer and shorter in place, the others untouched, in id order
        // whatever order they came in.
        assert!(w.set(id::NICKNAME, b"Johnny"));
        assert!(w.set(id::NICKNAME, b""));
        assert!(w.set(id::SPOUSE, b"Abigail Smith Adams"));
        assert!(w.set(id::MIDDLE, b"Q."));
        let ids: Vec<u8> = entries(w.bytes()).map(|e| e.0).collect();
        assert_eq!(ids, [id::MIDDLE, id::SPOUSE, id::CATEGORIES]);
        assert_eq!(w.get(id::MIDDLE), b"Q.");
        assert_eq!(w.get(id::SPOUSE), b"Abigail Smith Adams");
        assert_eq!(w.get(id::CATEGORIES), b"Family,Business");
        // The stored field read back is the same value.
        assert_eq!(Wm::of(w.bytes()), w);
        // Taken out: equal to one never given it.
        assert!(w.set(id::SPOUSE, b""));
        let mut v = Wm::new();
        v.set(id::MIDDLE, b"Q.");
        v.set(id::CATEGORIES, b"Family,Business");
        assert_eq!(w, v);
    }

    #[test]
    fn the_limits_refuse_whole_and_cut_on_a_characters_edge() {
        let mut w = Wm::new();
        // 255 bytes an entry: a longer text is cut, never inside "é".
        let mut long = vec![b'a'; 254];
        long.extend_from_slice("é".as_bytes());
        assert!(w.set(id::CHILDREN, &long));
        assert_eq!(w.get(id::CHILDREN), &long[..254]);
        // No room: refused, nothing changed.
        let before = w;
        assert!(!w.set(id::OFFICE, &[b'x'; 200]));
        assert_eq!(w, before);
        // Exactly full is taken: 256 used, 144 left = 2 + 142.
        assert!(w.set(id::OFFICE, &[b'x'; 142]));
        assert_eq!(w.bytes().len(), BYTES);
        assert!(!w.set(id::IM, b"a"));
        // A damaged field: the whole entries before the damage (the
        // office's comes first, its id the lower).
        let part = Wm::of(&w.bytes()[..290]);
        assert_eq!(part.get(id::OFFICE), &[b'x'; 142]);
        assert!(part.get(id::CHILDREN).is_empty());
        assert!(Wm::of(&[id::IM]).is_empty());
    }

    #[test]
    fn adding_joins_and_a_merge_takes_only_what_is_missing() {
        let mut w = Wm::new();
        assert!(w.add(id::CHILDREN, b", ", b"Nabby"));
        assert!(w.add(id::CHILDREN, b", ", b"John"));
        assert!(w.add(id::CHILDREN, b", ", b""));
        assert_eq!(w.get(id::CHILDREN), b"Nabby, John");
        assert!(!w.add(id::CHILDREN, b", ", &[b'x'; 250]));
        assert_eq!(w.get(id::CHILDREN), b"Nabby, John");
        let mut other = Wm::new();
        other.set(id::CHILDREN, b"Charles");
        other.set(id::MANAGER, b"George");
        assert_eq!(w.take_missing(&other), 0);
        assert_eq!(w.get(id::CHILDREN), b"Nabby, John");
        assert_eq!(w.get(id::MANAGER), b"George");
    }
}
