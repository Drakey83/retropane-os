//! The games on the cards and the programs installed on them, each a row of
//! Start's Programs page with its own icon, and an icon of the desktop's.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's Programs showed what an
//! installer had written a shortcut for, so a game copied to a card was in
//! no menu, and one taken off its card left a dead shortcut behind. Ours
//! asks the shell what is really on the cards now, after the desktop's own
//! pictures, so it starts no slower for them; and nothing is written for it
//! that could be left behind. The desktop's pictures of them are lent
//! (`Pics::alloc_lent`): a program short of room takes one and it is asked
//! for again, so twenty games' icons cost no program any memory.

use core::num::NonZeroU32;
use rp_app::{Ctx, NetAsk, Pic, Text};

/// The most shown.
pub const MOST: usize = 32;
/// The icon's side here, and in the shell's answer.
pub const SIDE: u16 = 24;
const FROM: usize = 48;
/// The icons asked for at once (a question's 64 letters).
const AT_ONCE: usize = 7;

/// A picture of one.
#[derive(Clone, Copy)]
enum Face {
    /// Not asked for yet.
    Due,
    Here(Pic),
    /// It has none, or there was no room: until the list is next asked.
    None,
}

/// The sides an icon has here.
const SIDES: [u16; 3] = [SIDE, 32, FROM as u16];

/// A square picture of one of [`SIDES`] in four bytes, not a [`Pic`]'s ten:
/// its key, whose slot leaves the top two bits free, and there which side.
/// The table of them all is in memory twice (as it is, and as it begins), and
/// Classic is held to its size.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Held(NonZeroU32);

impl Held {
    pub fn of(p: Pic) -> Option<Self> {
        let side = SIDES.iter().position(|&s| s == p.w && s == p.h)? as u32;
        let key = p.key();
        let whole = key >> 30 == 0;
        NonZeroU32::new(key | side << 30)
            .filter(|_| whole)
            .map(Self)
    }

    pub fn pic(self) -> Pic {
        let w = self.0.get();
        let side = SIDES[(w >> 30) as usize % SIDES.len()];
        Pic::of_key(w & !(3 << 30), side, side)
    }
}

/// One of them.
#[derive(Clone, Copy)]
pub struct One {
    number: NonZeroU32,
    /// Its icon for Start, and for the desktop.
    small: Kept,
    big: Kept,
    title: [u8; 40],
    /// The title's length, and [`One::GAME`].
    len: u8,
    /// A file's app, its number and one more; 0: a program.
    file: u8,
    /// [`One::SENT`] and the others.
    flags: u8,
}

impl One {
    const GAME: u8 = 0x80;
    /// File Explorer sent it: its icon is to be put on.
    const SENT: u8 = 1;
    /// The shell is to be told that it was put on, or deleted.
    const PUT: u8 = 2;
    const GONE: u8 = 4;

    /// The app that opens it, if it is a file.
    pub const fn file(&self) -> Option<u8> {
        self.file.checked_sub(1)
    }

    pub const fn sent(&self) -> bool {
        self.flags & Self::SENT != 0
    }

    pub const fn number(&self) -> u32 {
        self.number.get()
    }

    pub const fn game(&self) -> bool {
        self.len & Self::GAME != 0
    }

    pub fn title(&self) -> Text<40> {
        let n = usize::from(self.len & !Self::GAME);
        Text::of(self.title.get(..n).unwrap_or_default())
    }
}

/// A [`Face`] as it is kept: 0 due, all ones none, else a [`Held`].
#[derive(Clone, Copy, PartialEq, Eq)]
struct Kept(u32);

impl Kept {
    const DUE: Self = Self(0);
    const NONE: Self = Self(u32::MAX);

    fn face(self) -> Face {
        match NonZeroU32::new(self.0) {
            None => Face::Due,
            Some(_) if self == Self::NONE => Face::None,
            Some(w) => Face::Here(Held(w).pic()),
        }
    }

    /// What it is once its answer came: one still due only.
    fn said(&mut self, pic: Option<Pic>) {
        if *self == Self::DUE {
            *self = pic
                .and_then(Held::of)
                .map_or(Self::NONE, |h| Self(h.0.get()));
        }
    }
}

/// What is asked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Nothing,
    /// An icon put on or deleted, told; a file to be opened.
    Told,
    Open,
    List,
    Icons([u8; AT_ONCE]),
}

