//! The on-screen keyboard, in the size its user picks (R1128, 2026-12-25,
//! on `docs/design/mockups/keyboard-again.png`: "B", then): **Small** is
//! six rows of 30 px keys with a strip that always has a job (B),
//! **Medium** five rows of 35 px (A), **Large** a phone's four rows of 45
//! px (C). All three fill the same 208 px panel, docked above the softkey
//! bar, so no page is laid out again for a size. Accents, and in Large the
//! digits, pop up over a held key ([`Hold`]).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's SIP was a 15 px panel
//! in one size, with a second one of four times the keys behind a menu; a
//! phone keyboard keeps a row for words that is blank between them, and
//! its hold needs a fingertip. Ours has no row without a job, holds by the
//! stylus or the D-pad, and keeps From PC: docked, the PC's clipboard comes
//! across, so a 36-character token is pasted, never typed.
//!
//! A key types on the lift (R416), as iOS's and Android's do; Windows
//! Mobile's SIP typed on the touch. The press shows the key large at once
//! and follows the stylus as it slides; the key under it when it lifts is
//! typed, and a slide off the panel types nothing. Our touch filter reports
//! a landing at its first steady sample and refines the place with the
//! samples after, so the lift is where the stylus came to rest: run
//! today-0016 landed on the space key and lifted on DONE.

use rp_app::call::SUGGESTION;
use rp_app::system::KeySize;
use rp_app::{Look, kit, words};
use rp_draw::{Argb, Cmd, Font, Frame, PanelArt, Rect};

use super::{GLASS_EDGE, Key, TEXT, W};

/// The panel: down to the softkey bar, 208 px tall in every size.
pub(crate) const PANEL: Rect = Rect::new(0, 392, W, 208);
/// The words' row over the panel (Medium and Large), up only while there
/// are any.
pub(crate) const BAND: Rect = Rect::new(0, 358, W, 34);

/// What a key does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Cap {
    /// Types this byte.
    Char(u8),
    /// Types this letter of another alphabet.
    Letter(char),
    /// The next alphabet (R1282).
    Alphabet,
    /// The next letter upper case (Large's symbols: the other page).
    Shift,
    /// Deletes the last character.
    Delete,
    /// Letters and symbols switch.
    Symbols,
    /// The field is done.
    Done,
    /// The shell's clipboard into the field.
    Paste,
    /// The dock PC's clipboard into the field.
    FromPc,
    /// Types ".com" (the e-mail keyboard).
    Com,
    /// The suggestion `n` (design-language.md version 2).
    Suggest(u8),
}

/// More indexes than any size has keys.
pub(crate) const CAPS: u8 = 64;

const DIGITS: &[u8] = b"1234567890";
const LETTERS: [&[u8]; 3] = [b"qwertyuiop", b"asdfghjkl", b"zxcvbnm"];
/// Greek's and Cyrillic's letters where their own keyboards have them
/// (`rp_app::system::ALPHABETS`), and the names on the key that changes
/// them, the plain letters' first.
const OTHERS: [[&str; 3]; 2] = [
    [";ςερτυθιοπ", "ασδφγηξκλ", "ζχψωβνμ"],
    ["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю"],
];
const ALPHABETS: [&str; 3] = ["EN", "ΕΛ", "РУ"];
const SYMBOLS: [&[u8]; 3] = [b"-/:;()$&@\"", b".,?!'#%+=", b"_*~<>[]"];
/// Large has no row of digits: its symbols are two pages, the digits on
/// both.
const LARGE_SYMBOLS: [&[u8]; 3] = [DIGITS, b"-/:;()$&\"", b".,?!'#%"];
const LARGE_MORE: [&[u8]; 3] = [DIGITS, b"_*~<>[]{}", b"+=\\|^`%"];
/// Small's strip while there are no words, and over the number pad.
const SIGNS: &[u8; 7] = b",'-/:?!";
const PAD_SIGNS: &[u8; 7] = b"()-./:,";

/// The number pad's keys: with the strip over them, and by themselves.
const PAD: [[Cap; 4]; 4] = [
    [
        Cap::Char(b'1'),
        Cap::Char(b'2'),
        Cap::Char(b'3'),
        Cap::Delete,
    ],
    [
        Cap::Char(b'4'),
        Cap::Char(b'5'),
        Cap::Char(b'6'),
        Cap::Char(b'+'),
    ],
    [
        Cap::Char(b'7'),
        Cap::Char(b'8'),
        Cap::Char(b'9'),
        Cap::Char(b' '),
    ],
    [Cap::Char(b'*'), Cap::Char(b'0'), Cap::Char(b'#'), Cap::Done],
];
const PAD_WHOLE: [[Cap; 5]; 4] = [
    [
        Cap::Char(b'1'),
        Cap::Char(b'2'),
        Cap::Char(b'3'),
        Cap::Char(b'-'),
        Cap::Delete,
    ],
    [
        Cap::Char(b'4'),
        Cap::Char(b'5'),
        Cap::Char(b'6'),
        Cap::Char(b'+'),
        Cap::Paste,
    ],
    [
        Cap::Char(b'7'),
        Cap::Char(b'8'),
        Cap::Char(b'9'),
        Cap::Char(b' '),
        Cap::FromPc,
    ],
    [
        Cap::Char(b'*'),
        Cap::Char(b'0'),
        Cap::Char(b'#'),
        Cap::Char(b'.'),
        Cap::Done,
    ],
];

/// What a held key offers, the commonest first: every letter past ASCII
/// the fonts draw is on one of these (a test holds it to that), and the
/// signs no layer has a key for.
const HOLDS: &[(u8, &str)] = &[
    (b'a', "áàâäæãåąāă"),
    (b'b', "†‡"),
    (b'c', "çćčĉċ©¢"),
    (b'd', "ďđð"),
    (b'e', "éèêëęěėēĕ"),
    (b'f', "ƒ"),
    (b'g', "ğģġĝ"),
    (b'h', "ħĥ"),
    (b'i', "íìîïįīıĩĭ"),
    (b'j', "ĵ"),
    (b'k', "ķĸ"),
    (b'l', "łľĺļŀ"),
    (b'm', "µ"),
    (b'n', "ñńňņŋ"),
    (b'o', "óòôöõøœőōŏ"),
    (b'p', "¶"),
    (b'r', "řŕŗ®"),
    (b's', "ßśšşșŝ§"),
    (b't', "ťţțŧþ™"),
    (b'u', "úùûüůűūųũŭ"),
    (b'w', "ŵẁẃẅ"),
    (b'x', "×"),
    (b'y', "ýÿŷỳ"),
    (b'z', "žźż"),
    (b'1', "¹½¼"),
    (b'2', "²"),
    (b'3', "³¾"),
    (b'-', "–—_¬¯"),
    (b'/', "\\|÷¦"),
    (b'(', "[{<‹«"),
    (b')', "]}>›»"),
    (b'$', "€£¥¢¤"),
    (b'"', "“”„«»¨"),
    (b'\'', "’‘‚`´^"),
    (b'.', "…•·"),
    (b',', "‚¸;"),
    (b'?', "¿"),
    (b'!', "¡"),
    (b'%', "‰"),
    (b'+', "±"),
    (b'*', "°ªº"),
    (b';', "·"),
];

