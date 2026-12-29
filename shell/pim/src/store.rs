//! The organiser's one store (docs/design/pim-store.md): appointments,
//! contacts, tasks and notes as records in RAM, kept on the card as a log
//! in two fixed files that never change size.
//!
//! - **In RAM:** the records as they were written, one after another, in
//!   the caller's memory (the arena), and an index of the live ones (the
//!   newest of each id) after it. Nothing is changed in place: a change
//!   appends the record's new version, a removal appends a tombstone.
//! - **On the card:** two slots of [`SLOT_SECTORS`] sectors. A slot is a
//!   header sector (its generation) and then groups: 16 bytes of header
//!   (magic, generation, length, CRC-32) and the arena's bytes, padded to
//!   whole sectors. A change is one group at the slot's tail, usually one
//!   sector. A group that is torn, damaged or of another generation ends
//!   the log, so a power cut loses at most the change being written.
//! - **When a slot or the arena fills:** the live records are packed and
//!   written to the other slot, whose header (a generation one higher) goes
//!   last. Until that header is on the card, the old slot is the truth.
//!
//! The store does no I/O: [`Store::load_want`] and [`Store::next_write`]
//! say which sector to read or write, and the caller (the device's loop,
//! a test's card image) does it, a sector a pass.

/// Bytes in a sector.
pub const SECTOR: usize = 512;
/// Sectors in a slot file (1 MiB).
pub const SLOT_SECTORS: u32 = 2048;
/// The index's room: live records in all.
pub const INDEX_MAX: usize = 2048;
/// The longest field (a note's text).
pub const TEXT_MAX: usize = 2000;
/// The most fields a record holds (a contact with every field Windows
/// Mobile kept is 25: wm-compat.md; it was 16 before them).
pub const FIELDS_MAX: usize = 32;
/// Bytes of the caller's memory the index takes (the arena gets the rest).
pub const INDEX_BYTES: usize = 8 * INDEX_MAX;
/// The memory a store is given on the device: a 256 KiB arena and the index.
pub const MEMORY: usize = 256 * 1024 + INDEX_BYTES;

const GROUP_HEAD: usize = 16;
/// A group's payload at most: eight sectors less its header.
const GROUP_MAX: usize = 8 * SECTOR - GROUP_HEAD;
const REC_HEAD: usize = 8;
const GROUP_MAGIC: u32 = 0x3147_5052; // "RPG1"
const SLOT_MAGIC: &[u8; 8] = b"RPPIMS01";
const DELETED: u8 = 1;
/// The name of a [`Kind::Data`] record that stands for a removed one its
/// server still has ([`Store::remove`]).
pub const GONE: &[u8] = b"gone";
/// The name of a [`Kind::Data`] record that is an address book a server
/// keeps (R247).
pub const BOOK: &[u8] = b"book";

/// What a record is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A calendar appointment.
    Appointment = 1,
    /// A contact.
    Contact = 2,
    /// A task.
    Task = 3,
    /// A note.
    Note = 4,
    /// A calendar (version 2): its name, colour and where it syncs from.
    Calendar = 5,
    /// A task list (version 2): its name and colour.
    List = 6,
    /// An app's kept data (version 2), by name: the money rates and their
    /// day.
    Data = 7,
    /// A page of a note's handwriting past the note's own record: the
    /// note is its `PARENT`, its strokes follow those of the pages added
    /// before it (ids rise). No screen lists it: only its note reads it.
    Ink = 8,
}

impl Kind {
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    const fn of(b: u8) -> Option<Self> {
        Some(match b {
            1 => Self::Appointment,
            2 => Self::Contact,
            3 => Self::Task,
            4 => Self::Note,
            5 => Self::Calendar,
            6 => Self::List,
            7 => Self::Data,
            8 => Self::Ink,
            _ => return None,
        })
    }
}

/// The fields' tags. Text is UTF-8; a number is four bytes, little-endian.
/// A reader skips tags it doesn't know, so later versions can add fields.
pub mod tag {
    /// Appointment and task: what it is.
    pub const TITLE: u8 = 1;
    /// Appointment: where.
    pub const PLACE: u8 = 2;
    /// Appointment, contact, task: free text.
    pub const NOTE: u8 = 3;
    /// Appointment: its start, local minutes from 1970.
    pub const START: u8 = 4;
    /// Appointment: how long, minutes.
    pub const MINUTES: u8 = 5;
    /// Appointment: 1 when it takes the whole day.
    pub const ALL_DAY: u8 = 6;
    /// Appointment: remind this many minutes before (absent: no reminder).
    pub const REMIND: u8 = 7;
    /// Contact: first name.
    pub const FIRST: u8 = 10;
    /// Contact: last name.
    pub const LAST: u8 = 11;
    /// Contact: company.
    pub const COMPANY: u8 = 12;
    /// Contact: mobile phone.
    pub const MOBILE: u8 = 13;
    /// Contact: home phone.
    pub const HOME: u8 = 14;
    /// Contact: work phone.
    pub const WORK: u8 = 15;
    /// Contact: e-mail address.
    pub const EMAIL: u8 = 16;
    /// Contact: postal address.
    pub const ADDRESS: u8 = 17;
    /// Task: the day it is due (days from 1970; absent: no date).
    pub const DUE: u8 = 20;
    /// Task: its flag, 0 none, 1 low, 2 medium, 3 high (Tasks' own scale;
    /// version 1's doc said 0 low, 1 normal, 2 high, which no app wrote).
    pub const PRIORITY: u8 = 21;
    /// Task: when it was completed, local minutes (absent: open).
    pub const DONE: u8 = 22;
    /// Note: its text.
    pub const TEXT: u8 = 30;
    /// Note: when it was last changed, local minutes.
    pub const CHANGED: u8 = 31;

