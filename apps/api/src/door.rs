//! File Explorer's door to the cards as it crosses the wall (ADR-0045):
//! what the program asks ([`Ask`], `CARDDIR`'s words) and the answers it
//! reads ([`Rows`], [`Cards`]). Both sides are built from this one page.
//!
//! Rule 0: a file manager commonly hands the system a path, and the system
//! checks it: `..`, case, short names, odd letters. Here no name goes in. A
//! row carries a ticket the shell sealed, and only a ticket opens anything,
//! so there is nothing to spell wrong and nothing to check but the seal.

use crate::Text;

/// The question's name.
pub const ASK: &[u8] = b"CARDDIR";
/// A ticket's bytes: the card, what it lies under, its place, the seal.
pub const TICKET: usize = 18;
/// The cards: the SD card, the CF card.
pub const CARDS: usize = 2;
/// Listings going at once: one a pane, and the one that counts.
pub const WALKS: usize = 3;
/// The listing that counts a folder's things.
pub const COUNTS: u8 = 2;
/// The number an app reads the file handed to it by, in the lists of
/// [`crate::files`] (no list has so many: `LIST_MAX` is 250).
pub const HANDED: u8 = 255;
/// [`HANDED`] as the list's line for it starts.
pub const HANDED_LINE: &[u8] = b"255|";
/// What follows the kind in a `CARDFILES` asking for the handed file alone.
pub const HANDED_ONLY: &[u8] = b" handed";

/// The kind a question about the handed file is for, and from which byte
/// on: `CARDFILES "vcf handed"` (none: its name) or `CARDFILE "255 vcf
/// 0"`. `None`: a question about something else.
#[must_use]
pub fn handed_ask<'a>(what: &[u8], words: &'a [u8]) -> Option<(&'a [u8], Option<u64>)> {
    match what {
        b"CARDFILES" => words.strip_suffix(HANDED_ONLY).map(|k| (k, None)),
        b"CARDFILE" => {
            let mut w = words.strip_prefix(b"255 ")?.split(|&c| c == b' ');
            let kind = w.next()?;
            let from = match w.next() {
                Some(n) => core::str::from_utf8(n).ok()?.parse().ok()?,
                None => 0,
            };
            Some((kind, Some(from)))
        }
        _ => None,
    }
}

/// [`Row::attrs`]: can't be written.
pub const READ_ONLY: u8 = 0x01;
/// [`Row::attrs`]: hidden.
pub const HIDDEN: u8 = 0x02;
/// [`Row::attrs`]: the system's.
pub const SYSTEM: u8 = 0x04;
/// [`Row::attrs`]: a folder.
pub const FOLDER: u8 = 0x10;
/// [`Row::attrs`]: RetroPane's own (a bit no card uses).
pub const OWN: u8 = 0x40;

/// What opens one folder or file, once: the shell's seal is in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ticket(pub [u8; TICKET]);

impl Ticket {
    /// The card it is on (0 the SD card, 1 the CF card).
    #[must_use]
    pub const fn card(&self) -> u8 {
        self.0[0]
    }

    fn hex(&self, t: &mut Text<64>) {
        push_hex(t, &self.0);
    }

    fn of_hex(s: &[u8]) -> Option<Self> {
        of_hex(s).map(Self)
    }
}

fn push_hex(t: &mut Text<64>, bytes: &[u8]) {
    for b in bytes {
        t.push(&[b"0123456789abcdef"[usize::from(b >> 4)]]);
        t.push(&[b"0123456789abcdef"[usize::from(b & 15)]]);
    }
}

fn of_hex<const N: usize>(s: &[u8]) -> Option<[u8; N]> {
    let d = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    if s.len() != 2 * N {
        return None;
    }
    let mut t = [0; N];
    for (b, p) in t.iter_mut().zip(s.as_chunks::<2>().0) {
        *b = d(p[0])? << 4 | d(p[1])?;
    }
    Some(t)
}

