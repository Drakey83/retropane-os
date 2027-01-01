//! What File Explorer has sent to the desktop (ADR-0045 rule 20): programs by
//! their number in the cards' list, files by where their entry lies.
//!
//! Iterate, don't imitate (rule 0): Windows writes a `.lnk` file for each,
//! with a path in it, and one whose file was renamed or taken away stays as a
//! dead icon that searches the disk when it is tapped. Ours keeps no path and
//! writes no file for each: one record of 96 bytes with the entry's own place
//! on its card, looked at once as it is opened, so a file is found with no
//! folder read, and one that is another now is never opened for it.

/// Where they are kept, on the SD card.
pub const KEPT: &str = "RetroPane/desktop.bin";
/// The most kept.
pub const MOST: usize = 24;
/// The bytes of one.
const EACH: usize = 96;
/// The bytes of all with their head.
pub const BYTES: usize = 8 + MOST * EACH;
const IS: [u8; 4] = *b"RPD1";
/// The longest file's name kept.
pub const NAME: usize = 72;
/// [`Rec::app`] of a program.
pub const PROGRAM: u8 = 0xFF;

/// One of them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rec {
    /// A program's in the cards' list, a file's own ([`Rec::file`]).
    pub number: u32,
    /// The card's volume number (a file's).
    pub serial: u32,
    /// The entry's place on it.
    pub loc: u64,
    /// The card it was on.
    pub card: u8,
    /// What the entry lies in, as the door has it.
    pub under: u8,
    /// The app that opens it, or [`PROGRAM`].
    pub app: u8,
    /// The desktop has still to put its icon on.
    pub new: bool,
    len: u8,
    name: [u8; NAME],
}

impl Rec {
    const NONE: Self = Self {
        number: 0,
        serial: 0,
        loc: 0,
        card: 0,
        under: 0,
        app: 0,
        new: false,
        len: 0,
        name: [0; NAME],
    };

    /// A program, by its number in the cards' list.
    #[must_use]
    pub const fn program(number: u32) -> Self {
        Self {
            number,
            app: PROGRAM,
            new: true,
            ..Self::NONE
        }
    }

    /// The file `name` at `loc` of card `card`; `None`: too long a name.
    #[must_use]
    pub fn file(
        (card, serial): (u8, u32),
        (under, loc): (u8, u64),
        app: u8,
        name: &[u8],
    ) -> Option<Self> {
        let mut r = Self {
            serial,
            loc,
            card,
            under,
            app,
            new: true,
            len: name.len() as u8,
            ..Self::NONE
        };
        r.name.get_mut(..name.len())?.copy_from_slice(name);
        let (s, l) = (serial.to_le_bytes(), loc.to_le_bytes());
        let all = s.iter().chain(&l).chain(name);
        let h = all.fold(0x811c_9dc5 ^ u32::from(card), |h, b| {
            (h ^ u32::from(*b)).wrapping_mul(0x0100_0193)
        });
        r.number = h.max(1);
        Some(r)
    }

    /// Its name as the card has it.
    #[must_use]
    pub fn name(&self) -> &[u8] {
        self.name.get(..usize::from(self.len)).unwrap_or(b"")
    }

    /// The name with no `.txt` after it.
    #[must_use]
    pub fn title(&self) -> &[u8] {
        let n = self.name();
        match n.iter().rposition(|&c| c == b'.') {
            Some(k) if k > 0 => &n[..k],
            _ => n,
        }
    }

    fn write(&self, o: &mut [u8]) {
        o[..4].copy_from_slice(&self.number.to_le_bytes());
        o[4..8].copy_from_slice(&self.serial.to_le_bytes());
        o[8..16].copy_from_slice(&self.loc.to_le_bytes());
        o[16..21].copy_from_slice(&[
            self.card,
            self.under,
            self.app,
            u8::from(self.new),
            self.len,
        ]);
        o[24..].copy_from_slice(&self.name);
    }

    fn read(b: &[u8; EACH]) -> Option<Self> {
        let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let mut name = [0; NAME];
        name.copy_from_slice(&b[24..]);
        let r = Self {
            number: word(0),
            serial: word(4),
            loc: u64::from(word(12)) << 32 | u64::from(word(8)),
            card: b[16],
            under: b[17],
            app: b[18],
            new: b[19] == 1,
            len: b[20],
            name,
        };
        // (a card's bytes are anybody's: a name is one line, as it is told)
        let whole = r.number != 0
            && r.card < 2
            && usize::from(r.len) <= NAME
            && core::str::from_utf8(r.name()).is_ok()
            && !r.name().iter().any(|&c| c < b' ' || c == b'|')
            && (r.app == PROGRAM || r.app < 26 && r.len > 0);
        whole.then_some(r)
    }
}

/// All of them.
pub struct Sent {
    all: [Rec; MOST],
    n: usize,
    /// They were read from the SD card in the slot.
    pub known: bool,
    /// The cards in their slots: a file on one that is out isn't told of.
    pub here: [bool; 2],
}

impl Default for Sent {
    fn default() -> Self {
        Self::NONE
    }
}

