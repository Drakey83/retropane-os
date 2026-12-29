//! What a feature did, said once in the run log (R689): the line that
//! proves a row of an app's sheet on the X51v.
//!
//! Every row of a sheet's `## Build list` (`b3`) and `## WM parity` table
//! (`w12`) was marked "built" when its code was written, and until
//! 2026-12-25 most apps left nothing in the log but that they were opened,
//! so no run could say which of them worked. An app now marks a row where
//! its effect happens (the record kept, the view landed on, the file
//! written), never where a key was only pressed, and the shell writes the
//! marks beside the app's own lines: `program: Calendar: did w12 pen, w18
//! key`. `tools/parity.py` reads them out of a log, an emulator's run and
//! the PC tests alike and puts the proof in the sheets.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's CETK and Android's
//! instrumentation drive an app from outside with a script a feature, and
//! prove only what the script did. These marks are in the product, so any
//! use proves its rows, the included, with the way it was reached (stylus,
//! D-pad, softkey, keyboard); a row costs one call with a small number, no
//! text, and is said once an opening, so a day's use adds a few lines to
//! the card.

use crate::{Event, Key};
use core::cell::Cell;

/// Row `n` of the sheet's `## Build list`.
#[must_use]
pub const fn b(n: u8) -> u8 {
    assert!(n > 0 && n < 64, "a build list's row is 1 to 63");
    n
}

/// Row `n` of the sheet's `## WM parity` table.
#[must_use]
pub const fn w(n: u8) -> u8 {
    assert!(n > 0 && n < 64, "a parity table's row is 1 to 63");
    64 + n
}

/// The ways a feature is reached, as the log names them.
pub const WAYS: [&str; 6] = ["shown", "pen", "key", "soft", "typed", "kept"];

/// Rows a table can hold, both tables.
const ROWS: usize = 128;
/// Words of one bit a row, for every way.
const WORDS: usize = WAYS.len() * ROWS / 32;

/// The last way in, and the marks: said already, and still to say.
struct Marks {
    way: Cell<u32>,
    /// How many `event` calls deep the app is ([`by`]).
    deep: Cell<u32>,
    said: [Cell<u32>; WORDS],
    owed: [Cell<u32>; WORDS],
}

impl Marks {
    const fn new() -> Self {
        Self {
            way: Cell::new(0),
            deep: Cell::new(0),
            said: [const { Cell::new(0) }; WORDS],
            owed: [const { Cell::new(0) }; WORDS],
        }
    }
}

/// An app is one process with one thread, so its marks are its own (no
/// atomics: this processor has none, and a program links no stand-ins).
/// `none` while they are held already, which no call here does.
#[cfg(target_os = "none")]
fn with<T>(none: T, f: impl FnOnce(&Marks) -> T) -> T {
    use rp_hal_user::app::AppCell;
    static MARKS: AppCell<Marks> = AppCell::new(Marks::new());
    MARKS.with(|m| f(m)).unwrap_or(none)
}

/// On the PC every test is a thread: each has marks of its own.
#[cfg(not(target_os = "none"))]
fn with<T>(_: T, f: impl FnOnce(&Marks) -> T) -> T {
    extern crate std;
    std::thread_local! {
        static MARKS: Marks = const { Marks::new() };
    }
    MARKS.with(f)
}

/// An event being answered ([`by`]), until it is let go.
#[must_use = "held while the event is answered"]
pub struct Answering(());

impl Drop for Answering {
    fn drop(&mut self) {
        with((), |m| m.deep.set(m.deep.get() - 1));
    }
}

/// The way `e` came in: `let _by = did::by(&e);` first in an app's `event`.
/// Only the event the shell sent counts: the D-pad's centre key taps what
/// it is on through the app's own `event`, and that tap is the key's. What
/// is no person's (the clock) leaves the last way standing, since it is
/// what led there.
pub fn by(e: &Event) -> Answering {
    let way = match e {
        Event::PenDown { .. } | Event::PenMove { .. } | Event::PenUp { .. } => Some(1),
        Event::Key(Key::SoftLeft | Key::SoftRight) => Some(3),
        Event::Key(_) => Some(2),
        Event::Char(_)
        | Event::Delete
        | Event::Done
        | Event::Suggestion(_)
        | Event::Shortcut(_) => Some(4),
        Event::Tick => None,
    };
    with((), |m| {
        let deep = m.deep.get();
        m.deep.set(deep + 1);
        if let Some(way) = way.filter(|_| deep == 0) {
            m.way.set(way);
        }
    });
    Answering(())
}

/// Row `row` ([`b`], [`w`]) just worked, by the way last used.
pub fn did(row: u8) {
    with((), |m| mark(m, row, m.way.get() as usize));
}

/// Row `row` is on the screen as it says (called from a `draw`).
pub fn shown(row: u8) {
    with((), |m| mark(m, row, 0));
}