/// What the program asks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    /// The cards: in or out, their sizes ([`Cards`]).
    Cards,
    /// A folder listed from its start, for a pane ([`Rows`]).
    List(u8, Ticket),
    /// The rest of a pane's listing.
    More(u8),
    /// How many things a folder holds ([`count_of`]); asked again while it
    /// says there is more.
    Count(Ticket),
    /// The file handed to its app: the answer is the app's number.
    Open(Ticket),
    /// The program or file given an icon on the desktop (rule 20).
    Desk(Ticket),
}

impl Ask {
    /// As `CARDDIR`'s words.
    #[must_use]
    pub fn words(&self) -> Text<64> {
        let mut t = Text::EMPTY;
        let (verb, pane, ticket) = match self {
            Self::Cards => (b'c', None, None),
            Self::List(p, k) => (b'l', Some(*p), Some(k)),
            Self::More(p) => (b'm', Some(*p), None),
            Self::Count(k) => (b'n', None, Some(k)),
            Self::Open(k) => (b'o', None, Some(k)),
            Self::Desk(k) => (b'd', None, Some(k)),
        };
        t.push(&[verb]);
        if let Some(p) = pane {
            t.push(&[b'0' + p]);
        }
        if let Some(k) = ticket {
            k.hex(&mut t);
        }
        t
    }

    /// The words read back; `None`: not an ask.
    #[must_use]
    pub fn of(words: &[u8]) -> Option<Self> {
        let (&verb, rest) = words.split_first()?;
        let pane = |c: u8| (c >= b'0' && c < b'0' + WALKS as u8 - 1).then(|| c - b'0');
        Some(match (verb, rest) {
            (b'c', []) => Self::Cards,
            (b'l', [p, k @ ..]) => Self::List(pane(*p)?, Ticket::of_hex(k)?),
            (b'm', [p]) => Self::More(pane(*p)?),
            (b'n', k) => Self::Count(Ticket::of_hex(k)?),
            (b'o', k) => Self::Open(Ticket::of_hex(k)?),
            (b'd', k) => Self::Desk(Ticket::of_hex(k)?),
            _ => return None,
        })
    }
}

/// The question that changes a card (ADR-0045 rule 12): refused in every
/// image without the writing switch.
pub const EDIT: &[u8] = b"CARDEDIT";
/// The bytes of a delete's one-time number.
pub const PERMIT: usize = 8;
/// A name's bytes in one [`Edit::Name`].
pub const NAME_PIECE: usize = 60;

/// What a change is about, told before it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    /// The file or folder itself.
    Item = 0,
    /// The folder it lies in.
    From = 1,
    /// The folder it goes to.
    To = 2,
}

/// The changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    /// The item copied into To.
    Copy,
    /// The item moved from From into To.
    Move,
    /// The item, in From, called by the name told.
    Rename,
    /// A folder of the name told made in To.
    Folder,
    /// What the item holds counted, before it may be deleted.
    Weigh,
    /// The owner asked, by the shell itself, whether all that was counted
    /// since the last asking may be deleted; stepped on till they answer.
    Ask,
    /// The item and all in it deleted, with the number its count gave.
    Delete([u8; PERMIT]),
}

/// What the program asks to change, and how far that is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edit {
    /// What the next change is about.
    Mark(Mark, Ticket),
    /// A piece of the new name; `true`: its first.
    Name(bool, Text<NAME_PIECE>),
    /// The change begun.
    Go(Change),
    /// A piece more of it; answered with [`Far`].
    Step,
    /// It stopped, and what it had made taken away again: stepped on till
    /// it is done.
    Stop,
}

impl Edit {
    /// As `CARDEDIT`'s words.
    #[must_use]
    pub fn words(&self) -> Text<64> {
        let mut t = Text::EMPTY;
        match self {
            Self::Mark(m, k) => {
                t.push(&[b"ift"[*m as usize]]);
                k.hex(&mut t);
            }
            Self::Name(first, piece) => {
                t.push(if *first { b"N" } else { b"n" });
                t.push(piece.get());
            }
            Self::Go(c) => {
                t.push(match c {
                    Change::Copy => b"gc",
                    Change::Move => b"gm",
                    Change::Rename => b"gr",
                    Change::Folder => b"gf",
                    Change::Weigh => b"gw",
                    Change::Ask => b"ga",
                    Change::Delete(_) => b"gd",
                });
                if let Change::Delete(p) = c {
                    push_hex(&mut t, p);
                }
            }
            Self::Step => t.push(b"s"),
            Self::Stop => t.push(b"x"),
        }
        t
    }

