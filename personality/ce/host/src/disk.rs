//! An old program's folder as it sees it: the files on the shell's list
//! ([`View`]) with what it saved since over them ([`Saves`]). Everything is
//! asked for by a path, or by a number: the list's own, then the names only
//! the space has.

use rp_kernel_gamemode::files::NAME_MOST;

use crate::saves::{How, Is, Put, Saves, Where, error};
use crate::view::{Path, View, matches, split};

/// A file opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    /// Its entry on the list, for the bytes only the card has.
    pub entry: Option<u32>,
    /// Its place among the open ones; `None`: the card's file, read only.
    pub work: Option<u32>,
    /// Its size.
    pub size: u32,
    /// It was there before.
    pub existed: bool,
}

/// What an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct About {
    /// Its bytes.
    pub size: u32,
    /// A folder, no file.
    pub folder: bool,
    /// How long its last name is.
    pub name: usize,
}

/// The files, and what is saved over them.
#[derive(Default)]
pub struct Disk(Option<Saves>);

impl Disk {
    /// With nothing saved, and no room to.
    #[must_use]
    pub const fn new() -> Self {
        Self(None)
    }

    /// The space is there, of so many units.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn space(&mut self, units: u32) {
        self.0 = Saves::new(units);
    }

    /// The open files and the space; `Err`: nothing can be written.
    ///
    /// # Errors
    /// Access denied, as on a locked card.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn saves(&mut self) -> Result<&mut Saves, u32> {
        self.0.as_mut().ok_or(error::ACCESS_DENIED)
    }

    /// What was made of `name` since the start, if anything.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn since(&self, name: &str) -> Option<Is> {
        self.0.as_ref()?.is(name)
    }

    /// The entry at `path`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn find<F: Fn(usize) -> Option<u32>>(&self, v: &View<F>, path: &Path) -> Option<u32> {
        let Some(name) = v.inside(path.bytes()) else {
            // (a folder the program's lies in, or nothing)
            return v.find(path).map(|k| k as u32);
        };
        let name = str::from_utf8(name).ok()?;
        let is = self.since(name);
        if is == Some(Is::Gone) {
            return None;
        }
        if let Some(k) = v.find(path) {
            return Some(k as u32);
        }
        is?;
        let s = self.0.as_ref()?;
        let mut news = (0..).map_while(|i| s.new_name(i));
        let i = news.position(|n| n.is_some_and(|n| n.eq_ignore_ascii_case(name)))?;
        Some((v.files() + i) as u32)
    }

    /// The first entry from `from` on that `search` asks for.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn next<F: Fn(usize) -> Option<u32>>(
        &self,
        v: &View<F>,
        search: &Path,
        from: u32,
    ) -> Option<u32> {
        let mut k = from as usize;
        let mut name = [0; NAME_MOST];
        while let Some(at) = v.next(search, k) {
            if self.since(v.name(at, &mut name)?) != Some(Is::Gone) {
                return Some(at as u32);
            }
            k = at + 1;
        }
        let (folder, pattern) = split(v.inside(search.bytes())?);
        let s = self.0.as_ref()?;
        let first = k.max(v.files()) - v.files();
        let i = (first..).map_while(|i| s.new_name(i)).position(|n| {
            n.map(|n| split(n.as_bytes()))
                .is_some_and(|(f, n)| f.eq_ignore_ascii_case(folder) && matches(pattern, n))
        })?;
        Some((v.files() + first + i) as u32)
    }

    /// What entry `k` is, its last name put in `name`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn about<F: Fn(usize) -> Option<u32>>(
        &self,
        v: &View<F>,
        k: u32,
        name: &mut [u8; NAME_MOST],
    ) -> Option<About> {
        let k = k as usize;
        let (is, len) = if let Some(f) = v.file(k) {
            let is = self.since(v.name(k, name)?);
            let own = if f.folder {
                Is::Folder
            } else {
                Is::File(f.size)
            };
            (is.unwrap_or(own), v.leaf(k, name)?.len())
        } else {
            let s = self.0.as_ref()?;
            let new = s.new_name(k.checked_sub(v.files())?)??;
            let leaf = split(new.as_bytes()).1;
            name.get_mut(..leaf.len())?.copy_from_slice(leaf);
            (s.is(new)?, leaf.len())
        };
        let (size, folder) = match is {
            Is::File(size) => (size, false),
            Is::Folder => (0, true),
            Is::Gone => return None,
        };
        Some(About {
            size,
            folder,
            name: len,
        })
    }

    /// `path` as a name from the program's folder, spelled as the list does
    /// if it is on it, and what the card has there.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn on_card<'b, F: Fn(usize) -> Option<u32>>(
        v: &View<F>,
        path: &'b Path,
        name: &'b mut [u8; NAME_MOST],
    ) -> Result<(&'b str, Option<u32>, Option<Is>), u32> {
        let rest = v.inside(path.bytes()).ok_or(error::PATH_NOT_FOUND)?;
        let Some((k, f)) = v.named(rest).and_then(|k| Some((k, v.file(k)?))) else {
            let rest = str::from_utf8(rest).map_err(|_| error::INVALID_NAME)?;
            return Ok((rest, None, None));
        };
        if f.folder {
            // (the program's own folder has no name from itself)
            let rest = str::from_utf8(rest).map_err(|_| error::INVALID_NAME)?;
            return Ok((rest, None, Some(Is::Folder)));
        }
        let name = v.name(k, name).ok_or(error::INVALID_NAME)?;
        Ok((name, Some(k as u32), Some(Is::File(f.size))))
    }

    /// Whether the folder `name` is in is there.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn parent<F: Fn(usize) -> Option<u32>>(&self, v: &View<F>, name: &str) -> Result<(), u32> {
        let folder = str::from_utf8(split(name.as_bytes()).0).unwrap_or_default();
        let there = match self.since(folder) {
            Some(is) => is == Is::Folder,
            None => v
                .named(folder.as_bytes())
                .and_then(|k| v.file(k))
                .is_some_and(|f| f.folder),
        };
        there.then_some(()).ok_or(error::PATH_NOT_FOUND)
    }

    /// Opens the file at `path`.
    ///
    /// # Errors
    /// Windows' number for what is wrong.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn open<F: Fn(usize) -> Option<u32>>(
        &mut self,
        v: &View<F>,
        path: &Path,
        how: How,
    ) -> Result<Opened, u32> {
        let mut room = [0; NAME_MOST];
        let (name, entry, card) = Self::on_card(v, path, &mut room)?;
        let since = self.since(name);
        if !how.write && since.is_none() {
            return match card {
                Some(Is::File(_)) if how.only_new => Err(error::FILE_EXISTS),
                Some(Is::File(size)) if !how.empty => Ok(Opened {
                    entry,
                    work: None,
                    size,
                    existed: true,
                }),
                None if !how.make => Err(error::FILE_NOT_FOUND),
                _ => Err(error::ACCESS_DENIED),
            };
        }
        if how.make {
            self.parent(v, name)?;
        }
        let existed = !matches!(since.or(card), None | Some(Is::Gone));
        let (work, size) = self.saves()?.open(name, card, how)?;
        Ok(Opened {
            entry,
            work: Some(work as u32),
            size,
            existed,
        })
    }

    /// Takes the file at `path` away.
    ///
    /// # Errors
    /// As [`Self::open`].
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn delete<F: Fn(usize) -> Option<u32>>(
        &mut self,
        v: &View<F>,
        path: &Path,
        table: &mut Put<'_>,
    ) -> Result<(), u32> {
        let mut room = [0; NAME_MOST];
        let (name, _, card) = Self::on_card(v, path, &mut room)?;
        self.saves()?.delete(name, card, table)
    }

    /// Makes the folder `path`.
    ///
    /// # Errors
    /// As [`Self::open`].
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn folder<F: Fn(usize) -> Option<u32>>(
        &mut self,
        v: &View<F>,
        path: &Path,
        table: &mut Put<'_>,
    ) -> Result<(), u32> {
        let mut room = [0; NAME_MOST];
        let (name, _, card) = Self::on_card(v, path, &mut room)?;
        self.parent(v, name)?;
        self.saves()?.folder(name, card, table)
    }

    /// The file at `from` is at `to` from now on; false: its pages must be
    /// written first ([`Saves::rename`]).
    ///
    /// # Errors
    /// As [`Self::open`].
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn rename<F: Fn(usize) -> Option<u32>>(
        &mut self,
        v: &View<F>,
        from: &Path,
        to: &Path,
        table: &mut Put<'_>,
    ) -> Result<bool, u32> {
        let (mut a, mut b) = ([0; NAME_MOST], [0; NAME_MOST]);
        let (from, _, from_card) = Self::on_card(v, from, &mut a)?;
        let (to, _, to_card) = Self::on_card(v, to, &mut b)?;
        self.parent(v, to)?;
        self.saves()?
            .rename((from, from_card), (to, to_card), table)
    }

    /// Where page `page` of the open file `work` is.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn page(&self, work: u32, page: u32) -> Where {
        self.0
            .as_ref()
            .map_or(Where::Zeros, |s| s.page(work as usize, page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use error::*;
    use rp_kernel_gamemode::files::Maker;
    use rp_kernel_gamemode::space::{TABLES, UNIT};

    const READ: How = How {
        write: false,
        make: false,
        only_new: false,
        empty: false,
    };
    const MAKE: How = How {
        write: true,
        make: true,
        only_new: false,
        empty: true,
    };

    fn view() -> View<impl Fn(usize) -> Option<u32>> {
        let mut room = vec![0; 500];
        let mut m = Maker::new(&mut room).unwrap();
        m.file("play.exe", 512, 0, &mut |r| r(9, 1)).unwrap();
        m.folder("/SD Card/G", 0).unwrap();
        m.folder("Data", 0).unwrap();
        m.file("Data/One.sav", 700, 0, &mut |r| r(20, 2)).unwrap();
        m.file("a.cfg", 5, 0, &mut |r| r(30, 1)).unwrap();
        let n = m.done();
        room.truncate(n);
        View::new(move |i| room.get(i).copied()).unwrap()
    }

    fn at(p: &str) -> Path {
        Path::new(std::format!(r"\sd card\g\{p}").as_bytes()).unwrap()
    }

    fn all(d: &Disk, v: &View<impl Fn(usize) -> Option<u32>>, p: &str) -> Vec<(String, u32)> {
        let (p, mut k, mut got) = (at(p), 0, vec![]);
        while let Some(i) = d.next(v, &p, k) {
            let mut n = [0; NAME_MOST];
            let a = d.about(v, i, &mut n).unwrap();
            got.push((String::from_utf8(n[..a.name].to_vec()).unwrap(), a.size));
            k = i + 1;
        }
        got
    }

    fn disk() -> Disk {
        let mut d = Disk::new();
        d.space(TABLES + 20);
        d
    }

    fn make(d: &mut Disk, v: &View<impl Fn(usize) -> Option<u32>>, p: &str, size: u32) {
        let o = d.open(v, &at(p), MAKE).unwrap();
        let (s, k) = (d.saves().unwrap(), o.work.unwrap() as usize);
        s.write(k, 0, 1, size).unwrap();
        s.keep(k, &mut |_, _| Ok(())).unwrap();
        s.close(k);
    }

    #[test]
    fn what_it_saved_is_there_and_what_it_deleted_is_not() {
        let (v, mut d) = (view(), disk());
        let put: &mut Put<'_> = &mut |_, _| Ok(());
        make(&mut d, &v, r"DATA\two.sav", 9);
        make(&mut d, &v, r"data\ONE.SAV", 4);
        let some = |n: &str, s| (String::from(n), s);
        assert_eq!(
            all(&d, &v, r"data\*.sav"),
            [some("One.sav", 4), some("two.sav", 9)]
        );
        let k = d.find(&v, &at(r"Data\TWO.sav")).unwrap();
        assert_eq!(d.about(&v, k, &mut [0; NAME_MOST]).unwrap().size, 9);
        d.delete(&v, &at(r"data\one.sav"), put).unwrap();
        assert_eq!(d.find(&v, &at(r"data\one.sav")), None);
        assert_eq!(all(&d, &v, r"data\*.*"), [some("two.sav", 9)]);
        assert_eq!(d.delete(&v, &at(r"data\one.sav"), put), Err(FILE_NOT_FOUND));
        d.folder(&v, &at("new"), put).unwrap();
        make(&mut d, &v, r"new\x", 1);
        assert_eq!(all(&d, &v, r"NEW\*"), [some("x", 1)]);
        let k = d.find(&v, &at("NEW")).unwrap();
        assert!(d.about(&v, k, &mut [0; NAME_MOST]).unwrap().folder);
        // An open one shows, kept or not.
        let o = d.open(&v, &at("open"), MAKE).unwrap();
        assert!(!o.existed && all(&d, &v, "op*").len() == 1);
    }

    /// As games clear their old saves.
    #[test]
    fn a_search_whose_finds_are_deleted_misses_none() {
        let (v, mut d) = (view(), disk());
        for i in 0..5 {
            make(&mut d, &v, &std::format!("s{i}.tmp"), 1);
        }
        let (p, mut k, mut n) = (at("s*.tmp"), 0, 0);
        while let Some(i) = d.next(&v, &p, k) {
            let mut name = [0; NAME_MOST];
            let a = d.about(&v, i, &mut name).unwrap();
            let name = str::from_utf8(&name[..a.name]).unwrap();
            d.delete(&v, &at(name), &mut |_, _| Ok(())).unwrap();
            (k, n) = (i + 1, n + 1);
        }
        assert_eq!((n, d.next(&v, &p, 0)), (5, None));
    }

    /// As a program on a card that is only read has it: the kernel says 0.
    #[test]
    fn with_no_space_given_it_goes_on_and_a_write_is_refused() {
        for units in 0..=rp_kernel_gamemode::space::TABLES {
            let mut d = Disk::new();
            d.space(units);
            assert_eq!(d.saves().err(), Some(ACCESS_DENIED), "{units}");
        }
    }

    #[test]
    fn it_writes_only_in_its_folder_and_only_with_a_space() {
        let (v, mut d) = (view(), Disk::new());
        let write = How {
            make: false,
            empty: false,
            ..MAKE
        };
        let o = d.open(&v, &at("a.cfg"), READ).unwrap();
        assert_eq!((o.entry, o.work, o.size), (Some(4), None, 5));
        for p in ["a.cfg", "new"] {
            assert_eq!(d.open(&v, &at(p), MAKE), Err(ACCESS_DENIED));
        }
        let mut d = disk();
        let out = |p: &str| Path::new(p.as_bytes()).unwrap();
        for p in [r"\Windows\x", r"\x", "x"] {
            assert_eq!(d.open(&v, &out(p), MAKE), Err(PATH_NOT_FOUND), "{p}");
        }
        // Asked for anywhere else, a new file is made in its own folder.
        for (p, own) in [(r"\SD Card\x", "x"), (r"\Mine\data\y", r"data\y")] {
            assert!(d.find(&v, &at(own)).is_none());
            assert!(d.open(&v, &out(p), MAKE).unwrap().work.is_some());
            assert!(d.find(&v, &at(own)).is_some(), "{p}");
        }
        // The folder above is one of those: it doesn't get out by `..`.
        assert!(d.open(&v, &at(r"..\up"), MAKE).unwrap().work.is_some());
        assert!(d.find(&v, &at("up")).is_some());
        let r = d.open(&v, &at(r"..\..\Windows\x"), MAKE);
        assert_eq!(r, Err(PATH_NOT_FOUND));
        assert_eq!(d.open(&v, &at(r"none\x"), MAKE), Err(PATH_NOT_FOUND));
        assert_eq!(d.open(&v, &at(r"a.cfg\x"), MAKE), Err(PATH_NOT_FOUND));
        assert_eq!(d.open(&v, &at("a:b"), MAKE), Err(INVALID_NAME));
        assert_eq!(d.open(&v, &at("data"), write), Err(ACCESS_DENIED));
        assert_eq!(d.open(&v, &at(""), write), Err(ACCESS_DENIED));
        let r = d.folder(&v, &at("data"), &mut |_, _| Ok(()));
        assert_eq!(r, Err(ALREADY_EXISTS));
        // One it only reads isn't changed by a writer: the card's as it was.
        let r = d.open(&v, &at("a.cfg"), READ).unwrap();
        let w = d.open(&v, &at("a.cfg"), write).unwrap();
        assert!(r.work.is_none() && w.existed && w.entry == Some(4));
        assert_eq!(d.page(w.work.unwrap(), 0), Where::Card(5));
    }

    #[test]
    fn a_rename_says_when_the_pages_must_come_first() {
        let (v, mut d) = (view(), disk());
        let put: &mut Put<'_> = &mut |_, _| Ok(());
        let (a, b) = (at("a.cfg"), at("b.cfg"));
        assert_eq!(d.rename(&v, &a, &b, put), Ok(false));
        make(&mut d, &v, "a.cfg", UNIT);
        assert_eq!(d.rename(&v, &a, &b, put), Ok(true));
        assert!(d.find(&v, &a).is_none() && d.find(&v, &b).is_some());
        let r = d.rename(&v, &b, &at(r"none\b"), put);
        assert_eq!(r, Err(PATH_NOT_FOUND));
    }
}
