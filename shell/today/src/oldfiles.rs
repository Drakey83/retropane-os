//! An old program's files, found before Game Mode freezes the shell
//! (ADR-0043 rule 8): the program first, then all that is in its folder, each
//! with the card's blocks it is in, as the list the kernel reads by
//! ([`rp_kernel_gamemode::files`]). The second on it is no file: a folder
//! named by the whole path the program sees itself in, from a `/`.
//!
//! Rule 0. Windows Mobile looks a file up on the card each time a program
//! opens it, a directory at a time. Here the whole folder is walked once,
//! while the file system is up, and an open is a search in memory.
//!
//! RetroPane's own files are never on it: a program among them isn't run,
//! and one in the card's own root gets no folder, as all else is in that.
//!
//! A folder past what the list or the walk holds isn't cut short in silence:
//! [`Walk::left_out`] says how many files the program won't find.

use rp_fat::{AnyVolume, Found};
use rp_hal_api::BlockDevice;
use rp_kernel_gamemode::files::{Maker, NAME_MOST};

/// The file that names the old program to run, until there is a screen to
/// choose one on: its path from the card's root, on the first line.
pub const NAMED_BY: &str = "RPSYS/OLDPROG.TXT";

/// Where a program file of ours says it is the one that runs old programs:
/// in the reserved words of the format's oldest header, which nothing reads.
pub const HOST_AT: usize = 0x28;
/// What it says there; `cargo xtask` writes it as it packages `rp-ce`.
pub const HOST_SAYS: [u8; 4] = *b"RPCE";

/// Whether `file` is the program that runs old programs. Only that one gets
/// an old program's files and a space to save in: [`NAMED_BY`] may be on the
/// card while any other game starts.
#[must_use]
pub fn is_host(file: &[u8]) -> bool {
    file.get(HOST_AT..)
        .is_some_and(|f| f.starts_with(&HOST_SAYS))
}

/// The path in [`NAMED_BY`]'s bytes, `/` between names.
pub fn named(text: &mut [u8]) -> Option<&str> {
    for b in text.iter_mut().filter(|b| **b == b'\\') {
        *b = b'/';
    }
    let line = core::str::from_utf8(text).ok()?.lines().next()?;
    Some(line.trim().trim_matches('/')).filter(|l| !l.is_empty())
}

/// Folders that are RetroPane's own.
const OURS: [&str; 2] = ["RPSYS", "RetroPane"];

/// Folders inside folders, at most.
const DEEPEST: usize = 8;

/// The bytes a file's place takes among the names.
const PLACE: usize = 9;

/// What a walk found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Walk {
    /// Files and folders on the list, the program included.
    pub listed: usize,
    /// Those that aren't: the list or the walk's memory full, a file of
    /// 4 GiB or more, or one the card couldn't show whole.
    pub left_out: usize,
    /// The list's words.
    pub words: usize,
}

/// The walk's state but for the volume.
struct Walker<'a, 'w> {
    list: Maker<'a>,
    /// Names still to go through: a mark (`F` or `D`), a file's place
    /// ([`Found::pack`]), the name, a zero.
    names: &'w mut [u8],
    path: [u8; NAME_MOST],
    /// The part of `path` that is the program's folder and its slash.
    root: usize,
    walk: Walk,
}

impl Walker<'_, '_> {
    fn file<D: BlockDevice>(&mut self, vol: &mut AnyVolume<D>, len: usize, at: &Found) -> bool {
        let Self {
            list, path, root, ..
        } = self;
        let Some(all) = path.get(..len).and_then(|p| core::str::from_utf8(p).ok()) else {
            return false;
        };
        // (sectors never written hold someone's old data: not the program's)
        if !at.written {
            return false;
        }
        let (Ok(size), Some(name)) = (u32::try_from(at.size), all.get(*root..)) else {
            return false;
        };
        let mut read = true;
        list.file(name, size, 0, &mut |run| {
            read = vol
                .runs_of(at, &mut |lba, n| {
                    run(lba, n);
                    true
                })
                .is_ok();
        })
        .is_ok()
            && read
    }

    fn count(&mut self, listed: bool) {
        if listed {
            self.walk.listed += 1;
        } else {
            self.walk.left_out += 1;
        }
    }