    /// The words read back; `None`: not a change.
    #[must_use]
    pub fn of(words: &[u8]) -> Option<Self> {
        let (&verb, rest) = words.split_first()?;
        let mark = |m| Some(Self::Mark(m, Ticket::of_hex(rest)?));
        match (verb, rest) {
            (b'i', _) => mark(Mark::Item),
            (b'f', _) => mark(Mark::From),
            (b't', _) => mark(Mark::To),
            (b'N' | b'n', p) if p.len() <= NAME_PIECE => {
                Some(Self::Name(verb == b'N', Text::of(p)))
            }
            (b'g', b"c") => Some(Self::Go(Change::Copy)),
            (b'g', b"m") => Some(Self::Go(Change::Move)),
            (b'g', b"r") => Some(Self::Go(Change::Rename)),
            (b'g', b"f") => Some(Self::Go(Change::Folder)),
            (b'g', b"w") => Some(Self::Go(Change::Weigh)),
            (b'g', b"a") => Some(Self::Go(Change::Ask)),
            (b'g', [b'd', p @ ..]) => Some(Self::Go(Change::Delete(of_hex(p)?))),
            (b's', []) => Some(Self::Step),
            (b'x', []) => Some(Self::Stop),
            _ => None,
        }
    }
}

/// What a change is at.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Part {
    /// Nothing under way; what was asked is done.
    #[default]
    Done,
    /// Counting what is to go.
    Weighing,
    /// Writing the copy.
    Copying,
    /// Reading the copy back.
    Checking,
    /// Deleting.
    Removing,
    /// Taking away what a stopped change had made.
    Undoing,
    /// The shell's question is up ([`Change::Ask`]).
    Asking,
}

/// How far a change is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Far {
    /// What it is at.
    pub part: Part,
    /// Files and folders in all, as far as counted.
    pub files: u32,
    /// The folders of them.
    pub folders: u32,
    /// Bytes done, of `total`.
    pub bytes: u64,
    /// Bytes in all, as far as counted.
    pub total: u64,
    /// A finished [`Change::Weigh`]: the number that lets it be deleted.
    pub permit: [u8; PERMIT],
}

impl Far {
    /// Its bytes.
    pub const LEN: usize = 33;

    /// Into `out`: its length.
    pub fn put(&self, out: &mut [u8]) -> Option<usize> {
        let o = out.first_chunk_mut::<{ Self::LEN }>()?;
        o[0] = self.part as u8;
        o[1..5].copy_from_slice(&self.files.to_le_bytes());
        o[5..9].copy_from_slice(&self.folders.to_le_bytes());
        o[9..17].copy_from_slice(&self.bytes.to_le_bytes());
        o[17..25].copy_from_slice(&self.total.to_le_bytes());
        o[25..33].copy_from_slice(&self.permit);
        Some(Self::LEN)
    }

    /// Read back.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let b: &[u8; Self::LEN] = b.try_into().ok()?;
        let four = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let eight = |at: usize| u64::from(four(at)) | u64::from(four(at + 4)) << 32;
        let mut permit = [0; PERMIT];
        permit.copy_from_slice(&b[25..]);
        Some(Self {
            part: match b[0] {
                0 => Part::Done,
                1 => Part::Weighing,
                2 => Part::Copying,
                3 => Part::Checking,
                4 => Part::Removing,
                5 => Part::Undoing,
                6 => Part::Asking,
                _ => return None,
            },
            files: four(1),
            folders: four(5),
            bytes: eight(9),
            total: eight(17),
            permit,
        })
    }
}

/// How a card stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum State {
    /// None in the slot.
    #[default]
    Out,
    /// In, but not one RetroPane can read.
    Unreadable,
    /// Read.
    In,
}

