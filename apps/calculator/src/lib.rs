//! Calculator, version 2 ([calculator-rule0.md](../../../docs/design/calculator-rule0.md)):
//! an app program ([`rp_app::Program`]).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile 5 worked each key as it
//! came (2 + 3 x 4 = 20) in binary floats, with memory keys and nothing
//! else; the iPhone keeps a history and converts units and money, Soulver
//! does tips and dates in words. Ours keeps the whole sum as typed and
//! works it with school precedence on exact decimals (`rp_pim::expr`),
//! shows the answer live, keeps a tape to reuse, brings back WM's memory
//! keys, and adds scientific keys (our own series: the X51v has no FPU),
//! units, money at the European Central Bank's daily rates, tip and split,
//! and dates, each a mode one chip away.

#![no_std]
#![forbid(unsafe_code)]

use rp_app::did;
use rp_app::kit::{self, DIM, TEXT, tint};
use rp_app::menu::{self, Menu, Setting};
use rp_app::{Ctx, Event, Field, Frame, Key, MARGIN, Program, Rect, Reply, Text, W, WIDE};
use rp_pim::calc::Dec;
use rp_pim::store::{Kind, tag};
use rp_pim::{date, expr};

/// The modes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// The keypad.
    Basic,
    /// The scientific keys.
    Scientific,
    /// Units.
    Units,
    /// Money.
    Money,
    /// Tip and split.
    Tip,
    /// Dates.
    Dates,
}

/// The modes' names in full (the band's line on an empty tape).
const MODE_NAMES: [&[u8]; 6] = [
    b"Basic",
    b"Scientific",
    b"Units",
    b"Money",
    b"Tip and split",
    b"Dates",
];
/// The modes, as tabs along the foot (R469: every app's views are its foot
/// tabs; they were chips under the title bar).
const MODES: [&[u8]; 6] = [b"Basic", b"Sci", b"Units", b"Money", b"Tip", b"Dates"];
const MODE_LIST: [Mode; 6] = [
    Mode::Basic,
    Mode::Scientific,
    Mode::Units,
    Mode::Money,
    Mode::Tip,
    Mode::Dates,
];
/// The mode chips, left of the three-dot key (R412).
const CHIPS: Rect = Rect::new(MARGIN, kit::FOOT.y + 2, WIDE, kit::FOOT.h - 2);

/// Calculator's settings (R412's one page).
const SETTINGS: [Setting; 1] = [Setting {
    section: b"OPENING",
    word: b"Opens in",
    options: &[b"Basic", b"The mode last used"],
    tone: false,
}];
const TOP: u16 = kit::CONTENT.y;
const BOTTOM: u16 = kit::CONTENT.y + kit::CONTENT.h;

/// A key: its face, what it types (or does), and its kind (0 digit, 1
/// operator, 2 equals, 3 function).
type KeyDef = (&'static [u8], &'static [u8], u8);

/// The memory keys: WM's MC, MR, M+ with M- and MS (a number stored,
/// replacing what memory held), five across as Windows' own calculator
/// has them.
const MEMORY: [KeyDef; 5] = [
    (b"MC", b"MC", 3),
    (b"MR", b"MR", 3),
    (b"M+", b"M+", 3),
    (b"M-", b"M-", 3),
    (b"MS", b"MS", 3),
];

const BASIC_REST: [[KeyDef; 4]; 5] = [
    [
        (b"C", b"C", 3),
        (b"( )", b"()", 3),
        (b"%", b"%", 3),
        (b"/", b"/", 1),
    ],
    [
        (b"7", b"7", 0),
        (b"8", b"8", 0),
        (b"9", b"9", 0),
        (b"x", b"x", 1),
    ],
    [
        (b"4", b"4", 0),
        (b"5", b"5", 0),
        (b"6", b"6", 0),
        (b"-", b"-", 1),
    ],
    [
        (b"1", b"1", 0),
        (b"2", b"2", 0),
        (b"3", b"3", 0),
        (b"+", b"+", 1),
    ],
    [
        (b"+/-", b"NEG", 0),
        (b"0", b"0", 0),
        (b".", b".", 0),
        (b"=", b"=", 2),
    ],
];

/// Basic's keys, row by row (the memory row five across).
const BASIC: [&[KeyDef]; 6] = [
    &MEMORY,
    &BASIC_REST[0],
    &BASIC_REST[1],
    &BASIC_REST[2],
    &BASIC_REST[3],
    &BASIC_REST[4],
];

const SCIENTIFIC_ROWS: [[KeyDef; 4]; 6] = [
    [
        (b"sin", b"s(", 3),
        (b"cos", b"c(", 3),
        (b"tan", b"t(", 3),
        (b"DEG", b"ANG", 3),
    ],
    [
        (b"ln", b"l(", 3),
        (b"log", b"L(", 3),
        (b"x^2", b"^2", 3),
        (b"x^y", b"^", 3),
    ],
    [
        (b"sqrt", b"q(", 3),
        (b"pi", b"p", 3),
        (b"e", b"e", 3),
        (b"n!", b"!", 3),
    ],
    [
        (b"(", b"(", 3),
        (b")", b")", 3),
        (b"1/x", b"^~1", 3),
        (b"/", b"/", 1),
    ],
    [
        (b"EE", b"x10^", 3),
        (b"INV", b"INV", 3),
        (b"DEL", b"DEL", 3),
        (b"x", b"x", 1),
    ],
    [
        (b"C", b"C", 3),
        (b"-", b"-", 1),
        (b"+", b"+", 1),
        (b"=", b"=", 2),
    ],
];

/// Scientific's keys, row by row.
const SCIENTIFIC: [&[KeyDef]; 6] = [
    &SCIENTIFIC_ROWS[0],
    &SCIENTIFIC_ROWS[1],
    &SCIENTIFIC_ROWS[2],
    &SCIENTIFIC_ROWS[3],
    &SCIENTIFIC_ROWS[4],
    &SCIENTIFIC_ROWS[5],
];

/// A unit: its name and its size in its category's base unit.
type Unit = (&'static [u8], &'static [u8]);

/// Units: the categories, and in each, units with their size in the base
/// unit (temperatures are worked apart).
const UNITS: [(&[u8], [Unit; 4]); 6] = [
    (
        b"LENGTH",
        [
            (b"mi", b"1609.344"),
            (b"km", b"1000"),
            (b"ft", b"0.3048"),
            (b"m", b"1"),
        ],
    ),
    (
        b"WEIGHT",
        [
            (b"lb", b"0.45359237"),
            (b"kg", b"1"),
            (b"oz", b"0.028349523125"),
            (b"g", b"0.001"),
        ],
    ),
    (
        b"VOLUME",
        [
            (b"gal", b"3.785411784"),
            (b"l", b"1"),
            (b"cup", b"0.2365882365"),
            (b"ml", b"0.001"),
        ],
    ),
    (
        b"TEMP",
        [(b"F", b""), (b"C", b""), (b"K", b""), (b"F", b"")],
    ),
    (
        b"SPEED",
        [
            (b"mph", b"0.44704"),
            (b"km/h", b"0.277777777778"),
            (b"knot", b"0.514444444444"),
            (b"m/s", b"1"),
        ],
    ),
    (
        b"DATA",
        [
            (b"MB", b"1000000"),
            (b"MiB", b"1048576"),
            (b"GB", b"1000000000"),
            (b"KB", b"1000"),
        ],
    ),
];

/// Tape lines kept (each about 70 bytes; three show, a drag scrolls).
const TAPE_MAX: usize = 24;
/// Tape lines shown at once.
const TAPE_SHOWN: usize = 1;
/// The modes' small pad's top (the tip's three rows above it).
const PAD_TOP: u16 = TOP + 160 + 58 + 52 + 10;
/// The display's glass under the tape: the sum's line and the answer's
/// large digits with their tails (a comma's falls 15 px under its line).
const GLASS: u16 = 104;
/// A tape line's height.
const TAPE_LINE: u16 = 46;
/// A hold this many ticks (about 30 ms each: half a second) copies.
const HOLD_TICKS: u8 = 16;
/// The COPIED mark shows this many ticks (about a second).
const COPIED_TICKS: u8 = 32;
/// A stylus that moves more than this (pixels) scrolls, not taps (R841:
/// the one measured value, [`rp_app::scroll::DRAG_PX`]).
const SLOP: u16 = rp_app::scroll::DRAG_PX;

/// The stylus on the tape.
#[derive(Clone, Copy)]
struct TapePen {
    y0: u16,
    back0: usize,
    line: Option<usize>,
    moved: bool,
    held: u8,
}

