//! What a calendar or address-book server answers (WebDAV's `multistatus`,
//! RFC 4918, 4791, 6352, 6578), read as it arrives (R247). Google, iCloud,
//! Fastmail and Nextcloud all speak it.
//!
//! Iterate, don't imitate (rule 0): a sync client reads the whole answer
//! into an XML tree (libxml2, XmlPullParser and an object per item), so a
//! thousand events are a megabyte in memory before the first is looked at.
//! Ours holds one item at a time in a buffer the caller lends, hands it on
//! and forgets it: an answer of any length costs the same few KB.
//!
//! Every answer is hostile input (security.md): bounded, never trusted for
//! a length, and never a panic; an item longer than the buffer is counted
//! and left out.

use crate::net::Short;

/// The element `name` (its prefix whatever the server calls it) first met
/// in `x`: what it holds, where it starts and where it is over. `None`:
/// not there, or not all of it yet.
fn elem<'a>(x: &'a [u8], name: &[u8]) -> Option<(&'a [u8], usize, usize)> {
    let mut at = 0;
    while let Some(t) = tag_from(x, at) {
        if !t.close && t.name == name {
            if t.empty {
                return Some((&[], t.from, t.after));
            }
            let (inside, mut deep, mut k) = (t.after, 1u32, t.after);
            while let Some(u) = tag_from(x, k) {
                if u.name == name && !u.empty {
                    deep = if u.close { deep - 1 } else { deep + 1 };
                    if deep == 0 {
                        return Some((&x[inside..u.from], t.from, u.after));
                    }
                }
                k = u.after;
            }
            return None;
        }
        at = t.after;
    }
    None
}

struct Tag<'a> {
    name: &'a [u8],
    close: bool,
    empty: bool,
    from: usize,
    after: usize,
}

fn find(x: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    let rest = x.get(from..)?;
    rest.windows(what.len())
        .position(|w| w == what)
        .map(|p| from + p)
}

/// The next whole tag of `x` from `at` (comments, CDATA and `<?...?>`
/// passed over).
fn tag_from(x: &[u8], mut at: usize) -> Option<Tag<'_>> {
    loop {
        let from = at + x.get(at..)?.iter().position(|&c| c == b'<')?;
        let rest = &x[from..];
        let over = |end: &[u8]| find(x, from, end).map(|p| p + end.len());
        if rest.starts_with(b"<![CDATA[") {
            at = over(b"]]>")?;
            continue;
        }
        if rest.starts_with(b"<!--") {
            at = over(b"-->")?;
            continue;
        }
        // Its end, past any quoted value.
        let mut quote = 0u8;
        let end = from
            + rest.iter().position(|&c| {
                if quote != 0 {
                    if c == quote {
                        quote = 0;
                    }
                    false
                } else {
                    if c == b'"' || c == b'\'' {
                        quote = c;
                    }
                    c == b'>'
                }
            })?;
        if matches!(rest.get(1), Some(b'?' | b'!')) {
            at = end + 1;
            continue;
        }
        let close = rest.get(1) == Some(&b'/');
        let body = &x[from + 1 + usize::from(close)..end];
        let n = body
            .iter()
            .position(|&c| c.is_ascii_whitespace() || c == b'/')
            .unwrap_or(body.len());
        let name = &body[..n];
        let name = name
            .iter()
            .position(|&c| c == b':')
            .map_or(name, |k| &name[k + 1..]);
        return Some(Tag {
            name,
            close,
            empty: !close && body.last() == Some(&b'/'),
            from,
            after: end + 1,
        });
    }
}

/// `raw` (what an element holds) as its text into `out`, the entities and
/// CDATA undone: its length. `None` when `out` is too short.
pub fn text(raw: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut n = 0;
    let mut put = |s: &[u8]| -> Option<()> {
        out.get_mut(n..n + s.len())?.copy_from_slice(s);
        n += s.len();
        Some(())
    };
    let mut k = 0;
    while let Some(&c) = raw.get(k) {
        let rest = &raw[k..];
        if let Some(inside) = rest.strip_prefix(b"<![CDATA[") {
            let end = find(inside, 0, b"]]>").unwrap_or(inside.len());
            put(&inside[..end])?;
            k += 9 + end + 3;
            continue;
        }
        if c == b'&'
            && let Some(end) = rest.iter().take(12).position(|&c| c == b';')
        {
            let name = &rest[1..end];
            let known: Option<char> = match name {
                b"lt" => Some('<'),
                b"gt" => Some('>'),
                b"amp" => Some('&'),
                b"quot" => Some('"'),
                b"apos" => Some('\''),
                [b'#', b'x' | b'X', hex @ ..] => core::str::from_utf8(hex)
                    .ok()
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .and_then(char::from_u32),
                [b'#', dec @ ..] => core::str::from_utf8(dec)
                    .ok()
                    .and_then(|d| d.parse().ok())
                    .and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = known {
                let mut b = [0u8; 4];
                put(ch.encode_utf8(&mut b).as_bytes())?;
                k += end + 1;
                continue;
            }
        }
        put(&[c])?;
        k += 1;
    }
    Some(n)
}

/// `s` for an element's text, its markup escaped.
pub fn escaped(s: &[u8], out: &mut dyn FnMut(&[u8])) {
    for c in s {
        match c {
            b'<' => out(b"&lt;"),
            b'>' => out(b"&gt;"),
            b'&' => out(b"&amp;"),
            c => out(core::slice::from_ref(c)),
        }
    }
}

/// One item of an answer.
#[derive(Clone, Copy)]
pub struct Item<'a> {
    raw: &'a [u8],
}

