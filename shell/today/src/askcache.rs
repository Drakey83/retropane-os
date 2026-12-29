//! The card's answers kept in RAM (R541, the run os-0008: a page's icons
//! and pictures).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's shell read each
//! icon from its file as a window drew it (its icon cache held a few
//! dozen small icons); SPB Mobile Shell kept its pages live in one
//! process; Android and iOS keep decoded pictures in a memory cache in
//! front of the disk (Glide, `NSCache`), bounded and evicted oldest first.
//! Here every program is loaded afresh when it opens (bare metal, one
//! program buffer), so the answers it asked for last time are what must
//! outlive it: the shell keeps each card answer (a picture pack, a
//! folder's list, a picture's piece) by its exact question, in one ring
//! of RAM, and answers the same question from it at once, even while the
//! screen moves (the card is asked only when it is still). The warm-up
//! behind Today runs every page, so the pages' answers are kept before the
//! user first swipes to them. A write to the card forgets its lists and
//! files, never the system's packs.
//!
//! A file's pieces have a room of their own (R1155). One picture of an
//! album is asked for in some 275 pieces, and with one ring for all, 48
//! answers long, each album seen pushed out every pack and every page of
//! the library: on the X51v (kit 20) the icon pack `DKI48` was read 7
//! times, 174-308 ms each with the loop held, one of them amid an app's
//! opening (22.6 fps), and the library's first page 4 times at up to 131.
//! A photo's own pieces could never be served again from it either, there
//! being more of them than answers. Host-tested; no allocation.
//!
//! What is still used stays (finding 37). The ring dropped whatever was
//! written longest ago, used or not: on the X51v (kit 22.1) Classic's
//! eleven wallpaper tiles and Music's tonearm packs pushed the icon pack
//! out, read three times in all at 186-268 ms, and 47 of 108 pack reads
//! were repeats. An answer given since the ring last came round to it is
//! now passed over once. Caches as a rule keep a list in order of use and
//! move what is used to its head, which in one run of bytes means copying
//! the answer; here one bit is set and nothing moves.

/// The picture packs read ahead while the OS stands still, so the first
/// opening of Music after a start or a game has its pictures at once: kit
/// os-0038 read them one a pass, the page drawn again for each, 13 in
/// 1.3 s at 11.7 fps (R805). `MUS1`: the tonearm's next place, which the
/// deck asks for as soon as it is whole (R1109: left out, its two layers
/// were read with the page up, 24 ms and a drawing each).
pub const AHEAD: [&[u8]; 18] = [
    b"MUSRB", b"MUSRW", b"MUSSB", b"MUSSW", b"MUS0B", b"MUS0W", b"MUS1B", b"MUS1W", b"MUSOP",
    b"MUSOH", b"MUSOB", b"MUSON", b"MUSMB", b"MUSMW", b"MUSBR", b"MUSQP", b"MUSQH", b"MUSQV",
];

/// The list of songs a page of Music's asks for first (`CARDFILES`).
pub const LIST: &[u8] = b"mus";

/// The answer for a pack the card was read for and doesn't hold: kept as
/// any other answer (R1193), an empty one, which no pack is.
pub const LACKS: &str = "not on the card";

/// What to read next while the OS stands still ([`AskCache::ahead`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ahead {
    /// The library's page from this song (`CARDLIB`), kept as its answer.
    Songs(u16),
    /// Where the kept covers' file lies, the library read.
    Covers,
    /// The card's songs, as [`LIST`] asks for them.
    List,
    /// A picture pack (`CARDPACK`).
    Pack(&'static [u8]),
}

/// The library's pages read ahead at most (128 songs): with [`AHEAD`]'s
/// packs under [`ENTRIES`], so none pushes out another. A longer library's
/// other pages are read as Music asks for them.
const LIB_AHEAD: u8 = 16;

/// How far the library is read ahead.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lib {
    /// The page from song `from`, `pages` read before it; `asked` once it
    /// was given out.
    Page {
        from: u16,
        pages: u8,
        asked: bool,
    },
    Covers,
    Done,
}

