//! R1121: the whole station list in the installed set (2026-12-25: "23 A";
//! docs/design/radio-rom.md): every station packed by itself, a word index
//! over all of them, and Popular, Genres and Places as station numbers.
//! Nothing here writes: `xtask`'s `radiorom` packs it.
//!
//! A station is a run of prefix codes into a table of 8,192 pieces of text
//! common to the whole list, made on the PC: one is unpacked alone, with
//! nothing before it. Codes are given out shortest first, so the table is
//! the pieces and nothing else: 32 KB in the file and in RAM.
//!
//! A search marks stations in a map of one bit each, a map a word, and keeps
//! what every word marked. Bits lie most voted first, so the answer is in
//! order, its count is exact, and any page of it is there without asking
//! again. A word's stations are Rice-coded gaps: the most common word costs
//! what a map of it would, a rare one two bytes a station.

use crate::radiodir::{self as dir, Kind, List};

/// Its file, in the installed set.
pub const PATH: &str = "RetroPane/Radio/stations.rpr";
/// Pieces of text in the table.
pub const PIECES: usize = 8192;
/// A code's bits at most.
pub const CODE_MAX: usize = 24;
/// Stations at most (the map's bits; the least voted past them left out).
pub const MOST: usize = 80 * 1024;
/// A map's words.
pub const MAP: usize = MOST / 32;
/// A word's letters kept, the longest there are but for a few.
pub const LETTERS: usize = 15;
/// Stations kept together: each one's length first, then each one's id and
/// codes, so a station, or a run of them, is one read.
pub const GROUP: u32 = 32;
/// The groups at most.
pub const GROUPS: usize = MOST / GROUP as usize;
const _: () = assert!(GROUPS == MAP);
/// An id's bytes, before its station's codes.
pub const ID: usize = 16;
/// A block of words' bytes in the index: its first word, its place.
pub const BLOCK_LEN: u32 = 20;
/// The header's bytes.
pub const HEAD: usize = 512;
/// A piece that is one byte of text, not two pieces.
pub const BYTE: u32 = 1 << 31;
/// A station's text at most: its line's fields.
pub const TEXT_MAX: usize = dir::LINE_MAX;
/// Bytes read at once.
pub const BUF: usize = 2048;

/// The file's bytes, and more.
const FILE_MAX: u32 = 1 << 26;

const MAGIC: &[u8; 8] = b"RPRAD2\0\0";

/// The file's bytes at a place into `out`: how many came.
pub type Read<'a> = dyn FnMut(u32, &mut [u8]) -> usize + 'a;

/// The header: where each part begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Head {
    /// The day it was read (days since 1970).
    pub day: u32,
    /// Its stations.
    pub total: u32,
    /// The table, [`PIECES`] words.
    pub table_at: u32,
    /// Where each group begins in the stations.
    pub groups_at: u32,
    /// The stations, in groups.
    pub text_at: u32,
    /// Their bytes.
    pub text_len: u32,
    /// The words, in blocks.
    pub words_at: u32,
    /// The words' bytes.
    pub words_len: u32,
    /// The blocks' index, and its blocks.
    pub blocks_at: u32,
    /// Its blocks.
    pub blocks: u32,
    /// The lists' station numbers, three bytes each: the genres', then the
    /// countries'.
    pub lists_at: u32,
    /// The newest change it holds ([`crate::radionew`]).
    pub seen: [u8; 19],
    /// Codes of each length.
    pub codes: [u16; CODE_MAX + 1],
    /// Each genre's stations.
    pub genres: [u8; dir::GENRES.len()],
    /// Each country's: its stations and its name (zeros after).
    pub countries: [(u8, [u8; 15]); dir::PLACES],
}