/// ... and a held letter of another alphabet: the same letter's others,
/// and those of the languages beside it.
const OTHER_HOLDS: &[(char, &str)] = &[
    ('α', "ά"),
    ('ε', "έ"),
    ('η', "ή"),
    ('ι', "ίϊΐ"),
    ('ο', "ό"),
    ('υ', "ύϋΰ"),
    ('ω', "ώ"),
    ('е', "ёєѐ"),
    ('и', "іїѝ"),
    ('й', "ј"),
    ('у', "ў"),
    ('к', "ќ"),
    ('г', "ґѓ"),
    ('з', "ѕ"),
    ('ц', "џ"),
    ('д', "ђ"),
    ('л', "љ"),
    ('н', "њ"),
    ('ч', "ћ"),
];

/// The most a held key offers (Large's O: its digit first).
pub(crate) const HOLD_MAX: usize = 11;

/// The keyboard's own state.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Keyboard {
    /// The next letter upper case; Large's symbols on their other page.
    pub shift: bool,
    /// The symbols layer is up.
    pub symbols: bool,
    /// The number pad instead of letters (phone and number fields).
    pub pad: bool,
    /// The e-mail keyboard (".com" on the bottom row).
    pub email: bool,
    /// The size its user picked (Settings > Buttons & input).
    pub size: KeySize,
    /// The suggestions there are (bit `n`: the program's `n`th).
    pub words: u8,
    /// The other alphabets it may change to (bit `n`: `OTHERS`' `n`th);
    /// none, and it is as it was before there were any.
    pub alphabets: u8,
    /// The one it is in: 0 the plain letters, else `OTHERS`' one before.
    pub letters: u8,
}

/// A held key's choices, up over it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Hold {
    /// The key held.
    pub cap: u8,
    /// What each choice types, the first the one beside the key.
    pub say: [char; HOLD_MAX],
    /// How many.
    pub n: u8,
    /// The one lit (`None`: the stylus is off them, nothing is typed).
    pub at: Option<u8>,
    /// Where the stylus was as they came up; the first stays lit until it
    /// has moved on purpose. `None` by the D-pad, and once it has moved.
    pub from: Option<(u16, u16)>,
    /// Opened by the D-pad: the letter its press typed, to be replaced.
    pub typed: bool,
    /// The glass they lie on.
    pub r: Rect,
    /// The first at its right end (a key on the screen's right half).
    turned: bool,
    /// From one choice to the next.
    pitch: u16,
}

impl Hold {
    /// Choice `k`'s key.
    pub(crate) fn key(&self, k: u8) -> Rect {
        let k = if self.turned { self.n - 1 - k } else { k };
        Rect::new(
            self.r.x + 6 + u16::from(k) * self.pitch,
            self.r.y + 6,
            self.pitch - 3,
            40,
        )
    }

    /// The stylus at `x`, `y`: the choice in its column, so a slide along
    /// the key itself chooses as well as one along them; none once it is
    /// well away from both.
    pub(crate) fn follow(&mut self, (x, y): (u16, u16), key: Rect) {
        if let Some((x0, y0)) = self.from {
            if x.abs_diff(x0) < 8 && y.abs_diff(y0) < 8 {
                return;
            }
            self.from = None;
        }
        let near = y + 24 >= self.r.y && y < key.y + key.h + 12;
        self.at = (0..self.n)
            .find(|&k| {
                let r = self.key(k);
                x + 1 >= r.x && x < r.x + self.pitch - 1
            })
            .filter(|_| near);
    }

    /// One choice to the left (or right), as the D-pad says; it stops at
    /// the ends.
    pub(crate) fn step(&mut self, right: bool) {
        let k = self.at.unwrap_or(0);
        self.at = Some(if right != self.turned {
            (k + 1).min(self.n - 1)
        } else {
            k.saturating_sub(1)
        });
    }
}

/// `n` keys over `x0..x0+w`, `g` apart: key `j`'s left and width.
const fn spread(x0: u16, w: u16, g: u16, n: u16, j: u16) -> (u16, u16) {
    let l = x0 + j * (w + g) / n;
    let r = x0 + (j + 1) * (w + g) / n - g;
    (l, r - l)
}

/// The size's first row, a key's height and the gap.
const fn grid(size: KeySize) -> (u16, u16, u16) {
    match size {
        // (the strip is 395, above it)
        KeySize::Small => (428, 30, 3),
        KeySize::Medium => (398, 35, 4),
        KeySize::Large => (398, 45, 4),
    }
}

impl Keyboard {
    /// Whether the size keeps a strip in the panel (else its words come up
    /// over it).
    fn strip(&self) -> bool {
        self.size == KeySize::Small
    }

    /// Whether the keyboard has what lies at a point: its panel, and the
    /// words over it while there are any.
    pub(crate) fn covers(&self, x: u16, y: u16) -> bool {
        PANEL.contains_point(x, y)
            || (!self.strip() && self.words != 0 && BAND.contains_point(x, y))
    }

    /// Where the words are.
    pub(crate) fn words_at(&self) -> Rect {
        if self.strip() {
            Rect::new(0, PANEL.y, W, 36)
        } else {
            BAND
        }
    }

