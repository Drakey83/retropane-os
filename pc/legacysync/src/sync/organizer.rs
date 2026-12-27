//! The X51v's appointments, contacts, tasks and notes as files, so they are
//! kept the same as any other (`docs/design/pim-store.md`).
//!
//! ActiveSync put them in Outlook alone, through a format only it spoke,
//! and dropped what Outlook had no field for. Ours gives each its own
//! standard file (`.ics`, `.vcf`, Markdown), which every calendar, address
//! book and note program reads; a change from the PC is put into the record
//! that was there, so what the file can't say (a calendar's color, a note's
//! ink, an alarm's tone) stays; and the store is read and written by the
//! X51v's own code, a whole sync at once: cut off, it never happened.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use rp_app_notes::{doc, export, import};
use rp_pim::store::{self, At, Kind, MEMORY, Rec, SECTOR, Store, TEXT_MAX, tag};
use rp_pim::{date, ics, phone, repeat::Rule, todo, vcard};

use super::Sort;
use super::files::{Folder, Item, Side};

/// Minutes east of UTC this PC is at a wall time (minutes from 1970).
pub type East<'a> = &'a dyn Fn(u32) -> i32;

/// The store on the card, open.
pub struct Organizer<'a> {
    /// Where it is on a card (`None`: a copy of a running X51v's).
    dir: Option<PathBuf>,
    store: RefCell<Store<'a>>,
    east: East<'a>,
    changed: Cell<bool>,
}

/// A slot's length on the card.
const SLOT: u64 = store::SLOT_SECTORS as u64 * SECTOR as u64;

/// The store of the card at `card` opened for `f`.
///
/// # Errors
/// There is none, or it can't be read.
pub fn organizer<R>(
    card: &Path,
    east: East<'_>,
    f: impl FnOnce(&Organizer<'_>) -> R,
) -> Result<R, String> {
    let dir = card.join("RPPIM");
    let mut memory = vec![0u8; MEMORY];
    let mut s = Store::new(&mut memory);
    let e = |e: std::io::Error| format!("The X51v's organizer can't be read: {e}");
    let mut heads = [[0u8; SECTOR]; 2];
    let mut slots = Vec::new();
    for (name, head) in ["A.RPP", "B.RPP"].iter().zip(&mut heads) {
        let mut f = File::open(dir.join(name)).map_err(e)?;
        if f.metadata().map_err(e)?.len() != SLOT {
            return Err("The X51v's organizer isn't as it should be".into());
        }
        f.read_exact(head).map_err(e)?;
        slots.push(f);
    }
    let picked = store::pick([&heads[0], &heads[1]]);
    if picked.is_none() && heads.iter().flatten().any(|&b| b != 0) {
        // (an empty store is all zeros; a damaged one isn't ours to start
        // again)
        return Err("The X51v's organizer is damaged: open it on the X51v first".into());
    }
    s.load_start(picked);
    // a run of sectors at a time: a card behind a cable is slow by the read
    let mut run = vec![0u8; 64 * SECTOR];
    let mut had: Option<(u8, u32, usize)> = None;
    while let Some(at) = s.load_want() {
        let inside = had.filter(|&(slot, from, n)| {
            slot == at.slot && (from..from + n as u32).contains(&at.sector)
        });
        let from = match inside {
            Some((_, from, _)) => from,
            None if at.sector < store::SLOT_SECTORS => {
                let f = &mut slots[usize::from(at.slot)];
                let n = (store::SLOT_SECTORS - at.sector).min(64) as usize;
                f.seek(SeekFrom::Start(u64::from(at.sector) * SECTOR as u64))
                    .and_then(|_| f.read_exact(&mut run[..n * SECTOR]))
                    .map_err(e)?;
                had = Some((at.slot, at.sector, n));
                at.sector
            }
            None => {
                s.load_sector(None);
                continue;
            }
        };
        let k = (at.sector - from) as usize * SECTOR;
        s.load_sector(run[k..k + SECTOR].try_into().ok());
    }
    Ok(f(&Organizer {
        dir: Some(dir),
        store: RefCell::new(s),
        east,
        changed: Cell::new(false),
    }))
}

impl<'a> Organizer<'a> {
    /// The organizer in `store`, kept by its owner.
    #[must_use]
    pub fn of(store: Store<'a>, east: East<'a>) -> Self {
        Self {
            dir: None,
            store: RefCell::new(store),
            east,
            changed: Cell::new(false),
        }
    }

    /// Its store, as it was left.
    #[must_use]
    pub fn into_store(self) -> Store<'a> {
        self.store.into_inner()
    }

    /// One kind of it as files, each under the name kept in `names` (a file
    /// of LegacySync's own).
    #[must_use]
    pub fn view<'o>(&'o self, sort: Sort, names: &Path) -> View<'o, 'a> {
        let kept = std::fs::read_to_string(names).unwrap_or_default();
        let kept = kept.lines().filter_map(|l| {
            let (id, n) = l.split_once(' ')?;
            Some((id.parse().ok()?, n.to_string()))
        });
        View {
            o: self,
            sort,
            at: names.to_path_buf(),
            names: RefCell::new(kept.collect()),
            gone: RefCell::default(),
            fresh: RefCell::default(),
        }
    }

    /// Everything changed put on the card: the whole store into its other
    /// slot, whose header, last, makes it the truth.
    fn keep(&self) -> Result<(), String> {
        let Some(dir) = self.dir.as_ref().filter(|_| self.changed.get()) else {
            return Ok(());
        };
        let mut s = self.store.borrow_mut();
        s.move_over();
        let mut open: [Option<File>; 2] = [None, None];
        let e = |e: std::io::Error| format!("The X51v's organizer can't be written: {e}");
        let mut b = [0u8; SECTOR];
        while let Some(At { slot, sector }) = s.next_write(&mut b) {
            let f = &mut open[usize::from(slot)];
            if f.is_none() {
                let name = ["A.RPP", "B.RPP"][usize::from(slot)];
                let w = File::options().write(true).open(dir.join(name));
                *f = Some(w.map_err(e)?);
            }
            let Some(f) = f else { continue };
            if sector == 0 {
                f.sync_all().map_err(e)?;
            }
            f.seek(SeekFrom::Start(u64::from(sector) * SECTOR as u64))
                .and_then(|_| f.write_all(&b))
                .map_err(e)?;
            if sector == 0 {
                f.sync_all().map_err(e)?;
            }
            s.written(true);
        }
        if s.dirty() {
            return Err("The X51v's organizer is full".into());
        }
        self.changed.set(false);
        Ok(())
    }
}