/// Them all.
pub struct Mine {
    all: [Option<One>; MOST],
    /// The list is to be asked for, from this one on.
    due: Option<u8>,
    asked: Asked,
    /// Start's Programs, or the wall, shows them: their small icons.
    pub start: bool,
    /// Those with an icon on the desktop (a bit each), and its side.
    pub desk: (u64, u16),
    /// The list came anew: the desktop looks for games it hasn't got.
    pub news: bool,
    /// The cards are still being looked through: the page's other
    /// questions have every second turn.
    looking: bool,
    /// The file to be opened.
    opens: Option<NonZeroU32>,
}

impl Mine {
    /// All zeros, so that no copy of it is kept in the program (1.8 KB); the
    /// desktop asks for the list as it starts ([`Self::come`]).
    pub const NEW: Self = Self {
        all: [None; MOST],
        due: None,
        asked: Asked::Nothing,
        start: false,
        desk: (0, 0),
        news: false,
        opens: None,
        looking: false,
    };

    /// The file `number` is to be opened: asked of the shell next.
    pub fn open(&mut self, number: u32) {
        self.opens = NonZeroU32::new(number);
    }

    /// What was asked is a file to be opened.
    pub fn opening(&self) -> bool {
        self.asked == Asked::Open
    }

    /// `k`'s icon was put on the desktop.
    pub fn put_on(&mut self, k: u8) {
        if let Some(Some(o)) = self.all.get_mut(usize::from(k)) {
            o.flags = o.flags & !One::SENT | if o.sent() { One::PUT } else { 0 };
        }
    }

    /// `k`'s icon was deleted: a file has no other place, so it is gone from
    /// the shell's list with it.
    pub fn deleted(&mut self, k: u8) {
        if let Some(Some(o)) = self.all.get_mut(usize::from(k))
            && o.file != 0
        {
            o.flags |= One::GONE;
        }
    }

    pub const fn asked(&self) -> bool {
        !matches!(self.asked, Asked::Nothing)
    }

    /// The desktop or its Programs page is come to: what is there is asked
    /// again.
    pub fn come(&mut self) {
        if self.due.is_none() {
            self.due = Some(0);
        }
        for o in self.all.iter_mut().flatten() {
            for f in [&mut o.small, &mut o.big] {
                if *f == Kept::NONE {
                    *f = Kept::DUE;
                }
            }
        }
    }

    /// Whether another question goes first this time.
    pub const fn waits(&mut self) -> bool {
        core::mem::replace(&mut self.looking, false)
    }

    /// Nothing on the cards (the tests of all else).
    #[cfg(test)]
    pub fn none_there(&mut self) {
        self.due = None;
    }

    /// The one of that number.
    pub fn numbered(&self, number: u32) -> Option<u8> {
        let k = self
            .all
            .iter()
            .flatten()
            .position(|o| o.number() == number)?;
        Some(k as u8)
    }

    pub fn get(&self, k: u8) -> Option<&One> {
        self.all.get(usize::from(k))?.as_ref()
    }

    pub fn len(&self) -> u8 {
        self.all.iter().flatten().count() as u8
    }

    /// The icon of the `k`th, once it is here.
    pub fn pic(&self, k: u8) -> Option<Pic> {
        match self.get(k)?.small.face() {
            Face::Here(p) => Some(p),
            _ => None,
        }
    }

    /// Its icon for the desktop, once it is here.
    pub fn big(&self, k: u8) -> Option<Pic> {
        match self.get(k)?.big.face() {
            Face::Here(p) => Some(p),
            _ => None,
        }
    }

    /// The desktop's pictures no longer wanted given back, and those a
    /// program has taken asked for again.
    pub fn tidy(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        let (on, side) = self.desk;
        for (k, o) in self.all.iter_mut().flatten().enumerate() {
            if let Face::Here(p) = o.big.face() {
                let there = pics.lent(p);
                let wanted = on & 1 << k != 0 && p.w == side;
                if there && !wanted {
                    pics.free(p);
                }
                if !there || !wanted {
                    o.big = Kept::DUE;
                }
            }
        }
    }

