//! JSON read where it lies and as it arrives (R247): Google's Tasks speak
//! nothing else.
//!
//! Iterate, don't imitate (rule 0): a client's JSON library builds a tree
//! of the whole answer, a hundred tasks at once. Ours keeps one item of
//! the answer's list at a time in a buffer the caller lends, as
//! [`crate::dav`] does, and reads its members in place.
//!
//! Every answer is hostile input (security.md): bounded, nothing trusted,
//! never a panic; an item longer than the buffer is counted and left out.

use crate::net::Short;

/// Where the value starting at `at` (past blanks) starts and ends.
fn value(b: &[u8], at: usize) -> Option<(usize, usize)> {
    let from = at + b.get(at..)?.iter().position(|c| !c.is_ascii_whitespace())?;
    let (mut deep, mut quoted, mut esc) = (0u32, false, false);
    for (k, &c) in b.iter().enumerate().skip(from) {
        if quoted {
            match c {
                _ if esc => esc = false,
                b'\\' => esc = true,
                b'"' => {
                    quoted = false;
                    if deep == 0 {
                        return Some((from, k + 1));
                    }
                }
                _ => {}
            }
            continue;
        }
        match c {
            b'"' => quoted = true,
            b'{' | b'[' => deep += 1,
            b'}' | b']' if deep == 0 => return (k > from).then_some((from, k)),
            b'}' | b']' => {
                deep -= 1;
                if deep == 0 {
                    return Some((from, k + 1));
                }
            }
            b',' if deep == 0 => return (k > from).then_some((from, k)),
            _ => {}
        }
    }
    None
}

/// The member `key` of the object `obj` as it is written (a text with its
/// quotes); `None`: it has none, or `obj` is no object.
#[must_use]
pub fn member<'a>(obj: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let mut at = obj.iter().position(|c| !c.is_ascii_whitespace())?;
    if obj[at] != b'{' {
        return None;
    }
    at += 1;
    loop {
        let (a, b) = value(obj, at)?;
        let name = obj[a..b].strip_prefix(b"\"")?.strip_suffix(b"\"")?;
        let colon = b + obj[b..].iter().position(|c| !c.is_ascii_whitespace())?;
        if obj[colon] != b':' {
            return None;
        }
        let (a, b) = value(obj, colon + 1)?;
        if name == key {
            return Some(obj[a..b].trim_ascii_end());
        }
        let next = b + obj[b..].iter().position(|c| !c.is_ascii_whitespace())?;
        if obj[next] != b',' {
            return None;
        }
        at = next + 1;
    }
}

/// The text `raw` (with its quotes) into `out`, whole characters only:
/// its length, cut to the room. 0 for anything that is no text.
pub fn text(raw: &[u8], out: &mut [u8]) -> usize {
    let Some(s) = raw.strip_prefix(b"\"").and_then(|s| s.strip_suffix(b"\"")) else {
        return 0;
    };
    let hex = |k: usize| -> Option<u32> {
        let h = s.get(k..k + 4)?;
        h.iter()
            .try_fold(0, |n, &c| Some(n << 4 | char::from(c).to_digit(16)?))
    };
    let (mut n, mut k) = (0, 0);
    while let Some(&c) = s.get(k) {
        let mut b = [0u8; 4];
        let one: &[u8] = if c != b'\\' {
            // A whole character, or a stray byte as it is.
            let l = match c {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xF7 => 4,
                _ => 1,
            };
            let one = &s[k..(k + l).min(s.len())];
            k += one.len();
            one
        } else {
            let e = s.get(k + 1).copied().unwrap_or(b'\\');
            k += 2;
            let ch = match e {
                b'n' => '\n',
                b'r' => '\r',
                b't' => '\t',
                b'b' | b'f' => ' ',
                b'u' => {
                    let mut u = hex(k).unwrap_or(0xFFFD);
                    k += 4;
                    // (two halves of one character)
                    if (0xD800..0xDC00).contains(&u)
                        && s.get(k..k + 2) == Some(b"\\u")
                        && let Some(lo) = hex(k + 2)
                        && (0xDC00..0xE000).contains(&lo)
                    {
                        u = 0x10000 + ((u - 0xD800) << 10) + (lo - 0xDC00);
                        k += 6;
                    }
                    char::from_u32(u).unwrap_or('\u{FFFD}')
                }
                c => char::from(c),
            };
            ch.encode_utf8(&mut b).as_bytes()
        };
        let Some(o) = out.get_mut(n..n + one.len()) else {
            break;
        };
        o.copy_from_slice(one);
        n += one.len();
    }
    n
}

/// The member `key` of `obj` as a text of at most `N` bytes.
#[must_use]
pub fn short<const N: usize>(obj: &[u8], key: &[u8]) -> Short<N> {
    let mut b = [0u8; N];
    let n = member(obj, key).map_or(0, |raw| text(raw, &mut b));
    let mut out = Short::new();
    out.push(&b[..n]);
    out
}

