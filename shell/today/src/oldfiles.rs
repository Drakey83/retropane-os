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
use rp_hal_api::{BlockDevice, BlockError};
use rp_kernel_gamemode::files::{FPS_AT_LEFT, Maker, NAME_MOST, SHOW_FPS};

/// The file that names the old program a test image starts by itself: its
/// path from the card's root, on the first line. A second line `fps` shows
/// the frame counter over every old program, however it was started, until
/// the settings have a switch for it (R1443).
pub const NAMED_BY: &str = "RPSYS/OLDPROG.TXT";

/// [`named`]: the program is on the CF card, to be started as the Games page
/// starts one: by its number in the cards' list (a line `cf`; a test's).
pub const AS_ON_CF: u32 = 1 << 31;
/// The same for one on the SD card (a line `sd`). With neither, the program
/// runs in the first port's file, whatever that holds.
pub const AS_ON_SD: u32 = 1 << 30;

/// Where a program file of ours says it is the one that runs old programs:
/// in the reserved words of the format's oldest header, which nothing reads.
pub const HOST_AT: usize = 0x28;
/// What it says there; `cargo xtask` writes it as it packages `rp-ce`.
pub const HOST_SAYS: [u8; 4] = *b"RPCE";

/// What to say of an old program that ended with `code`, if anything: the
/// runner's own codes (`rp-ce`: it couldn't be loaded, or called what isn't
/// here), or a C++ error nothing in it caught; or any code, 0 too, from one
/// that was gone `at_once` (AppZone, and Half-Life beside another build's
/// engine, 2026-12-30: the screen went dark and came back without a word).
#[must_use]
pub const fn why(code: u32, program: bool, at_once: bool) -> Option<&'static str> {
    match code {
        0xCE00_0001..=0xCE00_0004 if program => Some("This program can't run on RetroPane yet"),
        0xCE00_0001..=0xCE00_0004 => Some("This game can't run on RetroPane yet"),
        // (the last: how a game of our own says it broke)
        0xCE00_00EE | 0xE06D_7363 | 0xDEAD_0001 if program => {
            Some("This program stopped by itself")
        }
        0xCE00_00EE | 0xE06D_7363 | 0xDEAD_0001 => Some("This game stopped by itself"),
        _ if at_once && program => Some("This program closed as it opened"),
        _ if at_once => Some("This game closed as it opened"),
        _ => None,
    }
}

/// Whether `file` is the program that runs old programs. Only that one gets
/// an old program's files and a space to save in: [`NAMED_BY`] may be on the
/// card while any other game starts.
#[must_use]
pub fn is_host(file: &[u8]) -> bool {
    file.get(HOST_AT..)
        .is_some_and(|f| f.starts_with(&HOST_SAYS))
}

/// The path in [`NAMED_BY`]'s bytes, `/` between names, and what is wanted
/// of the run: a second line `fps` shows the frame counter. An empty first
/// line names none, and what is wanted holds for the page's games: it was
/// thrown away with the path until 2026-12-30, so no game started from the
/// Games page ever showed its counter.
pub fn named(text: &mut [u8]) -> Option<(&str, u32)> {
    for b in text.iter_mut().filter(|b| **b == b'\\') {
        *b = b'/';
    }
    let mut lines = core::str::from_utf8(text).ok()?.lines().map(str::trim);
    let path = lines.next()?.trim_matches('/');
    let wants = lines.fold(0, |w, l| match l {
        "fps" | "FPS" => w | SHOW_FPS,
        // (at the left: a test's)
        "left" => w | FPS_AT_LEFT,
        "cf" => w | AS_ON_CF,
        "sd" => w | AS_ON_SD,
        _ => w,
    });
    (!path.is_empty() || wants != 0).then_some((path, wants))
}