/// One kind of the organizer's, as a folder of files.
pub struct View<'o, 'a> {
    o: &'o Organizer<'a>,
    sort: Sort,
    at: PathBuf,
    names: RefCell<BTreeMap<u32, String>>,
    /// Taken away on the PC: taken from the store at the end, once it is
    /// known whether it only changed its name.
    gone: RefCell<Vec<u32>>,
    /// New from the PC.
    fresh: RefCell<Vec<u32>>,
}

/// What a file says, ready for the store.
struct Said {
    fields: Vec<(u8, Vec<u8>)>,
    /// A step's task, by its UID.
    parent: Vec<u8>,
    /// A note's lines.
    lines: Vec<Vec<u8>>,
}

impl View<'_, '_> {
    fn kind(&self) -> Kind {
        match self.sort {
            Sort::Contacts => Kind::Contact,
            Sort::Tasks => Kind::Task,
            Sort::Notes => Kind::Note,
            _ => Kind::Appointment,
        }
    }

    fn id_of(&self, path: &str) -> Option<u32> {
        let names = self.names.borrow();
        names.iter().find(|n| n.1 == path).map(|n| *n.0)
    }

    fn file(&self, s: &Store<'_>, id: u32) -> Result<Vec<u8>, String> {
        let r = s.get(id).ok_or("it isn't on the X51v now")?;
        let mut b = Vec::new();
        let mut out = |p: &[u8]| b.extend_from_slice(p);
        match self.sort {
            Sort::Contacts => {
                vcard::write(&vcard::card_of(&r), None, vcard::Version::V3, &mut out);
            }
            Sort::Tasks => {
                let mut t = todo::Todo::new();
                todo::read_into(&r, &mut t);
                if let Some(p) = r.num(tag::PARENT).and_then(|p| s.get(p)) {
                    t.parent.push(&uid(&p));
                }
                let east = t.done.map_or(0, self.o.east);
                ics::head(&[], &mut out);
                todo::write(&t, id, 0, east, &mut out);
                ics::tail(&mut out);
            }
            Sort::Notes => {
                let stem = self.names.borrow().get(&id).cloned().unwrap_or_default();
                let stem = stem.strip_suffix(".md").unwrap_or(&stem).to_string();
                doc::for_lines(s, id, &mut |k, l| {
                    let nl: &[u8] = if k == 0 { b"" } else { b"\n" };
                    if let Some(b) = doc::ink_block(l) {
                        let to = format!("{stem}-{}.svg", b + 1).replace(' ', "%20");
                        out(nl);
                        out(format!("![Ink {}]({to})", b + 1).as_bytes());
                    } else if let Some(l) = l.strip_prefix(&[doc::CONT]) {
                        out(l);
                    } else {
                        out(nl);
                        let check = l.starts_with(b"[ ] ") || l.starts_with(b"[x] ");
                        out(if check { b"- " } else { b"" });
                        out(l);
                    }
                    true
                });
                out(b"\n");
            }
            _ => {
                let start = r.num(tag::START).unwrap_or(0);
                let rule = r.num(tag::REPEAT);
                let zone = r.text(tag::ZONE);
                let e = ics::Out {
                    id,
                    title: r.text(tag::TITLE),
                    place: r.text(tag::PLACE),
                    note: r.text(tag::NOTE),
                    start,
                    minutes: r.num(tag::MINUTES).unwrap_or(60),
                    all_day: r.num(tag::ALL_DAY) == Some(1),
                    rule: rule.and_then(|v| Rule::unpack(v, date::day_of(start))),
                    zone,
                    alarm: r.num(tag::REMIND),
                    uid: r.text(tag::UID),
                    categories: r.text(tag::CATEGORIES),
                    private: r.num(tag::PRIVATE).is_some(),
                    busy: r.num(tag::BUSY).map(|v| v.min(3) as u8),
                    keep: r.text(tag::KEEP),
                    left_out: r.text(tag::LEFT_OUT),
                };
                let zones = [zone];
                ics::head(&zones[..usize::from(!zone.is_empty())], &mut out);
                ics::event(&e, 0, &mut out);
                ics::tail(&mut out);
            }
        }
        Ok(b)
    }

