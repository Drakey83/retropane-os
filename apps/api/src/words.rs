//! Words as people type, find and file them (docs/design/accents.md,
//! step 2): one way for every app. Text is UTF-8; a letter is typed,
//! deleted and cut whole, and É, é and e are the same letter to a search
//! and beside each other in a sorted list.
//!
//! Rule 0. Windows Mobile typed UTF-16 units and compared by the locale's
//! sort tables (hundreds of KB); Unicode's own way decomposes both sides
//! with tables of its size. Of the letters our fonts draw, Latin's fold by a
//! byte each in a table, Greek's and Cyrillic's by where they stand
//! ([`small`], no table: R1019), on the fly, with nothing copied, and the
//! copies each app had of typing, Delete and "ignoring case" are this one.

use core::cmp::Ordering;
use core::ops::Range;

use rp_draw::char_at;

/// The plain small letter of U+00C0 to U+017F, a byte each: 0 none (a
/// sign), under 32 one of [`PAIRS`].
const PLAIN: &[u8; 192] = b"aaaaaa\x01ceeeeiiiidnooooo\x00ouuuuy\x04\x03\
        aaaaaa\x01ceeeeiiiidnooooo\x00ouuuuy\x04y\
        aaaaaaccccccccddddeeeeeeeeeegggg\
        gggghhhhiiiiiiiiii\x05\x05jjkkklllllll\
        lllnnnnnnnnnoooooo\x02\x02rrrrrrssssss\
        ssttttttuuuuuuuuuuuuwwyyyzzzzzzs";
/// The letters that are filed as two.
const PAIRS: [[u8; 2]; 5] = [*b"ae", *b"oe", *b"ss", *b"th", *b"ij"];

/// The plain small letters `c` is found and filed as (one or two), if it
/// is a letter of ours past ASCII.
fn plain(c: u32) -> Option<([u8; 2], usize)> {
    let p = match c {
        0xC0..=0x17F => PLAIN[c as usize - 0xC0],
        0x218 | 0x219 => b's',
        0x21A | 0x21B => b't',
        0x1E80..=0x1E85 => b'w',
        0x1E9E => 3,
        0x1EF2 | 0x1EF3 => b'y',
        _ => 0,
    };
    match p {
        0 => None,
        1..32 => Some((PAIRS[usize::from(p) - 1], 2)),
        _ => Some(([p, 0], 1)),
    }
}

/// The small letter a Greek or Cyrillic `c` is found and filed as, its
/// accent off (Ё and ё are е, Ά is α, ς is σ; й, ї and ў are letters of
/// their own); anything else itself.
const fn small(c: u32) -> u32 {
    match c {
        0x386 | 0x3AC => 0x3B1,
        0x388 | 0x3AD => 0x3B5,
        0x389 | 0x3AE => 0x3B7,
        0x38A | 0x390 | 0x3AA | 0x3AF | 0x3CA => 0x3B9,
        0x38C | 0x3CC => 0x3BF,
        0x38E | 0x3AB | 0x3B0 | 0x3CB | 0x3CD => 0x3C5,
        0x38F | 0x3CE => 0x3C9,
        0x3C2 => 0x3C3,
        0x400 | 0x401 | 0x450 | 0x451 => 0x435,
        0x40D | 0x45D => 0x438,
        0x391..=0x3A9 | 0x410..=0x42F => c + 0x20,
        0x402..=0x40F => c + 0x50,
        0x490 => 0x491,
        _ => c,
    }
}

/// `text` as it is searched and sorted, a byte at a time: small letters,
/// their accents off; what isn't a letter of ours as it is.
#[derive(Clone, Debug)]
pub struct Folded<'t> {
    text: &'t [u8],
    /// Bytes of `text` taken.
    at: usize,
    /// What the character taken last has still to give: `out[k..n]`.
    out: [u8; 4],
    k: usize,
    n: usize,
}

/// See [`Folded`].
#[must_use]
pub const fn folded(text: &[u8]) -> Folded<'_> {
    Folded {
        text,
        at: 0,
        out: [0; 4],
        k: 0,
        n: 0,
    }
}

