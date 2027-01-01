//! The files on the card an app reads and writes (contacts-rule0.md "vCard
//! 3 and 4 import and export" and "Photos from a picture file on the
//! card"; calendar-rule0.md ".ics import and export"; notes-rule0.md
//! "Export as text or Markdown, ink as SVG or PNG; import text files"): an
//! app's `CARDFILES`, `CARDFILE` and `CARDPUT` questions
//! ([`rp_app::Program::card_ask`]) answered by the device itself, no dock.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's Contacts and Calendar
//! read no file at all (ActiveSync only), and its File Explorer opened a
//! .vcf in Pocket Outlook one at a time. Ours lists the files of the kind
//! asked for from the card's root and its `RetroPane` folder (where a PC
//! or a camera puts them, and where an export goes), and hands the app
//! their names only by number: an app never names a path, so no app can
//! read or write outside the two folders (security.md). A write streams
//! from the app a piece at a time into a staged run of the card, linked
//! whole at the end (rp-fat's copy-then-swap: the old file stays until the
//! new one is complete, so a pulled card never leaves half a file, and no
//! buffer a file's size is needed); a text file or a picture is read a
//! piece at a time. Generic over the card so the host tests run them on
//! FAT and exFAT card images.

use rp_fat::{AnyVolume, Error};
use rp_hal_api::BlockDevice;
use rp_mp3::id3::{Kind, Tags};

/// The folder an export goes to (made when missing).
pub const DIR: &str = "RetroPane";
/// The files a list names at most (R758: a modern library is hundreds of
/// songs; 40 cut the 50 short. Numbered in one byte by the apps).
pub const LIST_MAX: usize = 250;
// (a list's numbers end below the one a handed file is read by: ADR-0045
// rule 7)
const _: () = assert!(LIST_MAX <= rp_app::door::HANDED as usize);
/// The songs' own folder (R749): its songs, and those of every folder
/// inside it, however deep (R1085; `Music/<album>/`, `Music/MP3s/<album>/`,
/// `Music/<artist>/<album>/`), each album's picture beside its songs
/// ([`FOLDER_PICS`]).
pub const MUSIC: &str = "Music";
/// The room for the names of the folders found in [`MUSIC`] and not
/// walked yet ([`Folders`]), on the stack: some eighty album names (it was
/// 24 folders in slots of 72 bytes, 1.7 KB).
const FOLDERS_ROOM: usize = 2048;
/// The pictures an album folder's cover goes by, in the order looked for:
/// the name Windows Media Player and most rippers write (`Folder.jpg`),
/// then the other common ones (case is ignored).
const FOLDER_PICS: [&[u8]; 5] = [
    b"folder.jpg",
    b"cover.jpg",
    b"front.jpg",
    b"albumartsmall.jpg",
    b"folder.png",
];
/// The longest path the card code holds, its length in one byte: a song
/// under three folders of the longest names (`Music/<artist>/<album>/<file>`),
/// or under more of shorter ones.
const PATH: usize = MUSIC.len() + 3 * (1 + NAME_MAX);

/// One song's row in [`library`]'s room: its path, the path's length (1),
/// the file's size (8), its place on the card (4) and its day (2).
const ROW: usize = PATH + 15;
const _: () = assert!(PATH <= u8::MAX as usize);
/// The longest name listed or written.
const NAME_MAX: usize = 64;
/// The largest file an app writes (Notes' longest export is the
/// organiser's whole 256 KB store as Markdown).
pub const WRITE_MAX: usize = 4 * 1024 * 1024;
/// rp-fat's scratch for a write (its free-run search reads the FAT a run
/// at a time).
pub const SCRATCH: usize = 4096;

/// The extensions of a kind of file (`vcf`, `ics`, `pic`, `txt`, `mus`:
/// the songs the player's decoder reads, R708).
fn extensions(kind: &[u8]) -> &'static [&'static [u8]] {
    match kind {
        b"vcf" => &[b".vcf"],
        b"ics" => &[b".ics"],
        b"pic" => &[b".jpg", b".jpeg"],
        b"txt" => &[b".txt", b".md"],
        // R758: FLAC, WAV, AAC (M4A, raw ADTS), Ogg Vorbis and Opus
        // beside MP3 (docs/design/music-rule0.md)
        b"mus" => &[
            b".mp3", b".flac", b".wav", b".m4a", b".aac", b".ogg", b".oga", b".opus", b".wma",
        ],
        // R763: playlists, as every PC player writes them
        b"pls" => &[b".m3u8", b".m3u"],
        _ => &[],
    }
}

/// The extensions an app may write: its exports (a picture only as the
/// PNG a note's ink makes, never over a camera's JPEG).
const WRITABLE: [&[u8]; 7] = [
    b".vcf", b".ics", b".txt", b".md", b".svg", b".png", b".m3u8",
];

/// Whether `name` is of a kind an app writes ([`WRITABLE`]).
#[must_use]
pub fn exported(name: &[u8]) -> bool {
    let is = |e: &&[u8]| {
        let end = name.len().checked_sub(e.len()).and_then(|k| name.get(k..));
        end.is_some_and(|n| n.eq_ignore_ascii_case(e))
    };
    WRITABLE.iter().any(is)
}

/// Whether a kind is read a piece at a time (its reader streams), not
/// whole.
fn in_pieces(kind: &[u8]) -> bool {
    matches!(kind, b"pic" | b"txt" | b"mus")
}

/// R920 (the screenshot, 2026-12-20: two test programs' result files
/// offered in Notes as if they were the user's): the text files the
/// OS, its loader and its test images write beside the user's, never a
/// person's text. Matched whole, case ignored; a test image's own
/// results go in its own folder, which no list walks.
const OS_TEXT: [&[u8]; 9] = [
    b"startup.txt",
    b"default.txt",
    b"crashlog.txt",
    b"network.txt",
    b"manifest.txt",
    b"keep.txt",
    b"rpbot.txt",
    b"rpbot-demo.txt",
    b"cfwrite.txt",
];

/// Whether `name` is one of the OS's own text files, or a test image's
/// (`rp<name>.txt`, `<test>-quick.txt`, `<test>-log.txt`). Out of line and
/// small: every list walk calls it.
#[must_use]
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn os_text(name: &[u8]) -> bool {
    let at = |off: usize, w: &[u8]| {
        name.get(off..off + w.len())
            .is_some_and(|b| b.eq_ignore_ascii_case(w))
    };
    let ends = |w: &[u8]| name.len() >= w.len() && at(name.len() - w.len(), w);
    for t in OS_TEXT {
        if name.len() == t.len() && at(0, t) {
            return true;
        }
    }
    ends(b"-quick.txt")
        || ends(b"-log.txt")
        || (at(0, b"rp") && !name.contains(&b' ') && ends(b".txt"))
}

/// Whether `name` is a file of `kind` ([`list`]'s).
#[must_use]
pub fn is_kind(name: &[u8], kind: &[u8]) -> bool {
    if kind == b"txt" && os_text(name) {
        return false;
    }
    extensions(kind)
        .iter()
        .any(|e| name.len() > e.len() && name[name.len() - e.len()..].eq_ignore_ascii_case(e))
}

/// The kind an app here reads a file called `name` as (`mus`, `txt`, `vcf`,
/// `ics`), if one does: what [`list`] would list it under.
#[must_use]
pub fn kind_of(name: &[u8]) -> Option<&'static [u8]> {
    [&b"mus"[..], b"txt", b"vcf", b"ics"]
        .into_iter()
        .find(|k| is_kind(name, k))
}

/// The number the list of `kind` gives the file called `name` of `size`
/// bytes (File Explorer's to play, ADR-0045): a copy in another folder is
/// the same file to the ear. `None`: it lies where that list doesn't look,
/// or past its end.
#[optimize(size)]
pub fn numbered<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    kind: &[u8],
    name: &[u8],
    size: u64,
) -> Option<usize> {
    let mut found = None;
    each(vol, kind, &mut |k, _, n, s, _| {
        if found.is_none() && s == size && n == name {
            found = Some(k);
        }
    });
    found
}

/// What [`walk`] gives of an entry: its name, its size, whether it is a
/// folder and the day it came onto the card.
pub(crate) type EachEntry<'f> = dyn FnMut(&[u8], u64, bool, u16) + 'f;

/// Each entry of folder `dir` ("" the root): its name, size, whether it is
/// a folder and the day it came. A missing folder lists nothing.
pub(crate) fn walk<D: BlockDevice>(vol: &mut AnyVolume<D>, dir: &str, take: &mut EachEntry<'_>) {
    let _ = match (&mut *vol, dir.is_empty()) {
        (AnyVolume::Fat(v), true) => {
            v.for_each_root(|e| take(e.name, u64::from(e.size), e.is_dir, e.day))
        }
        (AnyVolume::Fat(v), false) => {
            v.for_each_in(dir, |e| take(e.name, u64::from(e.size), e.is_dir, e.day))
        }
        (AnyVolume::ExFat(v), true) => v.for_each_root(|n, e| take(n, e.size, e.is_dir, e.day)),
        (AnyVolume::ExFat(v), false) => v.for_each_in(dir, |n, e| take(n, e.size, e.is_dir, e.day)),
    };
}

/// What [`each`] calls for every file of the kind: its number, its folder,
/// its name, its size and the day it came onto the card.
type EachFile<'f> = dyn FnMut(usize, &str, &[u8], u64, u16) + 'f;

/// Folders found and not walked yet, each its parent's place here (two
/// bytes), its name's length and its name: a folder's path is read back up
/// its parents, so a name is held once however many are inside it.
struct Folders {
    held: [u8; FOLDERS_ROOM],
    n: usize,
}

impl Folders {
    /// No parent: a folder of [`MUSIC`] itself.
    const TOP: u16 = u16::MAX;

    /// `name` in the folder at `parent`; left out if there is no room.
    fn push(&mut self, parent: u16, name: &[u8]) {
        let Some(e) = self.held.get_mut(self.n..self.n + 3 + name.len()) else {
            return;
        };
        e[..2].copy_from_slice(&parent.to_le_bytes());
        e[2] = name.len() as u8;
        e[3..].copy_from_slice(name);
        self.n += 3 + name.len();
    }

    /// The folder at `at`: its parent and its name.
    fn get(&self, at: usize) -> (u16, &[u8]) {
        let e = &self.held[at..];
        let len = usize::from(e[2]);
        (u16::from_le_bytes([e[0], e[1]]), &e[3..3 + len])
    }

    /// The path of the folder at `at` into the end of `path`: where it
    /// starts; `None` if it is too long for a file in it to be held.
    fn path(&self, at: usize, path: &mut [u8; PATH]) -> Option<usize> {
        let mut from = path.len();
        let mut put = |name: &[u8]| {
            from = from.checked_sub(name.len())?;
            path[from..from + name.len()].copy_from_slice(name);
            Some(from)
        };
        let mut next = at as u16;
        while next != Self::TOP {
            let (parent, name) = self.get(usize::from(next));
            put(name)?;
            put(b"/")?;
            next = parent;
        }
        put(MUSIC.as_bytes())
    }
}

/// Each file of `kind` (the folder it is in, "" the root; its name and
/// size), the root's first, then `RetroPane`'s; songs also from
/// [`MUSIC`], then each folder in it, then each in those (so a song keeps
/// its number when a folder is put inside an album's); at most
/// [`LIST_MAX`].
#[optimize(size)]
#[inline(never)]
fn each<D: BlockDevice>(vol: &mut AnyVolume<D>, kind: &[u8], f: &mut EachFile<'_>) {
    each_to(vol, kind, usize::MAX, f);
}

/// [`each`], no folder opened once file `last` has been given (R801: a song
/// was looked for through every album on the card, the ones after its own
/// too, while its record slid out of its sleeve).
#[optimize(size)]
#[inline(never)]
fn each_to<D: BlockDevice>(vol: &mut AnyVolume<D>, kind: &[u8], last: usize, f: &mut EachFile<'_>) {
    let mut n = 0;
    // a folder's files given, its own folders to `found`: one walk of each
    let mut files = |vol: &mut AnyVolume<D>, dir: &str, found: &mut dyn FnMut(&[u8])| {
        if n > last || n >= LIST_MAX {
            return false;
        }
        walk(vol, dir, &mut |name, size, is_dir, day| {
            if name.len() > NAME_MAX {
            } else if is_dir {
                if name.first() != Some(&b'.') {
                    found(name);
                }
            } else if n < LIST_MAX && dir.len() + 1 + name.len() <= PATH && is_kind(name, kind) {
                f(n, dir, name, size, day);
                n += 1;
            }
        });
        true
    };
    files(vol, "", &mut |_| {});
    files(vol, DIR, &mut |_| {});
    if kind == b"pls" {
        // a PC's playlists beside its songs
        files(vol, MUSIC, &mut |_| {});
        return;
    }
    if kind != b"mus" {
        return;
    }
    // R1085 (2026-12-24): `Music/MP3s/<album>`, a folder deeper than the
    // one level walked. Every depth now, the nearest first
    let mut dirs = Folders {
        held: [0; FOLDERS_ROOM],
        n: 0,
    };
    let mut more = files(vol, MUSIC, &mut |name| dirs.push(Folders::TOP, name));
    let mut at = 0;
    while more && at < dirs.n {
        let mut path = [0u8; PATH];
        let here = dirs.path(at, &mut path);
        let next = at + 3 + dirs.get(at).1.len();
        if let Some(dir) = here.and_then(|k| core::str::from_utf8(&path[k..]).ok()) {
            more = files(vol, dir, &mut |name| dirs.push(at as u16, name));
        }
        at = next;
    }
}

/// How many files of `kind` the card's list has (one walk).
///
/// # Errors
/// The card not readable.
pub fn count<D: BlockDevice>(card: D, start: u32, kind: &[u8]) -> Result<usize, &'static str> {
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let mut n = 0;
    each(&mut vol, kind, &mut |k, _, _, _, _| n = k + 1);
    Ok(n)
}

/// The card's space counted over questions (R783, Settings > Memory &
/// programs): FAT32's FSInfo answers at once when whole; otherwise the
/// FAT or exFAT's bitmap is counted [`SPACE_PIECE`] clusters a question,
/// the page asking again until it is done, so no pass of the loop reads
/// more than a few milliseconds of the card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Space {
    total: u64,
    free: u64,
    next: u32,
    done: bool,
    started: bool,
}

impl Space {
    /// Nothing counted yet.
    pub const NEW: Self = Self {
        total: 0,
        free: 0,
        next: 2,
        done: false,
        started: false,
    };
}

/// Clusters counted a question: 16,384 (a FAT32 card's 128 FAT sectors,
/// exFAT's 4 bitmap sectors).
pub const SPACE_PIECE: u32 = 16_384;

/// The bytes of [`space`]'s answer: the volume's size and free bytes (each
/// eight, little-endian), then 1 once the count is whole.
pub const SPACE_ANSWER: usize = 17;

/// The card's size and free space into `out` ([`SPACE_ANSWER`] bytes),
/// counted on from `s` (`again`: from the start, the card having changed
/// or the page opened anew).
///
/// # Errors
/// The card unreadable.
#[inline(never)]
#[optimize(size)]
pub fn space<D: BlockDevice>(
    card: D,
    start: u32,
    s: &mut Space,
    again: bool,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let out = out.get_mut(..SPACE_ANSWER).ok_or("no room")?;
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    if again || !s.started {
        *s = Space {
            total: vol.bytes(),
            started: true,
            next: 2,
            ..Space::default()
        };
        if let Ok(Some(free)) = vol.free_known() {
            (s.free, s.done) = (free, true);
        }
    }
    if !s.done {
        let (free, next) = vol
            .count_free(s.next, SPACE_PIECE)
            .map_err(|_| "the card not readable")?;
        s.free += free;
        match next {
            Some(n) => s.next = n,
            None => s.done = true,
        }
    }
    out[..8].copy_from_slice(&s.total.to_le_bytes());
    out[8..16].copy_from_slice(&s.free.to_le_bytes());
    out[16] = u8::from(s.done);
    Ok(SPACE_ANSWER)
}

/// The files of `kind` as "n|name" lines into `out`: the length.
///
/// # Errors
/// The card not readable.
#[optimize(size)]
#[inline(never)]
pub fn list<D: BlockDevice>(
    card: D,
    start: u32,
    kind: &[u8],
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let mut at = 0;
    each(&mut vol, kind, &mut |n, _, name, _, _| {
        let mut line = [0u8; NAME_MAX + 5];
        let mut k = 0;
        if n >= 100 {
            line[k] = b'0' + (n / 100) as u8;
            k += 1;
        }
        if n >= 10 {
            line[k] = b'0' + (n / 10 % 10) as u8;
            k += 1;
        }
        line[k] = b'0' + (n % 10) as u8;
        line[k + 1] = b'|';
        k += 2;
        // Names as text: a byte that isn't printable ASCII shown as '?'.
        for &c in name {
            line[k] = if (b' '..=b'~').contains(&c) && c != b'|' {
                c
            } else {
                b'?'
            };
            k += 1;
        }
        line[k] = b'\n';
        k += 1;
        if let Some(o) = out.get_mut(at..at + k) {
            o.copy_from_slice(&line[..k]);
            at += k;
        }
    });
    Ok(at)
}

/// File `n` of `kind`'s list: its path into `path` (the length) and its
/// size.
#[optimize(size)]
fn find<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    kind: &[u8],
    n: usize,
    path: &mut [u8; PATH],
) -> Option<(usize, u64)> {
    let mut found = None;
    each_to(vol, kind, n, &mut |k, dir, name, size, _| {
        if k == n {
            let mut p = 0;
            if !dir.is_empty() {
                path[..dir.len()].copy_from_slice(dir.as_bytes());
                path[dir.len()] = b'/';
                p = dir.len() + 1;
            }
            path[p..p + name.len()].copy_from_slice(name);
            found = Some((p + name.len(), size));
        }
    });
    found
}

/// A song for the player (R708): where file `n` of `kind` is, found once
/// when it starts, so each of its reads (four a second at 128 kbit/s)
/// looks up its one name and not the kind's whole list again.
#[derive(Clone, Copy)]
pub struct Opened {
    path: [u8; PATH],
    len: usize,
    /// The file's size.
    pub size: u64,
    /// The file's first sector if it lies in one run on the card (found
    /// once at [`open`]), else 0: each [`part`] is then one read straight
    /// off the card, with no mount, no folder walk and no FAT chain
    /// followed from the file's start (K9: those were a dozen or more
    /// one-sector reads for every 8 KB of a song, 41-55 ms on the X51v,
    /// each a wait of the shell's loop).
    pub lba: u32,
}

/// What a song's plays are kept by (R1103): its path on the card hashed
/// (FNV-1a, a letter's case ignored as the card ignores it), never 0. The
/// same for the player, which knows the file it plays, and for the library.
#[must_use]
pub fn path_key(path: &[u8]) -> u32 {
    let h = path.iter().fold(0x811C_9DC5u32, |h, c| {
        (h ^ u32::from(c.to_ascii_lowercase())).wrapping_mul(0x0100_0193)
    });
    h.max(1)
}

impl Opened {
    /// R763's internet radio: a station, no file on the card, no end.
    #[must_use]
    pub const fn stream() -> Self {
        Self {
            path: [0; PATH],
            len: 0,
            size: u64::MAX,
            lba: 0,
        }
    }

    /// The file's path on the card (empty: a stream).
    #[must_use]
    pub fn path(&self) -> &[u8] {
        &self.path[..self.len]
    }

    /// The file's name (no folder), as the card has it.
    #[must_use]
    pub fn name(&self) -> &[u8] {
        let p = &self.path[..self.len];
        p.iter()
            .rposition(|&c| c == b'/')
            .map_or(p, |at| &p[at + 1..])
    }
}

/// File `n` of `kind`'s list, found for reading in parts ([`part`]).
///
/// # Errors
/// The card not readable, or no such file.
#[optimize(size)]
pub fn open<D: BlockDevice>(
    card: D,
    start: u32,
    kind: &[u8],
    n: usize,
) -> Result<Opened, &'static str> {
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let mut path = [0u8; PATH];
    let (len, size) = find(&mut vol, kind, n, &mut path).ok_or("no such file")?;
    // one run (the usual: a song copied onto a card) is read straight off
    // it from now on; a fragmented one walks the FAT as before
    let lba = one_run(&mut vol, &path[..len], size);
    Ok(Opened {
        path,
        len,
        size,
        lba,
    })
}

/// The first sector of the file at `path` when its `size` bytes lie in one
/// run on the card, else 0 ([`Opened::lba`]).
#[optimize(size)]
fn one_run<D: BlockDevice>(vol: &mut AnyVolume<D>, path: &[u8], size: u64) -> u32 {
    core::str::from_utf8(path)
        .ok()
        .and_then(|p| vol.extent(p).ok())
        .filter(|r| u64::from(r.sectors) * 512 >= size)
        .map_or(0, |r| r.lba)
}

/// `file`'s bytes from `offset` into `out`: how many (fewer than `out`
/// holds only at the file's end).
///
/// # Errors
/// The card not readable.
#[inline(never)]
pub fn part<D: BlockDevice>(
    card: D,
    start: u32,
    file: &Opened,
    offset: u64,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let want = file.size.saturating_sub(offset).min(out.len() as u64);
    if want == 0 {
        return Ok(0);
    }
    if file.lba != 0 {
        return part_direct(card, file.lba, offset, &mut out[..want as usize]);
    }
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let path =
        core::str::from_utf8(&file.path[..file.len]).map_err(|_| "a name that isn't text")?;
    crate::cardread::with(|scratch| {
        let mut at = 0;
        vol.read_range(path, offset, want, scratch, &mut |c| {
            if let Some(o) = out.get_mut(at..at + c.len()) {
                o.copy_from_slice(c);
            }
            at += c.len();
        })
        .map_err(|_| "not readable")?;
        Ok(at.min(out.len()))
    })
}

/// `out` filled from byte `offset` of a file lying in one run from sector
/// `lba`: the whole sectors inside `out` read into it at once (one command
/// for a song's 8 KB piece), a partial first or last sector through the
/// scratch.
#[inline(never)]
fn part_direct<D: BlockDevice>(
    mut card: D,
    lba: u32,
    offset: u64,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    const S: usize = 512;
    let (mut at, mut off) = (0usize, offset);
    while at < out.len() {
        let sector = lba + (off / S as u64) as u32;
        let in_sec = (off % S as u64) as usize;
        let left = out.len() - at;
        if in_sec == 0 && left >= S {
            let n = left / S * S;
            card.read_blocks(sector, &mut out[at..at + n])
                .map_err(|_| "not readable")?;
            at += n;
            off += n as u64;
            continue;
        }
        let n = left.min(S - in_sec);
        crate::cardread::with(|scratch| {
            card.read_blocks(sector, &mut scratch[..S])
                .map_err(|_| "not readable")?;
            out[at..at + n].copy_from_slice(&scratch[in_sec..in_sec + n]);
            Ok::<(), &'static str>(())
        })?;
        at += n;
        off += n as u64;
    }
    Ok(at)
}

/// File `n` of `kind`'s list into `out`: its length. A vCard or a
/// calendar is read whole (a part of one would lose people); a picture or
/// a text file a piece at a time from `offset`, after four bytes of the
/// file's size (little-endian), so a camera's 4 MB file is read in the
/// pieces its reader asks for.
///
/// # Errors
/// The card not readable, no such file, or a whole file bigger than `out`.
#[optimize(size)]
#[inline(never)]
pub fn read<D: BlockDevice>(
    card: D,
    start: u32,
    kind: &[u8],
    n: usize,
    offset: u64,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let mut path = [0u8; PATH];
    let found = find(&mut vol, kind, n, &mut path);
    let (len, size) = found.ok_or("no such file")?;
    let piece = in_pieces(kind);
    let (head, offset) = if piece {
        let s = u32::try_from(size).unwrap_or(u32::MAX).to_le_bytes();
        out.get_mut(..4).ok_or("no room")?.copy_from_slice(&s);
        (4, offset.min(size))
    } else if size > out.len() as u64 || offset != 0 {
        return Err("too big to read");
    } else {
        (0, 0)
    };
    let want = (size - offset).min((out.len() - head) as u64);
    let path = core::str::from_utf8(&path[..len]).map_err(|_| "a name that isn't text")?;
    crate::cardread::with(|scratch| {
        let mut at = head;
        if want > 0 {
            vol.read_range(path, offset, want, scratch, &mut |c| {
                if let Some(o) = out.get_mut(at..at + c.len()) {
                    o.copy_from_slice(c);
                }
                at += c.len();
            })
            .map_err(|_| "not readable")?;
        }
        Ok(at.min(out.len()))
    })
}

/// `len` bytes from `offset` of the first of `paths` that is on the card,
/// into `out` (a game's picture, R682): which of them.
///
/// # Errors
/// None there, or not readable, or no such piece in it.
#[optimize(size)]
pub fn piece_of<D: BlockDevice>(
    card: D,
    start: u32,
    paths: &[&str],
    offset: u64,
    len: usize,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let out = out.get_mut(..len).ok_or("no room")?;
    crate::cardread::with(|scratch| {
        for (which, path) in paths.iter().enumerate() {
            let mut at = 0;
            let read = vol.read_range(path, offset, len as u64, scratch, &mut |c| {
                if let Some(o) = out.get_mut(at..at + c.len()) {
                    o.copy_from_slice(c);
                }
                at += c.len();
            });
            if read.is_ok() && at == len {
                return Ok(which);
            }
        }
        Err("no such picture")
    })
}

/// Whether `name` is one an app may write: letters, digits, spaces and
/// `_ . -`, one of [`WRITABLE`]'s kinds, no folder, no `..`.
#[must_use]
#[optimize(size)]
pub fn name_ok(name: &[u8]) -> bool {
    (4..=40).contains(&name.len())
        && name
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || b" _.-".contains(c))
        && !name.starts_with(b".")
        && !name.ends_with(b" ")
        && !name.windows(2).any(|w| w == b"..")
        && WRITABLE
            .iter()
            .any(|e| name.len() > e.len() && name[name.len() - e.len()..].eq_ignore_ascii_case(e))
}

/// `data` kept as the card's `RetroPane/name` (in place of one of that
/// name); `scratch` holds [`SCRATCH`] bytes and a piece of 512 or more.
///
/// # Errors
/// As [`put_from`].
#[optimize(size)]
pub fn put<D: BlockDevice>(
    card: D,
    start: u32,
    name: &[u8],
    data: &[u8],
    scratch: &mut [u8],
) -> Result<(), &'static str> {
    if scratch.len() < SCRATCH + 512 {
        return Err("no room");
    }
    let (scratch, piece) = scratch.split_at_mut(SCRATCH);
    put_from(
        card,
        start,
        name,
        data.len(),
        scratch,
        piece,
        &mut |at, out| {
            let n = out.len().min(data.len().saturating_sub(at));
            out[..n].copy_from_slice(&data[at..at + n]);
            n
        },
    )
}