    /// `b` read: one thing of this kind, or why not.
    fn said(&self, b: &[u8]) -> Result<Said, String> {
        let mut said = Said {
            fields: Vec::new(),
            parent: Vec::new(),
            lines: Vec::new(),
        };
        let own = |f: &[(u8, &[u8])]| f.iter().map(|(t, d)| (*t, d.to_vec())).collect();
        let mut n = 0;
        match self.sort {
            Sort::Contacts => {
                let home = phone::plan(*b"US").ok_or("no phone plan")?;
                let (mut card, mut s) = (vcard::Card::new(), vcard::Scratch::new());
                vcard::each(b, &mut card, |c| {
                    n += 1;
                    s.fill(c, home);
                    said.fields = own(&s.fields(c));
                    true
                });
                full_note(b, "NOTE", &mut said.fields);
            }
            Sort::Tasks => {
                // (a completion's time is in UTC: what this PC was east of
                // it then is known once it is read)
                let mut east = 0;
                todo::each(b, 0, |t| {
                    east = t.done.map_or(0, self.o.east);
                    true
                });
                todo::each(b, east, |t| {
                    n += 1;
                    said.fields = own(&todo::Fields::of(t).list(t));
                    said.parent = t.parent.get().to_vec();
                    true
                });
                full_note(b, "DESCRIPTION", &mut said.fields);
            }
            Sort::Notes => {
                n = 1;
                said.lines = lines(b)?;
            }
            _ => {
                ics::ics_each(b, |e| {
                    n += 1;
                    said.fields = event_fields(e);
                    true
                });
                full_note(b, "DESCRIPTION", &mut said.fields);
            }
        }
        match n {
            1 => Ok(said),
            0 => Err(format!("nothing of {}'s is in it", self.sort.name())),
            n => Err(format!("it holds {n}: one a file")),
        }
    }

