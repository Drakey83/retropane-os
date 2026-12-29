//! The programs on a card (R682; 2026-12-26): every `.exe` in any folder,
//! and the folders of the game ports, found once a card.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile showed a program only
//! once its installer had written a shortcut into Start Menu, so a game
//! copied to a card was found by hand in File Explorer, folder by folder.
//! Ours looks for them itself, the nearest first, as many folders a question
//! as its time allows ([`Look::on`]), so no pass of the loop is held up by a
//! card with hundreds of folders; each folder is opened once, and what was found is kept (none
//! found too) until the card itself changes.

use crate::cardfiles::walk;
use crate::gamesigns::{self as signs, Beside};
use rp_fat::AnyVolume;
use rp_hal_api::BlockDevice;

/// Folders looked in a question at most. (Until R1280 it was four, however
/// long they took: 41 ms a question on the X51v, 161 at most, 164 times.)
pub const STEP: usize = 16;
/// The longest path held: Windows Mobile's own (`MAX_PATH`).
pub const PATH: usize = 260;

/// Something found: the folder it is in ("" the root), its name, and
/// whether it is a folder; for a file, what tells this copy of it from
/// another (its size and the day it came). A folder's last is no file: an
/// empty name, and what lies beside its programs ([`LIBRARY`], [`DATA`]).
pub type Each<'f> = dyn FnMut(&str, &[u8], Option<u32>) + 'f;

/// The folders no game of the is in: the OS's own, and Windows' leavings.
const NOT_THESE: [&[u8]; 4] = [
    b"RetroPane",
    b"rp-xash",
    b"System Volume Information",
    b"$RECYCLE.BIN",
];

/// Whether a program is one to play: not a setup file, nor what takes one
/// away (of the 124 programs on the card, 45 are).
#[must_use]
pub fn playable(name: &[u8]) -> bool {
    const NOT: [&[u8]; 6] = [
        b"setup",
        b"install",
        b"keygen",
        b"keymaker",
        b"unins",
        b"ucareg",
    ];
    name.len() > 4
        && name[name.len() - 4..].eq_ignore_ascii_case(b".exe")
        && !NOT
            .iter()
            .any(|w| name.windows(w.len()).any(|n| n.eq_ignore_ascii_case(w)))
}

/// A look through one card. The folders found and not looked in yet lie in
/// the room its caller lends, the same at every question: each its parent's
/// place (two bytes), its name's length and its name, so a name is held once
/// however many are inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    at: usize,
    n: usize,
    root: bool,
    /// Folders left out for want of room.
    pub missed: u16,
}

/// No parent: the card's root.
const TOP: u16 = u16::MAX;

impl Look {
    /// Nothing looked in yet.
    pub const NEW: Self = Self {
        at: 0,
        n: 0,
        root: false,
        missed: 0,
    };

    /// Whether the whole card has been looked through.
    #[must_use]
    pub const fn done(&self) -> bool {
        self.root && self.at >= self.n
    }

    /// A folder more, and others while `time` says there is some left
    /// ([`STEP`] at most), what is in them to `each`. `room` is at most
    /// 64 KB. Whether the card is done.
    ///
    /// # Errors
    /// The card not readable.
    #[optimize(size)]
    pub fn on<D: BlockDevice>(
        &mut self,
        card: D,
        start: u32,
        room: &mut [u8],
        time: &mut dyn FnMut() -> bool,
        each: &mut Each<'_>,
    ) -> Result<bool, &'static str> {
        let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
        for k in 0..STEP {
            if self.done() || k > 0 && !time() {
                break;
            }
            let mut path = [0u8; PATH];
            let (from, me) = if self.root {
                let me = self.at;
                self.at += 3 + usize::from(room[me + 2]);
                match path_of(room, me, &mut path) {
                    Some(from) => (from, me as u16),
                    None => continue,
                }
            } else {
                self.root = true;
                (PATH, TOP)
            };
            let Ok(dir) = core::str::from_utf8(&path[from..]) else {
                continue;
            };
            let (n, missed) = (&mut self.n, &mut self.missed);
            let mut beside = 0;
            walk(&mut vol, dir, &mut |name, size, is_dir, day| {
                if !is_dir {
                    if playable(name) {
                        each(
                            dir,
                            name,
                            Some((size as u32).rotate_left(7) ^ u32::from(day)),
                        );
                    }
                    beside |= u8::from(signs::library(name)) * LIBRARY;
                    beside |= u8::from(signs::data(name)) * DATA;
                    return;
                }
                let skip = name.first() == Some(&b'.')
                    || NOT_THESE.iter().any(|t| t.eq_ignore_ascii_case(name));
                if skip {
                    return;
                }
                each(dir, name, None);
                let end = *n + 3 + name.len();
                match room.get_mut(*n..end) {
                    Some(e) if name.len() <= 255 && *n < usize::from(TOP) => {
                        e[..2].copy_from_slice(&me.to_le_bytes());
                        e[2] = name.len() as u8;
                        e[3..].copy_from_slice(name);
                        *n = end;
                    }
                    _ => *missed = missed.saturating_add(1),
                }
            });
            if beside > 0 {
                each(dir, b"", Some(beside.into()));
            }
        }
        Ok(self.done())
    }
}

