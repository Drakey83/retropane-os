//! File Explorer's door to the cards, the shell's side (ADR-0045): a
//! folder listed a piece at a time, its things counted, a file handed to the
//! app that opens it. What crosses is [`rp_app::door`]'s.
//!
//! Rule 0. Windows Mobile gave every program every path. Ours gives one
//! program tickets for what it was shown: an entry's place on the card and a
//! seal over all that is known of it. The shell reads the entry again each
//! time and works the seal out again, so it keeps no list of what it gave
//! out, a made-up ticket opens nothing, and one gone stale says so instead of
//! opening whatever lies there now. Generic over the card: tested on card
//! images on the PC.

use rp_app::door::{BROKEN, FOLDER, HEAD, MORE, OWN, Row, TICKET, Ticket, WALKS, When};
use rp_crypto::{HmacSha256, ct_eq};
use rp_fat::node::{NAME_UNITS, Node, ROOT};
use rp_fat::{AnyVolume, Error};
use rp_hal_api::BlockDevice;

/// The seal's bytes in a ticket.
const SEAL: usize = 8;
/// What a delete's number is worked out over besides its ticket: the count,
/// and the hash of what was found.
pub(crate) const HELD: usize = 48;
/// A name's bytes at most: each unit of UTF-16 is three of UTF-8 at most.
pub const NAME: usize = NAME_UNITS * 3;
/// The room an answer needs to hold any one row.
pub const LEAST: usize = 1 + HEAD + NAME;

/// What an entry lies in, carried in its ticket.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Under {
    /// The card itself: its ticket opens the root folder.
    Card = 0,
    /// The root folder.
    Root = 1,
    /// The root's `RetroPane` folder.
    RetroPane = 2,
    /// RetroPane's own files: shown, never handed over.
    Own = 3,
    /// Any other folder.
    Other = 4,
}

impl Under {
    const fn of(b: u8) -> Option<Self> {
        Some(match b {
            0 => Self::Card,
            1 => Self::Root,
            2 => Self::RetroPane,
            3 => Self::Own,
            4 => Self::Other,
            _ => return None,
        })
    }
}

/// The files the device starts from (`boot/loader`'s `BOOT_FILES`).
const STARTS: [&[u8]; 4] = [
    b"retropane.bin",
    b"haret.exe",
    b"startup.txt",
    b"default.txt",
];

/// What a crash leaves.
const REPORT: &[u8] = b"crashlog.txt";

/// The folders in `RetroPane` that hold the owner's own things, one by one.
/// Any other there is the OS's, one made next year too (rule 8).
const OWNERS: [&[u8]; 1] = [b"lyrics"];

/// Whether a file lying in `RetroPane` itself is the owner's: of a kind the
/// apps put there or take from there (an exported note, a contact, a
/// picture, a playlist), and not a text the OS or a test wrote. A kind
/// nobody named is the OS's.
fn owners(name: &[u8]) -> bool {
    use rp_player::cardfiles::{exported, is_kind, kind_of, os_text};
    let read = kind_of(name).is_some() || is_kind(name, b"pic") || is_kind(name, b"pls");
    (read || exported(name)) && !os_text(name)
}

/// Whether `name` is the short one of `RetroPane` or `retropane.bin`
/// (`RETROP~1`): all that is left of it on a card whose long names are
/// damaged, or were taken off by an old program.
fn shortened(name: &[u8]) -> bool {
    name.get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case(b"RETROP~"))
}

/// Whether what is called `name` (its long name), lying in `under`, is
/// RetroPane's own (rule 8), on either card.
pub(crate) fn own(under: Under, name: &[u8], folder: bool) -> bool {
    let is = |w: &[u8]| name.eq_ignore_ascii_case(w);
    match under {
        Under::Own => true,
        // (the runs' logs may name networks and devices)
        Under::Root if folder => is(b"RPSYS") || is(b"rplog"),
        // (the programs' files: "APCALA.PAK")
        Under::Root => {
            STARTS.iter().any(|s| is(s))
                || is(REPORT)
                || shortened(name)
                || name
                    .last_chunk::<4>()
                    .is_some_and(|e| e.eq_ignore_ascii_case(b".pak"))
        }
        Under::RetroPane if folder => !OWNERS.iter().any(|o| is(o)),
        Under::RetroPane => !owners(name),
        Under::Card | Under::Other => false,
    }
}

/// What the children of a folder called `name` in `under` lie in.
pub(crate) fn inside(under: Under, name: &[u8]) -> Under {
    match under {
        Under::Card => Under::Root,
        _ if own(under, name, true) => Under::Own,
        Under::Root if name.eq_ignore_ascii_case(b"RetroPane") || shortened(name) => {
            Under::RetroPane
        }
        _ => Under::Other,
    }
}

/// A listing under way.
#[derive(Clone, Copy)]
struct Walk {
    card: u8,
    under: Under,
    dir: u64,
    cursor: u64,
    /// More to come.
    going: bool,
    /// Things counted, and the ticket they are of ([`Door::count`]).
    n: u32,
    of: [u8; SEAL],
}

const NO_WALK: Walk = Walk {
    card: 0,
    under: Under::Other,
    dir: 0,
    cursor: 0,
    going: false,
    n: 0,
    of: [0; SEAL],
};