impl Head {
    /// Its bytes.
    #[must_use]
    pub fn write(&self) -> [u8; HEAD] {
        let mut b = [0u8; HEAD];
        b[..8].copy_from_slice(MAGIC);
        for (o, v) in b[8..52]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(self.numbers())
        {
            o.copy_from_slice(&v.to_le_bytes());
        }
        b[52..71].copy_from_slice(&self.seen);
        for (o, v) in b[72..122].as_chunks_mut::<2>().0.iter_mut().zip(self.codes) {
            o.copy_from_slice(&v.to_le_bytes());
        }
        b[122..138].copy_from_slice(&self.genres);
        for (o, (n, name)) in b[138..458]
            .as_chunks_mut::<16>()
            .0
            .iter_mut()
            .zip(self.countries)
        {
            o[0] = n;
            o[1..].copy_from_slice(&name);
        }
        b
    }

    const fn numbers(&self) -> [u32; 11] {
        [
            self.day,
            self.total,
            self.table_at,
            self.groups_at,
            self.text_at,
            self.text_len,
            self.words_at,
            self.words_len,
            self.blocks_at,
            self.blocks,
            self.lists_at,
        ]
    }

    /// A header read back, if it is one.
    #[must_use]
    pub fn read(b: &[u8]) -> Option<Self> {
        if b.len() < HEAD || &b[..8] != MAGIC {
            return None;
        }
        let w = |k: usize| u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
        let mut h = Self {
            day: w(8),
            total: w(12),
            table_at: w(16),
            groups_at: w(20),
            text_at: w(24),
            text_len: w(28),
            words_at: w(32),
            words_len: w(36),
            blocks_at: w(40),
            blocks: w(44),
            lists_at: w(48),
            ..Self::default()
        };
        h.seen.copy_from_slice(&b[52..71]);
        for (o, v) in h.codes.iter_mut().zip(b[72..122].as_chunks::<2>().0) {
            *o = u16::from_le_bytes([v[0], v[1]]);
        }
        h.genres.copy_from_slice(&b[122..138]);
        for (o, v) in h.countries.iter_mut().zip(b[138..458].as_chunks::<16>().0) {
            o.0 = v[0];
            o.1.copy_from_slice(&v[1..]);
        }
        // (no place past what such a file can be: the sums below can't wrap)
        let near = h.numbers()[2..].iter().all(|&v| v < FILE_MAX);
        (h.total as usize <= MOST && (1..1 << 16).contains(&h.blocks) && near).then_some(h)
    }

    /// A country's name.
    #[must_use]
    pub fn country(&self, k: usize) -> &[u8] {
        let n = &self.countries[k].1;
        &n[..n.iter().position(|&c| c == 0).unwrap_or(n.len())]
    }

    /// The table read into `table`.
    pub fn table(&self, table: &mut [u32; PIECES], read: &mut Read<'_>) -> bool {
        numbers(self.table_at, table, read)
    }

    /// A list's stations.
    #[must_use]
    pub fn count(&self, list: List) -> u32 {
        match list {
            List::Popular => self.total.min(dir::POPULAR as u32),
            List::Genres => self.genres.iter().map(|&n| u32::from(n)).sum(),
            List::Places => self.countries.iter().map(|c| u32::from(c.0)).sum(),
        }
    }

    /// The stations of `list` from the `k`th, as many as `out` has room for:
    /// each one's number, and the genre or country it is there for. One read
    /// for them all. `false`: not that many in it, or they can't be read.
    pub fn listed(&self, list: List, k: u32, out: &mut [(u32, u8)], read: &mut Read<'_>) -> bool {
        if out.len() > dir::PAGE || k as usize + out.len() > self.count(list) as usize {
            return false;
        }
        let places = matches!(list, List::Places);
        let many = |g: usize| {
            u32::from(if places {
                self.countries[g].0
            } else {
                self.genres[g]
            })
        };
        let first = match list {
            List::Popular => {
                for (o, n) in out.iter_mut().zip(k..) {
                    *o = (n, 0);
                }
                return true;
            }
            List::Genres => k,
            List::Places => self.count(List::Genres) + k,
        };
        let mut b = [0u8; 3 * dir::PAGE];
        let b = &mut b[..3 * out.len()];
        if read(self.lists_at + first * 3, b) != b.len() {
            return false;
        }
        // (the count above says a group is left for each)
        let (mut group, mut left) = (0, k);
        for (o, n) in out.iter_mut().zip(b.as_chunks::<3>().0) {
            while left >= many(group) {
                left -= many(group);
                group += 1;
            }
            left += 1;
            *o = (u32::from_le_bytes([n[0], n[1], n[2], 0]), group as u8);
        }
        out.iter().all(|s| s.0 < self.total)
    }

