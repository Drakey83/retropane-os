//! R1055 stage C: what changed since the station catalog was made (the
//! pick A, 2026-12-25: changes kept in a small extra file).
//!
//! The catalog ([`crate::radiodir::CATALOG`], 13 to 15 MB) is never
//! written on the X51v. Once a day the directory is asked for its latest
//! changes, newest first, and the stations that differ go into
//! [`PATH`], at most [`ROOM`] bytes, which a search reads beside the
//! catalog: a station there stands in for the catalog's own line.
//!
//! Rule 0. The directory's own way (`stations/changed` from a change's
//! id) sends every edit, and phone apps ask online for every search.
//! Measured on 2026-12-25: of 60 stations "changed" that day none had
//! another address or name (their tags were shuffled, 4,000 stations a
//! day), so a file of all changes would hold the whole catalog again in
//! weeks. The catalog carries a 4-byte mark of each station's address and
//! name ([`mark`]), sorted, so one short read says whether a station is
//! news, and only news is kept. The file is written whole in one pass and
//! linked last, so a power cut leaves the old one; it names the catalog it
//! belongs to, so a newer catalog simply ends it.

use crate::radiodir::{self as dir, Catalog, FOUND_MAX, Kind, LINE_MAX, Reader};

/// The file, beside the catalog.
pub const PATH: &str = "RetroPane/Radio/changes.rpc";
/// Its bytes at most, its header included.
pub const ROOM: usize = 64 * 1024;
/// Its stations at most.
pub const MOST: usize = 512;
/// Its header's bytes.
pub const HEAD: usize = 512;
/// Stations asked for at most: past them the catalog is too old to mend
/// this way.
const ASKED: &str = "10000";
const MAGIC: &[u8; 8] = b"RPCHG1\0\0";

/// A moment as the directory writes it (`2026-12-25 15:23:45`): later ones
/// compare greater.
pub type Moment = [u8; 19];

/// `s` as a moment, if it is one.
#[must_use]
pub fn moment(s: &[u8]) -> Option<Moment> {
    let m = Moment::try_from(s).ok()?;
    let ok = m.iter().enumerate().all(|(i, c)| match i {
        4 | 7 => *c == b'-',
        10 => *c == b' ',
        13 | 16 => *c == b':',
        _ => c.is_ascii_digit(),
    });
    ok.then_some(m)
}

/// FNV-1a over `parts`, a zero between.
fn fnv(parts: &[&[u8]]) -> u32 {
    let mut h = 0x811C_9DC5u32;
    for p in parts {
        for &b in p.iter().chain(&[0]) {
            h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
    }
    h
}

/// A line's `k`th field.
fn field(line: &[u8], k: usize) -> &[u8] {
    line.trim_ascii_end()
        .split(|&c| c == b'\t')
        .nth(k)
        .unwrap_or(&[])
}

/// A station's mark in the catalog: its id, address and name. Another mark
/// is news (its votes, tags and bit rate move all day and aren't).
#[must_use]
pub fn mark(line: &[u8]) -> u32 {
    fnv(&[field(line, 6), field(line, 1), field(line, 2)])
}

/// A station by its id alone.
#[must_use]
pub fn id(line: &[u8]) -> u32 {
    fnv(&[field(line, 6)])
}

fn votes(line: &[u8]) -> u32 {
    field(line, 5)
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .fold(0u32, |n, &c| {
            n.saturating_mul(10).saturating_add(u32::from(c - b'0'))
        })
}

/// A file's bytes at a place into `out`: how many came.
pub type Read<'a> = dyn FnMut(u32, &mut [u8]) -> usize + 'a;

/// Whether the catalog holds mark `m` (its marks lie sorted and spread
/// evenly: the first read almost always lands on it). `None`: unreadable,
/// or a catalog made before marks.
pub fn known(c: &Catalog, m: u32, read: &mut Read<'_>) -> Option<bool> {
    const N: u32 = 128;
    if c.marks_n == 0 {
        return None;
    }
    let (mut lo, mut hi) = (0u32, c.marks_n);
    let mut at = ((u64::from(m) * u64::from(c.marks_n)) >> 32) as u32;
    let mut near = 8;
    while lo < hi {
        let from = at.saturating_sub(N / 2).clamp(lo, hi - 1);
        let n = (hi - from).min(N);
        let mut b = [0u8; N as usize * 4];
        let want = n as usize * 4;
        if read(c.marks_at + from * 4, &mut b[..want]) != want {
            return None;
        }
        let v = |k: u32| {
            let k = k as usize * 4;
            u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]])
        };
        // (a chance pile-up moves a mark a few hundred places at most: the
        // next marks along, and halves only of a file not as ours are)
        if m < v(0) {
            hi = from;
            at = from.saturating_sub(N / 2);
        } else if m > v(n - 1) {
            lo = from + n;
            at = lo + N / 2;
        } else {
            return Some((0..n).any(|k| v(k) == m));
        }
        if near == 0 {
            at = lo + (hi - lo) / 2;
        } else {
            near -= 1;
        }
    }
    Some(false)
}

