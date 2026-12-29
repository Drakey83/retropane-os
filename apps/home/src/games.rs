//! The ring's Games card (R682, the pick A, with about ten games,
//! 2026-12-25): the game played last as a large picture with Play on it,
//! what a game will play with, four more, and every game behind one key,
//! last played first, found by a letter. Every game found on the cards looks
//! alike; one tapped starts, or a plain message says it can't yet (the pick
//! D, 2026-12-28).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's Games was a folder of
//! icons in the alphabet's order; a console's home screen keeps a tray of
//! covers in memory, and scales one up by drawing it again every frame.
//! Ours shows the game itself as it was left (its own last frame, small
//! enough to be read in a moment), the order is the player's own, and a
//! picked picture grows by the display's own scaler: the page it lands on
//! is drawn once, then moved ([`LayerOp::Show`]), so no frame of the
//! motion draws a picture again. The pictures are of the games on this
//! device's card; none is in the OS.

#[allow(clippy::wildcard_imports)]
use super::*;
use films::{cornered, lay16, wide};
use rp_app::{Field, LayerOp, Pic};

/// The most games listed.
pub const MAX: usize = 48;
/// The large picture: its place on the page and its size on the card.
const HERO: Rect = Rect::new(MARGIN, 4, WIDE, 280);
/// The rows of it asked for at a time, and its bytes.
pub const STRIP: u16 = 28;
const HERO_BYTES: usize = HERO.w as usize * HERO.h as usize * 2;
/// A game's picture among all of them.
const CELL: (u16, u16) = (144, 84);
const CELL_BYTES: usize = CELL.0 as usize * CELL.1 as usize * 2;
/// A picture file's bytes: the large one, then the small.
pub const FILE_BYTES: usize = HERO_BYTES + CELL_BYTES;
const ACROSS: u16 = 3;
const PITCH: (u16, u16) = (152, 112);
/// Where the first row of all games is, and under the Find field.
const GRID_AT: u16 = 2;
const FOUND_AT: u16 = 58;
/// The four before the last, at the foot.
const FOOT: Rect = Rect::new(MARGIN, 370, WIDE, 76);
const MINI: (u16, u16) = (78, 60);
/// Corners.
const ROUND: u16 = 8;
/// The words on the large picture, in both looks: it is dark under them.
const PALE: Argb = kit::keep(0xFFF0_F2F4);
const PALE_DIM: Argb = kit::keep(0xFFCE_D2D8);
/// A picture's place with none in it.
const DARK: Argb = kit::keep(0xFF10_1218);

/// A picture is drawn in three parts: its middle (two pixels a word) and
/// its two sides, whose round corners alone need an alpha.
const PARTS: [Rect; 3] = parts(HERO.w, HERO.h);
const SIDE: u16 = 8;

const fn parts(w: u16, h: u16) -> [Rect; 3] {
    [
        Rect::new(SIDE, 0, w - 2 * SIDE, h),
        Rect::new(0, 0, SIDE, h),
        Rect::new(w - SIDE, 0, SIDE, h),
    ]
}

/// How long a picture takes to grow into its place, ms.
const GROW_MS: u32 = 480;
/// Which games show up here.
const WHERE: &[u8] = b"Games on your SD or CF card show up here";
/// The page's record: the ports taken off it (a bit each), the names of the
/// games taken off ([`named`]), then the games added, by hand or as they
/// were found (R1236): how many are kept, and one's bytes: its number (4),
/// its card, its title's length, its title.
const RECORD: &[u8] = b"Games page";
const TAKEN: usize = 32;
const ADDED: usize = 44;
const TITLE: usize = 26;
const ONE: usize = 6 + TITLE;
const HEAD: usize = 4 + TAKEN * 4;
const RECORDED: usize = HEAD + ADDED * ONE;
const _: () = assert!(RECORDED <= rp_app::call::LARGE);
/// The picker's tiles as the user picked them (B, 2026-12-26): their size,
/// their pitch, where the first row is; and how many are held, a screenful
/// with a row above it and two below.
const TILE: (u16, u16) = (144, 118);
const TILES: (u16, u16) = (152, 126);
const TILES_AT: u16 = 60;
const HELD: usize = 24;
/// Numbers in a question.
const BATCH: usize = 6;
/// The programs' own icons kept: every one on the page, so none is read
/// again as a long list goes by.
const FACES: usize = 48;
const FACE: u16 = 48;
/// The message that a game can't start, and its key.
const SAYS: Rect = Rect::new(40, 236, 400, 168);
pub(super) const SAYS_OK: Rect = Rect::new(160, 342, 160, 46);
/// The way there, of 256, in sixteenths of that time: a spring with no
/// bounce, as the mock-up moves.
const WAY: [u16; 17] = [
    0, 18, 56, 97, 134, 164, 189, 207, 221, 231, 239, 244, 248, 250, 252, 253, 256,
];

/// What the page shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scene {
    /// The game played last, large.
    Left,
    /// Every game.
    All,
    /// ... and the field to find one in.
    Find,
    /// The programs on the cards, to add one of.
    Pick,
    /// ... and the field to find one in.
    PickFind,
}

/// A program on a card, as the OS lists it: its number there, its card
/// (0 the SD card, 1 the CF card), its title.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Prog {
    pub(super) number: u32,
    card: u8,
    title: Text<TITLE>,
}

/// One the user added, and whether its card is in.
#[derive(Clone, Copy)]
struct Added {
    p: Prog,
    here: bool,
}

/// What the picker's tiles were asked for: from which, which card, what is
/// typed.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Window {
    from: u16,
    tab: u8,
    typed: Text<16>,
}

/// A question on its way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// The programs of this window.
    Programs(Window),
    /// Which of the added ones from the `n`th on are on a card.
    On(u8),
    /// The games among the programs, from the `n`th on.
    News(u16),
    /// A program's own icon.
    Face(u32),
}

/// A page growing out of a small picture, or shrinking into it.
#[derive(Clone, Copy)]
struct Grow {
    /// The small picture's place on the screen.
    cell: Rect,
    /// Out of it (else into it).
    out: bool,
    /// Its frames so far (the first two take the page), and since when it
    /// moves.
    k: u8,
    at: u32,
}

/// The large one as it is read.
struct Large {
    game: u8,
    pics: [Option<Pic>; PARTS.len()],
    rows: u16,
}

/// The Games card.
pub struct Shelf {
    /// The games, by their numbers ([`rp_app::system::GAMES`]).
    names: &'static [&'static str],
    /// Their numbers, last played first; when each was (minutes, 0 never).
    pub(super) order: [u8; MAX],
    played: [u32; MAX],
    read: bool,
    /// The games whose folders are on the card (bit each), and how many.
    here: u32,
    n: u8,
    /// The games whose picture is the last frame of the game as it was
    /// left (bit each; the OS sends a byte more with those).
    left: u32,
    /// The ports whose folder is on the CF card alone (bit each).
    on_cf: u32,
    /// The ports the user took off the page.
    off: u32,
    /// The menu's: the game it is of, and that the pen that held it is
    /// still down.
    menu_of: u8,
    holding: bool,
    /// A game held since when, for its menu.
    pub(super) held_at: Option<(u8, u32)>,
    /// The cards were just looked through again.
    fresh: bool,
    /// The cards are to be asked for; they are still being looked through;
    /// the added ones are to be asked for from this one on.
    look: bool,
    more: bool,
    check: Option<u8>,
    /// The games found are to be asked for, from this one on.
    seek: Option<u16>,
    /// Those the user took off, the last first: not put on again by themselves.
    taken: [u32; TAKEN],
    way: Option<Asked>,
    added: [Option<Added>; ADDED],
    /// Where the picker was opened from: Back goes there.
    back: Scene,
    /// The picker: its card's key (0 all), what its tiles are of, those
    /// held, and how many there are.
    pub(super) tab: u8,
    held: Option<Window>,
    progs: [Option<Prog>; HELD],
    total: u16,
    /// The programs' icons, the last used first (`None`: it has none).
    faces: [Option<(u32, Option<Pic>)>; FACES],
    /// The game a message is up about: it can't start.
    says: Option<u8>,
    /// The pen went down while it was.
    says_down: bool,
    /// The menu is one the D-pad asked for among all the games: it has the
    /// field to find one in too.
    pub(super) by_keys: bool,
    pub scene: Scene,
    pub typed: Text<16>,
    grow: Option<Grow>,
    large: Option<Large>,
    /// The games with no picture on the card (bit each).
    bare: u32,
    /// What is on its way: a game, and the large picture's row.
    asked: Option<(u8, u16)>,
}