    /// Row `r`'s bytes (0 the digits or, in Large, the first letters).
    fn row(&self, r: usize) -> &'static [u8] {
        let layer = match (self.symbols, self.size, self.shift) {
            (false, ..) => &LETTERS,
            (true, KeySize::Large, false) => &LARGE_SYMBOLS,
            (true, KeySize::Large, true) => &LARGE_MORE,
            (true, ..) => &SYMBOLS,
        };
        match (r, self.size) {
            (_, KeySize::Large) => layer[r],
            (0, _) => DIGITS,
            _ => layer[r - 1],
        }
    }

    /// Row `r`'s letters of the other alphabet it is in, if any.
    fn other_row(&self, r: usize) -> Option<&'static str> {
        let rows = OTHERS.get(usize::from(self.letters).checked_sub(1)?)?;
        let r = r.checked_sub(usize::from(self.size != KeySize::Large))?;
        rows.get(r).copied().filter(|_| !self.symbols)
    }

    /// The key that changes the alphabet, if there is one.
    pub(crate) fn alphabet_key(&self) -> Option<u8> {
        (0..CAPS).find(|&i| matches!(self.cap(i), Some((Cap::Alphabet, _))))
    }

    /// Key `i`: what it does and where it is.
    pub(crate) fn cap(&self, i: u8) -> Option<(Cap, Rect)> {
        let (top, h, g) = grid(self.size);
        let mut k = u16::from(i);
        if self.pad {
            let (n, y0, h) = if self.strip() {
                (4, top, 38)
            } else {
                (5, top, 45)
            };
            if k >= 4 * n {
                return self.words_cap(k - 4 * n);
            }
            let (r, c) = (k / n, k % n);
            let (x, w) = spread(6, 468, g, n, c);
            let cap = if n == 4 {
                PAD[usize::from(r)][usize::from(c)]
            } else {
                PAD_WHOLE[usize::from(r)][usize::from(c)]
            };
            return Some((cap, Rect::new(x, y0 + r * (h + g), w, h)));
        }
        let rows = if self.size == KeySize::Large { 3 } else { 4 };
        for r in 0..rows {
            let y = top + r * (h + g);
            // the last between Shift and Delete
            let low = r == rows - 1;
            if low {
                match k {
                    0 => return Some((Cap::Shift, Rect::new(6, y, 60, h))),
                    1 => return Some((Cap::Delete, Rect::new(W - 66, y, 60, h))),
                    _ => k -= 2,
                }
            }
            let keys = self.row(usize::from(r));
            let other = self.other_row(usize::from(r));
            let n = other.map_or(keys.len(), |o| o.chars().count()) as u16;
            if k < n {
                let (x0, w) = match (low, n) {
                    (true, _) => (70, 340),
                    (_, 9) => (28, 424),
                    _ => (6, 468),
                };
                let (x, w) = spread(x0, w, g, n, k);
                if let Some(c) = other.and_then(|o| o.chars().nth(usize::from(k)))
                    && !c.is_ascii()
                {
                    // (a word ends in ς, none begins with it: no capital)
                    let c = if self.shift && c != 'ς' {
                        words::upper(c)
                    } else {
                        c
                    };
                    return Some((Cap::Letter(c), Rect::new(x, y, w, h)));
                }
                let mut c = other.map_or(keys, str::as_bytes)[usize::from(k)];
                if self.shift && !self.symbols {
                    c = c.to_ascii_uppercase();
                }
                return Some((Cap::Char(c), Rect::new(x, y, w, h)));
            }
            k -= n;
        }
        // The bottom row, the space bar as wide as the others leave it.
        let com = if self.email { 66 } else { 0 };
        let (paste, paste_w) = match (self.strip(), self.symbols) {
            (true, _) => (Cap::Paste, 0),
            // (the PC's clipboard on the symbols: a key each would leave
            // no space bar)
            (_, false) => (Cap::Paste, 70),
            (_, true) => (Cap::FromPc, 78),
        };
        let mut foot = [
            (Cap::Symbols, 62),
            (paste, paste_w),
            // (with the symbols up it is @ again)
            if self.alphabets != 0 && !self.symbols {
                (Cap::Alphabet, 38)
            } else {
                (Cap::Char(b'@'), 38)
            },
            (Cap::Char(b' '), 0),
            (Cap::Com, com),
            (Cap::Char(b'.'), 38),
            (Cap::Done, 92),
        ];
        let used: u16 = foot
            .iter()
            .map(|&(_, w)| if w > 0 { w + g } else { 0 })
            .sum();
        foot[3].1 = 468 - used;
        let mut x = 6;
        for &(cap, w) in &foot {
            if k == 0 {
                let y = top + rows * (h + g);
                return (w > 0).then_some((cap, Rect::new(x, y, w, h)));
            }
            k -= 1;
            if w > 0 {
                x += w + g;
            }
        }
        self.words_cap(k)
    }

    /// The words' keys: in Small between Paste and From PC, signs in their
    /// place while there are none; else over the panel. As wide as their
    /// number lets them be: a word's place is never blank.
    fn words_cap(&self, k: u16) -> Option<(Cap, Rect)> {
        let n = self.words.count_ones() as u16;
        let (x0, w, y, k) = if self.strip() {
            match k {
                0 => return Some((Cap::Paste, Rect::new(6, 395, 66, 30))),
                1 => return Some((Cap::FromPc, Rect::new(398, 395, 76, 30))),
                _ if n == 0 => {
                    let signs = if self.pad { PAD_SIGNS } else { SIGNS };
                    let c = *signs.get(usize::from(k - 2))?;
                    let (x, w) = spread(75, 320, 3, 7, k - 2);
                    return Some((Cap::Char(c), Rect::new(x, 395, w, 30)));
                }
                _ => (75, 320, 395, k - 2),
            }
        } else {
            (6, 468, 360, k)
        };
        // the `k`th there is
        let which = (0..8u8)
            .filter(|b| self.words >> b & 1 != 0)
            .nth(usize::from(k))?;
        let (x, w) = spread(x0, w, 3, n, k);
        Some((Cap::Suggest(which), Rect::new(x, y, w, 30)))
    }

    /// The key the D-pad lands on as it comes to the keyboard: its middle.
    pub(crate) fn home(&self) -> u8 {
        self.at(W / 2, 502).unwrap_or(0)
    }

    /// The key at a point.
    pub(crate) fn at(&self, x: u16, y: u16) -> Option<u8> {
        (0..CAPS).find(|&i| self.cap(i).is_some_and(|(_, r)| r.contains_point(x, y)))
    }

    /// The key that types `c` (the tests type through it; upper case is
    /// Shift then the letter).
    pub(crate) fn cap_of(&self, c: u8) -> Option<u8> {
        (0..CAPS).find(|&i| matches!(self.cap(i), Some((Cap::Char(b), _)) if b == c))
    }

    /// The digit Large's top row gives when held.
    fn digit(&self, i: u8) -> Option<u8> {
        (self.size == KeySize::Large && !self.pad && !self.symbols)
            .then(|| DIGITS.get(usize::from(i)).copied())
            .flatten()
    }

    /// Key `i` held (the stylus at `from`, or by the D-pad): what it
    /// offers, the first lit; `None` for a key that offers nothing.
    pub(crate) fn hold(&self, i: u8, from: Option<(u16, u16)>) -> Option<Hold> {
        let (cap, r) = self.cap(i)?;
        let (more, big) = match cap {
            Cap::Char(c) => (
                HOLDS
                    .iter()
                    .find(|(k, _)| *k == c.to_ascii_lowercase())
                    .map_or("", |h| h.1),
                c.is_ascii_uppercase(),
            ),
            Cap::Letter(c) => (
                OTHER_HOLDS
                    .iter()
                    .find(|(k, _)| *k == c || words::upper(*k) == c)
                    .map_or("", |h| h.1),
                self.shift,
            ),
            _ => return None,
        };
        let mut say = ['\0'; HOLD_MAX];
        let mut n = 0u8;
        for s in self
            .digit(i)
            .map(char::from)
            .into_iter()
            .chain(more.chars().map(|s| {
                match s {
                    // Turkish's dotted capital: the dotless one's is plain I
                    'ı' if big => 'İ',
                    'ß' if big => 'ẞ',
                    _ if big => words::upper(s),
                    _ => s,
                }
            }))
        {
            *say.get_mut(usize::from(n))? = s;
            n += 1;
        }
        if n == 0 {
            return None;
        }
        // Over the key, the first choice right above it and the rest
        // toward the screen's middle.
        let count = u16::from(n);
        let pitch = (464 / count).min(43);
        let w = count * pitch + 9;
        let mid = r.x + r.w / 2;
        let turned = mid > W / 2;
        let half = (pitch - 3) / 2 + 6;
        let x = if turned {
            (mid + half).saturating_sub(w)
        } else {
            mid.saturating_sub(half)
        };
        Some(Hold {
            cap: i,
            say,
            n,
            at: Some(0),
            from,
            typed: from.is_none(),
            r: Rect::new(x.clamp(2, W - 2 - w), r.y - 56, w, 52),
            turned,
            pitch,
        })
    }

    /// The key the D-pad goes to from key `i`: the nearest that way.
    /// `None`: there is none (Up from the top leaves the keyboard).
    pub(crate) fn beside(&self, i: u8, way: Key) -> Option<u8> {
        let (_, from) = self.cap(i)?;
        let mid = |r: Rect| (i32::from(r.x + r.w / 2), i32::from(r.y + r.h / 2));
        let (fx, fy) = mid(from);
        (0..CAPS)
            .filter_map(|j| {
                let (_, r) = self.cap(j)?;
                let (x, y) = mid(r);
                let (dx, dy) = (x - fx, y - fy);
                // sideways stays on its row
                let on_row = r.y == from.y;
                let ahead = match way {
                    Key::Up => r.y < from.y,
                    Key::Down => r.y > from.y,
                    Key::Left => on_row && dx < 0,
                    Key::Right => on_row && dx > 0,
                    _ => false,
                };
                // the next row first, then what is straight over or under
                ahead.then_some((dy.abs() * 1000 + dx.abs(), j))
            })
            .min()
            .map(|(_, j)| j)
    }

    /// A key pressed: what it means for the field. Shift and the layers
    /// change here; the caller handles the rest.
    pub(crate) fn press(&mut self, cap: Cap) -> Cap {
        match cap {
            Cap::Shift => self.shift = !self.shift,
            Cap::Symbols => {
                self.symbols = !self.symbols;
                self.shift = false;
            }
            Cap::Alphabet => {
                let n = OTHERS.len() as u8 + 1;
                self.letters = (1..=n)
                    .map(|k| (self.letters + k) % n)
                    .find(|&l| l == 0 || self.alphabets >> (l - 1) & 1 != 0)
                    .unwrap_or(0);
            }
            // (the symbols' page stays)
            Cap::Char(_) | Cap::Letter(_) if !self.symbols => self.shift = false,
            _ => {}
        }
        cap
    }

    /// The panel and its keys; `hold` is up over them (what lies wholly
    /// under it isn't drawn: a frame holds 256 commands).
    pub(crate) fn draw(&self, f: &mut Frame, face: &Face) {
        // Dense: keys read over any wallpaper (the sunset's first preview,
        // 2026-10-31, lost them in the colour).
        ground(f, PANEL);
        if let Some(m) = face.moving {
            return self.draw_moving(f, face, m);
        }
        for i in 0..CAPS {
            if let Some((cap, r)) = self.cap(i)
                && r.y >= PANEL.y
            {
                self.key(f, face, i, cap, r);
            }
        }
    }

    fn laid(&self) -> Laid {
        core::array::from_fn(|i| self.cap(i as u8))
    }

    fn row_of(&self, r: Rect) -> Row {
        let (top, h, g) = grid(self.size);
        let low = if self.size == KeySize::Large { 3 } else { 4 };
        if r.y < top {
            Row::Strip
        } else if self.pad || r.y == top + (h + g) * low {
            Row::Fixed
        } else {
            Row::Letters
        }
    }

    /// Where the key `cap` of row `row` is in `laid`, this keyboard's.
    fn same(&self, laid: &Laid, cap: Cap, row: Row) -> Option<Rect> {
        laid.iter()
            .flatten()
            .find(|(c, r)| *c == cap && self.row_of(*r) == row)
            .map(|k| k.1)
    }

    /// Key `i` of `laid` in the size `other` has it in, or folded away
    /// there: beside the one before it, or into the panel's top edge.
    fn there(&self, laid: &Laid, i: usize, other: &Self, theirs: &Laid) -> (Rect, bool) {
        let Some((cap, r)) = laid[i] else {
            return (Rect::new(0, 0, 0, 0), false);
        };
        let row = self.row_of(r);
        if let Some(to) = other.same(theirs, cap, row) {
            return (to, true);
        }
        let before = laid[..i]
            .iter()
            .flatten()
            .rfind(|k| row == Row::Fixed && k.1.y == r.y)
            .and_then(|k| other.same(theirs, k.0, row));
        let to = match before {
            Some(b) => Rect::new(b.right(), b.y, 0, b.h),
            None => Rect::new(r.x, PANEL.y + 3, r.w, 0),
        };
        (to, false)
    }

    /// The keys between two sizes: a key both have goes from its place in
    /// one to its place in the other, the rest fold away or open. The words
    /// are drawn over them ([`Self::draw_over`]).
    fn draw_moving(&self, f: &mut Frame, face: &Face, m: Moving) {
        self.each_moving(m, &mut |i, cap, r| self.key(f, face, i, cap, r));
    }

    fn each_moving(&self, m: Moving, out: &mut dyn FnMut(u8, Cap, Rect)) {
        let (old, new) = (m.from.laid(), self.laid());
        let word = |c| matches!(c, Cap::Suggest(_));
        for (i, k) in old.iter().enumerate() {
            if let Some((cap, r)) = *k
                && !word(cap)
                && let (to, false) = m.from.there(&old, i, self, &new)
            {
                out(CAPS, cap, m.between(r, to));
            }
        }
        for (i, k) in new.iter().enumerate() {
            if let Some((cap, r)) = *k
                && !word(cap)
            {
                let (from, _) = self.there(&new, i, m.from, &old);
                out(i as u8, cap, m.between(from, r));
            }
        }
    }

    /// Every key of [`Self::draw_moving`]'s.
    #[cfg(test)]
    pub(crate) fn moved(&self, m: Moving) -> std::vec::Vec<(Cap, Rect)> {
        let mut all = std::vec::Vec::new();
        self.each_moving(m, &mut |_, cap, r| all.push((cap, r)));
        all
    }

    /// The words on their way between the panel's strip and the row over it.
    fn words_moving(&self, f: &mut Frame, face: &Face, m: Moving) {
        let flat = |kb: &Self| {
            if kb.strip() {
                Rect::new(0, PANEL.y, W, 0)
            } else {
                BAND
            }
        };
        let band = m.between(flat(m.from), flat(self));
        if band.h > 0 {
            ground(f, band);
        }
        let old = m.from.laid();
        for i in 0..CAPS {
            if let Some((cap @ Cap::Suggest(_), r)) = self.cap(i) {
                let from = old.iter().flatten().find(|k| k.0 == cap);
                let from = from.map_or(r, |k| k.1);
                self.key(f, face, i, cap, m.between(from, r));
            }
        }
    }

    /// What lies over the panel, and over the page above it: the words
    /// (Medium and Large), the pressed letter shown large, a held key's
    /// choices. Drawn after the page.
    pub(crate) fn draw_over(&self, f: &mut Frame, face: &Face) {
        if let Some(m) = face.moving
            && self.words != 0
        {
            self.words_moving(f, face, m);
        } else if !self.strip() && self.words != 0 {
            // the keyboard one row taller while there are words
            ground(f, BAND);
            for i in 0..CAPS {
                if let Some((cap @ Cap::Suggest(_), r)) = self.cap(i) {
                    self.key(f, face, i, cap, r);
                }
            }
        }
        if let Some(h) = face.hold {
            // the keys' glass, all but solid: the panels' has the blurred
            // wallpaper in it, its square corners too, and showed it over
            // the keyboard
            art(f, h.r, face.look.key);
            for k in 0..h.n {
                let mut b = [0; 4];
                let t = h.say[usize::from(k)].encode_utf8(&mut b).as_bytes();
                choice(f, h.key(k), face.look, face.ui, h.at == Some(k), t);
            }
        } else if let Some(i) = face.pressed
            && let Some((cap, _)) = self.cap(i)
            && let Some(c) = match cap {
                Cap::Char(c) if c != b' ' => Some(char::from(c)),
                Cap::Letter(c) => Some(c),
                _ => None,
            }
            && let Some(r) = self.pop_rect(i)
        {
            // The pressed letter large above the stylus (it hides the key).
            art(f, r, face.look.key);
            centre_in(
                f,
                Rect::new(r.x, r.y, r.w, 40),
                face.ui,
                TEXT,
                c.encode_utf8(&mut [0; 4]).as_bytes(),
            );
        }
    }

    /// One key.
    fn key(&self, f: &mut Frame, face: &Face, i: u8, cap: Cap, r: Rect) {
        if let Some(h) = face.hold
            && r.x >= h.r.x + 3
            && r.y >= h.r.y + 3
            && r.right() + 3 <= h.r.right()
            && r.y + r.h + 3 <= h.r.y + h.r.h
        {
            return;
        }
        // (on its way in or out: its glass once its corners fit, its word
        // once it does)
        if r.w < 16 || r.h < 16 {
            return;
        }
        let down = face.pressed == Some(i) || face.hold.is_some_and(|h| h.cap == i);
        let on = cap == Cap::Done
            || (cap == Cap::Shift && self.shift)
            || (cap == Cap::Symbols && self.symbols);
        let look = face.look;
        art(
            f,
            r,
            match (down, on) {
                (true, _) => look.key_down,
                (_, true) => look.on,
                _ => look.key,
            },
        );
        let mut ch = [0; 4];
        let large = self.size == KeySize::Large && self.symbols;
        let (font, text): (&'static Font, &[u8]) = match cap {
            Cap::Char(b' ') => (face.label, b"space"),
            Cap::Char(c) => {
                ch[0] = c;
                (face.ui, &ch[..1])
            }
            Cap::Letter(c) => (face.ui, c.encode_utf8(&mut ch).as_bytes()),
            Cap::Alphabet => (face.ui, ALPHABETS[usize::from(self.letters)].as_bytes()),
            Cap::Shift if large && self.shift => (face.label, b"?123"),
            Cap::Shift if large => (face.label, b"{}+="),
            Cap::Shift => (face.label, b"SHIFT"),
            Cap::Delete => (face.label, b"DEL"),
            Cap::Symbols if self.symbols => (face.label, b"ABC"),
            Cap::Symbols => (face.label, b"?123"),
            Cap::Done => (face.label, face.done),
            Cap::Paste => (face.label, b"PASTE"),
            Cap::FromPc => (face.label, b"FROM PC"),
            Cap::Com => (face.ui, b".com"),
            Cap::Suggest(n) => (
                face.ui,
                face.words.get(usize::from(n)).map_or(&[][..], |w| w.get()),
            ),
        };
        if face.moving.is_some() && (r.h < 24 || font.width(text) + 4 > r.w) {
            return;
        }
        if matches!(cap, Cap::Suggest(_)) {
            // (a word half under the choices is no word: it waits for them)
            let under = face.hold.map_or(0, |h| h.r.intersect(&r).h);
            if under == 0 {
                suggestion(f, r, font, text);
            }
        } else if on && !down {
            lit(f, r, font, text);
        } else if let Some(d) = self.digit(i) {
            // the digit a hold gives, in the corner
            centre_in(f, Rect::new(r.x, r.y + 5, r.w, r.h - 5), font, TEXT, text);
            f.text(
                r.right() - 11,
                r.y + 14,
                face.label,
                // (whole, as its letter: at 0xE0 it read 4.2:1 on the dark
                // key's glass over a white wallpaper)
                TEXT,
                &[d],
            );
        } else {
            centre_in(f, r, font, TEXT, text);
        }
        if face.focus == Some(i) {
            f.push(Cmd::Outline {
                r,
                color: super::FOCUS,
            });
        }
    }

    /// Where the pressed key is shown large.
    pub(crate) fn pop_rect(&self, i: u8) -> Option<Rect> {
        let (_, r) = self.cap(i)?;
        Some(Rect::new(
            (r.x + r.w / 2).saturating_sub(22).min(W - 44),
            r.y.saturating_sub(48),
            44,
            54,
        ))
    }
}