/// The changes' address on mirror `mirror` into `out`: its length.
pub fn address(mirror: usize, out: &mut [u8]) -> usize {
    let mut n = 0;
    for p in [
        "http://",
        dir::MIRRORS[mirror % dir::MIRRORS.len()],
        "/json/stations/lastchange?hidebroken=true&limit=",
        ASKED,
    ] {
        let Some(o) = out.get_mut(n..n + p.len()) else {
            return 0;
        };
        o.copy_from_slice(p.as_bytes());
        n += p.len();
    }
    n
}

/// The file's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Changes {
    base: [u32; 4],
    /// The newest change looked at: the next asking stops there.
    pub seen: Moment,
    /// Its stations and their lines' bytes.
    pub total: u32,
    /// Its lines' bytes.
    pub len: u32,
}

const fn base_of(c: &Catalog) -> [u32; 4] {
    [c.day, c.total, c.lines_len, c.index_n]
}

impl Changes {
    /// None yet to catalog `c`: `None` for one that can't be mended (made
    /// before it kept its marks and its moment).
    #[must_use]
    pub fn none(c: &Catalog) -> Option<Self> {
        (c.marks_n > 0).then_some(Self {
            base: base_of(c),
            seen: moment(&c.seen)?,
            total: 0,
            len: 0,
        })
    }

    /// The header read back, if it is one of catalog `c`'s.
    #[must_use]
    pub fn read(b: &[u8], c: &Catalog) -> Option<Self> {
        let b = b.first_chunk::<56>()?;
        let w = |k: usize| u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
        let s = Self {
            base: [w(8), w(12), w(16), w(20)],
            total: w(24),
            len: w(28),
            seen: moment(&b[32..51])?,
        };
        let ours = b[..8] == MAGIC[..]
            && s.base == base_of(c)
            && s.total as usize <= MOST
            && s.len as usize <= ROOM - HEAD;
        ours.then_some(s)
    }

    fn write(&self, out: &mut [u8; HEAD]) {
        out.fill(0);
        out[..8].copy_from_slice(MAGIC);
        let [a, b, c, d] = self.base;
        for (o, v) in out[8..32]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip([a, b, c, d, self.total, self.len])
        {
            *o = v.to_le_bytes();
        }
        out[32..51].copy_from_slice(&self.seen);
    }

    /// Each line with its place among the lines, until `each` says `false`:
    /// whether they all could be read.
    pub fn lines(&self, read: &mut Read<'_>, each: &mut dyn FnMut(u32, &[u8]) -> bool) -> bool {
        let mut b = [0u8; 2 * LINE_MAX];
        let mut at = 0;
        while at < self.len {
            let want = b.len().min((self.len - at) as usize);
            let got = read(HEAD as u32 + at, &mut b[..want]);
            let mut done = 0;
            while let Some(n) = b[done..got].iter().position(|&c| c == b'\n') {
                if !each(at + done as u32, &b[done..=done + n]) {
                    return true;
                }
                done += n + 1;
            }
            if done == 0 {
                return false;
            }
            at += done as u32;
        }
        true
    }
}

/// The stations with a line in the file, by id.
pub struct Ids {
    ids: [u32; MOST],
    n: usize,
}

impl Default for Ids {
    fn default() -> Self {
        Self::new()
    }
}