    /// The next question: the list, then the icons, some at a time.
    pub fn ask(&mut self) -> Option<NetAsk> {
        if let Some(from) = self.due {
            self.asked = Asked::List;
            let mut b = *b"00 all";
            (b[0], b[1]) = (b'0' + from / 10, b'0' + from % 10);
            return Some(NetAsk {
                what: b"CARDGAMESNEW",
                arg: Text::of(&b),
            });
        }
        if let Some(number) = self.opens.take() {
            self.asked = Asked::Open;
            return Some(told(b'=', number.get()));
        }
        for at in &mut self.all {
            let Some(o) = at else { continue };
            let (number, flags) = (o.number(), o.flags);
            if flags & (One::PUT | One::GONE) == 0 {
                continue;
            }
            self.asked = Asked::Told;
            if flags & One::GONE == 0 {
                o.flags &= !One::PUT;
                return Some(told(b'+', number));
            }
            o.flags = 0;
            // (what is left is asked for again)
            self.due = Some(0);
            return Some(told(b'-', number));
        }
        let mut b = [b' '; AT_ONCE * 9];
        let mut which = [u8::MAX; AT_ONCE];
        let mut n = 0;
        for (k, o) in self.all.iter().flatten().enumerate() {
            // (a file has its app's icon)
            let due = o.file == 0 && self.start && o.small == Kept::DUE
                || o.file == 0 && self.desk.0 & 1 << k != 0 && o.big == Kept::DUE;
            if !due || n == AT_ONCE {
                continue;
            }
            which[n] = k as u8;
            hex(o.number(), &mut b[n * 9..]);
            n += 1;
        }
        if n == 0 {
            return None;
        }
        self.asked = Asked::Icons(which);
        Some(NetAsk {
            what: b"CARDGAMEICON",
            arg: Text::of(&b[..n * 9]),
        })
    }

    /// Its answer: whether the page looks another way.
    #[inline(never)]
    pub fn answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> bool {
        match core::mem::replace(&mut self.asked, Asked::Nothing) {
            Asked::Nothing | Asked::Told | Asked::Open => false,
            Asked::List => self.list(ok, body, cx),
            Asked::Icons(which) => {
                // (how many are spoken of, a bit for each that has one)
                let (head, mut px) = body.split_at_checked(4).unwrap_or((&[0; 4], &[]));
                let spoken = if ok { usize::from(head[0]) } else { 0 };
                let mut new = false;
                for (i, &k) in which.iter().enumerate() {
                    let Some(o) = self.all.get_mut(usize::from(k)).and_then(Option::as_mut) else {
                        break;
                    };
                    if i >= spoken {
                        // (no room or time for it now; nothing said at all:
                        // not asked again and again)
                        if spoken == 0 {
                            o.small.said(None);
                            o.big.said(None);
                        }
                        continue;
                    }
                    let one = if head[1] & 1 << i != 0 {
                        let (one, rest) = px.split_at_checked(FROM * FROM * 4).unwrap_or_default();
                        px = rest;
                        one
                    } else {
                        &[]
                    };
                    if self.start {
                        o.small.said(sized(one, SIDE, false, cx));
                    }
                    if self.desk.0 & 1 << k != 0 && o.big == Kept::DUE {
                        o.big.said(sized(one, self.desk.1, true, cx));
                    }
                    new = true;
                }
                new
            }
        }
    }