/// The path of the folder at `at` into the end of `path`: where it starts;
/// `None` if it is too long.
fn path_of(room: &[u8], at: usize, path: &mut [u8; PATH]) -> Option<usize> {
    let mut from = path.len();
    let mut next = at as u16;
    while next != TOP {
        let e = &room[usize::from(next)..];
        let name = &e[3..3 + usize::from(e[2])];
        if from < path.len() {
            from -= 1;
            path[from] = b'/';
        }
        from = from.checked_sub(name.len()).filter(|&f| f > 0)?;
        path[from..from + name.len()].copy_from_slice(name);
        next = u16::from_le_bytes([e[0], e[1]]);
    }
    Some(from)
}

/// How many cards are looked through: the SD card, then the CF card.
pub const CARDS: usize = 2;
/// In a row's card: it is a game port's own folder, not a program.
const PORT: u8 = 0x80;
/// ... a game's library, its own data lie beside it.
const LIBRARY: u8 = 0x40;
const DATA: u8 = 0x20;
/// ... whether it is a game has been read, and it is one.
const JUDGED: u8 = 0x10;
const GAME: u8 = 0x08;
const CARD: u8 = 0x07;

/// Where the answers are kept on the SD card, four bytes a program: read
/// once a start, so a program's file is opened for it once, ever.
pub const KEPT: &str = "RetroPane/games.bin";
/// The most kept.
pub const KEPT_MAX: usize = 4096;
/// A row's head: its card (and [`PORT`]), its folder's length (2), its
/// name's, and which copy of its file.
const HEAD: usize = 8;

/// What a program is called on the page: the folder it is in, which its
/// owner named ("Quake 3", where its file says `Q3CE.EXE`), the one over it
/// where that is named for how the file was changed, or its file's name
/// where only a folder for everything is left.
#[must_use]
pub fn title<'a>(dir: &'a [u8], name: &'a [u8]) -> &'a [u8] {
    let is = |d: &[u8], w: &str| d.eq_ignore_ascii_case(w.as_bytes());
    let changed = |d: &&[u8]| {
        ["crack", "crk"]
            .iter()
            .any(|w| d.windows(w.len()).any(|n| is(n, w)))
    };
    match dir.rsplit(|&c| c == b'/').find(|d| !changed(d)) {
        Some(d) if !["", "games", "program files"].iter().any(|w| is(d, w)) => d,
        _ => &name[..name.len().saturating_sub(4)],
    }
}

/// The most games a page has.
const SHOWN: usize = 64;
/// The most programs a page is given at once.
const HELD: usize = 24;

/// Whether a word of `name` begins with `word`, letters of either case
/// alike.
fn begins(name: &[u8], word: &[u8]) -> bool {
    (0..name.len())
        .filter(|&i| i == 0 || matches!(name[i - 1], b' ' | b'-' | b'_' | b'.'))
        .any(|i| {
            name.get(i..i + word.len())
                .is_some_and(|n| n.eq_ignore_ascii_case(word))
        })
}

/// One thing found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// The card it is on, of [`CARDS`].
    pub card: u8,
    /// A game port's folder, not a program.
    pub port: bool,
    /// The folder it is in, from the card's root ("" the root).
    pub dir: &'a [u8],
    /// Its own name.
    pub name: &'a [u8],
    /// Which copy of it ([`Each`]); 0 for a folder.
    pub copy: u32,
}

impl Row<'_> {
    /// Its number, the same wherever it stands in the list: a page keeps
    /// this of a game the user added, and an app never names a path
    /// (security.md).
    #[must_use]
    pub fn number(&self) -> u32 {
        let low = |s: &[u8], h: u32| {
            s.iter().fold(h, |h, b| {
                (h ^ u32::from(b.to_ascii_lowercase())).wrapping_mul(0x0100_0193)
            })
        };
        let h = low(self.dir, 0x811c_9dc5 ^ u32::from(self.card));
        low(self.name, low(b"/", h))
    }

    /// What its icon is kept by ([`crate::coverart`]): where it is and which
    /// copy, so one put in its place on a PC is read afresh.
    #[must_use]
    pub fn key(&self) -> u64 {
        let copy = self.copy.to_le_bytes();
        crate::coverart::key_of_parts(&[&[self.card], self.dir, b"/", self.name, &copy])
    }

    /// What its answer is kept by: this copy of it with these beside it,
    /// the last bit the answer's.
    fn mark(&self, flags: u8) -> u32 {
        let k = self.key();
        let beside = u32::from(flags & (LIBRARY | DATA)) << 24;
        ((k ^ k >> 32) as u32 ^ beside) & !1
    }

    /// Before `b` in the list: by its title, letters of either case alike,
    /// then by its place.
    fn before(&self, b: &Self) -> bool {
        let low = u8::to_ascii_lowercase;
        let t = title(self.dir, self.name).iter().map(low);
        t.cmp(title(b.dir, b.name).iter().map(low))
            .then(self.dir.cmp(b.dir))
            .then(self.name.cmp(b.name))
            .is_lt()
    }
}

/// What the cards hold, looked for once and kept until a card leaves.
pub struct Found<'m> {
    /// Folders not looked in yet ([`Look`]), and the rows in their order.
    room: &'m mut [u8],
    rows: &'m mut [u8],
    len: usize,
    look: Look,
    card: usize,
    /// Rows left out for want of room.
    pub over: u16,
    /// The numbers of the games on the page, and how many.
    shown: [u32; SHOWN],
    showing: usize,
    /// The answers kept ([`KEPT`]) were read, into `room`; how many bytes
    /// lie there; some are new; a card couldn't be read for one.
    known: bool,
    kept: usize,
    news: bool,
    doubt: bool,
}

