//! File Explorer's changes to the cards, the shell's side (ADR-0045 rules 12
//! to 16): copy, move, rename, a new folder, delete. Built and tested on the
//! PC; refused in every image without the writing switch, till the SD
//! card's lost writes of 2026-12-28 are explained and cured on the X51v.
//!
//! Rule 0. Windows Mobile copied by the file's name, wrote straight into the
//! place it was to stay, and never looked at what the card had kept. Ours
//! claims the whole file's room first, out of sight, reads every copy back
//! from the card and only then gives it its name: a copy is whole or isn't
//! there, whether the battery went, the card was full or a write got lost. A
//! moved original goes last, after its copy was read back and the original
//! counted again. Nothing is ever written over: a taken name gets a number.
//! A change is done a piece at a time, so the page goes on answering, and one
//! that fails or is stopped takes away what it had made.

use crate::filedoor::{CHANGED, Door, NAME, NEVER, NOT_OURS, No, On, UNREADABLE, Under};
use crate::filedoor::{HELD, inside, own, utf8, when};
use rp_app::Text;
use rp_app::door::{Change, Edit, Far, Mark, PERMIT, Part, Ticket};
use rp_crypto::{Sha256, ct_eq};
use rp_fat::node::{NAME_UNITS, Node, Reservation, Stamp};
use rp_fat::{AnyVolume, Error};
use rp_hal_api::BlockDevice;

/// Folders in folders, at most: one deeper is refused before anything is
/// changed.
const DEEP: usize = 20;
/// The numbers tried after a taken name.
const TRIES: u32 = 99;

const TAKEN: No = "that name is taken";
const FULL: No = "no room on the card";
const BAD_NAME: No = "a name can't have that in it";
const INTO_ITSELF: No = "a folder can't go into itself";
const TOO_DEEP: No = "too many folders in folders";
const DIFFERS: No = "the card didn't keep the copy";
const LEFT: No = "the original changed: it is kept";
const NO_WORD: No = "not asked";
const KEPT: No = "kept";
/// Nothing is under way.
const IDLE: No = "nothing to go on with";
const STOPPED: No = "stopped";
/// What was made couldn't be taken away: its card left, or failed.
const PARTLY: No = "a part of the copy is still there";

/// A card's volume and its number, where whoever mounted it keeps it (two of
/// them, made and moved, took 10,752 bytes of a stack: the image's stack
/// rule).
pub type Held<'a, D> = Option<(u64, &'a mut AnyVolume<D>)>;

/// The cards, mounted, each with its volume's number.
pub struct Cards<'a, D> {
    /// The SD card, the CF card.
    pub on: [Held<'a, D>; 2],
}

impl<D: BlockDevice> Cards<'_, D> {
    fn vol(&mut self, card: u8) -> Result<&mut AnyVolume<D>, No> {
        let c = self.on.get_mut(usize::from(card)).ok_or(NOT_OURS)?;
        c.as_mut().map(|c| &mut *c.1).ok_or(CHANGED)
    }

    fn serial(&self, card: u8) -> Option<u64> {
        Some(self.on.get(usize::from(card))?.as_ref()?.0)
    }

    /// `f` with card `card` as the door takes it.
    fn door<T>(
        &mut self,
        card: u8,
        f: impl FnOnce(&mut On<'_, D>) -> Result<T, No>,
    ) -> Result<T, No> {
        let c = self.on.get_mut(usize::from(card)).ok_or(NOT_OURS)?;
        let (serial, vol) = c.as_mut().ok_or(CHANGED)?;
        f(&mut On {
            card,
            serial: *serial,
            vol,
        })
    }
}

/// What a step works with.
pub struct Tools<'a> {
    /// Whether the step's time goes on.
    pub time: &'a mut dyn FnMut() -> bool,
    /// What a file's bytes go through: whole sectors.
    pub buf: &'a mut [u8],
    /// The file system's own room.
    pub scratch: &'a mut [u8],
    /// What is kept of the cards in RAM let go, so that what is read next
    /// comes from the card itself.
    pub fresh: &'a mut dyn FnMut(),
    /// The time now, for what is made new.
    pub now: Option<Stamp>,
}

/// A folder being gone through.
#[derive(Clone, Copy)]
struct Level {
    dir: u64,
    cursor: u64,
    /// What its things lie in.
    under: Under,
    /// Its copy.
    to: u64,
}

/// The way down to where a walk is.
#[derive(Clone, Copy)]
struct Way {
    at: [Level; DEEP],
    n: usize,
}

impl Way {
    const NONE: Self = Self {
        at: [Level {
            dir: 0,
            cursor: 0,
            under: Under::Other,
            to: 0,
        }; DEEP],
        n: 0,
    };

    fn push(&mut self, dir: u64, under: Under, to: u64) -> Result<(), No> {
        *self.at.get_mut(self.n).ok_or(TOO_DEEP)? = Level {
            dir,
            cursor: 0,
            under,
            to,
        };
        self.n += 1;
        Ok(())
    }