    // Version 2 (2026-11-14; a reader of version 1 skips them).
    /// Appointment: its calendar's record id. Contact: its address book's
    /// (a [`super::Kind::Data`] named [`super::BOOK`]); absent: here alone.
    pub const CAL: u8 = 8;
    /// Appointment, task: how it repeats ([`crate::repeat::Rule`], packed).
    pub const REPEAT: u8 = 9;
    /// Contact: 1 when a favourite.
    pub const FAVOURITE: u8 = 18;
    /// Contact: the birthday, days from 1970 (the year 0004 when unknown).
    pub const BIRTHDAY: u8 = 19;
    /// Task: its list's record id.
    pub const LIST: u8 = 23;
    /// Task: the task it is a step of.
    pub const PARENT: u8 = 24;
    /// Task: remind at, local minutes.
    pub const REMIND_AT: u8 = 25;
    /// Note, calendar, list: its identity colour (0-7).
    pub const COLOUR: u8 = 32;
    /// Note: 1 when pinned.
    pub const PINNED: u8 = 33;
    /// Note: handwriting, strokes as packed points (`rp_app_notes`).
    pub const INK: u8 = 34;
    /// Calendar, list: its name.
    pub const NAME: u8 = 35;
    /// Note: the handwriting that follows [`INK`]'s (whole strokes; a
    /// field holds [`super::TEXT_MAX`] bytes).
    pub const INK_MORE: u8 = 39;
    /// Calendar: where it syncs from (an iCal link, a CalDAV address, or
    /// "google"; absent: on this device only).
    pub const SOURCE: u8 = 36;
    /// Calendar: 1 when hidden from the views.
    pub const HIDDEN: u8 = 37;
    /// Note: its paper (0 ruled, 1 plain, 2 grid).
    pub const PAPER: u8 = 38;
    /// Task, repeating: the days it was done, two bytes each (days from
    /// 1970, little-endian), newest last, [`DONE_LOG_MAX`] at most. The
    /// task itself moves on to its next day ([`crate::repeat::Rule::next_after`]),
    /// so the log is what counts its past completions.
    pub const DONE_LOG: u8 = 40;
    /// The completions [`DONE_LOG`] keeps.
    pub const DONE_LOG_MAX: usize = 32;

    // Contacts and calendar version 3 (2026-11-23, tags 50-59; a reader of
    // version 2 skips them). [`BIRTHDAY`] and [`ANNIVERSARY`] are the day
    // count from 1970 as a little-endian i32, the year 0004 when the year
    // is unknown ([`crate::contact::Day`]).
    /// Contact: the anniversary, kept as [`BIRTHDAY`] is.
    pub const ANNIVERSARY: u8 = 50;
    /// Contact: a web address.
    pub const WEBSITE: u8 = 51;
    /// Contact: the phones and e-mails past the first ones, each with its
    /// own label ([`crate::contact::entries`]).
    pub const MORE: u8 = 52;
    /// Contact: the job title.
    pub const JOB: u8 = 53;
    /// Appointment: the time zone its [`START`] is the wall time of
    /// (an IANA name: `rp_pim::zone`); absent: the device's own (it
    /// moves with it).
    pub const ZONE: u8 = 54;

    /// A page of a note's text (a [`super::Kind::Ink`] record holding
    /// [`TEXT`] and this): where it goes among the note's pages, lowest
    /// first after the note's own text (`rp_app_notes::doc`). Tags 60-64
    /// are Notes' (group D, 2026-11-23).
    pub const ORDER: u8 = 60;

    // Group E's (70-72; group A owns 50-59, group D 60-64).
    /// Contact: where its address is, latitude then longitude, millionths
    /// of a degree, each four bytes little-endian (signed). Kept with the
    /// address so its map's pin shows with no connection; dropped when
    /// the address changes (contacts-rule0.md "Where they are").
    pub const GEO: u8 = 70;

    // R411's (80-81): how an alert rings (docs/design/notifications.md
    // "Alarms"). Absent: the app's default from its Settings.
    /// Appointment or task: 0 a chime once, 1 an alarm (rising, until
    /// STOP or a snooze, missed after 5 minutes).
    pub const RING: u8 = 80;
    /// Appointment or task: its tone, 0-5 (`rp_audio::chime::TONES`).
    pub const TONE: u8 = 81;

    // Windows Mobile compatibility (wm-compat.md W1/W2, 2026-12-05; a
    // reader of an older version skips them). 41-44 are any record's.
    /// Appointment, contact, task: its categories, one name a line
    /// (Windows Mobile's one list shared by the three apps).
    pub const CATEGORIES: u8 = 41;
    /// Appointment, contact, task: the vCard or iCal lines it came with
    /// that no field here maps, each whole and ended by CR LF
    /// ([`crate::keep`]): written back after the mapped fields.
    pub const KEEP: u8 = 42;
    /// Appointment, contact, task: the UID it came with (Outlook and a
    /// sync partner match records by it); absent: made from the id.
    pub const UID: u8 = 43;
    /// Appointment: the days its repeat leaves out (a file's EXDATE, R525),
    /// two bytes each ([`crate::left_out`]).
    pub const LEFT_OUT: u8 = 45;
    /// Contact: what its address is (vCard's TYPE: "home", "work",
    /// "postal"); absent: home.
    pub const ADDRESS_KIND: u8 = 44;
    // A sync's (R247, `crate::davsync`; a reader of an older version skips
    // them).
    /// Appointment, contact: where it lies on its server: its calendar's
    /// or address book's record id
    /// (four bytes), its name in that calendar, and for one moved
    /// occurrence of a repeat a line break and its RECURRENCE-ID.
    pub const HREF: u8 = 46;
    /// Appointment, contact: its server copy's version (WebDAV's ETag).
    pub const ETAG: u8 = 47;
    /// Appointment, contact: its fields' sums as the server last had them, so a
    /// change made here is known whoever made it.
    pub const BASE: u8 = 48;
    /// Calendar, address book: how far its server's changes were taken (RFC 6578).
    pub const TOKEN: u8 = 49;
    /// Calendar, address book: 1 when its server lets this account only read it.
    pub const READ_ONLY: u8 = 29;
    /// Task: the day it starts (days from 1970, as [`DUE`]).
    pub const START_DAY: u8 = 26;
    /// Task or appointment: private (iCalendar's `CLASS:PRIVATE` or
    /// `CONFIDENTIAL`, Windows Mobile's Sensitivity): its title shown in
    /// its own app only ([`super::Rec::title_shown`]); present means yes.
    pub const PRIVATE: u8 = 27;
    /// Appointment: how its time shows to others (Outlook's busy status,
    /// iCalendar's `X-MICROSOFT-CDO-BUSYSTATUS` and `TRANSP`): 0 free, 1
    /// tentative, 2 busy, 3 away (out of office); absent: busy.
    pub const BUSY: u8 = 28;
    /// Contact: the name's title before it ("Dr.").
    pub const PREFIX: u8 = 55;
    /// Contact: middle name.
    pub const MIDDLE: u8 = 56;
    /// Contact: the suffix after it ("Jr.").
    pub const SUFFIX: u8 = 57;
    /// Contact: nickname.
    pub const NICKNAME: u8 = 58;
    /// Contact: department (vCard's ORG after the company).
    pub const DEPARTMENT: u8 = 59;
}

