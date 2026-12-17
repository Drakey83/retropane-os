//! Two folders kept the same: one on the X51v, one on the PC.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::Both;

/// A file as one side lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// Its length.
    pub size: u64,
    /// When it changed, by that side's own clock (only ever compared with
    /// the same side's).
    pub when: u64,
}

/// One side's files, by their paths from its folder (`Trips/plan.md`, `/`
/// on both sides).
pub trait Side {
    /// Every file.
    ///
    /// # Errors
    /// The side is gone, or can't be read.
    fn list(&self) -> Result<BTreeMap<String, Item>, String>;
    /// A file's bytes.
    ///
    /// # Errors
    /// As [`Self::list`].
    fn read(&self, path: &str) -> Result<Vec<u8>, String>;
    /// A file written whole (or not at all), as it then lists.
    ///
    /// # Errors
    /// As [`Self::list`], or it is full.
    fn write(&self, path: &str, b: &[u8]) -> Result<Item, String>;
    /// A file taken away.
    ///
    /// # Errors
    /// As [`Self::list`].
    fn remove(&self, path: &str) -> Result<(), String>;
    /// Whether this side can hold such a file.
    ///
    /// # Errors
    /// It can't: why. The file is left where it is, and the rest goes on.
    fn takes(&self, _path: &str, _b: &[u8]) -> Result<(), String> {
        Ok(())
    }
    /// Whether two files say the same.
    fn same(&self, a: &[u8], b: &[u8]) -> bool {
        a == b
    }
    /// Whether it can put two changes to one thing together, and so wants
    /// what both sides last had kept.
    fn merges(&self) -> bool {
        false
    }

    /// `theirs`, changed from `base` (its own when it was `was`), put into
    /// its own, which changed too: both changes kept. `false`, and nothing
    /// done, where the two are to the same part of it.
    ///
    /// # Errors
    /// It couldn't be written.
    fn merge(&self, _path: &str, _was: Item, _base: &[u8], _theirs: &[u8]) -> Result<bool, String> {
        Ok(false)
    }

    /// Everything written is safe from here on.
    ///
    /// # Errors
    /// It isn't: none of it is to be counted as done.
    fn settle(&self) -> Result<(), String> {
        Ok(())
    }
}

/// A folder of this PC's (or of the X51v's card, in this PC).
pub struct Folder(pub PathBuf);

/// The end of a file still being written.
const PART: &str = ".legacysync-part";

/// Whether `path` is one a side may hold: no way out of its folder.
fn safe(path: &str) -> bool {
    !path.is_empty()
        && path.len() < 240
        && path.split('/').all(|p| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && !p.ends_with([' ', '.'])
                && !p.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
                && p.chars().all(|c| !c.is_control())
        })
}

impl Folder {
    fn at(&self, path: &str) -> Result<PathBuf, String> {
        if safe(path) {
            Ok(path.split('/').fold(self.0.clone(), |p, n| p.join(n)))
        } else {
            Err(format!("{path}: not a name for a file"))
        }
    }

    fn walk(&self, dir: &Path, at: &str, out: &mut BTreeMap<String, Item>) -> Result<(), String> {
        let e = |e: std::io::Error| format!("{}: {e}", dir.display());
        for f in std::fs::read_dir(dir).map_err(e)? {
            let f = f.map_err(e)?;
            let Ok(name) = f.file_name().into_string() else {
                continue;
            };
            let path = match at {
                "" => name.clone(),
                at => format!("{at}/{name}"),
            };
            // (a link is never followed: it could lead anywhere)
            let kind = f.file_type().map_err(e)?;
            let own = name.starts_with('.') || name.ends_with(PART) || desktop(&name);
            if own || !safe(&path) {
                continue;
            }
            if kind.is_dir() {
                self.walk(&f.path(), &path, out)?;
            } else if kind.is_file() {
                out.insert(path, item(&f.metadata().map_err(e)?));
            }
        }
        Ok(())
    }
}

/// Explorer's own files, nobody's.
fn desktop(name: &str) -> bool {
    ["desktop.ini", "thumbs.db"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n))
}

fn item(m: &std::fs::Metadata) -> Item {
    let when = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64);
    Item {
        size: m.len(),
        when,
    }
}

