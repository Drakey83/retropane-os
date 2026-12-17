//! Notes' clipboard (Windows Mobile's Edit > Cut, Copy, Paste): whole
//! lines as the note keeps them, an ink line with its strokes.
//!
//! Rule 0. Windows Mobile's Notes selected characters by dragging the pen
//! (fiddly on a 3.7-inch screen) and kept ink on a clipboard of its own
//! that typed text couldn't share; phones today select words with handles.
//! A note here is lines (paragraphs, checklist items, ink blocks), so ours
//! selects whole lines, by a tap or the D-pad, a text line and a page of
//! writing alike, and carries an ink block's strokes with its line: a
//! pasted block gets its own number in the note it lands in, so nothing is
//! drawn over. The program-wide clipboard (64 bytes, for the keyboard's
//! Paste in any field) gets the selection's words too.
//!
//! An entry: its kind (0 a line of text, 1 an ink line), its length (u16,
//! little-endian), then its bytes: the line, or the block's packed strokes
//! with their block set to 0.

/// The clipboard's room: some 8 KB, four pages of typing or a few of
/// writing.
pub const ROOM: usize = 8 * 1024;

/// An entry's kind.
const TEXT: u8 = 0;
const INK: u8 = 1;

/// A clipboard entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Entry<'a> {
    /// A line of text (a paragraph or a checklist item, as kept).
    Text(&'a [u8]),
    /// An ink line's strokes, packed, their block 0.
    Ink(&'a [u8]),
}

/// The lines cut or copied.
pub struct Clip {
    buf: [u8; ROOM],
    n: usize,
    /// Where the entry being written starts (its header's place).
    open: Option<usize>,
    /// Bumped by every copy, so an undo knows the lines it needs are
    /// still the ones kept.
    pub copies: u32,
}

impl Clip {
    /// Nothing kept.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            buf: [0; ROOM],
            n: 0,
            open: None,
            copies: 0,
        }
    }

    /// Emptied for a new copy.
    pub fn clear(&mut self) {
        (self.n, self.open) = (0, None);
        self.copies = self.copies.wrapping_add(1);
    }

    /// Whether nothing is kept.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// An entry begun (`ink`: an ink line's strokes follow); `false`
    /// where there's no room for its header.
    pub fn begin(&mut self, ink: bool) -> bool {
        if self.open.is_some() || self.n + 3 > ROOM {
            return false;
        }
        self.buf[self.n] = if ink { INK } else { TEXT };
        self.open = Some(self.n);
        self.n += 3;
        true
    }

    /// `bytes` added to the entry begun; `false` where they don't fit
    /// (the entry, and everything after the last whole one, let go).
    pub fn more(&mut self, bytes: &[u8]) -> bool {
        let Some(at) = self.open else { return false };
        let len = self.n - at - 3 + bytes.len();
        match self.buf.get_mut(self.n..self.n + bytes.len()) {
            Some(to) if len <= usize::from(u16::MAX) => {
                to.copy_from_slice(bytes);
                self.n += bytes.len();
                true
            }
            _ => {
                (self.n, self.open) = (at, None);
                false
            }
        }
    }

    /// The entry begun closed.
    pub fn end(&mut self) {
        if let Some(at) = self.open.take() {
            let len = (self.n - at - 3) as u16;
            self.buf[at + 1..at + 3].copy_from_slice(&len.to_le_bytes());
        }
    }

    /// A whole line of text kept; `false` where it doesn't fit.
    pub fn push_text(&mut self, line: &[u8]) -> bool {
        let ok = self.begin(false) && self.more(line);
        self.end();
        ok
    }

    /// The entries kept, in order (an entry still open is left out).
    pub fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        let end = self.open.unwrap_or(self.n);
        let mut at = 0;
        core::iter::from_fn(move || {
            if at + 3 > end {
                return None;
            }
            let kind = self.buf[at];
            let len = usize::from(u16::from_le_bytes([self.buf[at + 1], self.buf[at + 2]]));
            let bytes = self.buf.get(at + 3..at + 3 + len)?;
            at += 3 + len;
            Some(if kind == INK {
                Entry::Ink(bytes)
            } else {
                Entry::Text(bytes)
            })
        })
    }

    /// How many lines are kept.
    #[must_use]
    pub fn lines(&self) -> usize {
        self.entries().count()
    }
}

impl Default for Clip {
    fn default() -> Self {
        Self::new()
    }
}

/// The program-wide clipboard's words for `line` (what another program's
/// field takes): its text without a checklist's box or a paragraph's
/// continuation mark; nothing for an ink line.
#[must_use]
pub fn words(line: &[u8]) -> &[u8] {
    if crate::doc::ink_block(line).is_some() {
        return &[];
    }
    let l = line.strip_prefix(&[crate::doc::CONT]).unwrap_or(line);
    l.strip_prefix(b"[ ] ")
        .or_else(|| l.strip_prefix(b"[x] "))
        .unwrap_or(l)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;
    use std::vec::Vec;

    #[test]
    fn lines_and_ink_are_kept_in_order_and_what_does_not_fit_is_let_go() {
        let mut c = Box::new(Clip::new());
        assert!(c.is_empty());
        let g = c.copies;
        c.clear();
        assert_ne!(c.copies, g, "every copy a new generation");
        assert!(c.push_text(b"Buy milk"));
        assert!(c.begin(true));
        assert!(c.more(&[1, 2, 3]));
        assert!(c.more(&[4]));
        c.end();
        assert!(c.push_text(b"[ ] Call Sam"));
        assert!(c.push_text(b""));
        let got: Vec<Entry<'_>> = c.entries().collect();
        assert_eq!(
            got,
            [
                Entry::Text(b"Buy milk"),
                Entry::Ink(&[1, 2, 3, 4]),
                Entry::Text(b"[ ] Call Sam"),
                Entry::Text(b""),
            ]
        );
        assert_eq!(c.lines(), 4);
        // too big: that entry let go, the ones before kept whole
        let big = std::vec![7u8; ROOM];
        assert!(!c.push_text(&big));
        assert_eq!(c.lines(), 4);
        // filled to the last byte: whole entries only
        c.clear();
        let mut k = 0;
        while c.push_text(&[b'a'; 100]) {
            k += 1;
        }
        assert_eq!(k, ROOM / 103);
        assert!(c.entries().all(|e| e == Entry::Text(&[b'a'; 100])));
        // an entry left open isn't read
        c.clear();
        assert!(c.push_text(b"one"));
        assert!(c.begin(false));
        assert!(c.more(b"half"));
        assert_eq!(c.lines(), 1);
    }

    #[test]
    fn the_programs_clipboard_gets_a_line_s_words_alone() {
        assert_eq!(words(b"[ ] Call Sam"), b"Call Sam");
        assert_eq!(words(b"[x] Done"), b"Done");
        assert_eq!(words(&[crate::doc::CONT, b'o', b'n']), b"on");
        assert_eq!(words(&[crate::doc::INK_LINE]), b"");
        assert_eq!(words(b"Plain"), b"Plain");
    }
}
