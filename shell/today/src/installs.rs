//! What the Installer app may put on the SD card (ADR-0043 rule 11): a folder
//! for one program under `Program Files`, and new files inside it, a piece a
//! question ([`rp_app::install::Step`]).
//!
//! Rule 0. Windows Mobile's installer wrote each file under its own name
//! from the first byte and unpacked with every right there is: a card pulled
//! half way left a broken program that looked whole. Here a file has no name
//! until all of it has been read back from the card and is as it was sent;
//! an install given up takes back what it made; and what reads the installer
//! file, which anyone may have made, can reach no path but the one here.

use crate::filedoor::{CHANGED, No};
use crate::fileedit::{Question, Tools, sum};
use rp_app::install::{DONE, FOLDER, MORE, PATH, Step, THERE};
use rp_fat::node::{NAME_UNITS, Node, ROOT, Reservation, same_name, valid_name};
use rp_fat::{AnyVolume, Error};
use rp_hal_api::BlockDevice;

/// The file a program's settings are kept in (`rp-ce`'s registry).
const SAVED: &[u8] = b"registry.rp";

/// Folders in folders, at most.
const DEEP: usize = 16;

const NOTHING: No = "no install under way";
const BAD: No = "a name the card can't have";
const FULL: No = "no room on the card";
const DIFFERS: No = "the card didn't keep it";
const ORDER: No = "out of turn";
/// The owner said no.
const KEPT: No = "kept";

fn words(e: Error) -> No {
    match e {
        Error::NoRoom | Error::Fragmented => FULL,
        Error::BadName => BAD,
        Error::NotFound => CHANGED,
        _ => "the card failed",
    }
}

/// A file on its way.
#[derive(Clone, Copy)]
struct Going {
    /// Its room on the card; none for an empty one.
    claim: Option<Reservation>,
    at: u64,
    sum: u64,
    /// Read back so far, and what that adds up to.
    back: (u64, u64),
    dir: u64,
    name: ([u16; NAME_UNITS], usize),
    when: Option<rp_fat::node::Stamp>,
}

/// An install.
#[derive(Clone, Copy)]
struct Job {
    /// The card it is on.
    serial: u64,
    /// The program's folder, and whether it was made for it.
    root: u64,
    fresh: bool,
    name: ([u8; 80], usize),
    going: Option<Going>,
    undo: bool,
    /// It is there and is to go.
    gone: Option<Gone>,
}

/// A program to be taken off the card.
///
/// Rule 0. Windows Mobile ran the list its installer had left and what a
/// program made later stayed: folders of nothing but settings, for years.
/// Here a program has one folder with all that is its own, so all of it
/// goes; and the owner's word is asked by the shell, with what the shell
/// counted, never by the app that reads strangers' files.
#[derive(Clone, Copy)]
struct Gone {
    /// The folders gone down into while it is counted, and how far each is.
    way: [(u64, u64); DEEP + 1],
    deep: usize,
    said: Question,
    /// Counted: the question is up.
    asks: bool,
}

/// The install under way, if any.
pub struct Installs(Option<Job>);

/// A name as the card has it.
fn wide(name: &[u8]) -> Result<([u16; NAME_UNITS], usize), No> {
    let s = core::str::from_utf8(name).map_err(|_| BAD)?;
    let mut out = [0; NAME_UNITS];
    let mut n = 0;
    for u in s.encode_utf16() {
        *out.get_mut(n).ok_or(BAD)? = u;
        n += 1;
    }
    if valid_name(&out[..n]) {
        Ok((out, n))
    } else {
        Err(BAD)
    }
}

/// What is called `name` in folder `dir`.
fn child<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    dir: u64,
    name: &[u16],
) -> Result<Option<Node>, No> {
    let (mut cursor, mut n) = (0, Node::default());
    while vol.node_child(dir, &mut cursor, &mut n).map_err(words)? {
        if same_name(n.name(), name) {
            return Ok(Some(n));
        }
    }
    Ok(None)
}

/// The folder `name` in `dir`, made if it isn't there: where, and whether it
/// was made.
fn folder<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    dir: u64,
    name: &[u8],
    t: &mut Tools<'_>,
) -> Result<(u64, bool), No> {
    let (w, n) = wide(name)?;
    match child(vol, dir, &w[..n])? {
        Some(f) if f.folder => Ok((f.loc, false)),
        Some(_) => Err("a file is in a folder's place"),
        None => vol
            .node_create(dir, &w[..n], true, false, (t.now, t.now), t.scratch)
            .map(|loc| (loc, true))
            .map_err(words),
    }
}