/// Why the door stayed shut, in words for the page.
pub type No = &'static str;
/// The ticket's entry isn't there as it was: the folder is to be listed
/// again.
pub const CHANGED: No = "changed";
/// Not a ticket of this door's.
pub const NOT_OURS: No = "not a ticket";
/// The random numbers aren't ready, so there is no key yet.
pub const NOT_YET: No = "not ready yet";
/// Rule 8's files.
pub const NEVER: No = "RetroPane's own file";
/// No app here takes that kind of file.
pub const NO_APP: No = "no app";
/// A file of no more use to the app it was handed to.
const GONE: No = "no such file";
pub(crate) const UNREADABLE: No = "the card not readable";

/// One card, mounted.
pub struct On<'v, D> {
    /// 0 the SD card, 1 the CF card.
    pub card: u8,
    /// Its volume's number, and over it which time it was put in: sealed
    /// into its tickets, so none outlives the card's leaving, and a copy of
    /// the card takes none of its tickets ([`mount`]).
    pub serial: u64,
    /// Its volume.
    pub vol: &'v mut AnyVolume<D>,
}

/// [`On::serial`] of the volume `serial`, the `nth` card in that slot.
#[must_use]
pub const fn mount(serial: u32, nth: u32) -> u64 {
    serial as u64 | (nth as u64) << 32
}

/// What a ticket opens, sealed with it (rule 2).
const fn sort(under: Under, n: &Node) -> u8 {
    match (under, n.folder) {
        (Under::Card, _) => 1,
        (_, true) => 2,
        (_, false) => 3,
    }
}

/// The door.
pub struct Door {
    key: Option<[u8; 32]>,
    walks: [Walk; WALKS],
    /// The file handed over last: to which app, by its ticket, and whether
    /// that app has been open since.
    handed: Option<(u8, Ticket, bool)>,
}

impl Default for Door {
    fn default() -> Self {
        Self::new()
    }
}

/// `n`'s name as UTF-8 into `out`: its length. A half of a letter pair with
/// no other half is shown as the mark for a letter that can't be read.
pub(crate) fn utf8(n: &Node, out: &mut [u8; NAME]) -> usize {
    let mut at = 0;
    for c in char::decode_utf16(n.name().iter().copied()) {
        let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
        at += c.encode_utf8(&mut out[at..]).len();
    }
    at
}

pub(crate) fn when(n: &Node) -> When {
    n.modified.map_or(When(0), |s| {
        When::of(s.year, s.month, s.day, s.hour, s.minute)
    })
}