    /// Station `n`'s text (`url name tag country how votes`, tabs between)
    /// unpacked into `out`: its length and its id.
    pub fn text(
        &self,
        table: &[u32; PIECES],
        n: u32,
        room: &mut Room<'_>,
        read: &mut Read<'_>,
        out: &mut [u8; TEXT_MAX],
    ) -> Option<(usize, [u8; ID])> {
        if n >= self.total {
            return None;
        }
        // (their places are read once, where a search has its second map)
        let groups = self.total.div_ceil(GROUP) as usize;
        if !core::mem::replace(&mut room.kept.groups, true)
            && !numbers(self.groups_at, room.word.get_mut(..groups)?, read)
        {
            room.kept.groups = false;
            return None;
        }
        let g = (n / GROUP) as usize;
        let from = *room.word.get(g)?;
        let end = if g + 1 < groups {
            *room.word.get(g + 1)?
        } else {
            self.text_len
        };
        let long = end.checked_sub(from).filter(|_| end <= self.text_len)? as usize;
        let k = (n % GROUP) as usize;
        if room.kept.group != Some(g as u32) {
            room.kept.group = None;
            let b = &mut room.buf[..long.min(BUF)];
            if read(self.text_at + from, b) != b.len() {
                return None;
            }
            room.kept.group = Some(g as u32);
        }
        let in_group = GROUP.min(self.total - g as u32 * GROUP) as usize;
        let lens = room.buf.get(..in_group)?;
        let skip: usize = lens[..k].iter().map(|&l| ID + 1 + usize::from(l)).sum();
        let (at, len) = (in_group + skip, ID + 1 + usize::from(lens[k]));
        let mut own = [0u8; ID + 256];
        let b = match room.buf[..long.min(BUF)].get(at..at + len) {
            Some(b) => b,
            // (a group of long ones past the buffer)
            None if at + len <= long => {
                let b = &mut own[..len];
                if read(self.text_at + from + at as u32, b) != len {
                    return None;
                }
                b
            }
            None => return None,
        };
        let (id, codes) = b.split_first_chunk::<ID>()?;
        Some((self.unpack(table, codes, out)?, *id))
    }

    /// One station's codes `b` unpacked.
    #[must_use]
    pub fn unpack(
        &self,
        table: &[u32; PIECES],
        b: &[u8],
        out: &mut [u8; TEXT_MAX],
    ) -> Option<usize> {
        let mut n = 0;
        let (mut code, mut first, mut index, mut len) = (0u32, 0u32, 0u32, 0usize);
        // pieces still to be written, the next one last
        let mut wait = [0u16; 65];
        for &byte in b {
            for bit in (0..8).rev() {
                code = code << 1 | u32::from(byte >> bit & 1);
                len += 1;
                let here = u32::from(*self.codes.get(len)?);
                first <<= 1;
                if code >= first + here {
                    first += here;
                    index += here;
                    continue;
                }
                let mut depth = 1;
                wait[0] = (index + code - first) as u16;
                while depth > 0 {
                    depth -= 1;
                    let p = *table.get(usize::from(wait[depth]))?;
                    if p & BYTE == 0 {
                        *wait.get_mut(depth + 1)? = p as u16;
                        wait[depth] = (p >> 16) as u16;
                        depth += 2;
                    } else if p as u8 == b'\n' {
                        return Some(n);
                    } else {
                        *out.get_mut(n)? = p as u8;
                        n += 1;
                    }
                }
                (code, first, index, len) = (0, 0, 0, 0);
            }
        }
        None
    }