impl<'a> Item<'a> {
    /// What the property `name` holds, as it came (empty: absent, or
    /// holding nothing).
    #[must_use]
    pub fn raw(&self, name: &[u8]) -> &'a [u8] {
        elem(self.raw, name).map_or(&[], |e| e.0)
    }

    /// Whether there is an element `name` inside `within`.
    #[must_use]
    pub fn has(&self, within: &[u8], name: &[u8]) -> bool {
        elem(self.raw(within), name).is_some()
    }

    /// The property `name`'s text, cut to `N` bytes, blanks round it off.
    #[must_use]
    pub fn text<const N: usize>(&self, name: &[u8]) -> Short<N> {
        short(self.raw(name))
    }

    /// The link inside the property `name`.
    #[must_use]
    pub fn link<const N: usize>(&self, name: &[u8]) -> Short<N> {
        short(elem(self.raw(name), b"href").map_or(&[], |e| e.0))
    }

    /// Its own answer when it has one apart from its properties' (404: the
    /// item is gone; 507: there is more to ask for); 0 without.
    #[must_use]
    pub fn status(&self) -> u16 {
        if elem(self.raw, b"propstat").is_some() {
            return 0;
        }
        let s = self.raw(b"status");
        s.iter()
            .position(|&c| c == b' ')
            .and_then(|k| s.get(k + 1..k + 4))
            .and_then(|d| core::str::from_utf8(d).ok())
            .and_then(|d| d.parse().ok())
            .unwrap_or(0)
    }
}

fn short<const N: usize>(raw: &[u8]) -> Short<N> {
    let mut out = Short::new();
    let mut b = [0u8; 512];
    if let Some(n) = text(raw.trim_ascii(), &mut b) {
        out.push(b[..n].trim_ascii());
    }
    out
}

/// An answer being read.
pub struct Answers<'b> {
    buf: &'b mut [u8],
    n: usize,
    /// An item too long for the buffer is passing by.
    passing: bool,
    /// Items left out for their length.
    pub left_out: u32,
    /// The collection's new sync token, when the answer ends with one.
    pub token: Short<200>,
}

impl<'b> Answers<'b> {
    /// An answer to be read through `buf` (its longest item).
    #[must_use]
    pub const fn new(buf: &'b mut [u8]) -> Self {
        Self {
            buf,
            n: 0,
            passing: false,
            left_out: 0,
            token: Short::new(),
        }
    }

    /// The next answer begins.
    pub const fn start(&mut self) {
        self.n = 0;
        self.passing = false;
        self.left_out = 0;
        self.token.clear();
    }