impl Door {
    /// Shut, until it has a key.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            key: None,
            walks: [NO_WALK; WALKS],
            handed: None,
        }
    }

    /// Whether it has its key.
    #[must_use]
    pub const fn ready(&self) -> bool {
        self.key.is_some()
    }

    /// Its key, from the device's random numbers, once a start.
    pub fn give_key(&mut self, key: [u8; 32]) {
        self.key = Some(key);
    }

    /// Every listing stopped: the program closed, or a card left.
    pub fn stop(&mut self) {
        self.walks = [NO_WALK; WALKS];
    }

    /// The seal over all that is known of an entry.
    fn seal(&self, card: u8, serial: u64, under: Under, n: &Node) -> Result<[u8; SEAL], No> {
        let mut m = HmacSha256::new(&self.key.ok_or(NOT_YET)?);
        let mut b = [0u8; 48];
        b[0] = card;
        b[1] = under as u8;
        b[2] = n.attrs;
        b[3] = sort(under, n);
        b[36..44].copy_from_slice(&serial.to_le_bytes());
        b[8..16].copy_from_slice(&n.loc.to_le_bytes());
        // (a folder stays itself when something is put in it, and its size and
        // date may change by that)
        let (size, when) = if n.folder {
            (0, 0)
        } else {
            (n.size, when(n).0)
        };
        b[16..24].copy_from_slice(&size.to_le_bytes());
        b[24..28].copy_from_slice(&n.first_cluster.to_le_bytes());
        b[28..32].copy_from_slice(&when.to_le_bytes());
        b[32..34].copy_from_slice(&(n.name_len as u16).to_le_bytes());
        m.update(&b);
        for part in n.name().chunks(16) {
            let mut u = [0u8; 32];
            for (o, c) in u.as_chunks_mut::<2>().0.iter_mut().zip(part) {
                o.copy_from_slice(&c.to_le_bytes());
            }
            m.update(&u[..part.len() * 2]);
        }
        let all = m.finish();
        let mut s = [0; SEAL];
        s.copy_from_slice(&all[..SEAL]);
        Ok(s)
    }

    fn ticket(&self, card: u8, serial: u64, under: Under, n: &Node) -> Result<Ticket, No> {
        let mut t = [0; TICKET];
        t[0] = card;
        t[1] = under as u8;
        t[2..10].copy_from_slice(&n.loc.to_le_bytes());
        t[10..].copy_from_slice(&self.seal(card, serial, under, n)?);
        Ok(Ticket(t))
    }

    /// The number that lets the things `t` opens be deleted, in the `set`th
    /// asking, while they are as counted (`holds`).
    pub(crate) fn permit(
        &self,
        set: u32,
        t: &Ticket,
        holds: &[u8; HELD],
    ) -> Result<[u8; SEAL], No> {
        let mut m = HmacSha256::new(&self.key.ok_or(NOT_YET)?);
        // (as long as no seal's first part is)
        m.update(b"delete");
        m.update(&set.to_le_bytes());
        m.update(&t.0);
        m.update(holds);
        let mut s = [0; SEAL];
        s.copy_from_slice(&m.finish()[..SEAL]);
        Ok(s)
    }

    /// The ticket of a card's root folder. A root has no entry of its own:
    /// it is place 0 of what lies in [`Under::Card`], with an empty entry
    /// under the seal, and no entry's ticket can say `Card` ([`inside`]).
    ///
    /// # Errors
    /// No key yet.
    pub fn root(&self, card: u8, serial: u64) -> Result<Ticket, No> {
        self.ticket(card, serial, Under::Card, &Node::default())
    }

    /// The entry `t` is for, read again from the card, if the ticket is
    /// this door's and the entry is as it was; and what it lies in.
    #[inline(never)]
    pub(crate) fn check<D: BlockDevice>(
        &self,
        on: &mut On<'_, D>,
        t: &Ticket,
        n: &mut Node,
    ) -> Result<Under, No> {
        let under = Under::of(t.0[1]).ok_or(NOT_OURS)?;
        if t.card() != on.card {
            return Err(NOT_OURS);
        }
        let mut loc = [0; 8];
        loc.copy_from_slice(&t.0[2..10]);
        let loc = u64::from_le_bytes(loc);
        *n = Node::default();
        if under == Under::Card {
            if loc != ROOT {
                return Err(NOT_OURS);
            }
            n.folder = true;
        } else {
            on.vol.node_stat(loc, n).map_err(|e| match e {
                Error::Device(_) => UNREADABLE,
                _ => CHANGED,
            })?;
        }
        // (one answer for a stale seal and a made-up one: which of the two
        // is no program's to learn)
        if ct_eq(&self.seal(on.card, on.serial, under, n)?, &t.0[10..]) {
            Ok(under)
        } else {
            Err(CHANGED)
        }
    }

    /// Pane `p`'s listing begun: the folder `t` opens. Its rows come by
    /// [`Self::more`].
    ///
    /// # Errors
    /// The ticket's.
    pub fn list<D: BlockDevice>(
        &mut self,
        on: &mut On<'_, D>,
        p: u8,
        t: &Ticket,
    ) -> Result<(), No> {
        let mut n = Node::default();
        let under = self.check(on, t, &mut n)?;
        if !n.folder {
            return Err(NOT_OURS);
        }
        let mut name = [0; NAME];
        let len = utf8(&n, &mut name);
        let mut of = [0; SEAL];
        of.copy_from_slice(&t.0[10..]);
        let w = self.walks.get_mut(usize::from(p)).ok_or(NOT_OURS)?;
        *w = Walk {
            card: on.card,
            under: inside(under, &name[..len]),
            dir: n.loc,
            cursor: 0,
            going: true,
            n: 0,
            of,
        };
        Ok(())
    }

    /// The card pane `p`'s listing is on, while it goes on.
    #[must_use]
    pub fn going(&self, p: u8) -> Option<u8> {
        let w = self.walks.get(usize::from(p))?;
        w.going.then_some(w.card)
    }

    /// The next rows of pane `p`'s listing into `out` ([`LEAST`] bytes or
    /// more): the answer's length. At least one, then as many as fit while
    /// `time` lasts.
    ///
    /// # Errors
    /// No such listing, or `out` too short.
    pub fn more<D: BlockDevice>(
        &mut self,
        on: &mut On<'_, D>,
        p: u8,
        out: &mut [u8],
        time: &mut dyn FnMut() -> bool,
    ) -> Result<usize, No> {
        let mut w = *self.walks.get(usize::from(p)).ok_or(NOT_OURS)?;
        if !w.going || w.card != on.card || out.len() < LEAST {
            return Err(NOT_OURS);
        }
        let (mut n, mut name) = (Node::default(), [0; NAME]);
        let (mut at, mut state) = (1, MORE);
        while out.len() - at >= HEAD + NAME && (at == 1 || time()) {
            match on.vol.node_child(w.dir, &mut w.cursor, &mut n) {
                Ok(true) => {}
                Ok(false) => {
                    state = 0;
                    break;
                }
                Err(_) => {
                    state = BROKEN;
                    break;
                }
            }
            let len = utf8(&n, &mut name);
            let own = own(w.under, &name[..len], n.folder);
            let row = Row {
                ticket: self.ticket(on.card, on.serial, w.under, &n)?,
                size: n.size,
                when: when(&n),
                attrs: n.attrs & 0x27
                    | if n.folder { FOLDER } else { 0 }
                    | if own { OWN } else { 0 },
                name: &name[..len],
            };
            at += row.put(&mut out[at..]).ok_or("no room")?;
        }
        w.going = state == MORE;
        self.walks[usize::from(p)] = w;
        out[0] = state;
        Ok(at)
    }

    /// The things in the folder `t` opens, hidden ones and RetroPane's own
    /// only if `all`: how many so far, and whether to ask again.
    ///
    /// # Errors
    /// The ticket's.
    pub fn count<D: BlockDevice>(
        &mut self,
        on: &mut On<'_, D>,
        t: &Ticket,
        time: &mut dyn FnMut() -> bool,
    ) -> Result<(u32, bool), No> {
        const W: usize = rp_app::door::COUNTS as usize;
        let same = self.walks[W];
        if !(same.going && same.card == on.card && same.of == t.0[10..]) {
            self.list(on, rp_app::door::COUNTS, t)?;
        }
        let mut w = self.walks[W];
        let mut n = Node::default();
        loop {
            match on.vol.node_child(w.dir, &mut w.cursor, &mut n) {
                Ok(true) => {
                    let mut name = [0; NAME];
                    let len = utf8(&n, &mut name);
                    let hid = n.attrs & 6 != 0 || own(w.under, &name[..len], n.folder);
                    w.n += u32::from(!hid);
                }
                Ok(false) | Err(_) => w.going = false,
            }
            if !w.going || !time() {
                break;
            }
        }
        self.walks[W] = w;
        Ok((w.n, w.going))
    }

    /// The file `t` opens, for its app; its name as UTF-8 into `name`.
    ///
    /// # Errors
    /// The ticket's; a folder; one of rule 8's.
    pub fn file<D: BlockDevice>(
        &self,
        on: &mut On<'_, D>,
        t: &Ticket,
        n: &mut Node,
        name: &mut [u8; NAME],
    ) -> Result<usize, No> {
        let under = self.check(on, t, n)?;
        if n.folder {
            return Err(NOT_OURS);
        }
        let len = utf8(n, name);
        if own(under, &name[..len], false) {
            return Err(NEVER);
        }
        Ok(len)
    }

    /// The file `t` opens handed to the app it belongs to: which, and its
    /// name's length. Notes, Contacts and Calendar read it from here
    /// ([`Self::handed_name`], [`Self::handed_piece`]); Music and Videos
    /// play it from their own lists, so nothing is kept for them.
    ///
    /// # Errors
    /// As [`Self::file`]; no app takes it.
    pub fn hand<D: BlockDevice>(
        &mut self,
        on: &mut On<'_, D>,
        t: &Ticket,
        n: &mut Node,
        name: &mut [u8; NAME],
    ) -> Result<(u8, usize), No> {
        self.handed = None;
        let len = self.file(on, t, n, name)?;
        let app = opener(&name[..len]).ok_or(NO_APP)?;
        if rp_app::system::READS_FILE.contains(&app) {
            self.handed = Some((app, *t, false));
        }
        Ok((app, len))
    }

    /// The file `t` opens, to be opened again from the desktop (rule 20): what
    /// it lies in and the app it belongs to.
    ///
    /// # Errors
    /// As [`Self::file`]; no app takes it.
    pub fn sent<D: BlockDevice>(
        &self,
        on: &mut On<'_, D>,
        t: &Ticket,
        n: &mut Node,
        name: &mut [u8; NAME],
    ) -> Result<(u8, u8, usize), No> {
        let len = self.file(on, t, n, name)?;
        Ok((t.0[1], opener(&name[..len]).ok_or(NO_APP)?, len))
    }

    /// The ticket of the file `name` that was sent from place `loc`: a new
    /// one, once what lies there is still a file of that name. Every other
    /// rule is asked of the ticket as of any.
    ///
    /// # Errors
    /// It isn't there any more.
    pub fn again<D: BlockDevice>(
        &self,
        on: &mut On<'_, D>,
        (under, loc): (u8, u64),
        name: &[u8],
        n: &mut Node,
    ) -> Result<Ticket, No> {
        let under = Under::of(under).filter(|u| *u != Under::Card);
        let under = under.ok_or(NOT_OURS)?;
        *n = Node::default();
        on.vol.node_stat(loc, n).map_err(|e| match e {
            Error::Device(_) => UNREADABLE,
            _ => CHANGED,
        })?;
        let mut now = [0; NAME];
        let len = utf8(n, &mut now);
        if n.folder || now[..len] != *name {
            return Err(CHANGED);
        }
        self.ticket(on.card, on.serial, under, n)
    }

    /// The app open now, told as often as it is looked at: the handed file
    /// is its app's till that app closes (ADR-0045 rule 7), and nobody's if
    /// another opens in its place.
    pub fn open_now(&mut self, open: Option<u8>) {
        let Some((app, _, been)) = &mut self.handed else {
            return;
        };
        if open == Some(*app) {
            *been = true;
        } else if *been || open.is_some_and(|n| n != rp_app::system::FILES) {
            self.handed = None;
        }
    }

    /// The card the file handed to `app` is on, if one was.
    #[must_use]
    pub fn handed(&self, app: u8) -> Option<u8> {
        self.handed.filter(|h| h.0 == app).map(|h| h.1.card())
    }

    /// The handed file, read again from the card and still what the ticket
    /// says; its name.
    fn handed_file<D: BlockDevice>(
        &self,
        on: &mut On<'_, D>,
        kind: &[u8],
        n: &mut Node,
        name: &mut [u8; NAME],
    ) -> Result<usize, No> {
        let (_, t, _) = self.handed.ok_or(GONE)?;
        let len = self.file(on, &t, n, name)?;
        // (an app reads what it reads, a contact file never as text)
        let is = if is_cab(&name[..len]) {
            Some(rp_app::install::KIND)
        } else {
            rp_player::cardfiles::kind_of(&name[..len])
        };
        if is != Some(kind) {
            return Err(GONE);
        }
        Ok(len)
    }

    /// The handed file as the only line of a list of `kind`
    /// (`CARDFILES`'): "255|its name".
    ///
    /// # Errors
    /// None handed, not of that kind, or gone.
    pub fn handed_name<D: BlockDevice>(
        &self,
        on: &mut On<'_, D>,
        kind: &[u8],
        out: &mut [u8],
    ) -> Result<usize, No> {
        let (mut n, mut name) = (Node::default(), [0; NAME]);
        let len = self.handed_file(on, kind, &mut n, &mut name)?;
        let mut at = 0;
        for part in [rp_app::door::HANDED_LINE, &name[..len], b"\n"] {
            let o = out.get_mut(at..at + part.len()).ok_or("no room")?;
            o.copy_from_slice(part);
            at += part.len();
        }
        Ok(at)
    }

    /// The handed file's bytes from `offset`, as `CARDFILE` gives them:
    /// text with the file's size before each piece, another kind whole.
    ///
    /// # Errors
    /// As [`Self::handed_name`]; a whole file bigger than `out`.
    pub fn handed_piece<D: BlockDevice>(
        &self,
        on: &mut On<'_, D>,
        (kind, offset): (&[u8], u64),
        out: &mut [u8],
        scratch: &mut [u8],
    ) -> Result<usize, No> {
        let (mut n, mut name) = (Node::default(), [0; NAME]);
        self.handed_file(on, kind, &mut n, &mut name)?;
        let sized = matches!(kind, b"txt" | rp_app::install::KIND);
        let out = if sized {
            let (head, rest) = out.split_first_chunk_mut::<4>().ok_or("no room")?;
            *head = u32::try_from(n.size).unwrap_or(u32::MAX).to_le_bytes();
            if kind == b"txt" {
                rest
            } else {
                // (what the Installer holds at once)
                let n = rest.len().min(64 * 1024);
                &mut rest[..n]
            }
        } else if offset != 0 || n.size > out.len() as u64 {
            return Err("too big to read");
        } else {
            out
        };
        let offset = offset.min(n.size);
        let want = (n.size - offset).min(out.len() as u64) as usize;
        let head = if sized { 4 } else { 0 };
        if want == 0 {
            return Ok(head);
        }
        let got = on.vol.node_read(&n, offset, &mut out[..want], scratch);
        got.map(|n| head + n).map_err(|_| UNREADABLE)
    }
}