    /// `said` put into record `id`, or a new one.
    fn put(&self, s: &mut Store<'_>, id: Option<u32>, said: &Said) -> Result<u32, String> {
        let full = |e: store::Error| match e {
            store::Error::Full => "The X51v's organizer is full".to_string(),
            e => format!("the X51v's organizer: {e:?}"),
        };
        self.o.changed.set(true);
        if self.sort == Sort::Notes {
            return put_note(s, id, &said.lines).map_err(full);
        }
        let mut f: Vec<(u8, &[u8])> = said.fields.iter().map(|(t, d)| (*t, &d[..])).collect();
        let parent = s
            .all(Kind::Task)
            .find(|r| !said.parent.is_empty() && uid(r) == said.parent)
            .map(|r| r.id)
            .filter(|&p| Some(p) != id)
            .map(u32::to_le_bytes);
        if self.sort == Sort::Tasks {
            f.push((tag::PARENT, parent.as_ref().map_or(&[], |p| &p[..])));
        }
        if let Some(id) = id {
            // (where its address is on a map goes with the old address)
            let moved = f
                .iter()
                .any(|(t, d)| *t == tag::ADDRESS && s.get(id).is_some_and(|r| r.text(*t) != *d));
            if moved {
                f.push((tag::GEO, &[]));
            }
            return s.change(id, &f).map_err(full);
        }
        // a new appointment goes in the first calendar of the X51v's own
        let cal = s
            .all(Kind::Calendar)
            .find(|c| c.text(tag::SOURCE).is_empty())
            .map(|c| c.id.to_le_bytes());
        if let (Kind::Appointment, Some(c)) = (self.kind(), &cal) {
            f.push((tag::CAL, c));
        }
        s.put(self.kind(), None, &f).map_err(full)
    }

    /// What says a record is the same thing under another name.
    fn same_thing(&self, s: &Store<'_>, id: u32) -> Vec<u8> {
        match (self.sort, s.get(id)) {
            (Sort::Calendar | Sort::Tasks, Some(r)) => uid(&r),
            (Sort::Contacts, Some(r)) if !r.text(tag::UID).is_empty() => r.text(tag::UID).into(),
            (Sort::Notes, _) => {
                let mut t = Vec::new();
                doc::for_lines(s, id, &mut |_, l| {
                    t.extend_from_slice(l);
                    t.push(b'\n');
                    true
                });
                t
            }
            _ => self.file(s, id).unwrap_or_default(),
        }
    }

    fn item(b: &[u8]) -> Item {
        Item {
            size: b.len() as u64,
            when: store::crc32(b).into(),
        }
    }

    /// Each note's ink as the pictures its file names.
    ///
    /// # Errors
    /// A note went away meanwhile.
    pub fn ink(&self) -> Vec<(String, Vec<u8>)> {
        struct Out(Vec<u8>);
        impl export::Sink for Out {
            fn put(&mut self, b: &[u8]) {
                self.0.extend_from_slice(b);
            }
        }
        let s = self.o.store.borrow();
        let mut all = Vec::new();
        for (&id, name) in &*self.names.borrow() {
            if self.sort != Sort::Notes || s.get(id).is_none() {
                continue;
            }
            let has = export::inked_blocks(&s, id);
            for b in (0..95u8).filter(|b| has >> b & 1 == 1) {
                let mut o = Out(Vec::new());
                export::svg(&s, id, b, &mut o);
                let stem = name.strip_suffix(".md").unwrap_or(name);
                all.push((format!("{stem}-{}.svg", b + 1), o.0));
            }
        }
        all
    }
}