/// The memory the program whose file begins with `head` takes for itself,
/// as its file says; 0 if it isn't a program (the runner says so then).
#[must_use]
#[inline(never)]
pub fn takes(head: &[u8]) -> u32 {
    rp_kernel_pe::Image::parse(head).map_or(0, |i| i.pages().saturating_mul(4096))
}

/// The memory a library at `at` takes loaded: what its header says, one
/// block read; twice its file where that can't be had. Twice was the guess
/// for all until 2026-12-29: Quake 3's largest take 8 and 5 times theirs,
/// and it ended for want of a page as it loaded the last.
fn in_memory<D: BlockDevice>(vol: &mut AnyVolume<D>, at: &Found) -> u32 {
    let mut first = None;
    let _ = vol.runs_of(at, &mut |lba, _| {
        first = Some(lba);
        false
    });
    let mut head = [0; 512];
    let said = first
        .filter(|_| at.written && at.size >= 512)
        .and_then(|lba| vol.device_mut().read_blocks(lba, &mut head).ok())
        .and_then(|()| size_said(&head));
    let guess = u32::try_from(at.size).unwrap_or(0).saturating_mul(2);
    said.unwrap_or(guess).next_multiple_of(4096)
}

/// `SizeOfImage`, from a program file's first block; never a wild one.
fn size_said(head: &[u8; 512]) -> Option<u32> {
    let word = |at: usize| {
        let b = head.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(b.try_into().ok()?))
    };
    let pe = word(60)? as usize;
    let good = head.starts_with(b"MZ") && word(pe)? == 0x4550;
    word(pe.checked_add(80)?).filter(|&n| good && n > 0 && n <= 32 << 20)
}

/// A card whose blocks are kept once read, for the walk. A folder is found
/// from the card's root, so the same few blocks were read again for each:
/// 468 reads for Solterra's 549 files, 170 different ones; Warcraft II's
/// 1,814 files took 3.8 s before its start on the X51v (2026-12-30).
///
/// Iterate: an OS keeps a cache of the whole card and reads ahead by habit.
/// 16 KB ahead for each block (tried here first) halved the reads and moved
/// 15 times the data: 5 times slower in the emulator. Here a block alone is
/// read alone, and [`RUN`] together only where the last one read was the one
/// before it (the file table, a long folder), in memory lent anyway.
pub struct Ahead<'a, D> {
    card: D,
    /// The blocks kept, one behind the other; which each is.
    room: &'a mut [u8],
    held: [u32; KEPT],
    next: usize,
    /// The block after the last one read from the card.
    then: u32,
    /// What it was asked for: blocks of the memory; of the card, commands
    /// and blocks.
    pub asked: [u32; 3],
}

/// The blocks kept.
const KEPT: usize = 128;
/// Those read at once where they follow one another.
const RUN: usize = 4;
/// No block.
const NONE: u32 = u32::MAX;
/// The room [`Ahead`] takes.
pub const AHEAD_ROOM: usize = KEPT * 512;

impl<'a, D: BlockDevice> Ahead<'a, D> {
    /// `card` read through `room` ([`AHEAD_ROOM`]; less: nothing is kept).
    pub fn new(card: D, room: &'a mut [u8]) -> Self {
        Self {
            card,
            room,
            held: [NONE; KEPT],
            next: 0,
            then: NONE,
            asked: [0; 3],
        }
    }

    /// `n` blocks from `lba` into the oldest places. Where they are.
    fn fetch(&mut self, lba: u32, n: usize) -> Result<usize, BlockError> {
        if self.next + n > KEPT {
            self.next = 0;
        }
        let k = self.next;
        self.held[k..k + n].fill(NONE);
        let to = &mut self.room[k * 512..][..n * 512];
        self.card.read_blocks(lba, to)?;
        self.asked[1] += 1;
        self.asked[2] += n as u32;
        for (h, lba) in self.held[k..k + n].iter_mut().zip(lba..) {
            *h = lba;
        }
        (self.next, self.then) = (k + n, lba + n as u32);
        Ok(k)
    }
}