    /// The next thing in the folder it is in; `None`: that folder is done.
    fn next<D: BlockDevice>(
        &mut self,
        vol: &mut AnyVolume<D>,
        n: &mut Node,
    ) -> Result<Option<Level>, No> {
        let l = &mut self.at[self.n - 1];
        *n = Node::default();
        let any = vol.node_child(l.dir, &mut l.cursor, n).map_err(words)?;
        Ok(any.then_some(*l))
    }
}

/// What a tree holds.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Tally {
    files: u32,
    folders: u32,
    bytes: u64,
}

impl Tally {
    /// As a delete's number is worked out over it, with what was `found`.
    fn bytes(&self, found: &[u8; 32]) -> [u8; HELD] {
        let mut b = [0; HELD];
        b[..4].copy_from_slice(&self.files.to_le_bytes());
        b[4..8].copy_from_slice(&self.folders.to_le_bytes());
        b[8..16].copy_from_slice(&self.bytes.to_le_bytes());
        b[16..].copy_from_slice(found);
        b
    }

    fn add(&mut self, n: &Node) {
        self.files += 1;
        if n.folder {
            self.folders += 1;
        } else {
            self.bytes = self.bytes.saturating_add(n.size);
        }
    }
}

/// A file on its way.
#[derive(Clone, Copy)]
struct Going {
    claim: Reservation,
    at: u64,
    /// The sum of what was read, and of what the card gave back.
    sum: [u64; 2],
    back: bool,
    /// The folder it goes into; whether it is the thing asked for itself.
    to: u64,
    top: bool,
}

/// What is under way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    None,
    /// The item counted, for this change.
    Weigh(Change),
    /// The shell's question is up.
    Ask,
    Copy,
    /// The original counted again before it goes.
    Again,
    /// A tree deleted: the item (`false`), or what was made (`true`).
    Remove(bool),
}

/// The thing a change is about, found.
#[derive(Clone, Copy)]
struct Item {
    card: u8,
    loc: u64,
    under: Under,
    folder: bool,
}

/// What the shell asks before anything is deleted (rule 15): counted by the
/// OS, not told by the program.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Question {
    /// The first thing's name, as much of it as is shown.
    pub name: Text<64>,
    /// Things picked; the files and the folders that go with them.
    pub items: u32,
    /// Files in all.
    pub files: u32,
    /// Folders in all.
    pub folders: u32,
    /// Their bytes.
    pub bytes: u64,
}

impl Question {
    pub(crate) const NONE: Self = Self {
        name: Text::EMPTY,
        items: 0,
        files: 0,
        folders: 0,
        bytes: 0,
    };
}

/// The changes' state between steps.
pub struct Edits {
    marks: [Option<Ticket>; 3],
    name: [u8; NAME],
    name_n: usize,
    job: Job,
    change: Change,
    item: Item,
    /// Where it goes: the card, the folder, what lies in it.
    to: (u8, u64, Under),
    from: u64,
    /// The cards' numbers as it began.
    serials: [Option<u64>; 2],
    way: Way,
    going: Option<Going>,
    /// The file on its way, as the card has it.
    file: Node,
    all: Tally,
    seen: Tally,
    /// What the count found, thing by thing: the hash as it goes on, and the
    /// last whole one ([`Edits::count`]).
    roll: Option<Sha256>,
    found: [u8; 32],
    /// The copy's own top, once it is on the card.
    made: Option<(u64, bool)>,
    /// Why what was made is being taken away.
    why: No,
    /// What the shell's question says: all counted in this asking, and what
    /// was counted first. Whether the owner said yes to it.
    question: Question,
    yes: bool,
    /// The askings: which it is, and whether it still goes on.
    set: u32,
    asking: bool,
}

impl Default for Edits {
    fn default() -> Self {
        Self::new()
    }
}

fn words(e: Error) -> No {
    match e {
        Error::Device(_) => UNREADABLE,
        Error::NoRoom => FULL,
        Error::BadName => BAD_NAME,
        Error::Exists => TAKEN,
        Error::NotFound => CHANGED,
        Error::NotEmpty => "the folder isn't empty",
        _ => "the card is damaged",
    }
}

/// A sum over `b` taken in order (its place counts): 64 bits of it, so a
/// piece lost, old or swapped shows.
pub(crate) fn sum(s: u64, b: &[u8]) -> u64 {
    let (words, rest) = b.as_chunks::<4>();
    let mut a = s as u32;
    let mut c = (s >> 32) as u32;
    for w in words {
        a = a.rotate_left(5) ^ u32::from_le_bytes(*w);
        a = a.wrapping_mul(0x9E37_79B1);
        c = c.wrapping_add(a);
    }
    for &w in rest {
        a = (a.rotate_left(5) ^ u32::from(w)).wrapping_mul(0x9E37_79B1);
        c = c.wrapping_add(a);
    }
    u64::from(c) << 32 | u64::from(a)
}