const LIB_START: Lib = Lib::Page {
    from: 0,
    pages: 0,
    asked: false,
};

/// The question for a file's piece: what goes in the pieces' own part.
const PIECE: &[u8] = b"CARDFILE";
/// Questions kept at once: the library's pages, [`AHEAD`]'s packs, the
/// desktop's, Settings' tiles and the lists come to 50, the tonearm's other
/// places (R1109) to 30 more.
const ENTRIES: usize = 96;
/// Files' pieces kept at once, and their part of the room: an eighth (of
/// 1 MB: 128 KB, eighteen pieces of the largest).
const PIECES: usize = 16;
const PIECES_PART: usize = 8;
/// A question's bytes kept to compare (`what`, a space, the words).
const KEY: usize = 48;

#[derive(Clone, Copy)]
struct Entry {
    key: [u8; KEY],
    key_len: u8,
    at: u32,
    len: u32,
    /// Given since the ring last came round to it.
    used: bool,
}

const NONE: Entry = Entry {
    key: [0; KEY],
    key_len: 0,
    at: 0,
    len: 0,
    used: false,
};

impl Entry {
    fn over(&self, from: usize, to: usize) -> bool {
        (self.at as usize) < to && from < (self.at + self.len) as usize
    }
}

/// Answers kept one after another in a part of the room, the oldest
/// giving way, one used since passed over once.
struct Ring<const N: usize> {
    entries: [Entry; N],
    /// Entries in use, oldest first.
    n: usize,
    /// Where the next answer goes, and the part's start and end.
    next: usize,
    part: (usize, usize),
}

impl<const N: usize> Ring<N> {
    const fn new(part: (usize, usize)) -> Self {
        Self {
            entries: [NONE; N],
            n: 0,
            next: part.0,
            part,
        }
    }

    fn find(&self, k: &[u8]) -> Option<usize> {
        let mut kept = self.entries[..self.n].iter();
        kept.rposition(|e| e.key[..usize::from(e.key_len)] == *k)
    }

    fn get(&self, i: usize) -> (usize, usize) {
        let e = &self.entries[i];
        (e.at as usize, (e.at + e.len) as usize)
    }

    /// Room for `len` bytes under the question `(key, key_len)`: where.
    fn put(&mut self, key: [u8; KEY], key_len: u8, len: usize) -> Option<(usize, usize)> {
        if len > self.part.1 - self.part.0 {
            return None;
        }
        self.forget(|e| e.key_len == key_len && e.key == key);
        let (from, to) = loop {
            if self.next + len > self.part.1 {
                self.next = self.part.0;
            }
            let (from, to) = (self.next, self.next + len);
            // (each one passed over is so once: this ends)
            let mut there = self.entries[..self.n].iter_mut();
            match there.find(|e| e.used && e.over(from, to)) {
                Some(e) => {
                    e.used = false;
                    self.next = (e.at + e.len) as usize;
                }
                None => break (from, to),
            }
        };
        self.forget(|e| e.over(from, to));
        if self.n == N {
            let old = self.entries.iter().position(|e| !e.used);
            if old.is_none() {
                self.entries.iter_mut().for_each(|e| e.used = false);
            }
            self.entries
                .copy_within(old.unwrap_or(0) + 1.., old.unwrap_or(0));
            self.n -= 1;
        }
        self.entries[self.n] = Entry {
            key,
            key_len,
            at: from as u32,
            len: len as u32,
            used: false,
        };
        self.n += 1;
        self.next = to;
        Some((from, to))
    }

    fn forget(&mut self, gone: impl Fn(&Entry) -> bool) {
        let mut w = 0;
        for r in 0..self.n {
            if !gone(&self.entries[r]) {
                self.entries[w] = self.entries[r];
                w += 1;
            }
        }
        self.n = w;
    }
}