/// A file of `len` bytes kept as the card's `RetroPane/name` (in place of
/// one of that name), its bytes taken from `fill` (from `at` into `out`:
/// how many) a `piece` at a time and staged on the card, linked only once
/// whole: an app that runs short or a pulled card leaves the old file as
/// it was. `scratch` holds [`SCRATCH`] bytes, `piece` 512 or more.
///
/// # Errors
/// A name [`name_ok`] refuses, over [`WRITE_MAX`], the card not readable
/// or full, or the app's bytes ending short.
#[optimize(size)]
#[inline(never)]
pub fn put_from<D: BlockDevice>(
    card: D,
    start: u32,
    name: &[u8],
    len: usize,
    scratch: &mut [u8],
    piece: &mut [u8],
    fill: &mut dyn FnMut(usize, &mut [u8]) -> usize,
) -> Result<(), &'static str> {
    if !name_ok(name) {
        return Err("not a name an export may have");
    }
    put_as(card, start, DIR, name, len, scratch, piece, fill)
}

/// [`put_from`]'s writing, for a name already known good (an app's,
/// checked; or one the OS made itself: a kept cover's).
#[optimize(size)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn put_as<D: BlockDevice>(
    card: D,
    start: u32,
    dir: &str,
    name: &[u8],
    len: usize,
    scratch: &mut [u8],
    piece: &mut [u8],
    fill: &mut dyn FnMut(usize, &mut [u8]) -> usize,
) -> Result<(), &'static str> {
    if len > WRITE_MAX || name.len() > 40 {
        return Err("too big to write");
    }
    // Whole sectors a piece (the last one's tail zero).
    let whole_len = piece.len() / 512 * 512;
    if whole_len == 0 {
        return Err("no room");
    }
    let piece = &mut piece[..whole_len];
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    put_on(
        &mut vol,
        dir,
        name,
        len,
        scratch,
        piece,
        &mut |_, at, out| fill(at, out),
    )
}

/// R763: the songs `songs` (numbers of the card's song list, in order)
/// kept as the playlist `RetroPane/name` (an M3U8: UTF-8, each song's path
/// from the playlist's own folder, `../Music/Album/song.mp3`, as every PC
/// player reads it). `out` is the room: the text, then the writing's.
///
/// # Errors
/// A name an app may not write, the card not readable or full, no room.
#[optimize(size)]
#[inline(never)]
pub fn playlist_save<D: BlockDevice>(
    card: D,
    start: u32,
    name: &[u8],
    songs: &[u8],
    out: &mut [u8],
) -> Result<(), &'static str> {
    if !name_ok(name) || !name.ends_with(b".m3u8") || songs.len() > LIST_MAX {
        return Err("not a name a playlist may have");
    }
    // a slot per song (its line where the walk meets it), then packed
    const SLOT: usize = PATH + 4;
    const HEAD: &[u8] = b"#EXTM3U\n";
    let text_max = HEAD.len() + songs.len() * SLOT;
    if out.len() < text_max + SCRATCH + 4096 {
        return Err("no room");
    }
    let (text, rest) = out.split_at_mut(text_max);
    let (scratch, piece) = rest.split_at_mut(SCRATCH);
    let mut lens = [0u16; LIST_MAX];
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    {
        let slots = &mut text[HEAD.len()..];
        each(&mut vol, b"mus", &mut |k, dir, file, _, _| {
            for (i, _) in songs
                .iter()
                .enumerate()
                .filter(|(_, s)| usize::from(**s) == k)
            {
                let line = &mut slots[i * SLOT..(i + 1) * SLOT];
                let mut at = 3;
                line[..3].copy_from_slice(b"../");
                if !dir.is_empty() {
                    line[at..at + dir.len()].copy_from_slice(dir.as_bytes());
                    line[at + dir.len()] = b'/';
                    at += dir.len() + 1;
                }
                line[at..at + file.len()].copy_from_slice(file);
                line[at + file.len()] = b'\n';
                lens[i] = (at + file.len() + 1) as u16;
            }
        });
    }
    text[..HEAD.len()].copy_from_slice(HEAD);
    let mut at = HEAD.len();
    for (i, &n) in lens[..songs.len()].iter().enumerate() {
        let from = HEAD.len() + i * SLOT;
        text.copy_within(from..from + usize::from(n), at);
        at += usize::from(n);
    }
    let whole = piece.len() / 512 * 512;
    put_on(
        &mut vol,
        DIR,
        name,
        at,
        scratch,
        &mut piece[..whole],
        &mut |_, from, o| {
            let n = o.len().min(at.saturating_sub(from));
            o[..n].copy_from_slice(&text[from..from + n]);
            n
        },
    )
}

/// R763: playlist `n` of the card's (`RetroPane`'s and `Music`'s M3U
/// files) as the songs it names: each line's file looked up in the card's
/// song list by its name (a PC's playlist names `..\\Music\\x.mp3`,
/// `x.mp3` or a whole path: only the last part counts, case ignored), the
/// numbers into `out`; how many. A song the card lacks is left out.
///
/// # Errors
/// The card not readable, or no such playlist.
#[optimize(size)]
#[inline(never)]
pub fn playlist_songs<D: BlockDevice>(
    card: D,
    start: u32,
    n: usize,
    text: &mut [u8],
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let mut path = [0u8; PATH];
    let (plen, size) = find(&mut vol, b"pls", n, &mut path).ok_or("no such playlist")?;
    let path = core::str::from_utf8(&path[..plen]).map_err(|_| "a name that isn't text")?;
    let want = size.min(text.len() as u64);
    let len = crate::cardread::with(|scratch| {
        let mut at = 0;
        vol.read_range(path, 0, want, scratch, &mut |c| {
            if let Some(o) = text.get_mut(at..at + c.len()) {
                o.copy_from_slice(c);
            }
            at += c.len();
        })
        .map_err(|_| "not readable")?;
        Ok::<usize, &'static str>(at.min(text.len()))
    })?;
    let text = &text[..len];
    let lines = || {
        text.split(|&c| c == b'\n')
            .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
            .filter(|l| !l.is_empty() && l[0] != b'#')
            .map(|l| {
                l.iter()
                    .rposition(|&c| c == b'/' || c == b'\\')
                    .map_or(l, |at| &l[at + 1..])
            })
    };
    // the list's order: each line's song found by one walk of the card
    let mut nums = [u8::MAX; LIST_MAX];
    each(&mut vol, b"mus", &mut |k, _, file, _, _| {
        for (i, l) in lines().enumerate().take(LIST_MAX) {
            if nums[i] == u8::MAX && l.eq_ignore_ascii_case(file) {
                nums[i] = k as u8;
            }
        }
    });
    let mut got = 0;
    for &k in nums.iter().take(lines().count().min(LIST_MAX)) {
        if k != u8::MAX && got < out.len() {
            out[got] = k;
            got += 1;
        }
    }
    Ok(got)
}

/// A check of a file's folder and name: why it may not be written.
type NameCheck<'f> = dyn Fn(&str, &[u8]) -> Result<(), &'static str> + 'f;

/// File `n` of `kind` on a mounted card: its path, removed if `ok` says
/// it may be (one mount, one copy of the card's code: R763).
#[optimize(size)]
fn drop_on<D: BlockDevice>(
    card: D,
    start: u32,
    kind: &[u8],
    n: usize,
    ok: &NameCheck<'_>,
) -> Result<(), &'static str> {
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let mut path = [0u8; PATH];
    let (len, _) = find(&mut vol, kind, n, &mut path).ok_or("no such file")?;
    let path = core::str::from_utf8(&path[..len]).map_err(|_| "a name that isn't text")?;
    let name = path.rsplit('/').next().unwrap_or(path).as_bytes();
    ok(path, name)?;
    vol.remove(path).map_err(|_| "not deleted")
}

/// R763: the song's ReplayGain from its tags (any format the library
/// reads); none said, its line in LegacySync's list ([`LEVELS`], R939);
/// neither, [`rp_mp3::id3::Gain::NONE`]. And its title from the same read,
/// its file's name without its ending when it has none (R136: the standby
/// clock's line). `level`: its loudness wanted, else the list isn't read.
#[optimize(size)]
pub fn name_and_gain<D: BlockDevice>(
    card: &mut D,
    start: u32,
    file: &Opened,
    level: bool,
) -> (rp_mp3::id3::Text, rp_mp3::id3::Gain) {
    // (through [`part`], straight to the song: each small read had looked
    // its name up again and followed the FAT from the song's start)
    let tags = tags_of(file.size, &mut |at, out| {
        part(&mut *card, start, file, at, out).unwrap_or(0)
    });
    let path = &file.path[..file.len];
    let name = path
        .iter()
        .rposition(|&c| c == b'/')
        .map_or(path, |at| &path[at + 1..]);
    let title = if tags.title.is_empty() {
        let end = name.iter().rposition(|&c| c == b'.');
        rp_mp3::id3::Text::from_utf8(&name[..end.unwrap_or(name.len())])
    } else {
        tags.title
    };
    if level && tags.gain.track == rp_mp3::id3::Gain::NONE.track {
        (title, listed_gain(&mut *card, start, name))
    } else {
        (title, tags.gain)
    }
}

/// [`name_and_gain`]'s gain alone.
#[cfg(test)]
fn gain_of<D: BlockDevice>(card: &mut D, start: u32, file: &Opened) -> rp_mp3::id3::Gain {
    name_and_gain(card, start, file, true).1
}

/// R939: LegacySync's list of the card's songs' loudness, beside them (the files never
/// rewritten; its dot keeps it out of the PC's copy of Music, as the mirror skips such
/// names): a line a song, its file name, a tab, its gain to Spotify's level (-14 LUFS)
/// in hundredths of a dB, a tab, its true peak in thousandths of full scale.
pub const LEVELS: &str = "Music/.levels.txt";

/// R939: song `name`'s line in [`LEVELS`] as its ReplayGain tags would say
/// it (track and album alike), so the tags' own path plays it, capped at
/// its peak; the list or the line missing, [`rp_mp3::id3::Gain::NONE`].
/// Read a piece at a time: no buffer for the whole list.
#[optimize(size)]
#[inline(never)]
pub fn listed_gain<D: BlockDevice>(card: D, start: u32, name: &[u8]) -> rp_mp3::id3::Gain {
    let mut g = rp_mp3::id3::Gain::NONE;
    let Ok(mut vol) = AnyVolume::mount(card, start) else {
        return g;
    };
    let mut line = [0u8; 200];
    let mut n = 0usize;
    let _ = crate::cardread::with(|scratch| {
        vol.read_range(LEVELS, 0, 256 * 1024, scratch, &mut |c| {
            for &b in c {
                if b == b'\n' {
                    if let Some(x) = line.get(..n).and_then(|l| level_line(l, name)) {
                        g = x;
                    }
                    n = 0;
                } else {
                    if let Some(at) = line.get_mut(n) {
                        *at = b;
                    }
                    n += 1;
                }
            }
        })
    });
    if let Some(x) = line.get(..n).and_then(|l| level_line(l, name)) {
        g = x;
    }
    g
}

/// One line of [`LEVELS`]: its gain if it names `name` (case ignored, as
/// FAT holds names).
#[must_use]
pub fn level_line(l: &[u8], name: &[u8]) -> Option<rp_mp3::id3::Gain> {
    let l = l.strip_suffix(b"\r").unwrap_or(l);
    let mut f = l.split(|&c| c == b'\t');
    let (file, gain, peak) = (f.next()?, f.next()?, f.next()?);
    if !file.eq_ignore_ascii_case(name) {
        return None;
    }
    let num = |s: &[u8]| core::str::from_utf8(s).ok()?.trim().parse::<i32>().ok();
    let gain = num(gain)?.clamp(-2400, 1200) as i16;
    let peak = num(peak)?.clamp(1, 65535) as u16;
    Some(rp_mp3::id3::Gain {
        track: gain,
        album: gain,
        track_peak: peak,
        album_peak: peak,
    })
}

/// The folder the card's games are in (the ports folder,
/// 2026-11-15: `Ports\<game>` at the card's root).
const PORTS: &str = "Ports";
/// Where a game being deleted lies, at the card's root, its name after
/// ([`port_drop`]): out of `Ports` whole before any of it is deleted.
pub const GOING: &str = "Deleting ";
/// A game's folder name read or deleted at most (Settings' question's
/// room: "0 " and the name in 64 bytes).
pub const PORT_NAME_MAX: usize = 60;
/// Entries a [`port_drop`] question takes away at most (each a sector or
/// two written: a question stays well under a second, and the image's
/// loop, the music among it, carries on between them).
pub const PORT_DROP_STEP: usize = 16;

/// Whether `name` can be a game's folder here: a plain name, never a
/// path, never `.` or `..`.
fn port_name_ok(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= PORT_NAME_MAX
        && name != b"."
        && name != b".."
        && !name.iter().any(|&c| c == b'/' || c == b'\\' || c == 0)
}

/// Settings' Remove programs (Windows Mobile 5's Remove Programs): the
/// games on the card, the folders in `Ports`, a name a line ("" when the
/// card has no `Ports`).
///
/// # Errors
/// The card not readable.
#[optimize(size)]
pub fn ports<D: BlockDevice>(card: D, start: u32, out: &mut [u8]) -> Result<usize, &'static str> {
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let mut n = 0;
    let mut add = |name: &[u8]| {
        if port_name_ok(name) && n + name.len() < out.len() {
            out[n..n + name.len()].copy_from_slice(name);
            out[n + name.len()] = b'\n';
            n += name.len() + 1;
        }
    };
    let r = vol.list(PORTS, &mut |name, dir, _| {
        if dir {
            add(name);
        }
    });
    if !matches!(r, Ok(()) | Err(Error::NotFound)) {
        return Err("the card not readable");
    }
    // a delete cut short: listed again, so its DELETE finishes it
    vol.list("", &mut |name, dir, _| {
        if let Some(g) = name.strip_prefix(GOING.as_bytes()).filter(|_| dir) {
            add(g);
        }
    })
    .map_err(|_| "the card not readable")?;
    Ok(n)
}

/// Game `name`'s folder taken away: first moved out of `Ports` whole (one
/// rename, to [`GOING`]`<name>` at the card's root), then emptied deepest
/// first, at most `step` entries this call: whether it is gone (asked
/// again until then), and how many entries went. Only ever
/// `Ports/<name>` or its moved folder.
///
/// Windows Mobile's Remove Programs ran the CAB's uninstall list; a port
/// here is its folder (nothing of it lives anywhere else), so its folder
/// is the whole of it. The first version deleted inside `Ports` a piece a
/// question, and a question never asked again (the page closed) left half
/// a game there: Half-Life with its maps and none of its loose files
/// (kit os-0043, R851, R853). Ours moves the folder first: rp-fat's
/// rename leaves the old name or the new, never neither, so a game is in
/// `Ports` whole or not at all; what is left of a cut delete lies in
/// [`GOING`]`<name>`, listed by [`ports`] so the next DELETE finishes it.
/// A cut inside the rename itself (both names on one folder) is refused,
/// never deleted through.
///
/// # Errors
/// A name that can't be a game's folder, the card not readable, both
/// names there (a cut rename: the card wants checking), or an entry that
/// won't go.
#[optimize(size)]
pub fn port_drop<D: BlockDevice>(
    card: D,
    start: u32,
    name: &[u8],
    step: usize,
) -> Result<(bool, usize), &'static str> {
    if !port_name_ok(name) {
        return Err("not a game's folder");
    }
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let mut path = [0u8; 256];
    // Ports/<name>, and where it goes: GOING<name> at the root
    let mut from = [0u8; PORTS.len() + 1 + PORT_NAME_MAX];
    let from_n = PORTS.len() + 1 + name.len();
    from[..PORTS.len()].copy_from_slice(PORTS.as_bytes());
    from[PORTS.len()] = b'/';
    from[PORTS.len() + 1..from_n].copy_from_slice(name);
    let base = GOING.len() + name.len();
    path[..GOING.len()].copy_from_slice(GOING.as_bytes());
    path[GOING.len()..base].copy_from_slice(name);
    let bad = |_| "a name that isn't text";
    let from_s = core::str::from_utf8(&from[..from_n]).map_err(bad)?;
    let going = core::str::from_utf8(&path[..base]).map_err(bad)?;
    let here = {
        let mut is_dir = |p: &str| match vol.list(p, &mut |_, _, _| {}) {
            Ok(()) => Ok(true),
            Err(Error::NotFound) => Ok(false),
            Err(_) => Err("the card not readable"),
        };
        (is_dir(from_s)?, is_dir(going)?)
    };
    match here {
        (true, true) => return Err("cut while it moved: the card wants checking"),
        (true, false) => {
            let mut scratch = [0u8; 512];
            vol.rename(from_s, going, &mut scratch)
                .map_err(|_| "not moved out of Ports")?;
        }
        (false, false) => return Ok((true, 0)),
        (false, true) => {}
    }
    let mut len = base;
    let mut done = 0;
    while done < step {
        let here = core::str::from_utf8(&path[..len]).map_err(|_| "a name that isn't text")?;
        // The folder's first entry.
        let mut first = [0u8; NAME_MAX];
        let mut first_n = 0;
        let mut first_dir = false;
        let mut long = false;
        match vol.list(here, &mut |e, dir, _| {
            if first_n == 0 && !long && e != b"." && e != b".." {
                if e.len() > NAME_MAX {
                    long = true;
                } else {
                    first[..e.len()].copy_from_slice(e);
                    first_n = e.len();
                    first_dir = dir;
                }
            }
        }) {
            Ok(()) => {}
            Err(Error::NotFound) if len == base => return Ok((true, done)),
            Err(_) => return Err("the card not readable"),
        }
        if long {
            return Err("a name too long to take away");
        }
        if first_n == 0 {
            // Empty: the folder itself, then up a level.
            vol.remove(here).map_err(|_| "not deleted")?;
            done += 1;
            if len == base {
                return Ok((true, done));
            }
            len = path[..len].iter().rposition(|&c| c == b'/').unwrap_or(base);
            continue;
        }
        if len + 1 + first_n > path.len() {
            return Err("a folder too deep to take away");
        }
        path[len] = b'/';
        path[len + 1..len + 1 + first_n].copy_from_slice(&first[..first_n]);
        if first_dir {
            len += 1 + first_n;
            continue;
        }
        let file = core::str::from_utf8(&path[..len + 1 + first_n])
            .map_err(|_| "a name that isn't text")?;
        vol.remove(file).map_err(|_| "not deleted")?;
        done += 1;
    }
    Ok((false, done))
}

/// R763: song `n` of the card's list deleted from the card (Windows Media
/// Player's Delete from Library and Device; the user asked and confirmed).
/// Only a song (a file of the player's kinds) is ever removed.
///
/// # Errors
/// The card not readable, no such song, or not removed.
#[optimize(size)]
pub fn song_drop<D: BlockDevice>(card: D, start: u32, n: usize) -> Result<(), &'static str> {
    drop_on(card, start, b"mus", n, &|_, name| {
        if is_kind(name, b"mus") {
            Ok(())
        } else {
            Err("not a song")
        }
    })
}

/// R763: playlist `n` of the card's taken away (only one this OS wrote,
/// in `RetroPane`: a PC's own playlists are the PC's to delete).
///
/// # Errors
/// The card not readable, no such playlist, or one not ours.
#[optimize(size)]
pub fn playlist_drop<D: BlockDevice>(card: D, start: u32, n: usize) -> Result<(), &'static str> {
    drop_on(card, start, b"pls", n, &|path, name| {
        if path.starts_with("RetroPane/") && name_ok(name) {
            Ok(())
        } else {
            Err("not a playlist this OS made")
        }
    })
}

/// What [`put_on`] fills its pieces with: the volume, where, and the room.
type VolFill<'a, D> = dyn FnMut(&mut AnyVolume<D>, usize, &mut [u8]) -> usize + 'a;

/// [`put_as`] on a mounted volume, `fill` given the volume too (so a
/// file of the card can be the source: [`keep_cover_from`]). `piece` is
/// whole sectors.
#[optimize(size)]
fn put_on<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    dir: &str,
    name: &[u8],
    len: usize,
    scratch: &mut [u8],
    piece: &mut [u8],
    fill: &mut VolFill<'_, D>,
) -> Result<(), &'static str> {
    // The folder made when missing, its parents first (`RetroPane`, then
    // `RetroPane/covers`).
    for (at, _) in dir.match_indices('/').chain([(dir.len(), "")]) {
        let up = dir.get(..at).unwrap_or(dir);
        let made = match &mut *vol {
            AnyVolume::Fat(v) => v.mkdir(up, scratch),
            AnyVolume::ExFat(v) => v.mkdir(up, scratch),
        };
        match made {
            Ok(()) | Err(Error::Exists) => {}
            Err(Error::NoRoom | Error::Fragmented) => return Err("the card is full"),
            Err(_) => return Err("the folder not made"),
        }
    }
    let mut path = [0u8; PATH];
    if dir.len() + 1 + name.len() > path.len() {
        return Err("a path too long");
    }
    path[..dir.len()].copy_from_slice(dir.as_bytes());
    path[dir.len()] = b'/';
    path[dir.len() + 1..dir.len() + 1 + name.len()].copy_from_slice(name);
    let path = core::str::from_utf8(&path[..dir.len() + 1 + name.len()]).map_err(|_| "no name")?;
    let says = |e| match e {
        Error::NoRoom | Error::Fragmented => "the card is full",
        _ => "not written",
    };
    if len == 0 {
        // No run to stage: an empty file made whole.
        return vol.put(path, &[], scratch).map(|_| ()).map_err(says);
    }
    let staged = vol.stage(path, len, scratch).map_err(says)?;
    let mut at = 0;
    while at < len {
        let want = (len - at).min(piece.len());
        let mut got = 0;
        while got < want {
            let k = fill(&mut *vol, at + got, &mut piece[got..want]);
            if k == 0 {
                break;
            }
            got += k;
        }
        if got != want {
            // Never linked: the old file (if any) stays.
            return Err("the app's file was short");
        }
        let whole = want.div_ceil(512) * 512;
        piece[want..whole].fill(0);
        let sector = u32::try_from(at / 512).map_err(|_| "too big to write")?;
        vol.stage_write(&staged, sector, &piece[..whole])
            .map_err(says)?;
        at += want;
    }
    vol.commit(path, staged, scratch).map(|_| ()).map_err(says)
}

/// The folder kept covers lie in: apart from `RetroPane` itself, so the
/// Pictures page's list (the card's root and `RetroPane`) never shows an
/// album's cover as one of the user's pictures.
pub const COVERS: &str = "RetroPane/covers";
/// The largest cover kept or served (a 1,200-pixel JPEG is about 300 KB).
pub const COVER_MAX: usize = 512 * 1024;

/// Where a picture's reading has got to: the bytes as they lie, the plain
/// bytes they made, and whether the last was 0xFF (unsynchronised bytes).
#[derive(Clone, Copy, Default)]
struct Cursor {
    raw: u32,
    plain: u32,
    ff: bool,
}

/// A song's cover on the card: in the song's own file, or the one kept
/// for its album.
#[derive(Clone, Copy)]
struct Pic {
    file: Opened,
    at: u64,
    raw: u32,
    unsync: bool,
    kind: Kind,
    kept: bool,
    /// Its plain bytes' count, and where the last piece served began.
    len: u32,
    mark: Cursor,
    /// An Ogg song's cover (R760): base64 in its comment packet.
    ogg: Option<OggPic>,
}

/// An Ogg song's cover as it lies (R760): a `METADATA_BLOCK_PICTURE`
/// comment, FLAC's picture block in base64, inside the comment packet,
/// which runs over pages. Decoded byte `i` is in the text's four
/// characters from `4 * (i / 3)`, so any piece is reached directly; the
/// page last read is kept, so pieces asked in order cost a page header
/// each, never a walk from the start.
#[derive(Clone, Copy)]
struct OggPic {
    serial: u32,
    /// The packet's first page's header.
    first: u64,
    /// The text's first character (the packet's place), and the decoded
    /// bytes of the block before the picture's.
    text: u64,
    skip: u32,
    mark: PageMark,
}

/// The page an Ogg packet was last read from: its body's place in the
/// file, the packet's place where that body starts, the packet's bytes on
/// it, and the next page's header.
#[derive(Clone, Copy, Default)]
struct PageMark {
    body: u64,
    pk: u64,
    len: u32,
    next: u64,
}

impl OggPic {
    /// The packet's bytes from `pos` into `out`: how many (short at the
    /// file's end or a page that isn't one).
    fn packet(
        &mut self,
        read: &mut dyn FnMut(u64, &mut [u8]) -> usize,
        mut pos: u64,
        out: &mut [u8],
    ) -> usize {
        use rp_vorbis::ogg;
        if self.mark.next == 0 || pos < self.mark.pk {
            // from the start: an empty page before the first
            self.mark = PageMark {
                next: self.first,
                ..PageMark::default()
            };
        }
        let mut got = 0;
        let mut pages = 0;
        while got < out.len() {
            let end = self.mark.pk + u64::from(self.mark.len);
            if pos >= end {
                pages += 1;
                if pages > 4096 {
                    break;
                }
                let mut h = [0u8; 27 + 255];
                let at = self.mark.next;
                let n = read(at, &mut h);
                let Some(p) = ogg::page(&h[..n]) else {
                    break;
                };
                self.mark.next = at + (p.head + p.body) as u64;
                if p.serial != self.serial {
                    continue;
                }
                let mut len = 0u32;
                for &l in ogg::lacing(&h[..n]) {
                    len += u32::from(l);
                    if l < 255 {
                        break;
                    }
                }
                self.mark.pk = end;
                self.mark.body = at + p.head as u64;
                self.mark.len = len;
                continue;
            }
            let k = ((end - pos) as usize).min(out.len() - got);
            let r = read(
                self.mark.body + (pos - self.mark.pk),
                &mut out[got..got + k],
            );
            if r == 0 {
                break;
            }
            got += r;
            pos += r as u64;
        }
        got
    }

    /// The picture block's decoded bytes from `i` into `out`: how many
    /// (short where the text ends or isn't base64).
    fn bytes(
        &mut self,
        read: &mut dyn FnMut(u64, &mut [u8]) -> usize,
        i: u64,
        out: &mut [u8],
    ) -> usize {
        fn val(c: u8) -> Option<u32> {
            Some(u32::from(match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            }))
        }
        let mut chars = [0u8; 512];
        let mut n = 0;
        while n < out.len() {
            let at = i + n as u64;
            let within = (at % 3) as usize;
            let groups = (out.len() - n + within).div_ceil(3).min(chars.len() / 4);
            let got = self.packet(read, self.text + 4 * (at / 3), &mut chars[..4 * groups]) / 4;
            if got == 0 {
                break;
            }
            for q in 0..got {
                let c = &chars[4 * q..4 * q + 4];
                let (Some(a), Some(b)) = (val(c[0]), val(c[1])) else {
                    return n;
                };
                let (x, y) = (val(c[2]), val(c[3]));
                let w = a << 18 | b << 12 | x.unwrap_or(0) << 6 | y.unwrap_or(0);
                // "=" ends the text: one or two bytes in its group
                let valid = 1 + usize::from(x.is_some()) + usize::from(x.is_some() && y.is_some());
                for k in if q == 0 { within } else { 0 }..valid {
                    if n == out.len() {
                        return n;
                    }
                    out[n] = (w >> (16 - 8 * k)) as u8;
                    n += 1;
                }
                if valid < 3 {
                    return n;
                }
            }
        }
        n
    }
}