impl Ids {
    /// None.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ids: [0; MOST],
            n: 0,
        }
    }

    /// Those of `h`'s file; none if it can't be read.
    pub fn load(&mut self, h: &Changes, read: &mut Read<'_>) -> bool {
        self.n = 0;
        let ok = h.lines(read, &mut |_, l| self.add(id(l)));
        if !ok {
            self.n = 0;
        }
        ok
    }

    fn add(&mut self, id: u32) -> bool {
        let Some(o) = self.ids.get_mut(self.n) else {
            return false;
        };
        *o = id;
        self.n += 1;
        true
    }

    fn has(&self, id: u32) -> bool {
        self.ids[..self.n].contains(&id)
    }
}

/// Where a day's reading of the changes stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// More to come.
    More,
    /// All that is news is in: [`Update::file`] makes the new file.
    Over,
    /// The catalog couldn't be read.
    Failed,
}

/// A day's changes as they come, the news gathered in a room of the
/// caller's.
pub struct Update {
    /// The newest moment in the answer.
    newest: Option<Moment>,
    /// Stations settled in this reading, news or as the catalog has them.
    done: Ids,
    /// The news' bytes in the room, and their lines.
    len: usize,
    total: u32,
    /// What the room must hold (another user of it shows).
    sum: u32,
    /// Stations looked at.
    pub looked: u32,
    /// The room or the count ran out: older news was left.
    pub full: bool,
}

impl Default for Update {
    fn default() -> Self {
        Self::new()
    }
}

impl Update {
    /// Nothing read.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            newest: None,
            done: Ids::new(),
            len: 0,
            total: 0,
            sum: 0,
            looked: 0,
            full: false,
        }
    }

    /// The news' stations.
    #[must_use]
    pub const fn news(&self) -> u32 {
        self.total
    }

    /// The next station of the answer (newest first), `old` the stations
    /// the file has now, `room` the same room each time.
    pub fn station(
        &mut self,
        r: &Reader,
        c: &Catalog,
        h: &Changes,
        old: &Ids,
        read: &mut Read<'_>,
        room: &mut [u8],
    ) -> Next {
        let Some(at) = moment(r.get(dir::CHANGED)) else {
            return Next::More;
        };
        self.newest.get_or_insert(at);
        if at < h.seen {
            return Next::Over;
        }
        self.looked += 1;
        let mut l = [0u8; LINE_MAX];
        let Some((n, _)) = dir::line(r, Kind::Popular, &mut l) else {
            return Next::More;
        };
        let l = &l[..n];
        let id = id(l);
        if self.done.has(id) {
            return Next::More;
        }
        let Some(same) = known(c, mark(l), read) else {
            return Next::Failed;
        };
        // (as the catalog has it, and the file says nothing else: no news)
        if same && !old.has(id) {
            return Next::More;
        }
        let o = room.get_mut(self.len..self.len + if same { 0 } else { n });
        let (Some(o), true) = (o, self.done.add(id)) else {
            self.full = true;
            return Next::Over;
        };
        if !same {
            o.copy_from_slice(l);
            self.len += n;
            self.total += 1;
            self.sum = fnv(&[&self.sum.to_le_bytes(), l]);
        }
        Next::More
    }

    /// The new file's sectors handed to `put` in order (their place in the
    /// file, whole sectors): the news, then what the old file `h` had that
    /// isn't settled anew, as far as there is room. Its header and length;
    /// `None`: the room was used by another meanwhile, or `put` failed, and
    /// the old file stands.
    pub fn file(
        &self,
        h: &Changes,
        old: &mut Read<'_>,
        room: &[u8],
        put: &mut dyn FnMut(u32, &[u8]) -> bool,
    ) -> Option<(Changes, usize)> {
        let news = room.get(..self.len)?;
        let mut sum = 0u32;
        for l in news.split_inclusive(|&c| c == b'\n') {
            sum = fnv(&[&sum.to_le_bytes(), l]);
        }
        if sum != self.sum {
            return None;
        }
        let mut new = Changes {
            seen: self.newest.map_or(h.seen, |n| n.max(h.seen)),
            total: self.total,
            len: self.len as u32,
            ..*h
        };
        // what is carried over, counted first: the header goes out first
        let fits = |t: &mut Changes, l: &[u8]| {
            let ok = !self.done.has(id(l))
                && (t.total as usize) < MOST
                && t.len as usize + l.len() <= ROOM - HEAD;
            if ok {
                t.total += 1;
                t.len += l.len() as u32;
            }
            ok
        };
        let mut count = new;
        if !h.lines(old, &mut |_, l| {
            fits(&mut count, l);
            true
        }) {
            return None;
        }
        let mut b = [0u8; HEAD];
        count.write(&mut b);
        let mut out = Sectors { b, n: HEAD, at: 0 };
        let mut wrote = out.add(news, put);
        let whole = h.lines(old, &mut |_, l| {
            wrote &= !fits(&mut new, l) || out.add(l, put);
            wrote
        });
        (whole && wrote && out.end(put)).then_some((count, HEAD + count.len as usize))
    }
}