/// `s` written as part of a text, without the quotes round it.
pub fn escaped(s: &[u8], out: &mut dyn FnMut(&[u8])) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for &c in s {
        match c {
            b'"' => out(b"\\\""),
            b'\\' => out(b"\\\\"),
            b'\n' => out(b"\\n"),
            0..0x20 => out(&[
                b'\\',
                b'u',
                b'0',
                b'0',
                HEX[usize::from(c >> 4)],
                HEX[usize::from(c & 15)],
            ]),
            c => out(&[c]),
        }
    }
}

/// An answer being read: a list's items one at a time, or one object.
pub struct Stream<'b> {
    buf: &'b mut [u8],
    n: usize,
    /// The depth an item lies at: 1 alone, 3 in a list's object.
    item: u32,
    deep: u32,
    quoted: bool,
    esc: bool,
    long: bool,
    /// What stands beside the list.
    pub top: Short<512>,
    /// Items left out for their length.
    pub left_out: u32,
}

impl<'b> Stream<'b> {
    /// An answer to be read through `buf` (its longest item).
    #[must_use]
    pub const fn new(buf: &'b mut [u8]) -> Self {
        Self {
            buf,
            n: 0,
            item: 1,
            deep: 0,
            quoted: false,
            esc: false,
            long: false,
            top: Short::new(),
            left_out: 0,
        }
    }

    /// The next answer begins: a list, or one object.
    pub const fn start(&mut self, list: bool) {
        self.n = 0;
        self.item = if list { 3 } else { 1 };
        self.deep = 0;
        self.quoted = false;
        self.esc = false;
        self.long = false;
        self.top.clear();
        self.left_out = 0;
    }

    /// The answer's next bytes, however they were cut; each item they
    /// complete is handed to `take`.
    pub fn feed(&mut self, bytes: &[u8], take: &mut dyn FnMut(&[u8])) {
        for &c in bytes {
            let was = self.deep;
            if self.quoted {
                match c {
                    _ if self.esc => self.esc = false,
                    b'\\' => self.esc = true,
                    b'"' => self.quoted = false,
                    _ => {}
                }
            } else {
                match c {
                    b'"' => self.quoted = true,
                    b'{' | b'[' => self.deep = self.deep.saturating_add(1),
                    b'}' | b']' => self.deep = self.deep.saturating_sub(1),
                    _ => {}
                }
            }
            let at = was.max(self.deep);
            if at >= self.item {
                if was < self.item {
                    (self.n, self.long) = (0, false);
                }
                match self.buf.get_mut(self.n) {
                    Some(b) => {
                        *b = c;
                        self.n += 1;
                    }
                    None => self.long = true,
                }
                if self.deep < self.item {
                    if self.long {
                        self.left_out += 1;
                    } else {
                        take(&self.buf[..self.n]);
                    }
                }
            } else if self.deep == 1 || was == 1 {
                self.top.push(&[c]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;
    use std::vec;
    use std::vec::Vec;

    const LIST: &str = r#"{ "nextPageToken" : "a\/b=", "items": [ {"id":"1","t":"q\"}]{","n":{"x":[1,2]}},
        {"id":"2","t":"\u00e9\ud83d\ude00\n"} ], "etag":"z" }"#;

    #[test]
    fn a_list_comes_an_item_at_a_time_however_it_is_cut() {
        for piece in 1..LIST.len() {
            let mut buf = vec![0; 60];
            let mut s = Stream::new(&mut buf);
            s.start(true);
            let mut got = Vec::new();
            for p in LIST.as_bytes().chunks(piece) {
                s.feed(p, &mut |i| {
                    let t: Short<20> = short(i, b"t");
                    let id: Short<4> = short(i, b"id");
                    got.push((id, String::from_utf8(t.get().to_vec()).unwrap()));
                });
            }
            assert_eq!(got.len(), 2);
            assert_eq!((got[0].0.get(), got[0].1.as_str()), (&b"1"[..], "q\"}]{"));
            assert_eq!(got[1].1, "é😀\n");
            let next: Short<20> = short(s.top.get(), b"nextPageToken");
            assert_eq!(next.get(), b"a/b=");
        }
    }

    #[test]
    fn long_items_are_left_out_and_junk_never_panics() {
        let mut buf = vec![0; 38];
        let mut s = Stream::new(&mut buf);
        s.start(true);
        let mut n = 0;
        s.feed(LIST.as_bytes(), &mut |_| n += 1);
        assert_eq!((n, s.left_out), (1, 1));
        for a in 0..LIST.len() {
            for t in [&LIST.as_bytes()[a..], &LIST.as_bytes()[..a]] {
                let _ = member(t, b"items");
                let mut o = [0; 9];
                let _ = text(t, &mut o);
                s.start(a % 2 == 0);
                s.feed(t, &mut |i| {
                    let _ = member(i, b"t");
                });
            }
        }
        let mut b = [0; 4];
        assert_eq!(text(b"\"ab\\u00e9\\u00e9\"", &mut b), 4);
        assert_eq!(text(b"\"\\ud800x\"", &mut b), 4);
        let mut q = Vec::new();
        escaped(b"a\"\\\n\x01", &mut |s| q.extend_from_slice(s));
        assert_eq!(q, b"a\\\"\\\\\\n\\u0001");
    }
}