impl<'m> Found<'m> {
    /// Nothing looked through yet; `room` holds the folders still to be
    /// looked in (64 KB at most), `rows` what is found.
    #[must_use]
    pub const fn new(room: &'m mut [u8], rows: &'m mut [u8]) -> Self {
        Self {
            room,
            rows,
            len: 0,
            look: Look::NEW,
            card: 0,
            over: 0,
            shown: [0; SHOWN],
            showing: 0,
            known: false,
            kept: 0,
            news: false,
            doubt: false,
        }
    }

    /// Whether every card has been looked through.
    #[must_use]
    pub const fn done(&self) -> bool {
        self.card >= CARDS
    }

    /// The rows, by title.
    pub fn rows(&self) -> impl Iterator<Item = Row<'_>> {
        let mut left = &self.rows[..self.len];
        core::iter::from_fn(move || {
            let (row, n) = row_at(left)?;
            left = &left[n..];
            Some(row)
        })
    }

    /// A few folders more of the card being looked through, for as long as
    /// `time` says there is some left (one at least); `ports` the
    /// folders of the game ports. A card not there, or not readable, has
    /// nothing on it. Whether there is more to look through.
    #[optimize(size)]
    pub fn on<D: BlockDevice>(
        &mut self,
        cards: &mut [Option<(&mut D, u32)>; CARDS],
        ports: &[&str],
        time: &mut dyn FnMut() -> bool,
    ) -> bool {
        let Some(slot) = cards.get_mut(self.card) else {
            return false;
        };
        let card = self.card as u8;
        let (rows, len, over) = (&mut *self.rows, &mut self.len, &mut self.over);
        let done = slot.as_mut().is_none_or(|(c, start)| {
            self.look
                .on(&mut **c, *start, self.room, time, &mut |dir, name, copy| {
                    if name.is_empty() {
                        beside(&mut rows[..*len], card, dir, copy.unwrap_or(0) as u8);
                        return;
                    }
                    let port = copy.is_none();
                    if port
                        && !ports
                            .iter()
                            .any(|p| p.as_bytes().eq_ignore_ascii_case(name))
                    {
                        return;
                    }
                    let row = Row {
                        card,
                        port,
                        dir: dir.as_bytes(),
                        name,
                        copy: copy.unwrap_or(0),
                    };
                    if !add(rows, len, &row) {
                        *over = over.saturating_add(1);
                    }
                })
                .unwrap_or(true)
        });
        if done {
            self.card += 1;
            self.look = Look::NEW;
        }
        !self.done()
    }

    /// What a page can still add, from the `from`th on of those `only` on a
    /// card (its number + 1; 0 any) with a word that begins with `word`: a
    /// line of whether there is more to look through ("1", else "0"), how
    /// many there are, and for each of `ports` (their folders, their names)
    /// the cards its folder is on (1 the SD card, 2 the CF card, 3 both);
    /// then a line each, its number (8 hex digits), its card, its title and
    /// its file. A port's number is its place + 1. What is on the page
    /// already ([`Self::on_page`]) is left out. How long.
    #[optimize(size)]
    pub fn page(
        &self,
        (from, only, word): (usize, u8, &[u8]),
        (ports, names): (&[&str], &[&str]),
        out: &mut [u8],
    ) -> usize {
        use core::fmt::Write as _;
        let mut o = Out(out, 0);
        let on = |p: &str| {
            self.rows()
                .filter(|r| r.port && r.name.eq_ignore_ascii_case(p.as_bytes()))
                .fold(0, |m, r| m | 1u8 << r.card)
        };
        let wanted = |number: u32, card: u8, title: &[u8]| {
            !self.shown[..self.showing].contains(&number)
                && (only == 0 || card + 1 == only)
                && begins(title, word)
        };
        let these = || {
            let ports = ports.iter().zip(names).zip(1u32..);
            let ports = ports.filter_map(|((p, name), n)| {
                let card = match on(p) {
                    0 => return None,
                    2 => 1,
                    _ => 0,
                };
                Some((n, card, name.as_bytes(), p.as_bytes()))
            });
            ports
                .chain(
                    self.rows()
                        .filter(|r| !r.port)
                        .map(|r| (r.number(), r.card, title(r.dir, r.name), r.name)),
                )
                .filter(|r| wanted(r.0, r.1, r.2))
        };
        let _ = write!(o, "{} {}", u8::from(!self.done()), these().count());
        for p in ports {
            let _ = write!(o, " {}", on(p));
        }
        o.put(b"\n");
        for (number, card, title, name) in these().skip(from).take(HELD) {
            if !o.line(number, card, title, name) {
                break;
            }
        }
        o.1
    }

    /// Whether the answers kept have been read ([`Self::recall`]).
    #[must_use]
    pub const fn known(&self) -> bool {
        self.known
    }

    /// Once the cards are looked through: the answers kept, by `read` (into
    /// the room the look is done with; how many bytes there were), given to
    /// the programs they are of.
    #[optimize(size)]
    pub fn recall(&mut self, read: &mut dyn FnMut(&mut [u8]) -> usize) {
        let room = self.room.len().min(KEPT_MAX);
        let n = read(&mut self.room[..room]).min(room) / 4 * 4;
        (self.known, self.kept, self.news) = (true, n, false);
        let kept = self.room[..n].as_chunks::<4>().0;
        let mut at = 0;
        while let Some((row, k)) = row_at(&self.rows[at..self.len]) {
            let flags = self.rows[at];
            if flags & (PORT | JUDGED) == 0 {
                let mark = row.mark(flags);
                let is = |b: &&[u8; 4]| u32::from_le_bytes(**b) & !1 == mark;
                if let Some(b) = kept.iter().find(is) {
                    self.rows[at] |= JUDGED | ((b[0] & 1) * GAME);
                }
            }
            at += k;
        }
    }

    /// Where the next program lies that isn't known to be a game or not.
    fn unknown(&self) -> Option<usize> {
        let mut at = 0;
        while let Some((_, k)) = row_at(&self.rows[at..self.len]) {
            if self.rows[at] & (PORT | JUDGED) == 0 {
                return Some(at);
            }
            at += k;
        }
        None
    }

    /// The next program to be read, whether it is a game, and what lies
    /// beside it.
    #[must_use]
    pub fn next(&self) -> Option<(Row<'_>, Beside)> {
        let at = self.unknown()?;
        let beside = Beside {
            library: self.rows[at] & LIBRARY != 0,
            data: self.rows[at] & DATA != 0,
        };
        Some((row_at(&self.rows[at..self.len])?.0, beside))
    }

    /// Whether that one is a game; `None`: its card couldn't be read (not
    /// one till the next start, and nothing of it is kept).
    pub fn judged(&mut self, game: Option<bool>) {
        let Some(at) = self.unknown() else { return };
        let yes = game == Some(true);
        self.rows[at] |= JUDGED | (u8::from(yes) * GAME);
        self.doubt |= game.is_none();
        let Some((row, _)) = row_at(&self.rows[at..self.len]) else {
            return;
        };
        let mark = (row.mark(self.rows[at]) | u32::from(yes)).to_le_bytes();
        // (full of programs long gone: begun again with those of now)
        if self.kept + 4 > self.room.len().min(KEPT_MAX) {
            self.kept = 0;
        }
        if let Some(to) = self.room.get_mut(self.kept..self.kept + 4) {
            to.copy_from_slice(&mark);
            self.kept += 4;
            self.news = true;
        }
    }

    /// What is to be written as [`KEPT`], once, when the last is known.
    pub fn to_keep(&mut self) -> Option<&[u8]> {
        let due = self.done() && self.news && !self.doubt && self.unknown().is_none();
        due.then(|| {
            self.news = false;
            &self.room[..self.kept]
        })
    }

    /// The games found, from the `from`th on: a line "1" while they are
    /// still being told apart, else "0" and how many there are, then
    /// [`Self::page`]'s lines. How long.
    #[optimize(size)]
    pub fn games(&self, from: usize, out: &mut [u8]) -> usize {
        use core::fmt::Write as _;
        let mut o = Out(out, 0);
        if !self.done() || self.unknown().is_some() {
            o.put(b"1\n");
            return o.1;
        }
        let these = || {
            let mut at = 0;
            core::iter::from_fn(move || {
                let (row, k) = row_at(&self.rows[at..self.len])?;
                at += k;
                Some((row, self.rows[at - k]))
            })
            .filter(|r| r.1 & (PORT | GAME) == GAME)
        };
        let _ = writeln!(o, "0 {}", these().count());
        for (r, _) in these().skip(from).take(HELD) {
            if !o.line(r.number(), r.card, title(r.dir, r.name), r.name) {
                break;
            }
        }
        o.1
    }

    /// The games on the page, by their numbers ("=number number", more of
    /// them without the "="): those a page is not given again to add. For
    /// each whether it is on a card: "1", "0", or "2" while the cards are
    /// still being looked through. How long.
    pub fn on_page(&mut self, words: &str, out: &mut [u8]) -> usize {
        let words = match words.strip_prefix('=') {
            Some(w) => {
                self.showing = 0;
                w
            }
            None => words,
        };
        let numbers = words.split(' ').filter(|w| !w.is_empty());
        let mut n = 0;
        for (w, o) in numbers.zip(out.iter_mut()) {
            let number = u32::from_str_radix(w, 16).unwrap_or(0);
            if let Some(s) = self.shown.get_mut(self.showing) {
                *s = number;
                self.showing += 1;
            }
            *o = match self.numbered(number) {
                Some(_) => b'1',
                None if self.done() => b'0',
                None => b'2',
            };
            n += 1;
        }
        n
    }

    /// The program of that number.
    #[must_use]
    pub fn numbered(&self, number: u32) -> Option<Row<'_>> {
        self.rows().find(|r| !r.port && r.number() == number)
    }

    /// The folder of the game port `name` on `card`: the one highest up
    /// (a copy in a backup's folder lies deeper).
    #[must_use]
    pub fn port(&self, name: &str, card: u8) -> Option<Row<'_>> {
        self.rows()
            .filter(|r| r.port && r.card == card && r.name.eq_ignore_ascii_case(name.as_bytes()))
            .min_by_key(|r| {
                r.dir.iter().filter(|&&c| c == b'/').count() + usize::from(!r.dir.is_empty())
            })
    }

    /// `card` has left its slot: what was on it is gone from the list, and
    /// it is not looked through any more.
    #[optimize(size)]
    pub fn gone(&mut self, card: u8) {
        let mut at = 0;
        while let Some((row, n)) = row_at(&self.rows[at..self.len]) {
            if row.card == card {
                self.rows.copy_within(at + n..self.len, at);
                self.len -= n;
            } else {
                at += n;
            }
        }
        if self.card == usize::from(card) {
            self.card += 1;
            self.look = Look::NEW;
        }
    }

    /// `card` is in its slot (again): looked through from its start, and
    /// those after it that were not yet.
    pub fn come(&mut self, card: u8) {
        self.gone(card);
        self.card = self.card.min(usize::from(card));
        self.look = Look::NEW;
        // (the look takes the room the answers lay in)
        (self.known, self.kept, self.news) = (false, 0, false);
    }
}