/// "Quake III" has "q" and "iii": a word of it begins with what is typed.
fn found(n: &[u8], typed: &[u8]) -> bool {
    (0..n.len())
        .filter(|&i| i == 0 || n[i - 1] == b' ' || n[i - 1] == b'-')
        .any(|i| {
            n.get(i..i + typed.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(typed))
        })
}

/// A game's name as one taken off is known by: letters of either case
/// alike, never 0.
fn named(title: &[u8]) -> u32 {
    title.iter().fold(0x811c_9dc5u32, |h, b| {
        (h ^ u32::from(b.to_ascii_lowercase())).wrapping_mul(0x0100_0193)
    }) | 1
}

/// When a game was played, `days` ago.
fn when(played: u32, today: i32) -> Text<24> {
    let day = (played / 1440) as i32;
    Text::of(match today - day {
        _ if played == 0 => b"Not played yet",
        ..=0 => b"Played today",
        1 => b"Played yesterday",
        2..=6 => {
            let mut b = [0u8; 24];
            let name = WEEKDAYS[usize::from(rp_pim::date::weekday(day))];
            let n = join(&mut b, &[b"Played ", name]);
            return Text::of(&b[..n]);
        }
        7..=13 => b"Played last week",
        14..=59 => b"Played last month",
        _ => b"Played a while ago",
    })
}

impl Shelf {
    pub const NEW: Self = Self {
        names: &rp_app::system::GAMES,
        order: [0; MAX],
        played: [0; MAX],
        read: false,
        // (until the card has answered, a moment on: as if all were there)
        here: u32::MAX,
        n: 0,
        left: 0,
        on_cf: 0,
        off: 0,
        menu_of: 0,
        holding: false,
        held_at: None,
        fresh: false,
        look: true,
        more: false,
        check: Some(0),
        seek: None,
        taken: [0; TAKEN],
        way: None,
        added: [None; ADDED],
        back: Scene::Left,
        tab: 0,
        held: None,
        progs: [None; HELD],
        total: 0,
        faces: [None; FACES],
        says: None,
        says_down: false,
        by_keys: false,
        scene: Scene::Left,
        typed: Text::EMPTY,
        grow: None,
        large: None,
        bare: 0,
        asked: None,
    };

    /// How many games there are.
    pub(super) fn count(&self) -> usize {
        usize::from(self.n)
    }