/// Row `row`'s value went into the organizer's store (a record saved with
/// it): [`did`] says how it was set, this that it stayed.
pub fn kept(row: u8) {
    with((), |m| mark(m, row, 5));
}

/// Row `row` just worked and its record is in the store: [`did`] and
/// [`kept`] in one.
pub fn stored(row: u8) {
    did(row);
    kept(row);
}

#[cfg_attr(target_os = "none", inline(never))]
fn mark(m: &Marks, row: u8, way: usize) {
    let at = way * ROWS + usize::from(row) % ROWS;
    let (i, bit) = (at / 32, 1u32 << (at % 32));
    if m.said[i].get() & bit == 0 {
        m.said[i].set(m.said[i].get() | bit);
        m.owed[i].set(m.owed[i].get() | bit);
        #[cfg(not(target_os = "none"))]
        note(row, way);
    }
}

/// The PC's half: with `RP_DID=<folder>` each test's marks go to a file
/// there, named by the test, for `tools/parity.py`.
#[cfg(not(target_os = "none"))]
fn note(row: u8, way: usize) {
    extern crate std;
    use std::io::Write as _;
    let Ok(dir) = std::env::var("RP_DID") else {
        return;
    };
    let app = std::env::var("CARGO_PKG_NAME").unwrap_or_default();
    let test = std::thread::current()
        .name()
        .unwrap_or("?")
        .replace(':', "_");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::path::Path::new(&dir).join(std::format!("{app}~{test}")))
    {
        let _ = std::writeln!(f, "{} {}", Row(row), WAYS[way]);
    }
}

/// The PC's many apps in one thread: the marks as a new process has them
/// (`cargo xtask parity-walk` opening an app).
#[cfg(not(target_os = "none"))]
pub fn fresh() {
    with((), |m| {
        for w in m.said.iter().chain(&m.owed) {
            w.set(0);
        }
    });
}

/// A row as the log and the sheets name it: `b3`, `w12`.
struct Row(u8);

impl core::fmt::Display for Row {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}{}", if self.0 < 64 { 'b' } else { 'w' }, self.0 % 64)
    }
}

/// What is still to say, as much as fits after the `at` bytes `out` holds
/// already (the rest waits for the next line); the bytes `out` holds then.
pub fn say(out: &mut [u8], at: usize) -> usize {
    use core::fmt::Write as _;
    /// The longest entry: `; did w63 shown`.
    const ENTRY: usize = 15;
    if at > out.len() {
        // (more than there is room for: the caller's to judge)
        return at;
    }
    with(at, |m| {
        let mut n = at;
        let mut first = true;
        for (i, word) in m.owed.iter().enumerate() {
            while word.get() != 0 && out.len() - n >= ENTRY {
                let bit = word.get().trailing_zeros() as usize;
                word.set(word.get() & !(1 << bit));
                let k = i * 32 + bit;
                let mut line = crate::Bytes::new(&mut out[n..]);
                let lead = match (first, at) {
                    (true, 0) => "did ",
                    (true, _) => "; did ",
                    _ => ", ",
                };
                first = false;
                let _ = write!(line, "{lead}{} {}", Row((k % ROWS) as u8), WAYS[k / ROWS]);
                n += line.len();
            }
        }
        n
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_said_once_a_way_and_named_as_its_sheet_names_it() {
        let mut out = [0u8; 96];
        let pen = Event::PenUp { x: 1, y: 1 };
        {
            let _by = by(&pen);
            did(w(12));
            did(w(12));
        }
        {
            // the centre key taps through the app's own event
            let _by = by(&Event::Key(Key::Enter));
            let _tap = by(&pen);
            did(w(12));
        }
        drop(by(&Event::Tick));
        did(b(3));
        drop(by(&Event::Key(Key::SoftRight)));
        did(w(9));
        shown(w(27));
        let n = say(&mut out, 0);
        assert_eq!(
            &out[..n],
            b"did w27 shown, w12 pen, b3 key, w12 key, w9 soft"
        );
        assert_eq!(say(&mut out, 0), 0, "each once");
        did(w(9));
        assert_eq!(say(&mut out, 0), 0, "and never again this opening");
    }

    #[test]
    fn it_follows_the_apps_own_words_and_what_does_not_fit_waits() {
        let mut out = [0u8; 40];
        out[..4].copy_from_slice(b"kept");
        drop(by(&Event::Done));
        for n in 1..=4 {
            did(b(n));
        }
        let n = say(&mut out, 4);
        assert_eq!(&out[..n], b"kept; did b1 typed, b2 typed");
        let n = say(&mut out, 0);
        assert_eq!(&out[..n], b"did b3 typed, b4 typed");
        assert_eq!(say(&mut out[..6], 0), 0, "a line too short takes none");
    }
}