impl Sent {
    /// None, before the card was read.
    pub const NONE: Self = Self {
        all: [Rec::NONE; MOST],
        n: 0,
        known: false,
        here: [false; 2],
    };

    /// All of them, in the order sent.
    #[must_use]
    pub fn all(&self) -> &[Rec] {
        self.all.get(..self.n).unwrap_or(&[])
    }

    /// The one with this number.
    #[must_use]
    pub fn numbered(&self, number: u32) -> Option<&Rec> {
        self.all().iter().find(|r| r.number == number)
    }

    /// Whether the desktop has still to put that one on.
    #[must_use]
    pub fn is_new(&self, number: u32) -> bool {
        self.numbered(number).is_some_and(|r| r.new)
    }

    /// The files whose card is in.
    pub fn files(&self) -> impl Iterator<Item = &Rec> {
        let here = |r: &&Rec| self.here.get(usize::from(r.card)) == Some(&true);
        self.all().iter().filter(|r| r.app != PROGRAM).filter(here)
    }

    /// `r` sent (again: its icon is put on again); `false`: no room.
    pub fn send(&mut self, r: Rec) -> bool {
        let at = self.all().iter().position(|o| o.number == r.number);
        let at = at.unwrap_or(self.n);
        let Some(o) = self.all.get_mut(at) else {
            return false;
        };
        *o = r;
        self.n = self.n.max(at + 1);
        true
    }

    /// The desktop has put `number`'s icon on. Whether that is news.
    pub fn put_on(&mut self, number: u32) -> bool {
        let r = self.all[..self.n].iter_mut().find(|r| r.number == number);
        r.is_some_and(|r| core::mem::replace(&mut r.new, false))
    }

    /// `number`'s icon is deleted. Whether that is news.
    pub fn delete(&mut self, number: u32) -> bool {
        let Some(k) = self.all().iter().position(|r| r.number == number) else {
            return false;
        };
        self.all[..self.n].copy_within(k + 1.., k);
        self.n -= 1;
        true
    }

    /// As they are kept: into `out`, how long.
    pub fn write(&self, out: &mut [u8]) -> Option<usize> {
        let (head, rest) = out.get_mut(..8 + self.n * EACH)?.split_at_mut(8);
        head[..4].copy_from_slice(&IS);
        head[4..].copy_from_slice(&(self.n as u32).to_le_bytes());
        for (r, o) in self.all().iter().zip(rest.as_chunks_mut::<EACH>().0) {
            r.write(o);
        }
        Some(8 + self.n * EACH)
    }

    /// Read back from what the SD card in the slot keeps; one that isn't
    /// whole is left out.
    pub fn read(&mut self, kept: &[u8]) {
        (self.n, self.known) = (0, true);
        let Some(rest) = kept.strip_prefix(&IS).and_then(|b| b.get(4..)) else {
            return;
        };
        for r in rest.as_chunks::<EACH>().0.iter().filter_map(Rec::read) {
            self.send(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(k: u64) -> Rec {
        Rec::file((0, 7), (4, 4096 + k), 8, b"A song. Live.mp3").unwrap()
    }

    #[test]
    fn what_is_sent_reads_back_and_a_bad_one_is_left_out() {
        let mut s = Sent::NONE;
        assert!(s.send(Rec::program(0x1234)) && s.send(song(1)) && s.send(song(2)));
        assert_eq!(song(1).title(), b"A song. Live");
        assert!(s.put_on(0x1234) && !s.put_on(0x1234));
        let mut b = [0; BYTES];
        let n = s.write(&mut b).unwrap();
        let mut t = Sent::NONE;
        t.read(&b[..n]);
        assert!(t.known && t.all() == s.all());
        // a line's end in a name, a card there isn't, a cut file, another's
        b[8 + EACH + 24] = b'\n';
        t.read(&b[..n]);
        assert_eq!(t.all().len(), 2);
        b[8 + 16] = 9;
        t.read(&b[..n]);
        assert_eq!(t.all(), &[song(2)]);
        t.read(&b[..n - 1]);
        assert!(t.all().is_empty());
        t.read(b"something else that lay there");
        assert!(t.known && t.all().is_empty());
    }

    #[test]
    fn sent_twice_is_one_and_a_full_list_says_so() {
        let mut s = Sent::NONE;
        for k in 0..MOST as u64 {
            assert!(s.send(song(k)));
        }
        assert!(!s.send(song(99)));
        s.put_on(song(3).number);
        assert!(!s.is_new(song(3).number));
        assert!(s.send(song(3)) && s.is_new(song(3).number));
        assert_eq!(s.all().len(), MOST);
        assert!(s.delete(song(3).number) && !s.delete(song(3).number));
        assert!(s.send(song(99)));
        // (none is told of while its card is out)
        assert_eq!(s.files().count(), 0);
        s.here = [true, false];
        assert_eq!(s.files().count(), MOST);
        assert!(Rec::file((0, 7), (4, 1), 8, &[b'a'; NAME + 1]).is_none());
    }
}