/// The Calculator program.
pub struct Calculator {
    mode: Mode,
    /// The sum as typed, in `rp_pim::expr`'s letters.
    expr: [u8; expr::MAX],
    n: usize,
    /// The tape: sums worked and their answers, newest last.
    tape: [(Text<40>, Text<24>); TAPE_MAX],
    n_tape: usize,
    /// Lines scrolled back from the newest (a drag on the tape).
    back: usize,
    /// The D-pad's target (R203): every key, chip and tape line a
    /// stylus can tap.
    focus: kit::Focus,
    /// The three-dot menu (R412), the Settings or About page shown, the
    /// settings (one byte each and the mode last used, read once), their
    /// rows and the D-pad's row on the page.
    menu: Menu,
    page: Option<menu::Pick>,
    prefs: [u8; SETTINGS.len() + 1],
    prefs_read: bool,
    set_rows: [Rect; SETTINGS.len()],
    set_focus: Option<usize>,
    /// The stylus on the tape: where it went down, the scroll then, the
    /// line under it, whether it moved and the ticks it has been held.
    pen: Option<TapePen>,
    /// A line copied by a hold, and the ticks its COPIED mark shows.
    copied: Option<(usize, u8)>,
    memory: Option<Dec>,
    radians: bool,
    inverse: bool,
    /// Units: the category and the from and to units; the value typed.
    cat: usize,
    from: usize,
    to: usize,
    /// Tip: the bill typed, the percent chosen, the people.
    tip_pct: u8,
    people: u8,
    /// Dates: the two days, and which one the keys move.
    d0: i32,
    d1: i32,
    /// A number typed in the units, money and tip modes.
    entry: [u8; 16],
    entry_n: usize,
    /// Money: the rates (units per euro, millionths), their day, whether
    /// the store was read for them and whether to ask the network; the
    /// currencies converted between (indices in the rates, the euro last).
    rates: [([u8; 3], u64); 40],
    n_rates: usize,
    rates_day: Option<i32>,
    rates_read: bool,
    want_rates: bool,
    cur_from: usize,
    cur_to: usize,
}

/// The currencies offered first, the US default first.
const CURRENCIES: [&[u8; 3]; 8] = [
    b"USD", b"EUR", b"GBP", b"CAD", b"MXN", b"JPY", b"AUD", b"CHF",
];

impl Calculator {
    /// A calculator in `mode` on `today`.
    #[must_use]
    pub fn new(mode: Mode, today: i32) -> Self {
        Self {
            mode,
            expr: [0; expr::MAX],
            n: 0,
            tape: [(Text::EMPTY, Text::EMPTY); TAPE_MAX],
            n_tape: 0,
            back: 0,
            focus: kit::Focus::default(),
            menu: Menu::new(),
            page: None,
            prefs: [0; SETTINGS.len() + 1],
            prefs_read: false,
            set_rows: [Rect::new(0, 0, 0, 0); SETTINGS.len()],
            set_focus: None,
            pen: None,
            copied: None,
            memory: None,
            radians: false,
            inverse: false,
            cat: 0,
            from: 0,
            to: 1,
            tip_pct: 20,
            people: 2,
            d0: today,
            d1: today,
            entry: [0; 16],
            entry_n: 0,
            rates: [([0; 3], 0); 40],
            n_rates: 0,
            rates_day: None,
            rates_read: false,
            want_rates: false,
            cur_from: 0,
            cur_to: 1,
        }
    }

    /// The rates read from the ECB's daily file (the network's answer,
    /// and the previews' canned one); the euro added as 1.
    pub fn set_rates_from(&mut self, answer: &[u8]) -> bool {
        let mut found = [rp_pim::net::Rate {
            code: [0; 3],
            micro: 0,
        }; 39];
        let (n, day) = rp_pim::net::ecb(answer, &mut found);
        if n == 0 {
            return false;
        }
        for (slot, r) in self.rates.iter_mut().zip(&found[..n]) {
            *slot = (r.code, r.micro);
        }
        self.rates[n] = (*b"EUR", 1_000_000);
        self.n_rates = n + 1;
        self.rates_day = day;
        true
    }

    /// The rates kept in the store as one record (`Data` "rates": the day,
    /// then `CODE=millionths;` each), read once.
    fn rates_kept(&mut self, cx: &Ctx) {
        if self.rates_read {
            return;
        }
        self.rates_read = true;
        let Some(cell) = cx.pim else { return };
        let Ok(guard) = cell.try_borrow() else { return };
        let Some(store) = guard.as_ref() else { return };
        let Some(r) = store
            .all(Kind::Data)
            .find(|r| r.text(tag::NAME) == b"rates")
        else {
            return;
        };
        let t = r.text(tag::TEXT);
        let mut n = 0;
        for part in t.split(|&c| c == b';') {
            if let Some(day) = part.strip_prefix(b"day=") {
                self.rates_day = day.iter().try_fold(0i32, |v, &c| {
                    c.is_ascii_digit().then(|| v * 10 + i32::from(c - b'0'))
                });
            } else if part.len() > 4 && part[3] == b'=' && n < self.rates.len() {
                let v = part[4..].iter().try_fold(0u64, |v, &c| {
                    c.is_ascii_digit().then(|| v * 10 + u64::from(c - b'0'))
                });
                if let Some(v) = v {
                    self.rates[n] = ([part[0], part[1], part[2]], v);
                    n += 1;
                }
            }
        }
        self.n_rates = n;
    }

    /// The rates kept in the store for offline use.
    fn keep_rates(&self, cx: &Ctx) {
        let mut t = [0u8; 1200];
        let mut k = 0;
        let mut put = |b: &[u8], k: &mut usize| {
            for &c in b {
                if *k < t.len() {
                    t[*k] = c;
                    *k += 1;
                }
            }
        };
        if let Some(d) = self.rates_day {
            put(b"day=", &mut k);
            let mut b = [0u8; 12];
            let n = num(&mut b, d.max(0) as u32);
            put(&b[..n], &mut k);
            put(b";", &mut k);
        }
        for (code, v) in &self.rates[..self.n_rates] {
            put(code, &mut k);
            put(b"=", &mut k);
            let mut b = [0u8; 20];
            let mut i = b.len();
            let mut v = *v;
            loop {
                i -= 1;
                b[i] = b'0' + (v % 10) as u8;
                v /= 10;
                if v == 0 {
                    break;
                }
            }
            put(&b[i..], &mut k);
            put(b";", &mut k);
        }
        let Some(cell) = cx.pim else { return };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        let id = store
            .all(Kind::Data)
            .find(|r| r.text(tag::NAME) == b"rates")
            .map(|r| r.id);
        let _ = store.put(
            Kind::Data,
            id,
            &[(tag::NAME, b"rates"), (tag::TEXT, &t[..k])],
        );
    }

    /// Currency `code`'s rate (units per euro, millionths).
    fn rate(&self, code: &[u8; 3]) -> Option<u64> {
        self.rates[..self.n_rates]
            .iter()
            .find(|(c, _)| c == code)
            .map(|(_, v)| *v)
    }

    /// `v` in currency `from` as currency `to`, through the euro.
    fn exchange(&self, v: Dec, from: &[u8; 3], to: &[u8; 3]) -> Option<Dec> {
        let (a, b) = (self.rate(from)?, self.rate(to)?);
        let micro = |m: u64| Dec::whole(m as i64).over(Dec::whole(1_000_000)).ok();
        v.over(micro(a)?).ok()?.times(micro(b)?).ok()
    }

    /// Types `keys` (faces' actions, as a tap would): the previews.
    pub fn type_keys(&mut self, keys: &[&[u8]]) {
        for k in keys {
            self.press(k);
        }
    }

    /// Sets the number typed in units, money and tip (the previews).
    pub fn set_entry(&mut self, s: &[u8]) {
        let n = s.len().min(self.entry.len());
        self.entry[..n].copy_from_slice(&s[..n]);
        self.entry_n = n;
    }

    /// Moves the second date `days` on (the previews).
    pub fn set_dates(&mut self, d0: i32, d1: i32) {
        self.d0 = d0;
        self.d1 = d1;
    }

    fn push(&mut self, s: &[u8]) {
        for &c in s {
            if self.n < self.expr.len() {
                self.expr[self.n] = c;
                self.n += 1;
            }
        }
    }

    fn last_is_value(&self) -> bool {
        self.n > 0
            && matches!(
                self.expr[self.n - 1],
                b'0'..=b'9' | b'.' | b')' | b'p' | b'e' | b'%' | b'!'
            )
    }

    fn opens(&self) -> i32 {
        self.expr[..self.n].iter().fold(0, |k, &c| match c {
            b'(' => k + 1,
            b')' => k - 1,
            _ => k,
        })
    }