/// The keys between two sizes.
#[derive(Clone, Copy)]
pub(crate) struct Moving<'a> {
    /// The keyboard as it was.
    pub from: &'a Keyboard,
    /// How far they are, of 1024.
    pub done: i32,
}

/// Every key of `kb`: its index, what it does, where it is.
type Laid = [Option<(Cap, Rect)>; CAPS as usize];

impl Moving<'_> {
    fn between(&self, a: Rect, b: Rect) -> Rect {
        let at = |a: u16, b: u16| {
            (i32::from(a) + (i32::from(b) - i32::from(a)) * self.done / 1024) as u16
        };
        // (its edges, not its width: two keys side by side never overlap)
        let (x, y) = (at(a.x, b.x), at(a.y, b.y));
        Rect::new(
            x,
            y,
            at(a.right(), b.right()).saturating_sub(x),
            at(a.y + a.h, b.y + b.h).saturating_sub(y),
        )
    }
}

/// A keyboard's rows as they move from size to size.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    /// Small's strip.
    Strip,
    /// The letters', the signs' and the digits'.
    Letters,
    /// The bottom row and the number pad's: a key of its own opens beside
    /// the one before it.
    Fixed,
}

/// How the keyboard is drawn this time.
pub(crate) struct Face<'a> {
    /// The keys' letters.
    pub ui: &'static Font,
    /// The keys' words' font.
    pub label: &'static Font,
    /// The look's glass.
    pub look: &'a Look,
    /// The key under the stylus.
    pub pressed: Option<u8>,
    /// The key the D-pad is on.
    pub focus: Option<u8>,
    /// The held key's choices, up.
    pub hold: Option<&'a Hold>,
    /// The keys on their way from another size.
    pub moving: Option<Moving<'a>>,
    /// The big key's word (`DONE`, or `NEXT` where another field follows).
    pub done: &'static [u8],
    /// The suggestions.
    pub words: &'a [rp_app::Text<SUGGESTION>],
}