/// An answer being written, and how long it is.
struct Out<'a>(&'a mut [u8], usize);

impl Out<'_> {
    fn put(&mut self, s: &[u8]) -> bool {
        let to = self.0.get_mut(self.1..self.1 + s.len());
        let Some(to) = to else { return false };
        to.copy_from_slice(s);
        self.1 += s.len();
        true
    }

    /// A program's line, whole or not at all.
    fn line(&mut self, number: u32, card: u8, title: &[u8], name: &[u8]) -> bool {
        use core::fmt::Write as _;
        let at = self.1;
        let whole = write!(self, "{number:08x} {card} ").is_ok()
            && self.put(title)
            && self.put(b"|")
            && self.put(name)
            && self.put(b"\n");
        if !whole {
            self.1 = at;
        }
        whole
    }
}

impl core::fmt::Write for Out<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.put(s.as_bytes()).then_some(()).ok_or(core::fmt::Error)
    }
}

/// `flags` to the programs in folder `dir` of `card`.
fn beside(rows: &mut [u8], card: u8, dir: &str, flags: u8) {
    let mut at = 0;
    while let Some((r, n)) = row_at(&rows[at..]) {
        if r.card == card && !r.port && r.dir == dir.as_bytes() {
            rows[at] |= flags & (LIBRARY | DATA);
        }
        at += n;
    }
}