impl Side for Folder {
    fn list(&self) -> Result<BTreeMap<String, Item>, String> {
        let mut out = BTreeMap::new();
        if self.0.is_dir() {
            self.walk(&self.0, "", &mut out)?;
        }
        Ok(out)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let p = self.at(path)?;
        std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))
    }

    fn write(&self, path: &str, b: &[u8]) -> Result<Item, String> {
        let p = self.at(path)?;
        let e = |e: std::io::Error| format!("{}: {e}", p.display());
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(e)?;
        }
        // written beside, read back, then given its name: a pulled card
        // leaves the old file or the new one, never half of one
        let mut part = p.clone().into_os_string();
        part.push(PART);
        let part = PathBuf::from(part);
        std::fs::write(&part, b).map_err(e)?;
        if std::fs::read(&part).map_err(e)? != b {
            let _ = std::fs::remove_file(&part);
            return Err(format!("{}: the copy differs", p.display()));
        }
        std::fs::rename(&part, &p).map_err(e)?;
        std::fs::metadata(&p).map(|m| item(&m)).map_err(e)
    }

    fn remove(&self, path: &str) -> Result<(), String> {
        let p = self.at(path)?;
        std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))
    }
}

/// What a sync did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// New or changed on the PC.
    pub came: usize,
    /// New or changed on the X51v.
    pub went: usize,
    /// Taken away, on either side.
    pub gone: usize,
    /// Changed on both, in different parts: put together.
    pub merged: usize,
    /// Changed on both and kept twice.
    pub twice: usize,
    /// Left as they were, each with why.
    pub left: Vec<String>,
}

/// Each file as both sides were left.
type Book = BTreeMap<String, (Item, Item)>;

fn read_book(text: &str) -> Book {
    text.lines()
        .filter_map(|l| {
            let mut f = l.splitn(5, ' ');
            let mut n = || f.next()?.parse::<u64>().ok();
            let (x, p) = ((n()?, n()?), (n()?, n()?));
            let path = f.next()?.to_string();
            let it = |(size, when)| Item { size, when };
            Some((path, (it(x), it(p))))
        })
        .collect()
}

fn write_book(at: &Path, b: &Book) -> Result<(), String> {
    let mut t = String::new();
    for (path, (x, p)) in b {
        t += &format!("{} {} {} {} {path}\n", x.size, x.when, p.size, p.when);
    }
    let new = at.with_extension("new");
    std::fs::write(&new, t)
        .and_then(|()| std::fs::rename(&new, at))
        .map_err(|e| format!("{}: {e}", at.display()))
}

/// `name (X51v).ext`, and on from there while it is taken.
fn other_name(path: &str, taken: &BTreeSet<String>) -> String {
    let (dir, name) = path.rfind('/').map_or(("", path), |i| path.split_at(i + 1));
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (1..)
        .map(|n| match n {
            1 => format!("{dir}{stem} (X51v){ext}"),
            n => format!("{dir}{stem} (X51v {n}){ext}"),
        })
        .find(|n| !taken.contains(&n.to_lowercase()))
        .unwrap_or_default()
}

/// What a file needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    /// The X51v's copied here.
    Come,
    /// This PC's copied there.
    Go,
    /// Both new: the same bytes, or each kept.
    Both,
    /// Gone from the PC: taken from the X51v.
    DropX51v,
    /// Gone from the X51v: taken from the PC.
    DropPc,
}

/// What a file needs, from how it was (`was`) and is on each side. One
/// taken away on one side and changed on the other is kept: nobody loses
/// work to a delete.
fn need(was: Option<(Item, Item)>, x: Option<Item>, p: Option<Item>, whole: bool) -> Option<Need> {
    match (was, x, p) {
        (_, None, None) => None,
        (Some((wx, wp)), Some(x), Some(p)) => match (x == wx, p == wp) {
            (true, true) => None,
            (false, true) => Some(Need::Come),
            (true, false) => Some(Need::Go),
            (false, false) => Some(Need::Both),
        },
        (None, Some(_), Some(_)) => Some(Need::Both),
        (Some((wx, _)), Some(x), None) if whole && x == wx => Some(Need::DropX51v),
        (Some((_, wp)), None, Some(p)) if whole && p == wp => Some(Need::DropPc),
        (_, Some(_), None) => Some(Need::Come),
        (_, None, Some(_)) => Some(Need::Go),
    }
}