/// The keyboard's ground in `r`, a lit line along its top.
fn ground(f: &mut Frame, r: Rect) {
    f.push(Cmd::HGradient {
        r,
        left: PANEL_LEFT,
        right: PANEL_RIGHT,
    });
    f.push(Cmd::Tint {
        r: Rect::new(r.x, r.y, r.w, 1),
        color: GLASS_EDGE,
    });
}

pub(crate) fn art(f: &mut Frame, r: Rect, art: &'static PanelArt) {
    f.push(Cmd::Panel {
        r,
        art,
        cut: 0,
        left: 0,
    });
}

/// One of a hold's choices, the one lit `on`.
pub(crate) fn choice(
    f: &mut Frame,
    r: Rect,
    look: &Look,
    font: &'static Font,
    on: bool,
    text: &[u8],
) {
    art(f, r, if on { look.on } else { look.key });
    if on {
        lit(f, r, font, text);
    } else {
        centre_in(f, r, font, TEXT, text);
    }
}

/// A word on a lit key: white in both looks, over its shadow (R1147; pure
/// white, the words' own near-white was 4.46:1 on the light look's key).
fn lit(f: &mut Frame, r: Rect, font: &'static Font, text: &[u8]) {
    let under = Rect::new(r.x + 1, r.y + 1, r.w, r.h);
    centre_in(f, under, font, LIT_SHADOW, text);
    centre_in(f, r, font, kit::keep(0xFFFF_FFFF), text);
}