/// The first row of `b`, and its bytes.
fn row_at(b: &[u8]) -> Option<(Row<'_>, usize)> {
    let h = b.get(..HEAD)?;
    let dir = HEAD + usize::from(u16::from_le_bytes([h[1], h[2]]));
    let end = dir + usize::from(h[3]);
    Some((
        Row {
            card: h[0] & CARD,
            port: h[0] & PORT != 0,
            dir: b.get(HEAD..dir)?,
            name: b.get(dir..end)?,
            copy: u32::from_le_bytes([h[4], h[5], h[6], h[7]]),
        },
        end,
    ))
}

/// `row` into its place among the `len` bytes of rows; false with no room.
#[optimize(size)]
fn add(rows: &mut [u8], len: &mut usize, row: &Row<'_>) -> bool {
    let mut at = 0;
    while let Some((r, n)) = row_at(&rows[at..*len]) {
        if r == *row {
            return true;
        }
        if row.before(&r) {
            break;
        }
        at += n;
    }
    let n = HEAD + row.dir.len() + row.name.len();
    if *len + n > rows.len() || row.name.len() > 255 {
        return false;
    }
    rows.copy_within(at..*len, at + n);
    let e = &mut rows[at..at + n];
    let [a, b] = (row.dir.len() as u16).to_le_bytes();
    let card = row.card | if row.port { PORT } else { 0 };
    e[..4].copy_from_slice(&[card, a, b, row.name.len() as u8]);
    e[4..HEAD].copy_from_slice(&row.copy.to_le_bytes());
    let (dir, name) = e[HEAD..].split_at_mut(row.dir.len());
    dir.copy_from_slice(row.dir);
    name.copy_from_slice(row.name);
    *len += n;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_fat::format::{Entry, Image, build};
    use rp_hal_api::BlockError;

    struct Card(Vec<u8>);

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let at = lba as usize * 512;
            let from = self.0.get(at..at + buf.len());
            buf.copy_from_slice(from.ok_or(BlockError::OutOfRange)?);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let at = lba as usize * 512;
            let to = self.0.get_mut(at..at + buf.len());
            to.ok_or(BlockError::OutOfRange)?.copy_from_slice(buf);
            Ok(())
        }
    }

    fn card(files: &[(&str, &str)]) -> (Card, u32) {
        let root = [Entry {
            name: "HARET.EXE",
            data: b"MZ",
        }];
        let img = build(&Image {
            total_sectors: 16 * 1024 * 1024 / 512,
            sectors_per_cluster: 8,
            files: &root,
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        let mut card = Card(img);
        let (mut scratch, mut piece) = (vec![0; crate::cardfiles::SCRATCH], vec![0; 2048]);
        for (dir, name) in files {
            crate::cardfiles::put_as(
                &mut card,
                start,
                dir,
                name.as_bytes(),
                2,
                &mut scratch,
                &mut piece,
                &mut |_, out| {
                    out.fill(b'M');
                    out.len()
                },
            )
            .unwrap();
        }
        (card, start)
    }

    /// Time for a second folder, never a third.
    fn two() -> impl FnMut() -> bool {
        let mut n = 0;
        move || {
            n += 1;
            n % 2 == 1
        }
    }

    /// Every program in any folder, a few folders a question, each folder
    /// once; the OS's own folders and setup files left out; the game ports'
    /// folders told of wherever they are.
    #[test]
    fn programs_are_found_in_any_folder_a_few_folders_at_a_time() {
        let mut files = vec![
            ("Games/Pocket Doom", "DoomGLES.exe"),
            ("Games/Pocket Doom", "Setup.exe"),
            ("Games/Old/Quake 3", "Q3CE.EXE"),
            ("My games/valve", "liblist.gam"),
            ("RetroPane", "tool.exe"),
        ];
        let many: Vec<String> = (0..30).map(|k| format!("Photos/Trip {k}")).collect();
        files.extend(many.iter().map(|d| (d.as_str(), "a.txt")));
        let (mut card, start) = card(&files);
        let mut room = vec![0u8; 4096];
        let (mut look, mut found, mut folders) = (Look::NEW, Vec::new(), Vec::new());
        let mut questions = 0;
        // (time for two folders a question)
        while !look
            .on(
                &mut card,
                start,
                &mut room,
                &mut two(),
                &mut |dir, name, copy| {
                    if name.is_empty() {
                        return;
                    }
                    let at = format!("{dir}|{}", String::from_utf8_lossy(name));
                    if copy.is_none() {
                        &mut folders
                    } else {
                        &mut found
                    }
                    .push(at);
                },
            )
            .unwrap()
        {
            questions += 1;
        }
        found.sort();
        assert_eq!(
            found,
            [
                "Games/Old/Quake 3|Q3CE.EXE",
                "Games/Pocket Doom|DoomGLES.exe",
                "|HARET.EXE"
            ]
        );
        assert!(folders.contains(&"My games|valve".into()));
        let once: std::collections::BTreeSet<_> = folders.iter().collect();
        assert_eq!(once.len(), folders.len(), "a folder told of twice");
        // (the root, and each folder but the OS's own)
        let looked = 1 + folders.iter().filter(|f| *f != "|RetroPane").count();
        assert_eq!(questions + 1, looked.div_ceil(2), "two a question");
        // no time at all is a folder a question still, all the time in the
        // world never the whole card
        for (left, most) in [(false, 1), (true, STEP)] {
            let (mut look, mut n) = (Look::NEW, 1);
            while !look
                .on(&mut card, start, &mut room, &mut || left, &mut |_, _, _| ())
                .unwrap()
            {
                n += 1;
            }
            assert_eq!(n, looked.div_ceil(most));
        }
        assert_eq!(look.missed, 0);
        // done: nothing more is read
        let before = look;
        assert_eq!(
            look.on(
                &mut card,
                start,
                &mut room,
                &mut || true,
                &mut |_, _, _| panic!()
            ),
            Ok(true)
        );
        assert_eq!(look, before);
    }

    /// Too little room for the folders' names: some are left out and
    /// counted, the rest looked in, and the look ends.
    #[test]
    fn a_look_with_no_room_for_a_folder_still_ends() {
        let dirs: Vec<String> = (0..20).map(|k| format!("Folder {k:02}")).collect();
        let files: Vec<_> = dirs.iter().map(|d| (d.as_str(), "g.exe")).collect();
        let (mut card, start) = card(&files);
        let mut room = [0u8; 64];
        let (mut look, mut n) = (Look::NEW, 0);
        while !look
            .on(
                &mut card,
                start,
                &mut room,
                &mut || true,
                &mut |_, _, copy| n += usize::from(copy.is_some()),
            )
            .unwrap()
        {}
        assert!(
            look.missed > 0 && n > 1,
            "{n} found, {} missed",
            look.missed
        );
        assert_eq!(n + usize::from(look.missed), 21);
    }

    /// ADR-0044: a program's icon is kept by where it is and which copy it
    /// is, the same at every look, another once a longer file is put in its
    /// place.
    #[test]
    fn a_program_s_icon_is_kept_by_its_place_and_its_copy() {
        let keys = |card: &mut Card, start| -> Vec<u64> {
            let (mut room, mut rows) = (vec![0u8; 4096], vec![0u8; 4096]);
            let mut f = Found::new(&mut room, &mut rows);
            while f.on(&mut [Some((&mut *card, start)), None], &[], &mut || true) {}
            f.rows().map(|r| r.key()).collect()
        };
        let files = [("Games/A", "one.exe"), ("Games/B", "one.exe")];
        let (mut c, start) = card(&files);
        let was = keys(&mut c, start);
        assert_eq!(was, keys(&mut c, start));
        assert_eq!(was.len(), 3);
        assert!(was[0] != was[1] && was[1] != was[2] && was[0] != was[2]);
        let (mut scratch, mut piece) = (vec![0; crate::cardfiles::SCRATCH], vec![0; 2048]);
        crate::cardfiles::put_as(
            &mut c,
            start,
            "Games/A",
            b"one.exe",
            900,
            &mut scratch,
            &mut piece,
            &mut |_, out| {
                out.fill(b'M');
                out.len()
            },
        )
        .unwrap();
        let now = keys(&mut c, start);
        assert_eq!(now.len(), 3);
        let same = was.iter().filter(|k| now.contains(k)).count();
        assert_eq!(same, 2, "only the one put anew has another key");
    }

    #[test]
    fn a_setup_file_is_not_a_game() {
        for good in [&b"DoomGLES.exe"[..], b"Q3CE.EXE", b"THPS2.exe"] {
            assert!(playable(good));
        }
        for bad in [
            &b"SetupCE.exe"[..],
            b"AOE_Setup.exe",
            b"DopeWarsInstall.exe",
            b"keygen.exe",
            b"fmodce.dll",
            b".exe",
        ] {
            assert!(!playable(bad), "{}", String::from_utf8_lossy(bad));
        }
    }

    /// Both cards' programs in one list by title, a port's folder among
    /// them; looked for once; a card that leaves takes its own with it, and
    /// is looked through again when it is back.
    #[test]
    fn a_game_leaves_with_its_card_and_comes_back_with_it() {
        let (mut sd, a) = card(&[
            ("Games/Quake 3", "Q3CE.EXE"),
            ("Ports/valve", "liblist.gam"),
            ("Ports/other", "x.txt"),
        ]);
        let (mut cf, b) = card(&[("ancient evil", "aeV.exe"), ("valve", "liblist.gam")]);
        let (mut room, mut rows) = (vec![0; 1024], vec![0; 1024]);
        let mut found = Found::new(&mut room, &mut rows);
        let titles = |f: &Found<'_>| {
            f.rows()
                .map(|r| {
                    let t = if r.port { r.name } else { title(r.dir, r.name) };
                    format!("{} {}", r.card, String::from_utf8_lossy(t))
                })
                .collect::<Vec<_>>()
        };
        while found.on(
            &mut [Some((&mut sd, a)), Some((&mut cf, b))],
            &["valve"],
            &mut || true,
        ) {}
        let all = [
            "1 ancient evil",
            "0 HARET",
            "1 HARET",
            "0 valve",
            "0 Quake 3",
            "1 valve",
        ];
        assert_eq!(titles(&found), all);
        assert!(
            !found.on::<&mut Card>(&mut [None, None], &["valve"], &mut || true),
            "once"
        );
        found.gone(1);
        assert_eq!(titles(&found), ["0 HARET", "0 valve", "0 Quake 3"]);
        found.come(1);
        assert!(!found.done());
        while found.on(
            &mut [Some((&mut sd, a)), Some((&mut cf, b))],
            &["valve"],
            &mut || true,
        ) {}
        assert_eq!(titles(&found), all);
        // one not on the page can be added, a port too; those on it are not
        // given again, and are told by whether their card is in
        let mut out = [0u8; 512];
        let titled = |found: &Found<'_>, out: &mut [u8]| {
            let n = found.page((0, 0, b""), (&["valve"], &["Half-Life"]), out);
            String::from_utf8(out[..n].to_vec()).unwrap()
        };
        let whole = titled(&found, &mut out);
        assert!(
            whole.starts_with("0 5 3\n00000001 0 Half-Life|valve\n"),
            "{whole}"
        );
        let last = whole.lines().last().unwrap()[..8].to_string();
        let n = found.on_page(&std::format!("=00000001 {last} 12345678"), &mut out);
        assert_eq!(&out[1..n], b"10");
        assert!(titled(&found, &mut out).starts_with("0 3 3\n"));
        assert!(!titled(&found, &mut out).contains(&last));
        assert_eq!(found.on_page("=00000001", &mut out), 1);
        // as a page has it: lines whole, from any one on
        let mut out = [0u8; 512];
        let page = |from, out: &mut [u8]| {
            let n = found.page((from, 0, b""), (&["valve"], &["Half-Life"]), out);
            String::from_utf8(out[..n].to_vec()).unwrap()
        };
        let whole = page(0, &mut out);
        let lines: Vec<_> = whole.lines().collect();
        assert_eq!((lines[0], lines.len()), ("0 4 3", 5));
        assert!(lines[4].ends_with(" 0 Quake 3|Q3CE.EXE"), "{whole}");
        assert_eq!(page(3, &mut out).lines().nth(1), Some(lines[4]));
        assert_eq!(page(0, &mut out[..70]).lines().count(), 3);
        let mut some = |only, word: &[u8]| {
            let n = found.page((0, only, word), (&["valve"], &["Half-Life"]), &mut out);
            String::from_utf8(out[..n].to_vec()).unwrap()
        };
        assert!(some(2, b"").starts_with("0 2 3\n"));
        assert_eq!(some(3, b""), "0 0 3\n");
        assert!(some(0, b"EV").starts_with("0 1 3\n"));
        assert!(some(1, b"ev").starts_with("0 0 3\n"));
        // a program by its number, a port by the folder highest up
        let quake = u32::from_str_radix(&lines[4][..8], 16).unwrap();
        assert_eq!(
            found.numbered(quake).map(|r| r.name),
            Some(&b"Q3CE.EXE"[..])
        );
        assert_eq!(found.numbered(quake ^ 1), None);
        assert_eq!(found.port("valve", 0).map(|r| r.dir), Some(&b"Ports"[..]));
        assert_eq!(found.port("valve", 1).map(|r| r.dir), Some(&b""[..]));
    }

    /// R1236: the programs told apart once the cards are looked through,
    /// each once; the answers kept are taken at the next start with no
    /// program read, but for one put anew; what lies beside one counts.
    #[test]
    fn a_program_is_told_to_be_a_game_once_ever() {
        let files = [
            ("Games/Quake 3", "Q3CE.EXE"),
            ("Games/Quake 3", "pak0.pk3"),
            ("Games/War/crack", "war.exe"),
            ("Tools", "notes.exe"),
            ("Ports/valve", "liblist.gam"),
        ];
        let (mut sd, a) = card(&files);
        let (mut cf, b) = card(&[("Pool", "pool.exe")]);
        // a start: what is read, and what it leaves to be kept
        let mut start = |sd: &mut Card, kept: &[u8], fail: bool| {
            let (mut room, mut rows) = (vec![0u8; 4096], vec![0u8; 4096]);
            let mut f = Found::new(&mut room, &mut rows);
            assert!(!f.known());
            while f.on(
                &mut [Some((&mut *sd, a)), Some((&mut cf, b))],
                &["valve"],
                &mut || true,
            ) {}
            let mut out = [0u8; 512];
            f.recall(&mut |b| {
                b[..kept.len()].copy_from_slice(kept);
                kept.len()
            });
            let mut read = Vec::new();
            while let Some((row, beside)) = f.next() {
                assert_eq!(f.games(0, &mut out), 2, "not told of before the last");
                let name = String::from_utf8(row.name.to_vec()).unwrap();
                assert_eq!(beside.data, name == "Q3CE.EXE", "{name}");
                let game = !["notes.exe", "HARET.EXE"].contains(&&name[..]);
                read.push(name);
                f.judged((!fail).then_some(game));
            }
            let keep = f.to_keep().map(<[u8]>::to_vec);
            assert_eq!(f.to_keep(), None, "written once");
            let n = f.games(0, &mut out);
            let all = String::from_utf8(out[..n].to_vec()).unwrap();
            let n = f.games(2, &mut out);
            let last = String::from_utf8(out[..n].to_vec()).unwrap();
            (read, keep, all, last)
        };
        let (read, keep, all, last) = start(&mut sd, &[], false);
        assert_eq!(read.len(), 6);
        let lines: Vec<_> = all.lines().collect();
        assert_eq!((lines[0], lines.len()), ("0 3", 4), "{all}");
        assert!(lines[1].ends_with(" 1 Pool|pool.exe"), "{all}");
        assert!(lines[2].ends_with(" 0 Quake 3|Q3CE.EXE"), "{all}");
        assert!(lines[3].ends_with(" 0 War|war.exe"), "not \"crack\": {all}");
        assert_eq!(last.lines().collect::<Vec<_>>(), [lines[0], lines[3]]);
        let keep = keep.unwrap();
        assert_eq!(keep.len(), 6 * 4);
        // the next start
        let again = start(&mut sd, &keep, false);
        assert_eq!((again.0.len(), &again.1, &again.2), (0, &None, &all));
        // half of it lost, then a card that can't be read: nothing of that kept
        let half = start(&mut sd, &keep[..13], false);
        assert_eq!((half.0.len(), half.1.unwrap().len(), half.2), (3, 24, all));
        assert_eq!(start(&mut sd, &[], true).1, None);
        // one put anew is read again, alone
        let (mut scratch, mut piece) = (vec![0; crate::cardfiles::SCRATCH], vec![0; 2048]);
        let mut fill = |_, out: &mut [u8]| {
            out.fill(b'M');
            out.len()
        };
        let (s, p) = (&mut scratch, &mut piece);
        crate::cardfiles::put_as(&mut sd, a, "Tools", b"notes.exe", 900, s, p, &mut fill).unwrap();
        let (read, keep, ..) = start(&mut sd, &keep, false);
        assert_eq!((read, keep.unwrap().len()), (vec!["notes.exe".into()], 28));
    }

    #[test]
    fn a_game_is_called_by_its_own_folder() {
        for (dir, name, says) in [
            ("Games/Quake 3", "Q3CE.EXE", "Quake 3"),
            ("Games/Age of War/Crack", "aow.exe", "Age of War"),
            ("Games/ace.cab.crk_incl", "podz.exe", "podz"),
            ("Games", "WOLF3D.EXE", "WOLF3D"),
            ("Program Files/Games/Pool", "p.exe", "Pool"),
            ("", "HARET.EXE", "HARET"),
        ] {
            let t = title(dir.as_bytes(), name.as_bytes());
            assert_eq!(t, says.as_bytes(), "{dir}/{name}");
        }
    }

    /// A card taken out in the middle of the look, and one with more
    /// programs than there is room for: the look ends, nothing doubled.
    #[test]
    fn a_look_cut_short_or_too_full_ends() {
        let dirs: Vec<String> = (0..12).map(|k| format!("Game {k:02}")).collect();
        let files: Vec<_> = dirs.iter().map(|d| (d.as_str(), "g.exe")).collect();
        let (mut sd, a) = card(&files);
        let (mut room, mut rows) = (vec![0; 1024], vec![0; 100]);
        let mut found = Found::new(&mut room, &mut rows);
        assert!(found.on(&mut [Some((&mut sd, a)), None], &[], &mut || false));
        found.gone(0);
        while found.on::<&mut Card>(&mut [None, None], &[], &mut || true) {}
        assert_eq!(found.rows().count(), 0);
        found.come(0);
        while found.on(&mut [Some((&mut sd, a)), None], &[], &mut || true) {}
        let n = found.rows().count();
        assert_eq!(n + usize::from(found.over), 13);
        assert!(found.over > 0 && n > 3);
    }
}