    /// What is in the folder `path[..len]`, its slash not included; names
    /// from `at` on are free.
    fn folder<D: BlockDevice>(
        &mut self,
        vol: &mut AnyVolume<D>,
        len: usize,
        at: usize,
        depth: usize,
        program: &str,
    ) {
        let Self { path, names, .. } = self;
        let Ok(all) = core::str::from_utf8(&path[..len]) else {
            return;
        };
        let (mut end, mut lost) = (at, 0);
        // (each folder read once, its files followed from what it said of
        // them: a search for each by its path read 75,777 blocks for an old
        // game's 829 files, longer than the run limit lets the loop go)
        let seen = vol.for_each_found(all, &mut |name, folder, found| {
            let place = if folder {
                Some([0; PLACE])
            } else {
                found.pack()
            };
            let need = 1 + PLACE + name.len() + 1;
            match (names.get_mut(end..end + need), place) {
                (Some(to), Some(place)) if core::str::from_utf8(name).is_ok() => {
                    to[0] = if folder { b'D' } else { b'F' };
                    to[1..=PLACE].copy_from_slice(&place);
                    to[1 + PLACE..need - 1].copy_from_slice(name);
                    to[need - 1] = 0;
                    end += need;
                }
                _ => lost += 1,
            }
        });
        self.walk.left_out += lost + usize::from(seen.is_err());
        let mut k = at;
        while k < end {
            let mark = self.names[k];
            let mut place = [0; PLACE];
            place.copy_from_slice(&self.names[k + 1..=k + PLACE]);
            k += PLACE;
            let n = self.names[k + 1..end]
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(0);
            let name = k + 1..k + 1 + n;
            k += n + 2;
            // (the root of the card has no name before its slash)
            let from = if len == 0 { 0 } else { len + 1 };
            let to = from + n;
            if to > self.path.len() {
                self.count(false);
                continue;
            }
            if len > 0 {
                self.path[len] = b'/';
            }
            self.path[from..to].copy_from_slice(&self.names[name]);
            if mark == b'D' {
                let made = match self.path.get(self.root..to) {
                    Some(p) => {
                        core::str::from_utf8(p).is_ok_and(|p| self.list.folder(p, 0).is_ok())
                    }
                    None => false,
                };
                self.count(made);
                if made && depth < DEEPEST {
                    self.folder(vol, to, end, depth + 1, program);
                }
            } else if !self.path[..to].eq_ignore_ascii_case(program.as_bytes()) {
                let listed = self.file(vol, to, &Found::unpack(&place));
                self.count(listed);
            }
        }
    }
}