impl Side for View<'_, '_> {
    fn list(&self) -> Result<BTreeMap<String, Item>, String> {
        let s = self.o.store.borrow();
        let online = |r: &Rec<'_>| {
            let cal = r.num(tag::CAL).and_then(|c| s.get(c));
            cal.is_some_and(|c| !c.text(tag::SOURCE).is_empty())
        };
        // (an online calendar's are its own service's to keep the same)
        let ids: Vec<u32> = s
            .all(self.kind())
            .filter(|r| self.sort != Sort::Calendar || !online(r))
            .map(|r| r.id)
            .collect();
        {
            let mut names = self.names.borrow_mut();
            names.retain(|id, _| ids.contains(id));
            let mut taken: BTreeSet<String> = names.values().map(|n| n.to_lowercase()).collect();
            for &id in &ids {
                if let (false, Some(r)) = (names.contains_key(&id), s.get(id)) {
                    let n = name_for(self.sort, &s, &r, &taken);
                    taken.insert(n.to_lowercase());
                    names.insert(id, n);
                }
            }
        }
        let names = self.names.borrow().clone();
        names
            .into_iter()
            .map(|(id, n)| Ok((n, Self::item(&self.file(&s, id)?))))
            .collect()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let id = self.id_of(path).ok_or("it isn't on the X51v now")?;
        self.file(&self.o.store.borrow(), id)
    }

    fn write(&self, path: &str, b: &[u8]) -> Result<Item, String> {
        let said = self.said(b).map_err(|e| format!("{path}: {e}"))?;
        let had = self.id_of(path);
        let id = self.put(&mut self.o.store.borrow_mut(), had, &said)?;
        if had.is_none() {
            self.names.borrow_mut().insert(id, path.into());
            self.fresh.borrow_mut().push(id);
        }
        Ok(Self::item(&self.file(&self.o.store.borrow(), id)?))
    }

    fn remove(&self, path: &str) -> Result<(), String> {
        if let Some(id) = self.id_of(path) {
            self.names.borrow_mut().remove(&id);
            self.gone.borrow_mut().push(id);
        }
        Ok(())
    }

    fn takes(&self, _: &str, b: &[u8]) -> Result<(), String> {
        self.said(b).map(|_| ())
    }

    fn same(&self, a: &[u8], b: &[u8]) -> bool {
        let key = |b: &[u8]| {
            let s = self.said(b).ok()?;
            let f = s.fields.into_iter().filter(|f| !f.1.is_empty());
            Some((f.collect::<Vec<_>>(), s.parent, s.lines))
        };
        a == b || key(a).is_some_and(|k| Some(k) == key(b))
    }

    fn merges(&self) -> bool {
        true
    }

    fn merge(&self, path: &str, was: Item, base: &[u8], theirs: &[u8]) -> Result<bool, String> {
        let Some(id) = self.id_of(path).filter(|_| Self::item(base) == was) else {
            return Ok(false);
        };
        let mine = self.file(&self.o.store.borrow(), id)?;
        let (Ok(base), Ok(mine), Ok(theirs)) =
            (self.said(base), self.said(&mine), self.said(theirs))
        else {
            return Ok(false);
        };
        let Some(both) = together(&base, &mine, &theirs) else {
            return Ok(false);
        };
        self.put(&mut self.o.store.borrow_mut(), Some(id), &both)?;
        Ok(true)
    }

    fn settle(&self) -> Result<(), String> {
        {
            let mut s = self.o.store.borrow_mut();
            let mut fresh = self.fresh.take();
            for id in self.gone.take() {
                let what = self.same_thing(&s, id);
                let new = fresh.iter().position(|&f| self.same_thing(&s, f) == what);
                if let Some(new) = new.map(|i| fresh.remove(i)) {
                    // only its name changed: the record that was there goes
                    // on, with all the file doesn't say
                    let name = self.names.borrow_mut().remove(&new).unwrap_or_default();
                    self.names.borrow_mut().insert(new, name.clone());
                    let said = self.said(&self.file(&s, new)?)?;
                    self.put(&mut s, Some(id), &said)?;
                    take(&mut s, new);
                    self.names.borrow_mut().remove(&new);
                    self.names.borrow_mut().insert(id, name);
                } else {
                    take(&mut s, id);
                }
                self.o.changed.set(true);
            }
        }
        self.o.keep()?;
        let names = self.names.borrow();
        let t: String = names.iter().map(|(id, n)| format!("{id} {n}\n")).collect();
        std::fs::write(&self.at, t).map_err(|e| format!("{}: {e}", self.at.display()))
    }
}

/// When an appointment is: one thing, whatever its parts (a start moved here
/// and a length changed there make neither's appointment).
const WHEN: [u8; 6] = [
    tag::START,
    tag::MINUTES,
    tag::ALL_DAY,
    tag::REPEAT,
    tag::ZONE,
    tag::LEFT_OUT,
];

/// The one of two that changed from `base`, or either if they say the same.
fn changed<T: PartialEq>(base: &T, mine: T, theirs: T) -> Option<T> {
    if mine == theirs || theirs == *base {
        Some(mine)
    } else if mine == *base {
        Some(theirs)
    } else {
        None
    }
}