/// The kept answers.
pub struct AskCache<'a> {
    buf: &'a mut [u8],
    /// Files' pieces, and everything else.
    pieces: Ring<PIECES>,
    rest: Ring<ENTRIES>,
    /// [`AHEAD`]'s packs tried, a bit each.
    tried: u32,
    /// [`LIST`] tried since the card's lists were last forgotten.
    listed: bool,
    /// The library's reading ahead (R1109).
    lib: Lib,
}

/// The question's key: `what`, a space, `words`; `None` if too long to
/// keep.
fn key_of(what: &[u8], words: &[u8]) -> Option<([u8; KEY], u8)> {
    let n = what.len() + 1 + words.len();
    // (the films are the shell's own list, whole only once both cards were
    // walked: never kept)
    if n > KEY || words == b"vid" {
        return None;
    }
    let mut k = [0u8; KEY];
    k[..what.len()].copy_from_slice(what);
    k[what.len()] = b' ';
    k[what.len() + 1..n].copy_from_slice(words);
    Some((k, n as u8))
}

/// `n` in digits, as an app asks with it.
pub fn digits(n: u16, out: &mut [u8; 5]) -> &[u8] {
    let (mut n, mut at) = (n, out.len());
    loop {
        at -= 1;
        out[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            return &out[at..];
        }
    }
}

/// The song the library goes on from after this page (its last line `+k`),
/// `None` where it ends.
fn next_page(page: &[u8]) -> Option<u16> {
    let last = page.strip_suffix(b"\n")?.rsplit(|c| *c == b'\n').next()?;
    core::str::from_utf8(last.strip_prefix(b"+")?)
        .ok()?
        .parse()
        .ok()
}

impl<'a> AskCache<'a> {
    /// A cache in `buf`.
    pub fn new(buf: &'a mut [u8]) -> Self {
        let (all, pieces) = (buf.len(), buf.len() / PIECES_PART);
        Self {
            buf,
            pieces: Ring::new((0, pieces)),
            rest: Ring::new((pieces, all)),
            tried: 0,
            listed: false,
            lib: LIB_START,
        }
    }

    /// What to read next, each thing tried once (one the card lacks isn't
    /// asked for again), none that is kept: the library first (R1109: its
    /// pages and the first cover's search of the card held Music's opening
    /// at 17 fps, 330 and 112 ms of them on the X51v, today-0277), then the
    /// packs of [`AHEAD`].
    pub fn ahead(&mut self) -> Option<Ahead> {
        while let Lib::Page { from, pages, asked } = self.lib {
            let mut d = [0u8; 5];
            let Some(kept) = self.look(b"CARDLIB", digits(from, &mut d)) else {
                // (tried: an answer kept moves on from here, a refusal
                // ends it)
                if asked {
                    self.lib = Lib::Done;
                    break;
                }
                self.lib = Lib::Page {
                    from,
                    pages,
                    asked: true,
                };
                return Some(Ahead::Songs(from));
            };
            let pages = pages + 1;
            self.lib = match next_page(kept) {
                Some(next) if next > from && pages < LIB_AHEAD => Lib::Page {
                    from: next,
                    pages,
                    asked: false,
                },
                _ => Lib::Covers,
            };
        }
        if self.lib == Lib::Covers {
            self.lib = Lib::Done;
            return Some(Ahead::Covers);
        }
        if !core::mem::replace(&mut self.listed, true) && self.look(b"CARDFILES", LIST).is_none() {
            return Some(Ahead::List);
        }
        for (k, name) in AHEAD.iter().enumerate() {
            if self.tried & 1 << k == 0 {
                self.tried |= 1 << k;
                if self.look(b"CARDPACK", name).is_none() {
                    return Some(Ahead::Pack(name));
                }
            }
        }
        None
    }

    /// Whether `what` is a question whose answer can be kept: a reading of
    /// the card (a system picture pack, a folder's list, a file's piece).
    #[must_use]
    pub fn keeps(what: &[u8]) -> bool {
        matches!(what, b"CARDPACK" | b"CARDFILES" | b"CARDFILE" | b"CARDLIB")
    }