impl<D: BlockDevice> BlockDevice for Ahead<'_, D> {
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        if buf.len() != 512 || self.room.len() < AHEAD_ROOM {
            return self.card.read_blocks(lba, buf);
        }
        self.asked[0] += 1;
        let k = match self.held.iter().position(|&h| h == lba) {
            Some(k) => k,
            // (the card's last blocks may be no whole run)
            None if lba == self.then => self.fetch(lba, RUN).or_else(|_| self.fetch(lba, 1))?,
            None => self.fetch(lba, 1)?,
        };
        buf.copy_from_slice(&self.room[k * 512..][..512]);
        Ok(())
    }

    fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
        self.held = [NONE; KEPT];
        self.card.write_blocks(lba, buf)
    }
}

/// What the memory lent for the runner's file has past it (some 450 KB)
/// parted: the list's words, then its walk's names'. 1,814 files (Warcraft
/// II, the most of the games tried) take 170 KB of the first. Until
/// 2026-12-29 the list had the shell's 64 KB buffer: 12 of Doom's files, 122
/// of Doom II's and 67 of Hexen's weren't there for the game.
#[must_use]
pub fn parted(rest: &mut [u8]) -> (&mut [u8], &mut [u8]) {
    const NAMES: usize = 96 * 1024;
    let names = NAMES.min(rest.len() / 4);
    rest.split_at_mut((rest.len() - names) & !3)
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
    /// The memory the program's own libraries may take, each as its file
    /// says ([`in_memory`]).
    pub libraries: u32,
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
        (lies, program): (Option<&Found>, &str),
    ) {
        let Self { path, names, .. } = self;
        let Ok(all) = core::str::from_utf8(&path[..len]) else {
            return;
        };
        let (mut end, mut lost) = (at, 0);
        // (each folder read once, its files followed from what it said of
        // them: a search for each by its path read 75,777 blocks for an old
        // game's 829 files, longer than the run limit lets the loop go)
        let mut each = |name: &[u8], folder: bool, found: Found| {
            let place = found.pack();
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
        };
        let seen = match lies {
            Some(at) => vol.for_each_under(at, &mut each),
            None => vol.for_each_found(all, &mut each),
        };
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
                    let lies = Found::unpack(&place);
                    self.folder(vol, to, end, depth + 1, (Some(&lies), program));
                }
            } else if !self.path[..to].eq_ignore_ascii_case(program.as_bytes()) {
                let at = Found::unpack(&place);
                let listed = self.file(vol, to, &at);
                let dll = to.checked_sub(4).and_then(|k| self.path.get(k..to));
                if dll.is_some_and(|e| e.eq_ignore_ascii_case(b".dll")) {
                    let all = in_memory(vol, &at);
                    self.walk.libraries = self.walk.libraries.saturating_add(all);
                }
                self.count(listed);
            }
        }
    }
}