    /// The value of the sum so far (the live answer), if whole.
    fn value(&self) -> Option<Dec> {
        expr::eval(&self.expr[..self.n], self.radians).ok()
    }

    /// Writes `d` as typed letters (a minus as `~`).
    fn put_dec(&mut self, d: Dec) {
        let mut b = [0u8; 32];
        let n = d.show(0, &mut b);
        for &c in &b[..n] {
            self.push(&[if c == b'-' { b'~' } else { c }]);
        }
    }

    fn press(&mut self, k: &[u8]) {
        match k {
            b"C" => {
                self.n = 0;
                did::did(did::w(2));
            }
            b"DEL" => {
                did::did(did::w(3));
                self.n = self.n.saturating_sub(1);
                // A function's letter goes with its bracket.
                if self.n > 0 && b"sctSCTlLq".contains(&self.expr[self.n - 1]) {
                    self.n -= 1;
                }
            }
            b"=" => {
                if let Some(v) = self.value() {
                    let mut shown = [0u8; 64];
                    let sn = self.shown(&mut shown);
                    let sum = &self.expr[..self.n];
                    let has = |of: &[u8]| sum.iter().any(|c| of.contains(c));
                    for (row, yes) in [
                        (did::w(1), has(b"+-x/")),
                        (did::b(2), has(b"(")),
                        (did::b(5), has(b"sctSCTlLe^!")),
                        (did::w(4), has(b"q%~")),
                    ] {
                        if yes {
                            did::did(row);
                        }
                    }
                    let mut ans = [0u8; 32];
                    let an = v.show(b',', &mut ans);
                    // The answer just given, "=" pressed again: nothing
                    // new worked, no line (it added "25" over and over:
                    // the photo, 2026-11-15).
                    if !self.is_sum()
                        && self.n_tape > 0
                        && self.tape[self.n_tape - 1].1.get() == &ans[..an]
                    {
                        return;
                    }
                    if self.n_tape == self.tape.len() {
                        self.tape.copy_within(1.., 0);
                        self.n_tape -= 1;
                    }
                    self.tape[self.n_tape] = (Text::of(&shown[..sn]), Text::of(&ans[..an]));
                    self.n_tape += 1;
                    // A new answer brings the tape back to its newest.
                    self.back = 0;
                    self.n = 0;
                    self.put_dec(v);
                }
            }
            b"()" => {
                if self.opens() > 0 && self.last_is_value() {
                    self.push(b")");
                } else {
                    if self.last_is_value() {
                        self.push(b"x");
                    }
                    self.push(b"(");
                }
            }
            b"NEG" => {
                // The minus goes before the last number typed.
                let mut at = self.n;
                while at > 0 && matches!(self.expr[at - 1], b'0'..=b'9' | b'.') {
                    at -= 1;
                }
                if at > 0 && self.expr[at - 1] == b'~' {
                    self.expr.copy_within(at..self.n, at - 1);
                    self.n -= 1;
                } else if self.n < self.expr.len() {
                    self.expr.copy_within(at..self.n, at + 1);
                    self.expr[at] = b'~';
                    self.n += 1;
                }
            }
            b"MC" => self.memory = None,
            // MS: the number shown stored, whatever memory held (WM's MS)
            b"MS" => {
                if let Some(v) = self.value() {
                    self.memory = Some(v);
                    did::did(did::w(6));
                }
            }
            b"MR" => {
                if let Some(m) = self.memory {
                    if self.last_is_value() {
                        self.push(b"x");
                    }
                    self.put_dec(m);
                    did::did(did::w(5));
                    did::did(did::b(4));
                }
            }
            b"M+" | b"M-" => {
                if let Some(v) = self.value() {
                    let m = self.memory.unwrap_or(Dec::ZERO);
                    let r = if k == b"M+" { m.plus(v) } else { m.minus(v) };
                    self.memory = r.ok();
                }
            }
            b"ANG" => self.radians = !self.radians,
            b"INV" => self.inverse = !self.inverse,
            _ => {
                // Inverse turns sin, cos and tan into their arcs.
                let k: &[u8] = match (self.inverse, k) {
                    (true, b"s(") => b"S(",
                    (true, b"c(") => b"C(",
                    (true, b"t(") => b"T(",
                    _ => k,
                };
                if k.ends_with(b"(") && self.last_is_value() {
                    self.push(b"x");
                }
                self.push(k);
                self.inverse = false;
            }
        }
    }

    /// The sum as people read it ("sin(30) + 2^10"): its length.
    fn shown(&self, out: &mut [u8; 64]) -> usize {
        let mut n = 0;
        let mut put = |s: &[u8], n: &mut usize| {
            for &c in s {
                if *n < out.len() {
                    out[*n] = c;
                    *n += 1;
                }
            }
        };
        for &c in &self.expr[..self.n] {
            match c {
                b's' => put(b"sin", &mut n),
                b'c' => put(b"cos", &mut n),
                b't' => put(b"tan", &mut n),
                b'S' => put(b"asin", &mut n),
                b'C' => put(b"acos", &mut n),
                b'T' => put(b"atan", &mut n),
                b'l' => put(b"ln", &mut n),
                b'L' => put(b"log", &mut n),
                b'q' => put(b"sqrt", &mut n),
                b'p' => put(b"pi", &mut n),
                b'~' => put(b"-", &mut n),
                b'+' | b'-' | b'x' | b'/' => put(&[b' ', c, b' '], &mut n),
                _ => put(&[c], &mut n),
            }
        }
        n
    }