    /// Station `n` as a list's line, as [`dir::line`] writes it: its length,
    /// and its group's bytes' place in it.
    pub fn line(
        &self,
        table: &[u32; PIECES],
        n: u32,
        kind: Kind<'_>,
        room: &mut Room<'_>,
        read: &mut Read<'_>,
        out: &mut [u8],
    ) -> Option<(usize, (usize, usize))> {
        let mut t = [0u8; TEXT_MAX];
        let (len, id) = self.text(table, n, room, read, &mut t)?;
        let mut f = t[..len].split(|&c| c == b'\t');
        let (url, name) = (f.next()?, f.next()?);
        let (tag, country) = (f.next()?, f.next()?);
        let (how, votes) = (f.next()?, f.next()?);
        let (group, more) = match kind {
            Kind::Popular => (tag, country),
            Kind::Genre(g) => (g.as_bytes(), country),
            Kind::Place(p) => (p, tag),
        };
        let mut at = 0;
        let mut put = |b: &[u8]| {
            out.get_mut(at..at + b.len())?.copy_from_slice(b);
            at += b.len();
            Some(at)
        };
        put(b"Z\t")?;
        put(url)?;
        put(b"\t")?;
        put(name)?;
        let g0 = put(b"\t")?;
        let g1 = put(group)?;
        if !group.is_empty() && !more.is_empty() {
            put(b", ")?;
        }
        put(more)?;
        put(b"\t")?;
        put(how)?;
        put(b"\t")?;
        put(votes)?;
        put(b"\tradio:")?;
        put(&spelled(&id))?;
        put(b"\n").map(|n| (n, (g0, g1)))
    }

    /// Each group of `list`: its first line and its name. (Built small: the
    /// genres' loop was written out once a genre, 7.4 KB.)
    #[cfg_attr(target_os = "none", optimize(size))]
    fn groups(&self, list: List, each: &mut dyn FnMut(u32, &[u8])) {
        let mut at = 0;
        match list {
            List::Popular => {}
            List::Genres => {
                for (g, &n) in dir::GENRES.iter().zip(&self.genres) {
                    if n > 0 {
                        each(at, g.0.as_bytes());
                    }
                    at += u32::from(n);
                }
            }
            List::Places => {
                for k in 0..dir::PLACES {
                    let n = self.countries[k].0;
                    if n > 0 {
                        each(at, self.country(k));
                    }
                    at += u32::from(n);
                }
            }
        }
    }