/// The folders of `path` from `dir` on, each made if it isn't there.
fn folders<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    mut dir: u64,
    path: &[u8],
    t: &mut Tools<'_>,
) -> Result<u64, No> {
    if path.len() > PATH {
        return Err(BAD);
    }
    for (k, part) in path.split(|&c| c == b'/').enumerate() {
        if k == DEEP {
            return Err("too many folders in folders");
        }
        dir = folder(vol, dir, part, t)?.0;
    }
    Ok(dir)
}

impl Default for Installs {
    fn default() -> Self {
        Self::new()
    }
}

impl Installs {
    /// None under way.
    #[must_use]
    pub const fn new() -> Self {
        Self(None)
    }

    /// Whether one is under way: left so, it is to be taken back
    /// ([`Step::Undo`]) or let go.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.0.is_some()
    }

    /// Whether one left half done is being taken back.
    #[must_use]
    pub fn undoing(&self) -> bool {
        self.0.is_some_and(|j| j.undo)
    }

    /// What the owner is to be asked, once it is counted and until he says.
    #[must_use]
    pub fn question(&self) -> Option<&Question> {
        let g = self.0.as_ref()?.gone.as_ref()?;
        g.asks.then_some(&g.said)
    }

    /// The program `name` counted, asked about (`said`: his answer, once
    /// there is one) and taken away. How that stands.
    ///
    /// # Errors
    /// He keeps it, it isn't there, another card since, or the card failed.
    #[optimize(size)]
    #[inline(never)]
    pub fn remove<D: BlockDevice>(
        &mut self,
        serial: u64,
        vol: &mut AnyVolume<D>,
        name: &[u8],
        said: Option<bool>,
        t: &mut Tools<'_>,
    ) -> Result<u8, No> {
        if self.0.is_none() {
            let (w, n) = wide(name)?;
            let up = child(vol, ROOT, &wide(FOLDER.as_bytes())?.0[..FOLDER.len()])?;
            let up = up.filter(|f| f.folder).ok_or(CHANGED)?.loc;
            let it = child(vol, up, &w[..n])?.filter(|f| f.folder);
            let root = it.ok_or(CHANGED)?.loc;
            let mut kept = [0; 80];
            kept.get_mut(..name.len()).ok_or(BAD)?.copy_from_slice(name);
            let mut g = Gone {
                way: [(0, 0); DEEP + 1],
                deep: 1,
                said: Question::NONE,
                asks: false,
            };
            g.way[0].0 = root;
            g.said.name = rp_app::Text::of(name);
            (g.said.items, g.said.folders) = (1, 1);
            self.0 = Some(Job {
                serial,
                root,
                fresh: false,
                name: (kept, name.len()),
                going: None,
                undo: false,
                gone: Some(g),
            });
        }
        let j = self.0.as_mut().ok_or(NOTHING)?;
        if j.serial != serial {
            self.0 = None;
            return Err(CHANGED);
        }
        let same = &j.name.0[..j.name.1] == name;
        let Some(g) = j.gone.as_mut().filter(|_| same) else {
            return Err(ORDER);
        };
        if g.asks {
            match said {
                None => return Ok(MORE),
                Some(false) => {
                    self.0 = None;
                    return Err(KEPT);
                }
                // (from here on it is one half there: the app gone or not,
                // it goes on to its end)
                Some(true) => (g.asks, j.fresh, j.undo) = (false, true, true),
            }
        }
        if !j.undo {
            if let Err(e) = g.count(vol, t) {
                self.0 = None;
                return Err(e);
            }
            return Ok(MORE);
        }
        if !take_away(vol, j.root, t)? {
            return Ok(MORE);
        }
        self.0 = None;
        Ok(DONE)
    }

    /// The path of `program` (from the program's folder) on the card, into
    /// `out`.
    fn path_of<'o>(&self, program: &[u8], out: &'o mut [u8]) -> Option<&'o str> {
        let j = self.0.as_ref()?;
        let mut n = 0;
        for part in [
            FOLDER.as_bytes(),
            b"/",
            &j.name.0[..j.name.1],
            b"/",
            program,
        ] {
            out.get_mut(n..n + part.len())?.copy_from_slice(part);
            n += part.len();
        }
        core::str::from_utf8(&out[..n]).ok()
    }

    /// `step` done on the SD card `vol`, whose number is `serial`. What to
    /// say ([`DONE`], [`MORE`], [`THERE`]); for [`Step::Ready`], the
    /// program's whole path in `path`, empty if there is none.
    ///
    /// # Errors
    /// Another card since, a step out of turn, a bad name, no room, or the
    /// card failed. The install stays as it was: it goes on, or is undone.
    #[optimize(size)]
    #[inline(never)]
    pub fn step<'o, D: BlockDevice>(
        &mut self,
        serial: u64,
        vol: &mut AnyVolume<D>,
        step: Step<'_>,
        t: &mut Tools<'_>,
        path: &'o mut [u8],
    ) -> Result<(u8, &'o str), No> {
        if let Step::New { over, name } = step {
            return self.new_one(serial, vol, (over, name), t).map(|a| (a, ""));
        }
        if let Step::Look(name) = step {
            let up = child(vol, ROOT, &wide(FOLDER.as_bytes())?.0[..FOLDER.len()])?;
            let (w, n) = wide(name)?;
            let it = match up.filter(|f| f.folder) {
                Some(up) => child(vol, up.loc, &w[..n])?,
                None => None,
            };
            return Ok((if it.is_some() { THERE } else { DONE }, ""));
        }
        let j = self.0.as_mut().ok_or(NOTHING)?;
        if j.serial != serial {
            // (its card has gone: nothing of it is on this one)
            self.0 = None;
            return Err(CHANGED);
        }
        if (j.undo || j.gone.is_some()) && step != Step::Undo {
            return Err(ORDER);
        }
        let a = match step {
            Step::New { .. } | Step::Remove(_) | Step::Look(_) => return Err(ORDER),
            Step::Folder(p) => {
                folders(vol, j.root, p, t)?;
                DONE
            }
            Step::File { size, at, path } => {
                if j.going.is_some() {
                    return Err(ORDER);
                }
                j.going = Some(begin(vol, j.root, (size, at), path, t)?);
                DONE
            }
            Step::Data(b) => {
                let g = j.going.as_mut().ok_or(ORDER)?;
                let r = g.claim.as_mut().ok_or(ORDER)?;
                if g.back.0 > 0 || g.at + b.len() as u64 > r.size {
                    return Err(ORDER);
                }
                vol.node_write(r, g.at, b, t.scratch).map_err(words)?;
                g.at += b.len() as u64;
                g.sum = sum(g.sum, b);
                DONE
            }
            Step::End => {
                let g = j.going.as_mut().ok_or(ORDER)?;
                if end(vol, g, j.fresh, t)? {
                    j.going = None;
                    DONE
                } else {
                    MORE
                }
            }
            Step::Ready(program) => {
                if j.going.is_some() {
                    return Err(ORDER);
                }
                let said = if program.is_empty() {
                    ""
                } else {
                    let there = self.path_of(program, path).ok_or(BAD)?;
                    vol.found(there).map_err(words)?;
                    there
                };
                self.0 = None;
                return Ok((DONE, said));
            }
            Step::Undo => {
                j.undo = true;
                if let Some(r) = j.going.take().and_then(|g| g.claim) {
                    vol.node_abandon(&r).map_err(words)?;
                }
                if j.fresh && !take_away(vol, j.root, t)? {
                    MORE
                } else {
                    self.0 = None;
                    DONE
                }
            }
        };
        Ok((a, ""))
    }

    #[optimize(size)]
    #[inline(never)]
    fn new_one<D: BlockDevice>(
        &mut self,
        serial: u64,
        vol: &mut AnyVolume<D>,
        (over, name): (bool, &[u8]),
        t: &mut Tools<'_>,
    ) -> Result<u8, No> {
        if self.0.is_some_and(|j| j.serial == serial) {
            return Err(ORDER);
        }
        let mut kept = [0; 80];
        kept.get_mut(..name.len()).ok_or(BAD)?.copy_from_slice(name);
        let (w, n) = wide(name)?;
        let up = folder(vol, ROOT, FOLDER.as_bytes(), t)?.0;
        let (root, fresh) = match child(vol, up, &w[..n])? {
            Some(f) if !f.folder => return Err("a file is in a folder's place"),
            Some(_) if !over => return Ok(THERE),
            Some(f) => (f.loc, false),
            None => (folder(vol, up, name, t)?.0, true),
        };
        self.0 = Some(Job {
            serial,
            root,
            fresh,
            name: (kept, name.len()),
            going: None,
            undo: false,
            gone: None,
        });
        Ok(DONE)
    }
}