/// One card, as [`Ask::Cards`] is answered.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Card {
    /// In or out.
    pub state: State,
    /// Rises when anything on it may have changed: what the program keeps
    /// of it is good while this stands.
    pub change: u32,
    /// Its size in bytes.
    pub total: u64,
    /// Its free bytes, once counted.
    pub free: Option<u64>,
    /// Its root folder's ticket.
    pub root: Ticket,
}

impl Card {
    /// No card.
    pub const NONE: Self = Self {
        state: State::Out,
        change: 0,
        total: 0,
        free: None,
        root: Ticket([0; TICKET]),
    };
}

const CARD: usize = 1 + 4 + 8 + 8 + TICKET;

/// Both cards' answer into `out`: its length.
#[must_use]
pub fn put_cards(cards: &[Card; CARDS], out: &mut [u8]) -> Option<usize> {
    let out = out.get_mut(..CARD * CARDS)?;
    for (o, c) in out.as_chunks_mut::<CARD>().0.iter_mut().zip(cards) {
        o[0] = c.state as u8;
        o[1..5].copy_from_slice(&c.change.to_le_bytes());
        o[5..13].copy_from_slice(&c.total.to_le_bytes());
        o[13..21].copy_from_slice(&c.free.unwrap_or(u64::MAX).to_le_bytes());
        o[21..].copy_from_slice(&c.root.0);
    }
    Some(CARD * CARDS)
}

/// The answer read; `None`: not one.
#[must_use]
pub fn cards_of(body: &[u8]) -> Option<[Card; CARDS]> {
    if body.len() != CARD * CARDS {
        return None;
    }
    let mut all = [Card::NONE; CARDS];
    for (c, b) in all.iter_mut().zip(body.as_chunks::<CARD>().0) {
        let free = word(b, 13);
        *c = Card {
            state: match b[0] {
                1 => State::Unreadable,
                2 => State::In,
                _ => State::Out,
            },
            change: u32::from_le_bytes([b[1], b[2], b[3], b[4]]),
            total: word(b, 5),
            free: (free != u64::MAX).then_some(free),
            root: ticket(b, 21),
        };
    }
    Some(all)
}

fn word(b: &[u8], at: usize) -> u64 {
    let mut w = [0; 8];
    w.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(w)
}

fn ticket(b: &[u8], at: usize) -> Ticket {
    let mut t = [0; TICKET];
    t.copy_from_slice(&b[at..at + TICKET]);
    Ticket(t)
}

/// A date and time as one number, later ones larger; 0: none recorded.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct When(pub u32);

impl When {
    /// `year` from 1980 to 2107, the rest as a clock says them.
    #[must_use]
    pub const fn of(year: u16, month: u8, day: u8, hour: u8, minute: u8) -> Self {
        let y = year.saturating_sub(1980) as u32;
        Self(
            (if y > 127 { 127 } else { y }) << 20
                | (month as u32 & 15) << 16
                | (day as u32 & 31) << 11
                | (hour as u32 & 31) << 6
                | minute as u32 & 63,
        )
    }

    /// Year, month, day, hour, minute; `None`: no date.
    #[must_use]
    pub const fn parts(self) -> Option<(u16, u8, u8, u8, u8)> {
        let v = self.0;
        let (m, d) = ((v >> 16 & 15) as u8, (v >> 11 & 31) as u8);
        if m == 0 || m > 12 || d == 0 {
            return None;
        }
        let y = 1980 + (v >> 20 & 127) as u16;
        Some((y, m, d, (v >> 6 & 31) as u8, (v & 63) as u8))
    }
}

/// One thing in a folder.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Row<'a> {
    /// What opens it.
    pub ticket: Ticket,
    /// Its bytes (a folder's 0).
    pub size: u64,
    /// When it was last changed.
    pub when: When,
    /// [`FOLDER`], [`HIDDEN`] and the others.
    pub attrs: u8,
    /// Its name, UTF-8.
    pub name: &'a [u8],
}

/// A row's bytes before its name.
pub const HEAD: usize = TICKET + 8 + 4 + 1 + 2;