    /// The page `query` asks of `list`, as [`dir::page`] gives one.
    ///
    /// # Errors
    /// As [`dir::page`]'s.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn page(
        &self,
        table: &[u32; PIECES],
        list: List,
        query: &[u8],
        room: &mut Room<'_>,
        read: &mut Read<'_>,
        out: &mut [u8],
    ) -> Result<usize, &'static [u8]> {
        let mut lines = |from: usize, left: usize, put: &mut dyn FnMut(&[u8])| {
            let mut which = [(0, 0); dir::PAGE];
            let Some(which) = which.get_mut(..left) else {
                return false;
            };
            self.listed(list, from as u32, which, read)
                && which.iter().all(|&(n, group)| {
                    let kind = match list {
                        List::Popular => Kind::Popular,
                        List::Genres => Kind::Genre(dir::GENRES[usize::from(group)].0),
                        List::Places => Kind::Place(self.country(group.into())),
                    };
                    self.put_line(table, n, kind, room, read, put)
                })
        };
        let total = self.count(list) as usize;
        let groups = &mut |each: &mut dyn FnMut(u32, &[u8])| self.groups(list, each);
        dir::page_with(total, groups, query, &mut lines, out)
    }

    /// The page `query` asks of the `total` stations [`Self::search`] marked
    /// in `room` for `words`, as [`dir::found_page`] gives one: its length,
    /// 0 if it couldn't be read.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn found_page(
        &self,
        table: &[u32; PIECES],
        (room, total): (&mut Room<'_>, u32),
        (words, query): (&[u8], &[u8]),
        read: &mut Read<'_>,
        out: &mut [u8],
    ) -> usize {
        let mut lines = |from: usize, left: usize, put: &mut dyn FnMut(&[u8])| {
            // (picked first: the reads want the room)
            let mut which = [0; dir::PAGE];
            let mut n = 0;
            for (o, k) in which.iter_mut().zip(room.found(from as u32)).take(left) {
                *o = k;
                n += 1;
            }
            n == left
                && which[..n]
                    .iter()
                    .all(|&k| self.put_line(table, k, Kind::Popular, room, read, put))
        };
        let total = total as usize;
        dir::page_with(total, &mut |_| {}, query, &mut lines, out).map_or(0, |n| {
            let places = &mut |each: &mut dyn FnMut(u32, &[u8])| self.groups(List::Places, each);
            dir::found_after(words, total, n, places, out)
        })
    }

    /// Station `n`'s line handed to `put`: whether it was there.
    fn put_line(
        &self,
        table: &[u32; PIECES],
        n: u32,
        kind: Kind<'_>,
        room: &mut Room<'_>,
        read: &mut Read<'_>,
        put: &mut dyn FnMut(&[u8]),
    ) -> bool {
        let mut b = [0u8; dir::LINE_MAX];
        self.line(table, n, kind, room, read, &mut b)
            .map(|(l, _)| put(&b[..l]))
            .is_some()
    }

    /// The stations with every word of `query` (each as a word's start)
    /// marked in `room`: how many. `None`: no word in it, or the file can't
    /// be read.
    pub fn search(&self, query: &[u8], room: &mut Room<'_>, read: &mut Read<'_>) -> Option<u32> {
        let (mut any, mut ok) = (false, true);
        dir::words_of(query, &mut |w| {
            if !ok {
                return;
            }
            room.kept.group = None;
            if any {
                room.kept.groups = false;
            }
            let into = if any {
                &mut *room.word
            } else {
                &mut *room.hits
            };
            into.fill(0);
            ok = self.mark(&w[..w.len().min(LETTERS)], into, room.buf, read);
            if any {
                for (h, w) in room.hits.iter_mut().zip(room.word.iter()) {
                    *h &= w;
                }
            }
            any = true;
        });
        (any && ok).then(|| room.hits.iter().map(|w| w.count_ones()).sum())
    }

    /// Every station of every word that starts with `word`, marked.
    fn mark(
        &self,
        word: &[u8],
        map: &mut [u32; MAP],
        buf: &mut [u8; BUF],
        read: &mut Read<'_>,
    ) -> bool {
        // the last block that begins below the word
        let (mut lo, mut hi, mut at) = (0, self.blocks, 0);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let mut b = [0u8; BLOCK_LEN as usize];
            if read(self.blocks_at + mid * BLOCK_LEN, &mut b) != b.len() {
                return false;
            }
            if b[..word.len()] < *word {
                at = u32::from_le_bytes([b[16], b[17], b[18], b[19]]);
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut b = Bits {
            at: self.words_at + at.min(self.words_len),
            end: self.words_at + self.words_len,
            buf,
            have: 0,
            next: 0,
            byte: 0,
            left: 0,
            read,
        };
        let mut have = [0u8; LETTERS];
        while !b.done() {
            if b.word(&mut have).is_none() {
                return false;
            }
            let here = &have[..word.len()];
            if here > word {
                break;
            }
            let hit = here == word;
            let Some(count) = b.number() else {
                return false;
            };
            let (k, mut n) = (rice(self.total, count), u32::MAX);
            for _ in 0..count {
                let Some(gap) = b.gap(k) else { return false };
                n = n.wrapping_add(gap + 1);
                if n >= self.total {
                    return false;
                }
                if hit {
                    map[n as usize / 32] |= 1 << (n % 32);
                }
            }
            b.left = 0;
        }
        true
    }
}

/// An id's 36 letters.
#[must_use]
pub fn spelled(id: &[u8; 16]) -> [u8; 36] {
    let mut o = [b'-'; 36];
    let mut at = 0;
    for (k, b) in id.iter().enumerate() {
        if matches!(k, 4 | 6 | 8 | 10) {
            at += 1;
        }
        for d in [b >> 4, b & 15] {
            o[at] = b"0123456789abcdef"[usize::from(d)];
            at += 1;
        }
    }
    o
}

/// The bits of a gap told whole, for a word with `count` of `total`
/// stations: both ends work it out, so it takes no room.
#[must_use]
pub fn rice(total: u32, count: u32) -> u32 {
    // (the mean gap times ln 2: the best for gaps by chance)
    (total / count.max(1) * 89 / 128).max(1).ilog2()
}

