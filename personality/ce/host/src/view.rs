//! The files as an old program sees them (ADR-0043 rule 8): the paths it
//! asks for, found on the list the shell made (`rp_kernel_gamemode::files`).
//!
//! The list's first is the program, its second its folder's whole path; the
//! rest are named from that folder. Names match without regard to the
//! case of A to Z. Anything outside the folder isn't there.

use rp_kernel_gamemode::files::{File, List, NAME_MOST};

const OWN: usize = 0;
const ROOT: usize = 1;

/// A path or a name, its separators `/`.
pub struct Path([u8; NAME_MOST], usize);

impl Path {
    /// `path` with one `/` between names and none at its end; `None` if it
    /// is too long.
    #[must_use]
    pub fn new(path: &[u8]) -> Option<Self> {
        let mut p = Self([0; NAME_MOST], 0);
        for &b in path {
            let b = if b == b'\\' { b'/' } else { b };
            if b == b'/' && p.bytes().last() == Some(&b'/') {
                continue;
            }
            *p.0.get_mut(p.1)? = b;
            p.1 += 1;
        }
        if p.bytes().last() == Some(&b'/') {
            p.1 -= 1;
        }
        Some(p)
    }

    /// Its bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0[..self.1]
    }
}

/// The folder part of `path` and the name after it.
#[must_use]
pub fn split(path: &[u8]) -> (&[u8], &[u8]) {
    match path.iter().rposition(|&b| b == b'/') {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => (&[], path),
    }
}

/// Whether `name` is as `pattern` says: `*` any letters, `?` one, `*.*` all.
#[must_use]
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
    pub fn new(word: F) -> Option<Self> {
        let list = List::new(word)?;
        (!list.file(OWN)?.folder && list.file(ROOT)?.folder).then_some(Self(list))
    }

    /// Entry `k`.
    pub fn file(&self, k: usize) -> Option<File> {
        self.0.file(k)
    }

    /// Entry `k`'s name from the program's folder.
    pub fn name<'b>(&self, k: usize, out: &'b mut [u8; NAME_MOST]) -> Option<&'b str> {
        str::from_utf8(self.0.name(&self.file(k)?, out)?).ok()
    }

    /// Entries on the list.
    pub fn files(&self) -> usize {
        self.0.files()
    }

    /// Entry `k`'s last name, from the first byte of `out`.
    pub fn leaf<'b>(&self, k: usize, out: &'b mut [u8; NAME_MOST]) -> Option<&'b [u8]> {
        let f = self.file(k)?;
        let name = self.0.name(&f, out)?;
        let (all, n) = (name.len(), split(name).1.len());
        out.copy_within(all - n..all, 0);
        Some(&out[..n])
    }

    /// The program's own path.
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
    pub fn inside<'p>(&self, path: &'p [u8]) -> Option<&'p [u8]> {
        let mut own = [0; NAME_MOST];
        let root = self.0.name(&self.file(ROOT)?, &mut own)?;
        let (head, rest) = path.split_at_checked(root.len())?;
        if !head.eq_ignore_ascii_case(root) {
            return None;
        }
        match rest {
            [] => Some(rest),
            [b'/', rest @ ..] => Some(rest),
            _ => None,
        }
    }

    /// The entry of the name `rest` from the program's folder.
    pub fn named(&self, rest: &[u8]) -> Option<usize> {
        if rest.is_empty() {
            return Some(ROOT);
        }
        let mut name = [0; NAME_MOST];
        (0..self.0.files()).filter(|&k| k != ROOT).find(|&k| {
            self.file(k)
                .and_then(|f| self.0.name(&f, &mut name))
                .is_some_and(|n| n.eq_ignore_ascii_case(rest))
        })
    }

    /// The entry at `path`.
    pub fn find(&self, path: &Path) -> Option<usize> {
        self.named(self.inside(path.bytes())?)
    }

    /// The first entry from `from` on that `search` (a folder's path and a
    /// name, with or without `*` and `?`) asks for.
    pub fn next(&self, search: &Path, from: usize) -> Option<usize> {
        let (folder, pattern) = split(self.inside(search.bytes())?);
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

    #[test]
    fn a_path_is_found_whatever_its_case_and_slashes() {
        let v = view();
        let find = |p: &str| v.find(&Path::new(p.as_bytes()).unwrap());
        assert_eq!(find(r"\SD Card\Games\My game\play.exe"), Some(0));
        assert_eq!(find(r"\sd card\games\MY GAME\\DATA/two.MAP"), Some(4));
        assert_eq!(find(r"\SD Card\Games\My game\"), Some(1));
        assert_eq!(find(r"\SD Card\Games\My game\data\"), Some(2));
        for no in [
            r"\SD Card\Games\My games\play.exe",
            r"\SD Card\Games\My game\none",
            r"\SD Card\Games",
            r"\Windows\coredll.dll",
            r"\SD Card\Games\My game\/SD Card/Games/My game",
            "play.exe",
            "",
        ] {
            assert_eq!(find(no), None, "{no}");
        }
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
        assert!(all(r"\SD Card\*").is_empty());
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