    /// Other games than the OS's own (the previews and the tests: ten).
    pub fn with(&mut self, names: &'static [&'static str], played: &[u32]) {
        self.names = names;
        self.look = false;
        self.played[..played.len()].copy_from_slice(played);
        self.sort();
        self.read = true;
    }

    /// When the game at place `k` was last played.
    fn last(&self, k: usize) -> u32 {
        self.played[usize::from(self.order[k])]
    }

    #[optimize(size)]
    fn sort(&mut self) {
        let ports = self.names.len().min(MAX);
        let mut n = 0;
        for g in (0..ports).filter(|&g| self.here & !self.off & 1 << g != 0) {
            self.order[n] = g as u8;
            n += 1;
        }
        for (k, a) in self.added.iter().enumerate() {
            if ports + k < MAX && a.is_some_and(|a| a.here) {
                self.order[n] = (ports + k) as u8;
                n += 1;
            }
        }
        self.n = n as u8;
        // the last played first, else as they stand: each put into its place
        // (the library's sort is 7 KB of the app for these two dozen)
        for i in 1..n {
            let mut k = i;
            while k > 0 && self.last(k) > self.last(k - 1) {
                self.order.swap(k, k - 1);
                k -= 1;
            }
        }
    }

    /// Game `g` if the user added it: a Windows Mobile program, not a port.
    fn by_hand(&self, g: u8) -> Option<&Added> {
        let k = usize::from(g).checked_sub(self.names.len())?;
        self.added.get(k)?.as_ref()
    }

    /// Game `g`'s name.
    pub(super) fn name(&self, g: u8) -> &[u8] {
        match self.names.get(usize::from(g)) {
            Some(n) => n.as_bytes(),
            None => self.by_hand(g).map_or(b"", |a| a.p.title.get()),
        }
    }

    /// Whether game `g` has no picture on the card: a program never has.
    fn no_picture(&self, g: u8) -> bool {
        usize::from(g) >= self.names.len() || self.bare & 1 << g != 0
    }

    /// Why game `g` can't start now, if it can't: the words after its name,
    /// and what to do about it. Asked only as it is tapped, so a game that
    /// can run one day starts with no change to the page.
    fn cannot(&self, g: u8) -> Option<(&'static [u8], &'static [u8])> {
        if self.by_hand(g).is_some() {
            Some((b" can't start on RetroPane yet.", b""))
        } else if usize::from(g) < self.names.len() && self.on_cf & 1 << g != 0 {
            Some((
                b" can't start from the CF card yet.",
                b"Put it on the SD card to play it.",
            ))
        } else {
            None
        }
    }

    /// The game the large picture is of: the last one that really started
    /// and still can.
    pub fn hero(&self) -> Option<u8> {
        let started = |&g: &u8| self.played[usize::from(g)] != 0 && self.cannot(g).is_none();
        self.order[..self.count()].iter().copied().find(started)
    }

    /// The four at the foot: the next ones, or the one game there is.
    fn four(&self) -> [Option<u8>; 4] {
        let hero = self.hero().filter(|_| self.count() > 1);
        let mut rest = self.order[..self.count()]
            .iter()
            .copied()
            .filter(|&g| Some(g) != hero);
        [(); 4].map(|()| rest.next())
    }

    /// Whether the message is up: every touch and key is its own.
    pub(super) const fn says(&self) -> bool {
        self.says.is_some()
    }

    pub(super) fn said(&mut self) {
        self.says = None;
        self.says_down = false;
    }

    /// The cards may hold something else now (one left, or came back).
    pub const fn cards_moved(&mut self) {
        self.look = true;
        // (what the message is of may be gone with it)
        self.says = None;
        self.says_down = false;
    }

    /// One the user added (the previews).
    pub fn with_added(&mut self, number: u32, card: u8, title: &[u8]) {
        if let Some(a) = self.added.iter_mut().find(|a| a.is_none()) {
            let title = Text::of(title);
            let p = Prog {
                number,
                card,
                title,
            };
            *a = Some(Added { p, here: true });
        }
    }

    /// The games the user added, as kept.
    #[optimize(size)]
    fn load_added(&mut self, cx: &Ctx) {
        let mut b = [0u8; RECORDED];
        if !rp_app::menu::load(cx, RECORD, &mut b) {
            return;
        }
        let (head, b) = b.split_at(HEAD);
        let mut words = head
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b));
        self.off = words.next().unwrap_or(0);
        for (t, w) in self.taken.iter_mut().zip(words) {
            *t = w;
        }
        for (a, b) in self.added.iter_mut().zip(b.as_chunks::<ONE>().0) {
            let n = usize::from(b[5]).min(TITLE);
            let here = a.is_none_or(|a| a.here);
            *a = (n > 0).then(|| Added {
                p: Prog {
                    number: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                    card: b[4],
                    title: Text::of(&b[6..6 + n]),
                },
                here,
            });
        }
    }

    #[optimize(size)]
    fn keep_added(&self, cx: &Ctx) {
        let mut all = [0u8; RECORDED];
        let (head, b) = all.split_at_mut(HEAD);
        let words = core::iter::once(&self.off).chain(&self.taken);
        for (to, w) in head.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *to = w.to_le_bytes();
        }
        for (a, b) in self.added.iter().zip(b.as_chunks_mut::<ONE>().0) {
            let Some(Added { p, .. }) = a else { continue };
            let t = p.title.get();
            b[..4].copy_from_slice(&p.number.to_le_bytes());
            b[4] = p.card;
            b[5] = t.len() as u8;
            b[6..6 + t.len()].copy_from_slice(t);
        }
        rp_app::menu::save(cx, RECORD, &all);
    }

    /// Whether program `number` is one the user added: its place.
    fn added_at(&self, number: u32) -> Option<usize> {
        self.added
            .iter()
            .position(|a| a.is_some_and(|a| a.p.number == number))
    }

    /// The `at`th program of those shown, while its tile is held.
    pub(super) fn prog(&self, at: u16) -> Option<Prog> {
        let k = at.checked_sub(self.held?.from)?;
        self.progs.get(usize::from(k)).copied().flatten()
    }

    /// Which port has number `number` in the OS's list.
    fn port(&self, number: u32) -> Option<usize> {
        let g = usize::try_from(number.checked_sub(1)?).ok()?;
        (g < self.names.len()).then_some(g)
    }

    /// Program `p` tapped: it goes on the page.
    pub(super) fn add(&mut self, p: Prog, cx: &Ctx) {
        if let Some(g) = self.port(p.number) {
            self.off &= !(1 << g);
        } else if self.added_at(p.number).is_none() {
            if !self.put_on(p) {
                return;
            }
            let name = named(p.title.get());
            for t in self.taken.iter_mut().filter(|t| **t == name) {
                *t = 0;
            }
        }
        self.changed(cx);
    }

    #[cfg(test)]
    pub(super) fn a_prog(number: u32, card: u8, title: &[u8]) -> Prog {
        let title = Text::of(title);
        Prog {
            number,
            card,
            title,
        }
    }

    /// `p` in a free place; `false`: none.
    fn put_on(&mut self, p: Prog) -> bool {
        let room = MAX.saturating_sub(self.names.len()).min(ADDED);
        let free = self.added[..room].iter_mut().find(|a| a.is_none());
        free.map(|a| *a = Some(Added { p, here: true })).is_some()
    }

    /// A game found on a card put on the page by itself (R1236), but for
    /// one there already (by its number, or another copy by its name, a
    /// port's among them) and one the user took off. Whether it was.
    fn found_one(&mut self, p: Prog) -> bool {
        let name = named(p.title.get());
        let there = |a: &Added| a.p.number == p.number || named(a.p.title.get()) == name;
        !self.taken.contains(&name)
            && !self.added.iter().flatten().any(there)
            && !self.names.iter().any(|n| named(n.as_bytes()) == name)
            && self.put_on(p)
    }

    /// Game `g` taken off the page; its files stay as they are, and "Add a
    /// game" has it again.
    pub(super) fn take_off(&mut self, g: u8, cx: &Ctx) {
        if let Some(k) = usize::from(g).checked_sub(self.names.len()) {
            if let Some(a) = self.added.get(k).copied().flatten() {
                self.taken.rotate_right(1);
                self.taken[0] = named(a.p.title.get());
            }
            if k < ADDED {
                // (those after it close up: a game's place is its number)
                self.added.copy_within(k + 1.., k);
                self.added[ADDED - 1] = None;
            }
        } else {
            self.off |= 1 << g;
        }
        self.changed(cx);
    }

    /// The games on the page are others: kept, and the OS told.
    #[optimize(size)]
    fn changed(&mut self, cx: &Ctx) {
        self.keep_added(cx);
        self.sort();
        self.check = Some(0);
        self.held = None;
    }

    /// The numbers of the games on the page as the OS names them, the ports
    /// first; how many, and how many of them ports.
    fn numbers(&self, out: &mut [u32; MAX + ADDED]) -> (usize, usize) {
        let mut n = 0;
        for g in 0..self.names.len().min(MAX) {
            if self.off & 1 << g == 0 {
                out[n] = g as u32 + 1;
                n += 1;
            }
        }
        let ports = n;
        for a in self.added.iter().flatten() {
            out[n] = a.p.number;
            n += 1;
        }
        (n, ports)
    }

    /// What the picker's tiles are to be of, the page scrolled `down`: a
    /// row above the first in view, in threes.
    fn window(&self, down: i32) -> Window {
        let rows = (down - i32::from(TILES_AT)).max(0) / i32::from(TILES.1);
        Window {
            from: (rows as u16).saturating_sub(1) * ACROSS,
            tab: self.tab,
            typed: match self.scene {
                Scene::PickFind => self.typed,
                _ => Text::EMPTY,
            },
        }
    }

    /// The tiles held are not those wanted: another card or another word,
    /// or the ones in view are not all among them.
    fn stale(&self, want: Window) -> bool {
        self.held.is_none_or(|h| {
            (h.tab, h.typed) != (want.tab, want.typed)
                || want.from < h.from
                || want.from + 18 > h.from + HELD as u16 && h.from + (HELD as u16) < self.total
        })
    }

    /// The next question of the cards, the page scrolled `down`.
    #[optimize(size)]
    pub fn ask_cards(&mut self, down: i32) -> Option<NetAsk> {
        if self.way.is_some() || self.asked.is_some() || self.moves() || !self.read {
            return None;
        }
        let picks = matches!(self.scene, Scene::Pick | Scene::PickFind);
        let want = self.window(down);
        let mut b = [0u8; 64];
        let (mut d, mut e) = ([0u8; 20], [0u8; 4]);
        let (way, what, k): (_, &'static [u8], _) = if let Some(from) = self.check {
            let mut on = [0u32; MAX + ADDED];
            let (count, _) = self.numbers(&mut on);
            let mut n = usize::from(from == 0);
            b[0] = b'=';
            for &number in on[..count].iter().skip(usize::from(from)).take(BATCH) {
                b[n..n + 8].copy_from_slice(&hex(number));
                b[n + 8] = b' ';
                n += 9;
            }
            (Asked::On(from), b"CARDGAMESON", n)
        } else if self.look || self.more || picks && self.stale(want) {
            self.fresh |= self.look;
            self.look = false;
            let k = join(
                &mut b,
                &[
                    digits(u64::from(want.from), &mut d),
                    b" ",
                    num(usize::from(want.tab), &mut e),
                    b" ",
                    want.typed.get(),
                ],
            );
            (Asked::Programs(want), b"CARDGAMES", k)
        } else if let Some(from) = self.seek {
            let k = join(&mut b, &[digits(from.into(), &mut d)]);
            (Asked::News(from), b"CARDGAMESNEW", k)
        } else {
            let number = self.faceless(picks, down)?;
            b[..8].copy_from_slice(&hex(number));
            (Asked::Face(number), b"CARDGAMEICON", 8)
        };
        self.way = Some(way);
        Some(NetAsk {
            what,
            arg: Text::of(&b[..k]),
        })
    }

    /// A program whose icon has not been asked for: those in view first,
    /// then the rest of the page's.
    fn faceless(&self, picks: bool, down: i32) -> Option<u32> {
        let known = |n: &u32| !self.faces.iter().flatten().any(|f| f.0 == *n);
        if picks {
            self.progs
                .iter()
                .flatten()
                .map(|p| p.number)
                .filter(|&n| self.port(n).is_none())
                .find(known)
        } else {
            let first = match self.scene {
                Scene::Left => 0,
                _ => (down.max(0) / i32::from(PITCH.1)) as usize * usize::from(ACROSS),
            };
            self.shown()
                .skip(first)
                .chain(self.shown().take(first))
                .filter_map(|g| Some(self.by_hand(g)?.p.number))
                .find(known)
        }
    }

    /// Its answer.
    fn cards_said(&mut self, way: Asked, ok: bool, body: &[u8], cx: &Ctx) -> bool {
        match way {
            Asked::Programs(w) => {
                let mut lines = body.split(|&c| c == b'\n').filter(|l| ok && !l.is_empty());
                let mut head = lines.next().unwrap_or(b"").split(|&c| c == b' ');
                let mut number = || {
                    let w = head.next()?;
                    core::str::from_utf8(w).ok()?.parse::<u16>().ok()
                };
                let was = (self.more, self.total, self.here, self.on_cf, self.progs);
                self.more = number().unwrap_or(0) == 1;
                self.total = number().unwrap_or(0);
                // (while they are looked through what was there stays)
                let (mut here, mut on_cf) = (0, 0);
                for g in 0..rp_app::system::GAMES.len() {
                    let on = number().unwrap_or(0);
                    here |= u32::from(on != 0) << g;
                    on_cf |= u32::from(on == 2) << g;
                }
                if self.names.len() == rp_app::system::GAMES.len() && !(self.more && here == 0) {
                    (self.here, self.on_cf) = (here, on_cf);
                }
                self.progs = [None; HELD];
                for (p, l) in self.progs.iter_mut().zip(lines) {
                    *p = prog(l);
                }
                self.held = Some(w);
                if !self.more && core::mem::take(&mut self.fresh) {
                    (self.check, self.seek) = (Some(0), Some(0));
                }
                self.sort();
                was != (self.more, self.total, self.here, self.on_cf, self.progs)
            }
            Asked::On(from) => {
                let mut on = [0u32; MAX + ADDED];
                let (count, ports) = self.numbers(&mut on);
                let from = usize::from(from);
                for (at, says) in (from..count).zip(body.iter().take(BATCH)) {
                    // ("2": the cards are still being looked through)
                    if let Some(k) = at.checked_sub(ports)
                        && let Some(a) = self.added.iter_mut().flatten().nth(k)
                        && ok
                        && *says != b'2'
                    {
                        a.here = *says == b'1';
                    }
                }
                self.check = (from + BATCH < count).then_some((from + BATCH) as u8);
                self.sort();
                true
            }
            Asked::News(from) => {
                let mut lines = body.split(|&c| c == b'\n').filter(|l| ok && !l.is_empty());
                let head = lines.next().unwrap_or(b"");
                if head == b"1" {
                    return false;
                }
                let total = head.strip_prefix(b"0 ");
                let total = total.and_then(|w| core::str::from_utf8(w).ok()?.parse().ok());
                let (mut next, mut more) = (from, false);
                for l in lines {
                    next += 1;
                    more |= prog(l).is_some_and(|p| self.found_one(p));
                }
                self.seek = (next > from && next < total.unwrap_or(0)).then_some(next);
                if more {
                    self.changed(cx);
                }
                more
            }
            Asked::Face(number) => {
                let px = body.as_chunks::<4>().0;
                let side = usize::from(FACE);
                let made = cx
                    .pics
                    .filter(|_| ok && px.len() == side * side)
                    .and_then(|pics| {
                        self.drop_face(cx);
                        let p = pics.alloc(FACE, FACE)?;
                        pics.write(p, |out| {
                            for (o, p) in out.iter_mut().zip(px) {
                                *o = u32::from_le_bytes(*p);
                            }
                        });
                        Some(p)
                    });
                if self.faces[FACES - 1].is_some() {
                    self.drop_face(cx);
                }
                self.faces.rotate_right(1);
                self.faces[0] = Some((number, made));
                true
            }
        }
    }

    /// The icon asked for longest ago given back, if every place is taken.
    fn drop_face(&mut self, cx: &Ctx) {
        if self.faces.iter().all(Option::is_some)
            && let Some((_, Some(p))) = self.faces[FACES - 1].take()
            && let Some(pics) = cx.pics
        {
            pics.free(p);
        }
    }

    /// Game `g` played at `when` (the previews, the tests).
    pub(super) fn played_at(&mut self, g: u8, when: u32) {
        self.played[usize::from(g)] = when;
    }

    #[cfg(test)]
    pub(super) fn forget_faces(&mut self, cx: &Ctx) {
        for (_, p) in self.faces.iter_mut().filter_map(Option::take) {
            if let (Some(p), Some(pics)) = (p, cx.pics) {
                pics.free(p);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn pictures(&self) -> usize {
        self.faces
            .iter()
            .flatten()
            .filter(|f| f.1.is_some())
            .count()
    }

    /// The page come to: read again (a game may have been played since).
    pub fn come(&mut self) {
        self.read = false;
        self.scene = Scene::Left;
        self.typed = Text::EMPTY;
        self.grow = None;
        self.look = true;
        self.check = Some(0);
        self.held_at = None;
        self.says = None;
        self.by_keys = false;
    }

    /// Game `g`'s pictures dropped: played since, it was left elsewhere.
    fn forget(&mut self, g: u8, cx: &Ctx) {
        self.bare &= !(1 << g);
        let free = |p: Pic| {
            if let Some(pics) = cx.pics {
                pics.free(p);
            }
        };
        if self.large.as_ref().is_some_and(|l| l.game == g)
            && let Some(l) = self.large.take()
        {
            l.pics.into_iter().flatten().for_each(free);
        }
    }

    fn keep_read(&mut self, cx: &Ctx) {
        if core::mem::replace(&mut self.read, true) {
            return;
        }
        self.load_added(cx);
        let mut b = [0u8; MAX * 4];
        if rp_app::menu::load(cx, rp_app::system::GAMES_PLAYED, &mut b) {
            for (g, b) in (0u8..).zip(b.as_chunks::<4>().0) {
                let now = u32::from_le_bytes(*b);
                if core::mem::replace(&mut self.played[usize::from(g)], now) != now {
                    self.forget(g, cx);
                }
            }
        }
        self.sort();
    }

    /// The games shown among all of them, in their order.
    fn shown(&self) -> impl Iterator<Item = u8> + '_ {
        let typed = match self.scene {
            Scene::Find => self.typed.get(),
            _ => b"",
        };
        self.order[..self.count()]
            .iter()
            .copied()
            .filter(move |&g| found(self.name(g), typed))
    }

    /// The game whose large picture is up, else the first there is.
    pub fn first(&self) -> u8 {
        self.hero().unwrap_or(self.order[0])
    }

    /// The line under the page's name.
    pub fn line(&self, today: i32) -> Text<48> {
        let mut b = [0u8; 48];
        let mut d = [0u8; 4];
        let n = self.count();
        let k = match self.scene {
            Scene::Pick | Scene::PickFind => {
                let mut e = [0u8; 20];
                join(
                    &mut b,
                    &[
                        digits(u64::from(self.total), &mut e),
                        match self.tab {
                            0 => b" to add from the SD card and the CF card",
                            1 => b" to add from the SD card",
                            2 => b" to add from the CF card",
                            _ => b" to add from internal storage",
                        },
                    ],
                )
            }
            _ if n == 0 => join(&mut b, &[b"None on your cards yet"]),
            Scene::Left if self.hero().is_none() => {
                let what: &[u8] = if n == 1 {
                    b" game on your cards"
                } else {
                    b" games on your cards"
                };
                join(&mut b, &[num(n, &mut d), what])
            }
            Scene::Left => {
                let g = usize::from(self.first());
                let words = when(self.played[g], today);
                let mut low = [0u8; 24];
                let len = words.get().len();
                low[..len].copy_from_slice(words.get());
                low[0] = low[0].to_ascii_lowercase();
                join(&mut b, &[self.name(g as u8), b", ", &low[..len]])
            }
            _ => join(
                &mut b,
                &[num(n, &mut d), b" on your cards, last played first"],
            ),
        };
        Text::of(&b[..k])
    }

    pub const fn waits(&self) -> bool {
        self.asked.is_some() || self.way.is_some()
    }

    pub const fn moves(&self) -> bool {
        self.grow.is_some()
    }

    /// Whether it must hear of every tick: it moves, or the cards are still
    /// being looked through.
    pub const fn quick(&self) -> bool {
        self.moves() || self.more || self.seek.is_some()
    }

    /// Where the first row is.
    fn top(&self) -> u16 {
        if matches!(self.scene, Scene::Find) {
            FOUND_AT
        } else {
            GRID_AT
        }
    }

    /// The large picture's next strip, asked for.
    #[optimize(size)]
    pub fn ask(&mut self) -> Option<NetAsk> {
        if self.waits() || self.moves() || !self.read {
            return None;
        }
        let g = self.hero().filter(|_| self.scene == Scene::Left)?;
        let y = match &self.large {
            Some(l) if l.game == g => l.rows,
            _ => 0,
        };
        if self.no_picture(g) || y >= HERO.h {
            return None;
        }
        self.asked = Some((g, y));
        let from = usize::from(y) * usize::from(HERO.w) * 2;
        let len = usize::from(HERO.w) * usize::from(STRIP) * 2;
        let mut b = [0u8; 40];
        let (mut d, mut e, mut h) = ([0u8; 4], [0u8; 20], [0u8; 20]);
        let k = join(
            &mut b,
            &[
                num(usize::from(g), &mut d),
                b" ",
                digits(from as u64, &mut e),
                b" ",
                digits(len as u64, &mut h),
            ],
        );
        Some(NetAsk {
            what: b"CARDGAMEPIC",
            arg: Text::of(&b[..k]),
        })
    }

    /// Its answer. Whether the page changed.
    #[inline(never)]
    #[optimize(size)]
    pub fn answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> bool {
        if let Some(way) = self.way.take() {
            return self.cards_said(way, ok, body, cx);
        }
        let Some((g, y)) = self.asked.take() else {
            return false;
        };
        let took = ok && self.strip(g, y, body, cx);
        if !took {
            self.bare |= 1 << g;
        } else if body.len() % 2 == 1 {
            self.left |= 1 << g;
        } else {
            self.left &= !(1 << g);
        }
        true
    }

    fn strip(&mut self, g: u8, y: u16, body: &[u8], cx: &Ctx) -> bool {
        let Some(pics) = cx.pics else { return false };
        let rows = y..(y + STRIP).min(HERO.h);
        let wide_px = usize::from(HERO.w);
        let px = body.as_chunks::<2>().0;
        if px.len() < rows.len() * wide_px {
            return false;
        }
        if y == 0 || self.large.as_ref().is_none_or(|l| l.game != g) {
            let old = self.large.take().map_or([None; PARTS.len()], |l| l.pics);
            for p in old.into_iter().flatten() {
                pics.free(p);
            }
            let mut made = [None; PARTS.len()];
            for (k, r) in PARTS.iter().enumerate() {
                made[k] = pics.alloc(if k == 0 { r.w / 2 } else { r.w }, r.h);
            }
            self.large = Some(Large {
                game: g,
                pics: made,
                rows: 0,
            });
        }
        let Some(l) = &mut self.large else {
            return false;
        };
        let first = rows.start;
        let mut at = |x: u16, y: u16| {
            let i = usize::from(y - first) * wide_px + usize::from(x);
            let c = lit(wide(u16::from_le_bytes(px[i])), (x, y), (HERO.w, HERO.h));
            // dark under its words, at the top and over the foot
            let shade = match y {
                0..40 => (40 - y) * 150 / 40,
                160.. => ((y - 160) * 215 / 66).min(215),
                _ => 0,
            };
            kit::mix(c, 0xFF06_070A, shade as u8) | 0xFF00_0000
        };
        let mut all = true;
        for (k, (r, p)) in PARTS.iter().zip(&l.pics).enumerate() {
            let Some(p) = *p else {
                all = false;
                continue;
            };
            if r.y >= rows.end || r.bottom() <= rows.start {
                continue;
            }
            all &= if k == 0 {
                lay16(pics, p, *r, rows.clone(), &mut at)
            } else {
                pics.write(p, |out| {
                    for (i, o) in out.iter_mut().enumerate().take(usize::from(r.w * r.h)) {
                        let (x, y) = (r.x + i as u16 % r.w, r.y + i as u16 / r.w);
                        if rows.contains(&y) {
                            *o = cornered(at(x, y), (x, y), (HERO.w, HERO.h), ROUND);
                        }
                    }
                })
            };
        }
        l.rows = rows.end;
        all
    }

    /// Pictures another program took while the page was away: read again.
    pub fn heal(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        let gone = |p: &Pic| !films::there(pics, *p);
        let large = self
            .large
            .as_ref()
            .is_some_and(|l| l.pics.iter().flatten().any(gone));
        if large && let Some(l) = self.large.take() {
            l.pics
                .into_iter()
                .flatten()
                .filter(|p| !gone(p))
                .for_each(|p| pics.free(p));
        }
        for f in &mut self.faces {
            if f.is_some_and(|f| f.1.is_some_and(|p| gone(&p))) {
                *f = None;
            }
        }
    }

    /// The motion's next step at `ms`; whether it still moves.
    pub fn tick(&mut self, ms: u32) -> bool {
        let Some(g) = &mut self.grow else {
            return false;
        };
        match g.k {
            0 | 1 => {
                g.k += 1;
                g.at = ms;
            }
            2 if ms.wrapping_sub(g.at) >= GROW_MS => g.k = 3,
            2 => {}
            _ => self.grow = None,
        }
        self.grow.is_some()
    }
}

/// A picture's pixel under the card's glass, as the user picked it: the
/// shine down its left, slanted, and a thin rim.
fn lit(c: Argb, (x, y): (u16, u16), (w, h): (u16, u16)) -> Argb {
    let (ax, ay) = (u32::from(x), u32::from(y));
    let edge = u32::from(w) * (635 - 328 * ay / u32::from(h)) / 1024;
    let c = if ax < edge {
        kit::mix(c, 0xFFFF_FFFF, 20)
    } else {
        c
    };
    rim(c, (x, y), (w, h))
}

/// ... and the rim alone.
fn rim(c: Argb, (x, y): (u16, u16), (w, h): (u16, u16)) -> Argb {
    if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
        kit::mix(c, 0xFFE1_E6EC, 190)
    } else {
        c
    }
}