/// A record as stored: read-only.
#[derive(Clone, Copy, Debug)]
pub struct Rec<'a> {
    /// What it is.
    pub kind: Kind,
    /// Its id: the same through every change.
    pub id: u32,
    body: &'a [u8],
}

impl<'a> Rec<'a> {
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn field(&self, want: u8) -> Option<&'a [u8]> {
        let mut b = self.body;
        while let [t, l0, l1, rest @ ..] = b {
            let n = usize::from(u16::from_le_bytes([*l0, *l1]));
            let (data, after) = rest.split_at_checked(n)?;
            if *t == want {
                return Some(data);
            }
            b = after;
        }
        None
    }

    /// Every field as it is stored, its tag and bytes (a record copied
    /// whole: Notes' Create Copy).
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn fields(&self) -> impl Iterator<Item = (u8, &'a [u8])> {
        let mut b = self.body;
        core::iter::from_fn(move || {
            let [t, l0, l1, rest @ ..] = b else {
                return None;
            };
            let n = usize::from(u16::from_le_bytes([*l0, *l1]));
            let (data, after) = rest.split_at_checked(n)?;
            b = after;
            Some((*t, data))
        })
    }

    /// A text field (empty when absent).
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn text(&self, tag: u8) -> &'a [u8] {
        self.field(tag).unwrap_or(&[])
    }

    /// A number field.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn num(&self, tag: u8) -> Option<u32> {
        let d: [u8; 4] = self.field(tag)?.try_into().ok()?;
        Some(u32::from_le_bytes(d))
    }

    /// Its title as shown outside its own app (Today, a reminder, the
    /// alarm's card, the lock screen): a private one's kind in its place,
    /// so a glance at the X51v gives nothing away (Windows Mobile's
    /// Sensitivity only told Outlook; iOS hides a locked screen's
    /// previews the same way).
    #[must_use]
    pub fn title_shown(&self) -> &'a [u8] {
        match (self.num(tag::PRIVATE).is_some(), self.kind) {
            (false, _) => self.text(tag::TITLE),
            (true, Kind::Task) => b"Private task",
            (true, _) => b"Private appointment",
        }
    }
}

/// Why a change wasn't taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// A field over [`TEXT_MAX`], or a record too long for a group.
    TooLong,
    /// No room: the arena or the index is full of live records.
    Full,
    /// No record of that id.
    NotFound,
    /// The card's records are still being read: nothing changes until
    /// [`Store::loaded`].
    Loading,
    /// A store lent to read only ([`Store::lend_to_read`]): nothing it
    /// holds may change.
    ReadOnly,
}

/// A sector of a slot file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct At {
    /// The slot file: 0 or 1.
    pub slot: u8,
    /// The sector inside it.
    pub sector: u32,
}

#[derive(Clone, Copy, Debug)]
struct Group {
    len: usize,
    sectors: u32,
    sent: u32,
    crc: u32,
}

#[derive(Clone, Copy, Debug)]
struct Loading {
    /// The group being read: its length, CRC, and the bytes had so far.
    group: Option<(usize, u32, usize)>,
}

/// The store.
pub struct Store<'a> {
    buf: &'a mut [u8],
    arena: usize,
    used: usize,
    n: usize,
    next_id: u32,
    slot_sectors: u32,
    /// The slot the card's truth is in, its generation, and where its log
    /// ends.
    active: u8,
    generation: u32,
    tail: u32,
    /// The last whole group's first sector in that log and its bytes, to
    /// know the log again by ([`Self::stands`]); no bytes: none yet.
    last: (u32, usize),
    /// The CRC-32 a group cut short at the log's end names (0: none there).
    torn: u32,
    /// Arena bytes on the card (in `target`'s slot).
    flushed: usize,
    /// The slot being written when it isn't `active` yet, and its
    /// generation: its header goes last.
    switching: Option<(u8, u32)>,
    group: Option<Group>,
    loading: Option<Loading>,
    loaded: bool,
    failures: u8,
    changes: u32,
    /// Packed since it was lent ([`Self::lend`]).
    packed: bool,
    /// An app failed while it could change the records ([`Self::doubt`]).
    doubtful: bool,
    /// Lent to read only: every change refused ([`Error::ReadOnly`]).
    read_only: bool,
}

/// A place in a store's log: the log only ever grows at its end until it
/// is packed, so this names every record it held then (docs/design/
/// legacysync-live.md).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Place {
    /// Which packing of it.
    pub generation: u32,
    /// Its bytes.
    pub used: u32,
    /// Their last sector's CRC-32: another card's log of the same length
    /// isn't taken for this one.
    pub crc: u32,
}

/// What a lent store ([`Store::lend`]) says it became, as plain numbers:
/// the arena's bytes used, the records, the next id, the changes, and
/// whether it was packed (not 0).
pub type Marks = [u32; 5];

/// CRC-32 (IEEE), bit by bit: groups are a few kilobytes at most.
#[must_use]
#[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(c & 1));
        }
    }
    !c
}

#[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
fn le32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .and_then(|s| s.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}

/// The record at `p` of `b`: (kind, flags, id, its whole length), checked
/// as hostile input (a known kind, a body inside `b` whose fields end
/// exactly at its end).
#[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
fn rec_at(b: &[u8], p: usize) -> Option<(Kind, u8, u32, usize)> {
    let h = b.get(p..p + REC_HEAD)?;
    let kind = Kind::of(h[0])?;
    let len = usize::from(u16::from_le_bytes([h[2], h[3]]));
    let body = b.get(p + REC_HEAD..p + REC_HEAD + len)?;
    let mut f = body;
    while !f.is_empty() {
        let [_, l0, l1, rest @ ..] = f else {
            return None;
        };
        f = rest.get(usize::from(u16::from_le_bytes([*l0, *l1]))..)?;
    }
    Some((kind, h[1], le32(h, 4), REC_HEAD + len))
}