impl<'a> Row<'a> {
    /// Its bytes in an answer.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        HEAD + self.name.len()
    }

    /// Whether it is a folder.
    #[must_use]
    pub const fn folder(&self) -> bool {
        self.attrs & FOLDER != 0
    }

    /// Whether it shows only with Hidden files on.
    #[must_use]
    pub const fn hidden(&self) -> bool {
        self.attrs & (HIDDEN | SYSTEM | OWN) != 0
    }

    /// Written at the start of `out`; `None`: no room.
    pub fn put(&self, out: &mut [u8]) -> Option<usize> {
        let n = self.bytes();
        let o = out.get_mut(..n)?;
        let len = u16::try_from(self.name.len()).ok()?;
        o[..TICKET].copy_from_slice(&self.ticket.0);
        o[TICKET..TICKET + 8].copy_from_slice(&self.size.to_le_bytes());
        o[TICKET + 8..TICKET + 12].copy_from_slice(&self.when.0.to_le_bytes());
        o[TICKET + 12] = self.attrs;
        o[TICKET + 13..HEAD].copy_from_slice(&len.to_le_bytes());
        o[HEAD..].copy_from_slice(self.name);
        Some(n)
    }

    /// The row at the start of `b`; `None`: none whole.
    #[must_use]
    pub fn of(b: &'a [u8]) -> Option<Self> {
        let h = b.get(..HEAD)?;
        let len = usize::from(u16::from_le_bytes([h[HEAD - 2], h[HEAD - 1]]));
        let mut when = [0; 4];
        when.copy_from_slice(&h[TICKET + 8..TICKET + 12]);
        Some(Self {
            ticket: ticket(h, 0),
            size: word(h, TICKET),
            when: When(u32::from_le_bytes(when)),
            attrs: h[TICKET + 12],
            name: b.get(HEAD..HEAD + len)?,
        })
    }
}

/// An answer's first byte: more to come ([`Ask::More`]).
pub const MORE: u8 = 1;
/// ... and: the folder couldn't be read to its end.
pub const BROKEN: u8 = 2;

/// The rows of an answer to [`Ask::List`] or [`Ask::More`].
#[derive(Clone, Copy, Debug)]
pub struct Rows<'a> {
    /// More to come.
    pub more: bool,
    /// The folder can't be read to its end: what is here is all there is.
    pub broken: bool,
    left: &'a [u8],
}

impl<'a> Rows<'a> {
    /// The answer read; `None`: not one.
    #[must_use]
    pub fn of(body: &'a [u8]) -> Option<Self> {
        let (&s, left) = body.split_first()?;
        Some(Self {
            more: s & MORE != 0,
            broken: s & BROKEN != 0,
            left,
        })
    }
}

impl<'a> Iterator for Rows<'a> {
    type Item = Row<'a>;
    fn next(&mut self) -> Option<Row<'a>> {
        let r = Row::of(self.left)?;
        self.left = &self.left[r.bytes()..];
        Some(r)
    }
}