/// The program the one at `path` only starts, its path into `out` and how
/// long that is: a small file that names a program in its own folder, many
/// times its size. `room` is lent for the file, `names` for the reading.
///
/// Iterate: Windows Mobile ran both, the first there for its picture while
/// the second loads (Opera 9.5: 25 KB, then 6.5 MB). One program runs at a
/// time here, with the whole memory: the one that was meant is opened, and
/// sooner.
#[inline(never)]
pub fn behind<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    path: &str,
    room: &mut [u8],
    names: &mut [u8],
    out: &mut [u8; NAME_MOST],
) -> Option<usize> {
    const SMALL: u64 = 64 << 10;
    const TIMES: u64 = 8;
    const END: [u8; 10] = *b".\0e\0x\0e\0\0\0";
    let size = vol.found(path).ok()?.size;
    if size > SMALL {
        return None;
    }
    let file = room.get_mut(..size as usize)?;
    let mut got = 0;
    vol.read_range(path, 0, size, names, &mut |b| {
        if let Some(to) = file.get_mut(got..got + b.len()) {
            to.copy_from_slice(b);
            got += b.len();
        }
    })
    .ok()?;
    let folder = path.rfind('/').map_or(0, |at| at + 1);
    out.get_mut(..folder)?
        .copy_from_slice(&path.as_bytes()[..folder]);
    let ends = |w: &[u8]| w.eq_ignore_ascii_case(&END);
    for at in (0..got).filter(|&at| file.get(at..at + END.len()).is_some_and(ends)) {
        let mut from = at;
        while from >= 2
            && file[from - 1] == 0
            && matches!(file[from - 2], b' '..=b'~')
            && !br#"\/":*?<>|"#.contains(&file[from - 2])
        {
            from -= 2;
        }
        let n = folder + (at - from) / 2 + 4;
        let Some(to) = out.get_mut(folder..n) else {
            continue;
        };
        for (to, from) in to.iter_mut().zip(file[from..].iter().step_by(2)) {
            *to = *from;
        }
        let real = core::str::from_utf8(&out[..n]).unwrap_or("");
        if vol.found(real).is_ok_and(|f| f.size >= TIMES * size) {
            return Some(n);
        }
    }
    None
}