/// Both changes to one thing, unless they are to the same part of it.
fn together(base: &Said, mine: &Said, theirs: &Said) -> Option<Said> {
    let part = |s: &Said, t: u8| -> Vec<Vec<u8>> {
        let all = s.fields.iter().filter(|f| f.0 == t && !f.1.is_empty());
        all.map(|f| f.1.clone()).collect()
    };
    let when = |s: &Said| WHEN.map(|t| part(s, t));
    let when = changed(&when(base), when(mine), when(theirs))?;
    let tags: BTreeSet<u8> = [base, mine, theirs]
        .iter()
        .flat_map(|s| s.fields.iter().map(|f| f.0))
        .collect();
    let mut fields = Vec::new();
    for t in tags {
        let v = match WHEN.iter().position(|&w| w == t) {
            Some(i) => when[i].clone(),
            None => changed(&part(base, t), part(mine, t), part(theirs, t))?,
        };
        // (a part taken away is said so: its field emptied)
        fields.extend(match v.is_empty() {
            true => vec![(t, Vec::new())],
            false => v.into_iter().map(|d| (t, d)).collect(),
        });
    }
    Some(Said {
        fields,
        parent: changed(&base.parent, mine.parent.clone(), theirs.parent.clone())?,
        lines: woven(&base.lines, &mine.lines, &theirs.lines)?,
    })
}

/// A note's lines with both changes, if they are in different places with a
/// line between them left alone.
fn woven(base: &[Vec<u8>], mine: &[Vec<u8>], theirs: &[Vec<u8>]) -> Option<Vec<Vec<u8>>> {
    if mine == theirs || theirs == base {
        return Some(mine.to_vec());
    }
    if mine == base {
        return Some(theirs.to_vec());
    }
    // what changed: from where, to where in the base, and into what
    let span = |new: &[Vec<u8>]| {
        let same = |a: &(&Vec<u8>, &Vec<u8>)| a.0 == a.1;
        let a = base.iter().zip(new).take_while(same).count();
        let (b, n) = (&base[a..], &new[a..]);
        let z = b.iter().rev().zip(n.iter().rev()).take_while(same).count();
        (a, base.len() - z, new[a..new.len() - z].to_vec())
    };
    let (mut one, mut two) = (span(mine), span(theirs));
    if two.0 < one.0 {
        std::mem::swap(&mut one, &mut two);
    }
    (one.1 < two.0).then(|| {
        [
            &base[..one.0],
            &one.2[..],
            &base[one.1..two.0],
            &two.2[..],
            &base[two.1..],
        ]
        .concat()
    })
}

/// A record, and the pages it has, taken out.
fn take(s: &mut Store<'_>, id: u32) {
    let pages: Vec<u32> = s
        .all(Kind::Ink)
        .filter(|r| r.num(tag::PARENT) == Some(id))
        .map(|r| r.id)
        .collect();
    for id in pages.into_iter().chain([id]) {
        let _ = s.remove(id);
    }
}

/// The UID a record has, or is written with (`rp_pim::ics`).
fn uid(r: &Rec<'_>) -> Vec<u8> {
    match r.text(tag::UID) {
        [] => format!("{}@retropane.local", r.id).into_bytes(),
        u => u.into(),
    }
}

fn event_fields(e: &ics::Event) -> Vec<(u8, Vec<u8>)> {
    let le = |v: u32| v.to_le_bytes().to_vec();
    let day = date::day_of(e.start);
    vec![
        (tag::TITLE, e.title.get().into()),
        (tag::PLACE, e.place.get().into()),
        (tag::NOTE, e.note.get().into()),
        (tag::START, le(e.start)),
        (tag::MINUTES, le(e.minutes.max(1))),
        (tag::ALL_DAY, if e.all_day { le(1) } else { vec![] }),
        (tag::REPEAT, e.rule.map_or(vec![], |r| le(r.pack(day)))),
        (tag::ZONE, e.zone.get().into()),
        (tag::REMIND, e.alarm.map_or(vec![], le)),
        (tag::UID, e.uid.get().into()),
        (tag::CATEGORIES, e.categories.get().into()),
        (tag::PRIVATE, if e.private { le(1) } else { vec![] }),
        (tag::BUSY, e.busy.map_or(vec![], |b| le(u32::from(b)))),
        (tag::KEEP, e.keep.get().into()),
        (tag::LEFT_OUT, e.left_out.bytes().into()),
    ]
}

/// The notes field as long as the store keeps one: the X51v's own reading
/// stops at 256 bytes, its screens' room.
fn full_note(b: &[u8], name: &str, f: &mut [(u8, Vec<u8>)]) {
    let Some(v) = property(&String::from_utf8_lossy(b), name) else {
        return;
    };
    for (_, d) in f.iter_mut().filter(|f| f.0 == tag::NOTE) {
        if v.len() > d.len() {
            let mut n = v.len().min(TEXT_MAX);
            while !v.is_char_boundary(n) {
                n -= 1;
            }
            *d = v.as_bytes()[..n].to_vec();
        }
    }
}