/// The slot whose header is valid with the higher generation, if any.
#[must_use]
#[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
pub fn pick(headers: [&[u8; SECTOR]; 2]) -> Option<(u8, u32)> {
    let generation = |h: &[u8; SECTOR]| {
        (h[..8] == SLOT_MAGIC[..] && crc32(&h[..12]) == le32(h, 12) && le32(h, 8) != 0)
            .then(|| le32(h, 8))
    };
    match (generation(headers[0]), generation(headers[1])) {
        (Some(a), Some(b)) if b > a => Some((1, b)),
        (Some(a), _) => Some((0, a)),
        (None, Some(b)) => Some((1, b)),
        (None, None) => None,
    }
}

impl<'a> Store<'a> {
    /// A store in `memory` ([`MEMORY`] bytes on the device; at least
    /// [`INDEX_BYTES`] and a sector), empty and not yet loaded.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn new(memory: &'a mut [u8]) -> Self {
        Self::sized(memory, SLOT_SECTORS)
    }

    /// As [`Store::new`], with slots of `slot_sectors` (tests fill a small
    /// one).
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn sized(memory: &'a mut [u8], slot_sectors: u32) -> Self {
        let arena = memory.len().saturating_sub(INDEX_BYTES);
        Self {
            buf: memory,
            arena,
            used: 0,
            n: 0,
            next_id: 1,
            slot_sectors,
            active: 0,
            generation: 0,
            tail: 1,
            last: (0, 0),
            torn: 0,
            flushed: 0,
            switching: None,
            group: None,
            loading: None,
            loaded: false,
            failures: 0,
            changes: 0,
            packed: false,
            doubtful: false,
            read_only: false,
        }
    }

    /// The same records through a store of its own, for an app behind its
    /// own rights (docs/design/app-processes.md): it reads and changes the
    /// records where they lie, and what it did to the rest comes back as
    /// [`Self::marks`] for [`Self::adopt`]. This store waits meanwhile.
    pub fn lend(&mut self) -> Store<'_> {
        Store {
            buf: &mut *self.buf,
            packed: false,
            ..*self
        }
    }

    /// As [`Self::lend`], to an app that may only read the records (Pages,
    /// app-processes.md): a change is refused here, [`Error::ReadOnly`],
    /// instead of reaching memory the app can't write (kit os-0041: the
    /// Music card's saves in Pages faulted six times).
    pub fn lend_to_read(&mut self) -> Store<'_> {
        Store {
            read_only: true,
            ..self.lend()
        }
    }

    /// Whether it was lent to read only.
    #[must_use]
    pub const fn read_only(&self) -> bool {
        self.read_only
    }

    /// What a lent store became.
    #[must_use]
    pub const fn marks(&self) -> Marks {
        [
            self.used as u32,
            self.n as u32,
            self.next_id,
            self.changes,
            self.packed as u32,
        ]
    }

    /// Takes a lent store's [`Self::marks`]; `false`, and nothing taken,
    /// when no change of this store could end so. (The records themselves
    /// are read with every length checked, whatever is in them, as those
    /// from the card are.)
    #[must_use]
    pub fn adopt(&mut self, [used, n, next_id, changes, packed]: Marks) -> bool {
        let (used, n, packed) = (used as usize, n as usize, packed != 0);
        if [used, n] == [self.used, self.n] && changes == self.changes && !packed {
            return true;
        }
        if !self.loaded
            || used > self.arena
            || n > INDEX_MAX
            || next_id < self.next_id
            || (!packed && used < self.used)
        {
            return false;
        }
        if packed {
            self.repacked();
        }
        (self.used, self.n) = (used, n);
        (self.next_id, self.changes) = (next_id, changes);
        true
    }

    /// The app it was lent to failed: what it was changing may be half
    /// done, so nothing more is written until the records are read from the
    /// card again ([`Self::load_start`]; without a card they stay as they
    /// are, the only ones there are).
    pub const fn doubt(&mut self) {
        self.doubtful = true;
    }

    /// Whether the records are to be read from the card again.
    #[must_use]
    pub const fn doubtful(&self) -> bool {
        self.doubtful
    }

    // ---- The index ----------------------------------------------------

    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn entry(&self, i: usize) -> (usize, u32) {
        let at = self.arena + 8 * i;
        (le32(self.buf, at) as usize, le32(self.buf, at + 4))
    }

    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn set_entry(&mut self, i: usize, off: usize, id: u32) {
        let at = self.arena + 8 * i;
        self.buf[at..at + 4].copy_from_slice(&(off as u32).to_le_bytes());
        self.buf[at + 4..at + 8].copy_from_slice(&id.to_le_bytes());
    }

    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn find(&self, id: u32) -> Option<usize> {
        (0..self.n).find(|&i| self.entry(i).1 == id)
    }

    /// Takes the record at `off` into the index: the newest of its id, or
    /// its removal.
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn index(&mut self, off: usize, flags: u8, id: u32) -> Result<(), Error> {
        self.next_id = self.next_id.max(id.saturating_add(1));
        match (self.find(id), flags & DELETED != 0) {
            (Some(i), true) => {
                let last = self.entry(self.n - 1);
                self.set_entry(i, last.0, last.1);
                self.n -= 1;
            }
            (Some(i), false) => self.set_entry(i, off, id),
            (None, true) => {}
            (None, false) => {
                if self.n == INDEX_MAX {
                    return Err(Error::Full);
                }
                self.set_entry(self.n, off, id);
                self.n += 1;
            }
        }
        Ok(())
    }

    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn rec(&self, off: usize) -> Option<Rec<'_>> {
        let (kind, _, id, len) = rec_at(&self.buf[..self.used], off)?;
        Some(Rec {
            kind,
            id,
            body: &self.buf[off + REC_HEAD..off + len],
        })
    }

    // ---- Reading ------------------------------------------------------

    /// The record of `id`.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn get(&self, id: u32) -> Option<Rec<'_>> {
        self.rec(self.entry(self.find(id)?).0)
    }

    /// Every live record of `kind`, in no particular order.
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn all(&self, kind: Kind) -> impl Iterator<Item = Rec<'_>> {
        (0..self.n)
            .filter_map(|i| self.rec(self.entry(i).0))
            .filter(move |r| r.kind == kind)
    }

    /// Every live record of `kind` with its handle: where it lies now, for
    /// a view's table. A handle is good until the next change
    /// ([`Store::changes`]); [`Store::at`] reads it back.
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn handles(&self, kind: Kind) -> impl Iterator<Item = (u32, Rec<'_>)> {
        (0..self.n)
            .filter_map(|i| {
                let off = self.entry(i).0;
                Some((off as u32, self.rec(off)?))
            })
            .filter(move |(_, r)| r.kind == kind)
    }

    /// The record at a handle from [`Store::handles`].
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn at(&self, handle: u32) -> Option<Rec<'_>> {
        self.rec(handle as usize)
    }

    /// Live records in all.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub const fn len(&self) -> usize {
        self.n
    }

    /// No live record.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// A count that changes with every change to the records: a view made
    /// at one count is stale at another.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub const fn changes(&self) -> u32 {
        self.changes
    }

    // ---- Changing -----------------------------------------------------

    /// The live records packed to the arena's start, and the card's other
    /// slot made the one to write (everything, then its header).
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn pack(&mut self) {
        let mut to = 0;
        let mut p = 0;
        while let Some((_, _, id, len)) = rec_at(&self.buf[..self.used], p) {
            if let Some(i) = self.find(id)
                && self.entry(i).0 == p
            {
                self.buf.copy_within(p..p + len, to);
                self.set_entry(i, to, id);
                to += len;
            }
            p += len;
        }
        self.used = to;
        self.repacked();
    }

    /// After packing: everything is to be written again, to the other slot.
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn repacked(&mut self) {
        self.packed = true;
        self.flushed = 0;
        self.group = None;
        self.tail = 1;
        self.last = (0, 0);
        self.torn = 0;
        let (slot, generation) = match self.switching {
            // A switch under way starts again in its slot.
            Some(s) => s,
            None => (
                if self.generation == 0 {
                    0
                } else {
                    1 - self.active
                },
                self.generation + 1,
            ),
        };
        self.switching = Some((slot, generation));
    }

    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn append(
        &mut self,
        kind: Kind,
        flags: u8,
        id: u32,
        fields: &[(u8, &[u8])],
    ) -> Result<(), Error> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        if !self.loaded {
            return Err(Error::Loading);
        }
        if fields.iter().any(|f| f.1.len() > TEXT_MAX) {
            return Err(Error::TooLong);
        }
        let body: usize = fields.iter().map(|f| 3 + f.1.len()).sum();
        let len = REC_HEAD + body;
        if len > GROUP_MAX {
            return Err(Error::TooLong);
        }
        if self.used + len > self.arena {
            self.pack();
            if self.used + len > self.arena {
                return Err(Error::Full);
            }
        }
        let p = self.used;
        let b = &mut self.buf[p..p + len];
        b[0] = kind as u8;
        b[1] = flags;
        b[2..4].copy_from_slice(&(body as u16).to_le_bytes());
        b[4..8].copy_from_slice(&id.to_le_bytes());
        let mut at = REC_HEAD;
        for (t, d) in fields {
            b[at] = *t;
            b[at + 1..at + 3].copy_from_slice(&(d.len() as u16).to_le_bytes());
            b[at + 3..at + 3 + d.len()].copy_from_slice(d);
            at += 3 + d.len();
        }
        self.index(p, flags, id)?;
        self.used += len;
        self.changes = self.changes.wrapping_add(1);
        Ok(())
    }

    /// Adds a record (`id` `None`) or replaces `id`'s with these fields
    /// (empty ones are left out). Its id.
    ///
    /// # Errors
    /// [`Error::TooLong`], [`Error::Full`], [`Error::Loading`], or
    /// [`Error::NotFound`] for an `id` that isn't live.
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn put(
        &mut self,
        kind: Kind,
        id: Option<u32>,
        fields: &[(u8, &[u8])],
    ) -> Result<u32, Error> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        let id = match id {
            Some(id) => {
                self.find(id).ok_or(Error::NotFound)?;
                id
            }
            None => {
                if self.n == INDEX_MAX {
                    return Err(Error::Full);
                }
                self.next_id
            }
        };
        // Empty fields aren't stored: at most [`FIELDS_MAX`] a record.
        let mut kept = [(0u8, &[][..]); FIELDS_MAX];
        let mut k = 0;
        for f in fields.iter().filter(|f| !f.1.is_empty()) {
            *kept.get_mut(k).ok_or(Error::TooLong)? = *f;
            k += 1;
        }
        self.append(kind, 0, id, &kept[..k])?;
        Ok(id)
    }

    /// Changes some of `id`'s fields and keeps every other field it has,
    /// those the caller doesn't know included (an empty change removes
    /// that field). A caller rewriting a record whole drops the fields it
    /// didn't list: a note's paper was lost on its next stroke that way
    /// (2026-11-14), and a newer program's tags would be lost to an older
    /// one's edit. The old fields are copied store to store, no buffer on
    /// the stack.
    ///
    /// # Errors
    /// [`Error::NotFound`], [`Error::TooLong`] (over [`FIELDS_MAX`] fields, a field
    /// over [`TEXT_MAX`], or a record over a group), [`Error::Full`],
    /// [`Error::Loading`].
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn change(&mut self, id: u32, changes: &[(u8, &[u8])]) -> Result<u32, Error> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        if !self.loaded {
            return Err(Error::Loading);
        }
        if changes.iter().any(|f| f.1.len() > TEXT_MAX) {
            return Err(Error::TooLong);
        }
        let named = |t: u8| changes.iter().any(|c| c.0 == t);
        // The kept fields' room and count, then the changes'.
        let measure = |s: &Self| -> Option<(Kind, usize, usize)> {
            let r = s.get(id)?;
            let (mut body, mut n) = (0, 0);
            let mut b = r.body;
            while let [t, l0, l1, rest @ ..] = b {
                let l = usize::from(u16::from_le_bytes([*l0, *l1]));
                if l > rest.len() {
                    break;
                }
                if !named(*t) {
                    body += 3 + l;
                    n += 1;
                }
                b = &rest[l..];
            }
            Some((r.kind, body, n))
        };
        let (kind, kept, n_kept) = measure(self).ok_or(Error::NotFound)?;
        let fresh = changes.iter().filter(|c| !c.1.is_empty());
        let body = kept + fresh.clone().map(|c| 3 + c.1.len()).sum::<usize>();
        if n_kept + fresh.count() > FIELDS_MAX {
            return Err(Error::TooLong);
        }
        let len = REC_HEAD + body;
        if len > GROUP_MAX {
            return Err(Error::TooLong);
        }
        if self.used + len > self.arena {
            self.pack();
            if self.used + len > self.arena {
                return Err(Error::Full);
            }
        }
        // Where the old record lies now (packing moves records).
        let old = self.entry(self.find(id).ok_or(Error::NotFound)?).0;
        let (_, _, _, old_len) = rec_at(&self.buf[..self.used], old).ok_or(Error::NotFound)?;
        let p = self.used;
        self.buf[p] = kind as u8;
        self.buf[p + 1] = 0;
        self.buf[p + 2..p + 4].copy_from_slice(&(body as u16).to_le_bytes());
        self.buf[p + 4..p + 8].copy_from_slice(&id.to_le_bytes());
        let mut at = p + REC_HEAD;
        let mut q = old + REC_HEAD;
        while q + 3 <= old + old_len {
            let t = self.buf[q];
            let l = usize::from(u16::from_le_bytes([self.buf[q + 1], self.buf[q + 2]]));
            if q + 3 + l > old + old_len {
                break;
            }
            if !named(t) {
                // The old record is below `used`, the new one above it.
                self.buf.copy_within(q..q + 3 + l, at);
                at += 3 + l;
            }
            q += 3 + l;
        }
        for (t, d) in changes.iter().filter(|c| !c.1.is_empty()) {
            self.buf[at] = *t;
            self.buf[at + 1..at + 3].copy_from_slice(&(d.len() as u16).to_le_bytes());
            self.buf[at + 3..at + 3 + d.len()].copy_from_slice(d);
            at += 3 + d.len();
        }
        self.index(p, 0, id)?;
        self.used += len;
        self.changes = self.changes.wrapping_add(1);
        Ok(id)
    }

    /// Removes `id`'s record.
    ///
    /// # Errors
    /// [`Error::NotFound`], or [`Error::Full`] with no room for its
    /// tombstone even after packing.
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn remove(&mut self, id: u32) -> Result<(), Error> {
        let r = self.get(id).ok_or(Error::NotFound)?;
        // One a server has too: its place there is kept until the sync has
        // taken it out, whichever app removed it here.
        let (mut href, mut etag) = ([0u8; 260], [0u8; 120]);
        let mut n = (0, 0);
        if r.kind != Kind::Data {
            let (h, e) = (r.text(tag::HREF), r.text(tag::ETAG));
            if !h.is_empty() && h.len() <= href.len() && e.len() <= etag.len() {
                href[..h.len()].copy_from_slice(h);
                etag[..e.len()].copy_from_slice(e);
                n = (h.len(), e.len());
            }
        }
        self.forget(id)?;
        if n.0 > 0 {
            self.put(
                Kind::Data,
                None,
                &[
                    (tag::NAME, GONE),
                    (tag::HREF, &href[..n.0]),
                    (tag::ETAG, &etag[..n.1]),
                ],
            )?;
        }
        Ok(())
    }

    /// Removes `id`, made one with `kept`: a place on a server goes over
    /// to `kept` when it has none, so the person isn't taken out there.
    ///
    /// # Errors
    /// As [`Self::remove`].
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn remove_into(&mut self, id: u32, kept: u32) -> Result<(), Error> {
        let r = self.get(id).ok_or(Error::NotFound)?;
        let k = self.get(kept).ok_or(Error::NotFound)?;
        let h = r.text(tag::HREF);
        if h.is_empty() || !k.text(tag::HREF).is_empty() || k.num(tag::CAL).is_some() {
            return self.remove(id);
        }
        let (mut b, mut n) = ([0u8; 260 + 120 + 20 + 4], 0);
        let mut f = [
            (tag::HREF, h),
            (tag::ETAG, r.text(tag::ETAG)),
            (tag::BASE, r.text(tag::BASE)),
            (tag::CAL, r.text(tag::CAL)),
        ]
        .map(|(t, v)| (t, v.len(), v));
        for (_, l, v) in &mut f {
            b.get_mut(n..n + *l)
                .ok_or(Error::TooLong)?
                .copy_from_slice(v);
            n += *l;
        }
        let f = f.map(|(t, l, _)| (t, l));
        let mut at = 0;
        let f = f.map(|(t, l)| {
            at += l;
            (t, &b[at - l..at])
        });
        self.change(kept, &f)?;
        self.forget(id)
    }

    /// Removes `id`'s record here alone: its server's copy stays (or is
    /// gone already).
    ///
    /// # Errors
    /// As [`Self::remove`].
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn forget(&mut self, id: u32) -> Result<(), Error> {
        let kind = self.get(id).ok_or(Error::NotFound)?.kind;
        self.append(kind, DELETED, id, &[])
    }

    // ---- The card -----------------------------------------------------

    /// The sector to read next while loading, `None` once loaded. Before
    /// the first, the caller reads both slots' sector 0 and calls
    /// [`Store::load_start`] with [`pick`]'s answer.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn load_want(&self) -> Option<At> {
        let l = self.loading?;
        let within = l
            .group
            .map_or(0, |(_, _, got)| ((GROUP_HEAD + got) / SECTOR) as u32);
        Some(At {
            slot: self.active,
            sector: self.tail + within,
        })
    }

    /// Starts the load from the slot [`pick`] chose; with none (a new card,
    /// or both headers damaged) the store starts empty in slot 0.
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn load_start(&mut self, picked: Option<(u8, u32)>) {
        self.doubtful = false;
        self.changes = self.changes.wrapping_add(1);
        self.used = 0;
        self.n = 0;
        self.flushed = 0;
        self.tail = 1;
        self.last = (0, 0);
        self.torn = 0;
        self.group = None;
        match picked {
            Some((slot, generation)) => {
                self.active = slot;
                self.generation = generation;
                self.switching = None;
                self.loading = Some(Loading { group: None });
                self.loaded = false;
            }
            None => {
                self.active = 0;
                self.generation = 0;
                self.switching = Some((0, 1));
                self.loading = None;
                self.loaded = true;
            }
        }
    }

    /// Whether the load is over: until then records can be read as they
    /// arrive, and nothing can be changed.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub const fn loaded(&self) -> bool {
        self.loaded
    }

    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn load_done(&mut self) {
        self.loading = None;
        self.loaded = true;
        if self.switching.is_some() {
            // Packed while loading: the other slot is written from its start.
            self.tail = 1;
            self.flushed = 0;
        }
    }

    /// The sector [`Store::load_want`] asked for (`None`: it couldn't be
    /// read, which ends the log there).
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn load_sector(&mut self, sector: Option<&[u8; SECTOR]>) {
        let (Some(l), Some(s)) = (self.loading, sector) else {
            return self.load_done();
        };
        let (len, crc, got, from) = match l.group {
            Some((len, crc, got)) => (len, crc, got, 0),
            None => {
                let len = le32(s, 8) as usize;
                if le32(s, 0) != GROUP_MAGIC
                    || le32(s, 4) != self.generation
                    || len == 0
                    || len > GROUP_MAX
                    || self.tail + (GROUP_HEAD + len).div_ceil(SECTOR) as u32 > self.slot_sectors
                {
                    return self.load_done();
                }
                if self.used + len > self.arena {
                    // The log holds more old versions than the arena has
                    // room for: pack what is live and go on. The card is
                    // rewritten afterwards.
                    let (tail, active, generation) = (self.tail, self.active, self.generation);
                    self.pack();
                    self.tail = tail;
                    self.switching = Some((1 - active, generation + 1));
                    if self.used + len > self.arena {
                        return self.load_done();
                    }
                }
                (len, le32(s, 12), 0, GROUP_HEAD)
            }
        };
        let take = (len - got).min(SECTOR - from);
        self.buf[self.used + got..self.used + got + take].copy_from_slice(&s[from..from + take]);
        let got = got + take;
        // cut short until its end is read and found right
        self.torn = crc;
        if got < len {
            self.loading = Some(Loading {
                group: Some((len, crc, got)),
            });
            return;
        }
        // The whole group: its CRC, then its records one by one.
        let end = self.used + len;
        if crc32(&self.buf[self.used..end]) != crc {
            return self.load_done();
        }
        let mut p = self.used;
        while p < end {
            let Some((_, flags, id, n)) = rec_at(&self.buf[..end], p) else {
                return self.load_done();
            };
            if self.index(p, flags, id).is_err() {
                return self.load_done();
            }
            p += n;
        }
        self.used = end;
        if self.switching.is_none() {
            self.flushed = end;
            self.last = (self.tail, len);
        }
        self.torn = 0;
        self.tail += (GROUP_HEAD + len).div_ceil(SECTOR) as u32;
        self.loading = Some(Loading { group: None });
        self.changes = self.changes.wrapping_add(1);
    }

    /// The next write puts every live record in the other slot and leaves
    /// this one whole: a program on the PC changes the store this way, so
    /// an X51v that still holds the card's records as they were can't write
    /// over part of what it did.
    pub fn move_over(&mut self) {
        if self.loaded && self.switching.is_none() {
            self.pack();
        }
    }

    /// The sectors [`Store::stands`] looks at beside the two headers: the
    /// last group's first, and the one after the log. The card is looked at
    /// in the slot its headers name (`pick`'s).
    #[must_use]
    pub const fn ends(&self) -> [u32; 2] {
        [self.last.0, self.tail]
    }

    /// Whether the card, back in its slot, still holds the log this store
    /// goes on from (R1168): a card that was in another device meanwhile has
    /// more after it, one restored from a copy has less, and writing on
    /// would lose records either way. `picked`: [`pick`]'s answer now; the
    /// other two: the sectors [`Store::ends`] names (`None`: past the slot).
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn stands(
        &self,
        picked: Option<(u8, u32)>,
        last: &[u8; SECTOR],
        next: Option<&[u8; SECTOR]>,
    ) -> bool {
        if !self.loaded || self.doubtful {
            return false;
        }
        let ours = (self.generation != 0).then_some((self.active, self.generation));
        if self.switching.is_some() {
            if picked == ours {
                // the other slot is being written, and starts again there
                return true;
            }
            if picked != self.switching {
                return false;
            }
            // its header went in though the card said nothing as it left
        } else if picked != ours {
            return false;
        }
        let generation = picked.map_or(0, |p| p.1);
        let group = |s: &[u8; SECTOR]| {
            (le32(s, 0) == GROUP_MAGIC && le32(s, 4) == generation)
                .then(|| (le32(s, 8) as usize, le32(s, 12)))
        };
        let (_, len) = self.last;
        let held = len == 0
            || self
                .flushed
                .checked_sub(len)
                .and_then(|from| self.buf.get(from..self.flushed))
                .is_some_and(|b| group(last) == Some((len, crc32(b))));
        // after it: nothing, what was cut short there, or our own group
        // whose writing the pull interrupted
        let more = next.and_then(group).is_some_and(|(_, crc)| {
            crc != self.torn && self.group.as_ref().is_none_or(|g| g.crc != crc)
        });
        held && !more
    }

    // ---- Over a link --------------------------------------------------

    /// Where the log stands ([`Place`]); `None` while it is being read.
    #[must_use]
    pub fn place(&self) -> Option<Place> {
        (self.loaded && !self.doubtful).then(|| self.place_at(self.used))
    }

    fn place_at(&self, used: usize) -> Place {
        Place {
            generation: self.switching.map_or(self.generation, |s| s.1),
            used: used as u32,
            crc: crc32(&self.buf[used.saturating_sub(SECTOR)..used]),
        }
    }

    /// What was added to the log since `at`: all another copy of it that
    /// stands there lacks. `None`: that copy is of another log (this one
    /// was packed since, or is another card's), and takes all of it
    /// ([`Self::log`]).
    #[must_use]
    pub fn since(&self, at: Place) -> Option<&[u8]> {
        let from = at.used as usize;
        let ours = self.place()?;
        (at.generation == ours.generation && from <= self.used && self.place_at(from) == at)
            .then(|| &self.buf[from..self.used])
    }

    /// How many appointments, contacts, tasks and notes were changed, added
    /// or removed since `at` (R940: what waits for the PC, and what a sync
    /// moved), each counted once however often it changed. `None`: the log
    /// at `at` was another ([`Self::since`]).
    ///
    /// Iterate: ActiveSync asked each provider to walk its records against
    /// a table of their last state; here the log's own order says it: a
    /// record whose newest copy lies past `at` changed since.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn moved_since(&self, at: Place) -> Option<[u16; 4]> {
        let from = at.used as usize;
        let more = self.since(at)?;
        let mut n = [0u16; 4];
        let mut count = |kind: Kind| {
            if let Some(n) = n.get_mut(kind as usize - 1) {
                *n = n.saturating_add(1);
            }
        };
        for i in 0..self.n {
            let off = self.entry(i).0;
            if off >= from
                && let Some(kind) = self.buf.get(off).and_then(|&b| Kind::of(b))
            {
                count(kind);
            }
        }
        let mut p = 0;
        while let Some((kind, flags, _, len)) = rec_at(more, p) {
            if flags & DELETED != 0 {
                count(kind);
            }
            p += len;
        }
        Some(n)
    }

    /// The whole log.
    #[must_use]
    pub fn log(&self) -> &[u8] {
        &self.buf[..self.used]
    }

    /// `more`, what another copy of this log added to it from `at` on,
    /// taken whole or not at all: every record of it is checked first, as
    /// the card's are.
    ///
    /// # Errors
    /// [`Error::Loading`]; [`Error::NotFound`]: the log has moved on since
    /// `at`, so the other copy takes that first; [`Error::TooLong`]: it
    /// isn't whole records; [`Error::Full`]: no room even packed (and it
    /// may have been packed: the other copy then takes all of it).
    pub fn take(&mut self, at: Place, more: &[u8]) -> Result<(), Error> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        if self.place().ok_or(Error::Loading)? != at {
            return Err(Error::NotFound);
        }
        let (mut p, mut fresh) = (0, 0);
        while p < more.len() {
            let (_, flags, id, len) = rec_at(more, p).ok_or(Error::TooLong)?;
            if len > GROUP_MAX || id == 0 || id == u32::MAX {
                return Err(Error::TooLong);
            }
            fresh += usize::from(flags & DELETED == 0 && self.find(id).is_none());
            p += len;
        }
        if self.n + fresh > INDEX_MAX {
            return Err(Error::Full);
        }
        if self.used + more.len() > self.arena {
            self.pack();
            self.changes = self.changes.wrapping_add(1);
            return Err(Error::Full);
        }
        let from = self.used;
        self.buf[from..from + more.len()].copy_from_slice(more);
        let mut p = 0;
        while let Some((_, flags, id, len)) = rec_at(more, p) {
            self.index(from + p, flags, id)?;
            p += len;
        }
        self.used += more.len();
        self.changes = self.changes.wrapping_add(1);
        Ok(())
    }

    /// This store made a copy of the log `log`, which stands at `at`: the
    /// PC's end of a link.
    ///
    /// # Errors
    /// [`Error::TooLong`]: it isn't what stands there; [`Error::Full`].
    pub fn copy_of(&mut self, at: Place, log: &[u8]) -> Result<(), Error> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        self.load_start(None);
        (self.generation, self.switching) = (at.generation, None);
        let none = self.place_at(0);
        self.take(none, log)?;
        self.flushed = self.used;
        if self.place() == Some(at) {
            Ok(())
        } else {
            Err(Error::TooLong)
        }
    }

    /// Whether changes wait to reach the card.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub const fn dirty(&self) -> bool {
        self.loaded && (self.flushed < self.used || self.switching.is_some())
    }

    /// Whether the card stopped taking writes (three failed in a row): the
    /// records stay in RAM, and [`Store::retry`] tries again.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub const fn stalled(&self) -> bool {
        self.failures >= 3
    }

    /// Tries the card again after a stall (a card put back).
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub const fn retry(&mut self) {
        self.failures = 0;
    }

    /// The next sector to write, into `out`: `None` with nothing to write
    /// (or before the load is over, or stalled). The caller writes it and
    /// calls [`Store::written`].
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn next_write(&mut self, out: &mut [u8; SECTOR]) -> Option<At> {
        if !self.loaded || self.stalled() || self.doubtful {
            return None;
        }
        let (slot, generation) = self.switching.unwrap_or((self.active, self.generation));
        if self.group.is_none() && self.flushed < self.used {
            // The next group: whole records up to its room.
            let mut len = 0;
            while let Some((_, _, _, n)) = rec_at(&self.buf[..self.used], self.flushed + len) {
                if len + n > GROUP_MAX {
                    break;
                }
                len += n;
            }
            let sectors = (GROUP_HEAD + len).div_ceil(SECTOR) as u32;
            if len == 0 {
                return None;
            }
            if self.tail + sectors > self.slot_sectors {
                // The slot is full: everything live goes to the other one.
                if self.switching.is_some() && self.flushed == 0 {
                    // Even packed it doesn't fit a slot.
                    return None;
                }
                self.pack();
                return self.next_write(out);
            }
            self.group = Some(Group {
                len,
                sectors,
                sent: 0,
                crc: crc32(&self.buf[self.flushed..self.flushed + len]),
            });
        }
        out.fill(0);
        if let Some(g) = self.group {
            // Sector `sent` of [header, the arena's bytes, zeros].
            let start = g.sent as usize * SECTOR;
            let mut head = [0u8; GROUP_HEAD];
            head[..4].copy_from_slice(&GROUP_MAGIC.to_le_bytes());
            head[4..8].copy_from_slice(&generation.to_le_bytes());
            head[8..12].copy_from_slice(&(g.len as u32).to_le_bytes());
            head[12..].copy_from_slice(&g.crc.to_le_bytes());
            for (k, o) in out.iter_mut().enumerate() {
                let at = start + k;
                *o = if at < GROUP_HEAD {
                    head[at]
                } else if at - GROUP_HEAD < g.len {
                    self.buf[self.flushed + at - GROUP_HEAD]
                } else {
                    0
                };
            }
            return Some(At {
                slot,
                sector: self.tail + g.sent,
            });
        }
        // Everything is in the new slot: its header makes it the truth.
        self.switching?;
        out[..8].copy_from_slice(SLOT_MAGIC);
        out[8..12].copy_from_slice(&generation.to_le_bytes());
        let crc = crc32(&out[..12]);
        out[12..16].copy_from_slice(&crc.to_le_bytes());
        Some(At { slot, sector: 0 })
    }

    /// How the write [`Store::next_write`] asked for went.
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn written(&mut self, ok: bool) {
        if !ok {
            // The group starts again (a torn one ends the log anyway).
            self.failures = self.failures.saturating_add(1);
            if let Some(g) = self.group.as_mut() {
                g.sent = 0;
            }
            return;
        }
        self.failures = 0;
        match self.group {
            Some(mut g) => {
                g.sent += 1;
                if g.sent == g.sectors {
                    self.flushed += g.len;
                    self.last = (self.tail, g.len);
                    self.torn = 0;
                    self.tail += g.sectors;
                    self.group = None;
                } else {
                    self.group = Some(g);
                }
            }
            None => {
                if let Some((slot, generation)) = self.switching.take() {
                    self.active = slot;
                    self.generation = generation;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