    /// The list's lines ("number card title|file"; a card of 2 or 3: a
    /// program, not a game), after "1" (still looking) or "0" and how many.
    fn list(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> bool {
        let mut lines = body.split(|&c| c == b'\n').filter(|l| ok && !l.is_empty());
        let Some(head) = lines.next() else {
            self.due = None;
            return false;
        };
        if head == b"1" {
            // (asked again at the loop's next turn but one)
            self.looking = true;
            return false;
        }
        let from = usize::from(self.due.take().unwrap_or(0));
        let was = self.all;
        let mut n = from;
        for o in lines.filter_map(one) {
            let Some(to) = self.all.get_mut(n) else { break };
            let kept = was.iter().flatten().find(|w| w.number == o.number);
            *to = Some(One {
                small: kept.map_or(Kept::DUE, |w| w.small),
                big: kept.map_or(Kept::DUE, |w| w.big),
                flags: o.flags | kept.map_or(0, |w| w.flags & !One::SENT),
                ..o
            });
            n += 1;
        }
        let total = head.strip_prefix(b"0 ");
        let total = total.and_then(|w| core::str::from_utf8(w).ok()?.parse().ok());
        if n > from && n < MOST.min(total.unwrap_or(0)) {
            self.due = Some(n as u8);
        } else {
            self.all[n..].fill(None);
            for w in was.iter().flatten() {
                let gone = !self.all.iter().flatten().any(|o| o.number == w.number);
                let Some(pics) = cx.pics.filter(|_| gone) else {
                    continue;
                };
                if let Face::Here(p) = w.small.face() {
                    pics.free(p);
                }
                if let Face::Here(p) = w.big.face()
                    && pics.lent(p)
                {
                    pics.free(p);
                }
            }
        }
        let same = |(a, b): (&Option<One>, &Option<One>)| {
            a.as_ref().map(|o| o.number) == b.as_ref().map(|o| o.number)
        };
        let new = !was.iter().zip(&self.all).all(same);
        if new {
            // (which of them is on the desktop is by their places here)
            self.desk.0 = 0;
        }
        // (one sent again is news too: its icon is put on as the page is drawn)
        let new = new || self.all.iter().flatten().any(One::sent);
        self.news |= new;
        new
    }
}

fn one(l: &[u8]) -> Option<One> {
    let number = u32::from_str_radix(core::str::from_utf8(l.get(..8)?).ok()?, 16).ok()?;
    // (a file: its app by a letter; one to be put on the desktop says so, by
    // 4 more or a capital)
    let (card, file, sent) = match *l.get(9)? {
        c @ b'0'..=b'7' => ((c - b'0') % 4, 0, c >= b'4'),
        c @ b'a'..=b'z' => (2, c - b'a' + 1, false),
        c @ b'A'..=b'Z' => (2, c - b'A' + 1, true),
        _ => return None,
    };
    let title = l.get(11..)?.split(|&c| c == b'|').next()?;
    // (cut between letters)
    let mut n = title.len().min(40);
    while n > 0 && title.get(n).is_some_and(|c| c & 0xC0 == 0x80) {
        n -= 1;
    }
    let mut o = One {
        number: NonZeroU32::new(number)?,
        small: Kept::DUE,
        big: Kept::DUE,
        title: [0; 40],
        len: n as u8 | if card < 2 { One::GAME } else { 0 },
        file,
        flags: u8::from(sent),
    };
    o.title[..n].copy_from_slice(&title[..n]);
    Some(o)
}

/// The shell's icon at `side`: each pixel what lies under it, by its share,
/// a clear one's color counting for nothing (no dark edge round it).
fn sized(body: &[u8], side: u16, lent: bool, cx: &Ctx) -> Option<Pic> {
    let px = body.as_chunks::<4>().0;
    let pics = cx.pics.filter(|_| px.len() == FROM * FROM)?;
    let pic = if lent {
        pics.alloc_lent(side, side, false)?
    } else {
        pics.alloc(side, side)?
    };
    let side = usize::from(side);
    // (the source's pixels under place `i` of a side, each with its share)
    let under = |i: usize| {
        let (a, z) = (i * FROM, (i + 1) * FROM);
        (a / side..z.div_ceil(side)).map(move |s| (s, z.min((s + 1) * side) - a.max(s * side)))
    };
    let all = (FROM * FROM) as u32;
    pics.write(pic, |out| {
        for (i, o) in out.iter_mut().enumerate() {
            let mut s = [0u32; 4];
            for (y, h) in under(i / side) {
                for (x, w) in under(i % side) {
                    let [b, g, r, a] = px.get(y * FROM + x).map_or([0; 4], |p| p.map(u32::from));
                    let a = a * (w * h) as u32;
                    for (s, c) in s.iter_mut().zip([b * a, g * a, r * a, a]) {
                        *s += c;
                    }
                }
            }
            let c = |k: usize| (s[k] + s[3] / 2).checked_div(s[3]).unwrap_or(0);
            *o = ((s[3] + all / 2) / all) << 24 | c(2) << 16 | c(1) << 8 | c(0);
        }
    });
    Some(pic)
}

/// The shell told of `number`: `what` was done with it.
fn told(what: u8, number: u32) -> NetAsk {
    let mut b = [what; 9];
    hex(number, &mut b[1..]);
    NetAsk {
        what: b"CARDGAMESNEW",
        arg: Text::of(&b),
    }
}

fn hex(number: u32, out: &mut [u8]) {
    for (i, c) in out.iter_mut().enumerate().take(8) {
        let d = (number >> (28 - 4 * i) & 15) as u8;
        *c = if d < 10 { b'0' + d } else { b'a' - 10 + d };
    }
}

/// What Start calls the desktop's `id`: itself, or the card's own that
/// `own` says it is; `None` while it is on no card.
pub fn shown(own: &[u32], mine: &Mine, id: u8) -> Option<u8> {
    if id & crate::grid::OWN == 0 {
        return Some(id)
            .filter(|&id| usize::from(id) < crate::N_ITEMS || id & crate::grid::WIDGET != 0);
    }
    let number = own.get(usize::from(id & !crate::grid::OWN))?;
    Some(crate::MINE + mine.numbered(*number)?)
}