/// The lines of an iCalendar or vCard file, folds undone.
fn unfolded(t: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for l in t.lines() {
        match (l.strip_prefix([' ', '\t']), v.last_mut()) {
            (Some(more), Some(l)) => l.push_str(more),
            _ => v.push(l.into()),
        }
    }
    v
}

/// The first `name` of the thing itself (not of its alarm or zone), its
/// escapes undone; an old file's quoted-printable is left to the X51v's
/// own reading.
fn property(t: &str, name: &str) -> Option<String> {
    let mut inner = 0;
    for l in unfolded(t) {
        let (key, value) = l.split_once(':')?;
        let key = key.to_ascii_uppercase();
        let part = matches!(value.trim(), "VALARM" | "VTIMEZONE");
        match key.as_str() {
            "BEGIN" if part => inner += 1,
            "END" if part => inner -= 1,
            _ => {}
        }
        let mut k = key.split(';');
        if inner > 0 || k.next() != Some(name) {
            continue;
        }
        if k.any(|p| p.contains("QUOTED-PRINTABLE")) {
            return None;
        }
        let mut out = String::new();
        let mut c = value.chars();
        while let Some(x) = c.next() {
            out.push(match x {
                '\\' => match c.next()? {
                    'n' | 'N' => '\n',
                    x => x,
                },
                x => x,
            });
        }
        return Some(out);
    }
    None
}

/// A text file as a note keeps it, each byte checked by the X51v's own
/// rules (`rp_app_notes::import`).
fn lines(b: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    if b.len() > import::MAX_FILE as usize {
        return Err("it is over 256 KB".into());
    }
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let t = std::str::from_utf8(b).map_err(|_| "it isn't UTF-8 text")?;
    if t.chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("it isn't a text file".into());
    }
    let mut out = Vec::new();
    for l in t.lines() {
        let ink = l
            .strip_prefix("![Ink ")
            .and_then(|l| l.split_once("]("))
            .filter(|l| l.1.ends_with(".svg)"))
            .and_then(|l| l.0.parse::<u8>().ok())
            .filter(|n| (1..=95).contains(n));
        if let Some(n) = ink {
            let (l, n) = doc::ink_line(n - 1);
            out.push(l[..n].to_vec());
            continue;
        }
        let l = match ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] "]
            .iter()
            .find_map(|m| l.strip_prefix(m).map(|r| (m, r)))
        {
            Some((m, r)) if m.contains("[ ]") => format!("[ ] {r}"),
            Some((_, r)) => format!("[x] {r}"),
            None => l.to_string(),
        };
        // a line longer than the X51v's goes on in the next
        let (mut rest, mut first) = (&l[..], true);
        loop {
            let mut n = rest.len().min(import::LINE_MAX);
            while !rest.is_char_boundary(n) {
                n -= 1;
            }
            let mut v = if first { vec![] } else { vec![doc::CONT] };
            v.extend_from_slice(&rest.as_bytes()[..n]);
            out.push(v);
            (rest, first) = (&rest[n..], false);
            if rest.is_empty() {
                break;
            }
        }
    }
    Ok(out)
}

/// A note's lines put in its record and as many pages as they need; its ink
/// stays as it is.
fn put_note(s: &mut Store<'_>, id: Option<u32>, lines: &[Vec<u8>]) -> Result<u32, store::Error> {
    // whole lines, up to a field's room
    let mut pages: Vec<Vec<u8>> = vec![Vec::new()];
    let mut begun = false;
    for l in lines {
        let p = pages.len() - 1;
        if begun && pages[p].len() + 1 + l.len() > TEXT_MAX {
            pages.push(l.clone());
        } else {
            if begun {
                pages[p].push(b'\n');
            }
            pages[p].extend_from_slice(l);
        }
        begun = true;
    }
    let text = &pages[0][..];
    let first = lines.first().map_or(&[][..], |l| &l[..]);
    let id = match id {
        Some(id) => {
            doc::remove_pages(s, id);
            s.change(id, &[(tag::TEXT, text)])?
        }
        None => {
            let title = String::from_utf8_lossy(first);
            let title = title.trim_start_matches(['#', ' ']);
            let title: String = title.chars().take(40).collect();
            s.put(
                Kind::Note,
                None,
                &[(tag::TITLE, title.as_bytes()), (tag::TEXT, text)],
            )?
        }
    };
    for (k, p) in pages[1..].iter().enumerate() {
        let order = (k as u32 + 1) << 16;
        s.put(
            Kind::Ink,
            None,
            &[
                (tag::PARENT, &id.to_le_bytes()),
                (tag::ORDER, &order.to_le_bytes()),
                (tag::TEXT, p),
            ],
        )?;
    }
    Ok(id)
}