/// The list for the program at `path` (`/` between names) on the card a
/// program sees as `card`, into `words`, `names` lent for the walk. `None`:
/// there is no such file, or its path is too long.
pub fn walk<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    card: &str,
    (path, wants): (&str, u32),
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
        w.folder(vol, folder, 0, 0, (None, path));
    }
    w.list.wants = wants;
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
    fn a_program_that_only_starts_another_gives_way_to_it() {
        let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut vol = card(&[("p/Opera9.exe", 9000), ("p/same.exe", 900)]);
        let mut real = |text: &str| {
            let mut file: Vec<u8> = wide(text);
            file.resize(900, 0);
            vol.put("p/L.exe", &file, &mut [0; 4096]).unwrap();
            let mut out = [0; NAME_MOST];
            behind(
                &mut vol,
                "p/L.exe",
                &mut [0; 4096],
                &mut [0; 4096],
                &mut out,
            )
            .map(|n| String::from_utf8(out[..n].to_vec()).unwrap())
        };
        assert_eq!(real("a\0%s\\opera9.EXE\0").as_deref(), Some("p/opera9.EXE"));
        assert_eq!(real("same.exe\0"), None, "no bigger than it");
        assert_eq!(real("gone.exe\0opera9.exe.bak\0"), None, "none there");
        assert_eq!(real(".exe\0"), None);
    }

    #[test]
    fn what_is_said_of_a_game_that_failed_is_whole_and_of_no_other() {
        // (a notice holds 40 letters: rp_shell's `notice_words`)
        for code in [
            0xCE00_0001,
            0xCE00_0002,
            0xCE00_00EE,
            0xE06D_7363,
            0xDEAD_0001,
        ] {
            for program in [false, true] {
                assert!(
                    why(code, program, false).is_some_and(|w| w.len() <= 40),
                    "{code:#x}"
                );
            }
        }
        assert!(
            [0, 1, 0xFFFF_FFFF]
                .iter()
                .all(|&c| why(c, true, false).is_none())
        );
        for program in [false, true] {
            assert!(why(1, program, true).is_some_and(|w| w.len() <= 40));
            assert!(
                why(0, program, true).is_some(),
                "ended well, and nothing was seen"
            );
            assert_eq!(why(0, program, false), None, "it ended well");
        }
    }

    #[test]
    fn the_list_has_what_the_runner_s_file_leaves() {
        let mut lent = std::vec![0; 440 * 1024];
        let (list, names) = parted(&mut lent);
        assert_eq!((list.len(), names.len()), (344 * 1024, 96 * 1024));
        let (list, names) = parted(&mut lent[..1001]);
        assert_eq!((list.len(), names.len()), (748, 253));
    }

    #[test]
    fn read_ahead_gives_what_the_card_has_and_asks_it_seldom() {
        struct Counted(Card, usize);
        impl BlockDevice for Counted {
            fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
                self.1 += 1;
                self.0.read_blocks(lba, buf)
            }
            fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
                self.0.write_blocks(lba, buf)
            }
        }
        // (its last piece is short)
        let mut card = Counted(Card(data(512 * 200)), 0);
        let mut room = std::vec![0; AHEAD_ROOM];
        let mut a = Ahead::new(&mut card, &mut room);
        let (mut one, mut want) = ([0; 512], [0; 512]);
        for lba in (0..200).chain([5, 199, 70]) {
            a.read_blocks(lba, &mut one).unwrap();
            a.card.0.read_blocks(lba, &mut want).unwrap();
            assert_eq!(one, want, "{lba}");
        }
        assert!(a.read_blocks(200, &mut one).is_err());
        a.write_blocks(70, &[9; 512]).unwrap();
        a.read_blocks(70, &mut one).unwrap();
        assert_eq!(one, [9; 512]);
        // (200 blocks in order, a few of them again)
        assert!(card.1 < 64, "{}", card.1);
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
            ("games/my game/PLAY.EXE", 0),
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

    #[test]
    fn a_library_takes_what_its_own_header_says() {
        let mut vol = card(&[("g/play.exe", 3000), ("g/not one.dll", 900)]);
        let mut dll = std::vec![0u8; 700];
        dll[..2].copy_from_slice(b"MZ");
        dll[60] = 0x80;
        dll[0x80..0x84].copy_from_slice(b"PE\0\0");
        dll[0xD0..0xD4].copy_from_slice(&1_720_320u32.to_le_bytes());
        vol.put("g/big.dll", &dll, &mut [0; 4096]).unwrap();
        let mut words = [0; 1000];
        let mut names = [0; 512];
        let w = walk(
            &mut vol,
            "SD Card",
            ("g/play.exe", 0),
            &mut words,
            &mut names,
        );
        assert_eq!(w.unwrap().libraries, 1_720_320 + 4096);
        // a size past what a program may have, or a header past the block
        let mut head: [u8; 512] = dll[..512].try_into().unwrap();
        head[0xD3] = 0x7F;
        assert_eq!(size_said(&head), None);
        head[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(size_said(&head), None);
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
            ("g/play.exe", 0),
            &mut std::vec![0; 40_000],
            &mut [0; crate::program::SCRATCH],
        )
        .unwrap();
        assert_eq!((w.listed, w.left_out), (829, 0));
        let reads = vol.device_mut().1;
        assert!(reads < 2 * 829, "{reads} reads for 829 files and folders");
    }

    /// A real program's folder on a card made here, its reads counted, both
    /// ways: `RP_TREE=<the folder> RP_EXE=<the program in it>`.
    #[test]
    #[ignore = "a real program's folder"]
    fn a_real_tree_in_few_reads() {
        struct Counted(Card, usize, usize);
        impl BlockDevice for Counted {
            fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
                self.1 += 1;
                self.2 += buf.len() / 512;
                self.0.read_blocks(lba, buf)
            }
            fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
                self.0.write_blocks(lba, buf)
            }
        }
        fn add(vol: &mut AnyVolume<Counted>, from: &std::path::Path, to: &str) {
            for e in std::fs::read_dir(from).unwrap().flatten() {
                let to = format!("{to}/{}", e.file_name().to_string_lossy());
                if e.path().is_dir() {
                    add(vol, &e.path(), &to);
                } else {
                    let b = std::fs::read(e.path()).unwrap();
                    vol.put(&to, &b, &mut [0; 65536]).unwrap();
                }
            }
        }
        let of = |k| std::env::var(k).unwrap();
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 512 * 2048,
            sectors_per_cluster: 8,
            files: &[],
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        let mut vol = AnyVolume::mount(Counted(Card(img), 0, 0), start).unwrap();
        add(&mut vol, std::path::Path::new(&of("RP_TREE")), "Games/It");
        let exe = format!("Games/It/{}", of("RP_EXE"));
        let mut words = std::vec![0; 493_056 / 4];
        let mut names = std::vec![0; 96 * 1024];
        let mut room = std::vec![0u8; AHEAD_ROOM];
        let disk = vol.device_mut();
        (disk.1, disk.2) = (0, 0);
        let mut far = AnyVolume::mount(Ahead::new(&mut *disk, &mut room), start).unwrap();
        let t = std::time::Instant::now();
        let w = walk(&mut far, "SD Card", (&exe, 0), &mut words, &mut names).unwrap();
        let (took, asked) = (t.elapsed(), far.device_mut().asked);
        std::println!("{took:?}, {asked:?} blocks asked of the memory");
        let sum = words[..w.words]
            .iter()
            .fold(0u32, |s, w| s.wrapping_mul(31).wrapping_add(*w));
        std::println!(
            "{w:?}: {} reads, {} blocks; the list {sum:08x}",
            disk.1,
            disk.2
        );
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
                if std::env::var_os("RP_LBAS").is_some() {
                    std::println!("lba {lba} {}", buf.len() / 512);
                }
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
        // the same read ahead, as the X51v does it
        {
            let mut room = std::vec![0u8; AHEAD_ROOM];
            let disk = vol.device_mut();
            (disk.1, disk.2) = (0, 0);
            let mut far = AnyVolume::mount(Ahead::new(&mut *disk, &mut room), start).unwrap();
            let w = walk(
                &mut far,
                "SD Card",
                (&of("RP_OLD"), 0),
                &mut words,
                &mut names,
            );
            std::println!("ahead: {w:?}: {} reads, {} blocks", disk.1, disk.2);
        }
        vol.device_mut().1 = 0;
        vol.device_mut().2 = 0;
        let w = walk(
            &mut vol,
            "SD Card",
            (&of("RP_OLD"), 0),
            &mut words,
            &mut names,
        )
        .unwrap();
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
            ("g/file00", 0),
            &mut [0; 100],
            &mut [0; 512],
        )
        .unwrap();
        assert!(w.listed > 3 && w.left_out > 3 && w.listed + w.left_out == 20);
        let w = walk(
            &mut vol,
            "SD Card",
            ("g/file00", 0),
            &mut [0; 1000],
            &mut [0; 40],
        )
        .unwrap();
        assert!(w.left_out > 10 && w.listed + w.left_out >= 20);
        assert!(
            walk(
                &mut vol,
                "SD Card",
                ("g/none", 0),
                &mut [0; 1000],
                &mut [0; 512]
            )
            .is_none()
        );
        assert!(walk(&mut vol, "SD Card", ("g", 0), &mut [0; 1000], &mut [0; 512]).is_none());
        // in the card's own root
        let w = walk(
            &mut card(&[("a.exe", 9), ("b/c", 9)]),
            "CF Card",
            ("a.exe", 0),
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
                ("rpsys/a.exe", 0),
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
        assert_eq!(named(&mut t), Some(("Old games/Hello/hello.exe", 0)));
        assert_eq!(named(&mut b"/a.exe".to_vec()), Some(("a.exe", 0)));
        assert_eq!(
            named(&mut b"a.exe\r\nFPS\r\n".to_vec()),
            Some(("a.exe", SHOW_FPS))
        );
        assert_eq!(named(&mut []), None);
        assert_eq!(named(&mut b"\r\nx".to_vec()), None);
        assert_eq!(named(&mut b"\nfps\n".to_vec()), Some(("", SHOW_FPS)));
        let left = named(&mut b"\nfps\nleft\n".to_vec()).map(|n| n.1);
        assert_eq!(left, Some(SHOW_FPS | FPS_AT_LEFT));
        assert_eq!(named(&mut [0xFF]), None);
    }
}