/// An Ogg song's own cover (R760): its `METADATA_BLOCK_PICTURE` comments
/// read for their picture blocks (the front cover, else the first), the
/// picture's length and what it is; none for any other file.
#[inline(never)]
// cold (parsing, setup): built small (H1 made room, ADR-0005)
#[cfg_attr(target_os = "none", optimize(size))]
fn ogg_cover(read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> Option<(OggPic, u32, Kind)> {
    const KEY: &[u8] = b"METADATA_BLOCK_PICTURE=";
    let pk = OggPacket::second(read)?;
    let mut magic = [0u8; 8];
    pk.read(read, 0, &mut magic);
    let mut c = match &magic {
        b"OpusTags" => 8u64,
        m if &m[..7] == b"\x03vorbis" => 7,
        _ => return None,
    };
    let word = |pk: &OggPacket, read: &mut dyn FnMut(u64, &mut [u8]) -> usize, at: u64| {
        let mut b = [0u8; 4];
        (pk.read(read, at, &mut b) == 4).then(|| u32::from_le_bytes(b))
    };
    c += 4 + u64::from(word(&pk, read, c)?);
    let count = word(&pk, read, c)?.min(512);
    c += 4;
    let mut best: Option<(OggPic, u32, Kind)> = None;
    for _ in 0..count {
        let n = word(&pk, read, c)?;
        let mut key = [0u8; KEY.len()];
        let k = pk.read(read, c + 4, &mut key[..(n as usize).min(KEY.len())]);
        if k == KEY.len() && key.eq_ignore_ascii_case(KEY) {
            let text_len = u64::from(n) - KEY.len() as u64;
            let mut o = OggPic {
                serial: pk.serial,
                first: pk.first,
                text: c + 4 + KEY.len() as u64,
                skip: 0,
                mark: PageMark::default(),
            };
            let be = |o: &mut OggPic, read: &mut dyn FnMut(u64, &mut [u8]) -> usize, at: u64| {
                let mut b = [0u8; 4];
                (o.bytes(read, at, &mut b) == 4).then(|| u32::from_be_bytes(b))
            };
            // type, MIME, description, four words of size, then data
            if let (Some(ptype), Some(mime)) = (be(&mut o, read, 0), be(&mut o, read, 4))
                && mime <= 256
                && let Some(desc) = be(&mut o, read, 8 + u64::from(mime))
                && desc <= 65_536
            {
                let at = 8 + u64::from(mime) + 4 + u64::from(desc) + 16;
                let mut m = [0u8; 4];
                if let Some(len) = be(&mut o, read, at)
                    && 4 * (at + 4 + u64::from(len)).div_ceil(3) <= text_len + 3
                    && o.bytes(read, at + 4, &mut m) == 4
                    && let Some(kind) = rp_mp3::id3::kind_of(&m)
                    && (best.is_none() || ptype == 3)
                {
                    o.skip = (at + 4) as u32;
                    o.mark = PageMark::default();
                    best = Some((o, len, kind));
                    if ptype == 3 {
                        break;
                    }
                }
            }
        }
        c += 4 + u64::from(n);
    }
    best
}

/// Where one song's cover lies on the card.
#[derive(Clone, Copy)]
struct Place {
    /// The first sector of the file holding it, and its start in that file.
    lba: u32,
    at: u32,
    /// Its bytes; none: looked for, and the song has no cover.
    len: u32,
    /// The song's number and one (0: nothing known).
    song: u16,
}

impl Place {
    const NONE: Self = Self {
        lba: 0,
        at: 0,
        len: 0,
        song: 0,
    };
}

/// Where the covers of the songs lately listed or shown lie (R801): the
/// library's own read ([`library`]) passes each song's tag and says where
/// its picture is, so a cover is then read with no mount, no folder walked
/// and no tag read again (41 ms a cover on the X51v, 76 to 144 for a song
/// with none, today-0139). Sixteen bytes a song where Windows Media Player
/// and Android keep a database of pictures beside the songs.
pub struct Places {
    at: [Place; PLACES],
}

/// One for each song a card's list can name ([`LIST_MAX`]): at 64, two
/// albums whose first songs lay 64 apart took each other's (R1067).
const PLACES: usize = 256;
const _: () = assert!(PLACES >= LIST_MAX);

impl Places {
    /// Nothing known.
    pub const NEW: Self = Self {
        at: [Place::NONE; PLACES],
    };

    /// [`Self::NEW`] made in `slot`, a place at a time (its kilobyte never
    /// on the maker's stack: rp-today's `main` makes it in the RAM pool).
    #[inline(never)]
    pub fn make(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Places { at: @each Place::NONE })
    }

    /// The card's songs or covers changed: nothing known of them any more.
    pub fn clear(&mut self) {
        self.at.fill(Place::NONE);
    }

    /// R1067: song `n`'s place forgotten if it is a big cover's
    /// ([`BIG_COVER`]) from its tag, so the small copy kept for its album is
    /// looked for; `true` if it was. Once a listing: it is found then.
    pub fn big_forgotten(&mut self, n: usize) -> bool {
        let p = &mut self.at[n % PLACES];
        let big = usize::from(p.song) == n + 1 && p.len > BIG_COVER;
        if big {
            *p = Place::NONE;
        }
        big
    }

    /// R1067: song `n`'s album has another cover now: `n`'s place, every
    /// song's that shared it (the kept picture replaced), and those found
    /// to have none, looked for again. The rest lie where they lay.
    pub fn album_changed(&mut self, n: usize) {
        let p = self.at[n % PLACES];
        // (not known: any kept picture may be the one replaced)
        if usize::from(p.song) != n + 1 {
            return self.clear();
        }
        for q in &mut self.at {
            if q.len == 0 || (p.len != 0 && q.lba == p.lba) {
                *q = Place::NONE;
            }
        }
    }

    fn put(&mut self, song: usize, place: Option<(u32, u64, u32)>) {
        let slot = &mut self.at[song % PLACES];
        *slot = Place::NONE;
        if let Some((lba, at, len)) = place
            && let (Ok(at), Ok(k)) = (u32::try_from(at), u16::try_from(song + 1))
        {
            *slot = Place {
                lba,
                at,
                len,
                song: k,
            };
        }
    }

    /// Song `n` found the long way: its cover's place kept, or that it has
    /// none. One that can't be read straight off the card (its file in
    /// pieces, or its bytes stuffed or coded) isn't.
    pub fn keep(&mut self, n: usize, song: &Song) {
        self.put(
            n,
            match &song.pic {
                None => Some((0, 0, 0)),
                Some(p) if p.file.lba != 0 && !p.unsync && p.ogg.is_none() && p.len != 0 => {
                    Some((p.file.lba, p.at, p.len))
                }
                Some(_) => None,
            },
        );
    }

    /// [`cover_piece`] of song `n` if its cover's place is known.
    ///
    /// # Errors
    /// As [`cover_piece`].
    pub fn piece<D: BlockDevice>(
        &self,
        card: D,
        n: usize,
        offset: u32,
        out: &mut [u8],
    ) -> Option<Result<usize, &'static str>> {
        let p = self.at[n % PLACES];
        if usize::from(p.song) != n + 1 {
            return None;
        }
        if p.len == 0 {
            return Some(Err("no cover"));
        }
        let (size, data) = out.split_first_chunk_mut::<4>()?;
        *size = p.len.to_le_bytes();
        let room = (p.len.saturating_sub(offset) as usize).min(data.len());
        if room == 0 {
            return Some(Ok(4));
        }
        let at = u64::from(p.at) + u64::from(offset);
        Some(part_direct(card, p.lba, at, &mut data[..room]).map(|n| 4 + n))
    }
}

/// A song as its page shows it (R749): its own words, and its cover if
/// the card has one.
#[derive(Clone, Copy)]
pub struct Song {
    /// The song's file.
    pub file: Opened,
    /// Its title, artist and album as tagged.
    pub tags: Tags,
    /// The kept cover's name for its album (`CVxxxxxxxx.jpg`).
    key: [u8; 14],
    pic: Option<Pic>,
}

impl Song {
    /// The cover's length, what it is, and whether it is the kept one
    /// (not the song's own).
    #[must_use]
    pub fn cover(&self) -> Option<(u32, Kind, bool)> {
        self.pic.map(|p| (p.len, p.kind, p.kept))
    }

    /// The name a cover found for this song's album is kept under.
    #[must_use]
    pub fn kept_name(&self) -> &[u8] {
        &self.key
    }