/// A number as the OS names a program: eight hex digits.
fn hex(n: u32) -> [u8; 8] {
    core::array::from_fn(|k| b"0123456789abcdef"[(n >> (28 - 4 * k) & 15) as usize])
}

/// A line of the OS's list: "number card title|file".
fn prog(l: &[u8]) -> Option<Prog> {
    let number = u32::from_str_radix(core::str::from_utf8(l.get(..8)?).ok()?, 16).ok()?;
    let card = l.get(9)?.checked_sub(b'0')?;
    let title = l.get(11..)?.split(|&c| c == b'|').next()?;
    // (cut between letters)
    let mut n = title.len().min(TITLE);
    while n > 0 && title.get(n).is_some_and(|c| c & 0xC0 == 0x80) {
        n -= 1;
    }
    Some(Prog {
        number,
        card,
        title: Text::of(&title[..n]),
    })
}

/// How far along a motion of [`GROW_MS`] is, of 256, `ms` into it.
fn way(ms: u32) -> u16 {
    let t = ms.min(GROW_MS) * 256 / GROW_MS;
    let (i, part) = ((t / 16) as usize, (t % 16) as u16);
    let to = WAY[(i + 1).min(16)];
    WAY[i] + (to - WAY[i]) * part / 16
}

/// The `k`th game's place among those shown, the first row at `top`.
const fn place(k: u16, top: u16) -> Rect {
    Rect::new(
        MARGIN + k % ACROSS * PITCH.0,
        top + k / ACROSS * PITCH.1,
        CELL.0,
        CELL.1,
    )
}