/// A suggested word, cut to its key at a letter with "..", never over its
/// neighbor.
fn suggestion(f: &mut Frame, r: Rect, font: &'static Font, text: &[u8]) {
    let room = r.w - 10;
    if font.width(text) <= room {
        return centre_in(f, r, font, TEXT, text);
    }
    let mut cut = [0u8; SUGGESTION + 2];
    let n = words::fit(font, text, room - font.width(b".."));
    cut[..n].copy_from_slice(&text[..n]);
    cut[n..n + 2].copy_from_slice(b"..");
    centre_in(f, r, font, TEXT, &cut[..n + 2]);
}

/// `text` centred in `r`, by its capitals' height (2026-10-31: letters
/// sat low in their keys).
pub(crate) fn centre_in(f: &mut Frame, r: Rect, font: &'static Font, color: Argb, text: &[u8]) {
    let w = font.width(text);
    let cap_h = u16::from(font.ascent) * 7 / 10;
    let base = r.y + (r.h + cap_h) / 2;
    f.text(r.x + r.w.saturating_sub(w) / 2, base, font, color, text);
}

const PANEL_LEFT: Argb = rp_draw::look::theme(0xF40C_1014);
const PANEL_RIGHT: Argb = rp_draw::look::theme(0xF020_262C);
/// Under a lit key's word.
pub(crate) const LIT_SHADOW: Argb = kit::keep(0xB000_1030);
/// The dark word on an accent fill (the recorder's and the lock's keys).
pub(crate) const DONE_TEXT: Argb = rp_draw::look::theme(0xFF06_121C);

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    /// Every state the keyboard has, in every size.
    fn all() -> impl Iterator<Item = Keyboard> {
        KeySize::ALL.into_iter().flat_map(|size| {
            (0..16u8).flat_map(move |b| {
                [0, 0b001, 0b010, 0b101, 0b111]
                    .into_iter()
                    .flat_map(move |words| {
                        // none, then each alphabet a field may be in (an
                        // e-mail's and a number's never is)
                        let n = if b & 12 == 0 { 4 } else { 1 };
                        (0..n).map(move |a| Keyboard {
                            shift: b & 1 != 0,
                            symbols: b & 2 != 0,
                            pad: b & 4 != 0,
                            email: b & 8 != 0,
                            size,
                            words,
                            alphabets: u8::from(a > 0) * 3,
                            letters: u8::max(a, 1) - 1,
                        })
                    })
            })
        })
    }

    fn caps(kb: &Keyboard) -> Vec<(Cap, Rect)> {
        (0..CAPS).filter_map(|i| kb.cap(i)).collect()
    }

    #[test]
    fn every_key_is_inside_the_panel_and_none_overlap() {
        for kb in all() {
            let caps = caps(&kb);
            assert!(kb.cap(CAPS).is_none());
            assert!(caps.len() >= 19, "{kb:?}");
            for (i, (c, a)) in caps.iter().enumerate() {
                assert!(kb.covers(a.x, a.y) && kb.covers(a.right() - 1, a.y + a.h - 1));
                assert!(
                    a.right() <= W && a.w >= if kb.letters == 2 { 34 } else { 36 } && a.h >= 30,
                    "{kb:?} {c:?} {a:?}"
                );
                // 10 px clear of the softkey bar (the mark, 2026-10-31).
                assert!(a.y + a.h + 10 <= super::super::H - 40, "{kb:?} {c:?} {a:?}");
                for (_, b) in &caps[i + 1..] {
                    let x = a.intersect(b);
                    assert!(x.w == 0 || x.h == 0, "{kb:?} {a:?} {b:?}");
                }
            }
        }
    }

    /// The owner. No row of the panel has a hole a key would fit in,
    /// whatever is up.
    #[test]
    fn no_row_has_a_blank_place() {
        for kb in all() {
            let mut caps = caps(&kb);
            caps.sort_by_key(|(_, r)| (r.y, r.x));
            for p in caps.windows(2) {
                let (a, b) = (p[0].1, p[1].1);
                if a.y == b.y {
                    assert!(b.x - a.right() <= 6, "{kb:?}: {:?} {:?}", p[0], p[1]);
                } else {
                    // a row ends, and the next starts, near the side (the
                    // middle letters half a key in)
                    assert!(
                        a.right() >= 450 && b.x <= 30,
                        "{kb:?}: {:?} {:?}",
                        p[0],
                        p[1]
                    );
                    assert!(b.y - (a.y + a.h) <= 8, "{kb:?}: {:?} {:?}", p[0], p[1]);
                }
            }
        }
    }

    #[test]
    fn every_size_keeps_every_job() {
        for size in KeySize::ALL {
            for pad in [false, true] {
                let kb = Keyboard {
                    pad,
                    size,
                    ..Keyboard::default()
                };
                let sym = Keyboard {
                    symbols: true,
                    ..kb
                };
                for want in [Cap::Paste, Cap::FromPc, Cap::Delete, Cap::Done] {
                    assert!(
                        [kb, sym]
                            .iter()
                            .any(|k| caps(k).iter().any(|c| c.0 == want)),
                        "{size:?} pad {pad}: {want:?}"
                    );
                }
                let words = Keyboard { words: 0b101, ..kb };
                for n in [0, 2] {
                    assert!(caps(&words).iter().any(|c| c.0 == Cap::Suggest(n)));
                }
                assert!(!caps(&words).iter().any(|c| c.0 == Cap::Suggest(1)));
            }
        }
    }

    #[test]
    fn the_pad_types_a_phone_number_and_the_email_keyboard_has_com() {
        for size in KeySize::ALL {
            let kb = Keyboard {
                size,
                ..Keyboard::default()
            };
            let pad = Keyboard { pad: true, ..kb };
            for c in b"0123456789+*# -." {
                assert!(pad.cap_of(*c).is_some(), "{size:?} {}", *c as char);
            }
            let mail = Keyboard { email: true, ..kb };
            assert!(caps(&mail).iter().any(|c| c.0 == Cap::Com));
            assert!(!caps(&kb).iter().any(|c| c.0 == Cap::Com));
        }
    }

    /// What every key and every hold types, in one size.
    fn typed(size: KeySize) -> std::collections::BTreeSet<char> {
        let mut out = std::collections::BTreeSet::new();
        for kb in all().filter(|k| k.size == size && k.words == 0 && !k.pad) {
            for i in 0..CAPS {
                match kb.cap(i) {
                    Some((Cap::Char(c), _)) => _ = out.insert(char::from(c)),
                    Some((Cap::Letter(c), _)) => _ = out.insert(c),
                    _ => {}
                }
                if let Some(h) = kb.hold(i, None) {
                    out.extend(&h.say[..usize::from(h.n)]);
                }
            }
        }
        out
    }

    /// Nothing the OS can draw is out of reach (docs/design/accents.md:
    /// "All of Europe"), and nothing offered can't be drawn.
    /// Weather's names keep exactly what the fonts draw: its list is code,
    /// smaller than the fonts' table, so it is held to it here.
    #[test]
    fn weather_keeps_what_the_fonts_draw() {
        let codes: &[u16] = &crate::real_fonts::MORE;
        for c in 0xA0..=0xFFFFu32 {
            let Some(ch) = char::from_u32(c) else {
                continue;
            };
            let name = rp_weather::Name::from_text(ch.encode_utf8(&mut [0; 4]).as_bytes());
            let kept = name.as_str().chars().eq([ch]);
            assert_eq!(kept, codes.contains(&(c as u16)), "{c:04X} {ch}");
        }
    }

    /// R1019: a Cyrillic or Greek letter that looks as a plain one is that
    /// one's picture, kept once; one of its own has ink of its own.
    #[test]
    fn greek_and_cyrillic_draw_and_share_the_plain_letters() {
        use crate::real_fonts::{LABEL, TITLE, UI};
        let ink = |f: &rp_draw::Font, t: &str| {
            let (_, l) = f.letters(t.as_bytes()).next().expect(t);
            let mut rows = std::vec![std::vec![0u8; l.w.into()]; l.h.into()];
            for (y, r) in rows.iter_mut().enumerate() {
                assert!(l.row_into(y, r), "{t} row {y}");
            }
            assert!(rows.iter().flatten().any(|&c| c > 0), "{t} is blank");
            (l.left, l.top, rows)
        };
        for f in [&UI, &LABEL, &TITLE] {
            for (one, plain) in [("А", "A"), ("Р", "P"), ("о", "o"), ("Ο", "O"), ("Ζ", "Z")] {
                assert_eq!(ink(f, one), ink(f, plain), "{one}");
            }
            for &c in crate::real_fonts::MORE
                .iter()
                .filter(|c| matches!(c, 0x370..=0x4FF))
            {
                ink(
                    f,
                    char::from_u32(c.into()).unwrap().encode_utf8(&mut [0; 4]),
                );
            }
            assert_eq!(f.letters("Кино Μάνος".as_bytes()).count(), 10);
        }
    }

    #[test]
    fn every_letter_the_fonts_draw_can_be_typed_in_every_size() {
        for size in KeySize::ALL {
            let typed = typed(size);
            for c in ' '..='~' {
                assert!(typed.contains(&c), "{size:?}: {c}");
            }
            let codes: &[u16] = &crate::real_fonts::MORE;
            // (Greek and Cyrillic too, each switched on: R1282)
            for &c in codes {
                let c = char::from_u32(c.into()).unwrap();
                assert!(typed.contains(&c), "{size:?}: {c} (U+{:04X})", c as u32);
            }
            for &c in typed.iter().filter(|c| !c.is_ascii()) {
                assert!(
                    codes.contains(&(c as u16)),
                    "{size:?}: {c} not in the fonts"
                );
            }
        }
    }

    /// R1282: with no alphabet switched on the keyboard is as it was, key
    /// for key; with one, only `@`'s key is another, and it goes between
    /// English and that one alone; `@` is on the symbols.
    #[test]
    fn an_alphabet_takes_only_the_at_key_and_goes_between_those_switched_on() {
        for off in all().filter(|k| k.alphabets == 0 && !k.pad && !k.email) {
            assert!(off.alphabet_key().is_none());
            let on = Keyboard {
                alphabets: 2,
                ..off
            };
            let at = |k: &Keyboard| (0..CAPS).filter_map(|i| k.cap(i)).collect::<Vec<_>>();
            for (a, b) in at(&off).into_iter().zip(at(&on)) {
                assert_eq!(a.1, b.1);
                let turned = (a.0, b.0) == (Cap::Char(b'@'), Cap::Alphabet);
                assert!(a.0 == b.0 || turned && !off.symbols, "{off:?} {a:?} {b:?}");
            }
            let signs = Keyboard {
                symbols: true,
                ..on
            };
            assert!(signs.cap_of(b'@').is_some());
        }
        for (has, want) in [
            (1, &[1, 0, 1][..]),
            (2, &[2, 0]),
            (3, &[1, 2, 0]),
            (0, &[0]),
        ] {
            let mut kb = Keyboard {
                alphabets: has,
                ..Keyboard::default()
            };
            for &w in want {
                kb.press(Cap::Alphabet);
                assert_eq!(kb.letters, w, "{has:b}");
            }
        }
    }

    #[test]
    fn a_hold_stays_on_the_screen_over_its_key_with_the_first_choice_nearest() {
        for kb in all() {
            for i in 0..CAPS {
                let (Some(h), Some((_, key))) = (kb.hold(i, Some((0, 0))), kb.cap(i)) else {
                    continue;
                };
                assert!(h.r.x >= 2 && h.r.right() <= W - 2, "{kb:?} {h:?}");
                assert!(h.r.y + h.r.h < key.y && h.r.y > 300, "{kb:?} {h:?}");
                assert_eq!(h.at, Some(0));
                for k in 0..h.n {
                    let r = h.key(k);
                    assert!(r.x >= h.r.x + 6 && r.right() + 3 <= h.r.right() && r.w >= 36);
                    // a slide along the key itself, or along the choices
                    for y in [key.y + key.h / 2, r.y + 20] {
                        let mut g = h;
                        g.from = None;
                        g.follow((r.x + r.w / 2, y), key);
                        assert_eq!(g.at, Some(k), "{kb:?} {h:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_hold_chooses_only_once_the_stylus_moves_and_nothing_far_away() {
        let kb = Keyboard::default();
        let e = kb.cap_of(b'e').unwrap();
        let (_, key) = kb.cap(e).unwrap();
        let at = (key.right() - 2, key.y + 10);
        let mut h = kb.hold(e, Some(at)).unwrap();
        h.follow((at.0 + 5, at.1), key);
        assert_eq!(h.at, Some(0), "a shaking hand");
        h.follow((h.key(3).x + 9, at.1), key);
        assert_eq!(h.say[usize::from(h.at.unwrap())], 'ë');
        h.follow((h.key(3).x + 9, 200), key);
        assert_eq!(h.at, None, "well off them");
        h.follow((0, at.1), key);
        assert_eq!(h.at, None);
        // the D-pad's arrows go the way they point, on either half
        for c in *b"eo" {
            let mut h = kb.hold(kb.cap_of(c).unwrap(), None).unwrap();
            let x = |h: &Hold| h.key(h.at.unwrap()).x;
            let first = x(&h);
            let away = first < W / 2;
            h.step(away);
            assert_eq!(x(&h) > first, away);
            h.step(!away);
            h.step(!away);
            assert_eq!(x(&h), first, "it stops at the end");
        }
    }

    #[test]
    fn the_d_pad_walks_to_every_key() {
        for kb in all() {
            let mut seen = vec![kb.home()];
            let mut k = 0;
            while let Some(&i) = seen.get(k) {
                k += 1;
                for way in [Key::Up, Key::Down, Key::Left, Key::Right] {
                    if let Some(j) = kb.beside(i, way)
                        && !seen.contains(&j)
                    {
                        seen.push(j);
                    }
                }
            }
            assert_eq!(seen.len(), caps(&kb).len(), "{kb:?}");
        }
    }

    #[test]
    fn large_symbols_turn_their_page_and_stay_on_it() {
        let mut kb = Keyboard {
            size: KeySize::Large,
            symbols: true,
            ..Keyboard::default()
        };
        assert!(kb.cap_of(b'{').is_none());
        kb.press(Cap::Shift);
        assert!(kb.cap_of(b'{').is_some());
        kb.press(Cap::Char(b'{'));
        assert!(kb.shift, "the page stays while signs are typed");
        kb.press(Cap::Symbols);
        assert!(!kb.shift && !kb.symbols, "small letters after them");
    }
}