    /// The song's page line: its title, artist and album a line each
    /// (empty when the file says none), then the cover's length, kind
    /// (`J`, `P`, `-`) and place (`S` in the song, `K` kept, `-`).
    pub fn lines(&self, out: &mut [u8]) -> usize {
        let mut n = 0;
        let mut put = |b: &[u8]| {
            if let Some(o) = out.get_mut(n..n + b.len()) {
                o.copy_from_slice(b);
                n += b.len();
            }
        };
        for t in [&self.tags.title, &self.tags.artist, &self.tags.album] {
            put(t.get());
            put(b"\n");
        }
        let mut d = [0u8; 10];
        let (len, kind, place) = match self.cover() {
            Some((len, Kind::Jpeg, kept)) => (len, b"J", if kept { b"K" } else { b"S" }),
            Some((len, Kind::Png, kept)) => (len, b"P", if kept { b"K" } else { b"S" }),
            None => (0, b"-", b"-"),
        };
        let mut k = d.len();
        let mut v = len;
        loop {
            k -= 1;
            d[k] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        put(&d[k..]);
        put(b" ");
        put(kind);
        put(b" ");
        put(place);
        put(b"\n");
        n
    }
}

/// The kept cover's name for an album: `CV`, eight hex digits of a hash
/// of the artist and album as tagged (ASCII letters' case apart; the
/// file's own name when the song says neither), `.jpg`. One name an
/// album, whichever of its songs asks.
fn cover_key(tags: &Tags, file: &Opened) -> [u8; 14] {
    let mut h: u32 = 0x811C_9DC5;
    let mut add = |b: &[u8]| {
        for c in b {
            h = (h ^ u32::from(c.to_ascii_lowercase())).wrapping_mul(0x0100_0193);
        }
        h = (h ^ 0x1F).wrapping_mul(0x0100_0193);
    };
    if tags.artist.is_empty() && tags.album.is_empty() {
        add(file.name());
    } else {
        add(tags.artist.get());
        add(tags.album.get());
    }
    let mut key = *b"CV00000000.jpg";
    for (k, o) in key[2..10].iter_mut().enumerate() {
        *o = b"0123456789abcdef"[(h >> (28 - 4 * k)) as usize & 15];
    }
    key
}

/// A song's tags from whatever its file is (R758): FLAC's comments and
/// picture, WAV's INFO list or its ID3 chunk, an M4A's iTunes list, an
/// Ogg's comment header, else MP3's (or a raw AAC's) ID3.
#[inline(never)]
// cold (parsing, setup): built small (H1 made room, ADR-0005)
#[cfg_attr(target_os = "none", optimize(size))]
fn tags_of(size: u64, read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> Tags {
    let mut magic = [0u8; 12];
    let n = read(0, &mut magic);
    if rp_flac::is_flac(&magic[..n]) {
        flac_tags(size, read)
    } else if n == 12 && &magic[..4] == b"RIFF" && &magic[8..] == b"WAVE" {
        wav_tags(size, read)
    } else if n >= 8 && &magic[4..8] == b"ftyp" {
        m4a_tags(size, read)
    } else if n >= 4 && &magic[..4] == b"OggS" {
        ogg_tags(read)
    } else if let Some(asf) = asf_of(size, read) {
        asf_tags(&asf, &mut Whole { size, read })
    } else {
        rp_mp3::id3::read(size, read)
    }
}

/// An Ogg stream's second packet (Vorbis' comment header, Opus' tags)
/// mapped through its pages: each page's piece of it, its place in the
/// file and its length. 32 pages at most (a comment header carrying a
/// cover runs over many: its words come first, all read here).
struct OggPacket {
    runs: [(u64, u32); 32],
    n: usize,
    /// The stream's serial, and the packet's first page's header.
    serial: u32,
    first: u64,
}

impl OggPacket {
    /// The second packet's pieces: the first page holds the first header
    /// alone, so it starts the second page.
    fn second(read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> Option<Self> {
        use rp_vorbis::ogg;
        let mut h = [0u8; 27 + 255];
        let n = read(0, &mut h);
        let first = ogg::page(&h[..n])?;
        let mut at = (first.head + first.body) as u64;
        let mut pk = OggPacket {
            runs: [(0, 0); 32],
            n: 0,
            serial: first.serial,
            first: 0,
        };
        while pk.n < pk.runs.len() {
            let n = read(at, &mut h);
            let p = ogg::page(&h[..n])?;
            if p.serial != first.serial {
                at += (p.head + p.body) as u64;
                continue;
            }
            let mut len = 0u32;
            let mut ended = false;
            for &l in ogg::lacing(&h[..n]) {
                len += u32::from(l);
                if l < 255 {
                    ended = true;
                    break;
                }
            }
            if pk.n == 0 {
                pk.first = at;
            }
            pk.runs[pk.n] = (at + p.head as u64, len);
            pk.n += 1;
            if ended {
                return Some(pk);
            }
            at += (p.head + p.body) as u64;
        }
        Some(pk)
    }

    /// The packet's bytes from `pos` into `out`: how many.
    fn read(
        &self,
        read: &mut dyn FnMut(u64, &mut [u8]) -> usize,
        mut pos: u64,
        out: &mut [u8],
    ) -> usize {
        let mut got = 0;
        for &(at, len) in &self.runs[..self.n] {
            let len = u64::from(len);
            if pos >= len {
                pos -= len;
                continue;
            }
            let k = ((len - pos) as usize).min(out.len() - got);
            let r = read(at + pos, &mut out[got..got + k]);
            got += r;
            if r < k || got == out.len() {
                break;
            }
            pos = 0;
        }
        got
    }
}

/// An Ogg song's tags: its comment header's `KEY=value` words (Vorbis'
/// `\x03vorbis` or Opus' `OpusTags`; the same list as FLAC's), read
/// through the pages it runs over.
#[inline(never)]
fn ogg_tags(read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> Tags {
    let mut tags = Tags::NONE;
    let Some(pk) = OggPacket::second(read) else {
        return tags;
    };
    let mut magic = [0u8; 8];
    pk.read(read, 0, &mut magic);
    let mut c = match &magic {
        b"OpusTags" => 8u64,
        m if &m[..7] == b"\x03vorbis" => 7,
        _ => return tags,
    };
    let word = |pk: &OggPacket, read: &mut dyn FnMut(u64, &mut [u8]) -> usize, at: u64| {
        let mut b = [0u8; 4];
        (pk.read(read, at, &mut b) == 4).then(|| u32::from_le_bytes(b))
    };
    let Some(vendor) = word(&pk, read, c) else {
        return tags;
    };
    c += 4 + u64::from(vendor);
    let count = word(&pk, read, c).unwrap_or(0).min(512);
    c += 4;
    let mut album_artist = false;
    for _ in 0..count {
        let Some(n) = word(&pk, read, c) else { break };
        let mut buf = [0u8; 16 + rp_mp3::id3::TEXT];
        let k = pk.read(
            read,
            c + 4,
            &mut buf[..(n as usize).min(16 + rp_mp3::id3::TEXT)],
        );
        if let Some(eq) = buf[..k].iter().position(|&b| b == b'=') {
            put_tag(&mut tags, &buf[..eq], &buf[eq + 1..k], &mut album_artist);
        }
        c += 4 + u64::from(n);
    }
    tags
}

/// An Ogg song's seconds: its last page's granule (samples a channel
/// decoded by its end) over its rate, found from the file's end back (64
/// KB at most); an Opus' less its pre-skip, at 48 kHz.
fn ogg_secs(size: u64, read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> u32 {
    use rp_vorbis::ogg;
    let mut h = [0u8; 27 + 255 + 20];
    let n = read(0, &mut h);
    let Some(first) = ogg::page(&h[..n]) else {
        return 0;
    };
    let id = &h[first.head.min(n)..n];
    let (rate, skip) = if id.len() >= 16 && &id[..7] == b"\x01vorbis" {
        (u32::from_le_bytes([id[12], id[13], id[14], id[15]]), 0)
    } else if id.len() >= 12 && &id[..8] == b"OpusHead" {
        (48_000, u64::from(u16::from_le_bytes([id[10], id[11]])))
    } else {
        return 0;
    };
    if rate == 0 {
        return 0;
    }
    // back from the end a window at a time, each overlapping the last by
    // a header's length so none is cut
    let mut b = [0u8; 2048];
    let mut end = size;
    while end > 0 && size - end < 65_536 {
        let from = end.saturating_sub(b.len() as u64);
        let k = read(from, &mut b[..(end - from) as usize]);
        let mut i = k.saturating_sub(4);
        loop {
            if &b[i..i + 4] == b"OggS" {
                let mut ph = [0u8; 27];
                if read(from + i as u64, &mut ph) == 27
                    && let Some(p) = ogg::page_header(&ph)
                    && p.serial == first.serial
                    && p.granule >= 0
                {
                    return ((p.granule as u64).saturating_sub(skip) / u64::from(rate)) as u32;
                }
            }
            if i == 0 {
                break;
            }
            i -= 1;
        }
        if from == 0 {
            break;
        }
        end = from + 26;
    }
    0
}

/// Little- and big-endian words read at a file's place (0: past its end).
fn le32_at(read: &mut dyn FnMut(u64, &mut [u8]) -> usize, at: u64) -> Option<u32> {
    let mut b = [0u8; 4];
    (read(at, &mut b) == 4).then(|| u32::from_le_bytes(b))
}
fn be32_at(read: &mut dyn FnMut(u64, &mut [u8]) -> usize, at: u64) -> Option<u32> {
    le32_at(read, at).map(u32::swap_bytes)
}

/// The words of a `KEY=value` (or a 4-byte key's) tag, if its key is one
/// of the three a song is listed by.
fn put_tag(tags: &mut Tags, key: &[u8], value: &[u8], artist_is_album: &mut bool) {
    if tags.gain.take(key, value) {
        return;
    }
    let t = rp_mp3::id3::Text::from_utf8(value);
    if t.is_empty() {
        return;
    }
    if key.eq_ignore_ascii_case(b"TITLE") || key == b"INAM" {
        tags.title = t;
    } else if key.eq_ignore_ascii_case(b"ARTIST") || key == b"IART" {
        tags.artist = t;
        *artist_is_album = false;
    } else if key.eq_ignore_ascii_case(b"ALBUMARTIST") && tags.artist.is_empty() {
        // the album's artist when the song names none
        tags.artist = t;
        *artist_is_album = true;
    } else if key.eq_ignore_ascii_case(b"ALBUM") || key == b"IPRD" {
        tags.album = t;
    } else if key.eq_ignore_ascii_case(b"GENRE") || key == b"IGNR" {
        tags.genre = t;
    } else if key.eq_ignore_ascii_case(b"TRACKNUMBER") || key == b"ITRK" || key == b"IPRT" {
        tags.track = rp_mp3::id3::track_of(t.get());
    }
}

/// A FLAC's tags: its Vorbis comments (title, artist, album) and its
/// picture (the front cover, else the first), each block found by length;
/// the picture's bytes never read here.
fn flac_tags(size: u64, read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> Tags {
    let mut tags = Tags::NONE;
    let mut front = false;
    let mut album_artist = false;
    let mut at = 4u64;
    for _ in 0..64 {
        let mut h = [0u8; 4];
        if read(at, &mut h) != 4 {
            break;
        }
        let (last, kind, len) = rp_flac::block_header(h);
        let body = at + 4;
        if body + u64::from(len) > size {
            break;
        }
        match kind {
            4 => {
                // vendor, then the count, then each comment by its length
                let Some(vendor) = le32_at(read, body) else {
                    break;
                };
                let mut c = body + 4 + u64::from(vendor);
                let count = le32_at(read, c).unwrap_or(0).min(512);
                c += 4;
                for _ in 0..count {
                    let Some(n) = le32_at(read, c) else { break };
                    let mut buf = [0u8; 16 + rp_mp3::id3::TEXT];
                    let k = read(c + 4, &mut buf[..(n as usize).min(16 + rp_mp3::id3::TEXT)]);
                    if let Some(eq) = buf[..k].iter().position(|&b| b == b'=') {
                        put_tag(&mut tags, &buf[..eq], &buf[eq + 1..k], &mut album_artist);
                    }
                    c += 4 + u64::from(n);
                    if c > body + u64::from(len) {
                        break;
                    }
                }
            }
            6 if !front => {
                // type, MIME, description, four words of size, then data
                let Some(ptype) = be32_at(read, body) else {
                    break;
                };
                let Some(mime) = be32_at(read, body + 4) else {
                    break;
                };
                let d = body + 8 + u64::from(mime);
                let Some(desc) = be32_at(read, d) else { break };
                let data_len_at = d + 4 + u64::from(desc) + 16;
                let Some(n) = be32_at(read, data_len_at) else {
                    break;
                };
                let data = data_len_at + 4;
                let mut m = [0u8; 4];
                let got = read(data, &mut m);
                if let Some(kind) = rp_mp3::id3::kind_of(&m[..got])
                    && data + u64::from(n) <= size
                    && (tags.cover.is_none() || ptype == 3)
                {
                    tags.cover = Some(rp_mp3::id3::Cover {
                        at: data,
                        len: n,
                        kind,
                        unsync: false,
                    });
                    front = ptype == 3;
                }
            }
            _ => {}
        }
        if last {
            break;
        }
        at = body + u64::from(len);
    }
    tags
}

/// A file read at a place: the bytes given (0 past its end).
type Reader<'a> = dyn FnMut(u64, &mut [u8]) -> usize + 'a;
/// A box seen by [`each_box`]: the reader, its type, body and end;
/// `true` stops the walk.
type BoxVisit<'a> = dyn FnMut(&mut Reader, [u8; 4], u64, u64) -> bool + 'a;

/// Each box among `from..end`: its type, body and end, until `f` says
/// stop (`true`). Lengths checked against `end`; 256 boxes at most.
fn each_box(read: &mut dyn FnMut(u64, &mut [u8]) -> usize, from: u64, end: u64, f: &mut BoxVisit) {
    let mut at = from;
    for _ in 0..256 {
        if at + 8 > end {
            return;
        }
        let mut h = [0u8; 16];
        let k = read(at, &mut h[..(end - at).min(16) as usize]);
        let Some((size, kind, hl)) = rp_aac::mp4::header(&h[..k]) else {
            return;
        };
        let size = if size == 0 { end - at } else { size };
        let next = at.saturating_add(size);
        if next > end {
            return;
        }
        if f(read, kind, at + hl as u64, next) {
            return;
        }
        at = next;
    }
}

/// The first box of `kind` among `from..end`: its body and end.
fn box_of(
    read: &mut dyn FnMut(u64, &mut [u8]) -> usize,
    from: u64,
    end: u64,
    kind: &[u8; 4],
) -> Option<(u64, u64)> {
    let mut found = None;
    each_box(read, from, end, &mut |_, k, body, next| {
        if &k == kind {
            found = Some((body, next));
        }
        found.is_some()
    });
    found
}

/// An M4A's tags: iTunes' list (`moov` `udta` `meta` `ilst`): the title,
/// artist (the album's when the song names none), album, track and cover
/// (`covr`'s JPEG or PNG, its place in the file, never read here).
#[optimize(size)]
fn m4a_tags(size: u64, read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> Tags {
    let mut tags = Tags::NONE;
    let mut album_artist = false;
    let Some((moov, moov_end)) = box_of(read, 0, size, b"moov") else {
        return tags;
    };
    let Some((udta, udta_end)) = box_of(read, moov, moov_end, b"udta") else {
        return tags;
    };
    let Some((meta, meta_end)) = box_of(read, udta, udta_end, b"meta") else {
        return tags;
    };
    // `meta` is a full box: its version and flags before its children
    let Some((ilst, ilst_end)) = box_of(read, meta + 4, meta_end, b"ilst") else {
        return tags;
    };
    each_box(read, ilst, ilst_end, &mut |read, item, body, end| {
        let Some((data, data_end)) = box_of(read, body, end, b"data") else {
            return false;
        };
        // iTunes' freeform items (`----`: a `name` then the `data`), where
        // taggers keep ReplayGain
        if &item == b"----"
            && let Some((name, name_end)) = box_of(read, body, end, b"name")
        {
            let (mut k, mut v) = ([0u8; 32], [0u8; 24]);
            // `name` is a full box: four bytes before its text
            let kn = read(
                name + 4,
                &mut k[..((name_end - name).saturating_sub(4) as usize).min(32)],
            );
            let vn = read(
                data + 8,
                &mut v[..((data_end - data).saturating_sub(8) as usize).min(24)],
            );
            tags.gain.take(&k[..kn], &v[..vn]);
            return false;
        }
        // the value's type and locale, then the value
        let value = data + 8;
        if value > data_end {
            return false;
        }
        let len = data_end - value;
        match &item {
            b"\xA9nam" | b"\xA9ART" | b"aART" | b"\xA9alb" | b"\xA9gen" => {
                let mut buf = [0u8; rp_mp3::id3::TEXT];
                let k = read(value, &mut buf[..(len as usize).min(rp_mp3::id3::TEXT)]);
                let key: &[u8] = match &item {
                    b"\xA9nam" => b"TITLE",
                    b"\xA9ART" => b"ARTIST",
                    b"aART" => b"ALBUMARTIST",
                    b"\xA9gen" => b"GENRE",
                    _ => b"ALBUM",
                };
                put_tag(&mut tags, key, &buf[..k], &mut album_artist);
            }
            // iTunes' older genre: ID3's number plus one
            b"gnre" if tags.genre.is_empty() => {
                let mut g = [0u8; 2];
                if read(value, &mut g) == 2 {
                    let n = u16::from_be_bytes(g);
                    if (1..=192).contains(&n) {
                        let mut d = [0u8; 10];
                        let mut w = [0u8; 8];
                        w[0] = b'(';
                        let s = dec(u32::from(n - 1), &mut d);
                        w[1..1 + s.len()].copy_from_slice(s);
                        w[1 + s.len()] = b')';
                        tags.genre = rp_mp3::id3::Text::from_utf8(&w[..s.len() + 2]);
                    }
                }
            }
            b"trkn" => {
                let mut t = [0u8; 4];
                if read(value, &mut t) == 4 {
                    tags.track = u16::from_be_bytes([t[2], t[3]]).min(255) as u8;
                }
            }
            b"covr" if tags.cover.is_none() && len <= u64::from(u32::MAX) => {
                let mut m = [0u8; 4];
                let got = read(value, &mut m);
                if let Some(kind) = rp_mp3::id3::kind_of(&m[..got]) {
                    tags.cover = Some(rp_mp3::id3::Cover {
                        at: value,
                        len: len as u32,
                        kind,
                        unsync: false,
                    });
                }
            }
            _ => {}
        }
        false
    });
    tags
}

/// A file read at any place, as `rp-asf` reads one.
struct Whole<'a> {
    size: u64,
    read: &'a mut dyn FnMut(u64, &mut [u8]) -> usize,
}

impl rp_asf::Source for Whole<'_> {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        (self.read)(at, out) == out.len()
    }
    fn size(&self) -> u64 {
        self.size
    }
}

/// What a Windows Media file says of itself; `None` for any other file.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn asf_of(size: u64, read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> Option<rp_asf::Asf> {
    rp_asf::Asf::open(&mut Whole { size, read }).ok()
}

/// Why a song can't be played here though its file is a kind that is: a
/// Windows Media file's sound may be coded in ways of its own. `None`: it
/// can be, as far as its first bytes say.
#[cfg_attr(target_os = "none", optimize(size))]
pub fn unplayable<D: BlockDevice>(card: &mut D, start: u32, file: &Opened) -> Option<&'static str> {
    let read = &mut |at, out: &mut [u8]| part(&mut *card, start, file, at, out).unwrap_or(0);
    let size = file.size;
    match rp_asf::Asf::open(&mut Whole { size, read }) {
        Err(rp_asf::Error::Kind) => None,
        Err(rp_asf::Error::Locked) => Some("it is copy-protected"),
        Err(_) => Some("its file is damaged"),
        Ok(asf) => match asf.sound?.coding {
            0x160 | 0x161 => None,
            0x162 | 0x163 if asf.sound?.fine() => None,
            0x162 | 0x163 => Some("it is surround or studio sound"),
            0x0A => Some("it is Windows Media Voice"),
            _ => Some("its sound is of an unknown kind"),
        },
    }
}

/// A Windows Media song's tags, and its picture (the front cover, else the
/// first).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn asf_tags(asf: &rp_asf::Asf, file: &mut Whole<'_>) -> Tags {
    use rp_asf::{Note, Source, Value};
    let mut found = [(Note::Title, Value::Bytes, 0, 0); 16];
    let mut n = 0;
    asf.notes(file, |note, value, at, len| {
        if let Some(f) = found.get_mut(n) {
            (*f, n) = ((note, value, at, len), n + 1);
        }
    });
    let mut tags = Tags::NONE;
    let (mut album_artist, mut front) = (false, false);
    for &(note, value, at, len) in &found[..n] {
        let key: &[u8] = match note {
            Note::Title => b"TITLE",
            Note::Artist => b"ARTIST",
            Note::AlbumArtist => b"ALBUMARTIST",
            Note::Album => b"ALBUM",
            Note::Genre => b"GENRE",
            Note::Track => b"TRACKNUMBER",
            Note::Picture => {
                // its kind, its length, two names, then the picture
                let mut head = [0u8; 5 + 2 * 64];
                let k = (len as usize).min(head.len());
                if !file.read(at, &mut head[..k]) || k < 9 {
                    continue;
                }
                let own = u32::from_le_bytes([head[1], head[2], head[3], head[4]]);
                let pairs = head[5..k].as_chunks::<2>().0;
                let ends = pairs.iter().enumerate().filter(|(_, c)| **c == [0; 2]);
                let Some((end, _)) = { ends }.nth(1) else {
                    continue;
                };
                let skip = 5 + 2 * (end as u32 + 1);
                let mut m = [0u8; 4];
                if (front && head[0] != 3)
                    || skip.checked_add(own).is_none_or(|e| e > len)
                    || !file.read(at + u64::from(skip), &mut m)
                {
                    continue;
                }
                if let Some(kind) = rp_mp3::id3::kind_of(&m)
                    && (tags.cover.is_none() || head[0] == 3)
                {
                    tags.cover = Some(rp_mp3::id3::Cover {
                        at: at + u64::from(skip),
                        len: own,
                        kind,
                        unsync: false,
                    });
                    front = head[0] == 3;
                }
                continue;
            }
        };
        let mut b = [0u8; 2 * rp_mp3::id3::TEXT];
        let k = (len as usize).min(b.len());
        if !file.read(at, &mut b[..k]) {
            continue;
        }
        if value == Value::Number {
            if note == Note::Track {
                tags.track = b[0];
            }
            continue;
        }
        let units = b[..k].as_chunks::<2>().0.iter();
        let units = units.map(|c| u16::from_le_bytes(*c)).take_while(|u| *u > 0);
        let (mut words, mut n) = ([0u8; rp_mp3::id3::TEXT], 0);
        for c in char::decode_utf16(units) {
            let mut four = [0u8; 4];
            let c = c.unwrap_or('?').encode_utf8(&mut four).as_bytes();
            let Some(to) = words.get_mut(n..n + c.len()) else {
                break;
            };
            to.copy_from_slice(c);
            n += c.len();
        }
        put_tag(&mut tags, key, &words[..n], &mut album_artist);
    }
    tags
}

/// A WAV's tags: its `LIST` `INFO` words, or an ID3 tag in an `id3 `
/// chunk (as MP3's, its places in the file).
fn wav_tags(size: u64, read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> Tags {
    let mut tags = Tags::NONE;
    let mut album_artist = false;
    let mut at = 12u64;
    for _ in 0..64 {
        let mut h = [0u8; 8];
        if read(at, &mut h) != 8 {
            break;
        }
        let len = u64::from(u32::from_le_bytes([h[4], h[5], h[6], h[7]]));
        let body = at + 8;
        match &h[..4] {
            b"LIST" => {
                let mut t = [0u8; 4];
                if read(body, &mut t) == 4 && &t == b"INFO" {
                    let mut s = body + 4;
                    while s + 8 <= body + len {
                        let mut sh = [0u8; 8];
                        if read(s, &mut sh) != 8 {
                            break;
                        }
                        let n = u64::from(u32::from_le_bytes([sh[4], sh[5], sh[6], sh[7]]));
                        let mut buf = [0u8; rp_mp3::id3::TEXT];
                        let k = read(s + 8, &mut buf[..(n as usize).min(rp_mp3::id3::TEXT)]);
                        let words = buf[..k].split(|&b| b == 0).next().unwrap_or(&[]);
                        put_tag(&mut tags, &sh[..4], words, &mut album_artist);
                        s += 8 + n + (n & 1);
                    }
                }
            }
            b"id3 " | b"ID3 " => {
                let id3 = rp_mp3::id3::read(len, &mut |a, out| read(body + a, out));
                let keep = |old: rp_mp3::id3::Text, new: rp_mp3::id3::Text| {
                    if new.is_empty() { old } else { new }
                };
                tags.title = keep(tags.title, id3.title);
                tags.artist = keep(tags.artist, id3.artist);
                tags.album = keep(tags.album, id3.album);
                if id3.track != 0 {
                    tags.track = id3.track;
                }
                tags.cover = id3.cover.map(|c| rp_mp3::id3::Cover {
                    at: c.at + body,
                    ..c
                });
            }
            _ => {}
        }
        at = body + len + (len & 1);
        if at >= size {
            break;
        }
    }
    tags
}

/// A song's length in seconds from its container, 0 when unknown:
/// FLAC's STREAMINFO count over its rate, WAV's data over its byte rate,
/// MP3's Xing, Info or VBRI frame count (a variable bit rate's true
/// length), else the frames' bytes over the first frame's bit rate. A few
/// small reads, never the music.
#[inline(never)]
// cold (parsing, setup): built small (H1 made room, ADR-0005)
#[cfg_attr(target_os = "none", optimize(size))]
fn secs_of(size: u64, read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> u32 {
    let mut head = [0u8; rp_flac::HEAD];
    let n = read(0, &mut head);
    if let Some((info, _)) = rp_flac::info(&head[..n]) {
        return if info.rate == 0 {
            0
        } else {
            (info.total / u64::from(info.rate)) as u32
        };
    }
    if n >= 4 && &head[..4] == b"OggS" {
        return ogg_secs(size, read);
    }
    if let Some(asf) = asf_of(size, read) {
        return asf.length / 1000;
    }
    if n >= 8 && &head[4..8] == b"ftyp" {
        // an M4A: the movie header's duration over its time scale
        let Some((moov, end)) = box_of(read, 0, size, b"moov") else {
            return 0;
        };
        let Some((mvhd, mvhd_end)) = box_of(read, moov, end, b"mvhd") else {
            return 0;
        };
        let mut b = [0u8; 32];
        let k = read(mvhd, &mut b[..(mvhd_end - mvhd).min(32) as usize]);
        return rp_aac::mp4::time_header(&b[..k])
            .filter(|t| t.0 > 0)
            .map_or(0, |(scale, dur)| (dur / u64::from(scale)) as u32);
    }
    if n >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WAVE" {
        let (mut at, mut rate) = (12u64, 0u32);
        for _ in 0..64 {
            let mut h = [0u8; 16];
            if read(at, &mut h) < 8 {
                break;
            }
            let len = u64::from(u32::from_le_bytes([h[4], h[5], h[6], h[7]]));
            match &h[..4] {
                // the byte rate is the format's bytes 8-11
                b"fmt " => rate = le32_at(read, at + 16).unwrap_or(0),
                b"data" if rate > 0 => {
                    return (len.min(size.saturating_sub(at + 8)) / u64::from(rate)) as u32;
                }
                _ => {}
            }
            at += 8 + len + (len & 1);
            if at >= size {
                break;
            }
        }
        return 0;
    }
    // MP3: past the ID3 tag, the first frame
    let start = rp_mp3::id3v2_len(&head[..n.min(10)]) as u64;
    let mut b = [0u8; 2048];
    let got = read(start, &mut b);
    // raw AAC: its first frame's length over its 1,024 samples
    if let Some((cfg, _, len)) = rp_aac::adts(&b[..got]) {
        let bits = len as u64 * 8 * u64::from(cfg.rate) / rp_aac::FRAME as u64;
        return (size.saturating_sub(start) * 8)
            .checked_div(bits)
            .unwrap_or(0) as u32;
    }
    let Some((off, h)) = rp_mp3::find_frame(&b[..got], 0) else {
        return 0;
    };
    let per_frame = (h.granules() * rp_mp3::GRANULE) as u64;
    let x = off + h.side_at() + h.side_len();
    let frames = match (b.get(x..x + 12), b.get(off + 36..off + 50)) {
        (Some(t), _) if (&t[..4] == b"Xing" || &t[..4] == b"Info") && t[7] & 1 != 0 => {
            u32::from_be_bytes([t[8], t[9], t[10], t[11]])
        }
        (_, Some(v)) if &v[..4] == b"VBRI" => u32::from_be_bytes([v[10], v[11], v[12], v[13]]),
        _ => 0,
    };
    if frames > 0 && h.rate > 0 {
        return (u64::from(frames) * per_frame / u64::from(h.rate)) as u32;
    }
    if h.bitrate == 0 {
        return 0;
    }
    (size.saturating_sub(start + off as u64) * 8 / u64::from(h.bitrate)) as u32
}

/// The card's songs as one index for the Music app's library (R756), one
/// line each: `n|title|artist|album|track|secs`, the words as the song's
/// tags say them ('|' and line ends made spaces; a song with no title is
/// its file's name). The card mounted once and every song's path found in
/// one walk; then each song's head read (its tags and length, never its
/// music or its picture). The paths wait in `out`'s tail ([`LIST_MAX`]
/// of them), the lines written from its start.
///
/// A page at a time: the songs from `from`, [`LIB_PAGE`] of them, then a
/// last line `+k` when song `k` is next (none: the list is done), so the
/// loop that answers is never held long enough to starve a song playing
/// or still the screen (a card of 250 songs read whole held it seconds).
///
/// # Errors
/// The card not readable, or `out` too small to hold the paths.
#[optimize(size)]
#[inline(never)]
pub fn library<D: BlockDevice>(
    card: &mut D,
    start: u32,
    from: usize,
    out: &mut [u8],
    places: &mut Places,
) -> Result<usize, &'static str> {
    if from == 0 {
        places.clear();
    }
    let Some(keep) = out.len().checked_sub(LIST_MAX * ROW) else {
        return Err("no room for the paths");
    };
    let (out, room) = out.split_at_mut(keep);
    let mut vol = AnyVolume::mount(&mut *card, start).map_err(|_| "the card not readable")?;
    // each path, its length, the file's size and its day, in `room`
    // (no folder opened past the page's own and the first song after it,
    // which says that there is a next page: every page had walked them all)
    let mut count = 0;
    let last = from.saturating_add(LIB_PAGE);
    each_to(&mut vol, b"mus", last, &mut |k, dir, name, size, day| {
        let e = &mut room[k * ROW..(k + 1) * ROW];
        let mut p = 0;
        if !dir.is_empty() {
            e[..dir.len()].copy_from_slice(dir.as_bytes());
            e[dir.len()] = b'/';
            p = dir.len() + 1;
        }
        e[p..p + name.len()].copy_from_slice(name);
        e[PATH] = (p + name.len()) as u8;
        e[PATH + 1..PATH + 9].copy_from_slice(&size.to_le_bytes());
        e[PATH + 13..].copy_from_slice(&day.to_le_bytes());
        count = k + 1;
    });
    let mut at = 0;
    let end = count.min(from + LIB_PAGE);
    // where each of the page's songs lies, found once: every read of its
    // tags then goes straight there (each had looked the name up again and
    // followed the FAT from the song's start: the first page of eight held
    // the X51v 2.5 s, today-0113)
    for k in from.min(end)..end {
        let e = &mut room[k * ROW..(k + 1) * ROW];
        let len = usize::from(e[PATH]);
        let size = u64::from_le_bytes(e[PATH + 1..PATH + 9].try_into().unwrap_or([0; 8]));
        let lba = one_run(&mut vol, &e[..len], size);
        e[PATH + 9..PATH + 13].copy_from_slice(&lba.to_le_bytes());
    }
    // the page's songs with no picture of their own: their albums' names
    let mut bare = [None; LIB_PAGE];
    for k in from.min(end)..end {
        let e = &room[k * ROW..(k + 1) * ROW];
        let len = usize::from(e[PATH]);
        let size = u64::from_le_bytes(e[PATH + 1..PATH + 9].try_into().unwrap_or([0; 8]));
        let mut file = Opened {
            path: [0; PATH],
            len,
            size,
            lba: u32::from_le_bytes(e[PATH + 9..PATH + 13].try_into().unwrap_or([0; 4])),
        };
        file.path[..len].copy_from_slice(&e[..len]);
        let Ok(path) = core::str::from_utf8(&e[..len]) else {
            continue;
        };
        let mut read =
            |offset: u64, buf: &mut [u8]| part(&mut *card, start, &file, offset, buf).unwrap_or(0);
        let tags = tags_of(size, &mut read);
        let secs = secs_of(size, &mut read);
        if tags.cover.is_none() && ogg_cover(&mut read).is_none() {
            bare[k - from] = Some(cover_key(&tags, &file));
        }
        places.put(
            k,
            tags.cover
                .filter(|c| !c.unsync && c.len != 0 && file.lba != 0)
                .map(|c| (file.lba, c.at, c.len)),
        );
        let name = path.rsplit('/').next().unwrap_or(path).as_bytes();
        let title = if tags.title.is_empty() {
            // the file's name without its extension
            name.iter()
                .rposition(|c| *c == b'.')
                .map_or(name, |d| &name[..d])
        } else {
            tags.title.get()
        };
        let mut line = [0u8; 4 * rp_mp3::id3::TEXT + 48];
        let mut n = 0;
        let mut put = |b: &[u8], clean: bool| {
            for &c in b {
                if n < line.len() {
                    line[n] = if clean && (c == b'|' || c < b' ') {
                        b' '
                    } else {
                        c
                    };
                    n += 1;
                }
            }
        };
        let mut num = [0u8; 10];
        put(dec(k as u32, &mut num), false);
        for w in [title, tags.artist.get(), tags.album.get()] {
            put(b"|", false);
            put(w, true);
        }
        put(b"|", false);
        put(dec(u32::from(tags.track), &mut num), false);
        put(b"|", false);
        put(dec(secs, &mut num), false);
        // the genre (R763), last so an older reader takes the rest
        put(b"|", false);
        put(tags.genre.get(), true);
        // R1103: the day it came onto the card and what its plays are kept
        // by ([`path_key`]), after what an older reader takes
        let day = u16::from_le_bytes([e[PATH + 13], e[PATH + 14]]);
        for v in [u32::from(day), path_key(&e[..len])] {
            put(b"|", false);
            put(dec(v, &mut num), false);
        }
        put(b"\n", false);
        let Some(o) = out.get_mut(at..at + n) else {
            break;
        };
        o.copy_from_slice(&line[..n]);
        at += n;
    }
    if bare.iter().any(Option::is_some) {
        no_covers(
            &mut *card,
            start,
            &room[from * ROW..end * ROW],
            &bare,
            &mut |i| {
                places.put(from + i, Some((0, 0, 0)));
            },
        );
    }
    if end < count {
        let mut num = [0u8; 10];
        let d = dec(end as u32, &mut num);
        if let Some(o) = out.get_mut(at..at + d.len() + 2) {
            o[0] = b'+';
            o[1..=d.len()].copy_from_slice(d);
            o[d.len() + 1] = b'\n';
            at += d.len() + 2;
        }
    }
    Ok(at)
}

/// Which of a library page's songs have no cover anywhere, told to `none`
/// (R1109: Music asked for one's, and the X51v walked the card 73 ms to say
/// no, at every start): the kept covers looked through once for the page,
/// and each album's folder once. `rows` are the page's paths as [`library`]
/// holds them, `bare` the names a cover would be kept by, for those with no
/// picture of their own. One with a picture that may be its cover is not
/// told of: it is found when asked for, as before.
#[optimize(size)]
#[inline(never)]
fn no_covers<D: BlockDevice>(
    card: &mut D,
    start: u32,
    rows: &[u8],
    bare: &[Option<[u8; 14]>; LIB_PAGE],
    none: &mut dyn FnMut(usize),
) {
    let Ok(mut vol) = AnyVolume::mount(card, start) else {
        return;
    };
    let mut may = [false; LIB_PAGE];
    walk(&mut vol, COVERS, &mut |name, _, dir, _| {
        for (m, key) in may.iter_mut().zip(bare) {
            *m |= !dir && key.is_some_and(|k| name.eq_ignore_ascii_case(&k));
        }
    });
    let mut last: (&[u8], bool) = (b"", false);
    for (i, e) in rows.as_chunks::<ROW>().0.iter().enumerate() {
        if may[i] || bare[i].is_none() {
            continue;
        }
        let path = &e[..usize::from(e[PATH])];
        let dir = path
            .iter()
            .rposition(|&c| c == b'/')
            .map_or(&b""[..], |c| &path[..c]);
        // (a page's songs lie by album: each folder walked once)
        if last.0 != dir {
            let mut pic = false;
            let Ok(d) = core::str::from_utf8(dir) else {
                continue;
            };
            walk(&mut vol, d, &mut |name, _, dir, _| {
                pic |= !dir && FOLDER_PICS.iter().any(|w| name.eq_ignore_ascii_case(w));
            });
            last = (dir, pic);
        }
        if !last.1 {
            none(i);
        }
    }
}

/// A cover bigger than this (bytes) is read from its album's kept small
/// copy when there is one (R896; Music's `SHRINK_OVER`, R880: it keeps a
/// copy of every cover over this).
pub const BIG_COVER: u32 = 32 * 1024;

/// The songs a library page reads ([`library`]): about 8 x 5 small card
/// reads, tens of milliseconds.
pub const LIB_PAGE: usize = 8;

/// `v` in decimal into `b`: the digits.
fn dec(v: u32, b: &mut [u8; 10]) -> &[u8] {
    let mut i = b.len();
    let mut v = v;
    loop {
        i -= 1;
        b[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    &b[i..]
}

/// The cover kept for song's album (`key`), if one was ever found: its
/// own call, so the card's mount stays out of [`song`]'s frame (the stack
/// rule: 4 KB frames at most).
#[optimize(size)]
#[inline(never)]
fn kept_cover<D: BlockDevice>(
    card: &mut D,
    start: u32,
    key: &[u8; 14],
) -> Result<Option<Pic>, &'static str> {
    let key = *key;
    // The cover kept for the album, if one was ever found.
    let mut vol = AnyVolume::mount(&mut *card, start).map_err(|_| "the card not readable")?;
    let mut size = None;
    let mut take = |name: &[u8], s: u64, dir: bool| {
        if !dir && name.eq_ignore_ascii_case(&key) {
            size = Some(s);
        }
    };
    let _ = match &mut vol {
        AnyVolume::Fat(v) => v.for_each_in(COVERS, |e| take(e.name, u64::from(e.size), e.is_dir)),
        AnyVolume::ExFat(v) => v.for_each_in(COVERS, |n, e| take(n, e.size, e.is_dir)),
    };
    if let Some(size) = size.filter(|s| (4..=COVER_MAX as u64).contains(s)) {
        let mut path = [0u8; PATH];
        path[..COVERS.len()].copy_from_slice(COVERS.as_bytes());
        path[COVERS.len()] = b'/';
        path[COVERS.len() + 1..COVERS.len() + 1 + key.len()].copy_from_slice(&key);
        let len = COVERS.len() + 1 + key.len();
        let lba = one_run(&mut vol, &path[..len], size);
        // its first bytes through the volume already mounted (as
        // `folder_pic`'s: `part` mounted the card again, its frames under
        // this one's on the song's path, the deepest of rp-today's stack;
        // os-slim 2026-12-22)
        let named = core::str::from_utf8(&path[..len]).map_err(|_| "a name that isn't text")?;
        let (mut magic, mut n) = ([0u8; 4], 0);
        crate::cardread::with(|scratch| {
            vol.read_range(named, 0, 4, scratch, &mut |c| {
                let k = c.len().min(4 - n);
                magic[n..n + k].copy_from_slice(&c[..k]);
                n += k;
            })
        })
        .map_err(|_| "not readable")?;
        let kept = Opened {
            path,
            len,
            size,
            lba,
        };
        if let Some(kind) = rp_mp3::id3::kind_of(&magic[..n]) {
            return Ok(Some(Pic {
                file: kept,
                at: 0,
                raw: size as u32,
                unsync: false,
                kind,
                kept: true,
                len: size as u32,
                mark: Cursor::default(),
                ogg: None,
            }));
        }
    }
    Ok(None)
}

/// Song `n` of the card's list as its page shows it: its tag walked in
/// the file (a few small reads, never the picture), then its cover found:
/// the picture in the song, else the one kept for its album.
///
/// # Errors
/// The card not readable, or no such song.
#[optimize(size)]
#[inline(never)]
pub fn song<D: BlockDevice>(card: &mut D, start: u32, n: usize) -> Result<Song, &'static str> {
    let file = open(&mut *card, start, b"mus", n)?;
    let mut s = song_words(&mut *card, start, file);
    find_cover(card, start, &mut s)?;
    Ok(s)
}

/// [`song`]'s first half, of a file already found (the player's own, for the
/// song it plays): its words, no cover looked for yet.
#[optimize(size)]
#[inline(never)]
pub fn song_words<D: BlockDevice>(card: &mut D, start: u32, file: Opened) -> Song {
    let tags = tags_of(file.size, &mut |at, out| {
        part(&mut *card, start, &file, at, out).unwrap_or(0)
    });
    Song {
        file,
        key: cover_key(&tags, &file),
        tags,
        pic: None,
    }
}

/// [`song`]'s second half: where its cover lies, in its own file, kept for
/// its album or beside it.
///
/// # Errors
/// The card not readable.
#[optimize(size)]
#[inline(never)]
pub fn find_cover<D: BlockDevice>(
    card: &mut D,
    start: u32,
    song: &mut Song,
) -> Result<(), &'static str> {
    let Song {
        file, tags, key, ..
    } = *song;
    let mut pic = tags.cover.map(|c| Pic {
        file,
        at: c.at,
        raw: c.len,
        unsync: c.unsync,
        kind: c.kind,
        kept: false,
        len: c.len,
        mark: Cursor::default(),
        ogg: None,
    });
    if pic.is_none()
        && let Some((o, len, kind)) =
            ogg_cover(&mut |at, out| part(&mut *card, start, &file, at, out).unwrap_or(0))
    {
        pic = Some(Pic {
            file,
            at: 0,
            raw: len,
            unsync: false,
            kind,
            kept: false,
            len,
            mark: Cursor::default(),
            ogg: Some(o),
        });
    }
    // R896: a big picture of the song's own (Music keeps its album a small
    // copy once read, R880) gives way to that copy: the copy is read in a
    // piece or few, the big one in tens, decoded again each visit.
    if pic.is_none_or(|p| p.raw > BIG_COVER)
        && let Some(k) = kept_cover(&mut *card, start, &key)?
    {
        pic = Some(k);
    }
    if let Some(p) = pic.as_mut().filter(|p| p.unsync) {
        // The plain bytes counted once, so the reader knows its end.
        let (mut at, mut ff, mut plain) = (0u32, false, 0u32);
        let mut buf = [0u8; 512];
        while at < p.raw {
            let want = (p.raw - at).min(512) as usize;
            let got = part(
                &mut *card,
                start,
                &p.file,
                p.at + u64::from(at),
                &mut buf[..want],
            )?;
            if got == 0 {
                break;
            }
            for &b in &buf[..got] {
                if ff && b == 0 {
                    ff = false;
                    continue;
                }
                ff = b == 0xFF;
                plain += 1;
            }
            at += got as u32;
        }
        p.len = plain;
    }
    if pic.is_none() {
        pic = folder_pic(&mut *card, start, &file)?;
    }
    song.pic = pic;
    Ok(())
}

/// The most of a song's synced lyrics read (R1062: a whole album's
/// `.lrc` is 2 to 6 KB; a longer one is cut at a line).
pub const LYRICS_MAX: usize = 12 * 1024;

/// A name as lyrics are matched by (finding 47): its letters' case, and
/// `_`, `-`, `.` and spaces between words, make no difference.
fn name_hash(parts: &[&[u8]]) -> u64 {
    let (mut h, mut gap, mut any) = (0xCBF2_9CE4_8422_2325_u64, false, false);
    for (k, p) in parts.iter().enumerate() {
        gap |= k > 0;
        for &c in *p {
            if b" _-.".contains(&c) {
                gap = true;
                continue;
            }
            let word = if gap && any { Some(b' ') } else { None };
            for c in word.into_iter().chain([c.to_ascii_lowercase()]) {
                h = (h ^ u64::from(c)).wrapping_mul(0x0100_0000_01B3);
            }
            (gap, any) = (false, true);
        }
    }
    h
}