    fn keys(&self) -> &'static [&'static [KeyDef]; 6] {
        if self.mode == Mode::Scientific {
            &SCIENTIFIC
        } else {
            &BASIC
        }
    }

    /// Where key (row, column) is on the keypad that starts at `top`, in a
    /// row of `across` keys (four, or the memory row's five).
    fn key_rect(top: u16, r: usize, c: usize, across: usize) -> Rect {
        let kh = (BOTTOM - top) / 6 - 4;
        // four keys of 108 with 5 between fill 4 x 113 - 5 = 447
        let pitch = (447 + 5) / across as u16;
        Rect::new(
            MARGIN + c as u16 * pitch,
            top + r as u16 * (kh + 4),
            pitch - 5,
            kh,
        )
    }

    /// Everything on the screen a stylus can tap, for the D-pad: the mode
    /// chips first, then the mode's keys and chips, the tape's lines last
    /// (so a key keeps its place in the list as the tape grows).
    fn targets(&self) -> ([Rect; 40], usize) {
        let mut t = [Rect::new(0, 0, 0, 0); 40];
        let mut n = 0;
        let mut add = |r: Rect| {
            if n < t.len() {
                t[n] = r;
                n += 1;
            }
        };
        for k in 0..6 {
            add(Rect::new(
                CHIPS.x + k * (CHIPS.w / 6),
                CHIPS.y,
                CHIPS.w / 6,
                CHIPS.h,
            ));
        }
        // The three-dot key, right of the chips (R412).
        add(menu::MORE);
        let pad = |add: &mut dyn FnMut(Rect)| {
            for r in 0..3 {
                for c in 0..4 {
                    add(Self::pad_rect(r, c));
                }
            }
        };
        match self.mode {
            Mode::Basic | Mode::Scientific => {
                let top = self.keypad_top();
                for (r, row) in self.keys().iter().enumerate() {
                    for c in 0..row.len() {
                        add(Self::key_rect(top, r, c, row.len()));
                    }
                }
                add(self.display_rect());
                for k in 0..self.tape_window().1 {
                    add(self.tape_rect(k));
                }
            }
            Mode::Units => {
                for k in 0..6 {
                    add(Rect::new(8 + k * ((W - 16) / 6), TOP, (W - 16) / 6, 28));
                }
                add(Rect::new(MARGIN + 12, TOP + 50, 96, 32));
                add(Rect::new(MARGIN + 12, TOP + 142, 96, 32));
                pad(&mut add);
            }
            Mode::Money => {
                if self.n_rates > 0 {
                    add(Rect::new(MARGIN + 12, TOP + 20, 96, 32));
                    add(Rect::new(MARGIN + 12, TOP + 112, 96, 32));
                }
                pad(&mut add);
            }
            Mode::Tip => {
                for k in 0..4 {
                    add(Rect::new(MARGIN + k * (WIDE / 4), TOP + 70, WIDE / 4, 34));
                }
                // Fewer people, more people: the row's two halves.
                add(Rect::new(MARGIN, TOP + 110, W / 2 - MARGIN, 44));
                add(Rect::new(
                    W / 2 + 1,
                    TOP + 110,
                    MARGIN + WIDE - W / 2 - 1,
                    44,
                ));
                pad(&mut add);
            }
            Mode::Dates => {
                for y0 in [TOP, TOP + 62] {
                    add(Rect::new(W - 119, y0, 59, 56));
                    add(Rect::new(W - 59, y0, MARGIN + WIDE - (W - 59), 56));
                }
            }
        }
        (t, n)
    }

    fn keypad_top(&self) -> u16 {
        TOP + self.n_tape.min(TAPE_SHOWN) as u16 * TAPE_LINE + GLASS + 6
    }

    fn key(f: &mut Frame, cx: &Ctx, r: Rect, word: &[u8], kind: u8) {
        // Aero glass keys (2026-11-14: XP, not Metro): the digits
        // bright, the operators' signs in the tint, the functions
        // quieter, and = the blue glow of the main action.
        let (state, col) = match kind {
            0 => (kit::KeyState::Rest, TEXT),
            1 => (kit::KeyState::Rest, tint::CALCULATOR),
            2 => (kit::KeyState::On, TEXT),
            _ => (kit::KeyState::Rest, DIM),
        };
        kit::key(f, cx, r, state);
        let font = if word.len() <= 2 && word.iter().all(|c| b"0123456789.,-+x/=%".contains(c)) {
            cx.fonts.num
        } else {
            cx.fonts.ui
        };
        let base = r.y + r.h / 2 + u16::from(font.ascent) * 2 / 5;
        kit::centred(f, r, base, font, col, word);
    }

    /// Where tape line `k` (of those shown) lies, and the display.
    fn tape_rect(&self, k: usize) -> Rect {
        Rect::new(MARGIN + 140, TOP + k as u16 * TAPE_LINE, WIDE - 140, 44)
    }

    /// The tape lines shown: the first one's index and how many.
    fn tape_window(&self) -> (usize, usize) {
        let shown = self.n_tape.min(TAPE_SHOWN);
        let back = self.back.min(self.n_tape - shown);
        (self.n_tape - shown - back, shown)
    }

    /// The tape's area (the stylus scrolls and holds there).
    fn tape_area(&self) -> Rect {
        Rect::new(
            MARGIN,
            TOP,
            WIDE,
            self.n_tape.min(TAPE_SHOWN) as u16 * TAPE_LINE,
        )
    }

    /// The tape line under x, y, as an index into the tape.
    fn tape_line_at(&self, x: u16, y: u16) -> Option<usize> {
        let (first, shown) = self.tape_window();
        (0..shown)
            .find(|&k| self.tape_rect(k).contains_point(x, y))
            .map(|k| first + k)
    }

    fn display_rect(&self) -> Rect {
        Rect::new(
            MARGIN,
            TOP + self.n_tape.min(TAPE_SHOWN) as u16 * TAPE_LINE + 4,
            WIDE,
            GLASS - 4,
        )
    }

    /// `b` (Dec:show's: `,` groups, `.` the decimal mark) in the region's
    /// marks: the US's as they are; elsewhere `.` groups and `,` marks
    /// (the international rule; a region setting later).
    fn regional(b: &mut [u8], us: bool) {
        if !us {
            for c in b.iter_mut() {
                *c = match *c {
                    b',' => b'.',
                    b'.' => b',',
                    x => x,
                };
            }
        }
    }

    fn display(&self, f: &mut Frame, cx: &Ctx) {
        let mut y = TOP;
        let (first, shown) = self.tape_window();
        // One glass display (design language version 3): the tape above
        // a hairline, the sum being typed and its answer below. The tape
        // floated on the backdrop before, and read as a different thing.
        let glass = Rect::new(MARGIN, TOP, WIDE, shown as u16 * TAPE_LINE + GLASS);
        kit::panel(f, cx, glass);
        if shown > 0 {
            f.push(rp_app::Cmd::Fill {
                r: Rect::new(
                    glass.x + 12,
                    glass.y + shown as u16 * TAPE_LINE + 2,
                    glass.w - 24,
                    1,
                ),
                color: kit::alpha(TEXT, 0x30),
            });
        }
        for (k, (sum, ans)) in self.tape[first..first + shown].iter().enumerate() {
            kit::right(f, W - MARGIN - 12, y + 18, cx.fonts.ui, DIM, sum.get());
            kit::right(f, W - MARGIN - 12, y + 40, cx.fonts.ui, TEXT, ans.get());
            if self.copied.is_some_and(|(line, _)| line == first + k) {
                kit::text(
                    f,
                    MARGIN + 150,
                    y + 40,
                    cx.fonts.label,
                    tint::CALCULATOR,
                    b"COPIED",
                );
            }
            y += TAPE_LINE;
        }
        // Where the lines shown sit in the whole tape, when it scrolls.
        if self.n_tape > TAPE_SHOWN {
            let track = Rect::new(MARGIN + 132, TOP + 4, 4, shown as u16 * TAPE_LINE - 8);
            let thumb_h = (u32::from(track.h) * shown as u32 / self.n_tape as u32).max(12) as u16;
            let room = track.h - thumb_h;
            let span = (self.n_tape - shown) as u32;
            let thumb_y = track.y + (u32::from(room) * first as u32 / span) as u16;
            f.push(rp_app::Cmd::Fill {
                r: track,
                color: kit::mix(DIM, 0xFF00_0000, 160),
            });
            f.push(rp_app::Cmd::Fill {
                r: Rect::new(track.x, thumb_y, 4, thumb_h),
                color: tint::CALCULATOR,
            });
        }
        let d = Rect::new(MARGIN, y + 4, WIDE, GLASS - 4);
        let mut marks = [0u8; 16];
        let mut mn = 0;
        for (on, word) in [
            (self.memory.is_some(), &b"M  "[..]),
            (self.radians, b"RAD  "),
            (self.inverse, b"INV"),
        ] {
            if on {
                marks[mn..mn + word.len()].copy_from_slice(word);
                mn += word.len();
            }
        }
        kit::text(
            f,
            d.x + 12,
            d.y + 24,
            cx.fonts.label,
            tint::CALCULATOR,
            &marks[..mn],
        );
        let mut shown = [0u8; 64];
        let sn = self.shown(&mut shown);
        // The sum as typed, small, over its answer; a number alone is
        // shown once, large (it was drawn twice, the small one running
        // into the large: the photo, 2026-11-15).
        let sum = self.is_sum();
        // (As a phone's calculator: the sum small on its own line at
        // the top, its answer large under it. The large digits stand 53 px
        // above their line, so with the sum's line at 22 and theirs at 86
        // the two never meet, whatever is typed.)
        if sum {
            kit::right(f, d.right() - 12, d.y + 22, cx.fonts.ui, DIM, &shown[..sn]);
        }
        let mut ans = [0u8; 32];
        let an = self.large(&mut ans);
        Self::regional(&mut ans[..an], cx.us);
        // The answer large, always (the room check before this took the
        // large number away altogether: the user on the X51v,
        // 2026-11-15); a long one in the smaller numerals so it never
        // runs off the glass.
        let font = if cx.fonts.big.width(&ans[..an]) <= WIDE - 24 {
            cx.fonts.big
        } else {
            cx.fonts.num
        };
        kit::right(f, d.right() - 12, d.y + 86, font, TEXT, &ans[..an]);
    }

    /// The large line, in `Dec::show`'s marks: its length. A number
    /// alone is shown as typed, grouped (a trailing point and zeros
    /// kept: "12." showed "12" and "0.0" showed "0", as the live value,
    /// so the point looked dead: the user on the X51v, R399); a sum
    /// shows its answer, and while its tail is unfinished ("12.5 x") the
    /// answer of the whole part before it, so the line never goes blank
    /// (a phone's calculator blanks or shows only the last number; ours
    /// keeps the running answer in view as the sum grows).
    fn large(&self, out: &mut [u8; 32]) -> usize {
        if !self.is_sum() {
            return Self::as_typed(&self.expr[..self.n], out);
        }
        if let Some(v) = self.value() {
            return v.show(b',', out);
        }
        // The longest whole start of the sum, its open brackets closed.
        let mut buf = [0u8; 96];
        for end in (1..self.n).rev() {
            let head = &self.expr[..end];
            let opens = head.iter().fold(0i32, |k, &c| match c {
                b'(' => k + 1,
                b')' => k - 1,
                _ => k,
            });
            let closes = opens.max(0) as usize;
            if end + closes > buf.len() {
                continue;
            }
            buf[..end].copy_from_slice(head);
            buf[end..end + closes].fill(b')');
            if let Ok(v) = expr::eval(&buf[..end + closes], self.radians) {
                return v.show(b',', out);
            }
        }
        0
    }

    /// A number alone as typed (`~` its minus), its whole part grouped in
    /// threes: its length; "0" for nothing typed.
    fn as_typed(t: &[u8], out: &mut [u8; 32]) -> usize {
        if t.is_empty() {
            out[0] = b'0';
            return 1;
        }
        let mut n = 0;
        let mut put = |c: u8, n: &mut usize| {
            if *n < out.len() {
                out[*n] = c;
                *n += 1;
            }
        };
        let neg = t.iter().filter(|&&c| c == b'~').count() % 2 == 1;
        let t_end = t.len();
        let digits = |c: &u8| c.is_ascii_digit() || *c == b'.';
        let start = t.iter().position(digits).unwrap_or(t_end);
        let body = &t[start..];
        let whole = body.iter().position(|&c| c == b'.').unwrap_or(body.len());
        if neg {
            put(b'-', &mut n);
        }
        for (k, &c) in body.iter().enumerate() {
            if k < whole && k > 0 && (whole - k) % 3 == 0 {
                put(b',', &mut n);
            }
            put(c, &mut n);
        }
        n
    }

    /// Whether what is typed is a sum to work (it holds an operator, a
    /// bracket or a function), not a number alone.
    fn is_sum(&self) -> bool {
        self.expr[..self.n]
            .iter()
            .any(|c| !(c.is_ascii_digit() || matches!(c, b'.' | b'~')))
    }

    fn keypad(&self, f: &mut Frame, cx: &Ctx) {
        let top = self.keypad_top();
        for (r, row) in self.keys().iter().enumerate() {
            for (c, (word, act, kind)) in row.iter().enumerate() {
                let word: &[u8] = match *act {
                    b"ANG" if self.radians => b"RAD",
                    _ => word,
                };
                let kind = if (*act == b"INV" && self.inverse) || (*act == b"ANG" && self.radians) {
                    0
                } else {
                    *kind
                };
                Self::key(f, cx, Self::key_rect(top, r, c, row.len()), word, kind);
            }
        }
    }

    fn entry_dec(&self) -> Option<Dec> {
        Dec::typed(&self.entry[..self.entry_n])
    }

    /// A small number pad under the modes' rows: the key at (row, column).
    /// Its top: under the tip's rows (TOP + 160 + 58 + 52, R469).
    const PAD: [[&'static [u8]; 4]; 3] = [
        [b"7", b"8", b"9", b"DEL"],
        [b"4", b"5", b"6", b"."],
        [b"1", b"2", b"3", b"0"],
    ];

    fn pad_rect(r: usize, c: usize) -> Rect {
        let top = PAD_TOP;
        let kh = (BOTTOM - top) / 3 - 4;
        Rect::new(MARGIN + c as u16 * 113, top + r as u16 * (kh + 4), 108, kh)
    }

    fn pad(&self, f: &mut Frame, cx: &Ctx) {
        for (r, row) in Self::PAD.iter().enumerate() {
            for (c, w) in row.iter().enumerate() {
                Self::key(
                    f,
                    cx,
                    Self::pad_rect(r, c),
                    w,
                    if *w == b"DEL" { 3 } else { 0 },
                );
            }
        }
    }

    /// `v` in unit `from` of category `cat` as unit `to`.
    fn convert(cat: usize, from: usize, to: usize, v: Dec) -> Option<Dec> {
        let units = &UNITS[cat].1;
        if UNITS[cat].0 == b"TEMP" {
            // To Celsius, then out.
            let five_ninths = Dec::whole(5).over(Dec::whole(9)).ok()?;
            let c = match units[from].0 {
                b"F" => v.minus(Dec::whole(32)).ok()?.times(five_ninths).ok()?,
                b"K" => v.minus(Dec::typed(b"273.15")?).ok()?,
                _ => v,
            };
            return match units[to].0 {
                b"F" => c.over(five_ninths).ok()?.plus(Dec::whole(32)).ok(),
                b"K" => c.plus(Dec::typed(b"273.15")?).ok(),
                _ => Some(c),
            };
        }
        let a = Dec::typed(units[from].1)?;
        let b = Dec::typed(units[to].1)?;
        v.times(a).ok()?.over(b).ok()
    }

    fn units(&self, f: &mut Frame, cx: &Ctx) {
        let names: [&[u8]; 6] = [b"LENGTH", b"WEIGHT", b"VOLUME", b"TEMP", b"SPEED", b"DATA"];
        kit::chips(
            f,
            cx,
            Rect::new(8, TOP, W - 16, 28),
            &names,
            self.cat,
            kit::IDENTITY[3],
        );
        let v = self.entry_dec().unwrap_or(Dec::ZERO);
        let out = Self::convert(self.cat, self.from, self.to, v);
        let mut y = TOP + 38;
        for (k, (unit, value)) in [(self.from, Some(v)), (self.to, out)].iter().enumerate() {
            let r = Rect::new(MARGIN, y, WIDE, 86);
            kit::panel(f, cx, r);
            let u = Rect::new(r.x + 12, r.y + 12, 96, 32);
            kit::key(f, cx, u, kit::KeyState::On);
            kit::centred(
                f,
                u,
                u.y + 22,
                cx.fonts.ui,
                TEXT,
                UNITS[self.cat].1[*unit].0,
            );
            let mut b = [0u8; 32];
            let n = match value {
                Some(d) if k == 0 && self.entry_n > 0 => {
                    b[..self.entry_n].copy_from_slice(&self.entry[..self.entry_n]);
                    self.entry_n
                }
                Some(d) => d.show(b',', &mut b),
                None => 0,
            };
            kit::right(f, r.right() - 14, r.y + 74, cx.fonts.num, TEXT, &b[..n]);
            y += 92;
        }
        kit::text(
            f,
            MARGIN + 8,
            y + 20,
            cx.fonts.ui,
            DIM,
            b"Tap a unit to change it",
        );
        self.pad(f, cx);
    }

    fn money(&self, f: &mut Frame, cx: &Ctx) {
        if self.n_rates == 0 {
            let r = Rect::new(MARGIN, TOP + 8, WIDE, 150);
            kit::panel(f, cx, r);
            kit::text(f, r.x + 16, r.y + 36, cx.fonts.title, TEXT, b"No rates yet");
            kit::text(
                f,
                r.x + 16,
                r.y + 70,
                cx.fonts.ui,
                DIM,
                b"The European Central Bank's daily",
            );
            kit::text(
                f,
                r.x + 16,
                r.y + 94,
                cx.fonts.ui,
                DIM,
                b"rates arrive with a connection",
            );
            kit::text(
                f,
                r.x + 16,
                r.y + 118,
                cx.fonts.ui,
                DIM,
                b"(the dock, for now), kept offline.",
            );
            self.pad(f, cx);
            return;
        }
        let (from, to) = (CURRENCIES[self.cur_from], CURRENCIES[self.cur_to]);
        let v = self.entry_dec().unwrap_or(Dec::ZERO);
        let out = self.exchange(v, from, to);
        let mut y = TOP + 8;
        for (k, (code, value)) in [(from, Some(v)), (to, out)].iter().enumerate() {
            let r = Rect::new(MARGIN, y, WIDE, 86);
            kit::panel(f, cx, r);
            let u = Rect::new(r.x + 12, r.y + 12, 96, 32);
            kit::key(f, cx, u, kit::KeyState::On);
            kit::centred(f, u, u.y + 22, cx.fonts.ui, TEXT, *code);
            let mut b = [0u8; 32];
            let n = match value {
                Some(_) if k == 0 && self.entry_n > 0 => {
                    b[..self.entry_n].copy_from_slice(&self.entry[..self.entry_n]);
                    self.entry_n
                }
                Some(d) => cents(*d, &mut b),
                None => 0,
            };
            kit::right(f, r.right() - 14, r.y + 74, cx.fonts.num, TEXT, &b[..n]);
            y += 92;
        }
        // Whose rates and of when.
        let mut t = [0u8; 48];
        let mut n = 0;
        for &c in b"ECB rates of " {
            t[n] = c;
            n += 1;
        }
        if let Some(d) = self.rates_day {
            let dd = date::date_of(d);
            let months: [&[u8]; 12] = [
                b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct",
                b"Nov", b"Dec",
            ];
            for &c in months[usize::from(dd.month - 1)] {
                t[n] = c;
                n += 1;
            }
            t[n] = b' ';
            n += 1;
            n += num(&mut t[n..], u32::from(dd.day));
        }
        for &c in b" \x80 kept offline" {
            t[n] = c;
            n += 1;
        }
        kit::text(f, MARGIN + 8, y + 20, cx.fonts.ui, DIM, &t[..n]);
        self.pad(f, cx);
    }

    fn tip(&self, f: &mut Frame, cx: &Ctx) {
        let bill = Rect::new(MARGIN, TOP, WIDE, 64);
        kit::panel(f, cx, bill);
        kit::text(f, bill.x + 14, bill.y + 22, cx.fonts.label, DIM, b"BILL");
        let shown: &[u8] = if self.entry_n == 0 {
            b"0"
        } else {
            &self.entry[..self.entry_n]
        };
        kit::right(f, bill.right() - 14, bill.y + 56, cx.fonts.num, TEXT, shown);
        let pcts: [&[u8]; 4] = [b"15%", b"18%", b"20%", b"25%"];
        let chosen = [15, 18, 20, 25]
            .iter()
            .position(|&p| p == self.tip_pct)
            .unwrap_or(2);
        kit::chips(
            f,
            cx,
            Rect::new(MARGIN, TOP + 70, WIDE, 34),
            &pcts,
            chosen,
            tint::CALCULATOR,
        );
        let people = Rect::new(MARGIN, TOP + 110, WIDE, 44);
        kit::panel(f, cx, people);
        kit::text(
            f,
            people.x + 14,
            people.y + 29,
            cx.fonts.ui,
            TEXT,
            b"People",
        );
        let mut pb = *b"<  0  >";
        pb[3] = b'0' + self.people.min(9);
        kit::right(
            f,
            people.right() - 14,
            people.y + 29,
            cx.fonts.ui,
            TEXT,
            &pb,
        );
        let b = self.entry_dec().unwrap_or(Dec::ZERO);
        let tip = b
            .times(Dec::whole(i64::from(self.tip_pct)))
            .and_then(|t| t.over(Dec::whole(100)));
        let total = tip.and_then(|t| t.plus(b));
        let each = total.and_then(|t| t.over(Dec::whole(i64::from(self.people.max(1)))));
        // The tip and the total side by side, each person's share under
        // them (R469: the three in a column ran under the pad in the
        // frame's content).
        let half = WIDE / 2 - 4;
        let y = TOP + 160;
        for (k, (name, v)) in [(&b"TIP"[..], tip), (b"TOTAL", total), (b"EACH", each)]
            .into_iter()
            .enumerate()
        {
            let r = match k {
                0 => Rect::new(MARGIN, y, half, 52),
                1 => Rect::new(MARGIN + half + 8, y, half, 52),
                _ => Rect::new(MARGIN, y + 58, WIDE, 52),
            };
            kit::tinted(
                f,
                cx,
                r,
                tint::CALCULATOR,
                if name == b"EACH" { 0x60 } else { 0x20 },
            );
            kit::text(f, r.x + 14, r.y + 32, cx.fonts.label, TEXT, name);
            let mut out = [0u8; 32];
            // Money to the cent.
            let n = v.ok().map_or(0, |d| cents(d, &mut out));
            kit::right(f, r.right() - 14, r.y + 44, cx.fonts.num, TEXT, &out[..n]);
        }
        self.pad(f, cx);
    }

    fn dates(&self, f: &mut Frame, cx: &Ctx) {
        let mut y = TOP;
        for (label, d) in [(&b"FROM"[..], self.d0), (b"TO", self.d1)] {
            let r = Rect::new(MARGIN, y, WIDE, 56);
            kit::panel(f, cx, r);
            kit::text(f, r.x + 14, r.y + 22, cx.fonts.label, DIM, label);
            let dd = date::date_of(d);
            let wd = [&b"Mon"[..], b"Tue", b"Wed", b"Thu", b"Fri", b"Sat", b"Sun"]
                [usize::from(date::weekday(d))];
            let months: [&[u8]; 12] = [
                b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct",
                b"Nov", b"Dec",
            ];
            let mut b = [0u8; 32];
            let mut n = 0;
            for s in [wd, b", ", months[usize::from(dd.month - 1)], b" "] {
                b[n..n + s.len()].copy_from_slice(s);
                n += s.len();
            }
            n += num(&mut b[n..], dd.day as u32);
            b[n] = b' ';
            n += 1;
            n += num(&mut b[n..], dd.year as u32);
            kit::text(f, r.x + 14, r.y + 46, cx.fonts.ui, TEXT, &b[..n]);
            kit::right(f, r.right() - 14, r.y + 36, cx.fonts.title, DIM, b"-   +");
            y += 62;
        }
        let days = self.d1 - self.d0;
        let r = Rect::new(MARGIN, y + 6, WIDE, 120);
        kit::tinted(f, cx, r, tint::CALCULATOR, 0x50);
        let mut b = [0u8; 16];
        let mut n = 0;
        if days < 0 {
            b[0] = b'-';
            n = 1;
        }
        n += num(&mut b[n..], days.unsigned_abs());
        kit::right(f, r.right() - 14, r.y + 56, cx.fonts.num, TEXT, &b[..n]);
        kit::text(
            f,
            r.x + 14,
            r.y + 50,
            cx.fonts.title,
            TEXT,
            if days.abs() == 1 { b"day" } else { b"days" },
        );
        // Weeks and days, and the weekdays between (Monday to Friday).
        let a = days.unsigned_abs();
        let (lo, hi) = if days < 0 {
            (self.d1, self.d0)
        } else {
            (self.d0, self.d1)
        };
        let weekdays = (lo..hi).filter(|&d| date::weekday(d) < 5).count() as u32;
        let mut s = [0u8; 64];
        let mut k = num(&mut s, a / 7);
        for &c in b" weeks and " {
            s[k] = c;
            k += 1;
        }
        k += num(&mut s[k..], a % 7);
        for &c in b" days \x80 " {
            s[k] = c;
            k += 1;
        }
        k += num(&mut s[k..], weekdays);
        for &c in b" weekdays" {
            s[k] = c;
            k += 1;
        }
        kit::text(f, r.x + 14, r.y + 92, cx.fonts.ui, TEXT, &s[..k]);
        kit::text(
            f,
            r.x + 14,
            r.y + 112,
            cx.fonts.ui,
            DIM,
            b"Tap - or + on a date to move it a day",
        );
    }
}