impl Iterator for Folded<'_> {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        if self.k == self.n {
            let rest = self.text.get(self.at..)?;
            let &a = rest.first()?;
            if a.is_ascii() {
                self.at += 1;
                return Some(a.to_ascii_lowercase());
            }
            let (c, n) = char_at(rest);
            self.at += n;
            self.k = 0;
            if let Some((p, m)) = plain(c) {
                self.out[..2].copy_from_slice(&p);
                self.n = m;
            } else {
                let s = small(c);
                if s == c {
                    self.out[..n].copy_from_slice(&rest[..n]);
                } else {
                    // (two bytes, as every letter of these alphabets is)
                    self.out[..2]
                        .copy_from_slice(&[0xC0 | (s >> 6) as u8, 0x80 | (s & 0x3F) as u8]);
                }
                self.n = n;
            }
        }
        let b = self.out[self.k];
        self.k += 1;
        Some(b)
    }
}

/// How `a` and `b` are filed: é beside e, capitals or not.
#[must_use]
pub fn order(a: &[u8], b: &[u8]) -> Ordering {
    folded(a).cmp(folded(b))
}

/// Whether `text` starts with `q` as a search has it, and how many of its
/// bytes that takes.
#[must_use]
pub fn starts(text: &[u8], q: &[u8]) -> Option<usize> {
    let mut t = folded(text);
    for c in folded(q) {
        if t.next() != Some(c) {
            return None;
        }
    }
    Some(t.at)
}

/// Where `text` holds the search `q` first: accents and capitals the same
/// ("zoe" finds "Zoë"). `None` too for an empty `q`.
#[must_use]
pub fn find(text: &[u8], q: &[u8]) -> Option<Range<usize>> {
    let first = folded(q).next()?;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if folded(rest).next() == Some(first)
            && let Some(n) = starts(rest, q)
        {
            return Some(at..at + n);
        }
        at += char_at(rest).1;
    }
    None
}

/// `c`'s capital (of our letters; anything else itself).
#[must_use]
pub fn upper(c: char) -> char {
    let u = c as u32;
    let up = match u {
        0x61..=0x7A | 0xE0..=0xF6 | 0xF8..=0xFE => u - 0x20,
        0xFF => 0x178,
        0x131 => 0x49,
        // capital and small in turn, the capital even or odd
        0x100..=0x130
        | 0x132..=0x137
        | 0x14A..=0x177
        | 0x218..=0x21B
        | 0x1E80..=0x1E85
        | 0x1EF2..=0x1EF3 => u & !1,
        0x139..=0x148 | 0x179..=0x17E => (u - 1) | 1,
        // Greek's and Cyrillic's (R1019)
        0x3AC => 0x386,
        0x3AD..=0x3AF => u - 0x25,
        0x3C2 => 0x3A3,
        0x3CC => 0x38C,
        0x3CD | 0x3CE => u - 0x3F,
        0x3B1..=0x3C9 | 0x3CA | 0x3CB | 0x430..=0x44F => u - 0x20,
        0x450..=0x45F => u - 0x50,
        0x491 => 0x490,
        _ => u,
    };
    char::from_u32(up).unwrap_or(c)
}

/// The letter `text` is filed under, A to Z ("É" under E), or `None`.
#[must_use]
pub fn initial(text: &[u8]) -> Option<u8> {
    let c = folded(text).next()?;
    c.is_ascii_lowercase().then(|| c.to_ascii_uppercase())
}

/// `c` typed after the `n` bytes in `buf`, whole or (no room) not at all.
pub fn put(buf: &mut [u8], n: &mut usize, c: char) -> bool {
    let mut b = [0u8; 4];
    let t = c.encode_utf8(&mut b).as_bytes();
    let Some(to) = buf.get_mut(*n..*n + t.len()) else {
        return false;
    };
    to.copy_from_slice(t);
    *n += t.len();
    true
}

/// `s` after the `n` bytes in `buf`, as much as fits with no letter in
/// two. Out of line: one for every [`crate::Text`], whatever its size (a
/// copy for each, and in each caller, took Music's file past the shell's
/// buffer, 2026-12-25).
#[inline(never)]
pub fn add(buf: &mut [u8], n: &mut usize, s: &[u8]) {
    let Some(room) = buf.get_mut(*n..) else {
        return;
    };
    let k = cut(s, room.len());
    if let (Some(to), Some(from)) = (room.get_mut(..k), s.get(..k)) {
        to.copy_from_slice(from);
        *n += k;
    }
}

/// The last letter of the `n` bytes in `buf` deleted, whole.
pub fn rub(buf: &[u8], n: &mut usize) {
    *n = back(buf, *n);
}

/// Where the letter that ends at `n` in `text` starts (0 at the start).
#[must_use]
pub fn back(text: &[u8], n: usize) -> usize {
    let end = n.min(text.len());
    let mut at = end.saturating_sub(1);
    while at > 0 && end - at < 4 && text[at] & 0xC0 == 0x80 {
        at -= 1;
    }
    // bytes that are no letter go one at a time
    if at + char_at(&text[at..end]).1 == end {
        at
    } else {
        end.saturating_sub(1)
    }
}

