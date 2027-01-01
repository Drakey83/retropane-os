//! The files as an old program sees them (ADR-0043 rule 8): the paths it
//! asks for, found on the list the shell made (`rp_kernel_gamemode::files`).
//!
//! The list's first is the program, its second its folder's whole path; the
//! rest are named from that folder. Names match without regard to the
//! case of A to Z. The folders the program's lies in are there, each with
//! the next one in it, by numbers of their own: a program asks for its
//! folder by name before it goes into it (Spear of Destiny, 2026-12-29).
//! Anything else outside isn't there.

use rp_kernel_gamemode::files::{File, List, NAME_MOST};

const OWN: usize = 0;
const ROOT: usize = 1;
/// The first of the folders outside: past any entry, and any new file's
/// (`disk`).
const OUTSIDE: usize = 0x4000_0000;

/// A path or a name, its separators `/`.
pub struct Path([u8; NAME_MOST], usize);

impl Path {
    /// `path` with one `/` between names and none at its end, `.` left out
    /// and `..` the folder before it (never above the first); `None` if it
    /// is too long.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn new(path: &[u8]) -> Option<Self> {
        let mut p = Self([0; NAME_MOST], 0);
        for &b in path {
            let b = if b == b'\\' { b'/' } else { b };
            if b == b'/' {
                p.step();
                if p.bytes().last() == Some(&b'/') {
                    continue;
                }
            }
            *p.0.get_mut(p.1)? = b;
            p.1 += 1;
        }
        p.step();
        if p.bytes().last() == Some(&b'/') {
            p.1 -= 1;
        }
        Some(p)
    }

    /// Its last name taken away if it is `.`, and the one before it too if
    /// it is `..`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn step(&mut self) {
        let from = split(self.bytes()).1.len();
        let dots = match split(self.bytes()).1 {
            b"." => 1,
            b".." => 2,
            _ => return,
        };
        self.1 -= from;
        if dots == 2 && self.1 > 1 {
            let folder = &self.0[..self.1 - 1];
            self.1 = folder.iter().rposition(|&b| b == b'/').map_or(0, |k| k + 1);
        }
    }

    /// Its bytes.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn bytes(&self) -> &[u8] {
        &self.0[..self.1]
    }
}

/// The folder part of `path` and the name after it.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn split(path: &[u8]) -> (&[u8], &[u8]) {
    match path.iter().rposition(|&b| b == b'/') {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => (&[], path),
    }
}

/// Whether `name` is as `pattern` says: `*` any letters, `?` one, `*.*` all.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn matches(pattern: &[u8], name: &[u8]) -> bool {
    if pattern == b"*.*" {
        return true;
    }
    let (mut p, mut n) = (0, 0);
    // (where to go on from when what follows the last `*` didn't match)
    let mut back: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some(b'*') => {
                back = Some((p + 1, n));
                p += 1;
            }
            Some(&c) if c == b'?' || c.eq_ignore_ascii_case(&name[n]) => {
                p += 1;
                n += 1;
            }
            _ => {
                let Some((after, from)) = back else {
                    return false;
                };
                back = Some((after, from + 1));
                (p, n) = (after, from + 1);
            }
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

/// The view of one list.
pub struct View<F>(List<F>);

