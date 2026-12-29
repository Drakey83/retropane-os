//! R1121: the whole station list packed for the installed set (the X51v's
//! reader and the file's shape are `rp_player::radiorom`; the design is
//! docs/design/radio-rom.md).
//!
//! Iterate: a general packer (deflate, LZ4) works in pieces because it
//! learns as it goes; the whole list is known here, so the learning is done
//! once, on this PC, and any station is unpacked alone.

use rp_player::radiodir::{self as dir, GENRES, Kind, PER_GENRE, PER_PLACE, PLACES, Reader};
use rp_player::radionew;
use rp_player::radiorom::{BYTE, CODE_MAX, GROUP, HEAD, Head, LETTERS, MOST, PIECES, rice};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};

/// A block of words' bytes, about.
const BLOCK: usize = 2048;
/// A piece's text at most.
const PIECE_MAX: usize = 64;

/// One station: its votes, its text, its id, its words, the genres and the
/// country it is listed for.
struct Station {
    votes: u32,
    text: Vec<u8>,
    id: [u8; 16],
    words: Vec<[u8; LETTERS]>,
    genres: u32,
    country: Vec<u8>,
}

/// What each part takes.
#[derive(Debug)]
pub struct Sizes {
    pub stations: usize,
    pub groups: usize,
    pub text: usize,
    pub words: usize,
    pub blocks: usize,
    pub lists: usize,
    pub all: usize,
}

impl core::fmt::Display for Sizes {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{} stations in {} B (their text {}, words {}, lists {}, places {})",
            self.stations,
            self.all,
            self.text,
            self.words,
            self.lists,
            self.groups + self.blocks
        )
    }
}

/// The directory's whole answer `body` packed (`day`: today).
///
/// # Errors
/// No stations in it, or one that can't be packed.
pub fn pack(day: u32, body: &[u8]) -> Result<(Vec<u8>, Sizes), String> {
    let mut seen = [b'0'; 19];
    let mut st = Vec::new();
    let mut r = Reader::new();
    r.feed(body, &mut |r| {
        if let Some(m) = radionew::moment(r.get(dir::CHANGED)) {
            seen = seen.max(m);
        }
        st.extend(station(r));
    });
    if st.is_empty() {
        return Err("the directory gave no stations".into());
    }
    st.sort_by_key(|s| Reverse(s.votes));
    let mut ids = HashSet::new();
    st.retain(|s| ids.insert(s.id));
    st.truncate(MOST);
    let (table, codes, runs) = squeeze(&st.iter().map(|s| &s.text[..]).collect::<Vec<_>>())?;

    let mut h = Head {
        day,
        total: st.len() as u32,
        codes,
        seen,
        ..Head::default()
    };
    let mut lists = Vec::new();
    let mut list = |of: &mut dyn FnMut(&Station) -> bool, most: usize| {
        let n = lists.len();
        lists.extend(
            (0u32..)
                .zip(&st)
                .filter(|(_, s)| of(s))
                .map(|s| s.0)
                .take(most),
        );
        (lists.len() - n) as u8
    };
    for (k, o) in h.genres.iter_mut().enumerate() {
        *o = list(&mut |s| s.genres >> k & 1 == 1, PER_GENRE);
    }
    let mut by = BTreeMap::<&[u8], usize>::new();
    for s in &st {
        *by.entry(&s.country).or_default() += 1;
    }
    let mut by: Vec<_> = by.into_iter().filter(|c| !c.0.is_empty()).collect();
    by.sort_by_key(|c| Reverse(c.1));
    for (o, (name, _)) in h.countries.iter_mut().zip(by.iter().take(PLACES)) {
        let n = name.len();
        o.1.get_mut(..n)
            .ok_or_else(|| format!("{}: too long a name", String::from_utf8_lossy(name)))?
            .copy_from_slice(name);
        o.0 = list(&mut |s| s.country == *name, PER_PLACE);
    }

    let mut f = vec![0u8; HEAD];
    let mut part = |b: &[u8]| {
        let at = f.len() as u32;
        f.extend_from_slice(b);
        f.resize(f.len().next_multiple_of(512), 0);
        at
    };
    let bytes = |w: &[u32]| w.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
    h.table_at = part(&bytes(&table));
    let (mut groups, mut text) = (Vec::new(), Vec::new());
    for (st, runs) in st.chunks(GROUP as usize).zip(runs.chunks(GROUP as usize)) {
        groups.push(text.len() as u32);
        for r in runs {
            text.push(
                u8::try_from(r.len() - 1).map_err(|_| format!("a station of {} B", r.len()))?,
            );
        }
        for (s, r) in st.iter().zip(runs) {
            text.extend_from_slice(&s.id);
            text.extend_from_slice(r);
        }
    }
    let groups = bytes(&groups);
    h.groups_at = part(&groups);
    h.text_at = part(&text);
    h.text_len = text.len() as u32;
    let (words, blocks) = index(&st);
    h.words_at = part(&words);
    h.words_len = words.len() as u32;
    h.blocks_at = part(&blocks);
    h.blocks = (blocks.len() / 20) as u32;
    let lists: Vec<u8> = lists
        .iter()
        .flat_map(|n| [*n as u8, (n >> 8) as u8, (n >> 16) as u8])
        .collect();
    h.lists_at = part(&lists);
    f[..HEAD].copy_from_slice(&h.write());
    let sizes = Sizes {
        stations: st.len(),
        groups: groups.len(),
        text: text.len(),
        words: words.len(),
        blocks: blocks.len(),
        lists: lists.len(),
        all: f.len(),
    };
    Ok((f, sizes))
}