/// Bytes gathered into whole sectors.
struct Sectors {
    b: [u8; 512],
    n: usize,
    at: u32,
}

impl Sectors {
    fn add(&mut self, mut d: &[u8], put: &mut dyn FnMut(u32, &[u8]) -> bool) -> bool {
        loop {
            if self.n == 512 {
                if !put(self.at, &self.b) {
                    return false;
                }
                (self.at, self.n) = (self.at + 1, 0);
            }
            if d.is_empty() {
                return true;
            }
            // (whole sectors straight from where they lie)
            let whole = d.len() / 512 * 512;
            if self.n == 0 && whole > 0 {
                if !put(self.at, &d[..whole]) {
                    return false;
                }
                self.at += (whole / 512) as u32;
                d = &d[whole..];
                continue;
            }
            let k = d.len().min(512 - self.n);
            self.b[self.n..self.n + k].copy_from_slice(&d[..k]);
            self.n += k;
            d = &d[k..];
        }
    }

    fn end(&mut self, put: &mut dyn FnMut(u32, &[u8]) -> bool) -> bool {
        if self.n == 0 {
            return true;
        }
        self.b[self.n..].fill(0);
        put(self.at, &self.b)
    }
}

/// [`dir::search`] of catalog `c` with its changes `h` (`ids` theirs,
/// loaded): a station that changed is found as it is now, in its votes'
/// place, never twice. `each` as there. Its count.
pub fn search(
    c: &Catalog,
    (h, ids): (&Changes, &Ids),
    query: &[u8],
    read: &mut Read<'_>,
    read_new: &mut Read<'_>,
    each: &mut dyn FnMut(&[u8]) -> bool,
) -> usize {
    // the changed stations that match, the most voted first
    const HITS: usize = 48;
    let mut hits = [(0u32, 0u32); HITS];
    let mut n = 0;
    h.lines(read_new, &mut |at, l| {
        if dir::matches(l, query) {
            let v = votes(l);
            let k = hits[..n].partition_point(|h| h.0 >= v);
            if k < HITS {
                n = (n + 1).min(HITS);
                hits.copy_within(k..n - 1, k + 1);
                hits[k] = (v, at);
            }
        }
        true
    });
    let (mut next, mut kept, mut on) = (0, 0, true);
    // those with at least `v` votes, now
    let mut due = |v: u32, kept: &mut usize, each: &mut dyn FnMut(&[u8]) -> bool| {
        while next < n && hits[next].0 >= v {
            let mut b = [0u8; LINE_MAX];
            let got = read_new(HEAD as u32 + hits[next].1, &mut b);
            next += 1;
            if let Some(e) = b[..got].iter().position(|&x| x == b'\n') {
                *kept += 1;
                if !each(&b[..=e]) || *kept >= FOUND_MAX {
                    return false;
                }
            }
        }
        true
    };
    dir::search(c, query, read, &mut |l| {
        if ids.has(id(l)) {
            return true;
        }
        on = due(votes(l), &mut kept, each);
        if on {
            kept += 1;
            on = each(l) && kept < FOUND_MAX;
        }
        on
    });
    if on {
        due(0, &mut kept, each);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::format;
    use std::string::String;
    use std::vec::Vec;

    fn reading(file: &[u8]) -> impl FnMut(u32, &mut [u8]) -> usize + '_ {
        move |at, out| {
            let s = &file[(at as usize).min(file.len())..];
            let n = s.len().min(out.len());
            out[..n].copy_from_slice(&s[..n]);
            n
        }
    }

    fn row(k: u32, host: &str, name: &str, tags: &str, votes: u32, at: &str) -> String {
        format!(
            r#"{{"stationuuid":"id-{k}","name":"{name}","url":"http://{host}/{k}","url_resolved":"","tags":"{tags}","country":"Germany","codec":"MP3","bitrate":128,"hls":0,"votes":{votes},"lastchangetime":"{at}","lastchangetime_iso8601":"x"}}"#
        )
    }

    fn each(json: &str, f: &mut dyn FnMut(&Reader) -> bool) {
        let (mut r, mut on) = (Reader::new(), true);
        for c in json.as_bytes().chunks(333) {
            r.feed(c, &mut |r| on = on && f(r));
        }
    }

    /// The catalog of `rows`, as `xtask`'s staging makes it.
    fn catalog(rows: &[String]) -> (Catalog, Vec<u8>) {
        let mut st: Vec<(u32, Vec<u8>)> = Vec::new();
        let mut seen = *b"2000-01-01 00:00:00";
        each(&format!("[{}]", rows.join(",")), &mut |r| {
            let mut b = [0; LINE_MAX];
            let (n, _) = dir::line(r, Kind::Popular, &mut b).unwrap();
            st.push((r.count(dir::VOTES), b[..n].to_vec()));
            seen = seen.max(moment(r.get(dir::CHANGED)).unwrap());
            true
        });
        st.sort_by_key(|s| core::cmp::Reverse(s.0));
        let (mut lines, mut index) = (Vec::new(), Vec::new());
        for (_, l) in &st {
            for k in [2, 3] {
                dir::words_of(field(l, k), &mut |w| {
                    index.push((dir::key_of(w), lines.len() as u32));
                });
            }
            lines.extend_from_slice(l);
        }
        index.sort_unstable();
        let mut marks: Vec<u32> = st.iter().map(|s| mark(&s.1)).collect();
        marks.sort_unstable();
        let index_at = 512 + lines.len() as u32;
        let c = Catalog {
            day: 1,
            total: st.len() as u32,
            lines_at: 512,
            lines_len: lines.len() as u32,
            index_at,
            index_n: index.len() as u32,
            seen,
            marks_at: index_at + (index.len() * dir::ENTRY) as u32,
            marks_n: marks.len() as u32,
        };
        let mut f = c.write().to_vec();
        f.extend_from_slice(&lines);
        for (k, o) in index {
            f.extend_from_slice(&k);
            f.extend_from_slice(&o.to_le_bytes());
        }
        f.extend(marks.iter().flat_map(|m| m.to_le_bytes()));
        assert_eq!(Catalog::read(&f), Some(c));
        (c, f)
    }

    /// The X51v's day: `rows` read against the file kept, the new file.
    fn day(c: &Catalog, cf: &[u8], old: &[u8], rows: &[String]) -> (Update, Vec<u8>) {
        let h = Changes::read(old, c).unwrap_or_else(|| Changes::none(c).unwrap());
        let mut ids = Ids::new();
        assert!(ids.load(&h, &mut reading(old)));
        let (mut u, mut room) = (Update::new(), std::vec![0u8; 32 * 1024]);
        each(&format!("[{}]", rows.join(",")), &mut |r| {
            let n = u.station(r, c, &h, &ids, &mut reading(cf), &mut room);
            assert_ne!(n, Next::Failed);
            n == Next::More
        });
        let mut f = Vec::new();
        let (new, len) = u
            .file(&h, &mut reading(old), &room, &mut |at, b| {
                assert_eq!((at as usize * 512, b.len() % 512), (f.len(), 0));
                f.extend_from_slice(b);
                true
            })
            .unwrap();
        assert!(f.len() - len < 512 && len <= ROOM);
        f.truncate(len);
        assert_eq!(Changes::read(&f, c), Some(new));
        (u, f)
    }

    fn found(c: &Catalog, cf: &[u8], new: &[u8], q: &str) -> Vec<String> {
        let h = Changes::read(new, c).unwrap();
        let mut ids = Ids::new();
        ids.load(&h, &mut reading(new));
        let mut v = Vec::new();
        let n = search(
            c,
            (&h, &ids),
            q.as_bytes(),
            &mut reading(cf),
            &mut reading(new),
            &mut |l| {
                v.push(String::from_utf8(field(l, 1).to_vec()).unwrap());
                true
            },
        );
        assert_eq!(n, v.len());
        v
    }

    const T0: &str = "2026-12-24 08:00:00";

    fn stations() -> Vec<String> {
        (0..300)
            .map(|k| row(k, "a", &format!("Jazz {k}"), "jazz", 1000 - k, T0))
            .collect()
    }

    #[test]
    fn a_mark_is_found_in_a_read_or_two_and_a_strangers_never() {
        let mut m: Vec<u32> = (0..60_000u32).map(|k| fnv(&[&k.to_le_bytes()])).collect();
        m.sort_unstable();
        let f: Vec<u8> = m.iter().flat_map(|m| m.to_le_bytes()).collect();
        let c = Catalog {
            marks_at: 0,
            marks_n: m.len() as u32,
            ..catalog(&stations()).0
        };
        let mut reads = 0;
        let mut ask = |v: u32| {
            let mut r = reading(&f);
            known(&c, v, &mut |at, b| {
                reads += 1;
                r(at, b)
            })
        };
        for k in (0..60_000u32).step_by(7).chain([0, 59_999]) {
            assert_eq!(ask(fnv(&[&k.to_le_bytes()])), Some(true));
        }
        for k in 0..9_000u32 {
            let v = k.wrapping_mul(0x9E37_79B9);
            assert_eq!(ask(v), Some(m.binary_search(&v).is_ok()));
        }
        assert_eq!((ask(0), ask(u32::MAX)), (Some(false), Some(false)));
        assert!(reads < 17_600 * 5 / 2, "{reads} reads");
        // cut short or made before marks: not known either way
        assert_eq!(known(&c, 5, &mut |_, _| 0), None);
        assert_eq!(known(&Catalog { marks_n: 0, ..c }, 5, &mut |_, _| 0), None);
    }

    #[test]
    fn only_news_is_kept_and_a_search_finds_it_in_its_place() {
        let (c, cf) = catalog(&stations());
        let t = "2026-12-25 09:00:00";
        let (u, f) = day(
            &c,
            &cf,
            &[],
            &[
                row(300, "new", "Jazz fresh", "jazz", 998, t),
                row(5, "moved", "Jazz 5", "jazz", 995, "2026-12-25 08:00:00"),
                // its older self, said again: the newest stands
                row(5, "gone", "Jazz 5", "jazz", 995, "2026-12-25 07:00:00"),
                // tags and votes alone: no news
                row(6, "a", "Jazz 6", "soul,jazz", 7, "2026-12-25 06:00:00"),
                // from before the catalog: the reading ends
                row(7, "never", "Jazz 7", "jazz", 1, "2026-12-24 07:59:59"),
                row(8, "never", "Jazz 8", "jazz", 1, t),
            ],
        );
        assert_eq!((u.news(), u.looked, u.full), (2, 4, false));
        let got = found(&c, &cf, &f, "jazz");
        assert_eq!(got.len(), FOUND_MAX);
        assert_eq!(
            got[..8],
            [
                "http://a/0",
                "http://a/1",
                "http://new/300",
                "http://a/2",
                "http://a/3",
                "http://a/4",
                "http://moved/5",
                "http://a/6",
            ]
        );
        assert_eq!(found(&c, &cf, &f, "fresh"), ["http://new/300"]);
        assert!(found(&c, &cf, &f, "polka").is_empty());
        // the next day: one moved again, one back as the catalog has it,
        // and what wasn't mentioned carried over
        let t = "2026-12-26 09:00:00";
        let (_, g) = day(
            &c,
            &cf,
            &f,
            &[
                row(9, "far", "Jazz 9", "jazz", 991, t),
                row(5, "a", "Jazz 5", "jazz", 995, t),
            ],
        );
        let h = Changes::read(&g, &c).unwrap();
        assert_eq!((h.total, &h.seen), (2, b"2026-12-26 09:00:00"));
        let got = found(&c, &cf, &g, "jazz");
        assert_eq!((&*got[2], &*got[6]), ("http://new/300", "http://a/5"));
        assert!(got.iter().any(|u| u == "http://far/9"));
        assert!(!got.iter().any(|u| u == "http://a/9"));
        // nothing new: only the moment moves
        let (u, k) = day(&c, &cf, &g, &[]);
        assert_eq!((u.news(), &k), (0, &g));
    }

    #[test]
    fn a_newer_catalog_ends_the_file_and_an_old_one_takes_none() {
        let (c, cf) = catalog(&stations());
        let t = "2026-12-25 09:00:00";
        let (_, f) = day(&c, &cf, &[], &[row(1, "b", "Jazz 1", "", 1, t)]);
        let newer = Catalog { day: 2, ..c };
        assert_eq!(Changes::read(&f, &newer), None);
        assert_eq!(Changes::none(&Catalog { marks_n: 0, ..c }), None);
        let uuid = *b"9617a958-0601-11e8-";
        assert_eq!(Changes::none(&Catalog { seen: uuid, ..c }), None);
    }

    #[test]
    fn a_flood_of_news_fills_the_file_and_no_more() {
        let (c, cf) = catalog(&stations());
        let mut f = Vec::new();
        for d in 0..5u32 {
            let t = format!("2027-01-0{} 09:00:00", d + 1);
            let long = "x".repeat(60);
            let rows: Vec<String> = (0..400)
                .map(|k| row(1000 * (d + 1) + k, &long, &long, &long, k, &t))
                .collect();
            let u;
            (u, f) = day(&c, &cf, &f, &rows);
            assert!(u.full && u.news() > 80, "{}", u.news());
        }
        let h = Changes::read(&f, &c).unwrap();
        assert!(h.total > 200 && h.total as usize <= MOST);
        // the newest stands, the oldest gave way
        assert!(found(&c, &cf, &f, "xx").iter().any(|u| u.contains("/51")));
    }

    #[test]
    fn a_room_used_by_another_keeps_the_old_file() {
        let (c, cf) = catalog(&stations());
        let h = Changes::none(&c).unwrap();
        let (mut u, mut room) = (Update::new(), std::vec![0u8; 4096]);
        let json = row(1, "b", "Jazz 1", "", 1, "2026-12-25 09:00:00");
        each(&format!("[{json}]"), &mut |r| {
            u.station(r, &c, &h, &Ids::new(), &mut reading(&cf), &mut room) == Next::More
        });
        assert_eq!(u.news(), 1);
        assert!(u.file(&h, &mut |_, _| 0, &room, &mut |_, _| true).is_some());
        assert!(
            u.file(&h, &mut |_, _| 0, &room, &mut |_, _| false)
                .is_none()
        );
        room[9] ^= 1;
        assert!(u.file(&h, &mut |_, _| 0, &room, &mut |_, _| true).is_none());
        assert!(u.file(&h, &mut |_, _| 0, &[], &mut |_, _| true).is_none());
    }

    #[test]
    fn a_damaged_file_never_panics() {
        let (c, cf) = catalog(&stations());
        let t = "2026-12-25 09:00:00";
        let rows: Vec<String> = (0..20).map(|k| row(k, "b", "Jazz b", "", k, t)).collect();
        let (_, f) = day(&c, &cf, &[], &rows);
        let mut seed = 77u32;
        for _ in 0..3_000 {
            let mut g = f.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = seed as usize % g.len();
                g[at] = (seed >> 24) as u8;
            }
            g.truncate(g.len() - (seed >> 8) as usize % 700);
            if let Some(h) = Changes::read(&g, &c) {
                let mut ids = Ids::new();
                ids.load(&h, &mut reading(&g));
                let mut n = 0;
                search(
                    &c,
                    (&h, &ids),
                    b"jazz",
                    &mut reading(&cf),
                    &mut reading(&g),
                    &mut |_| {
                        n += 1;
                        true
                    },
                );
                assert!(n > 0 && n <= FOUND_MAX);
            }
        }
    }

    #[test]
    fn the_address_is_one_the_station_client_takes() {
        let mut b = [0; crate::stream::URL_MAX];
        for m in 0..5 {
            let n = address(m, &mut b);
            assert!(crate::stream::Url::parse(core::str::from_utf8(&b[..n]).unwrap()).is_ok());
        }
    }
}