/// The X51v's folder `x` and this PC's `p` made the same. `book` is the
/// file of how they were left; what is taken away goes to `kept` first;
/// `said` is told how far it is, and says whether to go on.
///
/// # Errors
/// A side couldn't be read or written. What was done stays done and is in
/// the book, so the next sync goes on from there.
pub fn sync(
    x: &dyn Side,
    p: &dyn Side,
    book: &Path,
    kept: &Path,
    both: Both,
    said: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Report, String> {
    let mut b = read_book(&std::fs::read_to_string(book).unwrap_or_default());
    let (xs, ps) = (x.list()?, p.list()?);
    // A side with nothing where there was something is a new card or a
    // moved folder, not the owner's deletes.
    let whole = !(b.len() > 1 && (xs.is_empty() || ps.is_empty()));
    // (FAT and Windows both hold one name whatever its capitals)
    let mut taken: BTreeSet<String> = xs
        .keys()
        .chain(ps.keys())
        .map(|n| n.to_lowercase())
        .collect();
    let names: BTreeSet<&String> = b.keys().chain(xs.keys()).chain(ps.keys()).collect();
    let todo: Vec<(String, Option<Need>)> = names
        .into_iter()
        .map(|n| {
            let is = need(
                b.get(n).copied(),
                xs.get(n).copied(),
                ps.get(n).copied(),
                whole,
            );
            (n.clone(), is)
        })
        .collect();
    let all = todo.iter().filter(|t| t.1.is_some()).count();
    let mut r = Report::default();
    let mut k = 0;
    let keep = Folder(kept.to_path_buf());
    let bases = Folder(book.with_extension("was"));
    // what both sides have now, for the next change on both
    let base = |n: &str| -> Result<(), String> {
        if x.merges() {
            bases.write(n, &x.read(n)?)?;
        }
        Ok(())
    };
    let mut run = || -> Result<(), String> {
        for (n, what) in &todo {
            let Some(what) = *what else {
                if !xs.contains_key(n) && !ps.contains_key(n) {
                    b.remove(n);
                    let _ = bases.remove(n);
                } else if x.merges() && !bases.at(n)?.is_file() {
                    base(n)?;
                }
                continue;
            };
            k += 1;
            if !said(k, all) {
                return Err("stopped".into());
            }
            if let (Need::Both, Some((was, _)), Ok(old)) = (what, b.get(n), bases.read(n))
                && x.merge(n, *was, &old, &p.read(n)?)?
            {
                let bytes = x.read(n)?;
                let now = x.list()?.get(n).copied().unwrap_or(xs[n]);
                b.insert(n.clone(), (now, p.write(n, &bytes)?));
                base(n)?;
                r.merged += 1;
                continue;
            }
            let what = match (what, both) {
                (Need::Both, Both::X51v) => Need::Come,
                (Need::Both, Both::Pc) => Need::Go,
                (w, _) => w,
            };
            match what {
                Need::Come => {
                    let i = p.write(n, &x.read(n)?)?;
                    b.insert(n.clone(), (xs[n], i));
                    base(n)?;
                    r.came += 1;
                }
                Need::Go => {
                    let bytes = p.read(n)?;
                    if let Err(why) = x.takes(n, &bytes) {
                        r.left.push(format!("{n}: {why}"));
                        continue;
                    }
                    let i = x.write(n, &bytes)?;
                    b.insert(n.clone(), (i, ps[n]));
                    base(n)?;
                    r.went += 1;
                }
                Need::Both => {
                    let (xb, pb) = (x.read(n)?, p.read(n)?);
                    if let Err(why) = x.takes(n, &pb) {
                        r.left.push(format!("{n}: {why}"));
                        continue;
                    }
                    if x.same(&xb, &pb) {
                        b.insert(n.clone(), (xs[n], ps[n]));
                        base(n)?;
                        continue;
                    }
                    let other = other_name(n, &taken);
                    taken.insert(other.to_lowercase());
                    let i = (x.write(&other, &xb)?, p.write(&other, &xb)?);
                    b.insert(other.clone(), i);
                    base(&other)?;
                    let i = x.write(n, &pb)?;
                    b.insert(n.clone(), (i, ps[n]));
                    base(n)?;
                    r.twice += 1;
                }
                Need::DropX51v | Need::DropPc => {
                    let s = if what == Need::DropPc { p } else { x };
                    keep.write(n, &s.read(n)?)?;
                    s.remove(n)?;
                    b.remove(n);
                    let _ = bases.remove(n);
                    r.gone += 1;
                }
            }
        }
        Ok(())
    };
    let done = run();
    x.settle().and_then(|()| p.settle())?;
    write_book(book, &b)?;
    done.map(|()| r)
}