/// `name` with " (k)" before its last dot, as long as a name may be.
fn numbered(name: &[u16], folder: bool, k: u32, out: &mut [u16; NAME_UNITS]) -> usize {
    let dot = name.iter().rposition(|&c| c == u16::from(b'.'));
    let cut = dot.filter(|&d| d > 0 && !folder).unwrap_or(name.len());
    let (stem, end) = name.split_at(cut);
    let mut add = [0u16; 5];
    let mut n = 0;
    let mut put = |c: u8| {
        add[n] = u16::from(c);
        n += 1;
    };
    put(b' ');
    put(b'(');
    if k >= 10 {
        put(b'0' + (k / 10) as u8);
    }
    put(b'0' + (k % 10) as u8);
    put(b')');
    let end = &end[..end.len().min(NAME_UNITS / 2)];
    let mut keep = stem.len().min(NAME_UNITS - n - end.len());
    // (never half a letter pair)
    if keep < stem.len() && keep > 0 && (0xD800..0xDC00).contains(&stem[keep - 1]) {
        keep -= 1;
    }
    let mut at = 0;
    for part in [&stem[..keep], &add[..n], end] {
        out[at..at + part.len()].copy_from_slice(part);
        at += part.len();
    }
    at
}

/// Whether the OS needs the thing called so where it is (rule 14).
fn kept(under: Under, name: &[u8], folder: bool) -> bool {
    own(under, name, folder)
        || (under == Under::Root && folder && name.eq_ignore_ascii_case(b"RetroPane"))
}

/// Whether nothing may be called `name` there: the OS would take it for its
/// own.
fn barred(under: Under, name: &[u16], folder: bool) -> bool {
    let mut n = Node {
        name_len: name.len(),
        ..Node::default()
    };
    n.name[..name.len()].copy_from_slice(name);
    let mut b = [0; NAME];
    let len = utf8(&n, &mut b);
    kept(under, &b[..len], folder)
}