/// A file's name less its ending, as [`name_hash`] reads it: the track
/// number it begins with (`01 `, `1-01 `, `03. `), and the hash of the rest.
fn name_key(name: &[u8]) -> (Option<u32>, u64) {
    let stem = name.iter().rposition(|&c| c == b'.');
    let stem = stem.map_or(name, |d| &name[..d]).trim_ascii();
    let (mut at, mut track) = (0, None);
    // (a disc's number and the song's, at most)
    for _ in 0..2 {
        let rest = &stem[at..];
        let n = rest.iter().take_while(|c| c.is_ascii_digit()).count();
        let apart = |c: &&u8| b" _-.".contains(c);
        let gap = rest[n..].iter().take_while(apart).count();
        if !(1..=2).contains(&n) || gap == 0 || n + gap == rest.len() {
            break;
        }
        for d in &rest[..n] {
            track = Some(track.unwrap_or(0) * 10 + u32::from(d - b'0'));
        }
        at += n + gap;
    }
    (track, name_hash(&[&stem[at..]]))
}

/// Whether two names are one song's: the same but for a number only one has.
fn one_song(a: (Option<u32>, u64), b: (Option<u32>, u64)) -> bool {
    a.1 == b.1 && (a.0 == b.0 || a.0.is_none() || b.0.is_none())
}

/// A file's name kept while its folder is read.
struct Beside {
    name: [u8; NAME_MAX],
    len: usize,
    size: u64,
    /// How many fitted.
    of: u32,
}

impl Beside {
    const NONE: Self = Self {
        name: [0; NAME_MAX],
        len: 0,
        size: 0,
        of: 0,
    };
    fn fits(&mut self, n: &[u8], size: u64) {
        self.of += 1;
        if let Some(o) = self.name.get_mut(..n.len()) {
            o.copy_from_slice(n);
            (self.len, self.size) = (n.len(), size);
        }
    }
}

/// R1062 (a community ask, 2026-12-24: `.lrc` files beside the songs, as LCG
/// Jukebox reads them): the lyrics beside `file`, as much as `out` holds:
/// their length, 0 when the song has none. The file of the song's own name
/// first (case ignored). Finding 47: else the one whose name is the song's
/// but for `_ - .` and spaces and a track number, else the one named
/// "Artist - Title" as `tags` says them; never one of two that fit, nor one
/// that fits another song in the folder too.
///
/// # Errors
/// The card not readable.
#[optimize(size)]
#[inline(never)]
pub fn lyrics<D: BlockDevice>(
    card: &mut D,
    start: u32,
    file: &Opened,
    tags: &Tags,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let p = &file.path[..file.len];
    let cut = p.iter().rposition(|&c| c == b'/');
    let (dir, name) = match cut {
        Some(c) => (&p[..c], &p[c + 1..]),
        None => (&p[..0], p),
    };
    let stem = |n: &[u8]| n.iter().rposition(|&c| c == b'.').unwrap_or(n.len());
    let own = &name[..stem(name)];
    let Ok(dir_s) = core::str::from_utf8(dir) else {
        return Ok(0);
    };
    if own.is_empty() {
        return Ok(0);
    }
    let me = name_key(name);
    let (artist, title) = (tags.artist.get(), tags.title.get());
    let tagged = !artist.trim_ascii().is_empty() && !title.trim_ascii().is_empty();
    let tagged = tagged.then(|| (None, name_hash(&[artist, title])));
    let mut vol = AnyVolume::mount(&mut *card, start).map_err(|_| "the card not readable")?;
    let (mut exact, mut near, mut named) = (Beside::NONE, Beside::NONE, Beside::NONE);
    walk(&mut vol, dir_s, &mut |n, size, is_dir, _| {
        let k = stem(n);
        if is_dir || n.len() > NAME_MAX || !n[k..].eq_ignore_ascii_case(b".lrc") {
            return;
        }
        if n[..k].eq_ignore_ascii_case(own) {
            exact.fits(n, size);
        }
        let key = name_key(n);
        if one_song(key, me) {
            near.fits(n, size);
        }
        if tagged.is_some_and(|t| one_song(key, t)) {
            named.fits(n, size);
        }
    });
    let loose = if near.of > 0 { near } else { named };
    let found = if exact.of > 0 {
        exact
    } else if loose.of == 1 {
        let key = name_key(&loose.name[..loose.len]);
        let mut others = 0;
        walk(&mut vol, dir_s, &mut |n, _, is_dir, _| {
            let other = !is_dir && is_kind(n, b"mus") && !n.eq_ignore_ascii_case(name);
            others += u32::from(other && one_song(name_key(n), key));
        });
        if others > 0 {
            return Ok(0);
        }
        loose
    } else {
        return Ok(0);
    };
    let mut path = [0u8; PATH];
    let mut at = 0;
    if let Some(c) = cut {
        path[..c].copy_from_slice(dir);
        path[c] = b'/';
        at = c + 1;
    }
    path[at..at + found.len].copy_from_slice(&found.name[..found.len]);
    let named =
        core::str::from_utf8(&path[..at + found.len]).map_err(|_| "a name that isn't text")?;
    lyrics_read(&mut vol, named, Some(found.size), out)
}

/// The lyrics file at `path` into `out`, cut at its last whole line when it
/// is longer (`size` unknown: `out` holds it): its length.
fn lyrics_read<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    path: &str,
    size: Option<u64>,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let mut got = 0;
    let (whole, _) = crate::cardread::with(|scratch| {
        let take = size.unwrap_or(u64::MAX).min(out.len() as u64);
        vol.read_range(path, 0, take, scratch, &mut |c| {
            if let Some(o) = out.get_mut(got..got + c.len()) {
                o.copy_from_slice(c);
            }
            got += c.len();
        })
    })
    .map_err(|_| "not readable")?;
    let mut got = got.min(out.len());
    if (got as u64) < size.unwrap_or(whole) {
        got = out[..got]
            .iter()
            .rposition(|&c| c == b'\n')
            .map_or(0, |e| e + 1);
    }
    Ok(got)
}

/// Where lyrics found online are kept, each by its song's key: never among
/// the user's own songs, whose files always come first.
pub const LYRICS: &str = "RetroPane/lyrics";
/// The songs nobody had lyrics for: [`MISSED`] of them, the key and the day
/// of each asking.
const NOT_FOUND: &[u8] = b"none.rpl";
const MISSED: usize = 256;
/// Asked again after so many days: the collection grows.
const AGAIN_DAYS: u32 = 30;

/// A song as its lyrics are kept by: who, what and how long.
#[must_use]
pub fn lyrics_key(artist: &[u8], title: &[u8], secs: u32) -> u32 {
    let h = name_hash(&[artist, title]) ^ u64::from(secs).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    ((h >> 32) as u32 ^ h as u32).max(1)
}

/// `LYRICS/xxxxxxxx.lrc`.
fn lyrics_path(key: u32) -> [u8; LYRICS.len() + 13] {
    let mut p = [0u8; LYRICS.len() + 13];
    p[..LYRICS.len()].copy_from_slice(LYRICS.as_bytes());
    p[LYRICS.len()..].copy_from_slice(b"/00000000.lrc");
    for k in 0..8 {
        p[LYRICS.len() + 1 + k] = b"0123456789abcdef"[(key >> (28 - 4 * k) & 15) as usize];
    }
    p
}

/// What the card says of lyrics looked for online before.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kept {
    /// Found: so many bytes of them, read.
    Words(usize),
    /// Nobody had them, not long ago.
    Nobody,
    /// Never asked, or long ago.
    Unknown,
}

/// The lyrics kept for `key` into `out`, `today` a day's number.
#[optimize(size)]
#[inline(never)]
pub fn lyrics_kept<D: BlockDevice>(
    card: &mut D,
    start: u32,
    key: u32,
    today: u32,
    out: &mut [u8],
) -> Kept {
    let Ok(mut vol) = AnyVolume::mount(&mut *card, start) else {
        return Kept::Unknown;
    };
    let path = lyrics_path(key);
    let named = core::str::from_utf8(&path).unwrap_or("");
    if let Ok(n @ 1..) = lyrics_read(&mut vol, named, None, out) {
        return Kept::Words(n);
    }
    let mut list = [0u8; MISSED * 8];
    if missed(&mut vol, &mut list) {
        for e in list.as_chunks::<8>().0 {
            let [a, b, c, d, day @ ..] = *e;
            let age = today.wrapping_sub(u32::from_le_bytes(day));
            if u32::from_le_bytes([a, b, c, d]) == key && age < AGAIN_DAYS {
                return Kept::Nobody;
            }
        }
    }
    Kept::Unknown
}

fn missed<D: BlockDevice>(vol: &mut AnyVolume<D>, list: &mut [u8; MISSED * 8]) -> bool {
    let mut path = [0u8; LYRICS.len() + 1 + NOT_FOUND.len()];
    path[..LYRICS.len()].copy_from_slice(LYRICS.as_bytes());
    path[LYRICS.len()] = b'/';
    path[LYRICS.len() + 1..].copy_from_slice(NOT_FOUND);
    let named = core::str::from_utf8(&path).unwrap_or("");
    let n = lyrics_read(vol, named, Some(list.len() as u64), list);
    let whole = n == Ok(list.len());
    if !whole {
        list.fill(0);
    }
    whole
}

/// The list of songs nobody has lyrics for, `key` put in on day `today`: a
/// frame of its own, so the card's mount is not under the write.
#[optimize(size)]
#[inline(never)]
fn missed_with<D: BlockDevice>(
    card: &mut D,
    start: u32,
    key: u32,
    today: u32,
    list: &mut [u8; MISSED * 8],
) -> Result<(), &'static str> {
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    missed(&mut vol, list);
    // the newest first, the oldest off the end; a song once
    let same = |e: &[u8; 8]| e[..4] == key.to_le_bytes();
    let entries = list.as_chunks_mut::<8>().0;
    let at = entries.iter().position(same).unwrap_or(MISSED - 1);
    entries[..=at].rotate_right(1);
    entries[0][..4].copy_from_slice(&key.to_le_bytes());
    entries[0][4..].copy_from_slice(&today.to_le_bytes());
    Ok(())
}

/// What was found online for `key` kept: its lyrics, or that there are none
/// (`None`), on day `today`. `scratch` as [`put`]'s.
///
/// # Errors
/// As [`put_from`].
#[optimize(size)]
#[inline(never)]
pub fn lyrics_keep<D: BlockDevice>(
    card: &mut D,
    start: u32,
    key: u32,
    words: Option<&[u8]>,
    today: u32,
    scratch: &mut [u8],
) -> Result<(), &'static str> {
    if scratch.len() < SCRATCH + 512 {
        return Err("no room");
    }
    let mut list = [0u8; MISSED * 8];
    let path = lyrics_path(key);
    let (name, data): (&[u8], &[u8]) = match words {
        Some(w) => (&path[LYRICS.len() + 1..], w),
        None => {
            missed_with(card, start, key, today, &mut list)?;
            (NOT_FOUND, &list[..])
        }
    };
    let (scratch, piece) = scratch.split_at_mut(SCRATCH);
    let mut fill = |at: usize, out: &mut [u8]| {
        let n = out.len().min(data.len().saturating_sub(at));
        out[..n].copy_from_slice(&data[at..at + n]);
        n
    };
    put_as(
        &mut *card,
        start,
        LYRICS,
        name,
        data.len(),
        scratch,
        piece,
        &mut fill,
    )
}

/// The picture beside an album folder's songs (R749: [`FOLDER_PICS`], in
/// that order), if the song is in one (`Music/<album>/`: a loose song's
/// folder holds many albums, so its pictures are no song's cover). A
/// picture too big or that isn't a JPEG or a PNG is passed by.
///
/// # Errors
/// The card not readable.
#[optimize(size)]
#[inline(never)]
fn folder_pic<D: BlockDevice>(
    card: &mut D,
    start: u32,
    file: &Opened,
) -> Result<Option<Pic>, &'static str> {
    let p = &file.path[..file.len];
    let Some(cut) = p.iter().rposition(|&c| c == b'/') else {
        return Ok(None);
    };
    let dir = &p[..cut];
    if !(dir.len() > MUSIC.len() + 1
        && dir[..MUSIC.len()].eq_ignore_ascii_case(MUSIC.as_bytes())
        && dir[MUSIC.len()] == b'/')
    {
        return Ok(None);
    }
    let Ok(dir_s) = core::str::from_utf8(dir) else {
        return Ok(None);
    };
    let mut vol = AnyVolume::mount(&mut *card, start).map_err(|_| "the card not readable")?;
    // the best name found, its rank, real name and size
    let mut best: Option<(usize, [u8; NAME_MAX], usize, u64)> = None;
    walk(&mut vol, dir_s, &mut |name, size, is_dir, _| {
        if is_dir || name.len() > NAME_MAX || !(4..=COVER_MAX as u64).contains(&size) {
            return;
        }
        if let Some(rank) = FOLDER_PICS
            .iter()
            .position(|w| name.eq_ignore_ascii_case(w))
            && best.is_none_or(|b| rank < b.0)
        {
            let mut n = [0u8; NAME_MAX];
            n[..name.len()].copy_from_slice(name);
            best = Some((rank, n, name.len(), size));
        }
    });
    let Some((_, name, len, size)) = best else {
        return Ok(None);
    };
    let mut path = [0u8; PATH];
    path[..cut].copy_from_slice(dir);
    path[cut] = b'/';
    path[cut + 1..cut + 1 + len].copy_from_slice(&name[..len]);
    let lba = one_run(&mut vol, &path[..cut + 1 + len], size);
    let pic = Opened {
        path,
        len: cut + 1 + len,
        size,
        lba,
    };
    // its first bytes through the volume already mounted (not `part`,
    // which mounts the card again: two more sector reads, and its frame
    // under this one's on the song's path, os-slim 2026-12-22)
    let (mut magic, mut n) = ([0u8; 4], 0);
    let named =
        core::str::from_utf8(&path[..cut + 1 + len]).map_err(|_| "a name that isn't text")?;
    crate::cardread::with(|scratch| {
        vol.read_range(named, 0, 4, scratch, &mut |c| {
            let k = c.len().min(4 - n);
            magic[n..n + k].copy_from_slice(&c[..k]);
            n += k;
        })
    })
    .map_err(|_| "not readable")?;
    Ok(rp_mp3::id3::kind_of(&magic[..n]).map(|kind| Pic {
        file: pic,
        at: 0,
        raw: size as u32,
        unsync: false,
        kind,
        kept: false,
        len: size as u32,
        mark: Cursor::default(),
        ogg: None,
    }))
}

/// A piece of the song's cover: its whole length (four bytes, little
/// end first), then its plain bytes from `offset`, as many as `out` holds
/// (the shape [`read`] gives a picture's reader). The total length.
///
/// # Errors
/// The card not readable, or the song has no cover.
#[optimize(size)]
#[inline(never)]
pub fn cover_piece<D: BlockDevice>(
    card: &mut D,
    start: u32,
    song: &mut Song,
    offset: u32,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let Some(pic) = song.pic.as_mut() else {
        return Err("no cover");
    };
    let Some((size, data)) = out.split_first_chunk_mut::<4>() else {
        return Err("no room");
    };
    *size = pic.len.to_le_bytes();
    let room = (pic.len.saturating_sub(offset) as usize).min(data.len());
    if let Some(o) = pic.ogg.as_mut() {
        let file = pic.file;
        let at = u64::from(o.skip) + u64::from(offset);
        let n = o.bytes(
            &mut |p, out| part(&mut *card, start, &file, p, out).unwrap_or(0),
            at,
            &mut data[..room],
        );
        return Ok(4 + n);
    }
    if !pic.unsync {
        let n = part(
            &mut *card,
            start,
            &pic.file,
            pic.at + u64::from(offset),
            &mut data[..room],
        )?;
        return Ok(4 + n);
    }
    // Unsynchronised: read on from where the last piece began (a reader
    // asks again from inside its last piece, never before it), else from
    // the picture's start.
    let mut c = if offset >= pic.mark.plain {
        pic.mark
    } else {
        Cursor::default()
    };
    let mut buf = [0u8; 512];
    let mut n = 0;
    'all: while c.raw < pic.raw && n < room {
        let want = (pic.raw - c.raw).min(512) as usize;
        let got = part(
            &mut *card,
            start,
            &pic.file,
            pic.at + u64::from(c.raw),
            &mut buf[..want],
        )?;
        if got == 0 {
            break;
        }
        for &b in &buf[..got] {
            if n == room {
                break 'all;
            }
            if c.plain == offset {
                pic.mark = c;
            }
            c.raw += 1;
            if c.ff && b == 0 {
                c.ff = false;
                continue;
            }
            c.ff = b == 0xFF;
            if c.plain >= offset {
                data[n] = b;
                n += 1;
            }
            c.plain += 1;
        }
    }
    Ok(4 + n)
}

/// A cover found for the song's album (`len` bytes from `fill`, as
/// [`put_from`] takes them) kept on the card under the album's own name
/// ([`Song::kept_name`]: the OS makes the name, so no app writes a
/// picture over another file this way). What came from the network is
/// never trusted (security.md): it must start as a JPEG or a PNG starts
/// and be no bigger than [`COVER_MAX`], or nothing is written.
///
/// # Errors
/// Not a picture, too big, or as [`put_from`].
#[optimize(size)]
#[inline(never)]
pub fn keep_cover<D: BlockDevice>(
    card: D,
    start: u32,
    song: &Song,
    len: usize,
    scratch: &mut [u8],
    piece: &mut [u8],
    fill: &mut dyn FnMut(usize, &mut [u8]) -> usize,
) -> Result<(), &'static str> {
    if !(4..=COVER_MAX).contains(&len) {
        return Err("not a cover's size");
    }
    let mut picture = true;
    let r = put_as(
        card,
        start,
        COVERS,
        &song.key,
        len,
        scratch,
        piece,
        &mut |at, out| {
            let n = fill(at, out);
            if at == 0 && rp_mp3::id3::kind_of(&out[..n.min(4)]).is_none() {
                picture = false;
                return 0;
            }
            n
        },
    );
    if picture { r } else { Err("not a picture") }
}

/// Picture `pic` of the card's Pictures list kept as the song's album
/// cover (R749: a cover chosen by hand), copied on the card itself: the
/// picture never passes through an app or the memory whole (a camera's
/// is megabytes). Only a JPEG or a PNG no bigger than [`COVER_MAX`].
///
/// # Errors
/// No such picture, not a picture, too big, or as [`put_from`].
#[optimize(size)]
#[inline(never)]
pub fn keep_cover_from<D: BlockDevice>(
    card: D,
    start: u32,
    song: &Song,
    pic: usize,
    scratch: &mut [u8],
    piece: &mut [u8],
) -> Result<(), &'static str> {
    let whole_len = piece.len() / 512 * 512;
    if whole_len == 0 {
        return Err("no room");
    }
    let piece = &mut piece[..whole_len];
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let mut path = [0u8; PATH];
    let (plen, size) = find(&mut vol, b"pic", pic, &mut path).ok_or("no such picture")?;
    let len = usize::try_from(size).unwrap_or(usize::MAX);
    if !(4..=COVER_MAX).contains(&len) {
        return Err("too big for a cover");
    }
    let src = core::str::from_utf8(&path[..plen]).map_err(|_| "a name that isn't text")?;
    let mut picture = true;
    let r = put_on(
        &mut vol,
        COVERS,
        &song.key,
        len,
        scratch,
        piece,
        &mut |v, at, out| {
            let want = (len - at).min(out.len());
            let n = crate::cardread::with(|rs| {
                let mut k = 0;
                v.read_range(src, at as u64, want as u64, rs, &mut |c| {
                    if let Some(o) = out.get_mut(k..k + c.len()) {
                        o.copy_from_slice(c);
                    }
                    k += c.len();
                })
                .map_or(0, |_| k.min(want))
            });
            if at == 0 && rp_mp3::id3::kind_of(&out[..n.min(4)]).is_none() {
                picture = false;
                return 0;
            }
            n
        },
    );
    if picture { r } else { Err("not a picture") }
}