/// `d` to two decimals ("17.28"): its length in `out`.
fn cents(d: Dec, out: &mut [u8; 32]) -> usize {
    let r = d
        .times(Dec::whole(100))
        .ok()
        .and_then(|x| x.plus(Dec::typed(b"0.5")?).ok())
        .unwrap_or(d);
    let mut b = [0u8; 32];
    let n = r.show(0, &mut b);
    let whole = b[..n].iter().position(|&c| c == b'.').unwrap_or(n);
    let digits = &b[..whole];
    let k = digits.len();
    let (int, frac) = if k > 2 {
        digits.split_at(k - 2)
    } else {
        (&b"0"[..], digits)
    };
    let mut m = 0;
    for &c in int {
        out[m] = c;
        m += 1;
    }
    out[m] = b'.';
    m += 1;
    for _ in frac.len()..2 {
        out[m] = b'0';
        m += 1;
    }
    for &c in frac {
        out[m] = c;
        m += 1;
    }
    m
}

fn num(out: &mut [u8], v: u32) -> usize {
    let mut d = [0u8; 10];
    let mut i = d.len();
    let mut v = v;
    loop {
        i -= 1;
        d[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    let n = d.len() - i;
    out[..n].copy_from_slice(&d[i..]);
    n
}

/// The calculator as it first opens (the program's entry and the PC's
/// model).
#[must_use]
pub fn opened(today: i32) -> Calculator {
    Calculator::new(Mode::Basic, today)
}

impl Calculator {
    /// Straight to the settings page (Settings' YOUR APPS opened it:
    /// [`rp_app::INTENT_SETTINGS`], R775); Back leaves it for the app.
    pub fn show_settings(&mut self) {
        self.set_focus = None;
        self.page = Some(menu::Pick::Settings);
    }
}

impl Program for Calculator {
    /// Kept warm (R779 M5b): a plain opening carries on where it was;
    /// Settings' YOUR APPS goes straight to its settings page, as a fresh
    /// opening does.
    fn reopen(&mut self, intent: u8) -> bool {
        match intent {
            0 => true,
            rp_app::INTENT_SETTINGS => {
                self.show_settings();
                true
            }
            _ => false,
        }
    }
    fn accent(&self) -> Option<rp_app::Argb> {
        Some(rp_app::kit::tint::CALCULATOR)
    }

    fn title(&self) -> &'static str {
        "Calculator"
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        if self.page.is_some() {
            return ("Back", "");
        }
        ("Back", "Copy")
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        if !self.prefs_read {
            self.prefs_read = true;
            menu::load(cx, b"Calculator", &mut self.prefs);
            if self.prefs[0] == 1 {
                self.mode = MODE_LIST[usize::from(self.prefs[1]).min(5)];
            }
        }
        match self.page {
            Some(menu::Pick::About) => {
                return menu::about(
                    f,
                    cx,
                    b"Calculator",
                    tint::CALCULATOR,
                    &[
                        b"Calculator, version 2 (calculator-rule0.md)",
                        b"Exact decimals: no rounding surprises",
                        b"Money rates: the European Central Bank's, over the dock",
                    ],
                );
            }
            Some(_) => {
                return menu::settings_page(
                    f,
                    cx,
                    b"Calculator",
                    tint::CALCULATOR,
                    &SETTINGS,
                    &self.prefs,
                    self.set_focus,
                    &mut self.set_rows,
                );
            }
            None => {}
        }
        let chosen = MODE_LIST.iter().position(|&m| m == self.mode).unwrap_or(0);
        // The band (R469): the name; its live line the tape's line before
        // the one the display shows (two of the tape in sight), else the
        // mode.
        let mut live = [0u8; 64];
        let mut ln = 0;
        let (first, _) = self.tape_window();
        if matches!(self.mode, Mode::Basic | Mode::Scientific) && first > 0 {
            let (sum, ans) = &self.tape[first - 1];
            for &c in sum.get().iter().chain(b" = ").chain(ans.get()) {
                if ln < live.len() {
                    live[ln] = c;
                    ln += 1;
                }
            }
        } else {
            for &c in MODE_NAMES[chosen] {
                live[ln] = c;
                ln += 1;
            }
        }
        kit::large_title(
            f,
            cx,
            kit::BAND_TOP,
            b"Calculator",
            &live[..ln],
            tint::CALCULATOR,
        );
        kit::foot_tabs(f, cx, &MODES, chosen, tint::CALCULATOR);
        match self.mode {
            Mode::Basic | Mode::Scientific => {
                self.display(f, cx);
                self.keypad(f, cx);
            }
            Mode::Units => self.units(f, cx),
            Mode::Money => {
                self.rates_kept(cx);
                if self.n_rates == 0 {
                    self.want_rates = true;
                }
                self.money(f, cx);
            }
            Mode::Tip => self.tip(f, cx),
            Mode::Dates => self.dates(f, cx),
        }
        let (t, n) = self.targets();
        self.focus.ring(f, t[..n].iter().copied());
        self.menu.key(f, cx);
        self.menu.draw(f, cx, &[], b"Calculator");
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let _by = did::by(&e);
        // The stylus takes over from the D-pad (the centre key's tap is
        // a lift only).
        if matches!(e, Event::PenDown { .. }) {
            self.focus.clear();
        }
        if self.page.is_some() {
            return self.settings_event(e, cx);
        }
        let mode = self.mode;
        let reply = match self.menu.event(e) {
            menu::Answer::Not => self.event_in(e, cx),
            menu::Answer::Nothing => Reply::Nothing,
            menu::Answer::Redraw => Reply::Redraw,
            menu::Answer::Picked(p) => {
                self.page = Some(p);
                self.set_focus = None;
                Reply::Redraw
            }
        };
        // The mode last used, kept when Settings says to open in it.
        if self.mode != mode && self.prefs[0] == 1 {
            self.prefs[1] = MODE_LIST.iter().position(|&m| m == self.mode).unwrap_or(0) as u8;
            let _ = menu::save(cx, b"Calculator", &self.prefs);
        }
        reply
    }

    fn keyboard(&self) -> Option<Field> {
        None
    }

    /// Money with no rates: the ECB's file, over whatever connection.
    fn net_ask(&mut self) -> Option<rp_app::NetAsk> {
        if self.mode != Mode::Money || !self.want_rates {
            return None;
        }
        self.want_rates = false;
        Some(rp_app::NetAsk {
            what: b"RATES",
            arg: Text::EMPTY,
        })
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        if ok && self.set_rates_from(body) {
            self.keep_rates(cx);
            did::stored(did::b(6));
            return Reply::Redraw;
        }
        Reply::Nothing
    }
}

impl Calculator {
    /// The Settings and About pages' events: a row's tap steps it (kept at
    /// once), Back to the calculator.
    fn settings_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let on_settings = self.page == Some(menu::Pick::Settings);
        let tap = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.page = None;
                return Reply::Redraw;
            }
            Event::PenUp { x, y } if on_settings => Some((x, y)),
            Event::Key(Key::Enter) => self
                .set_focus
                .map(|k| (self.set_rows[k].x + 4, self.set_rows[k].y + 4)),
            Event::Key(Key::Down | Key::Up) if on_settings => {
                self.set_focus = Some(0);
                return Reply::Redraw;
            }
            _ => None,
        };
        let Some((x, y)) = tap else {
            return Reply::Nothing;
        };
        if menu::settings_tap(&SETTINGS, &mut self.prefs, &self.set_rows, x, y).is_none() {
            return Reply::Nothing;
        }
        self.prefs[1] = MODE_LIST.iter().position(|&m| m == self.mode).unwrap_or(0) as u8;
        let _ = menu::save(cx, b"Calculator", &self.prefs);
        Reply::Redraw
    }

    /// The calculator's own events (past the menu).
    #[allow(clippy::too_many_lines)]
    fn event_in(&mut self, e: Event, cx: &Ctx) -> Reply {
        match e {
            Event::Key(Key::SoftLeft) => Reply::Close,
            // A keyboard's keys (Bluetooth or the dock's): what their
            // signs say. Return is the centre key, so with nothing
            // focused it works the sum out.
            Event::Char(_) | Event::Delete => {
                let k = match e {
                    // (a letter past ASCII is no sign of any mode)
                    Event::Char(c) => u8::try_from(c).unwrap_or(b' '),
                    _ => 0,
                };
                match self.mode {
                    Mode::Basic | Mode::Scientific => match k {
                        0 => self.press(b"DEL"),
                        b'*' | b'x' | b'X' => self.press(b"x"),
                        b'0'..=b'9'
                        | b'.'
                        | b'+'
                        | b'-'
                        | b'/'
                        | b'%'
                        | b'('
                        | b')'
                        | b'^'
                        | b'!'
                        | b'=' => self.press(&[k]),
                        _ => return Reply::Nothing,
                    },
                    Mode::Units | Mode::Money | Mode::Tip => match k {
                        0 => self.entry_n = self.entry_n.saturating_sub(1),
                        b'0'..=b'9' | b'.' if self.entry_n < self.entry.len() => {
                            self.entry[self.entry_n] = k;
                            self.entry_n += 1;
                        }
                        _ => return Reply::Nothing,
                    },
                    Mode::Dates => return Reply::Nothing,
                }
                self.focus.clear();
                did::did(did::w(7));
                Reply::Redraw
            }
            // Copy: the answer (or the money, tip or dates result typed).
            Event::Key(Key::SoftRight) => {
                let mut b = [0u8; 32];
                let n = match self.value() {
                    Some(v) => v.show(0, &mut b),
                    None => 0,
                };
                if n > 0 {
                    *cx.clip.borrow_mut() = Text::of(&b[..n]);
                    did::did(did::b(9));
                }
                Reply::Redraw
            }
            // The D-pad (R203) walks everything a stylus can tap: the
            // arrows go to the nearest key, chip or tape line that way,
            // the centre taps it. It starts on the mode's chip, and a
            // chip is chosen as the focus lands on it, so left and right
            // step the modes as they always did; with nothing focused the
            // centre is =. Windows Mobile's calculator has no keys but
            // the stylus's; a phone's walks every button in tab order.
            Event::Key(k @ (Key::Left | Key::Right | Key::Up | Key::Down)) => {
                let sums = matches!(self.mode, Mode::Basic | Mode::Scientific);
                let (t, n) = self.targets();
                let chosen = MODE_LIST.iter().position(|&m| m == self.mode).unwrap_or(0);
                let fresh = self.focus.point().is_none();
                if fresh {
                    self.focus.set(t[chosen]);
                }
                // On the tape's first or last line shown, up and down
                // bring its older or newer lines in before the focus
                // leaves it.
                let (_, shown) = self.tape_window();
                let on_line = |k: usize| {
                    sums && shown > k && self.focus.point() == kit::Focus::at(self.tape_rect(k))
                };
                let most = self.n_tape.saturating_sub(TAPE_SHOWN);
                if k == Key::Up && on_line(0) && self.back < most {
                    self.back += 1;
                    return Reply::Redraw;
                }
                if k == Key::Down && shown > 0 && on_line(shown - 1) && self.back > 0 {
                    self.back -= 1;
                    return Reply::Redraw;
                }
                let moved = self.focus.step(k, t[..n].iter().copied());
                if let Some((x, _)) = self
                    .focus
                    .point()
                    .filter(|p| CHIPS.contains_point(p.0, p.1))
                {
                    self.mode = MODE_LIST[usize::from((x - CHIPS.x) * 6 / CHIPS.w).min(5)];
                }
                if moved || fresh {
                    Reply::Redraw
                } else {
                    Reply::Nothing
                }
            }
            Event::Key(Key::Enter) => {
                let (t, n) = self.targets();
                let at = self
                    .focus
                    .point()
                    .filter(|p| !CHIPS.contains_point(p.0, p.1))
                    .and_then(|p| t[..n].iter().position(|&r| kit::Focus::at(r) == Some(p)));
                let Some(i) = at else {
                    if matches!(self.mode, Mode::Basic | Mode::Scientific) {
                        self.press(b"=");
                        return Reply::Redraw;
                    }
                    return Reply::Nothing;
                };
                let (x, y) = (t[i].x + t[i].w / 2, t[i].y + t[i].h / 2);
                let reply = self.event(Event::PenUp { x, y }, cx);
                // The same key, wherever a new tape line moved it.
                let (t, n) = self.targets();
                match t[..n].get(i) {
                    Some(&r) => self.focus.set(r),
                    None => self.focus.clear(),
                }
                reply
            }
            Event::PenDown { x, y }
                if matches!(self.mode, Mode::Basic | Mode::Scientific)
                    && self.tape_area().contains_point(x, y) =>
            {
                self.pen = Some(TapePen {
                    y0: y,
                    back0: self.back,
                    line: self.tape_line_at(x, y),
                    moved: false,
                    held: 0,
                });
                Reply::Animate
            }
            Event::PenMove { y, .. } => {
                let Some(p) = self.pen.as_mut() else {
                    return Reply::Nothing;
                };
                if y.abs_diff(p.y0) > SLOP {
                    p.moved = true;
                }
                if !p.moved {
                    return Reply::Nothing;
                }
                // Dragging down brings older lines into view.
                let lines = (i32::from(y) - i32::from(p.y0)) / i32::from(TAPE_LINE);
                let most = self.n_tape.saturating_sub(TAPE_SHOWN) as i32;
                self.back = (p.back0 as i32 + lines).clamp(0, most) as usize;
                Reply::Redraw
            }
            Event::Tick if self.pen.is_some() || self.copied.is_some() => {
                if let Some(p) = self.pen.as_mut()
                    && !p.moved
                    && p.held < HOLD_TICKS
                {
                    p.held += 1;
                    if p.held == HOLD_TICKS
                        && let Some(line) = p.line
                    {
                        // Held: the line's answer onto the clipboard.
                        let ans = self.tape[line].1;
                        let mut b = [0u8; 24];
                        let mut n = 0;
                        for &c in ans.get().iter().filter(|c| **c != b',') {
                            b[n] = c;
                            n += 1;
                        }
                        *cx.clip.borrow_mut() = Text::of(&b[..n]);
                        self.copied = Some((line, COPIED_TICKS));
                        did::did(did::b(3));
                        return Reply::Animate;
                    }
                }
                if let Some((line, left)) = self.copied {
                    self.copied = (left > 1).then(|| (line, left - 1));
                    if self.copied.is_none() {
                        return Reply::Redraw;
                    }
                }
                Reply::Animate
            }
            Event::PenUp { x, y } => {
                // A drag or a hold on the tape is done by now.
                if let Some(p) = self.pen.take()
                    && (p.moved || p.held >= HOLD_TICKS)
                {
                    return Reply::Redraw;
                }
                // The mode chips.
                if CHIPS.contains_point(x, y) {
                    let k = usize::from((x - CHIPS.x) * 6 / CHIPS.w).min(5);
                    self.mode = MODE_LIST[k];
                    return Reply::Redraw;
                }
                match self.mode {
                    Mode::Basic | Mode::Scientific => {
                        // A tape line's answer reused; the display pastes.
                        if let Some(line) = self.tape_line_at(x, y) {
                            {
                                let ans = self.tape[line].1;
                                did::did(did::b(3));
                                if self.last_is_value() {
                                    self.push(b"x");
                                }
                                for &c in ans.get().iter().filter(|c| **c != b',') {
                                    self.push(&[if c == b'-' { b'~' } else { c }]);
                                }
                                return Reply::Redraw;
                            }
                        }
                        if self.display_rect().contains_point(x, y) {
                            let clip = *cx.clip.borrow();
                            let t = clip.get();
                            if !t.is_empty()
                                && t.iter().all(|c| c.is_ascii_digit() || b".-,".contains(c))
                            {
                                if self.last_is_value() {
                                    self.push(b"x");
                                }
                                for &c in t.iter().filter(|c| **c != b',') {
                                    self.push(&[if c == b'-' { b'~' } else { c }]);
                                }
                                return Reply::Redraw;
                            }
                        }
                        let top = self.keypad_top();
                        for (r, row) in self.keys().iter().enumerate() {
                            for (c, (_, act, _)) in row.iter().enumerate() {
                                if Self::key_rect(top, r, c, row.len()).contains_point(x, y) {
                                    self.press(act);
                                    return Reply::Redraw;
                                }
                            }
                        }
                        Reply::Nothing
                    }
                    Mode::Units | Mode::Money | Mode::Tip => {
                        for (r, row) in Self::PAD.iter().enumerate() {
                            for (c, w) in row.iter().enumerate() {
                                if Self::pad_rect(r, c).contains_point(x, y) {
                                    if *w == b"DEL" {
                                        self.entry_n = self.entry_n.saturating_sub(1);
                                    } else if self.entry_n < self.entry.len() {
                                        self.entry[self.entry_n] = w[0];
                                        self.entry_n += 1;
                                    }
                                    match self.mode {
                                        Mode::Units => did::did(did::b(5)),
                                        Mode::Money if self.n_rates > 0 => did::did(did::b(6)),
                                        Mode::Tip => did::did(did::b(7)),
                                        _ => {}
                                    }
                                    return Reply::Redraw;
                                }
                            }
                        }
                        if self.mode == Mode::Units {
                            if Rect::new(8, TOP, W - 16, 28).contains_point(x, y) {
                                self.cat = usize::from((x - 8) * 6 / (W - 16)).min(5);
                                return Reply::Redraw;
                            }
                            // A unit chip: the next unit of the category.
                            if Rect::new(MARGIN + 12, TOP + 50, 96, 32).contains_point(x, y) {
                                self.from = (self.from + 1) % 4;
                                return Reply::Redraw;
                            }
                            if Rect::new(MARGIN + 12, TOP + 142, 96, 32).contains_point(x, y) {
                                self.to = (self.to + 1) % 4;
                                return Reply::Redraw;
                            }
                        }
                        if self.mode == Mode::Money && self.n_rates > 0 {
                            if Rect::new(MARGIN + 12, TOP + 20, 96, 32).contains_point(x, y) {
                                self.cur_from = (self.cur_from + 1) % CURRENCIES.len();
                                return Reply::Redraw;
                            }
                            if Rect::new(MARGIN + 12, TOP + 112, 96, 32).contains_point(x, y) {
                                self.cur_to = (self.cur_to + 1) % CURRENCIES.len();
                                return Reply::Redraw;
                            }
                        }
                        if self.mode == Mode::Tip {
                            let chips = Rect::new(MARGIN, TOP + 70, WIDE, 34);
                            if chips.contains_point(x, y) {
                                self.tip_pct =
                                    [15, 18, 20, 25][usize::from((x - MARGIN) * 4 / WIDE).min(3)];
                                return Reply::Redraw;
                            }
                            if Rect::new(MARGIN, TOP + 110, WIDE, 44).contains_point(x, y) {
                                self.people = if x > W / 2 {
                                    (self.people + 1).min(9)
                                } else {
                                    self.people.saturating_sub(1).max(1)
                                };
                                return Reply::Redraw;
                            }
                        }
                        Reply::Nothing
                    }
                    Mode::Dates => {
                        for (k, y0) in [(0, TOP), (1, TOP + 62)] {
                            if Rect::new(MARGIN, y0, WIDE, 56).contains_point(x, y) && x > W - 120 {
                                let step = if x > W - 60 { 1 } else { -1 };
                                if k == 0 {
                                    self.d0 += step;
                                } else {
                                    self.d1 += step;
                                }
                                did::did(did::b(8));
                                return Reply::Redraw;
                            }
                        }
                        Reply::Nothing
                    }
                }
            }
            _ => Reply::Nothing,
        }
    }
}

#[cfg(test)]
mod tests;