    /// The answer kept for the question, if any: used, so it stays longer.
    #[must_use]
    pub fn get(&mut self, what: &[u8], words: &[u8]) -> Option<&[u8]> {
        let (k, kn) = key_of(what, words)?;
        let k = &k[..usize::from(kn)];
        // (a file's pieces are read through in order, again and again: those
        // used last are no likelier to be wanted next)
        if what != PIECE
            && let Some(i) = self.rest.find(k)
        {
            self.rest.entries[i].used = true;
        }
        self.look(what, words)
    }

    /// [`Self::get`], only looked for.
    fn look(&self, what: &[u8], words: &[u8]) -> Option<&[u8]> {
        let (k, kn) = key_of(what, words)?;
        let k = &k[..usize::from(kn)];
        let (from, to) = if what == PIECE {
            self.pieces.get(self.pieces.find(k)?)
        } else {
            self.rest.get(self.rest.find(k)?)
        };
        self.buf.get(from..to)
    }

    /// Keeps `answer` for the question (the oldest answers it overlaps,
    /// and the same question's older answer, forgotten). An answer larger
    /// than its part of the room, or a question too long, is not kept.
    pub fn put(&mut self, what: &[u8], words: &[u8], answer: &[u8]) {
        let Some((k, kn)) = key_of(what, words) else {
            return;
        };
        let room = if what == PIECE {
            self.pieces.put(k, kn, answer.len())
        } else {
            self.rest.put(k, kn, answer.len())
        };
        if let Some((from, to)) = room {
            self.buf[from..to].copy_from_slice(answer);
        }
    }

    /// Keeps that the card holds no such pack (`why` is [`LACKS`]), so it is
    /// looked for once: the card is taken once a start, and no app writes a
    /// pack. A card that couldn't be read is asked again.
    pub fn refused(&mut self, what: &[u8], words: &[u8], why: &str) {
        if what == b"CARDPACK" && why == LACKS {
            self.put(what, words, &[]);
        }
    }

    /// Whether `kept`, the answer to `what`, says the card lacks it.
    #[must_use]
    pub fn lacking(what: &[u8], kept: &[u8]) -> bool {
        what == b"CARDPACK" && kept.is_empty()
    }

    /// A file written or taken away: the lists and files kept are read
    /// again. The system's picture packs stay: no app's write reaches them
    /// (R1067: every write forgot them too, and today-0270 has one album's
    /// cover kept, then all of Music's packs read from the card again).
    /// Nor the library's pages, unless a song itself went (`songs`): an
    /// app's file or a playlist is in none of them (R1109).
    pub fn written(&mut self, songs: bool) {
        self.pieces.n = 0;
        self.rest.forget(|e| {
            let k = &e.key[..usize::from(e.key_len)];
            !k.starts_with(b"CARDPACK ") && (songs || !k.starts_with(b"CARDLIB "))
        });
        self.listed = false;
        if songs {
            self.lib = LIB_START;
        }
    }

    /// Forgets every answer.
    pub fn clear(&mut self) {
        (self.pieces.n, self.rest.n, self.tried, self.listed) = (0, 0, 0, false);
        self.lib = LIB_START;
    }