/// The list for the program at `path` (`/` between names) on the card a
/// program sees as `card`, into `words`, `names` lent for the walk. `None`:
/// there is no such file, or its path is too long.
pub fn walk<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    card: &str,
    path: &str,
    words: &mut [u32],
    names: &mut [u8],
) -> Option<Walk> {
    let first = path.split('/').next()?;
    if OURS.iter().any(|o| o.eq_ignore_ascii_case(first)) {
        return None;
    }
    let mut own = [0; NAME_MOST];
    own.get_mut(..path.len())?.copy_from_slice(path.as_bytes());
    let folder = path.rfind('/');
    // (`/card/folder`, put together where the walk's names go after)
    let mut end = 0;
    for part in ["/", card, "/", &path[..folder.unwrap_or(0)]] {
        let to = names.get_mut(end..end + part.len())?;
        to.copy_from_slice(part.as_bytes());
        end += part.len();
    }
    let mut seen = [0; NAME_MOST];
    seen.get_mut(..end)?.copy_from_slice(&names[..end]);
    let seen = core::str::from_utf8(&seen[..end])
        .ok()?
        .trim_end_matches('/');
    let mut w = Walker {
        list: Maker::new(words).ok()?,
        names,
        path: own,
        root: folder.map_or(0, |at| at + 1),
        walk: Walk::default(),
    };
    let at = vol.found(path).ok()?;
    if !w.file(vol, path.len(), &at) {
        return None;
    }
    w.count(true);
    w.list.folder(seen, 0).ok()?;
    if let Some(folder) = folder {
        w.folder(vol, folder, 0, 0, path);
    }
    w.walk.words = w.list.done();
    Some(w.walk)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use rp_hal_api::BlockError;
    use rp_kernel_gamemode::files::List;
    use std::{format, string::String, vec::Vec};

    fn names(words: &[u32]) -> Vec<(String, u32, bool)> {
        let l = List::new(|i| words.get(i).copied()).unwrap();
        (0..l.files())
            .map(|k| {
                let f = l.file(k).unwrap();
                let mut n = [0; NAME_MOST];
                let n = l.name(&f, &mut n).unwrap().to_vec();
                (String::from_utf8(n).unwrap(), f.size, f.folder)
            })
            .collect()
    }

    struct Card(Vec<u8>);

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let src = self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let dst = self
                .0
                .get_mut(o..o + buf.len())
                .ok_or(BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 512 + n) as u8).collect()
    }

    fn card(files: &[(&str, usize)]) -> AnyVolume<Card> {
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 32 * 2048,
            sectors_per_cluster: 2,
            files: &[],
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        let mut vol = AnyVolume::mount(Card(img), start).unwrap();
        for (name, n) in files {
            vol.put(name, &data(*n), &mut [0; 4096]).unwrap();
        }
        vol
    }

    #[test]
    fn the_program_then_its_whole_folder_and_nothing_else() {
        let mut vol = card(&[
            ("private.txt", 10),
            ("Games/other/secret.dat", 700),
            ("Games/My game/data/maps/one.bsp", 5000),
            ("Games/My game/play.exe", 3000),
            ("Games/My game/data/readme first.txt", 1),
            ("Games/My game/empty.cfg", 0),
        ]);
        let mut words = [0; 1000];
        let w = walk(
            &mut vol,
            "SD Card",
            "games/my game/PLAY.EXE",
            &mut words,
            &mut [0; 512],
        )
        .unwrap();
        assert_eq!((w.listed, w.left_out), (6, 0));
        let mut got = names(&words[..w.words]);
        assert_eq!(got.remove(0), ("PLAY.EXE".into(), 3000, false));
        assert_eq!(got.remove(0), ("/SD Card/games/my game".into(), 0, true));
        got.sort();
        assert_eq!(
            got,
            [
                ("data".into(), 0, true),
                ("data/maps".into(), 0, true),
                ("data/maps/one.bsp".into(), 5000, false),
                ("data/readme first.txt".into(), 1, false),
                ("empty.cfg".into(), 0, false),
            ]
        );
        // each file's blocks hold the file
        let l = List::new(|i| words.get(i).copied()).unwrap();
        for k in 0..l.files() {
            let f = l.file(k).unwrap();
            let mut all = Vec::new();
            for b in 0..f.size.div_ceil(512) {
                let mut one = [0; 512];
                let (lba, _) = l.place(&f, b).unwrap();
                vol.device_mut().read_blocks(lba, &mut one).unwrap();
                all.extend(one);
            }
            assert_eq!(all[..f.size as usize], data(f.size as usize)[..]);
        }
    }

    /// A game's folder as big as Heretic's (829 files and folders, 28 of
    /// them folders) is listed in few reads of the card: each file looked up
    /// by its path took 75,777, and the kernel's run limit stopped the OS
    /// (2026-12-28).
    #[test]
    fn a_big_folder_is_listed_in_few_reads() {
        struct Counted(Card, usize);
        impl BlockDevice for Counted {
            fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
                self.1 += buf.len() / 512;
                self.0.read_blocks(lba, buf)
            }
            fn write_blocks(&mut self, _: u32, _: &[u8]) -> Result<(), BlockError> {
                Err(BlockError::OutOfRange)
            }
        }
        let mut files = std::vec![(String::from("g/play.exe"), 3000)];
        for k in 0..800 {
            files.push((format!("g/folder {:02}/a picture {k}.pvr", k % 28), 1500));
        }
        let files: Vec<_> = files.iter().map(|(n, s)| (n.as_str(), *s)).collect();
        let mut made = card(&files);
        let img = Card(core::mem::take(&mut made.device_mut().0));
        let start = u32::from_le_bytes(img.0[454..458].try_into().unwrap());
        let mut vol = AnyVolume::mount(Counted(img, 0), start).unwrap();
        vol.device_mut().1 = 0;
        let w = walk(
            &mut vol,
            "SD Card",
            "g/play.exe",
            &mut std::vec![0; 40_000],
            &mut [0; crate::program::SCRATCH],
        )
        .unwrap();
        assert_eq!((w.listed, w.left_out), (829, 0));
        let reads = vol.device_mut().1;
        assert!(reads < 2 * 829, "{reads} reads for 829 files and folders");
    }

    /// A real card's image, read only, its reads counted: `RP_CARD=<image>
    /// RP_OLD=<the program's path on it>`.
    #[test]
    #[ignore = "a real card's image"]
    fn a_real_programs_folder_in_few_reads() {
        use std::io::{Read, Seek, SeekFrom};
        // (what is written stays here: the image is only read)
        struct Image(
            std::fs::File,
            usize,
            usize,
            std::collections::HashMap<u32, [u8; 512]>,
        );
        impl BlockDevice for Image {
            fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
                self.1 += 1;
                self.2 += buf.len() / 512;
                self.0.seek(SeekFrom::Start(u64::from(lba) * 512)).unwrap();
                self.0.read_exact(buf).map_err(|_| BlockError::OutOfRange)?;
                for (lba, b) in (lba..).zip(buf.as_chunks_mut::<512>().0) {
                    if let Some(new) = self.3.get(&lba) {
                        b.copy_from_slice(new);
                    }
                }
                Ok(())
            }
            fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
                self.1 += 1;
                self.2 += buf.len() / 512;
                for (lba, b) in (lba..).zip(buf.as_chunks::<512>().0) {
                    self.3.insert(lba, *b);
                }
                Ok(())
            }
        }
        let of = |k| std::env::var(k).unwrap();
        let mut disk = Image(
            std::fs::File::open(of("RP_CARD")).unwrap(),
            0,
            0,
            Default::default(),
        );
        let mut head = [0; 512];
        disk.read_blocks(0, &mut head).unwrap();
        let start = u32::from_le_bytes([head[454], head[455], head[456], head[457]]);
        let mut vol = AnyVolume::mount(disk, start).unwrap();
        let mut words = std::vec![0; 493_056 / 4];
        let mut names = std::vec![0; crate::program::SCRATCH];
        vol.device_mut().1 = 0;
        vol.device_mut().2 = 0;
        let w = walk(&mut vol, "SD Card", &of("RP_OLD"), &mut words, &mut names).unwrap();
        let (reads, blocks) = (vol.device_mut().1, vol.device_mut().2);
        std::println!("{w:?}: {reads} reads, {blocks} blocks");
        // and the room for what it saves, made and then found
        for what in ["made", "found"] {
            use crate::oldsaves;
            (vol.device_mut().1, vol.device_mut().2) = (0, 0);
            let s = oldsaves::open(&mut vol, oldsaves::MIB << 20, &mut names).unwrap();
            oldsaves::begin(&mut vol, &s, "Old games/HereticGLES").unwrap();
            let (n, blocks) = (vol.device_mut().1, vol.device_mut().2);
            std::println!("its saves' room {what}: {n} commands, {blocks} blocks");
        }
        let l = List::new(|i| words.get(i).copied()).unwrap();
        let sum = (0..l.files()).map(|k| {
            let f = l.file(k).unwrap();
            let (at, n) = l.place(&f, 0).unwrap_or_default();
            (k as u64 + 1) * (u64::from(f.size) + u64::from(at) + u64::from(n))
        });
        std::println!("the list's sum {}", sum.sum::<u64>());
    }

    #[test]
    fn what_does_not_fit_is_counted_and_no_program_is_no_list() {
        let files: Vec<_> = (0..20).map(|k| (format!("g/file{k:02}"), 600)).collect();
        let files: Vec<_> = files.iter().map(|(n, s)| (n.as_str(), *s)).collect();
        let mut vol = card(&files);
        let w = walk(
            &mut vol,
            "SD Card",
            "g/file00",
            &mut [0; 100],
            &mut [0; 512],
        )
        .unwrap();
        assert!(w.listed > 3 && w.left_out > 3 && w.listed + w.left_out == 20);
        let w = walk(
            &mut vol,
            "SD Card",
            "g/file00",
            &mut [0; 1000],
            &mut [0; 40],
        )
        .unwrap();
        assert!(w.left_out > 10 && w.listed + w.left_out >= 20);
        assert!(walk(&mut vol, "SD Card", "g/none", &mut [0; 1000], &mut [0; 512]).is_none());
        assert!(walk(&mut vol, "SD Card", "g", &mut [0; 1000], &mut [0; 512]).is_none());
        // in the card's own root
        let w = walk(
            &mut card(&[("a.exe", 9), ("b/c", 9)]),
            "CF Card",
            "a.exe",
            &mut [0; 1000],
            &mut [0; 512],
        );
        assert_eq!(w.unwrap().listed, 1);
        // and among RetroPane's own files
        let mut vol = card(&[("rpsys/a.exe", 9)]);
        assert!(
            walk(
                &mut vol,
                "SD Card",
                "rpsys/a.exe",
                &mut [0; 99],
                &mut [0; 512]
            )
            .is_none()
        );
    }

    #[test]
    fn only_the_file_that_says_so_runs_old_programs() {
        let mut file = [0; 0x200];
        assert!(!is_host(&file));
        file[HOST_AT..HOST_AT + 4].copy_from_slice(&HOST_SAYS);
        assert!(is_host(&file));
        for short in 0..HOST_AT + 4 {
            assert!(!is_host(&file[..short]));
        }
        file[HOST_AT + 3] = 0;
        assert!(!is_host(&file));
    }

    #[test]
    fn a_program_is_named_by_its_path() {
        let mut t = *b"\\Old games\\Hello\\hello.exe \r\nmore";
        assert_eq!(named(&mut t), Some("Old games/Hello/hello.exe"));
        assert_eq!(named(&mut b"/a.exe".to_vec()), Some("a.exe"));
        assert_eq!(named(&mut []), None);
        assert_eq!(named(&mut b"\r\nx".to_vec()), None);
        assert_eq!(named(&mut [0xFF]), None);
    }
}