    /// The answer's next bytes, however they were cut up; each item they
    /// complete is handed to `take`.
    pub fn feed(&mut self, mut bytes: &[u8], take: &mut dyn FnMut(Item<'_>)) {
        while !bytes.is_empty() {
            let k = bytes.len().min(self.buf.len() - self.n);
            self.buf[self.n..self.n + k].copy_from_slice(&bytes[..k]);
            self.n += k;
            bytes = &bytes[k..];
            self.items(take);
            if self.n == self.buf.len() {
                // An item longer than the buffer: let go to its end.
                if !self.passing {
                    self.passing = true;
                    self.left_out += 1;
                }
                // (a tag cut in two is kept)
                self.drop_to(self.n.saturating_sub(64).max(1));
            }
        }
    }

    fn drop_to(&mut self, k: usize) {
        self.buf.copy_within(k..self.n, 0);
        self.n -= k;
    }

    fn items(&mut self, take: &mut dyn FnMut(Item<'_>)) {
        if self.passing {
            let mut at = 0;
            loop {
                let Some(t) = tag_from(&self.buf[..self.n], at) else {
                    return;
                };
                at = t.after;
                if t.close && t.name == b"response" {
                    break;
                }
            }
            self.passing = false;
            self.drop_to(at);
        }
        let mut done = 0;
        while let Some((raw, from, after)) = elem(&self.buf[done..self.n], b"response") {
            if let Some(t) = elem(&self.buf[done..done + from], b"sync-token") {
                self.token = short(t.0);
            }
            take(Item { raw });
            done += after;
        }
        if done > 0 {
            self.drop_to(done);
        }
    }

    /// The answer is over.
    pub fn end(&mut self) {
        if let Some(t) = elem(&self.buf[..self.n], b"sync-token") {
            self.token = short(t.0);
        }
        self.n = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::{String, ToString};
    use std::vec::Vec;

    const ANSWER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:cal="urn:ietf:params:xml:ns:caldav">
<!-- <D:response>not one</D:response> -->
<D:response><D:href>/c/a%40b/events/one.ics</D:href><D:propstat><D:status>HTTP/1.1 200 OK</D:status>
<D:prop><D:getetag>"63 &amp; 1"</D:getetag><cal:calendar-data a="x>y">BEGIN:VCALENDAR&#13;
SUMMARY:Fish &amp; chips &#x20AC;5</cal:calendar-data></D:prop></D:propstat></D:response>
<D:response><D:href>/c/a%40b/events/two.ics</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response>
<D:response><D:href>/c/a%40b/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/><cal:calendar/></D:resourcetype>
<cal:calendar-data><![CDATA[SUMMARY:a <b> </D:response>]]></cal:calendar-data></D:prop></D:propstat></D:response>
<D:sync-token>https://x/sync/7</D:sync-token></D:multistatus>"#;

    /// Its link, status, version and file.
    type Read = (String, u16, String, String);

    fn read(pieces: usize, room: usize) -> (Vec<Read>, u32, String) {
        let mut buf = std::vec![0; room];
        let mut a = Answers::new(&mut buf);
        let mut got = Vec::new();
        for p in ANSWER.as_bytes().chunks(pieces) {
            a.feed(p, &mut |i| {
                let mut b = [0; 600];
                let n = text(i.raw(b"calendar-data"), &mut b).unwrap();
                let s = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap();
                got.push((
                    s(i.text::<200>(b"href").get()),
                    i.status(),
                    s(i.text::<40>(b"getetag").get()),
                    s(&b[..n]),
                ));
                let last = got.last().unwrap().0.ends_with("/c/a%40b/");
                assert_eq!(i.has(b"resourcetype", b"calendar"), last);
            });
        }
        a.end();
        let token = String::from_utf8(a.token.get().to_vec()).unwrap();
        (got, a.left_out, token)
    }

    #[test]
    fn an_answer_reads_the_same_in_pieces_of_any_length() {
        let whole = read(9999, 4096);
        assert_eq!(whole.0.len(), 3);
        assert_eq!(whole.0[0].0, "/c/a%40b/events/one.ics");
        assert_eq!(whole.0[0].2, "\"63 & 1\"");
        assert!(whole.0[0].3.ends_with("\r\nSUMMARY:Fish & chips €5"));
        assert_eq!(whole.0[1].1, 404);
        assert_eq!(whole.0[2].3, "SUMMARY:a <b> </D:response>");
        assert_eq!(whole.2, "https://x/sync/7");
        for pieces in [1, 2, 7, 64, 333] {
            assert_eq!(read(pieces, 4096), whole);
        }
        // The first item is longer than this room: counted, the rest read.
        let (got, left_out, token) = read(50, 330);
        assert_eq!((left_out, token), (1, whole.2.to_string()));
        assert_eq!(got, whole.0[1..]);
    }

    #[test]
    fn a_broken_answer_never_panics() {
        let mut x = 7u32;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for _ in 0..3000 {
            let mut b = ANSWER.as_bytes().to_vec();
            for _ in 0..next() % 6 {
                let at = next() as usize % b.len();
                b[at] = b"<>&;/\"]!x\0"[next() as usize % 10];
            }
            b.truncate(next() as usize % (b.len() + 1));
            let mut room = [0; 700];
            let mut a = Answers::new(&mut room);
            for p in b.chunks(1 + next() as usize % 200) {
                a.feed(p, &mut |i| {
                    let _ = (i.status(), i.text::<9>(b"href"), i.link::<9>(b"prop"));
                    let _ = text(i.raw(b"calendar-data"), &mut [0; 40]);
                });
            }
            a.end();
        }
    }
}