impl Edits {
    /// Nothing under way.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            marks: [None; 3],
            name: [0; NAME],
            name_n: 0,
            job: Job::None,
            change: Change::Weigh,
            item: Item {
                card: 0,
                loc: 0,
                under: Under::Other,
                folder: false,
            },
            to: (0, 0, Under::Other),
            from: 0,
            serials: [None; 2],
            way: Way::NONE,
            going: None,
            file: Node {
                loc: 0,
                entry: 0,
                name: [0; NAME_UNITS],
                name_len: 0,
                folder: false,
                size: 0,
                first_cluster: 0,
                attrs: 0,
                created: None,
                modified: None,
            },
            roll: None,
            found: [0; 32],
            all: Tally {
                files: 0,
                folders: 0,
                bytes: 0,
            },
            seen: Tally {
                files: 0,
                folders: 0,
                bytes: 0,
            },
            made: None,
            why: STOPPED,
            set: 0,
            asking: false,
            question: Question::NONE,
            yes: false,
        }
    }

    /// Whether a change is under way.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.job != Job::None
    }

    /// The cards what was done last may have changed.
    #[must_use]
    pub fn touched(&self) -> [bool; 2] {
        let mut t = [false; 2];
        if matches!(self.change, Change::Weigh | Change::Ask) {
            return t;
        }
        for c in [self.item.card, self.to.0] {
            if let Some(t) = t.get_mut(usize::from(c)) {
                *t = true;
            }
        }
        t
    }

    /// Everything dropped where it stands: a card left. (What was claimed on
    /// it is freed when the card is next cleaned: `node_recover`.)
    pub fn drop_all(&mut self) {
        self.job = Job::None;
        self.going = None;
        self.made = None;
        self.marks = [None; 3];
        self.asking = false;
    }

    /// The change's name, for the log.
    #[must_use]
    pub const fn what(&self) -> &'static str {
        match self.change {
            Change::Copy => "copy",
            Change::Move => "move",
            Change::Rename => "rename",
            Change::Folder => "new folder",
            Change::Weigh => "count",
            Change::Ask => "question",
            Change::Delete(_) => "delete",
        }
    }

    /// What it is at.
    #[must_use]
    pub fn part(&self) -> Part {
        self.far().part
    }

    fn far(&self) -> Far {
        let bytes = match self.going {
            Some(g) if g.back => self.seen.bytes + g.claim.size,
            Some(g) => self.seen.bytes + g.at,
            None => self.seen.bytes,
        };
        Far {
            part: match self.job {
                Job::None => Part::Done,
                Job::Weigh(_) => Part::Weighing,
                Job::Ask => Part::Asking,
                Job::Copy if self.going.is_some_and(|g| g.back) => Part::Checking,
                Job::Copy => Part::Copying,
                Job::Again => Part::Checking,
                Job::Remove(false) => Part::Removing,
                Job::Remove(true) => Part::Undoing,
            },
            files: self.all.files,
            folders: self.all.folders,
            bytes,
            total: self.all.bytes,
            permit: [0; PERMIT],
        }
    }

    /// What the program asks, done or gone on with while the time lasts.
    /// `said`: the owner's answer to the shell's question, once there is one.
    ///
    /// # Errors
    /// Why not, or why it ended: by then what it had made is gone again.
    #[optimize(size)]
    pub fn asked<D: BlockDevice>(
        &mut self,
        door: &Door,
        cards: &mut Cards<'_, D>,
        ask: Edit,
        said: Option<bool>,
        t: &mut Tools<'_>,
    ) -> Result<Far, No> {
        match ask {
            Edit::Step if self.job == Job::Ask => {
                return match said {
                    None => Ok(self.far()),
                    Some(yes) => {
                        self.job = Job::None;
                        self.yes = yes;
                        if yes { Ok(self.far()) } else { Err(KEPT) }
                    }
                };
            }
            Edit::Step if self.busy() => {}
            Edit::Step => return Err(IDLE),
            Edit::Stop => match self.job {
                // (what is being deleted stays deleted, the rest stays)
                Job::None | Job::Remove(true) => {}
                Job::Copy | Job::Again => self.undo(STOPPED),
                Job::Weigh(_) | Job::Ask | Job::Remove(false) => {
                    self.job = Job::None;
                    return Err(STOPPED);
                }
            },
            _ if self.busy() => return Err("busy"),
            Edit::Mark(m, k) => {
                self.marks[m as usize] = Some(k);
                return Ok(self.far());
            }
            Edit::Name(first, piece) => {
                if first {
                    self.name_n = 0;
                }
                let room = self
                    .name
                    .get_mut(self.name_n..self.name_n + piece.get().len());
                room.ok_or(BAD_NAME)?.copy_from_slice(piece.get());
                self.name_n += piece.get().len();
                return Ok(self.far());
            }
            Edit::Go(Change::Ask) => return self.ask(),
            Edit::Go(c) => self.go(door, cards, c, t)?,
        }
        while self.busy() {
            if let Err(e) = self.step(door, cards, t) {
                self.failed(e)?;
            }
            if !(t.time)() {
                break;
            }
        }
        if self.busy() {
            return Ok(self.far());
        }
        let mut far = self.far();
        far.bytes = far.total;
        if self.change == Change::Weigh && ask != Edit::Stop {
            let k = self.marks[Mark::Item as usize].ok_or(NOT_OURS)?;
            far.permit = door.permit(self.set, &k, &self.all.bytes(&self.found))?;
            self.counted(door, cards)?;
        }
        Ok(far)
    }

    /// A step went wrong: what was made is taken away first, if it can be.
    fn failed(&mut self, e: No) -> Result<(), No> {
        match self.job {
            Job::Copy | Job::Again => {
                self.undo(e);
                Ok(())
            }
            Job::Remove(true) => {
                // (`why`: all of it is gone again)
                let clean = e == self.why && self.made.is_none();
                self.drop_all();
                Err(if clean { e } else { PARTLY })
            }
            _ => {
                self.drop_all();
                Err(e)
            }
        }
    }

    /// The item just counted, into the shell's question.
    #[inline(never)]
    fn counted<D: BlockDevice>(&mut self, door: &Door, cards: &mut Cards<'_, D>) -> Result<(), No> {
        if self.question.items == 0 {
            let mut n = Node::default();
            self.marked(door, cards, Mark::Item, &mut n)?;
            let mut b = [0; NAME];
            let len = utf8(&n, &mut b);
            self.question.name = Text::of(&b[..len]);
        }
        let (q, all) = (&mut self.question, &self.all);
        q.items += 1;
        q.files += all.files - all.folders;
        q.folders += all.folders;
        q.bytes = q.bytes.saturating_add(all.bytes);
        Ok(())
    }

    /// The question put: what was counted is closed with it, and nothing
    /// counted later falls under its yes.
    fn ask(&mut self) -> Result<Far, No> {
        if !self.asking || self.question.items == 0 {
            return Err(NOT_OURS);
        }
        self.asking = false;
        self.yes = false;
        self.change = Change::Ask;
        self.job = Job::Ask;
        Ok(self.far())
    }

    /// The question the shell is to show, while one is up.
    #[must_use]
    pub fn question(&self) -> Option<&Question> {
        (self.job == Job::Ask).then_some(&self.question)
    }

    /// File Explorer closed: no yes of its owner's outlives it.
    pub const fn let_go(&mut self) {
        self.yes = false;
        self.asking = false;
    }

    fn undo(&mut self, why: No) {
        self.why = why;
        self.job = Job::Remove(true);
        self.way.n = 0;
    }

    fn marked<D: BlockDevice>(
        &self,
        door: &Door,
        cards: &mut Cards<'_, D>,
        m: Mark,
        n: &mut Node,
    ) -> Result<(u8, Under), No> {
        let k = self.marks[m as usize].ok_or(NOT_OURS)?;
        let under = cards.door(k.card(), |on| door.check(on, &k, n))?;
        if m == Mark::Item {
            // (the card's own root is no thing in a folder)
            return if under == Under::Card {
                Err(NOT_OURS)
            } else {
                Ok((k.card(), under))
            };
        }
        if !n.folder {
            return Err(NOT_OURS);
        }
        let mut b = [0; NAME];
        let len = utf8(n, &mut b);
        Ok((k.card(), inside(under, &b[..len])))
    }

    /// A change begun: everything looked at that can refuse it before a card
    /// is touched.
    #[inline(never)]
    #[optimize(size)]
    fn go<D: BlockDevice>(
        &mut self,
        door: &Door,
        cards: &mut Cards<'_, D>,
        c: Change,
        t: &mut Tools<'_>,
    ) -> Result<(), No> {
        // (a new asking begins with the first count after anything else)
        let same = self.asking && c == Change::Weigh;
        if !same && !matches!(c, Change::Delete(_)) {
            self.set = self.set.wrapping_add(1);
            self.question = Question::NONE;
            self.yes = false;
        }
        self.asking = c == Change::Weigh;
        self.serials = [cards.serial(0), cards.serial(1)];
        self.change = c;
        self.made = None;
        self.going = None;
        self.why = STOPPED;
        self.way.n = 0;
        self.all = Tally::default();
        self.seen = Tally::default();
        let mut n = Node::default();
        if matches!(c, Change::Copy | Change::Move | Change::Folder) {
            let (card, under) = self.marked(door, cards, Mark::To, &mut n)?;
            if under == Under::Own {
                return Err(NEVER);
            }
            self.to = (card, n.loc, under);
        }
        if matches!(c, Change::Move | Change::Rename) {
            self.marked(door, cards, Mark::From, &mut n)?;
            self.from = n.loc;
        }
        if c == Change::Folder {
            self.item.card = self.to.0;
            return self.folder(cards, t);
        }
        let (card, under) = self.marked(door, cards, Mark::Item, &mut n)?;
        let mut b = [0; NAME];
        let len = utf8(&n, &mut b);
        let own = own(under, &b[..len], n.folder);
        if own || (c != Change::Copy && kept(under, &b[..len], n.folder)) {
            return Err(NEVER);
        }
        self.item = Item {
            card,
            loc: n.loc,
            under: inside(under, &b[..len]),
            folder: n.folder,
        };
        if c == Change::Rename {
            self.to.0 = card;
            return self.rename(cards, under, &n, t);
        }
        if matches!(c, Change::Delete(_)) {
            self.to.0 = card;
            if !self.yes {
                return Err(NO_WORD);
            }
        }
        // (every other change counts the item first: how much it is, that
        // nothing of the OS's lies in it, and that it doesn't go into
        // itself)
        self.weigh(c, &n)
    }

    /// The count's hash, ended.
    fn rolled(&mut self) -> [u8; 32] {
        self.roll.take().unwrap_or_default().finish()
    }

    fn weigh(&mut self, c: Change, n: &Node) -> Result<(), No> {
        self.roll = None;
        self.job = Job::Weigh(c);
        self.seen = Tally::default();
        self.all = Tally::default();
        self.all.add(n);
        self.way.n = 0;
        if n.folder {
            self.way.push(n.loc, self.item.under, 0)?;
        }
        Ok(())
    }

    /// The new name told, as the cards spell it.
    fn new_name(&self, out: &mut [u16; NAME_UNITS]) -> Result<usize, No> {
        let s = core::str::from_utf8(&self.name[..self.name_n]).map_err(|_| BAD_NAME)?;
        let s = s.trim_matches(' ');
        let mut n = 0;
        for u in s.encode_utf16() {
            *out.get_mut(n).ok_or(BAD_NAME)? = u;
            n += 1;
        }
        if rp_fat::node::valid_name(&out[..n]) {
            Ok(n)
        } else {
            Err(BAD_NAME)
        }
    }

    #[inline(never)]
    fn folder<D: BlockDevice>(
        &mut self,
        cards: &mut Cards<'_, D>,
        t: &mut Tools<'_>,
    ) -> Result<(), No> {
        let mut name = [0; NAME_UNITS];
        let n = self.new_name(&mut name)?;
        let (card, dir, under) = self.to;
        if barred(under, &name[..n], true) {
            return Err(NEVER);
        }
        let vol = cards.vol(card)?;
        let made = vol.node_create(dir, &name[..n], true, false, (t.now, t.now), t.scratch);
        let loc = made.map_err(words)?;
        (t.fresh)();
        let mut now = Node::default();
        vol.node_stat(loc, &mut now).map_err(|_| DIFFERS)?;
        if now.folder && now.name() == &name[..n] {
            Ok(())
        } else {
            Err(DIFFERS)
        }
    }

    #[inline(never)]
    fn rename<D: BlockDevice>(
        &mut self,
        cards: &mut Cards<'_, D>,
        under: Under,
        was: &Node,
        t: &mut Tools<'_>,
    ) -> Result<(), No> {
        let mut name = [0; NAME_UNITS];
        let n = self.new_name(&mut name)?;
        if barred(under, &name[..n], was.folder) {
            return Err(NEVER);
        }
        let vol = cards.vol(self.item.card)?;
        let loc = vol
            .node_rename(self.from, was.loc, &name[..n], t.scratch)
            .map_err(words)?;
        (t.fresh)();
        let mut now = Node::default();
        vol.node_stat(loc, &mut now).map_err(|_| DIFFERS)?;
        let same = now.first_cluster == was.first_cluster && now.size == was.size;
        if same && now.name() == &name[..n] {
            Ok(())
        } else {
            Err(DIFFERS)
        }
    }

    /// One piece of what is under way.
    fn step<D: BlockDevice>(
        &mut self,
        door: &Door,
        cards: &mut Cards<'_, D>,
        t: &mut Tools<'_>,
    ) -> Result<(), No> {
        // (another card in its place: never written to)
        for c in [self.item.card, self.to.0] {
            let k = usize::from(c);
            if self.serials[k].is_none() || cards.serial(c) != self.serials[k] {
                return Err(CHANGED);
            }
        }
        match self.job {
            Job::None | Job::Ask => Ok(()),
            Job::Weigh(c) => {
                if self.count(cards, true)? {
                    return Ok(());
                }
                self.found = self.rolled();
                self.all.files += self.seen.files;
                self.all.folders += self.seen.folders;
                self.all.bytes += self.seen.bytes;
                self.seen = Tally::default();
                self.weighed(door, cards, c, t)
            }
            Job::Copy => self.copy(door, cards, t),
            Job::Again => {
                if self.count(cards, false)? {
                    return Ok(());
                }
                // (the item itself was in the first count)
                let mut now = self.seen;
                let mut top = Node::default();
                self.marked(door, cards, Mark::Item, &mut top)?;
                now.add(&top);
                if now != self.all || self.rolled() != self.found {
                    return Err(LEFT);
                }
                self.made = None;
                self.seen = Tally::default();
                self.remove(false)
            }
            Job::Remove(made) => self.take_away(cards, made),
        }
    }

    /// One thing more of the item counted; `false`: all of it is.
    #[inline(never)]
    fn count<D: BlockDevice>(&mut self, cards: &mut Cards<'_, D>, first: bool) -> Result<bool, No> {
        if self.way.n == 0 {
            return Ok(false);
        }
        let vol = cards.vol(self.item.card)?;
        let mut n = Node::default();
        let Some(l) = self.way.next(vol, &mut n)? else {
            self.way.n -= 1;
            return Ok(true);
        };
        let mut b = [0; NAME];
        let len = utf8(&n, &mut b);
        if own(l.under, &b[..len], n.folder) {
            return Err(NEVER);
        }
        self.seen.add(&n);
        // (its name, its place, where its bytes lie and when it was changed:
        // another thing of the same size is another thing. The item itself
        // is under its ticket's seal)
        let mut e = [0; 28];
        e[..8].copy_from_slice(&n.loc.to_le_bytes());
        e[8..16].copy_from_slice(&n.size.to_le_bytes());
        e[16..20].copy_from_slice(&n.first_cluster.to_le_bytes());
        e[20..24].copy_from_slice(&when(&n).0.to_le_bytes());
        e[24..28].copy_from_slice(&(len as u32).to_le_bytes());
        let roll = self.roll.get_or_insert_with(Sha256::new);
        roll.update(&e);
        roll.update(&b[..len]);
        if n.folder {
            let going = matches!(self.change, Change::Copy | Change::Move);
            if first && going && self.item.card == self.to.0 && n.loc == self.to.1 {
                return Err(INTO_ITSELF);
            }
            self.way.push(n.loc, inside(l.under, &b[..len]), 0)?;
        }
        Ok(true)
    }

    /// The item counted: on with the change.
    fn weighed<D: BlockDevice>(
        &mut self,
        door: &Door,
        cards: &mut Cards<'_, D>,
        c: Change,
        t: &mut Tools<'_>,
    ) -> Result<(), No> {
        self.job = Job::None;
        let same = self.item.card == self.to.0;
        match c {
            Change::Weigh => Ok(()),
            Change::Delete(p) => {
                // (the asked number, for just what is there now: one thing
                // more, less or other in it and it is counted and asked again)
                let k = self.marks[Mark::Item as usize].ok_or(NOT_OURS)?;
                if !ct_eq(
                    &door.permit(self.set, &k, &self.all.bytes(&self.found))?,
                    &p,
                ) {
                    return Err(CHANGED);
                }
                self.remove(false)
            }
            _ if same && self.item.folder && self.item.loc == self.to.1 => Err(INTO_ITSELF),
            Change::Move if same => self.shift(door, cards, t),
            _ => {
                self.job = Job::Copy;
                self.way.n = 0;
                let mut n = Node::default();
                self.marked(door, cards, Mark::Item, &mut n)?;
                self.begin(cards, &n, None, t)
            }
        }
    }

    /// A move on one card: its entry alone goes, no byte of it.
    #[inline(never)]
    fn shift<D: BlockDevice>(
        &mut self,
        door: &Door,
        cards: &mut Cards<'_, D>,
        t: &mut Tools<'_>,
    ) -> Result<(), No> {
        let mut n = Node::default();
        self.marked(door, cards, Mark::Item, &mut n)?;
        if self.from == self.to.1 {
            return Err("it is there already");
        }
        let vol = cards.vol(self.item.card)?;
        let mut loc = n.loc;
        let mut name = n.name;
        let mut len = n.name_len;
        for k in 2..=TRIES {
            if barred(self.to.2, &name[..len], n.folder) {
                return Err(NEVER);
            }
            match vol.node_move(self.from, loc, self.to.1, t.scratch) {
                Ok(new) => {
                    (t.fresh)();
                    let mut now = Node::default();
                    vol.node_stat(new, &mut now).map_err(|_| DIFFERS)?;
                    let same = now.first_cluster == n.first_cluster && now.size == n.size;
                    return if same { Ok(()) } else { Err(DIFFERS) };
                }
                Err(Error::Exists) => {}
                Err(e) => return Err(words(e)),
            }
            // (taken there: numbered where it is, then moved)
            len = numbered(n.name(), n.folder, k, &mut name);
            match vol.node_rename(self.from, loc, &name[..len], t.scratch) {
                Ok(new) => loc = new,
                Err(Error::Exists) => {}
                Err(e) => return Err(words(e)),
            }
        }
        Err(TAKEN)
    }

    /// The copy of `n` begun, in `into` or, the item itself, where it was
    /// asked to go.
    #[inline(never)]
    fn begin<D: BlockDevice>(
        &mut self,
        cards: &mut Cards<'_, D>,
        n: &Node,
        into: Option<Level>,
        t: &mut Tools<'_>,
    ) -> Result<(), No> {
        let top = into.is_none();
        let dir = into.map_or(self.to.1, |l| l.to);
        let vol = cards.vol(self.to.0)?;
        if !n.folder && n.size > 0 {
            if n.size > vol.node_max_file() {
                return Err("the file is too big for that card");
            }
            self.file = *n;
            let claim = vol.node_reserve(dir, n.size, t.scratch).map_err(words)?;
            self.going = Some(Going {
                claim,
                at: 0,
                sum: [0; 2],
                back: false,
                to: dir,
                top,
            });
            return Ok(());
        }
        let loc = self.named(vol, n, dir, top, None, t)?;
        self.seen.add(n);
        if n.folder {
            let under = match into {
                None => self.item.under,
                Some(l) => {
                    let mut b = [0; NAME];
                    let len = utf8(n, &mut b);
                    inside(l.under, &b[..len])
                }
            };
            self.way.push(n.loc, under, loc)?;
        }
        Ok(())
    }

    /// `n`'s copy given its name in `dir`: a finished claim, a folder or an
    /// empty file. The item itself takes a number if its name is taken.
    #[inline(never)]
    fn named<D: BlockDevice>(
        &mut self,
        vol: &mut AnyVolume<D>,
        n: &Node,
        dir: u64,
        top: bool,
        claim: Option<&Reservation>,
        t: &mut Tools<'_>,
    ) -> Result<u64, No> {
        let hidden = n.attrs & 2 != 0;
        let stamps = (n.created, n.modified);
        let mut name = n.name;
        let mut len = n.name_len;
        for k in 2..=TRIES {
            if top && barred(self.to.2, &name[..len], n.folder) {
                return Err(NEVER);
            }
            let got = match claim {
                Some(r) => vol.node_commit(r, dir, &name[..len], hidden, stamps, t.scratch),
                None => vol.node_create(dir, &name[..len], n.folder, hidden, stamps, t.scratch),
            };
            match got {
                Ok(loc) => {
                    if top {
                        self.made = Some((loc, n.folder));
                    }
                    // the entry read back from the card, as the bytes were
                    (t.fresh)();
                    let mut now = Node::default();
                    vol.node_stat(loc, &mut now).map_err(|_| DIFFERS)?;
                    let first = claim.is_none_or(|r| r.first == now.first_cluster);
                    let size = n.folder || now.size == n.size;
                    let same = now.name() == &name[..len] && now.folder == n.folder;
                    return if first && size && same {
                        Ok(loc)
                    } else {
                        Err(DIFFERS)
                    };
                }
                Err(Error::Exists) if top => {}
                Err(e) => return Err(words(e)),
            }
            len = numbered(n.name(), n.folder, k, &mut name);
        }
        Err(TAKEN)
    }

    /// One piece of the copy.
    #[inline(never)]
    fn copy<D: BlockDevice>(
        &mut self,
        door: &Door,
        cards: &mut Cards<'_, D>,
        t: &mut Tools<'_>,
    ) -> Result<(), No> {
        if let Some(g) = self.going {
            return self.carry(cards, g, t);
        }
        if self.way.n > 0 {
            let mut n = Node::default();
            return match self.way.next(cards.vol(self.item.card)?, &mut n)? {
                None => {
                    self.way.n -= 1;
                    Ok(())
                }
                Some(l) => self.begin(cards, &n, Some(l), t),
            };
        }
        if self.seen != self.all {
            return Err(LEFT);
        }
        if self.change == Change::Copy {
            self.made = None;
            self.job = Job::None;
            return Ok(());
        }
        // (moved to the other card: the original once more, then it goes)
        let mut n = Node::default();
        self.marked(door, cards, Mark::Item, &mut n)?;
        self.job = Job::Again;
        self.seen = Tally::default();
        if n.folder {
            self.way.push(n.loc, self.item.under, 0)?;
        }
        Ok(())
    }

    /// One piece of a file: written, then read back.
    #[inline(never)]
    fn carry<D: BlockDevice>(
        &mut self,
        cards: &mut Cards<'_, D>,
        mut g: Going,
        t: &mut Tools<'_>,
    ) -> Result<(), No> {
        let size = g.claim.size;
        let want = (size - g.at).min(t.buf.len() as u64) as usize;
        let buf = &mut t.buf[..want];
        let (card, node) = if g.back {
            // (the claim read by its own hidden entry: the copy has no other
            // till it is right)
            let n = Node {
                loc: g.claim.temp,
                entry: g.claim.temp,
                first_cluster: g.claim.first,
                size,
                ..Node::default()
            };
            (self.to.0, n)
        } else {
            (self.item.card, self.file)
        };
        let got = cards
            .vol(card)?
            .node_read(&node, g.at, buf, t.scratch)
            .map_err(words)?;
        if got != want {
            return Err(if g.back { DIFFERS } else { UNREADABLE });
        }
        g.sum[usize::from(g.back)] = sum(g.sum[usize::from(g.back)], buf);
        if !g.back {
            let vol = cards.vol(self.to.0)?;
            vol.node_write(&mut g.claim, g.at, buf, t.scratch)
                .map_err(words)?;
        }
        g.at += want as u64;
        if g.at < size {
            self.going = Some(g);
            return Ok(());
        }
        if !g.back {
            (t.fresh)();
            (g.back, g.at) = (true, 0);
            self.going = Some(g);
            return Ok(());
        }
        if g.sum[0] != g.sum[1] {
            return Err(DIFFERS);
        }
        let file = self.file;
        let vol = cards.vol(self.to.0)?;
        self.named(vol, &file, g.to, g.top, Some(&g.claim), t)?;
        self.going = None;
        self.seen.add(&file);
        Ok(())
    }

    fn remove(&mut self, made: bool) -> Result<(), No> {
        self.job = Job::Remove(made);
        self.way.n = 0;
        if !made && self.item.folder {
            self.way.push(self.item.loc, self.item.under, 0)?;
        }
        Ok(())
    }

    /// One thing of a tree deleted, a folder after what was in it.
    #[inline(never)]
    fn take_away<D: BlockDevice>(
        &mut self,
        cards: &mut Cards<'_, D>,
        made: bool,
    ) -> Result<(), No> {
        let card = if made { self.to.0 } else { self.item.card };
        let vol = cards.vol(card)?;
        if made && let Some(g) = self.going.take() {
            return vol.node_abandon(&g.claim).map_err(words);
        }
        let top = if made {
            self.made
        } else {
            Some((self.item.loc, self.item.folder))
        };
        let Some((loc, folder)) = top else {
            self.job = Job::None;
            return Err(self.why);
        };
        if made && folder && self.way.n == 0 {
            self.way.push(loc, Under::Other, 0)?;
        }
        if self.way.n > 0 {
            let mut n = Node::default();
            if let Some(l) = self.way.next(vol, &mut n)? {
                let mut b = [0; NAME];
                let len = utf8(&n, &mut b);
                if own(l.under, &b[..len], n.folder) {
                    return Err(NEVER);
                }
                if n.folder {
                    return self.way.push(n.loc, inside(l.under, &b[..len]), 0);
                }
                vol.node_delete(n.loc).map_err(words)?;
                self.seen.add(&n);
                return Ok(());
            }
            let done = self.way.at[self.way.n - 1].dir;
            self.way.n -= 1;
            if self.way.n > 0 {
                self.seen.files += 1;
                return vol.node_delete(done).map_err(words);
            }
        }
        vol.node_delete(loc).map_err(words)?;
        self.made = None;
        self.job = Job::None;
        if made { Err(self.why) } else { Ok(()) }
    }
}

#[cfg(test)]
#[path = "fileedit_tests.rs"]
mod tests;