/// `a` to `b`, `e` of 256 of the way.
fn between(a: u16, b: u16, e: u16) -> u16 {
    let (a, b, e) = (i32::from(a), i32::from(b), i32::from(e));
    (a + (b - a) * e / 256) as u16
}

impl Pages {
    /// The page's window: to the dots under the game played last, to the
    /// softkeys while every game is shown (the four rows whole).
    pub(super) fn games_view(&self) -> Rect {
        let h = if self.games_deep() { 480 } else { 448 };
        Rect::new(VIEW.x, VIEW.y, VIEW.w, h)
    }

    /// The Games page as it is now. Its height.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn games(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        self.shelf.keep_read(cx);
        match self.shelf.scene {
            Scene::Left => self.left_off(f, cx),
            Scene::All | Scene::Find => self.all_games(f, cx, top),
            Scene::Pick | Scene::PickFind => self.picker(f, cx, top),
        }
    }

    /// The page's motion, over it as drawn: out of the picked picture, or
    /// into it.
    pub(super) fn games_motion(&self, f: &mut Frame, ms: u32) {
        let Some(g) = self.shelf.grow else { return };
        let page = rp_app::CONTENT;
        let op = match g.k {
            k @ (0 | 1) => LayerOp::Capture { part: k, of: 2 },
            2 => {
                let e = way(ms.wrapping_sub(g.at));
                let e = if g.out { e } else { 256 - e };
                // The whole page, placed so its large picture lies on the
                // small one at the start and on itself at the end.
                let hero = Rect::new(HERO.x, VIEW.y + HERO.y, HERO.w, HERO.h);
                let small =
                    |v: u16| (u32::from(v) * u32::from(g.cell.w) / u32::from(hero.w)) as u16;
                let from = Rect::new(
                    (g.cell.x + g.cell.w / 2).saturating_sub(small(hero.x + hero.w / 2 - page.x)),
                    (g.cell.y + g.cell.h / 2).saturating_sub(small(hero.y + hero.h / 2 - page.y)),
                    small(page.w),
                    small(page.h),
                );
                LayerOp::Show {
                    card: Rect::new(
                        between(from.x, page.x, e),
                        between(from.y, page.y, e),
                        between(from.w, page.w, e),
                        between(from.h, page.h, e),
                    ),
                    from: page,
                    arriving_in_card: g.out,
                    band: 0,
                }
            }
            _ => LayerOp::Land,
        };
        f.push(Cmd::Layers { op });
    }

    /// The game played last, what a game plays with, the ones before it.
    #[optimize(size)]
    fn left_off(&mut self, f: &mut Frame, cx: &Ctx) -> u16 {
        let n = self.shelf.count();
        let Some(&g) = self.shelf.order[..n].first() else {
            // (no picture to show: the page's own glass)
            self.s.panel(f, cx, HERO);
            if let Some(s) = self.s.screen(HERO).filter(|s| s.h == HERO.h) {
                kit::centred(f, s, s.y + 132, cx.fonts.title, TEXT, b"No games yet");
                kit::centred(f, s, s.y + 166, cx.fonts.ui, TEXT, WHERE);
            }
            self.ready_keys(f, cx);
            self.s.panel(f, cx, FOOT);
            self.foot_line(f, FOOT.x + 14, cx, b"Add one yourself");
            self.foot_key(f, cx, 0);
            return FOOT.bottom();
        };
        let g = self.shelf.hero().unwrap_or(g);
        if self.shelf.hero().is_some() {
            self.last_played(f, cx, g);
        } else {
            self.s.panel(f, cx, HERO);
            if let Some(s) = self.s.screen(HERO).filter(|s| s.h == HERO.h) {
                kit::centred(f, s, s.y + 132, cx.fonts.title, TEXT, b"Nothing played yet");
                kit::centred(
                    f,
                    s,
                    s.y + 166,
                    cx.fonts.ui,
                    TEXT,
                    b"Tap a game below to start it",
                );
            }
        }
        self.ready_keys(f, cx);
        self.s.panel(f, cx, FOOT);
        for (k, g) in self.shelf.four().into_iter().flatten().enumerate() {
            let r = Rect::new(FOOT.x + 10 + k as u16 * 84, FOOT.y + 8, MINI.0, MINI.1);
            let h = Hit::Game(g);
            self.s.spot_at(r, h);
            let Some(s) = self.s.screen(r) else { continue };
            kit::key(f, cx, s, self.s.state(h));
            self.game_icon(f, cx, g, s.x + 15, i32::from(s.y) + 6);
        }
        if n == 1 {
            let x = FOOT.x + 102;
            let name = Text::<TITLE>::of(self.shelf.name(g));
            self.foot_line(f, x, cx, name.get());
        }
        self.foot_key(f, cx, n);
        FOOT.bottom()
    }

    /// Game `g`, played last: its picture, its name and Play.
    #[optimize(size)]
    fn last_played(&mut self, f: &mut Frame, cx: &Ctx, g: u8) {
        let name = Text::<TITLE>::of(self.shelf.name(g));
        let name = name.get();
        self.s.spot_at(HERO, Hit::Play);
        // a game with no picture at all: on the page's glass, in its words'
        // colors, as the page with no games
        let bare = self.shelf.no_picture(g);
        if bare {
            self.s.panel(f, cx, HERO);
        }
        let (strong, soft) = if bare { (TEXT, TEXT) } else { (PALE, PALE_DIM) };
        if let Some(s) = self.s.screen(HERO).filter(|s| s.h == HERO.h) {
            match &self.shelf.large {
                Some(l) if l.game == g && l.rows == HERO.h => {
                    for (k, (r, p)) in PARTS.iter().zip(l.pics).enumerate() {
                        let Some(pic) = p else { continue };
                        let (x, y) = (s.x + r.x, (s.y + r.y) as i16);
                        f.push(if k == 0 {
                            Cmd::Pic16 { x, y, pic }
                        } else {
                            Cmd::Pic { x, y, pic }
                        });
                    }
                }
                _ => {
                    // none (yet): its own icon, on the dark its picture
                    // comes up from
                    if !bare {
                        kit::round_rect(f, cx, s, DARK);
                    }
                    self.game_icon(f, cx, g, s.x + s.w / 2 - 24, i32::from(s.y) + 96);
                }
            }
            if self.s.down == Some(Hit::Play) {
                f.tint(s, kit::keep(0x3000_0000));
            }
            let (x, foot) = (s.x + 16, s.bottom());
            // (said once its picture has come: whether the game was left)
            let come = self
                .shelf
                .large
                .as_ref()
                .is_some_and(|l| l.game == g && l.rows > 0);
            let over: &[u8] = if come && self.shelf.left & 1 << g != 0 {
                b"WHERE YOU LEFT OFF"
            } else if come || bare {
                b"READY TO PLAY"
            } else {
                b""
            };
            kit::text(f, x, s.y + 24, cx.fonts.label, soft, over);
            kit::fitted(f, x, foot - 46, cx.fonts.title, strong, name, 288);
            let at = when(self.shelf.played[usize::from(g)], cx.now.day);
            kit::fitted(f, x, foot - 18, cx.fonts.ui, soft, at.get(), 290);
            let play = Rect::new(s.right() - 128, foot - 60, 112, 44);
            kit::key(f, cx, play, KeyState::On);
            kit::centred(f, play, play.y + 28, cx.fonts.ui, PALE, b"Play");
        }
    }

    /// READY TO PLAY (R682): what a game will play with, as it is now.
    #[optimize(size)]
    fn ready_keys(&mut self, f: &mut Frame, cx: &Ctx) {
        let air = self.air;
        let pad = air.connected(radio::Kind::Controller).is_some();
        let headset = air.connected(radio::Kind::Headset).is_some();
        let keys: [(&[u8], &[u8], bool); 3] = [
            (b"Controller", if pad { b"CONNECTED" } else { b"PAIR" }, pad),
            (
                b"Sound",
                if headset { b"HEADSET" } else { b"SPEAKER" },
                headset,
            ),
            (b"Memory", b"ALL 64 MB", false),
        ];
        for (k, (word, state, lit)) in (0u8..).zip(keys) {
            let r = Rect::new(MARGIN + u16::from(k) * 152, 294, 144, 66);
            self.s_key(f, cx, r, Hit::Ready(k), word, state, lit);
        }
    }

    /// The foot's words from `x` to its key.
    #[optimize(size)]
    fn foot_line(&self, f: &mut Frame, x: u16, cx: &Ctx, words: &[u8]) {
        if let Some(s) = self.s.screen(FOOT) {
            kit::fitted(f, x, s.y + 45, cx.fonts.ui, TEXT, words, 312 - x);
        }
    }

    /// Game `g`'s own icon at `x`, `y`: a port's from the desktop's pack, a
    /// program's from its own file, the pack's Games icon if it has none.
    fn game_icon(&self, f: &mut Frame, cx: &Ctx, g: u8, x: u16, y: i32) {
        match self.shelf.by_hand(g) {
            Some(a) => self.face(f, cx, a.p.number, x, y),
            None => {
                if let Some(&i) = rp_app::system::GAME_ICONS.get(usize::from(g)) {
                    self.icon(f, cx, i, self.shelf.name(g), x, y);
                }
            }
        }
    }

    /// Program `number`'s own icon; nothing until it is known.
    fn face(&self, f: &mut Frame, cx: &Ctx, number: u32, x: u16, y: i32) {
        match self.shelf.faces.iter().flatten().find(|f| f.0 == number) {
            Some(&(_, Some(pic))) => {
                if let Ok(y) = i16::try_from(y) {
                    f.push(Cmd::Pic { x, y, pic });
                }
            }
            Some(_) => self.icon(f, cx, I_GAMES, b"Games", x, y),
            None => {}
        }
    }

    /// The foot's key: all of the games, or the one that adds one.
    #[optimize(size)]
    fn foot_key(&mut self, f: &mut Frame, cx: &Ctx, n: usize) {
        let (r, h) = if n > 1 {
            (Rect::new(366, FOOT.y + 16, 88, 44), Hit::AllGames)
        } else {
            (Rect::new(322, FOOT.y + 16, 130, 44), Hit::AddGame)
        };
        self.s.spot_at(r, h);
        if let Some(s) = self.s.screen(r) {
            kit::key(f, cx, s, self.s.state(h));
            let (mut d, mut b) = ([0u8; 4], [0u8; 12]);
            let k = join(&mut b, &[b"All ", num(n, &mut d), b"  >"]);
            let word: &[u8] = if n > 1 { &b[..k] } else { b"Add a game" };
            kit::centred(f, s, s.y + 28, cx.fonts.ui, TEXT, word);
        }
    }

    /// The field a game is found in.
    #[optimize(size)]
    fn find_field(&mut self, f: &mut Frame, cx: &Ctx, n: usize) {
        let Some(s) = self.s.screen(Rect::new(MARGIN, 0, WIDE, 46)) else {
            return;
        };
        kit::key(f, cx, s, KeyState::Rest);
        let typed = self.shelf.typed;
        kit::typed(f, cx, s, typed.get(), b"Find a game", true);
        if !typed.get().is_empty() {
            let (mut d, mut b) = ([0u8; 4], [0u8; 16]);
            let k = join(&mut b, &[num(n, &mut d), b" found"]);
            kit::right(f, s.right() - 14, s.y + 29, cx.fonts.ui, DIM, &b[..k]);
        }
    }

    /// Every game shown, three across, its name under it, the key that adds
    /// one, and the field to find one in.
    #[optimize(size)]
    fn all_games(&mut self, f: &mut Frame, cx: &Ctx, _top: i32) -> u16 {
        let at = self.shelf.top();
        if self.shelf.scene == Scene::Find {
            let n = self.shelf.shown().count();
            self.find_field(f, cx, n);
        }
        let mut games = [0u8; MAX];
        let mut n = 0u16;
        for (o, g) in games.iter_mut().zip(self.shelf.shown()) {
            *o = g;
            n += 1;
        }
        for (k, &g) in (0u16..).zip(&games[..usize::from(n)]) {
            self.one_game(f, cx, g, place(k, at));
        }
        if self.shelf.scene == Scene::All {
            let r = place(n, at);
            self.s.spot_at(r, Hit::AddGame);
            if let Some(s) = self.s.screen(r) {
                kit::key(f, cx, s, self.s.state(Hit::AddGame));
                if s.h == r.h {
                    kit::centred(f, s, s.y + 48, cx.fonts.ui, TEXT, b"Add a game");
                }
            }
        }
        let n = n + u16::from(self.shelf.scene == Scene::All);
        at + n.div_ceil(ACROSS) * PITCH.1
    }

    /// Game `g`'s own icon at `r` on the page, its name under it.
    #[optimize(size)]
    fn one_game(&mut self, f: &mut Frame, cx: &Ctx, g: u8, r: Rect) {
        self.s.spot_at(r, Hit::Game(g));
        // (its name's strip too)
        let Some(s) = self.s.screen(Rect::new(r.x, r.y, r.w, r.h + 24)) else {
            return;
        };
        let y = i32::from(VIEW.y) + i32::from(r.y) - self.s.list.offset();
        let name = Text::<TITLE>::of(self.shelf.name(g));
        let name = name.get();
        if let Some(s) = self.s.screen(r) {
            kit::key(f, cx, s, self.s.state(Hit::Game(g)));
            self.game_icon(f, cx, g, r.x + (r.w - FACE) / 2, y + 18);
        }
        if s.h > r.h {
            // the name on its own strip, so it reads on any wallpaper
            let w = (cx.fonts.ui.width(name) + 18).min(r.w);
            let strip = Rect::new(r.x + (r.w - w) / 2, s.bottom() - 22, w, 20);
            let glass = if cx.look.light {
                0xFFDA_DDE4
            } else {
                0xFF14_151B
            };
            kit::round_rect(f, cx, strip, kit::keep(glass));
            kit::centred(f, strip, strip.y + 15, cx.fonts.ui, TEXT, name);
        }
    }

    /// From one of the page's scenes to another, `cell` the small picture
    /// its large one grows out of or goes into.
    fn games_to(&mut self, to: Scene, cell: Option<Rect>) -> Reply {
        let out = to == Scene::Left;
        let still = !self.sys.motion.moves(rp_app::system::Cause::Hand);
        self.shelf.scene = to;
        self.shelf.typed = Text::EMPTY;
        self.s.list.top();
        self.s.fsel = None;
        self.shelf.grow = cell.filter(|_| !still).map(|cell| Grow {
            cell,
            out,
            k: 0,
            at: self.ms,
        });
        if self.shelf.moves() {
            Reply::Animate
        } else {
            Reply::Redraw
        }
    }

    /// Every game shown (the foot's key).
    pub(super) fn games_all(&mut self) -> Reply {
        let cell = self.games_cell();
        self.games_to(Scene::All, cell)
    }

    /// Where the large picture's small one is among all of them, if it is on
    /// the first screenful: the page grows out of it, and into it.
    fn games_cell(&self) -> Option<Rect> {
        let hero = self.shelf.hero()?;
        let n = self.shelf.count();
        let k = self.shelf.order[..n].iter().position(|&g| g == hero)?;
        let mut r = place(k as u16, GRID_AT);
        r.y += VIEW.y;
        (r.bottom() <= VIEW.bottom()).then_some(r)
    }

    /// Game `g` tapped: it starts, or a message says why it can't, over the
    /// page as it is. Nothing of it is begun before that is known.
    pub(super) fn games_pick(&mut self, g: u8) -> Reply {
        if self.shelf.cannot(g).is_none() {
            return Reply::Open(Place::Game(g));
        }
        self.shelf.says = Some(g);
        self.shelf.held_at = None;
        self.s.down = None;
        self.stroke = None;
        Reply::Redraw
    }

    /// The message's share of an event: all of them while it is up. A tap
    /// anywhere, the D-pad's middle or either softkey puts it away.
    pub(super) fn games_says(&mut self, e: Event) -> Option<Reply> {
        if !self.shelf.says() {
            return None;
        }
        match e {
            Event::Tick => return None,
            Event::PenDown { .. } => self.shelf.says_down = true,
            // (the lift of the tap that brought it is not its own)
            Event::PenUp { .. } if core::mem::take(&mut self.shelf.says_down) => {
                self.shelf.said();
                return Some(Reply::Redraw);
            }
            Event::Key(Key::Enter | Key::SoftLeft | Key::SoftRight) | Event::Done => {
                self.shelf.said();
                return Some(Reply::Redraw);
            }
            _ => {}
        }
        Some(Reply::Nothing)
    }

    /// The message, over the page in the one glass.
    #[optimize(size)]
    fn games_says_draw(&self, f: &mut Frame, cx: &Ctx) {
        let Some((g, (words, to_do))) = self
            .shelf
            .says
            .and_then(|g| Some((g, self.shelf.cannot(g)?)))
        else {
            return;
        };
        kit::panel(f, cx, SAYS);
        let mut b = [0u8; 80];
        let n = join(&mut b, &[self.shelf.name(g), words]);
        let mut y = SAYS.y + if to_do.is_empty() { 56 } else { 40 };
        let mut line = |t: &[u8]| {
            kit::centred(f, SAYS, y, cx.fonts.ui, TEXT, t);
            y += 24;
        };
        kit::wrap(cx.fonts.ui, &b[..n], SAYS.w - 48, &mut line);
        if !to_do.is_empty() {
            line(to_do);
        }
        kit::key(f, cx, SAYS_OK, KeyState::On);
        kit::centred(f, SAYS_OK, SAYS_OK.y + 29, cx.fonts.ui, PALE, b"OK");
    }

    /// The softkeys while every game is shown: back, and the field to find
    /// one in.
    pub(super) fn games_soft(&mut self, right: bool) -> Option<Reply> {
        match (self.shelf.scene, right) {
            _ if self.page() != GAMES => None,
            (Scene::Left, _) => None,
            (Scene::Pick, true) => Some(self.games_to(Scene::PickFind, None)),
            (Scene::Pick, false) => Some(self.games_to(self.shelf.back, None)),
            (Scene::PickFind, _) => Some(self.games_to(Scene::Pick, None)),
            (Scene::Find, _) => Some(self.games_to(Scene::All, None)),
            (Scene::All, true) => Some(match self.s.fsel {
                // (the D-pad has no pen to hold a game with)
                Some(Hit::Game(g)) => {
                    let r = self.games_menu_of(g, false);
                    self.shelf.by_keys = true;
                    r
                }
                _ => self.games_to(Scene::Find, None),
            }),
            (Scene::All, false) => {
                let cell = self.games_cell();
                Some(self.games_to(Scene::Left, cell))
            }
        }
    }

    /// Whether every game is shown (or found among): a place of its own.
    pub(super) fn games_deep(&self) -> bool {
        self.page() == GAMES && self.shelf.scene != Scene::Left
    }

    pub(super) fn games_field(&self) -> Option<Field> {
        (self.page() == GAMES && matches!(self.shelf.scene, Scene::Find | Scene::PickFind))
            .then_some(Field::Name)
    }

    /// A letter, a delete or DONE in the field.
    pub(super) fn games_typed(&mut self, e: Event) -> Reply {
        if self.games_field().is_none() {
            return Reply::Nothing;
        }
        let mut b = [0u8; 16];
        let mut n = self.shelf.typed.get().len();
        b[..n].copy_from_slice(self.shelf.typed.get());
        match e {
            Event::Char(c) => {
                rp_app::words::put(&mut b, &mut n, c);
            }
            Event::Delete => rp_app::words::rub(&b, &mut n),
            // DONE with one program left adds it
            _ if self.shelf.scene == Scene::PickFind => {
                let first = self.shelf.prog(0);
                self.toggled = first.filter(|p| self.shelf.total == 1 && p.number != 0);
                return self.games_to(Scene::Pick, None);
            }
            // DONE with one left is a tap on it
            _ => {
                let mut left = self.shelf.shown();
                let one = left.next().filter(|_| left.next().is_none());
                drop(left);
                return match one {
                    Some(g) => self.games_pick(g),
                    None => self.games_to(Scene::All, None),
                };
            }
        }
        self.shelf.typed = Text::of(&b[..n]);
        self.s.list.top();
        self.s.fsel = None;
        Reply::Redraw
    }

    /// "Add a game": the programs on both cards as tiles.
    pub(super) fn games_add(&mut self) -> Reply {
        self.shelf.back = self.shelf.scene;
        self.shelf.tab = 0;
        self.shelf.look = true;
        self.games_to(Scene::Pick, None)
    }

    /// The picker's card key `k`.
    pub(super) fn games_tab(&mut self, k: u8) -> Reply {
        self.shelf.tab = k;
        self.s.list.top();
        Reply::Redraw
    }

    /// The `at`th program's tile tapped.
    pub(super) fn games_toggle(&mut self, at: u16) -> Reply {
        self.toggled = self.shelf.prog(at);
        Reply::Redraw
    }

    /// ... with the records at hand.
    pub(super) fn games_kept(&mut self, cx: &Ctx) {
        if let Some(p) = self.toggled.take() {
            self.shelf.add(p, cx);
        }
    }

    /// The picker as the user picked it (B, tiles, 2026-12-26): the cards'
    /// keys, or the field to find one in, then the programs three across.
    #[inline(never)]
    #[optimize(size)]
    fn picker(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        const CARDS: [&[u8]; 4] = [b"All", b"SD card", b"CF card", b"Internal"];
        let total = self.shelf.total;
        if self.shelf.scene == Scene::PickFind {
            self.find_field(f, cx, usize::from(total));
        } else {
            for (k, word) in (0u8..).zip(CARDS) {
                let r = Rect::new(MARGIN + u16::from(k) * 114, 4, 106, 46);
                let h = Hit::GamesOn(k);
                self.s.spot_at(r, h);
                let Some(s) = self.s.screen(r) else { continue };
                let on = k == self.shelf.tab;
                kit::key(f, cx, s, if on { KeyState::On } else { self.s.state(h) });
                if s.h == r.h {
                    let c = if on { PALE } else { TEXT };
                    kit::centred(f, s, s.y + 29, cx.fonts.ui, c, word);
                }
            }
        }
        let from = self.shelf.held.map_or(0, |h| h.from);
        let progs = self.shelf.progs;
        for (at, p) in (from..).zip(progs.into_iter().map_while(|p| p)) {
            let r = Rect::new(
                MARGIN + at % ACROSS * TILES.0,
                TILES_AT + at / ACROSS * TILES.1,
                TILE.0,
                TILE.1,
            );
            self.tile(f, cx, top, (at, p), r);
        }
        if total == 0 {
            let r = Rect::new(MARGIN, TILES_AT, WIDE, TILE.1);
            self.s.panel(f, cx, r);
            if let Some(s) = self.s.screen(r).filter(|s| s.h == r.h) {
                let words: &[u8] = if self.shelf.more || self.shelf.held.is_none() {
                    b"Looking through the cards"
                } else if !self.shelf.typed.get().is_empty() {
                    b"Nothing found"
                } else if self.shelf.n > 0 && self.shelf.tab == 0 {
                    b"Every game is on your Games page"
                } else {
                    b"Nothing to add here"
                };
                kit::centred(f, s, s.y + 66, cx.fonts.ui, TEXT, words);
            }
        }
        TILES_AT + total.div_ceil(ACROSS).max(1) * TILES.1
    }

    /// A game's tile: its icon, its title, its card.
    #[optimize(size)]
    fn tile(&mut self, f: &mut Frame, cx: &Ctx, top: i32, (at, p): (u16, Prog), r: Rect) {
        let h = Hit::Tile(at);
        self.s.spot_at(r, h);
        let Some(s) = self.s.screen(r) else { return };
        kit::key(f, cx, s, self.s.state(h));
        let (x, y) = (s.x + 48, top + i32::from(r.y) + 10);
        match self.shelf.port(p.number) {
            Some(g) => self.game_icon(f, cx, g as u8, x, y),
            None => self.face(f, cx, p.number, x, y),
        }
        if s.h == r.h {
            let mut line = |font: &'static rp_app::Font, y: u16, c: Argb, t: &[u8]| {
                let w = font.width(t).min(s.w - 12);
                kit::fitted(f, s.x + (s.w - w) / 2, s.y + y, font, c, t, s.w - 12);
            };
            line(cx.fonts.ui, 82, TEXT, p.title.get());
            let card: &[u8] = if p.card == 0 { b"SD card" } else { b"CF card" };
            line(cx.fonts.label, 104, DIM, card);
        }
    }

    /// Whether the menu's key is on the page: it is the large game's, or the
    /// only one's. The others' is asked for among all of them
    /// ([`Self::games_soft`]).
    fn games_keyed(&self) -> bool {
        self.page() == GAMES
            && self.shelf.scene == Scene::Left
            && (self.shelf.n == 1 || self.shelf.hero().is_some())
    }

    /// The menu of game `g`, held or by its key.
    fn games_menu_of(&mut self, g: u8, holding: bool) -> Reply {
        self.shelf.menu_of = g;
        self.shelf.holding = holding;
        self.shelf.by_keys = false;
        self.shelf.held_at = None;
        self.s.down = None;
        self.stroke = None;
        self.game_menu.open();
        Reply::Redraw
    }

    /// The menu's share of an event (the shared one, `rp_app::menu`), and a
    /// game held for it; `None`: the page's.
    #[optimize(size)]
    pub(super) fn games_menu(&mut self, e: Event, cx: &Ctx) -> Option<Reply> {
        use rp_app::menu::Answer;
        if self.page() != GAMES {
            return None;
        }
        // (the pen that held the game lifts: the menu stays)
        if matches!(e, Event::PenUp { .. }) {
            self.shelf.held_at = None;
            if core::mem::take(&mut self.shelf.holding) {
                return Some(Reply::Nothing);
            }
        }
        if matches!(e, Event::PenMove { .. }) && self.shelf.holding {
            return Some(Reply::Nothing);
        }
        let keyed = self.games_keyed();
        self.game_menu.keyed(keyed);
        if !self.game_menu.is_open() {
            if keyed && e == Event::Key(Key::Enter) && self.s.fsel == Some(Hit::Menu) {
                return Some(self.games_menu_of(self.shelf.first(), false));
            }
            if let (Event::Tick, Some((g, at))) = (e, self.shelf.held_at) {
                if self.s.down.is_none() {
                    self.shelf.held_at = None;
                } else if cx.ms.wrapping_sub(at) >= music_app::HOLD_MS {
                    return Some(self.games_menu_of(g, true));
                } else {
                    return Some(Reply::Animate);
                }
            }
            if matches!(e, Event::PenDown { .. }) {
                self.shelf.menu_of = self.shelf.first();
            }
        }
        match self.game_menu.event(e) {
            Answer::Not => None,
            Answer::Nothing if e == Event::Tick => None,
            Answer::Nothing => Some(Reply::Nothing),
            Answer::Redraw => Some(Reply::Redraw),
            Answer::Picked(rp_app::menu::Pick::Action(1)) => Some(self.games_to(Scene::Find, None)),
            Answer::Picked(_) => {
                self.shelf.take_off(self.shelf.menu_of, cx);
                if self.shelf.n == 0 && self.shelf.scene != Scene::Left {
                    return Some(self.games_to(Scene::Left, None));
                }
                self.s.fsel = None;
                Some(Reply::Redraw)
            }
        }
    }

    /// A pen down on a game: held, it brings its menu.
    pub(super) fn games_hold(&mut self) -> bool {
        let g = match self.s.down {
            Some(Hit::Play) if self.page() == GAMES => self.shelf.first(),
            Some(Hit::Game(g)) if self.page() == GAMES => g,
            _ => return false,
        };
        self.shelf.held_at = Some((g, self.ms));
        true
    }

    /// The menu's key and its sheet, over the page.
    #[optimize(size)]
    pub(super) fn games_menu_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        if self.games_keyed() && self.shelf.grow.is_none() {
            self.game_menu.key(f, cx);
            if self.s.fsel == Some(Hit::Menu) {
                kit::focus_ring(f, rp_app::menu::MORE);
            }
        }
        if self.page() == GAMES && self.game_menu.is_open() {
            let mut b = [0u8; 40];
            let n = join(
                &mut b,
                &[b"Take ", self.shelf.name(self.shelf.menu_of), b" off"],
            );
            let rows = [
                rp_app::menu::Action::new(&b[..n], b"Its files stay on the card"),
                rp_app::menu::Action::new(b"Find a game", b"By a letter of its name"),
            ];
            let n = if self.shelf.by_keys { 2 } else { 1 };
            self.game_menu.draw(f, cx, &rows[..n], b"");
        }
        if self.page() == GAMES {
            self.games_says_draw(f, cx);
        }
    }

    /// Up past the page's top: the menu's key.
    pub(super) fn games_up(&mut self) -> bool {
        let to = self.games_keyed() && self.s.fsel != Some(Hit::Menu);
        if to {
            self.s.fsel = Some(Hit::Menu);
        }
        to
    }
}