impl<F: Fn(usize) -> Option<u32>> View<F> {
    /// Of the list `word` gives; `None` if it is none of a program.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn new(word: F) -> Option<Self> {
        let list = List::new(word)?;
        (!list.file(OWN)?.folder && list.file(ROOT)?.folder).then_some(Self(list))
    }

    /// Entry `k`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn file(&self, k: usize) -> Option<File> {
        self.0.file(k).or_else(|| {
            let mut root = [0; NAME_MOST];
            self.above(k, &mut root)?;
            self.0.file(ROOT)
        })
    }

    /// Entry `k` from [`OUTSIDE`] on: the path of a folder the program's
    /// lies in, the outermost first, itself the last.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn above<'b>(&self, k: usize, out: &'b mut [u8; NAME_MOST]) -> Option<&'b [u8]> {
        let which = k.checked_sub(OUTSIDE)?;
        let root = self.0.name(&self.0.file(ROOT)?, out)?;
        let ends = (1..=root.len()).filter(|&n| matches!(root.get(n), None | Some(b'/')));
        let end = ends.clone().nth(which)?;
        Some(&root[..end])
    }

    /// The first folder from entry `from` on, of those above, that is as
    /// `fits` says.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn outside(&self, from: usize, fits: impl Fn(&[u8]) -> bool) -> Option<usize> {
        let mut path = [0; NAME_MOST];
        for k in from.max(OUTSIDE).. {
            if fits(self.above(k, &mut path)?) {
                return Some(k);
            }
        }
        None
    }

    /// Entry `k`'s name from the program's folder.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn name<'b>(&self, k: usize, out: &'b mut [u8; NAME_MOST]) -> Option<&'b str> {
        str::from_utf8(self.0.name(&self.file(k)?, out)?).ok()
    }

    /// Entries on the list.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn files(&self) -> usize {
        self.0.files()
    }

    /// Entry `k`'s last name, from the first byte of `out`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn leaf<'b>(&self, k: usize, out: &'b mut [u8; NAME_MOST]) -> Option<&'b [u8]> {
        let name = match self.0.file(k) {
            Some(f) => self.0.name(&f, out)?,
            None => self.above(k, out)?,
        };
        let (all, n) = (name.len(), split(name).1.len());
        out.copy_within(all - n..all, 0);
        Some(&out[..n])
    }

    /// The program's own path.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn own_path<'b>(&self, out: &'b mut [u8; NAME_MOST]) -> Option<&'b [u8]> {
        let mut name = [0; NAME_MOST];
        let root = self.0.name(&self.file(ROOT)?, out)?.len();
        let own = self.0.name(&self.file(OWN)?, &mut name)?;
        *out.get_mut(root)? = b'/';
        let end = root + 1 + own.len();
        out.get_mut(root + 1..end)?.copy_from_slice(own);
        Some(&out[..end])
    }

    /// `path` from the program's folder: empty for the folder itself.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn inside<'p>(&self, path: &'p [u8]) -> Option<&'p [u8]> {
        let mut own = [0; NAME_MOST];
        let root = self.0.name(&self.file(ROOT)?, &mut own)?;
        if let Some((head, rest)) = path.split_at_checked(root.len())
            && head.eq_ignore_ascii_case(root)
        {
            match rest {
                [] => return Some(rest),
                [b'/', rest @ ..] => return Some(rest),
                _ => {}
            }
        }
        self.installed(path, root)
    }

    /// `path`, in a folder the program thinks is there, from its own: many
    /// have the place their installer put them written in them
    /// (`\Heretic\heretic.wad`), and here a program is wherever its folder
    /// was copied to. The longest end of it that is on the list; none: the
    /// longest whose folder is, where a new file would go. The system's own
    /// folder, a folder the program's lies in and a look through one stay
    /// what they are.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn installed<'p>(&self, path: &'p [u8], root: &[u8]) -> Option<&'p [u8]> {
        let (folder, name) = split(path);
        let above = |p: &[u8]| {
            root.split_at_checked(p.len())
                .is_some_and(|(r, n)| r.eq_ignore_ascii_case(p) && n.starts_with(b"/"))
        };
        let look = name.iter().any(|c| matches!(c, b'*' | b'?'));
        if above(path) || look && above(folder) {
            return None;
        }
        let mut rest = path.strip_prefix(b"/")?;
        // (what its installer put in the system's folder or among the
        // documents lies in the program's own, by its whole path)
        if rest.contains(&b'/') && self.named(rest).is_some() {
            return Some(rest);
        }
        let mut place = None;
        while let Some(i) = rest.iter().position(|&c| c == b'/') {
            if place.is_none() && rest[..i].eq_ignore_ascii_case(b"windows") {
                return None;
            }
            rest = &rest[i + 1..];
            if self.named(rest).is_some() {
                return Some(rest);
            }
            let there = self.named(split(rest).0).and_then(|k| self.file(k));
            if place.is_none() && there.is_some_and(|f| f.folder) {
                place = Some(rest);
            }
        }
        place
    }

    /// The entry of the name `rest` from the program's folder.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn named(&self, rest: &[u8]) -> Option<usize> {
        if rest.is_empty() {
            return Some(ROOT);
        }
        let mut name = [0; NAME_MOST];
        let (mark, mut from) = (rp_kernel_gamemode::files::mark_of(rest), 0);
        while let Some(k) = self.0.marked(mark, from) {
            let n = self.0.file(k).and_then(|f| self.0.name(&f, &mut name));
            if k != ROOT && n.is_some_and(|n| n.eq_ignore_ascii_case(rest)) {
                return Some(k);
            }
            from = k + 1;
        }
        None
    }

    /// The entry at `path`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn find(&self, path: &Path) -> Option<usize> {
        match self.inside(path.bytes()) {
            Some(rest) => self.named(rest),
            None => self.outside(0, |p| p.eq_ignore_ascii_case(path.bytes())),
        }
    }

    /// The first entry from `from` on that `search` (a folder's path and a
    /// name, with or without `*` and `?`) asks for.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn next(&self, search: &Path, from: usize) -> Option<usize> {
        let Some(rest) = self.inside(search.bytes()).filter(|r| !r.is_empty()) else {
            let (folder, pattern) = split(search.bytes());
            return self.outside(from, |p| {
                let (f, n) = split(p);
                f.eq_ignore_ascii_case(folder) && matches(pattern, n)
            });
        };
        let (folder, pattern) = split(rest);
        let mut name = [0; NAME_MOST];
        (from..self.0.files()).filter(|&k| k != ROOT).find(|&k| {
            self.file(k)
                .and_then(|f| self.0.name(&f, &mut name))
                .map(split)
                .is_some_and(|(f, n)| f.eq_ignore_ascii_case(folder) && matches(pattern, n))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_kernel_gamemode::files::Maker;

    fn view() -> View<impl Fn(usize) -> Option<u32>> {
        let mut room = vec![0; 500];
        let mut m = Maker::new(&mut room).unwrap();
        m.file("play.exe", 512, 0, &mut |r| r(9, 1)).unwrap();
        m.folder("/SD Card/Games/My game", 0).unwrap();
        m.folder("data", 0).unwrap();
        for name in ["data/one.map", "data/Two.map", "data/notes", "a.cfg"] {
            m.file(name, 0, 0, &mut |_| {}).unwrap();
        }
        let n = m.done();
        room.truncate(n);
        View::new(move |i| room.get(i).copied()).unwrap()
    }

    /// What an installer puts in the system's folder or among the documents
    /// is kept in the program's own, under its whole path.
    #[test]
    fn what_an_installer_put_elsewhere_is_found_in_the_program_s_folder() {
        let mut room = vec![0; 500];
        let mut m = Maker::new(&mut room).unwrap();
        m.file("Tank.exe", 512, 0, &mut |r| r(9, 1)).unwrap();
        m.folder("/SD Card/Program Files/Tank", 0).unwrap();
        for folder in ["Windows", "My Documents", "My Documents/Tank"] {
            m.folder(folder, 0).unwrap();
        }
        for name in ["Windows/tank.dll", "My Documents/Tank/maps.dat"] {
            m.file(name, 0, 0, &mut |_| {}).unwrap();
        }
        let n = m.done();
        room.truncate(n);
        let v = View::new(move |i| room.get(i).copied()).unwrap();
        let find = |p: &str| v.find(&Path::new(p.as_bytes()).unwrap());
        assert_eq!(find(r"\Windows\TANK.dll"), Some(5));
        assert_eq!(find(r"\My Documents\Tank\maps.dat"), Some(6));
        assert_eq!(find(r"\Program Files\Tank\Tank.exe"), Some(0));
        assert_eq!(find(r"\Windows\coredll.dll"), None);
    }

    #[test]
    fn a_path_is_found_whatever_its_case_and_slashes() {
        let v = view();
        let find = |p: &str| v.find(&Path::new(p.as_bytes()).unwrap());
        assert_eq!(find(r"\SD Card\Games\My game\play.exe"), Some(0));
        assert_eq!(find(r"\sd card\games\MY GAME\\DATA/two.MAP"), Some(4));
        assert_eq!(find(r"\SD Card\Games\My game\"), Some(1));
        assert_eq!(find(r"\SD Card\Games\My game\data\"), Some(2));
        // by way of the folder before, as Warcraft II asks for its pictures
        assert_eq!(find(r"\SD Card\Games\My game\data/../play.exe"), Some(0));
        assert_eq!(find(r"\SD Card\Games\My game\.\none\..\data\."), Some(2));
        assert_eq!(find(r"\SD Card\Games\My game\data\..\..\.."), Some(OUTSIDE));
        assert_eq!(find(r"\..\..\SD Card"), Some(OUTSIDE));
        assert_eq!(find(r"\SD Card\Games\My game\data\..."), None);
        // where its installer would have put it
        assert_eq!(find(r"\My Game\play.exe"), Some(0));
        assert_eq!(find(r"\Program Files\It\data\ONE.map"), Some(3));
        let place = |p: &str| {
            let p = Path::new(p.as_bytes()).unwrap();
            v.inside(p.bytes())
                .map(|r| String::from_utf8(r.to_vec()).unwrap())
        };
        assert_eq!(place(r"\Mine\data\new.sav").unwrap(), "data/new.sav");
        assert_eq!(place(r"\Mine\none\new.sav").unwrap(), "new.sav");
        assert_eq!(place(r"\SD Card\new.sav").unwrap(), "new.sav");
        for no in [
            r"\Windows\a.cfg",
            r"\a.cfg",
            r"\SD Card\Games",
            r"\SD Card\*",
            r"\*",
        ] {
            assert_eq!(place(no), None, "{no}");
        }
        for no in [
            r"\SD Card\Games\My game\none",
            r"\SD",
            r"\Windows\coredll.dll",
            r"\SD Card\Games\My game\/SD Card/Games/My game",
            "play.exe",
            "",
        ] {
            assert_eq!(find(no), None, "{no}");
        }
        assert_eq!(find(r"\SD Card"), Some(OUTSIDE));
        assert_eq!(find(r"\sd card\Games\"), Some(OUTSIDE + 1));
        assert!(v.file(OUTSIDE + 1).unwrap().folder && v.file(OUTSIDE + 3).is_none());
        assert!(Path::new(&[b'a'; 261]).is_none());
        let mut out = [0; NAME_MOST];
        assert_eq!(
            v.own_path(&mut out).unwrap(),
            b"/SD Card/Games/My game/play.exe"
        );
    }

    #[test]
    fn a_search_gives_each_of_a_folder_once() {
        let v = view();
        let all = |p: &str| {
            let p = Path::new(p.as_bytes()).unwrap();
            let (mut k, mut got) = (0, vec![]);
            while let Some(at) = v.next(&p, k) {
                let mut n = [0; NAME_MOST];
                let len = v.leaf(at, &mut n).unwrap().len();
                got.push(String::from_utf8(n[..len].to_vec()).unwrap());
                k = at + 1;
            }
            got
        };
        assert_eq!(
            all(r"\SD Card\Games\My game\*"),
            ["play.exe", "data", "a.cfg"]
        );
        assert_eq!(
            all(r"\SD Card\Games\My game\DATA\*.map"),
            ["one.map", "Two.map"]
        );
        assert_eq!(all(r"\SD Card\Games\My game\data\*.*").len(), 3);
        assert_eq!(all(r"\SD Card\Games\My game\data\t?o.map"), ["Two.map"]);
        assert_eq!(all(r"\SD Card\Games\My game\a.cfg"), ["a.cfg"]);
        // the folder itself, asked for by its name, and those it is in
        assert_eq!(all(r"\SD Card\Games\My game"), ["My game"]);
        assert_eq!(all(r"\Mine\data\*.map"), ["one.map", "Two.map"]);
        assert_eq!(all(r"\SD Card\*"), ["Games"]);
        assert_eq!(all(r"\*"), ["SD Card"]);
        assert!(all(r"\Windows\*").is_empty());
        assert!(matches(b"*a*b", b"xaabab") && !matches(b"*a*b", b"xaaba"));
        assert!(matches(b"", b"") && !matches(b"", b"a") && !matches(b"a?", b"a"));
    }

    #[test]
    fn a_list_of_no_program_is_no_view() {
        assert!(View::new(|_| None).is_none());
        let mut room = [0; 40];
        let mut m = Maker::new(&mut room).unwrap();
        m.folder("x", 0).unwrap();
        let _ = m.done();
        assert!(View::new(|i| room.get(i).copied()).is_none());
    }
}