/// A file's name for `r`, not one of `taken` (which are all lower case).
fn name_for(sort: Sort, s: &Store<'_>, r: &Rec<'_>, taken: &BTreeSet<String>) -> String {
    let text = |t: u8| String::from_utf8_lossy(r.text(t)).into_owned();
    let (said, ext) = match sort {
        Sort::Contacts => {
            let n = format!("{} {}", text(tag::FIRST), text(tag::LAST));
            let n = if n.trim().is_empty() {
                text(tag::COMPANY)
            } else {
                n
            };
            (n, ".vcf")
        }
        Sort::Tasks => (text(tag::TITLE), ".ics"),
        Sort::Notes => {
            let mut n = text(tag::TITLE);
            if n.is_empty() {
                doc::for_lines(s, r.id, &mut |_, l| {
                    if doc::ink_block(l).is_none() {
                        n = String::from_utf8_lossy(l).into_owned();
                    }
                    n.is_empty()
                });
            }
            (n, ".md")
        }
        _ => {
            let d = date::date_of(date::day_of(r.num(tag::START).unwrap_or(0)));
            let day = format!("{:04}-{:02}-{:02}", d.year, d.month, d.day);
            (format!("{day} {}", text(tag::TITLE)), ".ics")
        }
    };
    let plain: String = said
        .chars()
        .map(|c| {
            if c.is_control() || "\\/:*?\"<>|".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let words: Vec<&str> = plain.split_whitespace().collect();
    let short: String = words.join(" ").chars().take(60).collect();
    let mut stem = short.trim_matches(['.', ' ']).to_string();
    // (Windows' own names for its devices, and an empty one)
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.to_uppercase().as_str())
        || (stem.len() == 4
            && ["COM", "LPT"]
                .iter()
                .any(|d| stem.to_uppercase().starts_with(d)));
    if stem.is_empty() || device {
        stem = format!("{} {stem}", sort.name()).trim().to_string();
    }
    (1..)
        .map(|n| match n {
            1 => format!("{stem}{ext}"),
            n => format!("{stem} {n}{ext}"),
        })
        .find(|n| !taken.contains(&n.to_lowercase()))
        .unwrap_or_default()
}

/// This PC's folder of one kind: the files of its ending alone.
pub struct Only {
    /// The folder.
    pub at: Folder,
    /// The ending (`.vcf`).
    pub end: &'static str,
}

impl Side for Only {
    fn list(&self) -> Result<BTreeMap<String, Item>, String> {
        let mut all = self.at.list()?;
        all.retain(|n, _| n.to_lowercase().ends_with(self.end));
        Ok(all)
    }
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.at.read(path)
    }
    fn write(&self, path: &str, b: &[u8]) -> Result<Item, String> {
        // (a person's picture has no place on the X51v yet: the PC's stays)
        if self.end == ".vcf"
            && let Ok(old) = self.at.read(path)
            && let Some(b) = with_photo(&old, b)
        {
            return self.at.write(path, &b);
        }
        self.at.write(path, b)
    }
    fn remove(&self, path: &str) -> Result<(), String> {
        self.at.remove(path)
    }
}

/// `new` with `old`'s picture, if only `old` has one.
fn with_photo(old: &[u8], new: &[u8]) -> Option<Vec<u8>> {
    let (old, new) = (
        std::str::from_utf8(old).ok()?,
        std::str::from_utf8(new).ok()?,
    );
    let is = |l: &str| l.to_ascii_uppercase().starts_with("PHOTO");
    if new.lines().any(is) {
        return None;
    }
    let mut photo = String::new();
    for l in old.lines() {
        if is(l) || (!photo.is_empty() && l.starts_with([' ', '\t'])) {
            photo += &format!("{l}\r\n");
        } else if !photo.is_empty() {
            break;
        }
    }
    let end = new.rfind("END:VCARD")?;
    (!photo.is_empty()).then(|| format!("{}{photo}{}", &new[..end], &new[end..]).into_bytes())
}