/// How many of `text`'s bytes fit in `room` px of `font`, no letter in two.
#[must_use]
pub fn fit(font: &rp_draw::Font, text: &[u8], room: u16) -> usize {
    let mut n = text.len();
    while n > 0 && font.width(&text[..n]) > room {
        n = back(text, n);
    }
    n
}

/// How much of `text` fits `max` bytes with no letter cut in two.
#[must_use]
pub fn cut(text: &[u8], max: usize) -> usize {
    if text.len() <= max {
        return text.len();
    }
    // the letter the cut falls in, if it is in one
    for at in max.saturating_sub(3)..max {
        if text[at] >= 0xC2 && at + char_at(&text[at..]).1 > max {
            return at;
        }
    }
    max
}

/// `n` in digits.
pub fn number<const N: usize>(t: &mut crate::Text<N>, mut n: u64) {
    let mut d = [0u8; 20];
    let mut at = d.len();
    loop {
        at -= 1;
        d[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    t.push(&d[at..]);
}

/// `n` bytes, as every page and the shell's own cards say them: "512 B", "5.1 MB", "18 MB", rounded to the nearest.
#[must_use]
pub fn size(n: u64) -> crate::Text<16> {
    let mut t = crate::Text::EMPTY;
    if n < 1024 {
        number(&mut t, n);
        t.push(b" B");
        return t;
    }
    let (mut n, mut unit) = (n, 0);
    // (in 1/1024ths of the unit; what rounds up to 1,024 is the next one's)
    while n >= 1024 * 1024 - 512 && unit < 3 {
        n /= 1024;
        unit += 1;
    }
    let tenths = (n * 10 + 512) / 1024;
    if tenths < 100 && unit > 0 {
        number(&mut t, tenths / 10);
        t.push(b".");
        number(&mut t, tenths % 10);
    } else {
        number(&mut t, (n + 512) / 1024);
    }
    t.push([b" KB", b" MB", b" GB", b" TB"][unit]);
    t
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::string::String;
    use std::vec::Vec;

    fn fold(s: &str) -> String {
        String::from_utf8(folded(s.as_bytes()).collect()).unwrap()
    }

    fn at(t: &str, q: &str) -> Option<String> {
        find(t.as_bytes(), q.as_bytes()).map(|r| String::from(&t[r]))
    }

    #[test]
    fn every_letter_we_draw_folds_to_plain_small_ones() {
        assert_eq!(fold("Zoë MÜLLER"), "zoe muller");
        assert_eq!(fold("Łukasz Żółć"), "lukasz zolc");
        assert_eq!(
            fold("Þórður Ægir Œuvre Straße ẞ"),
            "thordur aegir oeuvre strasse ss"
        );
        assert_eq!(fold("Ștefan Țară Ŵyn Ẁ Ỳ İı"), "stefan tara wyn w y ii");
        assert_eq!(
            fold("5 × 2 ÷ 1 € 東"),
            "5 × 2 ÷ 1 € 東",
            "signs and other scripts stay"
        );
        for c in (0xC0..=0x17Fu32).filter(|c| !matches!(c, 0xD7 | 0xF7)) {
            let s = fold(&String::from(char::from_u32(c).unwrap()));
            assert!(
                s.bytes().all(|b| b.is_ascii_lowercase()) && !s.is_empty(),
                "{c:x} {s}"
            );
        }
    }

    /// R1019: Greek and Cyrillic, their capitals and accents the same to a
    /// search; every small letter's capital is Unicode's own.
    #[test]
    fn greek_and_cyrillic_are_found_filed_and_made_capitals() {
        assert_eq!(fold("ЁЛКА Їжак Ґава Ђаво Йод"), "елка їжак ґава ђаво йод");
        assert_eq!(fold("ΘΆΛΑΣΣΑ Μάνος Ϊΰ"), "θαλασσα μανοσ ιυ");
        assert_eq!(at("Кино - Группа крови", "ГРУППА"), Some("Группа".into()));
        assert_eq!(at("Ёлка", "елк"), Some("Ёлк".into()));
        assert_eq!(at("Μάνος", "μανοσ"), Some("Μάνος".into()));
        assert_eq!(order("ёж".as_bytes(), "жук".as_bytes()), Ordering::Less);
        for c in (0x386..=0x3CEu32)
            .chain(0x400..=0x45F)
            .chain([0x490, 0x491])
        {
            let Some(ch) = char::from_u32(c).filter(|c| c.is_alphabetic()) else {
                continue;
            };
            let up = ch.to_uppercase();
            if up.len() == 1 {
                assert_eq!(upper(ch), up.clone().next().unwrap(), "{ch}");
            }
            let both = fold(&String::from(upper(ch)));
            assert_eq!(fold(&String::from(ch)), both, "{ch} and its capital");
            assert_eq!(both.chars().count(), 1, "{ch}");
        }
    }

    #[test]
    fn a_search_finds_with_and_without_the_accent_and_marks_whole_letters() {
        assert_eq!(at("Zoë Müller", "zoe"), Some("Zoë".into()));
        assert_eq!(at("Zoë Müller", "MULL"), Some("Müll".into()));
        assert_eq!(at("Zoe Muller", "ü"), Some("u".into()));
        assert_eq!(at("Hauptstraße 5", "strass"), Some("straß".into()));
        assert_eq!(at("Hauptstraße 5", "sse 5"), Some("ße 5".into()));
        assert_eq!(at("abc", "abcd"), None);
        assert_eq!(at("abc", ""), None);
        assert_eq!(at("", "a"), None);
        assert_eq!(starts("Émile".as_bytes(), b"em"), Some(3));
        assert_eq!(starts(b"Emile", b"m"), None);
    }

    #[test]
    fn e_with_an_accent_is_filed_beside_e() {
        let mut v = [
            "Zed",
            "Écran",
            "eden",
            "Ebro",
            "élan",
            "Fig",
            "Ångström",
            "Abel",
        ];
        v.sort_by(|a, b| order(a.as_bytes(), b.as_bytes()));
        assert_eq!(
            v,
            [
                "Abel",
                "Ångström",
                "Ebro",
                "Écran",
                "eden",
                "élan",
                "Fig",
                "Zed"
            ]
        );
        assert_eq!(initial("Élan".as_bytes()), Some(b'E'));
        assert_eq!(initial("Łódź".as_bytes()), Some(b'L'));
        assert_eq!(
            (initial(b"5th"), initial(b""), initial("Ω".as_bytes())),
            (None, None, None)
        );
    }

    #[test]
    fn capitals_are_rusts_own_for_every_letter_we_draw() {
        for c in (0x20..0x180u32)
            .chain(0x218..0x21C)
            .chain(0x1E80..0x1E86)
            .chain(0x1EF2..0x1EF4)
        {
            let c = char::from_u32(c).unwrap();
            // (µ's is Greek, ß's and ŉ's are two letters, ſ's is S: as they are)
            if matches!(c, 'µ' | 'ß' | 'ŉ' | 'ſ') {
                assert_eq!(upper(c), c);
                continue;
            }
            assert_eq!(Some(upper(c)), c.to_uppercase().next(), "{c}");
        }
    }

    /// Random typing, deleting and cutting keeps the text whole letters,
    /// and random bytes are walked without a panic.
    #[test]
    fn typing_deleting_and_cutting_never_leave_half_a_letter() {
        let mut seed = 7u32;
        let mut rnd = move |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % n
        };
        let letters: Vec<char> = "aZ 5éßŁőțẞ€…ΩЖ日😀".chars().collect();
        for _ in 0..300 {
            let (mut b, mut n) = ([0u8; 23], 0);
            let mut want = String::new();
            for _ in 0..60 {
                if rnd(3) == 0 {
                    rub(&b, &mut n);
                    want.pop();
                } else {
                    let c = letters[rnd(letters.len() as u32) as usize];
                    let fits = want.len() + c.len_utf8() <= b.len();
                    assert_eq!(put(&mut b, &mut n, c), fits);
                    if fits {
                        want.push(c);
                    }
                }
                assert_eq!(&b[..n], want.as_bytes());
                for max in 0..=n {
                    let k = cut(&b[..n], max);
                    assert!(k <= max && max - k < 4 && want.is_char_boundary(k));
                }
            }
            let raw: Vec<u8> = (0..12).map(|_| rnd(256) as u8).collect();
            let q: Vec<u8> = (0..2).map(|_| rnd(256) as u8).collect();
            let _ = find(&raw, &q);
            assert!(folded(&raw).count() <= 2 * raw.len());
            assert!(cut(&raw, 5) <= 5);
            let mut n = raw.len();
            while n > 0 {
                let was = n;
                rub(&raw, &mut n);
                assert!(n < was && was - n <= 4);
            }
        }
        assert_eq!(
            cut(b"kept \x80 offline", 6),
            6,
            "the fonts' middle dot is whole"
        );
    }
}