#[cfg(test)]
mod os_text_tests {
    /// R920: the OS's and its test images' text files never offered as a
    /// person's; a person's files, even ones named like ours in part, are.
    #[test]
    fn the_oss_own_text_files_are_not_offered_as_notes() {
        for ours in [
            &b"startup.txt"[..],
            b"CRASHLOG.TXT",
            b"rpnoise.txt",
            b"storfast-quick.txt",
            b"clocks-log.txt",
        ] {
            assert!(
                !super::is_kind(ours, b"txt"),
                "{}",
                String::from_utf8_lossy(ours)
            );
        }
        for theirs in [
            &b"shopping.txt"[..],
            b"rpg ideas.txt",
            b"Notes.md",
            b"startup ideas.txt",
        ] {
            assert!(
                super::is_kind(theirs, b"txt"),
                "{}",
                String::from_utf8_lossy(theirs)
            );
        }
        // other kinds untouched
        assert!(super::is_kind(b"rpsong.mp3", b"mus"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_api::BlockError;

    /// R1109: the library's pages are kept in RAM through an app's writes
    /// (`askcache::written`), which holds while none of them can be a song.
    #[test]
    fn no_file_an_app_may_write_is_a_song() {
        for e in WRITABLE {
            let name = [&b"name"[..], e].concat();
            assert!(name_ok(&name) && !is_kind(&name, b"mus"));
        }
    }

    /// R756 (os-0027's watchdog after the library's first page): the
    /// device's own `library`, its FAT code included, page by page on the
    /// real card read raw (`RP_LIB_VOLUME`, e.g. `\\.\I:`, read only;
    /// every write refused); each page timed and its lines counted, never
    /// a name said. A page that takes over 10 s is the hang.
    #[test]
    #[ignore = "needs RP_LIB_VOLUME"]
    fn library_pages_finish_on_the_real_card() {
        use std::io::{Read, Seek, SeekFrom};
        struct Raw(std::fs::File);
        impl BlockDevice for Raw {
            fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
                self.0
                    .seek(SeekFrom::Start(u64::from(lba) * 512))
                    .map_err(|_| BlockError::OutOfRange)?;
                self.0.read_exact(buf).map_err(|_| BlockError::OutOfRange)
            }
            fn write_blocks(&mut self, _: u32, _: &[u8]) -> Result<(), BlockError> {
                Err(BlockError::OutOfRange)
            }
        }
        let Ok(v) = std::env::var("RP_LIB_VOLUME") else {
            return;
        };
        // the song a sleeve opens (CARDCOVER's `song`), each of the first
        for n in 0..4 {
            let v = v.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut raw = Raw(std::fs::File::open(&v).expect("the volume"));
                let t = std::time::Instant::now();
                let r = song(&mut raw, 0, n).map(|s| s.cover().map_or(0, |c| c.0));
                let _ = tx.send((t.elapsed(), r));
            });
            match rx.recv_timeout(std::time::Duration::from_secs(10)) {
                Ok((t, r)) => println!("song {n}: {r:?} (cover bytes) in {t:?}"),
                Err(_) => {
                    println!("song {n}: NOT DONE in 10 s (the hang)");
                    return;
                }
            }
        }
        let mut from = 0usize;
        loop {
            let v = v.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut raw = Raw(std::fs::File::open(&v).expect("the volume"));
                let mut out = vec![0u8; 256 * 1024];
                let t = std::time::Instant::now();
                let r = library(&mut raw, 0, from, &mut out, &mut { Places::NEW });
                let text = r.map(|n| out[..n].to_vec());
                let _ = tx.send((t.elapsed(), text));
            });
            match rx.recv_timeout(std::time::Duration::from_secs(10)) {
                Ok((t, Ok(text))) => {
                    let lines = text
                        .split(|&c| c == b'\n')
                        .filter(|l| !l.is_empty() && l[0] != b'+')
                        .count();
                    let next = text
                        .split(|&c| c == b'\n')
                        .find_map(|l| l.strip_prefix(b"+"))
                        .and_then(|w| core::str::from_utf8(w).ok()?.parse::<usize>().ok());
                    println!("page from {from}: {lines} songs in {t:?}, next {next:?}");
                    match next {
                        Some(n) if n > from => from = n,
                        _ => break,
                    }
                }
                Ok((t, Err(e))) => {
                    println!("page from {from}: refused ({e}) in {t:?}");
                    break;
                }
                Err(_) => {
                    println!("page from {from}: NOT DONE in 10 s (the hang)");
                    break;
                }
            }
        }
    }

    /// R756 (os-0027's watchdog after the library's first page): the tag
    /// and length readers over a real folder of songs (`RP_LIB_DIR`), each
    /// file timed, said by its number and extension only (never its name);
    /// a file that takes over 5 s is the hang. Ignored without the folder.
    #[test]
    #[ignore = "needs RP_LIB_DIR"]
    fn library_readers_finish_on_a_real_folder() {
        fn walk(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            let Ok(rd) = std::fs::read_dir(d) else { return };
            let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            v.sort();
            for p in v {
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    ["mp3", "m4a", "flac", "ogg", "opus", "wav", "aac", "wma"]
                        .contains(&e.to_ascii_lowercase().as_str())
                }) {
                    out.push(p);
                }
            }
        }
        let Ok(dir) = std::env::var("RP_LIB_DIR") else {
            return;
        };
        let mut files = Vec::new();
        walk(std::path::Path::new(&dir), &mut files);
        for (k, f) in files.iter().enumerate() {
            let ext = f
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let bytes = std::fs::read(f).unwrap_or_default();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let size = bytes.len() as u64;
                let mut read = |o: u64, buf: &mut [u8]| {
                    let o = o.min(size) as usize;
                    let n = buf.len().min(bytes.len() - o);
                    buf[..n].copy_from_slice(&bytes[o..o + n]);
                    n
                };
                let t = std::time::Instant::now();
                let tags = tags_of(size, &mut read);
                let t1 = t.elapsed();
                let secs = secs_of(size, &mut read);
                let _ = tx.send((t1, t.elapsed(), secs, !tags.title.is_empty()));
            });
            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok((t1, t2, secs, titled)) => println!(
                    "file {k} .{ext}: tags {:?}, all {:?}, {secs} s, titled {titled}",
                    t1, t2
                ),
                Err(_) => {
                    println!("file {k} .{ext}: NOT DONE in 5 s (the hang)");
                }
            }
        }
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

    /// A song's bytes (any: the card code never looks inside), longer than
    /// two clusters.
    static SONG: [u8; 9001] = {
        let mut a = [0u8; 9001];
        let mut i = 0;
        while i < a.len() {
            a[i] = (i * 7 % 251) as u8;
            i += 1;
        }
        a
    };

    /// A card with two games in Ports (one with folders inside folders)
    /// and a file of the beside them.
    fn ports_card() -> (Card, u32) {
        let (mut card, start) = fat_card();
        {
            let mut vol = AnyVolume::mount(&mut card, start).unwrap();
            let mut scratch = vec![0u8; 64 * 1024];
            let mkdir = |vol: &mut AnyVolume<&mut Card>, p: &str, scratch: &mut [u8]| match vol {
                AnyVolume::Fat(v) => v.mkdir(p, scratch),
                AnyVolume::ExFat(_) => unreachable!("the test card is FAT"),
            };
            mkdir(&mut vol, "Ports", &mut scratch).unwrap();
            mkdir(&mut vol, "Ports/Half-Life", &mut scratch).unwrap();
            mkdir(&mut vol, "Ports/Half-Life/valve", &mut scratch).unwrap();
            mkdir(&mut vol, "Ports/Half-Life/valve/maps", &mut scratch).unwrap();
            for k in 0..20 {
                let p = std::format!("Ports/Half-Life/valve/maps/c{k}a0.bsp");
                vol.put(&p, &SONG[..1000 + k * 37], &mut scratch).unwrap();
            }
            vol.put("Ports/Half-Life/xash.cfg", b"fps_max 60", &mut scratch)
                .unwrap();
            mkdir(&mut vol, "Ports/Doom", &mut scratch).unwrap();
            vol.put("Ports/Doom/DOOM1.WAD", &SONG, &mut scratch)
                .unwrap();
            vol.put("Ports/README.TXT", b"games go here", &mut scratch)
                .unwrap();
        }
        (card, start)
    }

    #[test]
    fn the_card_s_games_are_listed_and_one_is_taken_away_a_piece_at_a_time() {
        let (mut card, start) = ports_card();
        let mut out = [0u8; 256];
        let n = ports(&mut card, start, &mut out).unwrap();
        assert_eq!(text(&out[..n]), "Half-Life\nDoom\n");
        // 20 maps, a folder of them, valve, the config, the folder: in
        // steps of PORT_DROP_STEP, each question carrying on.
        let mut asks = 0;
        let mut went = 0;
        loop {
            let (gone, n) = port_drop(&mut card, start, b"Half-Life", PORT_DROP_STEP).unwrap();
            went += n;
            asks += 1;
            if gone {
                break;
            }
            assert!(asks < 10, "it ends");
        }
        // 20 maps, maps, valve, the config, the folder.
        assert_eq!((asks, went), (2, 24));
        let n = ports(&mut card, start, &mut out).unwrap();
        assert_eq!(text(&out[..n]), "Doom\n");
        // The other game and the file untouched, the card sound.
        {
            let mut vol = AnyVolume::mount(&mut card, start).unwrap();
            let mut names = Vec::new();
            vol.list("Ports", &mut |e, _, size| names.push((e.to_vec(), size)))
                .unwrap();
            assert!(names.iter().any(|(e, s)| e == b"README.TXT" && *s == 13));
            let mut seen = vec![0u8; 16 * 1024 * 1024 / 512 / 8 + 64];
            let mut scratch = vec![0u8; 4096];
            let h = vol.check(&mut seen, &mut scratch).unwrap();
            assert_eq!(
                (h.cross_linked, h.bad_chains, h.size_mismatch, h.lost),
                (0, 0, 0, 0),
                "{h:?}"
            );
        }
        // Asked again once gone: done, nothing else touched.
        assert_eq!(port_drop(&mut card, start, b"Half-Life", 4), Ok((true, 0)));
    }

    /// R851/R853 (kit os-0043: Half-Life half deleted when the page closed
    /// midway): a delete cut after its first question has taken the game
    /// out of Ports whole, lists it again, and the next DELETE finishes it;
    /// the other game and the file never touched.
    #[test]
    fn a_game_cut_short_mid_delete_is_out_of_ports_whole_and_finished_later() {
        let (mut card, start) = ports_card();
        let mut out = [0u8; 256];
        let (gone, went) = port_drop(&mut card, start, b"Half-Life", 4).unwrap();
        assert_eq!((gone, went), (false, 4));
        // nothing of it in Ports: not a piece left behind there
        {
            let mut vol = AnyVolume::mount(&mut card, start).unwrap();
            assert_eq!(
                vol.list("Ports/Half-Life", &mut |_, _, _| {}),
                Err(Error::NotFound)
            );
            let mut rest = 0;
            vol.list("Deleting Half-Life/valve/maps", &mut |e, _, _| {
                rest += usize::from(e != b"." && e != b"..");
            })
            .unwrap();
            assert_eq!(rest, 16, "the rest of it lies whole where it went");
        }
        // listed again (the page closed and opened): its DELETE finishes it
        let n = ports(&mut card, start, &mut out).unwrap();
        assert_eq!(text(&out[..n]), "Doom\nHalf-Life\n");
        let mut asks = 0;
        while !port_drop(&mut card, start, b"Half-Life", PORT_DROP_STEP)
            .unwrap()
            .0
        {
            asks += 1;
            assert!(asks < 10, "it ends");
        }
        let n = ports(&mut card, start, &mut out).unwrap();
        assert_eq!(text(&out[..n]), "Doom\n");
        let mut vol = AnyVolume::mount(&mut card, start).unwrap();
        let mut doom = 0u64;
        vol.list("Ports/Doom", &mut |e, _, size| {
            if e == b"DOOM1.WAD" {
                doom = size;
            }
        })
        .unwrap();
        assert_eq!(doom, SONG.len() as u64);
        let mut seen = vec![0u8; 16 * 1024 * 1024 / 512 / 8 + 64];
        let mut scratch = vec![0u8; 4096];
        let h = vol.check(&mut seen, &mut scratch).unwrap();
        assert_eq!((h.cross_linked, h.bad_chains, h.lost), (0, 0, 0), "{h:?}");
    }

    #[test]
    fn only_a_game_s_own_folder_can_be_taken_away() {
        let (mut card, start) = ports_card();
        for bad in [
            &b""[..],
            b".",
            b"..",
            b"../RPIC0A.PAK",
            b"Doom/DOOM1.WAD",
            b"a\\b",
        ] {
            assert_eq!(
                port_drop(&mut card, start, bad, 64),
                Err("not a game's folder"),
                "{bad:?}"
            );
        }
        let mut out = [0u8; 256];
        let n = ports(&mut card, start, &mut out).unwrap();
        assert_eq!(text(&out[..n]), "Half-Life\nDoom\n");
        // A card with no Ports: no games, no error.
        let (mut plain, start) = fat_card();
        assert_eq!(ports(&mut plain, start, &mut out), Ok(0));
    }

    #[test]
    fn a_song_is_listed_opened_once_and_read_in_parts() {
        let (mut card, start) = fat_card();
        let mut out = [0u8; 512];
        let n = list(&mut card, start, b"mus", &mut out).unwrap();
        assert_eq!(text(&out[..n]), "0|SONG.MP3\n");
        let song = open(&mut card, start, b"mus", 0).unwrap();
        assert_eq!((song.size, song.name()), (9001, &b"SONG.MP3"[..]));
        // any window from any place, the end's short, past it nothing
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        for want in [1usize, 4095, 4096, 700, 4096] {
            let n = part(&mut card, start, &song, got.len() as u64, &mut buf[..want]).unwrap();
            got.extend_from_slice(&buf[..n]);
        }
        assert!(got == SONG, "{} bytes of 9001", got.len());
        assert_eq!(part(&mut card, start, &song, 9001, &mut buf), Ok(0));
        assert_eq!(part(&mut card, start, &song, 1 << 40, &mut buf), Ok(0));
        assert!(matches!(
            open(&mut card, start, b"mus", 1),
            Err("no such file")
        ));
        // only songs: no other kind's file opens as one
        assert!(open(&mut card, start, b"vid", 0).is_err());
    }

    /// K9: a song in one run is read straight off the card, one command a
    /// part (no mount, no folder, no FAT), the same bytes as the FAT's way;
    /// a song not in one run reads the FAT's way.
    #[test]
    fn a_song_in_one_run_is_read_in_one_command_a_part() {
        struct Counting<'a>(&'a mut Card, u32);
        impl BlockDevice for Counting<'_> {
            fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
                self.1 += 1;
                self.0.read_blocks(lba, buf)
            }
            fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
                self.0.write_blocks(lba, buf)
            }
        }
        let (mut card, start) = fat_card();
        let song = open(&mut card, start, b"mus", 0).unwrap();
        assert_ne!(song.lba, 0, "the fixture's song lies in one run");
        let fat = Opened { lba: 0, ..song };
        let mut c = Counting(&mut card, 0);
        // aligned whole sectors: one command
        let mut buf = [0u8; 4096];
        assert_eq!(part(&mut c, start, &song, 512, &mut buf), Ok(4096));
        assert_eq!((c.1, &buf[..]), (1, &SONG[512..4608]));
        // any window from any place matches the FAT's way, the end short
        let (mut a, mut b) = ([0u8; 1500], [0u8; 1500]);
        for (at, want) in [
            (0u64, 1usize),
            (1, 511),
            (511, 2),
            (700, 1500),
            (8000, 1500),
            (9000, 5),
        ] {
            let n = part(&mut c, start, &song, at, &mut a[..want]).unwrap();
            let m = part(&mut c, start, &fat, at, &mut b[..want]).unwrap();
            assert_eq!((n, &a[..n]), (m, &b[..m]), "at {at}, {want} bytes");
            assert_eq!(&a[..n], &SONG[at as usize..at as usize + n]);
        }
        assert_eq!(part(&mut c, start, &song, 9001, &mut buf), Ok(0));
    }

    /// A card with `files` on it.
    #[test]
    fn the_card_s_space_is_counted_over_questions() {
        // R783: a piece a question until whole, the same total each time;
        // asked again from the start, the same answer.
        let big = std::vec![7u8; 1_000_000];
        let (mut c, start) = card_of(&[("A.BIN", &big)]);
        let mut s = Space::default();
        let mut out = [0u8; SPACE_ANSWER];
        let mut asks = 0;
        let (total, free) = loop {
            asks += 1;
            assert_eq!(
                space(&mut c, start, &mut s, asks == 1, &mut out),
                Ok(SPACE_ANSWER)
            );
            if out[16] == 1 {
                break (
                    u64::from_le_bytes(out[..8].try_into().unwrap()),
                    u64::from_le_bytes(out[8..16].try_into().unwrap()),
                );
            }
            assert!(asks < 50, "it ends");
        };
        assert!(total > 15_000_000 && total < 16 * 1024 * 1024, "{total}");
        let used = total - free;
        assert!(
            (1_000_000..1_100_000).contains(&used),
            "the file's clusters: {used}"
        );
        // whole: asked again it answers at once, the same
        let before = out;
        space(&mut c, start, &mut s, false, &mut out).unwrap();
        assert_eq!(out, before);
        let mut fresh = Space::default();
        let mut n = 0;
        while {
            space(&mut c, start, &mut fresh, n == 0, &mut out).unwrap();
            n += 1;
            out[16] == 0
        } {}
        assert_eq!(out, before, "from the start again");
        assert_eq!(
            space(&mut c, start, &mut s, false, &mut [0u8; 4]),
            Err("no room")
        );
    }

    /// R801: the library's page and a song's gain read each song's tags
    /// straight from where it lies: no name looked up again for a read, no
    /// FAT followed from the song's start.
    #[test]
    fn a_library_page_finds_each_song_once() {
        struct Reads<'a>(&'a mut Card, u32);
        impl BlockDevice for Reads<'_> {
            fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
                self.1 += 1;
                self.0.read_blocks(lba, buf)
            }
            fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
                self.0.write_blocks(lba, buf)
            }
        }
        let mut song = tagged(
            &[(b"TIT2", "One"), (b"TPE1", "Two"), (b"TALB", "Three")],
            None,
            false,
        );
        song.resize(600_000, 0);
        let files: Vec<(std::string::String, &[u8])> = (0..8)
            .map(|k| (std::format!("SONG{k}.MP3"), &song[..]))
            .collect();
        let files: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), *d)).collect();
        let (mut card, start) = card_of(&files);
        let mut out = vec![0u8; LIST_MAX * ROW + 64 * 1024];
        let mut c = Reads(&mut card, 0);
        let n = library(&mut c, start, 0, &mut out, &mut { Places::NEW }).unwrap();
        assert!(out[..n].starts_with(b"0|One|Two|Three|"));
        let page = c.1;
        let file = open(&mut c, start, b"mus", 7).unwrap();
        c.1 = 0;
        let _ = gain_of(&mut c, start, &file);
        std::println!("a page {page} reads, a gain {}", c.1);
        assert!(page <= 8 * 24, "{page} reads for eight songs");
        assert!(c.1 <= 12, "{} reads for a gain", c.1);
    }

    /// R801: a song is looked for no further than its own folder: the albums
    /// after it are never opened.
    #[test]
    fn a_song_s_search_ends_in_its_own_folder() {
        struct Reads<'a>(&'a mut Card, u32);
        impl BlockDevice for Reads<'_> {
            fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
                self.1 += 1;
                self.0.read_blocks(lba, buf)
            }
            fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
                self.0.write_blocks(lba, buf)
            }
        }
        let (mut card, start) = card_of(&[("NOTE.TXT", b"x")]);
        let (mut scratch, mut piece) = (vec![0u8; SCRATCH], vec![0u8; 2048]);
        for k in 0..12 {
            put_as(
                &mut card,
                start,
                &std::format!("Music/Album {k:02}"),
                std::format!("SONG{k:02}.MP3").as_bytes(),
                4,
                &mut scratch,
                &mut piece,
                &mut |_, out| {
                    out.fill(b'x');
                    out.len()
                },
            )
            .unwrap();
        }
        let mut cost = |n: usize| {
            let mut c = Reads(&mut card, 0);
            let f = open(&mut c, start, b"mus", n).unwrap();
            assert_eq!(f.name(), std::format!("SONG{n:02}.MP3").as_bytes());
            c.1
        };
        let (first, last) = (cost(0), cost(11));
        assert!(first + 11 <= last, "{first} reads, {last} for the last");
    }

    fn card_of(files: &[(&str, &[u8])]) -> (Card, u32) {
        let files: Vec<_> = files
            .iter()
            .map(|(name, data)| rp_fat::format::Entry { name, data })
            .collect();
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 16 * 1024 * 1024 / 512,
            sectors_per_cluster: 8,
            files: &files,
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        (Card(img), start)
    }

    /// An ID3v2.3 tag of text frames and, if `pic`, its picture, the
    /// whole tag unsynchronised when `unsync`; then a little sound.
    fn tagged(words: &[(&[u8; 4], &str)], pic: Option<&[u8]>, unsync: bool) -> Vec<u8> {
        let mut body = Vec::new();
        let mut frame = |id: &[u8; 4], b: &[u8]| {
            body.extend_from_slice(id);
            body.extend((b.len() as u32).to_be_bytes());
            body.extend([0, 0]);
            body.extend_from_slice(b);
        };
        for (id, w) in &words[..words.len().min(1)] {
            frame(id, &[&[0u8][..], w.as_bytes()].concat());
        }
        if let Some(p) = pic {
            frame(b"APIC", &[&b"\0image/jpeg\0\x03\0"[..], p].concat());
        }
        for (id, w) in words.iter().skip(1) {
            frame(id, &[&[0u8][..], w.as_bytes()].concat());
        }
        if unsync {
            let mut o = Vec::new();
            for (k, &x) in body.iter().enumerate() {
                o.push(x);
                if x == 0xFF && body.get(k + 1).is_none_or(|n| *n >= 0xE0 || *n == 0) {
                    o.push(0);
                }
            }
            body = o;
        }
        let n = body.len();
        let mut f = vec![b'I', b'D', b'3', 3, 0, if unsync { 0x80 } else { 0 }];
        f.extend([
            (n >> 21) as u8 & 127,
            (n >> 14) as u8 & 127,
            (n >> 7) as u8 & 127,
            n as u8 & 127,
        ]);
        f.extend(body);
        f.extend([0xFF, 0xFB, 0x90, 0x00]);
        f.extend([0x33; 700]);
        f
    }

    /// A picture's bytes, full of 0xFF (so unsynchronising changes them).
    fn picture(n: usize) -> Vec<u8> {
        let mut p = vec![0xFF, 0xD8, 0xFF, 0xE0];
        p.extend((4..n).map(|k| if k % 5 == 0 { 0xFF } else { (k % 251) as u8 }));
        p
    }

    /// The song's cover read whole, `step` bytes a piece, each piece asked
    /// again from `back` bytes inside the last (as a JPEG reader asks).
    fn cover_of(card: &mut Card, start: u32, song: &mut Song, step: usize, back: usize) -> Vec<u8> {
        let mut got = Vec::new();
        let mut buf = vec![0u8; 4 + step];
        loop {
            let n = cover_piece(&mut *card, start, song, got.len() as u32, &mut buf).unwrap();
            let total = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            got.extend_from_slice(&buf[4..n]);
            if got.len() >= total || n == 4 {
                return got;
            }
            got.truncate(got.len().saturating_sub(back).max(1));
        }
    }

    #[test]
    fn a_song_gives_its_words_and_its_cover_in_pieces() {
        let pic = picture(6416);
        let words: [(&[u8; 4], &str); 3] = [
            (b"TALB", "Violator"),
            (b"TIT2", "Halo"),
            (b"TPE1", "Depeche Mode"),
        ];
        let plain = tagged(&words, Some(&pic), false);
        let stuffed = tagged(&words, Some(&pic), true);
        let bare = tagged(&words[..0], None, false);
        let (mut card, start) = card_of(&[
            ("ONE.MP3", &plain),
            ("TWO.MP3", &stuffed),
            ("BARE.MP3", &bare),
        ]);
        for n in 0..2 {
            let mut s = song(&mut card, start, n).unwrap();
            assert_eq!(
                (s.tags.title.get(), s.tags.artist.get(), s.tags.album.get()),
                (&b"Halo"[..], &b"Depeche Mode"[..], &b"Violator"[..])
            );
            assert_eq!(s.cover(), Some((6416, Kind::Jpeg, false)));
            let mut out = [0u8; 96];
            let k = s.lines(&mut out);
            assert_eq!(text(&out[..k]), "Halo\nDepeche Mode\nViolator\n6416 J S\n");
            // whole, in small pieces, and with every piece asked again
            // from inside the last
            for (step, back) in [(8192, 0), (500, 0), (700, 123), (512, 511)] {
                assert!(
                    cover_of(&mut card, start, &mut s, step, back) == pic,
                    "song {n}, {step}/{back}"
                );
            }
            // an ask from before the last piece starts again, rightly
            let mut buf = [0u8; 4 + 64];
            cover_piece(&mut card, start, &mut s, 6000, &mut buf).unwrap();
            cover_piece(&mut card, start, &mut s, 10, &mut buf).unwrap();
            assert_eq!(&buf[4..], &pic[10..74]);
            // at and past the end: the length alone
            assert_eq!(cover_piece(&mut card, start, &mut s, 6416, &mut buf), Ok(4));
            assert_eq!(
                cover_piece(&mut card, start, &mut s, u32::MAX, &mut buf),
                Ok(4)
            );
        }
        // Both songs are one album: one kept name. A song that says
        // nothing is keyed by its file.
        let (a, b) = (
            song(&mut card, start, 0).unwrap(),
            song(&mut card, start, 1).unwrap(),
        );
        assert_eq!(a.kept_name(), b.kept_name());
        let mut s = song(&mut card, start, 2).unwrap();
        assert!(s.tags.title.is_empty() && s.cover().is_none());
        assert_ne!(s.kept_name(), a.kept_name());
        let mut out = [0u8; 96];
        let k = s.lines(&mut out);
        assert_eq!(text(&out[..k]), "\n\n\n0 - -\n");
        assert_eq!(
            cover_piece(&mut card, start, &mut s, 0, &mut out),
            Err("no cover")
        );
        assert!(song(&mut card, start, 3).is_err());
    }

    /// R760: an Ogg Vorbis or Opus song's own cover, base64 in its
    /// comment packet over several pages (tools/music/
    /// make_ogg_cover_fixtures.py; FFmpeg's reader proved the files): the
    /// front cover chosen over the back before it, read whole in any
    /// pieces, asked again from inside the last or from before it.
    #[test]
    fn an_ogg_song_s_cover_is_read_from_its_comments() {
        let vorbis = include_bytes!("../../../lib/vorbis/data/cover.ogg");
        let opus = include_bytes!("../../../lib/opus/data/cover.opus");
        let front = include_bytes!("../../../lib/vorbis/data/cover-front.jpg");
        let bare = include_bytes!("../../../lib/vorbis/data/stereo-q3.ogg");
        let (mut card, start) = card_of(&[("A.OGG", vorbis), ("B.OPUS", opus), ("C.OGG", bare)]);
        let mut covered = 0;
        for n in 0..3 {
            let mut s = song(&mut card, start, n).unwrap();
            let name = &s.file.path[..s.file.len];
            if name.ends_with(b"C.OGG") {
                assert!(s.cover().is_none(), "a song with no picture has no cover");
                continue;
            }
            covered += 1;
            assert_eq!(s.cover(), Some((front.len() as u32, Kind::Jpeg, false)));
            for (step, back) in [(8192, 0), (500, 0), (700, 123), (512, 511), (1, 0)] {
                assert!(
                    cover_of(&mut card, start, &mut s, step, back) == front,
                    "song {n}, {step}/{back}"
                );
            }
            let mut buf = [0u8; 4 + 64];
            cover_piece(&mut card, start, &mut s, 6000, &mut buf).unwrap();
            cover_piece(&mut card, start, &mut s, 10, &mut buf).unwrap();
            assert_eq!(&buf[4..], &front[10..74]);
            let end = front.len() as u32;
            assert_eq!(cover_piece(&mut card, start, &mut s, end, &mut buf), Ok(4));
        }
        assert_eq!(covered, 2);
    }

    /// A damaged Ogg cover (its text cut, its block's lengths lying) gives
    /// no cover or a short one, never a hang or a panic.
    #[test]
    fn a_broken_ogg_cover_never_hangs() {
        let vorbis = include_bytes!("../../../lib/vorbis/data/cover.ogg");
        for cut in (0..vorbis.len()).step_by(211) {
            let (mut card, start) = card_of(&[("A.OGG", &vorbis[..cut])]);
            if let Ok(mut s) = song(&mut card, start, 0)
                && s.cover().is_some()
            {
                let _ = cover_of(&mut card, start, &mut s, 4096, 0);
            }
        }
        let mut junk = vorbis.to_vec();
        for k in (60..junk.len().min(12_000)).step_by(97) {
            junk[k] ^= 0x5A;
            let (mut card, start) = card_of(&[("A.OGG", &junk)]);
            if let Ok(mut s) = song(&mut card, start, 0)
                && s.cover().is_some()
            {
                let _ = cover_of(&mut card, start, &mut s, 4096, 0);
            }
            junk[k] ^= 0x5A;
        }
    }

    /// R1085 (2026-12-24): the card's own shape, an album in `Music/MP3s`,
    /// its songs listed after those already there and their folder's
    /// picture found; a disc's folder in it too; more folders than the 24
    /// once walked; and a path too long to hold left out, whole.
    #[test]
    fn albums_are_found_however_deep_they_lie() {
        let plain = tagged(&[(b"TALB", "Low")], None, false);
        let (mut card, start) = card_of(&[("ROOT.MP3", &plain)]);
        let mut scratch = vec![0u8; SCRATCH];
        let mut piece = vec![0u8; 2048];
        let pic = picture(9_000);
        let mut put = |card: &mut Card, dir: &str, name: &str, data: &[u8]| {
            put_as(
                &mut *card,
                start,
                dir,
                name.as_bytes(),
                data.len(),
                &mut scratch,
                &mut piece,
                &mut |at, out| {
                    let n = out.len().min(data.len() - at);
                    out[..n].copy_from_slice(&data[at..at + n]);
                    n
                },
            )
            .unwrap();
        };
        let album = "Music/MP3s/The Magic of Christmas- Songs From Call Me Claus";
        put(&mut card, "Music/MP3s", "Loose.mp3", &plain);
        put(&mut card, album, "01 One.mp3", &plain);
        put(&mut card, album, "02 Two.mp3", &plain);
        put(&mut card, album, "Folder.jpg", &pic);
        put(
            &mut card,
            &std::format!("{album}/Disc 2"),
            "03 Three.mp3",
            &plain,
        );
        for k in 0..30 {
            put(&mut card, &std::format!("Music/Z{k:02}"), "S.mp3", &plain);
        }
        let long = "L".repeat(60);
        let far = std::format!("Music/{long}/{long}/{long}/{long}");
        {
            let mut vol = AnyVolume::mount(&mut card, start).unwrap();
            let mut scratch = vec![0u8; SCRATCH];
            for (at, _) in far.match_indices('/').chain([(far.len(), "")]) {
                match &mut vol {
                    AnyVolume::Fat(v) => v.mkdir(&far[..at], &mut scratch).is_ok(),
                    AnyVolume::ExFat(v) => v.mkdir(&far[..at], &mut scratch).is_ok(),
                };
            }
            vol.put(&std::format!("{far}/Far.mp3"), &plain, &mut scratch)
                .map(|_| ())
                .unwrap();
        }
        let mut out = vec![0u8; 8192];
        let n = list(&mut card, start, b"mus", &mut out).unwrap();
        let said = std::str::from_utf8(&out[..n]).unwrap();
        let names: Vec<_> = said.lines().map(|l| l.split_once('|').unwrap().1).collect();
        assert_eq!(names[..2], ["ROOT.MP3", "Loose.mp3"]);
        assert_eq!(names.iter().filter(|n| **n == "S.mp3").count(), 30);
        assert_eq!(names[32..], ["01 One.mp3", "02 Two.mp3", "03 Three.mp3"]);
        let mut path = [0u8; PATH];
        let mut vol = AnyVolume::mount(&mut card, start).unwrap();
        let (n, _) = find(&mut vol, b"mus", 32, &mut path).unwrap();
        assert_eq!(path[..n], *std::format!("{album}/01 One.mp3").as_bytes());
        let mut s = song(&mut card, start, 32).unwrap();
        assert_eq!(cover_of(&mut card, start, &mut s, 4096, 0), pic);
    }

    /// R749: songs in the Music folder and in its album folders are
    /// listed after the root's; an album folder's `Folder.jpg` is its
    /// songs' cover (the better-known name first, case ignored), a loose
    /// song's folder's picture is no song's, and a song's own cover wins.
    #[test]
    fn album_folders_list_their_songs_and_lend_them_their_picture() {
        let words: [(&[u8; 4], &str); 1] = [(b"TALB", "Low")];
        let plain = tagged(&words, None, false);
        let (mut card, start) = card_of(&[("ROOT.MP3", &plain)]);
        let mut scratch = vec![0u8; SCRATCH];
        let mut piece = vec![0u8; 2048];
        let mut put = |card: &mut Card, dir: &str, name: &str, data: &[u8]| {
            put_as(
                &mut *card,
                start,
                dir,
                name.as_bytes(),
                data.len(),
                &mut scratch,
                &mut piece,
                &mut |at, out| {
                    let n = out.len().min(data.len() - at);
                    out[..n].copy_from_slice(&data[at..at + n]);
                    n
                },
            )
            .unwrap();
        };
        let (front, folder) = (picture(9_000), picture(12_000));
        put(&mut card, "Music", "LOOSE.MP3", &plain);
        put(&mut card, "Music", "Folder.jpg", &front);
        put(&mut card, "Music/Low", "A.MP3", &plain);
        put(&mut card, "Music/Low", "front.jpg", &front);
        put(&mut card, "Music/Low", "FOLDER.JPG", &folder);
        put(&mut card, "Music/Bare", "B.MP3", &plain);
        let mut out = [0u8; 256];
        let n = list(&mut card, start, b"mus", &mut out).unwrap();
        let listed = text(&out[..n]);
        assert!(listed.starts_with("0|ROOT.MP3\n1|LOOSE.MP3\n"), "{listed}");
        assert!(
            listed.contains("|A.MP3\n") && listed.contains("|B.MP3\n"),
            "{listed}"
        );
        let at = |name: &str| {
            listed
                .lines()
                .find(|l| l.ends_with(name))
                .and_then(|l| l.split('|').next()?.parse::<usize>().ok())
                .unwrap()
        };
        // the root's and the Music folder's own: no folder picture
        assert!(
            song(&mut card, start, at("ROOT.MP3"))
                .unwrap()
                .cover()
                .is_none()
        );
        assert!(
            song(&mut card, start, at("LOOSE.MP3"))
                .unwrap()
                .cover()
                .is_none()
        );
        // the album's: Folder.jpg over front.jpg, whole
        let mut a = song(&mut card, start, at("A.MP3")).unwrap();
        assert_eq!(a.cover(), Some((12_000, Kind::Jpeg, false)));
        assert!(cover_of(&mut card, start, &mut a, 4096, 0) == folder);
        // an album folder with no picture: none
        assert!(
            song(&mut card, start, at("B.MP3"))
                .unwrap()
                .cover()
                .is_none()
        );
        // the album's pictures aren't the Pictures page's
        assert_eq!(list(&mut card, start, b"pic", &mut out), Ok(0));
    }

    /// R1062: a song's `.lrc` beside it (case ignored, in the root, the
    /// Music folder or an album's) is read whole; a song without one has
    /// none, another song's never.
    #[test]
    fn a_songs_lrc_beside_it_is_its_lyrics() {
        let words: [(&[u8; 4], &str); 1] = [(b"TALB", "Low")];
        let plain = tagged(&words, None, false);
        let (mut card, start) = card_of(&[("ROOT.MP3", &plain)]);
        let mut scratch = vec![0u8; SCRATCH];
        let mut piece = vec![0u8; 2048];
        let mut put = |card: &mut Card, dir: &str, name: &str, data: &[u8]| {
            put_as(
                &mut *card,
                start,
                dir,
                name.as_bytes(),
                data.len(),
                &mut scratch,
                &mut piece,
                &mut |at, out| {
                    let n = out.len().min(data.len() - at);
                    out[..n].copy_from_slice(&data[at..at + n]);
                    n
                },
            )
            .unwrap();
        };
        let lrc = b"[ar:Bowie]\n[00:01.50]Ground control\n[00:04.00]to Major Tom\n";
        put(&mut card, "Music/Low", "Space Oddity.mp3", &plain);
        put(&mut card, "Music/Low", "SPACE ODDITY.LRC", lrc);
        put(&mut card, "Music/Low", "Heroes.mp3", &plain);
        put(&mut card, "Music", "Loose.mp3", &plain);
        put(&mut card, "Music", "Loose.lrc", b"[00:00.00]loose\n");
        let mut out = [0u8; 256];
        let n = list(&mut card, start, b"mus", &mut out).unwrap();
        let listed = text(&out[..n]);
        let at = |name: &str| {
            listed
                .lines()
                .find(|l| l.ends_with(name))
                .and_then(|l| l.split('|').next()?.parse::<usize>().ok())
                .unwrap()
        };
        let mut lyr = [0u8; LYRICS_MAX];
        let mut of = |card: &mut Card, name: &str| {
            let s = song(&mut *card, start, at(name)).unwrap();
            let n = lyrics(&mut *card, start, &s.file, &s.tags, &mut lyr).unwrap();
            lyr[..n].to_vec()
        };
        assert_eq!(of(&mut card, "Space Oddity.mp3"), lrc.to_vec());
        assert_eq!(of(&mut card, "Heroes.mp3"), b"".to_vec());
        assert_eq!(of(&mut card, "Loose.mp3"), b"[00:00.00]loose\n".to_vec());
        assert_eq!(of(&mut card, "ROOT.MP3"), b"".to_vec());
    }

    /// Finding 47: a name that differs in its dashes, dots, spaces or track
    /// number is the song's still; "Artist - Title" is too; one that could
    /// be two songs' is nobody's.
    #[test]
    fn lyrics_are_found_by_a_looser_name_and_never_for_two_songs() {
        let key = |n: &str| name_key(n.as_bytes());
        for (a, b, same) in [
            ("03 - Glistening.mp3", "glistening.lrc", true),
            ("Glistening.mp3", "03_Glistening.lrc", true),
            ("1-03 The_Long.Way.mp3", "The Long Way.lrc", true),
            ("01 Intro.mp3", "09 Intro.lrc", false),
            ("Low.mp3", "Lower.lrc", false),
            ("1979.mp3", "1980.lrc", false),
            ("99.mp3", "98.lrc", false),
            ("TheLong.mp3", "The Long.lrc", false),
        ] {
            assert_eq!(one_song(key(a), key(b)), same, "{a}, {b}");
        }
        let plain = tagged(&[(b"TPE1", "Low Band"), (b"TIT2", "A Song")], None, false);
        let (mut card, start) = card_of(&[("ROOT.MP3", &plain)]);
        let (mut scratch, mut piece) = (vec![0u8; SCRATCH], vec![0u8; 2048]);
        for (dir, name, data) in [
            ("Music/A", "03 - Glistening.mp3", &plain[..]),
            ("Music/A", "glistening.lrc", b"[00:01.00]loose\n"),
            // two songs of one name but for the number: nobody's
            ("Music/A", "01 Intro.mp3", &plain),
            ("Music/A", "09 Intro.mp3", &plain),
            ("Music/A", "Intro.lrc", b"[00:01.00]whose\n"),
            // two files that fit: neither
            ("Music/A", "Twice.mp3", &plain),
            ("Music/A", "01 Twice.lrc", b"[00:01.00]one\n"),
            ("Music/A", "02 Twice.lrc", b"[00:01.00]two\n"),
            // by its tags
            ("Music/B", "Track 7.mp3", &plain),
            ("Music/B", "low band - a song.lrc", b"[00:01.00]tags\n"),
        ] {
            let mut fill = |at: usize, out: &mut [u8]| {
                let n = out.len().min(data.len() - at);
                out[..n].copy_from_slice(&data[at..at + n]);
                n
            };
            let n = name.as_bytes();
            put_as(
                &mut card,
                start,
                dir,
                n,
                data.len(),
                &mut scratch,
                &mut piece,
                &mut fill,
            )
            .unwrap();
        }
        let mut out = [0u8; 1024];
        let n = list(&mut card, start, b"mus", &mut out).unwrap();
        let listed = text(&out[..n]);
        for (name, want) in [
            ("Glistening.mp3", &b"[00:01.00]loose\n"[..]),
            ("01 Intro.mp3", b""),
            ("09 Intro.mp3", b""),
            ("Twice.mp3", b""),
            ("Track 7.mp3", b"[00:01.00]tags\n"),
        ] {
            let line = listed.lines().find(|l| l.ends_with(name)).unwrap();
            let at = line.split('|').next().unwrap().parse().unwrap();
            let s = song(&mut card, start, at).unwrap();
            let mut lyr = [0u8; 64];
            let n = lyrics(&mut card, start, &s.file, &s.tags, &mut lyr).unwrap();
            assert_eq!(&lyr[..n], want, "{name}");
        }
    }

    /// Finding 47: what was found online is kept by the song, and so is that
    /// nobody had any, for a month; the list of those keeps the newest.
    #[test]
    fn lyrics_found_online_are_kept_and_a_miss_is_too() {
        let (mut card, start) = card_of(&[("ONE.TXT", b"x")]);
        let (mut scratch, mut out) = (vec![0u8; SCRATCH + 4096], [0u8; 256]);
        let a = lyrics_key(b"Low Band", b"A Song", 257);
        assert_eq!(a, lyrics_key(b"low_band", b"a-song", 257));
        assert_ne!(
            a,
            lyrics_key(b"Low Band", b"A Song", 240),
            "another version"
        );
        let mut kept = |card: &mut Card, k, day| lyrics_kept(card, start, k, day, &mut out);
        assert_eq!(kept(&mut card, a, 9_000), Kept::Unknown);
        lyrics_keep(&mut card, start, a, None, 9_000, &mut scratch).unwrap();
        assert_eq!(kept(&mut card, a, 9_029), Kept::Nobody);
        assert_eq!(kept(&mut card, a, 9_030), Kept::Unknown, "asked again");
        for k in 0..MISSED as u32 - 1 {
            lyrics_keep(&mut card, start, 1_000 + k, None, 9_001, &mut scratch).unwrap();
        }
        assert_eq!(kept(&mut card, a, 9_001), Kept::Nobody);
        lyrics_keep(&mut card, start, 5, None, 9_001, &mut scratch).unwrap();
        assert_eq!(kept(&mut card, a, 9_001), Kept::Unknown, "off the end");
        let words = b"[00:01.00]words\n";
        lyrics_keep(&mut card, start, a, Some(words), 9_002, &mut scratch).unwrap();
        assert_eq!(kept(&mut card, a, 20_000), Kept::Words(words.len()));
        assert_eq!(&out[..words.len()], words);
    }

    /// R749: a picture of the card chosen by hand is copied on the card
    /// as the song's album cover; one too big or not a picture is not.
    #[test]
    fn a_picture_chosen_is_copied_as_the_album_s_cover() {
        let words: [(&[u8; 4], &str); 2] = [(b"TALB", "Heroes"), (b"TPE1", "Bowie")];
        let one = tagged(&words, None, false);
        let pic = picture(70_000);
        let fake = b"not a picture at all, only words".repeat(10);
        let (mut card, start) = card_of(&[("ONE.MP3", &one), ("A.JPG", &pic), ("B.JPG", &fake)]);
        let s = song(&mut card, start, 0).unwrap();
        assert!(s.cover().is_none());
        let mut scratch = vec![0u8; SCRATCH];
        let mut piece = vec![0u8; 4096];
        assert_eq!(
            keep_cover_from(&mut card, start, &s, 1, &mut scratch, &mut piece),
            Err("not a picture")
        );
        assert_eq!(
            keep_cover_from(&mut card, start, &s, 9, &mut scratch, &mut piece),
            Err("no such picture")
        );
        assert_eq!(
            keep_cover_from(&mut card, start, &s, 0, &mut scratch, &mut piece),
            Ok(())
        );
        let mut again = song(&mut card, start, 0).unwrap();
        assert_eq!(again.cover(), Some((70_000, Kind::Jpeg, true)));
        assert!(
            cover_of(&mut card, start, &mut again, 4096, 0) == pic,
            "copied whole"
        );
    }

    #[test]
    fn a_cover_found_is_kept_for_its_album_and_only_a_picture_is() {
        let words: [(&[u8; 4], &str); 2] = [(b"TALB", "Technique"), (b"TPE1", "New Order")];
        let (one, two) = (tagged(&words, None, false), tagged(&words, None, false));
        let (mut card, start) = card_of(&[("ONE.MP3", &one), ("TWO.MP3", &two)]);
        let s = song(&mut card, start, 0).unwrap();
        assert!(s.cover().is_none());
        let mut scratch = vec![0u8; SCRATCH];
        let mut piece = vec![0u8; 2048];
        let mut keep = |card: &mut Card, data: &[u8]| {
            keep_cover(
                &mut *card,
                start,
                &s,
                data.len(),
                &mut scratch,
                &mut piece,
                &mut |at, out| {
                    let n = out.len().min(data.len() - at);
                    out[..n].copy_from_slice(&data[at..at + n]);
                    n
                },
            )
        };
        // The network's bytes are not trusted: a web page, nothing, and
        // a "picture" of 600 KB are all refused and nothing is written.
        assert_eq!(
            keep(&mut card, b"<html>404 Not Found</html>"),
            Err("not a picture")
        );
        assert_eq!(keep(&mut card, b""), Err("not a cover's size"));
        assert_eq!(
            keep(&mut card, &picture(COVER_MAX + 1)),
            Err("not a cover's size")
        );
        assert!(song(&mut card, start, 0).unwrap().cover().is_none());
        // A picture is kept, and the album's other song has it too.
        let pic = picture(15_000);
        assert_eq!(keep(&mut card, &pic), Ok(()));
        let mut other = song(&mut card, start, 1).unwrap();
        assert_eq!(other.cover(), Some((15_000, Kind::Jpeg, true)));
        assert!(cover_of(&mut card, start, &mut other, 4096, 100) == pic);
        // A better one found later takes its place.
        let better = picture(20_000);
        assert_eq!(keep(&mut card, &better), Ok(()));
        let mut again = song(&mut card, start, 0).unwrap();
        assert!(cover_of(&mut card, start, &mut again, 8192, 0) == better);
        // The songs list is as it was: a kept cover is no song.
        let mut out = [0u8; 128];
        let n = list(&mut card, start, b"mus", &mut out).unwrap();
        assert_eq!(text(&out[..n]), "0|ONE.MP3\n1|TWO.MP3\n");
        // nor one of the user's pictures
        assert_eq!(list(&mut card, start, b"pic", &mut out), Ok(0));
    }

    /// R896 (2026-12-19): a song's own big picture gives way to its album's
    /// kept small copy once there is one; a small own picture stays its
    /// own.
    #[test]
    fn a_big_own_cover_gives_way_to_the_albums_kept_small_copy() {
        let big = picture(BIG_COVER as usize + 8_000);
        let little = picture(9_000);
        let a: [(&[u8; 4], &str); 2] = [(b"TALB", "Max Tribute"), (b"TPE1", "Tenacious D")];
        let b: [(&[u8; 4], &str); 2] = [(b"TALB", "Bandwagon"), (b"TPE1", "Small Own")];
        let one = tagged(&a, Some(&big), false);
        let two = tagged(&b, Some(&little), false);
        let (mut card, start) = card_of(&[("ONE.MP3", &one), ("TWO.MP3", &two)]);
        let s = song(&mut card, start, 0).unwrap();
        assert_eq!(s.cover(), Some((big.len() as u32, Kind::Jpeg, false)));
        let small = picture(6_000);
        let mut scratch = vec![0u8; SCRATCH];
        let mut piece = vec![0u8; 2048];
        let mut keep = |card: &mut Card, song: &Song, data: &[u8]| {
            keep_cover(
                &mut *card,
                start,
                song,
                data.len(),
                &mut scratch,
                &mut piece,
                &mut |at, out| {
                    let n = out.len().min(data.len() - at);
                    out[..n].copy_from_slice(&data[at..at + n]);
                    n
                },
            )
        };
        assert_eq!(keep(&mut card, &s, &small), Ok(()));
        let mut again = song(&mut card, start, 0).unwrap();
        assert_eq!(
            again.cover(),
            Some((6_000, Kind::Jpeg, true)),
            "the kept copy"
        );
        assert!(cover_of(&mut card, start, &mut again, 4096, 0) == small);
        // a small own picture is read as it is, a copy kept or not
        let t = song(&mut card, start, 1).unwrap();
        assert_eq!(keep(&mut card, &t, &picture(5_000)), Ok(()));
        let t = song(&mut card, start, 1).unwrap();
        assert_eq!(t.cover(), Some((9_000, Kind::Jpeg, false)));
    }

    fn fat_card() -> (Card, u32) {
        let files = [
            rp_fat::format::Entry {
                name: "RPIC0A.PAK",
                data: b"the icon pack",
            },
            rp_fat::format::Entry {
                name: "PEOPLE.VCF",
                data: b"BEGIN:VCARD\r\nFN:Ada\r\nEND:VCARD\r\n",
            },
            rp_fat::format::Entry {
                name: "WORK.ICS",
                data: b"BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n",
            },
            rp_fat::format::Entry {
                name: "ADA.JPG",
                data: &[0xFF, 0xD8, 0xFF, 0xD9],
            },
            rp_fat::format::Entry {
                name: "SONG.MP3",
                data: &SONG,
            },
        ];
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 16 * 1024 * 1024 / 512,
            sectors_per_cluster: 8,
            files: &files,
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        (Card(img), start)
    }

    fn exfat_card() -> (Card, u32) {
        let sectors = 64 * 1024 * 1024 / 512;
        let o = rp_fat::mkfs::Options {
            fs: Some(rp_fat::mkfs::Fs::ExFat),
            cluster_bytes: Some(4096),
            align_sectors: None,
            label: "FILES",
            serial: 0x1234_5678,
        };
        let l = rp_fat::mkfs::plan(sectors, &o).expect("an exFAT layout");
        let mut c = Card(vec![0; sectors as usize * 512]);
        rp_fat::mkfs::write(&mut c, &l, &mut vec![0u8; 16 * 1024]).expect("formatted");
        (c, l.part_start)
    }

    fn text(b: &[u8]) -> String {
        String::from_utf8_lossy(b).into_owned()
    }

    #[test]
    fn files_of_a_kind_are_listed_read_and_written_on_fat_and_exfat() {
        for (mut card, start) in [fat_card(), exfat_card()] {
            let mut out = [0u8; 512];
            // An export first: the folder is made, the file listed after
            // the root's.
            let mut scratch = [0u8; SCRATCH + 4096];
            put(
                &mut card,
                start,
                b"contacts.vcf",
                b"BEGIN:VCARD\r\nEND:VCARD\r\n",
                &mut scratch,
            )
            .unwrap();
            put(
                &mut card,
                start,
                b"contacts.vcf",
                b"BEGIN:VCARD\r\nFN:Bo\r\nEND:VCARD\r\n",
                &mut scratch,
            )
            .unwrap();
            let n = list(&mut card, start, b"vcf", &mut out).unwrap();
            let l = text(&out[..n]);
            let names: Vec<&str> = l.lines().collect();
            assert!(names.last().unwrap().ends_with("|contacts.vcf"), "{l}");
            let k = names.len() - 1;
            let n = read(&mut card, start, b"vcf", k, 0, &mut out).unwrap();
            // Written in place of the first: the second's bytes.
            assert_eq!(&out[..n], b"BEGIN:VCARD\r\nFN:Bo\r\nEND:VCARD\r\n");
            assert_eq!(
                read(&mut card, start, b"vcf", 99, 0, &mut out),
                Err("no such file")
            );
            assert_eq!(
                read(&mut card, start, b"vcf", k, 0, &mut [0u8; 4]),
                Err("too big to read")
            );
            // Other kinds aren't listed as these.
            let n = list(&mut card, start, b"exe", &mut out).unwrap();
            assert_eq!(n, 0);
        }
        // The FAT card's own files, by kind.
        let (mut card, start) = fat_card();
        let mut out = [0u8; 256];
        let n = list(&mut card, start, b"ics", &mut out).unwrap();
        assert_eq!(text(&out[..n]), "0|WORK.ICS\n");
        let n = list(&mut card, start, b"pic", &mut out).unwrap();
        assert_eq!(text(&out[..n]), "0|ADA.JPG\n");
        // A picture: its size first, then from the offset asked.
        let n = read(&mut card, start, b"pic", 0, 0, &mut out).unwrap();
        assert_eq!(&out[..n], &[4, 0, 0, 0, 0xFF, 0xD8, 0xFF, 0xD9]);
        let n = read(&mut card, start, b"pic", 0, 2, &mut out).unwrap();
        assert_eq!(&out[..n], &[4, 0, 0, 0, 0xFF, 0xD9]);
        let n = read(&mut card, start, b"pic", 0, 9, &mut out).unwrap();
        assert_eq!(&out[..n], &[4, 0, 0, 0]);
        let n = read(&mut card, start, b"pic", 0, 0, &mut out[..6]).unwrap();
        assert_eq!(&out[..n], &[4, 0, 0, 0, 0xFF, 0xD8]);
    }

    #[test]
    fn an_export_never_names_a_path_or_another_kind() {
        for bad in [
            &b"../evil.vcf"[..],
            b"a/b.vcf",
            b"a\\b.ics",
            b"RPIC0A.PAK",
            b".vcf",
            b"x.exe",
            b"name:.ics",
            b"",
            b"a_very_long_name_that_goes_on_past_forty_bytes.vcf",
            b"a..b.md",
            b"photo.jpg",
            b"plan.txt.exe",
            b".md",
        ] {
            assert!(!name_ok(bad), "{}", text(bad));
        }
        assert!(name_ok(b"Contacts 2026-11-23.vcf"));
        assert!(name_ok(b"calendar.ics"));
        for good in [
            &b"Note.md"[..],
            b"a.MD",
            b"Plan 2.txt",
            b"Note-1.svg",
            b"Note-2.png",
        ] {
            assert!(name_ok(good), "{}", text(good));
        }
        let (mut card, start) = fat_card();
        let mut scratch = [0u8; SCRATCH + 4096];
        assert_eq!(
            put(&mut card, start, b"RPIC0A.PAK", b"x", &mut scratch),
            Err("not a name an export may have")
        );
    }

    #[test]
    fn a_long_file_streams_in_and_out_in_pieces_on_fat_and_exfat() {
        for (mut card, start) in [fat_card(), exfat_card()] {
            // 300 KB, past the image's 256 KB pool: given in odd pieces.
            let data: Vec<u8> = (0..300_000u32).map(|i| b'a' + (i % 26) as u8).collect();
            let mut scratch = [0u8; SCRATCH];
            let mut piece = [0u8; 4096 + 100];
            put_from(
                &mut card,
                start,
                b"Long note.md",
                data.len(),
                &mut scratch,
                &mut piece,
                &mut |at, out| {
                    let n = out.len().min(777).min(data.len() - at);
                    out[..n].copy_from_slice(&data[at..at + n]);
                    n
                },
            )
            .unwrap();
            // Listed as text, read back a piece at a time after its size.
            let mut out = vec![0u8; 512];
            let n = list(&mut card, start, b"txt", &mut out).unwrap();
            let l = text(&out[..n]);
            let k: usize = l
                .lines()
                .last()
                .unwrap()
                .split('|')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            assert!(
                l.ends_with(
                    "|Long note.md
"
                ),
                "{l}"
            );
            let mut back = Vec::new();
            let mut buf = vec![0u8; 65_536];
            loop {
                let n = read(&mut card, start, b"txt", k, back.len() as u64, &mut buf).unwrap();
                assert_eq!(u32::from_le_bytes(buf[..4].try_into().unwrap()), 300_000);
                if n == 4 {
                    break;
                }
                back.extend_from_slice(&buf[4..n]);
            }
            assert_eq!(back, data);
            // An app that runs short: refused, the file as it was.
            assert_eq!(
                put_from(
                    &mut card,
                    start,
                    b"Long note.md",
                    10_000,
                    &mut scratch,
                    &mut piece,
                    &mut |at, out| {
                        let n = out.len().min(5_000usize.saturating_sub(at));
                        out[..n].fill(b'x');
                        n
                    },
                ),
                Err("the app's file was short")
            );
            let n = read(&mut card, start, b"txt", k, 0, &mut buf).unwrap();
            assert_eq!(&buf[4..n], &data[..n - 4]);
            // An empty file, and one past the cap.
            put(
                &mut card,
                start,
                b"empty.txt",
                b"",
                &mut [0u8; SCRATCH + 512],
            )
            .unwrap();
            assert_eq!(
                put_from(
                    &mut card,
                    start,
                    b"huge.md",
                    WRITE_MAX + 1,
                    &mut scratch,
                    &mut piece,
                    &mut |_, _| 0,
                ),
                Err("too big to write")
            );
        }
    }

    /// R758: a FLAC is listed by its own comments and its cover found by
    /// its PICTURE block (our own fixture: made-up words, an 8 x 8 PNG); a
    /// WAV by its INFO list; an MP3 as before.
    #[test]
    fn flac_and_wav_songs_are_listed_by_their_own_tags() {
        let flac = include_bytes!("../../../lib/flac/data/tagged.flac");
        let mut read = |at: u64, out: &mut [u8]| {
            let at = (at as usize).min(flac.len());
            let n = out.len().min(flac.len() - at);
            out[..n].copy_from_slice(&flac[at..at + n]);
            n
        };
        let t = tags_of(flac.len() as u64, &mut read);
        assert_eq!(t.title.get(), b"Test Tone");
        assert_eq!(t.artist.get(), b"Fixture Band");
        assert_eq!(t.album.get(), b"Fixture Album");
        let c = t.cover.expect("the cover found");
        assert_eq!(c.kind, Kind::Png);
        assert_eq!(&flac[c.at as usize..c.at as usize + 4], b"\x89PNG");
        assert!(c.at as usize + c.len as usize <= flac.len());
        // a WAV's INFO list
        let mut wav = b"RIFF\0\0\0\0WAVE".to_vec();
        let mut info = b"INFO".to_vec();
        for (k, v) in [
            (b"INAM", &b"Wave Title\0"[..]),
            (b"IART", b"Wave Band\0"),
            (b"IPRD", b"Wave Album\0"),
        ] {
            info.extend_from_slice(k);
            info.extend_from_slice(&(v.len() as u32).to_le_bytes());
            info.extend_from_slice(v);
            if v.len() % 2 == 1 {
                info.push(0);
            }
        }
        wav.extend_from_slice(b"LIST");
        wav.extend_from_slice(&(info.len() as u32).to_le_bytes());
        wav.extend_from_slice(&info);
        let mut read = |at: u64, out: &mut [u8]| {
            let at = (at as usize).min(wav.len());
            let n = out.len().min(wav.len() - at);
            out[..n].copy_from_slice(&wav[at..at + n]);
            n
        };
        let t = tags_of(wav.len() as u64, &mut read);
        assert_eq!(
            (t.title.get(), t.artist.get(), t.album.get()),
            (&b"Wave Title"[..], &b"Wave Band"[..], &b"Wave Album"[..])
        );
        assert!(t.cover.is_none());
        assert_eq!(
            extensions(b"mus"),
            &[
                &b".mp3"[..],
                b".flac",
                b".wav",
                b".m4a",
                b".aac",
                b".ogg",
                b".oga",
                b".opus",
                b".wma"
            ]
        );
    }

    /// A Windows Media song is listed by its own tags, its length and its
    /// picture (added here: a kind, a length and two names before it); one
    /// copy-protected, or of a coding that isn't played, says so.
    #[test]
    fn a_wma_is_listed_by_its_own_tags() {
        let wma = &include_bytes!("../../../lib/asf/data/tones.wma")[..];
        let file = |b: Vec<u8>| {
            move |at: u64, out: &mut [u8]| {
                let from = b.get(at as usize..).unwrap_or(&[]);
                let n = out.len().min(from.len());
                out[..n].copy_from_slice(&from[..n]);
                n
            }
        };
        let t = tags_of(wma.len() as u64, &mut file(wma.to_vec()));
        assert_eq!(
            [t.title, t.artist, t.album, t.genre]
                .each_ref()
                .map(rp_mp3::id3::Text::get),
            [&b"Two Tones"[..], b"RetroPane", b"Test Album", b"Test"]
        );
        assert_eq!((t.track, t.cover.is_none()), (7, true));
        let whole = rp_asf::Asf::open(&mut { wma }).unwrap();
        assert_eq!(
            secs_of(wma.len() as u64, &mut file(wma.to_vec())),
            whole.length / 1000
        );
        // the genre's place taken by a picture
        let wide = |s: &str| {
            s.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        let (was, name) = (wide("WM/Genre"), wide("WM/Picture"));
        let at = wma.windows(was.len()).position(|w| w == was).unwrap();
        let old = usize::from(u16::from_le_bytes([wma[at - 2], wma[at - 1]]));
        let mut pic = vec![3, 7, 0, 0, 0];
        pic.extend(wide("image/jpeg\0front\0"));
        pic.extend(b"\xFF\xD8\xFF\xE0abc");
        let mut new = ((name.len() + 2) as u16).to_le_bytes().to_vec();
        new.extend(&name);
        new.extend([0, 0, 1, 0]);
        new.extend((pic.len() as u16).to_le_bytes());
        new.extend(&pic);
        let words = usize::from(u16::from_le_bytes([wma[at + old + 2], wma[at + old + 3]]));
        let mut b = wma.to_vec();
        b.splice(at - 2..at + old + 4 + words, new.iter().copied());
        let grown = (new.len() - (2 + old + 4 + words)) as u64;
        // (its part's length says so)
        let part = b"\x40\xA4\xD0\xD2\x07\xE3\xD2\x11\x97\xF0\x00\xA0\xC9\x5E\xA8\x50";
        let p = b.windows(16).position(|w| w == part).unwrap() + 16;
        let long = u64::from_le_bytes(b[p..p + 8].try_into().unwrap()) + grown;
        b[p..p + 8].copy_from_slice(&long.to_le_bytes());
        let t = tags_of(b.len() as u64, &mut file(b.clone()));
        let c = t.cover.expect("a cover");
        assert_eq!((c.len, c.kind), (7, Kind::Jpeg));
        assert_eq!(&b[c.at as usize..][..7], b"\xFF\xD8\xFF\xE0abc");
        assert_eq!(t.title.get(), b"Two Tones");
        // why the others aren't played
        let coding = wma
            .windows(4)
            .position(|w| w == [0x61, 1, 2, 0] || w == [0x61, 1, 1, 0]);
        let coding = coding.expect("its coding");
        let with = |v: u8| {
            let mut b = wma.to_vec();
            b[coding] = v;
            b
        };
        let mut locked = wma.to_vec();
        locked[p - 16..p]
            .copy_from_slice(b"\xFB\xB3\x11\x22\x23\xBD\xD2\x11\xB4\xB7\x00\xA0\xC9\x55\xFC\x6E");
        let (mut pro, mut lossless) = (with(0x62), with(0x63));
        (pro[coding + 2], lossless[coding + 2]) = (6, 6);
        let (mut card, start) = card_of(&[
            ("A.WMA", wma),
            ("B.WMA", &pro),
            ("C.WMA", &lossless),
            ("D.WMA", &locked),
            ("E.MP3", b"no such file"),
        ]);
        let why: Vec<_> = (0..5)
            .map(|n| {
                let song = open(&mut card, start, b"mus", n).unwrap();
                unplayable(&mut card, start, &song)
            })
            .collect();
        assert_eq!(
            why,
            [
                None,
                Some("it is surround or studio sound"),
                Some("it is surround or studio sound"),
                Some("it is copy-protected"),
                None
            ]
        );
    }

    /// A page of the library walks the folders as far as its own songs and
    /// the next one, not the whole card's for every eight: the first page of
    /// a hundred songs costs what it costs of twenty-five.
    #[test]
    fn a_library_page_walks_no_further_than_its_songs() {
        struct Reads<'a>(&'a mut Card, u32);
        impl BlockDevice for Reads<'_> {
            fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
                self.1 += 1;
                self.0.read_blocks(lba, buf)
            }
            fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
                self.0.write_blocks(lba, buf)
            }
        }
        let cost = |total: usize| {
            let (mut card, start) = card_of(&[("NOTE.TXT", b"x")]);
            let (mut scratch, mut piece) = (vec![0u8; SCRATCH], vec![0u8; 2048]);
            for k in 0..total {
                put_as(
                    &mut card,
                    start,
                    &std::format!("Music/Some Artist - Album {:02}", k / 12),
                    std::format!("{:02} - Some Artist - A Song {k:03}.mp3", k % 12 + 1).as_bytes(),
                    4,
                    &mut scratch,
                    &mut piece,
                    &mut |_, out| {
                        out.fill(b'x');
                        out.len()
                    },
                )
                .unwrap();
            }
            let mut c = Reads(&mut card, 0);
            let mut out = vec![0u8; LIST_MAX * ROW + 64 * 1024];
            let (mut from, mut songs, mut first) = (0, 0, 0);
            loop {
                let n = library(&mut c, start, from, &mut out, &mut { Places::NEW }).unwrap();
                if from == 0 {
                    first = c.1;
                }
                let page = text(&out[..n]);
                let next = page.lines().last().and_then(|l| l.strip_prefix('+'));
                songs += page.lines().count() - usize::from(next.is_some());
                match next {
                    Some(k) => from = k.parse().unwrap(),
                    None => break,
                }
            }
            assert_eq!(songs, total, "every song is on a page");
            first
        };
        let (few, many) = (cost(25), cost(100));
        std::println!("the first page: {few} reads of 25 songs, {many} of 100");
        assert!(many <= few + 8, "{few} reads, {many} with more songs");
    }

    /// R758: a library past 40 songs is listed whole (the user had 50),
    /// numbered past 99.
    #[test]
    fn a_library_of_hundreds_is_listed_whole() {
        // (and its library comes in pages, each naming the next)
        let names: Vec<String> = (0..20).map(|i| format!("P{i:03}.MP3")).collect();
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"ID3"[..])).collect();
        let (mut card, start) = card_of(&files);
        let mut out = vec![0u8; 64 * 1024];
        let n = library(&mut card, start, 0, &mut out, &mut { Places::NEW }).unwrap();
        let page = text(&out[..n]);
        assert_eq!(page.lines().count(), LIB_PAGE + 1, "{page}");
        assert_eq!(page.lines().last(), Some("+8"));
        let n = library(&mut card, start, 16, &mut out, &mut { Places::NEW }).unwrap();
        assert_eq!(
            text(&out[..n]).lines().count(),
            4,
            "the last page has no next"
        );
        let names: Vec<String> = (0..120).map(|i| format!("S{i:03}.MP3")).collect();
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"ID3"[..])).collect();
        let (mut card, start) = card_of(&files);
        let mut out = vec![0u8; 64 * 1024];
        let n = list(&mut card, start, b"mus", &mut out).unwrap();
        let listed = text(&out[..n]);
        assert_eq!(listed.lines().count(), 120);
        assert!(listed.lines().any(|l| l.starts_with("119|")), "{listed}");
        assert!(listed.lines().any(|l| l.starts_with("100|")));
    }

    /// R756: the library is every song's words and length in one answer,
    /// read in one walk: MP3 by its ID3 and frames, FLAC by its comments
    /// and STREAMINFO, WAV by its data over its byte rate; a song with no
    /// title named by its file; '|' in a tag never splits a line.
    #[test]
    fn the_library_is_every_song_s_words_and_length() {
        let words: [(&[u8; 4], &str); 5] = [
            (b"TIT2", "Pipe | Song"),
            (b"TPE1", "Fixture Band"),
            (b"TALB", "Low"),
            (b"TRCK", "03/12"),
            (b"TCON", "Synthpop"),
        ];
        let mut mp3 = tagged(&words, None, false);
        mp3.extend_from_slice(include_bytes!("../../../lib/mp3/data/tone-48k.mp3"));
        let flac = include_bytes!("../../../lib/flac/data/tone16.flac");
        let wav = include_bytes!("../../../lib/flac/data/tone24-48k.wav");
        let (mut card, start) = card_of(&[("ROOT.MP3", &mp3)]);
        let mut scratch = vec![0u8; SCRATCH];
        let mut piece = vec![0u8; 2048];
        for (name, data) in [("Tone.flac", &flac[..]), ("Wave.wav", &wav[..])] {
            put_as(
                &mut card,
                start,
                "Music",
                name.as_bytes(),
                data.len(),
                &mut scratch,
                &mut piece,
                &mut |at, out| {
                    let n = out.len().min(data.len() - at);
                    out[..n].copy_from_slice(&data[at..at + n]);
                    n
                },
            )
            .unwrap();
        }
        let mut out = vec![0u8; 256 * 1024];
        let n = library(&mut card, start, 0, &mut out, &mut { Places::NEW }).unwrap();
        let whole: Vec<_> = text(&out[..n]).lines().map(str::to_owned).collect();
        // R1103: at each line's end the day the song came and the key its
        // plays are kept by, its path's however its letters are cased
        let mut lines = Vec::new();
        for (l, path) in whole
            .iter()
            .zip(["root.mp3", "MUSIC/tone.flac", "Music/Wave.WAV"])
        {
            let (rest, key) = l.rsplit_once('|').unwrap();
            let (rest, day) = rest.rsplit_once('|').unwrap();
            assert_eq!(key, path_key(path.as_bytes()).to_string(), "{l}");
            assert!(day.parse::<u16>().is_ok(), "{l}");
            lines.push(rest.to_owned());
        }
        assert_eq!(lines.len(), 3, "{lines:?}");
        // the genre last (R763)
        assert_eq!(lines[0], "0|Pipe   Song|Fixture Band|Low|3|3|Synthpop");
        // tone16.flac is 0.5 s; untagged songs named by their files
        assert_eq!(lines[1], "1|Tone|||0|0|");
        assert_eq!(lines[2], "2|Wave|||0|0|");
        // too small to hold the paths: said, never a short list
        assert!(library(&mut card, start, 0, &mut out[..1024], &mut { Places::NEW }).is_err());
        // a page at a time: from song 1, and past the end nothing
        let n = library(&mut card, start, 1, &mut out, &mut { Places::NEW }).unwrap();
        assert!(text(&out[..n]).starts_with("1|Tone|"));
        assert_eq!(
            library(&mut card, start, 9, &mut out, &mut { Places::NEW }),
            Ok(0)
        );
    }

    /// R1109: a listed song with no cover is known to have none from the
    /// list's read; one with a picture beside it, or one kept for its album,
    /// is not, and is found when asked for.
    #[test]
    fn a_listed_song_with_no_cover_is_never_looked_for() {
        let say = |album| tagged(&[(b"TIT2", "S"), (b"TALB", album)], None, false);
        let (one, two, three) = (say("One"), say("Two"), say("Three"));
        let jpeg = picture(900);
        let (mut card, start) = card_of(&[
            ("LOOSE.MP3", &one),
            ("Music/Two/A.MP3", &two),
            ("Music/Two/folder.jpg", &jpeg),
            ("Music/Three/B.MP3", &three),
        ]);
        // (the room as the X51v hands it over: another answer's bytes in it)
        let mut buf = vec![0xFFu8; 64 * 1024];
        let mut places = Places::NEW;
        library(&mut card, start, 0, &mut buf, &mut places).unwrap();
        for n in 0..3 {
            let long = song(&mut card, start, n).unwrap();
            let said = places.piece(&mut card, n, 0, &mut buf);
            match long.cover() {
                None => assert_eq!(said, Some(Err("no cover")), "song {n}"),
                Some(_) => assert_eq!(said, None, "song {n}"),
            }
        }
        // a cover kept for the loose one's album: not said to have none
        let loose = (0..3)
            .find(|&n| song(&mut card, start, n).unwrap().tags.album.get() == b"One")
            .unwrap();
        let s = song(&mut card, start, loose).unwrap();
        keep_cover(
            &mut card,
            start,
            &s,
            jpeg.len(),
            &mut vec![0u8; SCRATCH],
            &mut vec![0u8; 4096],
            &mut |at, out| {
                let n = out.len().min(jpeg.len() - at);
                out[..n].copy_from_slice(&jpeg[at..at + n]);
                n
            },
        )
        .unwrap();
        library(&mut card, start, 0, &mut buf, &mut places).unwrap();
        assert_eq!(places.piece(&mut card, loose, 0, &mut buf), None);
    }

    /// R801: the library's read leaves each cover's place, read from then on
    /// as the long way reads it and with nothing else of the card; a song
    /// found to have none is said so without looking again.
    #[test]
    fn a_listed_song_s_cover_is_read_straight_off_the_card() {
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0];
        jpeg.extend((0..9000u32).map(|i| (i * 7 + i / 256) as u8));
        let words: [(&[u8; 4], &str); 1] = [(b"TIT2", "With")];
        let mut with = tagged(&words, Some(&jpeg), false);
        with.extend_from_slice(include_bytes!("../../../lib/mp3/data/tone-48k.mp3"));
        let (mut card, start) = card_of(&[("A.MP3", &with), ("B.MP3", b"ID3")]);
        let mut places = Places::NEW;
        let mut buf = vec![0u8; 64 * 1024];
        assert!(places.piece(&mut card, 0, 0, &mut buf).is_none(), "unknown");
        library(&mut card, start, 0, &mut buf, &mut places).unwrap();
        let mut long = song(&mut card, start, 0).unwrap();
        for offset in [0, 1, 6000, 8999, 9004, 20_000] {
            let mut want = vec![0u8; 3000];
            let w = cover_piece(&mut card, start, &mut long, offset, &mut want).unwrap();
            let mut got = vec![0u8; 3000];
            let g = places
                .piece(&mut card, 0, offset, &mut got)
                .unwrap()
                .unwrap();
            assert_eq!((g, &got[..g]), (w, &want[..w]), "from {offset}");
        }
        // the song with none: the list's read said so already (R1109)
        assert_eq!(
            places.piece(&mut card, 1, 0, &mut buf),
            Some(Err("no cover"))
        );
        // another song in the same slot is never answered with this one's
        assert!(places.piece(&mut card, PLACES, 0, &mut buf).is_none());
        // R1067: a cover kept for one album: the songs with none looked for
        // again, another album's place still known (today-0270: one kept,
        // and the next five covers found all over again)
        places.album_changed(1);
        assert!(places.piece(&mut card, 1, 0, &mut buf).is_none());
        assert!(places.piece(&mut card, 0, 0, &mut buf).is_some());
        places.album_changed(0);
        assert!(places.piece(&mut card, 0, 0, &mut buf).is_none());
        library(&mut card, start, 0, &mut buf, &mut places).unwrap();
        places.clear();
        assert!(places.piece(&mut card, 0, 0, &mut buf).is_none(), "cleared");
    }

    /// R939: a song without ReplayGain tags gets its line from
    /// LegacySync's `Music/.levels.txt` (name matched case ignored, CRLF
    /// read, a missing line or list leaving it as mastered), and plays at
    /// that gain capped at its peak through the tags' own path.
    #[test]
    fn a_song_without_tags_takes_its_gain_from_the_levels_list() {
        let flac = include_bytes!("../../../lib/flac/data/tone16.flac");
        let wav = include_bytes!("../../../lib/flac/data/tone24-48k.wav");
        let (mut card, start) = card_of(&[]);
        let mut scratch = vec![0u8; SCRATCH];
        let mut piece = vec![0u8; 2048];
        let none = rp_mp3::id3::Gain::NONE;
        let put =
            |card: &mut _, name: &str, data: &[u8], scratch: &mut Vec<u8>, piece: &mut Vec<u8>| {
                put_as(
                    card,
                    start,
                    "Music",
                    name.as_bytes(),
                    data.len(),
                    scratch,
                    piece,
                    &mut |at, out| {
                        let n = out.len().min(data.len() - at);
                        out[..n].copy_from_slice(&data[at..at + n]);
                        n
                    },
                )
                .unwrap();
            };
        put(&mut card, "Tone.flac", &flac[..], &mut scratch, &mut piece);
        put(&mut card, "Wave.wav", &wav[..], &mut scratch, &mut piece);
        // no list: as mastered
        let tone = open(&mut card, start, b"mus", 0).unwrap();
        assert_eq!(gain_of(&mut card, start, &tone), none);
        // no title of its own: its file's name (R136)
        let title = name_and_gain(&mut card, start, &tone, false).0;
        assert!(title.get().eq_ignore_ascii_case(b"Tone"));
        let list = b"tone.FLAC\t-310\t891\r\nbroken line\nOther.mp3\t500\t1000\n";
        put(
            &mut card,
            ".levels.txt",
            &list[..],
            &mut scratch,
            &mut piece,
        );
        let g = gain_of(&mut card, start, &tone);
        assert_eq!((g.track, g.album, g.track_peak), (-310, -310, 891));
        // -3.1 dB, under the peak's cap
        assert!((2860..=2870).contains(&g.q12(false)), "{}", g.q12(false));
        let wave = open(&mut card, start, b"mus", 1).unwrap();
        assert_eq!(gain_of(&mut card, start, &wave), none, "not listed");
        // a raise is capped where the peak would clip: +6 dB, peak 0.9
        let g = level_line(b"a.mp3\t600\t900", b"A.MP3").unwrap();
        assert_eq!(g.q12(false), 4096 * 1000 / 900);
        assert!(level_line(b"a.mp3\tx\t900", b"a.mp3").is_none());
        assert!(level_line(b"a.mp3\t600", b"a.mp3").is_none());
    }

    /// R763: the queue kept as an M3U8 (paths from `RetroPane`, a PC
    /// player's form), listed beside a PC's own in `Music`, opened back
    /// into the same songs in order, a PC's lines (backslashes, CRLF, a
    /// song the card lacks) read too; only ours is taken away.
    #[test]
    fn playlists_are_kept_listed_opened_and_dropped() {
        let flac = include_bytes!("../../../lib/flac/data/tone16.flac");
        let wav = include_bytes!("../../../lib/flac/data/tone24-48k.wav");
        let pc = b"#EXTM3U\r\n#EXTINF:1,x\r\nC:\\Users\\Me\\Music\\wave.WAV\r\nGone.mp3\r\nTone.flac\r\n";
        let (mut card, start) = card_of(&[]);
        let mut scratch = vec![0u8; SCRATCH];
        let mut piece = vec![0u8; 2048];
        for (name, data) in [
            ("Tone.flac", &flac[..]),
            ("Wave.wav", &wav[..]),
            ("Mix.m3u", &pc[..]),
        ] {
            put_as(
                &mut card,
                start,
                "Music",
                name.as_bytes(),
                data.len(),
                &mut scratch,
                &mut piece,
                &mut |at, out| {
                    let n = out.len().min(data.len() - at);
                    out[..n].copy_from_slice(&data[at..at + n]);
                    n
                },
            )
            .unwrap();
        }
        let mut out = vec![0u8; 256 * 1024];
        // songs: 0 Tone, 1 Wave; kept as Wave then Tone
        playlist_save(&mut card, start, b"Road trip.m3u8", &[1, 0], &mut out).unwrap();
        assert!(playlist_save(&mut card, start, b"../x.m3u8", &[0], &mut out).is_err());
        let n = list(&mut card, start, b"pls", &mut out).unwrap();
        let names = text(&out[..n]).to_owned();
        assert!(
            names.contains("|Road trip.m3u8") && names.contains("|Mix.m3u"),
            "{names}"
        );
        // ours first (RetroPane before Music)
        let mut text_room = vec![0u8; 64 * 1024];
        let mut nums = [0u8; 8];
        let k = playlist_songs(&mut card, start, 0, &mut text_room, &mut nums).unwrap();
        assert_eq!(&nums[..k], &[1, 0]);
        let file = open(&mut card, start, b"pls", 0).unwrap();
        let mut body = vec![0u8; 256];
        let len = part(&mut card, start, &file, 0, &mut body).unwrap();
        assert_eq!(
            text(&body[..len]),
            "#EXTM3U\n../Music/Wave.wav\n../Music/Tone.flac\n"
        );
        // the PC's: its Windows path and capitals, the missing song left out
        let k = playlist_songs(&mut card, start, 1, &mut text_room, &mut nums).unwrap();
        assert_eq!(&nums[..k], &[1, 0]);
        assert!(playlist_drop(&mut card, start, 1).is_err(), "a PC's stays");
        playlist_drop(&mut card, start, 0).unwrap();
        let n = list(&mut card, start, b"pls", &mut out).unwrap();
        let names = text(&out[..n]).to_owned();
        assert!(
            !names.contains("Road trip") && names.contains("|Mix.m3u"),
            "{names}"
        );
        // a song deleted (R763): gone from the list, the next one renumbered
        song_drop(&mut card, start, 0).unwrap();
        assert_eq!(count(&mut card, start, b"mus"), Ok(1));
        let n = list(&mut card, start, b"mus", &mut out).unwrap();
        assert!(
            text(&out[..n]).starts_with("0|Wave.wav"),
            "{}",
            text(&out[..n])
        );
        assert!(song_drop(&mut card, start, 5).is_err());
    }

    /// R758: an M4A is listed by iTunes' own tags (title, artist, album,
    /// track) and its cover found in `covr`, never read; its length from
    /// the movie header. A raw AAC's length from its first frame.
    #[test]
    fn an_ogg_is_listed_by_its_comments() {
        let file = |b: &'static [u8]| {
            move |at: u64, out: &mut [u8]| {
                let at = (at as usize).min(b.len());
                let n = out.len().min(b.len() - at);
                out[..n].copy_from_slice(&b[at..at + n]);
                n
            }
        };
        let ogg = include_bytes!("../../../lib/vorbis/data/stereo-q3.ogg");
        let t = tags_of(ogg.len() as u64, &mut file(ogg));
        assert_eq!(
            (t.title.get(), t.artist.get(), t.album.get(), t.track),
            (&b"Tone"[..], &b"RetroPane"[..], &b"Tests"[..], 4)
        );
        let long = include_bytes!("../../../lib/vorbis/data/long44.ogg");
        assert_eq!(secs_of(long.len() as u64, &mut file(long)), 8);
        // Opus: its OpusTags, and its length from the last granule less the
        // pre-skip, at 48 kHz
        let opus = include_bytes!("../../../lib/opus/data/celt20-music-128k.opus");
        let t = tags_of(opus.len() as u64, &mut file(opus));
        assert_eq!(
            (t.title.get(), t.artist.get(), t.album.get(), t.track),
            (&b"Tone"[..], &b"RetroPane"[..], &b"Tests"[..], 4)
        );
        let long = include_bytes!("../../../lib/opus/data/long48.opus");
        assert_eq!(secs_of(long.len() as u64, &mut file(long)), 8);
        // a comment header across pages: a long comment first, laid out
        // one 255-byte segment to a page (746 bytes: three), the title on
        // the third
        let mut pk = std::vec::Vec::new();
        pk.extend_from_slice(b"\x03vorbis\x01\x00\x00\x00x\x02\x00\x00\x00");
        let long = [b"DESCRIPTION=".as_slice(), &[b'a'; 700]].concat();
        pk.extend_from_slice(&(long.len() as u32).to_le_bytes());
        pk.extend_from_slice(&long);
        pk.extend_from_slice(&10u32.to_le_bytes());
        pk.extend_from_slice(b"TITLE=Long");
        let first = rp_vorbis::ogg::page(ogg).unwrap();
        let mut f = ogg[..first.head + first.body].to_vec();
        for (k, piece) in pk.chunks(255).enumerate() {
            let cont = u8::from(k > 0);
            f.extend_from_slice(b"OggS\x00");
            f.push(cont);
            f.extend_from_slice(&[0xFF; 8]);
            f.extend_from_slice(&ogg[14..18]);
            f.extend_from_slice(&(k as u32 + 1).to_le_bytes());
            f.extend_from_slice(&[0; 4]);
            f.push(1);
            f.push(piece.len() as u8);
            f.extend_from_slice(piece);
        }
        let f: &'static [u8] = f.leak();
        assert_eq!(OggPacket::second(&mut file(f)).unwrap().n, 3);
        assert_eq!(tags_of(f.len() as u64, &mut file(f)).title.get(), b"Long");
        // cut anywhere, nothing read past the end
        for cut in (0..ogg.len()).step_by(41) {
            let b: &'static [u8] = &ogg[..cut];
            let _ = tags_of(b.len() as u64, &mut file(b));
            let _ = secs_of(b.len() as u64, &mut file(b));
        }
    }

    #[test]
    fn an_m4a_is_listed_by_its_itunes_tags() {
        let m4a = include_bytes!("../../../lib/aac/data/stereo44-fast.m4a");
        let mut read = |at: u64, out: &mut [u8]| {
            let at = (at as usize).min(m4a.len());
            let n = out.len().min(m4a.len() - at);
            out[..n].copy_from_slice(&m4a[at..at + n]);
            n
        };
        let t = tags_of(m4a.len() as u64, &mut read);
        assert_eq!(t.title.get(), b"Tone");
        assert_eq!(t.artist.get(), b"RetroPane");
        assert_eq!(t.album.get(), b"Tests");
        assert_eq!(t.track, 3);
        let c = t.cover.expect("covr");
        assert_eq!(c.kind, Kind::Png);
        assert_eq!(&m4a[c.at as usize..c.at as usize + 4], b"\x89PNG");
        assert!(c.at as usize + c.len as usize <= m4a.len());
        // the moov-last file: no cover, the same words
        let late = include_bytes!("../../../lib/aac/data/stereo44-late.m4a");
        let mut read = |at: u64, out: &mut [u8]| {
            let at = (at as usize).min(late.len());
            let n = out.len().min(late.len() - at);
            out[..n].copy_from_slice(&late[at..at + n]);
            n
        };
        let t = tags_of(late.len() as u64, &mut read);
        assert_eq!(
            (t.title.get(), t.track, t.cover.is_none()),
            (&b"Tone"[..], 3, true)
        );
        let long = include_bytes!("../../../lib/aac/data/long16.m4a");
        let mut read = |at: u64, out: &mut [u8]| {
            let at = (at as usize).min(long.len());
            let n = out.len().min(long.len() - at);
            out[..n].copy_from_slice(&long[at..at + n]);
            n
        };
        assert_eq!(secs_of(long.len() as u64, &mut read), 6);
        // broken boxes: cut anywhere, nothing read past the end
        for cut in (0..m4a.len()).step_by(37) {
            let b = &m4a[..cut];
            let mut read = |at: u64, out: &mut [u8]| {
                let at = (at as usize).min(b.len());
                let n = out.len().min(b.len() - at);
                out[..n].copy_from_slice(&b[at..at + n]);
                n
            };
            let t = tags_of(cut as u64, &mut read);
            if let Some(c) = t.cover {
                assert!(c.at as usize + c.len as usize <= cut);
            }
            let _ = secs_of(cut as u64, &mut read);
        }
    }
}