impl Gone {
    /// What is in it counted on, while the time lasts.
    #[inline(never)]
    fn count<D: BlockDevice>(
        &mut self,
        vol: &mut AnyVolume<D>,
        t: &mut Tools<'_>,
    ) -> Result<(), No> {
        let mut n = Node::default();
        while self.deep > 0 {
            let at = &mut self.way[self.deep - 1];
            if !vol.node_child(at.0, &mut at.1, &mut n).map_err(words)? {
                self.deep -= 1;
            } else if n.folder {
                self.said.folders += 1;
                *self
                    .way
                    .get_mut(self.deep)
                    .ok_or("too many folders in folders")? = (n.loc, 0);
                self.deep += 1;
            } else {
                self.said.files += 1;
                self.said.bytes = self.said.bytes.saturating_add(n.size);
            }
            if !(t.time)() {
                return Ok(());
            }
        }
        self.asks = true;
        Ok(())
    }
}

/// A file begun: its folders there, its room claimed.
#[inline(never)]
fn begin<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    root: u64,
    (size, at): (u32, [u16; 2]),
    path: &[u8],
    t: &mut Tools<'_>,
) -> Result<Going, No> {
    let (dir, name) = match path.iter().rposition(|&c| c == b'/') {
        Some(k) => (folders(vol, root, &path[..k], t)?, &path[k + 1..]),
        None => (root, path),
    };
    let name = wide(name)?;
    if child(vol, dir, &name.0[..name.1])?.is_some_and(|f| f.folder) {
        return Err("a folder is in a file's place");
    }
    let claim = if size == 0 {
        None
    } else {
        Some(
            vol.node_reserve(dir, size.into(), t.scratch)
                .map_err(words)?,
        )
    };
    Ok(Going {
        claim,
        at: 0,
        sum: 0,
        back: (0, 0),
        dir,
        name,
        when: rp_fat::node::Stamp::from_fat(at[0], at[1], None).or(t.now),
    })
}