/// Whether `name` is an old program's installer.
fn is_cab(name: &[u8]) -> bool {
    name.last_chunk::<4>()
        .is_some_and(|e| e.eq_ignore_ascii_case(b".cab"))
}

/// Whether `name` is an old program.
#[must_use]
pub fn is_exe(name: &[u8]) -> bool {
    name.last_chunk::<4>()
        .is_some_and(|e| e.eq_ignore_ascii_case(b".exe"))
}

/// The app a file called `name` opens in (its number in
/// [`rp_app::system::APPS`]).
#[must_use]
pub fn opener(name: &[u8]) -> Option<u8> {
    use rp_app::system::{CALENDAR, CONTACTS, INSTALLER, MUSIC, NOTES, VIDEOS};
    match rp_player::cardfiles::kind_of(name) {
        Some(b"mus") => Some(MUSIC),
        Some(b"txt") => Some(NOTES),
        Some(b"vcf") => Some(CONTACTS),
        Some(b"ics") => Some(CALENDAR),
        _ if is_cab(name) => Some(INSTALLER),
        _ => rp_player::films::is_film(name).then_some(VIDEOS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_api::BlockError;
    use std::string::{String, ToString};
    use std::vec::Vec;
    use std::{format, vec};

    #[derive(Clone)]
    struct Mem(Vec<u8>, u32);

    impl BlockDevice for Mem {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            self.1 += 1;
            let o = lba as usize * 512;
            buf.copy_from_slice(self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            self.0
                .get_mut(o..o + buf.len())
                .ok_or(BlockError::OutOfRange)?
                .copy_from_slice(buf);
            Ok(())
        }
    }

    fn vol(ex: bool) -> AnyVolume<Mem> {
        let img = if ex {
            rp_fat::exfat::format::build(32 * 2048, 3, &[])
        } else {
            rp_fat::format::build(&rp_fat::format::Image {
                total_sectors: 32 * 2048,
                sectors_per_cluster: 2,
                files: &[],
                blocked_clusters: &[],
                ballast: 0,
            })
        };
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        AnyVolume::mount(Mem(img, 0), start).unwrap()
    }

    /// Both formats, with these files (folders made as needed).
    fn cards(files: &[&str]) -> [AnyVolume<Mem>; 2] {
        [false, true].map(|ex| {
            let mut v = vol(ex);
            for f in files {
                v.put(f, f.as_bytes(), &mut [0; 4096]).unwrap();
            }
            v
        })
    }

    fn door() -> Door {
        let mut d = Door::new();
        d.give_key([5; 32]);
        d
    }

    fn on(vol: &mut AnyVolume<Mem>) -> On<'_, Mem> {
        On {
            card: 0,
            serial: 77,
            vol,
        }
    }

    type Got = Vec<(String, u8, Ticket)>;

    /// A folder whole, `room` bytes an answer, one row a piece if `slow`.
    fn listed(d: &mut Door, v: &mut AnyVolume<Mem>, t: &Ticket, room: usize, slow: bool) -> Got {
        d.list(&mut on(v), 0, t).unwrap();
        let mut all = vec![];
        while d.going(0).is_some() {
            let mut b = vec![0; room];
            let n = d.more(&mut on(v), 0, &mut b, &mut || !slow).unwrap();
            let rows = rp_app::door::Rows::of(&b[..n]).unwrap();
            assert!(!rows.broken);
            for r in rows {
                all.push((
                    String::from_utf8(r.name.to_vec()).unwrap(),
                    r.attrs,
                    r.ticket,
                ));
            }
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    fn row(got: &Got, name: &str) -> Ticket {
        got.iter().find(|r| r.0 == name).expect(name).2
    }

    #[test]
    fn every_folder_is_reached_by_tickets_alone() {
        for mut v in cards(&["a.txt", "Music/one.mp3", "Music/Deep/two.mp3"]) {
            let mut d = door();
            let root = d.root(0, 77).unwrap();
            let top = listed(&mut d, &mut v, &root, 4096, false);
            let names: Vec<_> = top.iter().map(|r| r.0.as_str()).collect();
            assert_eq!(names, ["Music", "a.txt"]);
            let music = listed(&mut d, &mut v, &row(&top, "Music"), 4096, false);
            let deep = listed(&mut d, &mut v, &row(&music, "Deep"), 4096, false);
            assert_eq!(deep[0].0, "two.mp3");
            let (mut n, mut name) = (Node::default(), [0; NAME]);
            let len = d
                .file(&mut on(&mut v), &deep[0].2, &mut n, &mut name)
                .unwrap();
            assert_eq!(&name[..len], b"two.mp3");
            let mut b = [0; 64];
            let got = v.node_read(&n, 0, &mut b, &mut [0; 4096]).unwrap();
            assert_eq!(&b[..got], b"Music/Deep/two.mp3");
        }
    }

    #[test]
    fn a_long_folder_comes_whole_however_small_the_pieces() {
        let names: Vec<String> = (0..300)
            .map(|i| format!("F/file number {i:03}.txt"))
            .collect();
        let files: Vec<&str> = names.iter().map(String::as_str).collect();
        for mut v in cards(&files) {
            let mut d = door();
            let root = d.root(0, 77).unwrap();
            let f = row(&listed(&mut d, &mut v, &root, 4096, false), "F");
            let whole = listed(&mut d, &mut v, &f, 64 * 1024, false);
            assert_eq!(whole.len(), 300);
            assert_eq!(whole[299].0, "file number 299.txt");
            assert!(whole == listed(&mut d, &mut v, &f, LEAST, false));
            assert!(whole == listed(&mut d, &mut v, &f, 4096, true));
            // counted, a thing a question, the same
            let mut asks = 1;
            loop {
                let (n, more) = d.count(&mut on(&mut v), &f, &mut || false).unwrap();
                if !more {
                    assert_eq!(n, 300);
                    break;
                }
                asks += 1;
            }
            assert_eq!(asks, 301);
        }
    }

    #[test]
    fn no_flipped_bit_opens_anything() {
        for mut v in cards(&["Music/one.mp3", "Other/x.txt"]) {
            let mut d = door();
            let root = d.root(0, 77).unwrap();
            let t = row(&listed(&mut d, &mut v, &root, 4096, false), "Music");
            assert!(d.list(&mut on(&mut v), 0, &t).is_ok());
            for bit in 0..TICKET * 8 {
                let mut bad = t;
                bad.0[bit / 8] ^= 1 << (bit % 8);
                assert!(d.list(&mut on(&mut v), 0, &bad).is_err(), "bit {bit}");
            }
        }
    }

    #[test]
    fn another_card_another_start_and_no_key_are_refused() {
        for mut v in cards(&["Music/one.mp3"]) {
            let mut d = door();
            let root = d.root(0, 77).unwrap();
            let t = row(&listed(&mut d, &mut v, &root, 4096, false), "Music");
            // (its slot, its number, and the same card put in again)
            for (card, serial) in [(1, 77), (0, 78), (0, mount(77, 1))] {
                let mut o = On {
                    card,
                    serial,
                    vol: &mut v,
                };
                assert!(d.list(&mut o, 0, &t).is_err());
            }
            let mut later = Door::new();
            assert_eq!(later.root(0, 77), Err(NOT_YET));
            assert_eq!(later.list(&mut on(&mut v), 0, &t), Err(NOT_YET));
            later.give_key([6; 32]);
            assert_eq!(later.list(&mut on(&mut v), 0, &t), Err(CHANGED));
        }
    }

    #[test]
    fn a_file_changed_or_gone_is_not_opened_by_its_old_ticket() {
        for mut v in cards(&["a.txt", "b.txt"]) {
            let mut d = door();
            let root = d.root(0, 77).unwrap();
            let got = listed(&mut d, &mut v, &root, 4096, false);
            let (mut n, mut name) = (Node::default(), [0; NAME]);
            v.put("a.txt", b"longer than it was", &mut [0; 4096])
                .unwrap();
            v.remove("b.txt").unwrap();
            for f in ["a.txt", "b.txt"] {
                let r = d.file(&mut on(&mut v), &row(&got, f), &mut n, &mut name);
                assert_eq!(r, Err(CHANGED), "{f}");
            }
        }
    }

    #[test]
    fn a_file_made_to_look_like_a_folder_s_sector_opens_nothing() {
        for mut v in cards(&["Real/secret.txt"]) {
            let d = door();
            let mut n = Node::default();
            let mut cur = 0;
            assert!(v.node_child(ROOT, &mut cur, &mut n).unwrap());
            // its place is right, its seal a guess
            let mut t = [0; TICKET];
            t[1] = Under::Root as u8;
            t[2..10].copy_from_slice(&n.loc.to_le_bytes());
            assert!(d.check(&mut on(&mut v), &Ticket(t), &mut n).is_err());
        }
    }

    #[test]
    fn retropane_s_own_are_marked_and_never_handed_over() {
        let files = [
            "RPSYS/x.txt",
            "RPSYS/deep/y.txt",
            "RetroPane/wifi/network.txt",
            "RetroPane/bt/device.key",
            "RetroPane/bt/bonds.bin",
            "RetroPane/os/manifest.txt",
            "RetroPane/Radio/found.rpd",
            "RetroPane/games.bin",
            "RetroPane/startup.txt",
            "retropane/A folder of next year's/deeper/x.txt",
            "rplog/log-01.txt",
            "CRASHLOG.TXT",
            "STARTUP.TXT",
            "APCALA.PAK",
            "RetroPane/mine.txt",
            "RetroPane/Note-1.svg",
            "RetroPane/lyrics/song.lrc",
            "Other/startup.txt",
            "Other/RPSYS/x.txt",
        ];
        for mut v in cards(&files) {
            let mut d = door();
            let root = d.root(0, 77).unwrap();
            for f in files {
                let mut t = root;
                let mut attrs = 0;
                for part in f.split('/') {
                    let got = listed(&mut d, &mut v, &t, 4096, false);
                    let r = got.iter().find(|r| r.0.eq_ignore_ascii_case(part)).unwrap();
                    (attrs, t) = (r.1, r.2);
                }
                let (mut n, mut name) = (Node::default(), [0; NAME]);
                let got = d.file(&mut on(&mut v), &t, &mut n, &mut name);
                let mine = files.iter().position(|x| *x == f) > Some(13);
                assert_eq!(attrs & OWN == 0, mine, "{f}");
                assert_eq!(got.is_ok(), mine, "{f}: {:?}", got.map(|n| n.to_string()));
            }
            // and they aren't counted
            let (n, _) = d.count(&mut on(&mut v), &root, &mut || true).unwrap();
            assert_eq!(n, 2);
        }
    }

    /// The short names alone, as a card with its long ones damaged gives
    /// them: still RetroPane's own. `RPSYS~1` is nobody's but the owner's.
    #[test]
    fn a_short_name_is_no_way_round() {
        let files = [
            "RetroPane/wifi/network.txt",
            "RPSYS/deep/deeper/y.txt",
            "RPSYS~1/deep/mine.txt",
            "retropane.bin",
        ];
        let [mut v, _] = cards(&files);
        for e in v.device_mut().0.as_chunks_mut::<32>().0 {
            // (a long name's part: its checksum no longer its file's)
            if e[11] == 0x0F && (1..=0x54).contains(&(e[0] & !0x40)) {
                e[13] ^= 0xFF;
            }
        }
        let mut d = door();
        // every file there is, as search finds them
        let mut found = vec![];
        let mut to_do = vec![(String::new(), d.root(0, 77).unwrap())];
        while let Some((path, t)) = to_do.pop() {
            for (name, attrs, t) in listed(&mut d, &mut v, &t, 4096, false) {
                let path = format!("{path}/{name}").to_uppercase();
                let (mut n, mut b) = (Node::default(), [0; NAME]);
                match d.file(&mut on(&mut v), &t, &mut n, &mut b) {
                    Ok(_) => found.push(path.clone()),
                    Err(NEVER) => assert_ne!(attrs & OWN, 0, "{path}"),
                    Err(_) => {}
                }
                if attrs & rp_app::door::FOLDER != 0 {
                    to_do.push((path, t));
                }
            }
        }
        assert_eq!(found, ["/RPSYS~1/DEEP/MINE.TXT"]);
    }

    /// Programs are ADR-0043's: this door hands none over, but a program's
    /// own installer is the Installer's to read (rule 11).
    #[test]
    fn a_program_is_handed_to_no_app_its_installer_to_the_installer() {
        for mut v in cards(&["a.exe", "b.CAB", "c.txt.exe"]) {
            let mut d = door();
            let root = d.root(0, 77).unwrap();
            for (name, _, t) in listed(&mut d, &mut v, &root, 4096, false) {
                let (mut n, mut b) = (Node::default(), [0; NAME]);
                let got = d.hand(&mut on(&mut v), &t, &mut n, &mut b);
                let cab = is_cab(name.as_bytes());
                let want = if cab {
                    Ok(rp_app::system::INSTALLER)
                } else {
                    Err(NO_APP)
                };
                assert_eq!(got.map(|g| g.0), want);
            }
        }
    }

    #[test]
    fn a_listing_reads_the_card_little() {
        let names: Vec<String> = (0..160).map(|i| format!("F/{i:03}.txt")).collect();
        let files: Vec<&str> = names.iter().map(String::as_str).collect();
        let [mut v, _] = cards(&files);
        let mut d = door();
        let root = d.root(0, 77).unwrap();
        let f = row(&listed(&mut d, &mut v, &root, 4096, false), "F");
        let was = v.device_mut().1;
        assert_eq!(listed(&mut d, &mut v, &f, 64 * 1024, false).len(), 160);
        // (each row reads its own sector again: `sectors` answers those from
        // RAM on the X51v, the file table's too)
        let reads = v.device_mut().1 - was;
        assert!(reads < 3 * 160, "{reads}");
    }

    /// Every file in the card's `files` handed over, and what each app then
    /// reads of it.
    #[test]
    fn a_file_is_handed_to_its_app_and_no_other_reads_it() {
        let files = [
            "far/away/list.txt",
            "far/people.vcf",
            "far/dates.ics",
            "far/song.mp3",
            "far/film.avi",
            "far/what.xyz",
        ];
        use rp_app::system::{CALENDAR, CONTACTS, MUSIC, NOTES, VIDEOS};
        for mut v in cards(&files) {
            let mut d = door();
            let root = d.root(0, 77).unwrap();
            let mut s = [0; 4096];
            for (f, app) in files.into_iter().zip([
                Some(NOTES),
                Some(CONTACTS),
                Some(CALENDAR),
                Some(MUSIC),
                Some(VIDEOS),
                None,
            ]) {
                let mut t = root;
                for part in f.split('/') {
                    t = row(&listed(&mut d, &mut v, &t, 4096, false), part);
                }
                let (mut n, mut name) = (Node::default(), [0; NAME]);
                let on = &mut on(&mut v);
                let got = d.hand(on, &t, &mut n, &mut name);
                assert_eq!(got.map(|g| g.0), app.ok_or(NO_APP), "{f}");
                let mut out = [0; 200];
                let kinds = [(NOTES, &b"txt"[..]), (CONTACTS, b"vcf"), (CALENDAR, b"ics")];
                for (a, kind) in kinds {
                    let mine = app == Some(a);
                    assert_eq!(d.handed(a).is_some(), mine, "{f}");
                    let line = d.handed_name(on, kind, &mut out);
                    assert_eq!(line.is_ok(), mine, "{f}");
                    if let Ok(n) = line {
                        let want = format!("255|{}\n", f.rsplit('/').next().unwrap());
                        assert_eq!(&out[..n], want.as_bytes());
                    }
                    let piece = d.handed_piece(on, (kind, 0), &mut out, &mut s);
                    assert_eq!(piece.is_ok(), mine, "{f}");
                    let Ok(n) = piece else { continue };
                    // (each file here holds its own path)
                    let head = if kind == b"txt" { 4 } else { 0 };
                    assert_eq!(&out[head..n], f.as_bytes());
                    if head == 4 {
                        assert_eq!(out[..4], (f.len() as u32).to_le_bytes());
                        let n = d.handed_piece(on, (kind, 4), &mut out, &mut s).unwrap();
                        assert_eq!(&out[4..n], &f.as_bytes()[4..]);
                        assert_eq!(d.handed_piece(on, (kind, 9999), &mut out, &mut s), Ok(4));
                    }
                }
            }
        }
    }

    /// Rule 20: a file on the desktop is opened by where it lies, while a file
    /// of that name lies there; RetroPane's own is never sent.
    #[test]
    fn a_file_on_the_desktop_opens_till_it_is_another() {
        for mut v in cards(&["a.txt", "b.txt", "RPSYS/c.txt", "d.xyz"]) {
            let d = &mut door();
            let root = d.root(0, 77).unwrap();
            let (mut n, mut b) = (Node::default(), [0; NAME]);
            let rows = listed(d, &mut v, &root, 4096, false);
            let t = row(&rows, "a.txt");
            let (under, app, len) = d.sent(&mut on(&mut v), &t, &mut n, &mut b).unwrap();
            assert_eq!((app, &b[..len]), (rp_app::system::NOTES, &b"a.txt"[..]));
            let at = (under, n.loc);
            let again = d.again(&mut on(&mut v), at, b"a.txt", &mut n).unwrap();
            assert_eq!(again.0, t.0);
            // another name there, a place there isn't, a card's own number
            for (at, name) in [
                (at, &b"b.txt"[..]),
                ((under, u64::MAX / 3), b"a.txt"),
                ((0, at.1), b"a.txt"),
                ((9, at.1), b"a.txt"),
            ] {
                assert!(d.again(&mut on(&mut v), at, name, &mut n).is_err());
            }
            let odd = row(&rows, "d.xyz");
            let got = d.sent(&mut on(&mut v), &odd, &mut n, &mut b);
            assert_eq!(got, Err(NO_APP));
            let own = row(&rows, "RPSYS");
            assert!(d.sent(&mut on(&mut v), &own, &mut n, &mut b).is_err());
            let own = row(&listed(d, &mut v, &own, 4096, false), "c.txt");
            assert_eq!(d.sent(&mut on(&mut v), &own, &mut n, &mut b), Err(NEVER));
        }
    }

    #[test]
    fn a_handed_file_changed_since_is_nobody_s() {
        for mut v in cards(&["a.txt"]) {
            let mut d = door();
            let root = d.root(0, 77).unwrap();
            let t = row(&listed(&mut d, &mut v, &root, 4096, false), "a.txt");
            let (mut n, mut name) = (Node::default(), [0; NAME]);
            d.hand(&mut on(&mut v), &t, &mut n, &mut name).unwrap();
            v.put("a.txt", b"another, longer than it was", &mut [0; 4096])
                .unwrap();
            let mut out = [0; 200];
            let got = d.handed_piece(&mut on(&mut v), (b"txt", 0), &mut out, &mut [0; 4096]);
            assert!(got.is_err());
        }
    }

    #[test]
    fn a_handed_file_is_its_app_s_till_that_app_closes() {
        use rp_app::system::{CONTACTS, FILES, NOTES};
        let left = |opens: &[Option<u8>]| {
            let [mut v, _] = cards(&["a.txt"]);
            let mut d = door();
            let root = d.root(0, 77).unwrap();
            let t = row(&listed(&mut d, &mut v, &root, 4096, false), "a.txt");
            let (mut n, mut name) = (Node::default(), [0; NAME]);
            d.hand(&mut on(&mut v), &t, &mut n, &mut name).unwrap();
            for &o in opens {
                d.open_now(o);
            }
            d.handed(NOTES).is_some()
        };
        assert!(left(&[Some(FILES), None, Some(NOTES), Some(NOTES)]));
        assert!(!left(&[Some(NOTES), None]));
        assert!(!left(&[Some(NOTES), Some(FILES)]));
        assert!(!left(&[Some(FILES), Some(CONTACTS)]));
    }

    #[test]
    fn a_song_is_found_by_the_number_the_player_gives_it() {
        let files = ["z.mp3", "Music/Album/a.mp3", "Elsewhere/b.mp3"];
        for mut v in cards(&files) {
            let mut n = |name: &[u8], len: usize| {
                rp_player::cardfiles::numbered(&mut v, b"mus", name, len as u64)
            };
            assert_eq!(n(b"z.mp3", files[0].len()), Some(0));
            assert_eq!(n(b"a.mp3", files[1].len()), Some(1));
            assert_eq!(n(b"a.mp3", 3), None);
            assert_eq!(n(b"b.mp3", files[2].len()), None);
        }
    }
}