/// The station `r` holds, if the X51v plays it: its line's fields as
/// [`dir::line`] makes them.
fn station(r: &Reader) -> Option<Station> {
    let mut b = [0u8; dir::LINE_MAX];
    let (n, g) = dir::line(r, Kind::Popular, &mut b)?;
    let line = b[..n - 1].to_vec();
    let tag = &line[g.0..g.1];
    let f: Vec<&[u8]> = line.split(|&c| c == b'\t').collect();
    let country = match tag {
        b"" => f[3],
        _ => f[3][tag.len()..].strip_prefix(b", ").unwrap_or(b""),
    };
    let hex: Vec<u8> = f[6]
        .strip_prefix(b"radio:")?
        .iter()
        .copied()
        .filter(|&c| c != b'-')
        .collect();
    let id = u128::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?;
    let mut words = Vec::new();
    let mut add = |w: &[u8]| {
        let mut k = [0u8; LETTERS];
        let n = w.len().min(LETTERS);
        k[..n].copy_from_slice(&w[..n]);
        if !words.contains(&k) {
            words.push(k);
        }
    };
    dir::words_of(r.get(dir::NAME), &mut add);
    let tags = || {
        r.get(dir::TAGS)
            .split(|&c| c == b',')
            .map(<[u8]>::trim_ascii)
    };
    for t in tags().take(3) {
        dir::words_of(t, &mut add);
    }
    dir::words_of(country, &mut add);
    Some(Station {
        votes: r.count(dir::VOTES),
        text: [f[1], f[2], tag, country, f[4], f[5]].join(&b'\t'),
        id: id.to_be_bytes(),
        words,
        genres: (0..GENRES.len())
            .filter(|&k| tags().any(|t| t == GENRES[k].1.as_bytes()))
            .fold(0, |a, k| a | 1 << k),
        country: country.to_vec(),
    })
}