/// A piece of the file read back; at its end, compared and named. Whether
/// that is done.
#[inline(never)]
fn end<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    g: &mut Going,
    fresh: bool,
    t: &mut Tools<'_>,
) -> Result<bool, No> {
    if let Some(r) = &g.claim {
        if g.at != r.size {
            return Err(ORDER);
        }
        if g.back.0 == 0 {
            (t.fresh)();
        }
        // (read by its own hidden entry: it has no other till it is right)
        let node = Node {
            loc: r.temp,
            entry: r.temp,
            first_cluster: r.first,
            size: r.size,
            ..Node::default()
        };
        while g.back.0 < r.size {
            let want = (r.size - g.back.0).min(t.buf.len() as u64) as usize;
            let buf = t.buf.get_mut(..want).ok_or("no room")?;
            if vol
                .node_read(&node, g.back.0, buf, t.scratch)
                .map_err(words)?
                != want
            {
                return Err(DIFFERS);
            }
            g.back = (g.back.0 + want as u64, sum(g.back.1, buf));
            if g.back.0 < r.size && !(t.time)() {
                return Ok(false);
            }
        }
        if g.back.1 != g.sum {
            return Err(DIFFERS);
        }
    }
    let name = &g.name.0[..g.name.1];
    // (one installed over: the old one goes once the new one is whole)
    if !fresh && let Some(old) = child(vol, g.dir, name)? {
        // (but what it saved, its registration too, is the owner's)
        if rp_fat::node::same_name(name, &wide(SAVED)?.0[..SAVED.len()]) {
            if let Some(r) = &g.claim {
                vol.node_abandon(r).map_err(words)?;
            }
            return Ok(true);
        }
        vol.node_delete(old.loc).map_err(words)?;
    }
    let when = (g.when, g.when);
    let made = match &g.claim {
        Some(r) => vol.node_commit(r, g.dir, name, false, when, t.scratch),
        None => vol.node_create(g.dir, name, false, false, when, t.scratch),
    };
    match made {
        Ok(_) => Ok(true),
        // (the installer names it twice: the first stays)
        Err(Error::Exists) => {
            if let Some(r) = &g.claim {
                vol.node_abandon(r).map_err(words)?;
            }
            Ok(true)
        }
        Err(e) => Err(words(e)),
    }
}

/// What is in folder `root`, and it, taken away while the time lasts.
/// Whether all of it is.
#[inline(never)]
fn take_away<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    root: u64,
    t: &mut Tools<'_>,
) -> Result<bool, No> {
    let mut n = Node::default();
    loop {
        // (down to a folder with nothing in it, or a file)
        let mut at = root;
        for deep in 0.. {
            if deep > DEEP + 1 {
                return Err("too many folders in folders");
            }
            let mut cursor = 0;
            if !vol.node_child(at, &mut cursor, &mut n).map_err(words)? {
                break;
            }
            at = n.loc;
            if !n.folder {
                break;
            }
        }
        vol.node_delete(at).map_err(words)?;
        if at == root {
            return Ok(true);
        }
        if !(t.time)() {
            return Ok(false);
        }
    }
}

#[cfg(test)]
#[path = "installs_tests.rs"]
mod tests;