/// [`Ask::Count`]'s answer: how many so far, and whether there is more.
#[must_use]
pub fn count_of(body: &[u8]) -> Option<(u32, bool)> {
    match body {
        [s, a, b, c, d] => Some((u32::from_le_bytes([*a, *b, *c, *d]), s & MORE != 0)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    #[test]
    fn an_ask_reads_back_as_itself_and_fits() {
        let k = Ticket(core::array::from_fn(|i| (i * 37 + 3) as u8));
        for a in [
            Ask::Cards,
            Ask::List(1, k),
            Ask::More(0),
            Ask::Count(k),
            Ask::Open(k),
            Ask::Desk(k),
        ] {
            let w = a.words();
            assert_eq!(Ask::of(w.get()), Some(a));
            for cut in 0..w.get().len() {
                assert_eq!(Ask::of(&w.get()[..cut]), None, "{a:?} cut at {cut}");
            }
        }
        // (the listing that counts is the shell's own to start)
        assert_eq!(Ask::of(b"m2"), None);
        assert_eq!(Ask::of(b"x"), None);
    }

    #[test]
    fn rows_read_back_and_a_cut_one_is_none() {
        let rows = [("Albums", FOLDER, 0), ("Été.mp3", 0, 5_100_000_000u64)];
        let mut b = Vec::from([MORE]);
        for (n, attrs, size) in rows {
            let r = Row {
                ticket: Ticket([7; TICKET]),
                size,
                when: When::of(2026, 12, 28, 13, 5),
                attrs,
                name: n.as_bytes(),
            };
            let mut o = [0; 80];
            let k = r.put(&mut o).unwrap();
            assert!(r.put(&mut o[..k - 1]).is_none());
            b.extend(&o[..k]);
        }
        let got = Rows::of(&b).unwrap();
        assert!(got.more && !got.broken);
        let got: Vec<_> = got.map(|r| (r.name, r.attrs, r.size)).collect();
        assert_eq!(got.len(), 2);
        assert_eq!(got[1], ("Été.mp3".as_bytes(), 0, 5_100_000_000));
        assert_eq!(Rows::of(&b[..b.len() - 1]).unwrap().count(), 1);
        assert_eq!(
            Row::of(&b[1..]).unwrap().when.parts(),
            Some((2026, 12, 28, 13, 5))
        );
    }

    #[test]
    fn the_cards_read_back() {
        let mut c = [Card::NONE; CARDS];
        c[0] = Card {
            state: State::In,
            change: 9,
            total: 8 << 30,
            free: Some(3),
            root: Ticket([1; TICKET]),
        };
        let mut b = [0; 100];
        let n = put_cards(&c, &mut b).unwrap();
        assert_eq!(cards_of(&b[..n]), Some(c));
        assert_eq!(cards_of(&b[..n - 1]), None);
        assert_eq!(When::default().parts(), None);
    }

    #[test]
    fn a_change_crosses_and_comes_back_the_same() {
        let k = Ticket([0xA7; TICKET]);
        for e in [
            Edit::Mark(Mark::Item, k),
            Edit::Mark(Mark::From, k),
            Edit::Mark(Mark::To, k),
            Edit::Name(true, Text::of(b"N\xC3\xA9w")),
            Edit::Name(false, Text::of(&[b'x'; NAME_PIECE])),
            Edit::Go(Change::Copy),
            Edit::Go(Change::Move),
            Edit::Go(Change::Rename),
            Edit::Go(Change::Folder),
            Edit::Go(Change::Weigh),
            Edit::Go(Change::Delete([9; PERMIT])),
            Edit::Step,
            Edit::Stop,
        ] {
            assert_eq!(Edit::of(e.words().get()), Some(e));
        }
        for bad in [&b""[..], b"i12", b"g", b"gd", b"gdzz", b"s1", b"q"] {
            assert_eq!(Edit::of(bad), None);
        }
        let f = Far {
            part: Part::Checking,
            files: 7,
            folders: 2,
            bytes: 5 << 33,
            total: 6 << 33,
            permit: [3; PERMIT],
        };
        let mut b = [0; 40];
        assert_eq!(f.put(&mut b), Some(Far::LEN));
        assert_eq!(Far::of(&b[..Far::LEN]), Some(f));
        b[0] = 9;
        assert_eq!(Far::of(&b[..Far::LEN]), None);
    }

    #[test]
    fn a_question_about_the_handed_file_is_known() {
        let q = |a: &'static [u8], b: &'static [u8]| handed_ask(a, b);
        assert_eq!(q(b"CARDFILES", b"vcf handed"), Some((&b"vcf"[..], None)));
        assert_eq!(q(b"CARDFILES", b"vcf"), None);
        assert_eq!(q(b"CARDFILE", b"255 ics"), Some((&b"ics"[..], Some(0))));
        assert_eq!(
            q(b"CARDFILE", b"255 txt 512"),
            Some((&b"txt"[..], Some(512)))
        );
        for no in [&b"25 txt 0"[..], b"255", b"255 txt x", b"2550 txt 0"] {
            assert_eq!(handed_ask(b"CARDFILE", no), None);
        }
    }
}