/// The table of common pieces, how many codes there are of each length, and
/// every text's run of codes.
#[allow(clippy::type_complexity)]
fn squeeze(texts: &[&[u8]]) -> Result<([u32; PIECES], [u16; CODE_MAX + 1], Vec<Vec<u8>>), String> {
    const END: u32 = b'\n' as u32;
    let mut s: Vec<u32> = Vec::new();
    for t in texts {
        s.extend(t.iter().map(|&b| u32::from(b)));
        s.push(END);
    }
    // the commonest pair made one piece, over and over (up to 200 pairs
    // that share nothing at a time)
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    let mut len = vec![1usize; 256];
    // (a count for every pair there can be, 256 MB of this PC's: a hash map
    // took most of an hour in a debug build)
    let mut count = vec![0u32; PIECES * PIECES];
    while len.len() < PIECES {
        let mut met = Vec::new();
        for w in s.windows(2) {
            if w[0] != END && w[1] != END {
                let c = &mut count[w[0] as usize * PIECES + w[1] as usize];
                if *c == 0 {
                    met.push((w[0], w[1]));
                }
                *c += 1;
            }
        }
        let mut v = Vec::new();
        for p in met {
            let n = std::mem::take(&mut count[p.0 as usize * PIECES + p.1 as usize]);
            if n > 1 && len[p.0 as usize] + len[p.1 as usize] <= PIECE_MAX {
                v.push((p, n));
            }
        }
        v.sort_by_key(|x| (Reverse(x.1), x.0));
        let Some(top) = v.first().map(|p| p.1) else {
            break;
        };
        let (mut used, mut new) = (HashSet::new(), HashMap::new());
        for (p, n) in v {
            if len.len() >= PIECES || n < top * 7 / 10 || new.len() > 200 {
                break;
            }
            if used.contains(&p.0) || used.contains(&p.1) {
                continue;
            }
            used.extend([p.0, p.1]);
            new.insert(p, len.len() as u32);
            len.push(len[p.0 as usize] + len[p.1 as usize]);
            pairs.push(p);
        }
        let mut begins = [false; PIECES];
        for p in new.keys() {
            begins[p.0 as usize] = true;
        }
        let mut o = Vec::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            let next = s.get(i + 1).filter(|_| begins[s[i] as usize]);
            match next.and_then(|b| new.get(&(s[i], *b))) {
                Some(&k) => {
                    o.push(k);
                    i += 2;
                }
                None => {
                    o.push(s[i]);
                    i += 1;
                }
            }
        }
        s = o;
    }
    let mut uses = vec![0u64; len.len()];
    for &x in &s {
        uses[x as usize] += 1;
    }
    let bits = lengths(&uses)?;
    // the pieces given their places again, the shortest codes first (those
    // with none, only parts of others, last)
    let mut order: Vec<usize> = (0..len.len()).collect();
    order.sort_by_key(|&k| (bits[k] == 0, bits[k], k));
    let mut place = vec![0u32; len.len()];
    let mut codes = [0u16; CODE_MAX + 1];
    let mut code = vec![0u32; len.len()];
    let (mut next, mut last) = (0u32, 0);
    let mut table = [BYTE; PIECES];
    for (at, &k) in order.iter().enumerate() {
        place[k] = at as u32;
        if bits[k] > 0 {
            next <<= bits[k] - last;
            last = bits[k];
            code[k] = next;
            next += 1;
            codes[bits[k]] += 1;
        }
    }
    for (k, &at) in place.iter().enumerate() {
        table[at as usize] = match k.checked_sub(256) {
            None => BYTE | k as u32,
            Some(p) => place[pairs[p].1 as usize] << 16 | place[pairs[p].0 as usize],
        };
    }
    let runs = s
        .split_inclusive(|&x| x == END)
        .map(|t| {
            let (mut out, mut have, mut n) = (Vec::new(), 0u64, 0);
            for &x in t {
                have = have << bits[x as usize] | u64::from(code[x as usize]);
                n += bits[x as usize];
                while n >= 8 {
                    n -= 8;
                    out.push((have >> n) as u8);
                }
            }
            if n > 0 {
                out.push((have << (8 - n)) as u8);
            }
            out
        })
        .collect();
    Ok((table, codes, runs))
}

/// Each piece's code's bits (Huffman), none for one never used.
fn lengths(uses: &[u64]) -> Result<Vec<usize>, String> {
    let mut h: BinaryHeap<_> = (0..uses.len())
        .filter(|&k| uses[k] > 0)
        .map(|k| Reverse((uses[k], k)))
        .collect();
    let mut up = vec![0usize; uses.len()];
    while let (Some(Reverse(a)), Some(Reverse(b))) = (h.pop(), h.peek().copied()) {
        h.pop();
        let k = up.len();
        up.push(0);
        (up[a.1], up[b.1]) = (k, k);
        h.push(Reverse((a.0 + b.0, k)));
    }
    let root = up.len() - 1;
    let out: Vec<usize> = (0..uses.len())
        .map(|k| {
            let (mut k, mut n) = (if uses[k] > 0 { k } else { root }, 0);
            while k != root {
                k = up[k];
                n += 1;
            }
            n
        })
        .collect();
    match out.iter().max() {
        Some(&m) if m <= CODE_MAX => Ok(out),
        m => Err(format!("a code of {m:?} bits")),
    }
}

