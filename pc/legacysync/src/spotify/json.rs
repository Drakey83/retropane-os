//! JSON as Spotify's Web API answers it, read whole on the PC.
//!
//! Every length and depth comes from the network, so nesting is bounded
//! and nothing here can panic; the size is bounded by the caller
//! ([`super::http`] reads at most 4 MiB).

/// A value. An object keeps its order; the few fields asked are found by a
/// walk.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    /// `null`, and `true` or `false`.
    Null,
    /// See [`Self::Null`].
    Bool(bool),
    /// Any number.
    Num(f64),
    /// A string, its escapes undone.
    Str(String),
    /// An array.
    List(Vec<Json>),
    /// An object.
    Map(Vec<(String, Json)>),
}

/// The deepest nesting read (Spotify's is about 8).
const DEPTH: u8 = 32;

impl Json {
    /// The whole of `text` as one value.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut p = Reader {
            s: text.as_bytes(),
            at: 0,
        };
        let v = p.value(DEPTH)?;
        p.space();
        (p.at == p.s.len()).then_some(v)
    }

    /// Field `key` of an object.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Map(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The string, or "".
    #[must_use]
    pub fn str(&self) -> &str {
        if let Self::Str(s) = self { s } else { "" }
    }

    /// Field `key`'s string, or "".
    #[must_use]
    pub fn text(&self, key: &str) -> &str {
        self.get(key).map_or("", Self::str)
    }

    /// Field `key`'s number as a count (0 if it is none).
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn count(&self, key: &str) -> u32 {
        match self.get(key) {
            // (a float to an integer saturates)
            Some(Self::Num(n)) => *n as u32,
            _ => 0,
        }
    }

    /// Field `key`'s list (none: empty).
    #[must_use]
    pub fn list(&self, key: &str) -> &[Self] {
        match self.get(key) {
            Some(Self::List(l)) => l,
            _ => &[],
        }
    }
}

struct Reader<'a> {
    s: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while matches!(self.s.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn take(&mut self, b: u8) -> Option<()> {
        self.space();
        (self.s.get(self.at) == Some(&b)).then(|| self.at += 1)
    }

    fn word(&mut self, w: &str, v: Json) -> Option<Json> {
        self.s
            .get(self.at..)?
            .starts_with(w.as_bytes())
            .then(|| self.at += w.len())?;
        Some(v)
    }

    fn value(&mut self, deep: u8) -> Option<Json> {
        let deep = deep.checked_sub(1)?;
        self.space();
        match *self.s.get(self.at)? {
            b'n' => self.word("null", Json::Null),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'"' => self.string().map(Json::Str),
            b'[' => {
                self.at += 1;
                let mut l = Vec::new();
                if self.take(b']').is_some() {
                    return Some(Json::List(l));
                }
                loop {
                    l.push(self.value(deep)?);
                    if self.take(b',').is_none() {
                        self.take(b']')?;
                        return Some(Json::List(l));
                    }
                }
            }
            b'{' => {
                self.at += 1;
                let mut m = Vec::new();
                if self.take(b'}').is_some() {
                    return Some(Json::Map(m));
                }
                loop {
                    self.space();
                    let k = self.string()?;
                    self.take(b':')?;
                    m.push((k, self.value(deep)?));
                    if self.take(b',').is_none() {
                        self.take(b'}')?;
                        return Some(Json::Map(m));
                    }
                }
            }
            b'-' | b'0'..=b'9' => {
                let from = self.at;
                while matches!(
                    self.s.get(self.at),
                    Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                ) {
                    self.at += 1;
                }
                let n = std::str::from_utf8(&self.s[from..self.at]).ok()?;
                n.parse().ok().map(Json::Num)
            }
            _ => None,
        }
    }

    fn string(&mut self) -> Option<String> {
        self.take(b'"')?;
        let mut out = Vec::new();
        loop {
            let b = *self.s.get(self.at)?;
            self.at += 1;
            match b {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.s.get(self.at)?;
                    self.at += 1;
                    let c = match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => self.unicode()?,
                        b'"' | b'\\' | b'/' => char::from(e),
                        _ => return None,
                    };
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                _ => out.push(b),
            }
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        let h = std::str::from_utf8(self.s.get(self.at..self.at + 4)?).ok()?;
        let v = u32::from_str_radix(h, 16).ok()?;
        self.at += 4;
        Some(v)
    }

    /// After `\u`: one unit, or a surrogate pair (half of one alone: the
    /// replacement character).
    fn unicode(&mut self) -> Option<char> {
        let a = self.hex4()?;
        if (0xD800..0xDC00).contains(&a) && self.s.get(self.at..self.at + 2) == Some(b"\\u") {
            let back = self.at;
            self.at += 2;
            let b = self.hex4()?;
            if (0xDC00..0xE000).contains(&b) {
                return char::from_u32(0x1_0000 + ((a - 0xD800) << 10) + (b - 0xDC00));
            }
            self.at = back;
        }
        Some(char::from_u32(a).unwrap_or('\u{FFFD}'))
    }
}