/// What a search needs beside the table.
pub struct Room<'a> {
    /// The stations found, a bit each.
    pub hits: &'a mut [u32; MAP],
    /// Another word's; and between searches, where each group begins.
    pub word: &'a mut [u32; MAP],
    /// The words as they are read; or a group of stations.
    pub buf: &'a mut [u8; BUF],
    /// What the last two hold.
    pub kept: Kept,
}

/// What a [`Room`]'s memory holds from one use to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    groups: bool,
    group: Option<u32>,
}

impl Kept {
    /// Nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            groups: false,
            group: None,
        }
    }
}

/// Numbers from `at` of the file into `to`, a sector at a time (the file's
/// parts are whole sectors).
fn numbers(mut at: u32, to: &mut [u32], read: &mut Read<'_>) -> bool {
    let mut b = [0u8; 512];
    for part in to.chunks_mut(128) {
        if read(at, &mut b) != b.len() {
            return false;
        }
        for (o, v) in part.iter_mut().zip(b.as_chunks::<4>().0) {
            *o = u32::from_le_bytes(*v);
        }
        at += 512;
    }
    true
}

/// The words of RAM the table and a [`Room`] take.
pub const WORDS: usize = PIECES + 2 * MAP + BUF / 4;

impl Room<'_> {
    /// The found stations' numbers from the `from`th on, most voted first.
    pub fn found(&self, from: u32) -> impl Iterator<Item = u32> + '_ {
        let mut skip = from;
        self.hits.iter().enumerate().flat_map(move |(k, &w)| {
            let mut w = w;
            if skip >= w.count_ones() {
                skip -= w.count_ones();
                w = 0;
            } else {
                for _ in 0..core::mem::take(&mut skip) {
                    w &= w - 1;
                }
            }
            core::iter::from_fn(move || {
                let b = (w != 0).then(|| w.trailing_zeros())?;
                w &= w - 1;
                Some(k as u32 * 32 + b)
            })
        })
    }
}

/// The words' bytes as they are read, and their bits.
struct Bits<'a, 'b> {
    at: u32,
    end: u32,
    buf: &'a mut [u8; BUF],
    have: usize,
    next: usize,
    byte: u8,
    left: u32,
    read: &'a mut Read<'b>,
}

impl Bits<'_, '_> {
    fn done(&self) -> bool {
        self.next == self.have && self.at >= self.end
    }

    fn byte(&mut self) -> Option<u8> {
        if self.next == self.have {
            // (up to a round place, so later reads are whole sectors)
            let n = (BUF as u32 - self.at % 512).min(self.end.checked_sub(self.at)?) as usize;
            if n == 0 || (self.read)(self.at, &mut self.buf[..n]) != n {
                return None;
            }
            (self.at, self.have, self.next) = (self.at + n as u32, n, 0);
        }
        self.next += 1;
        self.buf.get(self.next - 1).copied()
    }

    /// The next word into `have`, which holds the one before.
    fn word(&mut self, have: &mut [u8; LETTERS]) -> Option<()> {
        let b = self.byte()?;
        let (kept, new) = (usize::from(b >> 4), usize::from(b & 15));
        have.get_mut(kept..)?.fill(0);
        for o in have.get_mut(kept..kept + new)? {
            *o = self.byte()?;
        }
        Some(())
    }

    /// A number, seven bits a byte.
    fn number(&mut self) -> Option<u32> {
        let mut n = 0;
        for shift in [0, 7, 14] {
            let b = self.byte()?;
            n |= u32::from(b & 127) << shift;
            if b < 128 {
                return Some(n);
            }
        }
        None
    }

    fn bit(&mut self) -> Option<u32> {
        if self.left == 0 {
            (self.byte, self.left) = (self.byte()?, 8);
        }
        self.left -= 1;
        Some(u32::from(self.byte >> self.left & 1))
    }

    fn gap(&mut self, k: u32) -> Option<u32> {
        let mut n = 0u32;
        while self.bit()? == 1 {
            n += 1;
        }
        for _ in 0..k {
            n = n << 1 | self.bit()?;
        }
        (n < MOST as u32).then_some(n)
    }
}