/// The words and their blocks' index.
fn index(st: &[Station]) -> (Vec<u8>, Vec<u8>) {
    let mut of = BTreeMap::<[u8; LETTERS], Vec<u32>>::new();
    for (n, s) in (0u32..).zip(st) {
        for w in &s.words {
            of.entry(*w).or_default().push(n);
        }
    }
    let (mut out, mut blocks) = (Vec::<u8>::new(), Vec::new());
    let (mut last, mut from) = ([0u8; LETTERS], None);
    for (w, at) in &of {
        let mut kept = last
            .iter()
            .zip(w)
            .take_while(|(a, b)| a == b && **a != 0)
            .count();
        if from.is_none_or(|f| out.len() - f > BLOCK) {
            from = Some(out.len());
            kept = 0;
            blocks.extend_from_slice(w);
            blocks.push(0);
            blocks.extend((out.len() as u32).to_le_bytes());
        }
        let len = w.iter().position(|&c| c == 0).unwrap_or(LETTERS);
        out.push((kept << 4 | (len - kept)) as u8);
        out.extend_from_slice(&w[kept..len]);
        last = *w;
        let mut n = at.len();
        while n > 127 {
            out.push(n as u8 | 128);
            n >>= 7;
        }
        out.push(n as u8);
        let k = rice(st.len() as u32, at.len() as u32);
        let (mut byte, mut bits) = (0u8, 0);
        let mut bit = |b: u32, out: &mut Vec<u8>| {
            byte = byte << 1 | b as u8;
            bits += 1;
            if bits == 8 {
                out.push(byte);
                (byte, bits) = (0, 0);
            }
            bits
        };
        let (mut before, mut left) = (u32::MAX, 0);
        for &n in at {
            let gap = n.wrapping_sub(before) - 1;
            before = n;
            for _ in 0..gap >> k {
                bit(1, &mut out);
            }
            left = bit(0, &mut out);
            for b in (0..k).rev() {
                left = bit(gap >> b & 1, &mut out);
            }
        }
        while left != 0 {
            left = bit(0, &mut out);
        }
    }
    (out, blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_player::radiodir::List;
    use rp_player::radiorom::{BUF, Kept, MAP, Room, TEXT_MAX, spelled};

    fn reader(
        f: &[u8],
        reads: &std::cell::Cell<(u32, usize)>,
    ) -> impl FnMut(u32, &mut [u8]) -> usize {
        move |at, out| {
            let from = f.get(at as usize..).unwrap_or(&[]);
            let n = out.len().min(from.len());
            out[..n].copy_from_slice(&from[..n]);
            let (r, b) = reads.get();
            reads.set((r + 1, b + n));
            n
        }
    }

    /// Every station of `body` against the file: its line in every list's
    /// form, and each word of `asked` against a plain look at every station.
    fn holds(body: &[u8], asked: &[&str]) {
        let t = std::time::Instant::now();
        let (f, sizes) = pack(20_000, body).unwrap();
        println!("{sizes:?}, packed in {:?}", t.elapsed());
        let reads = std::cell::Cell::new((0, 0));
        let mut read = reader(&f, &reads);
        let h = Head::read(&f).unwrap();
        assert_eq!(Head::read(&h.write()), Some(h));
        let mut table = Box::new([0u32; PIECES]);
        assert!(h.table(&mut table, &mut read));
        let (mut hits, mut word, mut buf) = ([0; MAP], [0; MAP], [0; BUF]);
        let mut room = Room {
            hits: &mut hits,
            word: &mut word,
            buf: &mut buf,
            kept: Kept::new(),
        };
        // what the X51v makes of the directory's own answer
        let mut st: Vec<(u32, Vec<u8>, Vec<u8>)> = Vec::new();
        let mut words = Vec::new();
        let mut r = Reader::new();
        r.feed(body, &mut |r| {
            let mut b = [0u8; dir::LINE_MAX];
            let mut form = |k| dir::line(r, k, &mut b).map(|(n, _)| b[..n].to_vec());
            if let Some(a) = form(Kind::Popular)
                && let Some(p) = form(Kind::Place(b"Here"))
                && let Some(s) = station(r)
            {
                words.push((s.votes, s.words));
                st.push((r.count(dir::VOTES), a, p));
            }
        });
        st.sort_by_key(|s| Reverse(s.0));
        words.sort_by_key(|s| Reverse(s.0));
        assert_eq!(st.len(), h.total as usize);
        let mut b = [0u8; dir::LINE_MAX];
        for (n, s) in (0u32..).zip(&st) {
            let (l, g) = h
                .line(&table, n, Kind::Popular, &mut room, &mut read, &mut b)
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&b[..l]),
                String::from_utf8_lossy(&s.1)
            );
            assert_eq!(b[g.0 - 1], b'\t');
            let (l, _) = h
                .line(
                    &table,
                    n,
                    Kind::Place(b"Here"),
                    &mut room,
                    &mut read,
                    &mut b,
                )
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&b[..l]),
                String::from_utf8_lossy(&s.2)
            );
        }
        assert!(
            h.text(&table, h.total, &mut room, &mut read, &mut [0; TEXT_MAX])
                .is_none()
        );
        for list in [List::Popular, List::Genres, List::Places] {
            for k in 0..h.count(list) {
                assert!(h.listed(list, k, &mut [(0, 0)], &mut read));
            }
            assert!(!h.listed(list, h.count(list), &mut [(0, 0)], &mut read));
        }
        for q in asked {
            let mut ws: Vec<Vec<u8>> = Vec::new();
            dir::words_of(q.as_bytes(), &mut |w| {
                ws.push(w[..w.len().min(LETTERS)].to_vec())
            });
            let want: Vec<u32> = (0u32..)
                .zip(&words)
                .filter(|(_, s)| ws.iter().all(|w| s.1.iter().any(|k| k.starts_with(w))))
                .map(|s| s.0)
                .collect();
            reads.set((0, 0));
            let n = h.search(q.as_bytes(), &mut room, &mut read).unwrap();
            let (r, bytes) = reads.get();
            println!("{q:?}: {n} found, {r} reads, {bytes} bytes");
            assert_eq!(n as usize, want.len());
            assert!(room.found(0).eq(want.iter().copied()));
            for from in [1, 31, 50, 5_000] {
                assert!(
                    room.found(from)
                        .eq(want.iter().copied().skip(from as usize))
                );
            }
        }
        assert_eq!(h.search(b" - ", &mut room, &mut read), None);
        // the pages, as Music asks for them
        let mut out = vec![0u8; 32 * 1024];
        for (list, q) in [
            (List::Popular, "r=popular"),
            (List::Genres, "r=genres&at=Jazz"),
            (List::Places, "r=places&from=30"),
        ] {
            reads.set((0, 0));
            let n = h
                .page(&table, list, q.as_bytes(), &mut room, &mut read, &mut out)
                .unwrap();
            let t = String::from_utf8_lossy(&out[..n]).into_owned();
            let from: u32 = t.split('\t').nth(2).unwrap().parse().unwrap();
            let rows: Vec<&str> = t.lines().filter(|l| l.starts_with("Z\t")).collect();
            println!(
                "{q}: {} rows, {:?} reads and bytes",
                rows.len(),
                reads.get()
            );
            assert_eq!(rows.len(), (h.count(list) - from).min(50) as usize);
            for (k, row) in (from..).zip(&rows) {
                let mut one = [(0, 0)];
                assert!(h.listed(list, k, &mut one, &mut read));
                let [(n, _)] = one;
                let id = |l: &str| l.split('\t').nth(6).unwrap().to_string();
                let own = String::from_utf8_lossy(&st[n as usize].1).into_owned();
                assert_eq!(id(row), id(own.trim_end()));
            }
            assert_eq!(t.contains("\nG\t"), !matches!(list, List::Popular), "{t}");
        }
        let n = h.search(b"radio", &mut room, &mut read).unwrap();
        reads.set((0, 0));
        let k = h.found_page(
            &table,
            (&mut room, n),
            (b"radio", b"r=find&from=50"),
            &mut read,
            &mut out,
        );
        println!("a search's second page: {:?} reads and bytes", reads.get());
        assert!(out[..k].starts_with(format!("T\t{n}\t50\t").as_bytes()));
    }

    /// A list made up here: names that share words, ids, tags and countries.
    #[test]
    fn a_packed_list_gives_back_every_station_and_finds_by_every_word() {
        let (tag, land) = (
            ["jazz", "hip hop,rap", "", "news,talk"],
            ["France", "", "Germany"],
        );
        let all: Vec<String> = (0..700u32)
            .map(|n| {
                format!(
                    r#"{{"stationuuid":"{}","name":"Radio {} n{n} caf\u00e9","url_resolved":"http://s{}.example.org:80{:02}/live/{n}","tags":"{}","country":"{}","codec":"MP3","bitrate":{},"votes":{}}}"#,
                    String::from_utf8_lossy(&spelled(
                        &u128::from(n)
                            .wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835)
                            .to_be_bytes()
                    )),
                    ["Internationale", "International", "Smooth", "BBC"][n as usize % 4],
                    n % 9,
                    n % 37,
                    tag[n as usize % 4],
                    land[n as usize % 3],
                    n % 3 * 64,
                    n * 7919 % 7001,
                )
            })
            .collect();
        holds(
            format!("[{}]", all.join(",")).as_bytes(),
            &[
                "radio",
                "ra",
                "international",
                "internationale",
                "bbc france",
                "café",
                "n69",
                "nothing",
                "smooth hop rap",
            ],
        );
    }

    /// A damaged file is refused or gives wrong words, never a crash.
    #[test]
    fn a_damaged_file_never_panics() {
        let one = |n: u32| {
            format!(
                r#"{{"stationuuid":"{n:032x}","name":"One {n}","url_resolved":"http://a.example/{n}","tags":"pop","country":"Italy","codec":"MP3","votes":{n}}}"#
            )
        };
        let body = format!("[{}]", (1..90).map(one).collect::<Vec<_>>().join(","));
        let (good, _) = pack(1, body.as_bytes()).unwrap();
        let mut x = 0x1234_5678u32;
        for _ in 0..4_000 {
            let mut f = good.clone();
            for _ in 0..4 {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (x >> 8) as usize % f.len();
                f[at] = x as u8;
            }
            let reads = std::cell::Cell::new((0, 0));
            let mut read = reader(&f, &reads);
            let Some(h) = Head::read(&f) else { continue };
            let mut table = Box::new([0u32; PIECES]);
            h.table(&mut table, &mut read);
            let mut b = [0u8; dir::LINE_MAX];
            let mut room = Room {
                hits: &mut [0; MAP],
                word: &mut [0; MAP],
                buf: &mut [0; BUF],
                kept: Kept::new(),
            };
            for n in [0, 40, 88] {
                h.line(&table, n, Kind::Popular, &mut room, &mut read, &mut b);
                h.listed(List::Genres, n, &mut [(0, 0); 3], &mut read);
            }
            let n = h.search(b"one it", &mut room, &mut read);
            let mut out = [0; 32 * 1024];
            for q in [&b"r=genres"[..], b"r=places&from=3", b"r=popular&from=60"] {
                let list = dir::list_of(q).unwrap();
                let _ = h.page(&table, list, q, &mut room, &mut read, &mut out);
            }
            if let Some(n) = n {
                h.found_page(
                    &table,
                    (&mut room, n),
                    (b"one it", b""),
                    &mut read,
                    &mut out,
                );
            }
        }
    }

    /// The real directory's answer (`RP_SEED_BODY=<its file> cargo test -p
    /// xtask radiorom -- --ignored --nocapture`).
    #[test]
    #[ignore = "needs the directory's answer"]
    fn the_real_directory_packed() {
        let body = std::fs::read(std::env::var("RP_SEED_BODY").unwrap()).unwrap();
        holds(
            &body,
            &[
                "radio",
                "ra",
                "fm",
                "jazz",
                "bbc radio",
                "kexp",
                "classical",
                "smooth jazz",
                "sm",
                "de",
            ],
        );
    }
}