    /// Answers kept.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pieces.n + self.rest.n
    }

    /// Whether none is.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    /// Finding 37: a pack still used outlives any number of others read
    /// once; one no longer used goes in its turn; nothing kept is ever
    /// another's bytes.
    #[test]
    fn a_pack_still_used_is_never_pushed_out() {
        let mut buf = vec![0u8; 4096];
        let mut c = AskCache::new(&mut buf);
        let body = |n: u16| vec![n as u8; 300 + usize::from(n) * 37 % 400];
        c.put(b"CARDPACK", b"ICONS", &[7; 900]);
        c.put(b"CARDPACK", b"ONCE", &[9; 200]);
        for n in 0..400u16 {
            let mut d = [0; 5];
            c.put(b"CARDPACK", digits(n, &mut d), &body(n));
            assert_eq!(c.get(b"CARDPACK", b"ICONS"), Some(&[7; 900][..]), "{n}");
            let mut held = 0;
            for k in 0..=n {
                let mut d = [0; 5];
                if let Some(a) = c.look(b"CARDPACK", digits(k, &mut d)) {
                    assert_eq!(a, body(k), "{k} after {n}");
                    held += 1;
                }
            }
            assert!(held >= 1);
        }
        assert_eq!(c.look(b"CARDPACK", b"ONCE"), None);
        // left alone, it goes too
        for n in 400..430u16 {
            let mut d = [0; 5];
            c.put(b"CARDPACK", digits(n, &mut d), &body(n));
        }
        assert_eq!(c.look(b"CARDPACK", b"ICONS"), None);
        // more answers than places: the used one stays, all used still ends
        c.clear();
        for n in 0..3 * ENTRIES as u16 {
            let mut d = [0; 5];
            c.put(b"CARDPACK", digits(n, &mut d), &[]);
            let _ = c.get(b"CARDPACK", b"0");
            assert!(c.look(b"CARDPACK", b"0").is_some(), "{n}");
        }
        for n in 0..3 * ENTRIES as u16 {
            let mut d = [0; 5];
            let _ = c.get(b"CARDPACK", digits(n, &mut d));
        }
        c.put(b"CARDPACK", b"LAST", b"x");
        assert_eq!(c.look(b"CARDPACK", b"LAST"), Some(&b"x"[..]));
    }

    /// R1109: the library is read ahead a page after another to its end,
    /// then the covers' file found, once; Music's own asks find all of it
    /// kept, an app's file written leaves it, and a song gone reads it anew.
    #[test]
    fn the_library_is_read_ahead_whole_before_music_opens() {
        let mut buf = vec![0u8; 4096];
        let mut c = AskCache::new(&mut buf);
        let read = |c: &mut AskCache<'_>| {
            let mut got = std::vec::Vec::new();
            while let Some(a) = c.ahead() {
                got.push(a);
                if let Ahead::Songs(n) = a {
                    let page = match n {
                        0 => &b"0|One|\n+8\n"[..],
                        8 => b"8|Nine|\n+16\n",
                        _ => b"16|+3 more|\n",
                    };
                    c.put(b"CARDLIB", digits(n, &mut [0; 5]), page);
                }
                assert!(got.len() < 40, "never ends");
            }
            got
        };
        let got = read(&mut c);
        let songs = [Ahead::Songs(0), Ahead::Songs(8), Ahead::Songs(16)];
        assert_eq!(got[..3], songs);
        assert_eq!(got[3], Ahead::Covers);
        assert_eq!(got[4], Ahead::List);
        assert_eq!(got.len(), 5 + AHEAD.len());
        for n in [&b"0"[..], b"8", b"16"] {
            assert!(c.get(b"CARDLIB", n).is_some());
        }
        c.written(false);
        assert!(c.get(b"CARDLIB", b"8").is_some());
        // (its lists forgotten: the songs' read anew, once)
        assert_eq!((c.ahead(), c.ahead()), (Some(Ahead::List), None));
        c.written(true);
        assert!(c.get(b"CARDLIB", b"8").is_none());
        assert_eq!(
            read(&mut c),
            [&songs[..], &[Ahead::Covers, Ahead::List]].concat()
        );
        // Music asked first: only what is left is read
        c.clear();
        c.put(b"CARDLIB", b"0", b"0|One|\n+8\n");
        assert_eq!(c.ahead(), Some(Ahead::Songs(8)));
        // refused: not asked again, the packs go on
        assert_eq!(c.ahead(), Some(Ahead::List));
        assert!(matches!(c.ahead(), Some(Ahead::Pack(_))));
    }

    /// A library past [`LIB_AHEAD`] pages stops there and leaves room for
    /// every pack.
    #[test]
    fn a_long_library_never_pushes_the_packs_out() {
        let mut buf = vec![0u8; 8192];
        let mut c = AskCache::new(&mut buf);
        let mut pages = 0;
        while let Some(a) = c.ahead() {
            match a {
                Ahead::Songs(n) => {
                    pages += 1;
                    let page = std::format!("{n}|x|\n+{}\n", n + 8);
                    c.put(b"CARDLIB", digits(n, &mut [0; 5]), page.as_bytes());
                }
                Ahead::Pack(p) => c.put(b"CARDPACK", p, b"p"),
                Ahead::List => c.put(b"CARDFILES", LIST, b"0|x\n"),
                Ahead::Covers => {}
            }
        }
        assert_eq!(pages, usize::from(LIB_AHEAD));
        assert_eq!(c.len(), pages + 1 + AHEAD.len());
        assert!(c.get(b"CARDLIB", b"0").is_some());
    }

    #[test]
    fn each_pack_is_read_ahead_once_and_never_one_kept() {
        let mut buf = vec![0u8; 4096];
        let mut c = AskCache::new(&mut buf);
        c.put(b"CARDPACK", AHEAD[1], b"kept already");
        let mut seen = std::vec::Vec::new();
        while let Some(n) = c.ahead() {
            let Ahead::Pack(n) = n else { continue };
            seen.push(n);
            assert!(seen.len() <= AHEAD.len());
        }
        assert_eq!(seen.len(), AHEAD.len() - 1);
        assert!(!seen.contains(&AHEAD[1]));
        // a file written: the packs kept, never read again; the lists are
        c.put(b"CARDFILES", b"mus", b"songs");
        c.written(true);
        assert_eq!(c.get(b"CARDPACK", AHEAD[1]), Some(&b"kept already"[..]));
        assert!(c.get(b"CARDFILES", b"mus").is_none());
        c.clear();
        assert_eq!(c.ahead(), Some(Ahead::Songs(0)));
        assert_eq!(c.ahead(), Some(Ahead::List));
        assert_eq!(c.ahead(), Some(Ahead::Pack(AHEAD[0])));
    }

    /// R1193: Classic's page drawn ahead asked for 12 packs 41 times on a
    /// card without them (emu-today-tear): a miss is kept, a write leaves
    /// it, it takes no room from the packs, and a card not read isn't one.
    #[test]
    fn a_pack_the_card_lacks_is_looked_for_once() {
        let mut buf = vec![0u8; 800];
        let mut c = AskCache::new(&mut buf);
        c.refused(b"CARDPACK", b"DKI48", "not read");
        c.refused(b"CARDLIB", b"0", LACKS);
        assert!(c.is_empty());
        c.put(b"CARDPACK", b"MUSRB", &[7; 700]);
        c.refused(b"CARDPACK", b"DKI48", LACKS);
        c.written(true);
        let kept = c.get(b"CARDPACK", b"DKI48").unwrap();
        assert!(AskCache::lacking(b"CARDPACK", kept));
        let whole = c.get(b"CARDPACK", b"MUSRB").unwrap();
        assert_eq!(whole, [7; 700]);
        assert!(!AskCache::lacking(b"CARDPACK", whole));
        // (a card with no songs answers an empty list, which is no refusal)
        assert!(!AskCache::lacking(b"CARDFILES", &[]));
    }

    #[test]
    fn an_answer_comes_back_for_its_question_only() {
        let mut buf = vec![0u8; 1000];
        let mut c = AskCache::new(&mut buf);
        assert!(c.get(b"CARDPACK", b"DKI48").is_none());
        c.put(b"CARDPACK", b"DKI48", b"icons");
        c.put(b"CARDFILES", b"mus", b"songs");
        assert_eq!(c.get(b"CARDPACK", b"DKI48"), Some(&b"icons"[..]));
        assert_eq!(c.get(b"CARDFILES", b"mus"), Some(&b"songs"[..]));
        assert!(c.get(b"CARDPACK", b"DKI24").is_none());
        assert!(
            c.get(b"CARDFILES", b"mu").is_none(),
            "a prefix is not the question"
        );
        assert!(c.get(b"CARDFILE", b"S mus").is_none());
        // The same question again: the newer answer.
        c.put(b"CARDFILES", b"mus", b"more songs");
        assert_eq!(c.get(b"CARDFILES", b"mus"), Some(&b"more songs"[..]));
        assert_eq!(c.len(), 2);
        c.clear();
        assert!(c.is_empty() && c.get(b"CARDPACK", b"DKI48").is_none());
    }

    #[test]
    fn the_oldest_answers_give_way_and_none_is_ever_half_overwritten() {
        let mut buf = vec![0u8; 114];
        let mut c = AskCache::new(&mut buf);
        let a = [1u8; 40];
        let b = [2u8; 40];
        let d = [3u8; 40];
        c.put(b"CARDFILES", b"1", &a);
        c.put(b"CARDFILES", b"2", &b);
        // (an eighth of the room is the pieces', 100 bytes the rest's)
        // No room left at the end: wraps over the first, which is gone.
        c.put(b"CARDFILES", b"3", &d);
        assert!(c.get(b"CARDFILES", b"1").is_none());
        assert_eq!(c.get(b"CARDFILES", b"2"), Some(&b[..]));
        assert_eq!(c.get(b"CARDFILES", b"3"), Some(&d[..]));
        // Every kept answer is what was put, at every step of many.
        for k in 0..500u32 {
            let len = (k * 7 % 37 + 1) as usize;
            let v = vec![k as u8; len];
            let w = std::format!("{k}");
            c.put(b"CARDFILES", w.as_bytes(), &v);
            for j in k.saturating_sub(60)..=k {
                let len = (j * 7 % 37 + 1) as usize;
                if let Some(got) = c.get(b"CARDFILES", std::format!("{j}").as_bytes()) {
                    assert_eq!(got, &vec![j as u8; len][..], "answer {j} after {k}");
                }
            }
            assert!(c.get(b"CARDFILES", w.as_bytes()).is_some());
        }
        // Too big, or too long a question: not kept, nothing lost.
        c.put(b"CARDPACK", b"BIG00", &[9u8; 101]);
        assert!(c.get(b"CARDPACK", b"BIG00").is_none());
        c.put(b"CARDFILES", &[b'x'; 60], b"x");
        assert!(c.get(b"CARDFILES", &[b'x'; 60]).is_none());
    }

    /// R1155: a photo read in hundreds of pieces leaves the packs and the
    /// library kept, and its own last pieces are found again.
    #[test]
    fn a_photo_in_pieces_never_pushes_a_pack_out() {
        let mut buf = vec![0u8; 8 * 4096];
        let mut c = AskCache::new(&mut buf);
        c.put(b"CARDPACK", b"DKI48", &[7; 9000]);
        c.put(b"CARDLIB", b"0", b"0|One|\n");
        for k in 0..275 {
            c.put(
                b"CARDFILE",
                std::format!("3 pic {k}").as_bytes(),
                &[k as u8; 700],
            );
        }
        assert_eq!(c.get(b"CARDPACK", b"DKI48"), Some(&[7; 9000][..]));
        assert_eq!(c.get(b"CARDLIB", b"0"), Some(&b"0|One|\n"[..]));
        assert_eq!(c.get(b"CARDFILE", b"3 pic 274"), Some(&[18; 700][..]));
        assert!(c.get(b"CARDFILE", b"3 pic 0").is_none());
        // a file written: the pieces read anew
        c.written(false);
        assert!(c.get(b"CARDFILE", b"3 pic 274").is_none());
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn only_readings_of_the_card_are_kept() {
        assert!(AskCache::keeps(b"CARDPACK"));
        assert!(AskCache::keeps(b"CARDFILES"));
        assert!(AskCache::keeps(b"CARDFILE"));
        assert!(!AskCache::keeps(b"CARDPUT"));
        assert!(!AskCache::keeps(b"GET"));
    }
}
