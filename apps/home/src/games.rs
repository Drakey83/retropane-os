//! The ring's Games card (R682, the pick A, with about ten games,
//! 2026-12-25): the game played last as a large picture with Play on it,
//! what a game will play with, four more, and every game behind one key,
//! last played first, found by a letter. Every game found on the cards looks
//! letter. A game tapped among them becomes the large one, its picture
//! growing into its place, and Play starts it, or a plain message says it
//! can't yet (the approved picture's way, 2026-12-29; for a day before that
//! a tap started it at once).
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
use films::{cornered, wide};
use rp_app::{Field, LayerOp, Pic};
use rp_app_music::shared::to565;

/// The most games listed.
pub const MAX: usize = 48;
/// The large picture: its place on the page and its size on the card.
const HERO: Rect = Rect::new(MARGIN, 4, WIDE, 280);
/// The rows of it asked for at a time, and its bytes.
pub const STRIP: u16 = 56;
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
/// A game's small picture as it is drawn: its middle and its sides, as the
/// large one's; and how many are kept, past the most in view at once.
const SMALLS: [Rect; 3] = parts(CELL.0, CELL.1);
const THUMBS: usize = 16;
/// Corners of a name's strip.
const PILL: u16 = 6;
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
const GROW_MS: u32 = 340;
/// ... and a tile to glide to its new place as a letter leaves fewer, ms.
const GLIDE_MS: u32 = 260;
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
/// Icons in a question: as many as an answer has room for.
const AT_ONCE: usize = 5;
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
    /// The programs' own icons, these; 0: none.
    Faces([u32; AT_ONCE]),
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

/// The tiles on their way to new places: where each game in view was, and
/// since when.
#[derive(Clone, Copy)]
struct Glide {
    from: [Option<(u8, Rect)>; THUMBS],
    at: u32,
}

/// A game's small picture, by its number ([`Shelf::id`]): what a tile
/// shows, and the foot's smaller one once that is asked for.
struct Thumb {
    id: u32,
    pics: [Option<Pic>; SMALLS.len()],
    mini: Option<Pic>,
}

/// The large one as it is read.
struct Large {
    game: u8,
    pics: [Option<Pic>; PARTS.len()],
    rows: u16,
    /// The rows not read yet hold its small picture, enlarged.
    soft: bool,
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
    left: u64,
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
    /// When the pictures were last looked for ([`Self::heal`]).
    healed_at: u32,
    more: bool,
    more_at: u32,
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
    /// The games' small pictures, the last used first.
    thumbs: [Option<Thumb>; THUMBS],
    /// The small picture on its way: its game.
    asked_small: Option<u8>,
    /// Pictures are still coming: a piece was the last thing asked for.
    pub(super) fed: bool,
    /// Those here that no frame has shown yet; how far the page was
    /// scrolled as it was asked for.
    fresh_small: u8,
    down_at: i32,
    /// The game tapped, large until the page is come to again.
    picked: Option<u8>,
    glide: Option<Glide>,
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
    bare: u64,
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

/// A folder's name as words: "HexenGLES" is "Hexen GLES" and "Warcraft2"
/// "Warcraft 2". One that is all of a piece ("WOLF3D", "thps2") stays.
#[inline(never)]
#[optimize(size)]
fn spaced(t: &[u8]) -> Text<TITLE> {
    let (mut b, mut n) = ([0u8; TITLE], 0);
    let words = t.len() > 6 && t[0].is_ascii_uppercase();
    for (i, &c) in t.iter().enumerate() {
        let low = i > 1 && t[i - 1].is_ascii_lowercase() && t[i - 2].is_ascii_alphabetic();
        if words && low && (c.is_ascii_uppercase() || c.is_ascii_digit()) && n < TITLE {
            b[n] = b' ';
            n += 1;
        }
        if n < TITLE {
            b[n] = c;
            n += 1;
        }
    }
    // (a letter of more bytes than one is not cut in the middle)
    if n == TITLE {
        while n > 0 && !b[n - 1].is_ascii() {
            n -= 1;
        }
    }
    Text::of(&b[..n])
}

/// Whether two names are the same game's: spaces and capitals aside.
#[inline(never)]
#[optimize(size)]
fn alike(a: &[u8], b: &[u8]) -> bool {
    let bare = |t: &&u8| **t != b' ';
    a.iter()
        .filter(bare)
        .map(u8::to_ascii_lowercase)
        .eq(b.iter().filter(bare).map(u8::to_ascii_lowercase))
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
        healed_at: 0,
        more: false,
        more_at: 0,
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
        thumbs: [const { None }; THUMBS],
        asked_small: None,
        fed: false,
        fresh_small: 0,
        down_at: 0,
        picked: None,
        glide: None,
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
        // (one game on both cards is one game: the copy played last)
        let mut kept = 0;
        for i in 0..n {
            let g = self.order[i];
            let twin = |&h: &u8| {
                self.by_hand(h).zip(self.by_hand(g)).is_some_and(|(a, b)| {
                    a.p.card != b.p.card && alike(a.p.title.get(), b.p.title.get())
                })
            };
            if !self.order[..kept].iter().any(twin) {
                self.order[kept] = g;
                kept += 1;
            }
        }
        self.n = kept as u8;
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

    /// Game `g`'s number as the OS names it, whatever its place here.
    fn id(&self, g: u8) -> u32 {
        self.by_hand(g).map_or(u32::from(g) + 1, |a| a.p.number)
    }

    /// Game `g`'s small picture, if it is here.
    #[inline(never)]
    #[optimize(size)]
    fn thumb(&self, g: u8) -> Option<&Thumb> {
        let id = self.id(g);
        self.thumbs.iter().flatten().find(|t| t.id == id)
    }

    /// Whether game `g` has no picture on the card.
    fn no_picture(&self, g: u8) -> bool {
        // (an old program's is made as it is left: never played, none)
        let never = self.by_hand(g).is_some() && self.played[usize::from(g)] == 0;
        never || self.bare & 1 << g != 0
    }

    /// Why game `g` can't start now, if it can't: the words after its name,
    /// and what to do about it. Asked only as it is tapped, so a game that
    /// can run one day starts with no change to the page.
    fn cannot(&self, g: u8) -> Option<(&'static [u8], &'static [u8])> {
        if usize::from(g) < self.names.len() && self.on_cf & 1 << g != 0 {
            Some((
                b" can't start from the CF card yet.",
                b"Put it on the SD card to play it.",
            ))
        } else {
            None
        }
    }

    /// The game the large picture is of: the one tapped, else the last one
    /// that really started and still can.
    #[inline(never)]
    #[optimize(size)]
    pub fn hero(&self) -> Option<u8> {
        let on = |g: &u8| self.order[..self.count()].contains(g);
        if let Some(g) = self.picked.filter(on) {
            return Some(g);
        }
        let started = |&g: &u8| self.played[usize::from(g)] != 0 && self.cannot(g).is_none();
        self.order[..self.count()].iter().copied().find(started)
    }

    /// The four at the foot: the next ones, or the one game there is.
    pub fn four(&self) -> [Option<u8>; 4] {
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
                    title: spaced(&b[6..6 + n]),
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
            let names = [p.title, spaced(p.title.get())].map(|t| named(t.get()));
            if !self.put_on(p) {
                return;
            }
            for t in self.taken.iter_mut().filter(|t| names.contains(t)) {
                *t = 0;
            }
        }
        self.changed(cx);
    }

    #[cfg(test)]
    pub(super) fn add_for_test(&mut self, p: Prog) {
        assert!(self.put_on(p));
        self.sort();
    }

    #[cfg(test)]
    pub(super) fn shown_for_test(&self) -> impl Iterator<Item = &[u8]> {
        self.order[..self.count()].iter().map(|&g| self.name(g))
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
        let title = spaced(p.title.get());
        let p = Prog { title, ..p };
        free.map(|a| *a = Some(Added { p, here: true })).is_some()
    }

    /// A game found on a card put on the page by itself (R1236), but for
    /// one there already (by its number, or another copy by its name, a
    /// port's among them) and one the user took off. Whether it was.
    fn found_one(&mut self, p: Prog) -> bool {
        let name = p.title.get();
        let there = |a: &Added| a.p.number == p.number || alike(a.p.title.get(), name);
        let taken = |t: &[u8]| self.taken.contains(&named(t));
        !taken(name)
            && !taken(spaced(name).get())
            && !self.added.iter().flatten().any(there)
            && !self.names.iter().any(|n| alike(n.as_bytes(), name))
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
        // (a place may be another game's now)
        self.picked = None;
        // (places have moved: what was known of a place is of another)
        let ports = (1u64 << self.names.len().min(63)) - 1;
        (self.bare, self.left) = (self.bare & ports, self.left & ports);
        if let Some(g) = self.large.as_ref().map(|l| l.game)
            && usize::from(g) >= self.names.len()
        {
            self.forget(g, cx);
        }
        self.load_played(cx);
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

    /// The cards haven't said yet which games they hold.
    fn looking(&self) -> bool {
        !self.read
            || self.way.is_some()
            || self.look
            || self.more
            || self.check.is_some()
            || self.seek.is_some()
    }

    /// The next question of the cards, the page scrolled `down`.
    #[optimize(size)]
    pub fn ask_cards(&mut self, down: i32, ms: u32) -> Option<NetAsk> {
        /// Between two looks whether the OS knows its cards by now.
        const AGAIN_MS: u32 = 500;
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
        } else if self.look
            || self.more && (picks || ms.wrapping_sub(self.more_at) >= AGAIN_MS)
            || picks && self.stale(want)
        {
            // (the OS looks through them while nothing moves; only the page
            // that adds one, whose user waits for it, hurries it)
            self.more_at = ms;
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
        } else if self.more {
            // (no icon is known before its card is)
            return None;
        } else if let Some(from) = self.seek {
            let k = join(&mut b, &[digits(from.into(), &mut d)]);
            (Asked::News(from), b"CARDGAMESNEW", k)
        } else {
            let all = self.faceless(picks, down);
            let mut n = 0;
            for &number in all.iter().filter(|&&k| k != 0) {
                b[n..n + 8].copy_from_slice(&hex(number));
                b[n + 8] = b' ';
                n += 9;
            }
            if n == 0 {
                return None;
            }
            (Asked::Faces(all), b"CARDGAMEICON", n)
        };
        self.way = Some(way);
        Some(NetAsk {
            what,
            arg: Text::of(&b[..k]),
        })
    }

    /// Programs whose icons are not here: those in view first, then the
    /// rest of the page's.
    #[optimize(size)]
    fn faceless(&self, picks: bool, down: i32) -> [u32; AT_ONCE] {
        let mut out = [0; AT_ONCE];
        let mut put = out.iter_mut();
        let known = |n: &u32| !self.faces.iter().flatten().any(|f| f.0 == *n);
        if picks {
            let all = self.progs.iter().flatten().map(|p| p.number);
            let all = all.filter(|&n| self.port(n).is_none()).filter(known);
            put.by_ref().zip(all).for_each(|(o, n)| *o = n);
        } else {
            let first = match self.scene {
                Scene::Left => 0,
                _ => (down.max(0) / i32::from(PITCH.1)) as usize * usize::from(ACROSS),
            };
            self.shown()
                .skip(first)
                .chain(self.shown().take(first))
                .filter_map(|g| Some(self.by_hand(g)?.p.number))
                .filter(known)
                .zip(put)
                .for_each(|(n, o)| *o = n);
        }
        out
    }

    /// Its answer.
    #[optimize(size)]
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
            Asked::Faces(all) => {
                // (no answer: none of them has one, and none is asked again)
                let (head, px) = body.as_chunks::<4>().0.split_first().unzip();
                let [spoken, have, ..] = *head.filter(|_| ok).unwrap_or(&[AT_ONCE as u8, 0, 0, 0]);
                let side = usize::from(FACE);
                let mut each = px.unwrap_or(&[]).chunks_exact(side * side);
                let all = all.into_iter().filter(|&n| n != 0);
                for (k, number) in all.enumerate().take(usize::from(spoken)) {
                    let px = if have >> k & 1 != 0 {
                        each.next()
                    } else {
                        None
                    };
                    self.a_face(number, px, cx);
                }
                true
            }
        }
    }

    /// Program `number`'s icon as it came; `None`: it has none.
    #[optimize(size)]
    fn a_face(&mut self, number: u32, px: Option<&[[u8; 4]]>, cx: &Ctx) {
        let made = px.zip(cx.pics).and_then(|(px, pics)| {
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
    }

    /// The icon asked for longest ago given back, if every place is taken.
    #[optimize(size)]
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
        self.picked = None;
        self.glide = None;
    }

    /// Game `g`'s pictures dropped: played since, it was left elsewhere.
    #[optimize(size)]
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
        let id = self.id(g);
        for t in &mut self.thumbs {
            if t.as_ref().is_some_and(|t| t.id == id)
                && let Some(pics) = cx.pics
            {
                drop_thumb(t, pics);
            }
        }
    }

    fn keep_read(&mut self, cx: &Ctx) {
        if core::mem::replace(&mut self.read, true) {
            return;
        }
        self.load_added(cx);
        let mut b = [0u8; MAX * 4];
        if rp_app::menu::load(cx, rp_app::system::GAMES_PLAYED, &mut b) {
            // (the ports' alone: past them it is nought, and every other
            // game's picture went as its time was put back just below)
            let ports = self.names.len().min(MAX);
            for (g, b) in (0u8..).zip(&b.as_chunks::<4>().0[..ports]) {
                let now = u32::from_le_bytes(*b);
                if core::mem::replace(&mut self.played[usize::from(g)], now) != now {
                    self.forget(g, cx);
                }
            }
        }
        self.load_played(cx);
        self.sort();
    }

    /// When each program on the page was started last, from the OS's record.
    /// One started since has its last scene read again.
    #[optimize(size)]
    fn load_played(&mut self, cx: &Ctx) {
        let mut b = [0u8; rp_app::system::OLD_GAMES_KEPT * 8];
        if !rp_app::menu::load(cx, rp_app::system::OLD_GAMES_PLAYED, &mut b) {
            return;
        }
        let ports = self.names.len();
        for k in 0..ADDED.min(MAX.saturating_sub(ports)) {
            let g = ports + k;
            let when = self.added[k].map_or(0, |a| {
                let of = |e: &&[u8; 8]| e[..4] == a.p.number.to_le_bytes();
                b.as_chunks::<8>()
                    .0
                    .iter()
                    .find(of)
                    .map_or(0, |e| u32::from_le_bytes([e[4], e[5], e[6], e[7]]))
            });
            if core::mem::replace(&mut self.played[g], when) != when {
                self.forget(g as u8, cx);
            }
        }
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
        self.asked.is_some() || self.way.is_some() || self.asked_small.is_some()
    }

    pub const fn moves(&self) -> bool {
        self.grow.is_some()
    }

    /// Whether it must hear of every tick: it moves, or the cards are still
    /// being looked through.
    pub const fn quick(&self) -> bool {
        let picks = matches!(self.scene, Scene::Pick | Scene::PickFind);
        // (a picture's piece is read in 7 ms, and the next was asked for 30
        // later: half a second for one page's on the X51v, 2026-12-30)
        self.moves()
            || self.glide.is_some()
            || self.more && picks
            || self.seek.is_some()
            || self.fed
    }

    /// Where the first row is.
    fn top(&self) -> u16 {
        if matches!(self.scene, Scene::Find) {
            FOUND_AT
        } else {
            GRID_AT
        }
    }

    /// The pictures' next piece, asked for, the page scrolled `down`: the
    /// large one's next strip, then the small ones in view, a whole one each.
    #[optimize(size)]
    pub fn ask(&mut self, down: i32) -> Option<NetAsk> {
        if self.waits() {
            return None;
        }
        let next = if self.moves() || !self.read {
            None
        } else {
            self.ask_piece(down)
        };
        self.fed = next.is_some();
        next
    }

    #[optimize(size)]
    fn ask_piece(&mut self, down: i32) -> Option<NetAsk> {
        let large = self.hero().filter(|_| self.scene == Scene::Left);
        let large = large.and_then(|g| {
            let y = match &self.large {
                Some(l) if l.game == g => l.rows,
                _ => 0,
            };
            (!self.no_picture(g) && y < HERO.h).then_some((g, y))
        });
        if let Some((g, y)) = large {
            // (its small one before it: one question, and it is up at its
            // whole size at once ([`Self::soften`]), then sharp)
            if y == 0 && self.thumb(g).is_none() {
                self.asked_small = Some(g);
                return Some(self.piece(g, HERO_BYTES, CELL_BYTES));
            }
            self.asked = Some((g, y));
            let from = usize::from(y) * usize::from(HERO.w) * 2;
            return Some(self.piece(g, from, usize::from(HERO.w) * usize::from(STRIP) * 2));
        }
        self.down_at = down;
        let g = self.unseen(down)?;
        self.asked_small = Some(g);
        Some(self.piece(g, HERO_BYTES, CELL_BYTES))
    }

    /// A game in view whose small picture is not here and not known to be
    /// missing.
    #[optimize(size)]
    fn unseen(&self, down: i32) -> Option<u8> {
        let want = |g: &u8| !self.no_picture(*g) && self.thumb(*g).is_none();
        match self.scene {
            Scene::Left => self.four().into_iter().flatten().find(want),
            Scene::All | Scene::Find => {
                let rows = (down - i32::from(self.top())).max(0) / i32::from(PITCH.1);
                self.shown()
                    .skip(rows as usize * usize::from(ACROSS))
                    .take(THUMBS - 1)
                    .find(want)
            }
            _ => None,
        }
    }

    /// The ask for `len` bytes from `from` of game `g`'s picture file.
    #[optimize(size)]
    fn piece(&self, g: u8, from: usize, len: usize) -> NetAsk {
        let mut b = [0u8; 40];
        let (mut d, mut e, mut h) = ([0u8; 4], [0u8; 20], [0u8; 20]);
        // (a program's is kept by its number: its place here moves)
        let number = self.by_hand(g).map(|a| hex(a.p.number));
        let k = join(
            &mut b,
            &[
                match &number {
                    Some(n) => n,
                    None => num(usize::from(g), &mut d),
                },
                b" ",
                digits(from as u64, &mut e),
                b" ",
                digits(len as u64, &mut h),
            ],
        );
        NetAsk {
            what: match number {
                Some(_) => b"CARDGAMESCENE",
                None => b"CARDGAMEPIC",
            },
            arg: Text::of(&b[..k]),
        }
    }

    /// Its answer. Whether the page changed.
    #[inline(never)]
    #[optimize(size)]
    pub fn answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> bool {
        if let Some(way) = self.way.take() {
            return self.cards_said(way, ok, body, cx);
        }
        if let Some(g) = self.asked_small.take() {
            if !(ok && self.small(g, body, cx)) {
                self.bare |= 1 << g;
            }
            // (the page is drawn as each row of them is here: 50 ms of
            // drawing for every one of them was most of the wait)
            self.fresh_small += 1;
            let whole = self.fresh_small >= ACROSS as u8 || self.unseen(self.down_at).is_none();
            if whole {
                self.fresh_small = 0;
            }
            return whole;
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
        // (drawn once it is whole: the page drawn again for each of its ten
        // strips took longer than reading them)
        !took || self.large.as_ref().is_none_or(|l| l.rows >= HERO.h)
    }

    /// Game `g`'s small picture from its file's bytes, in the slots of the
    /// one unused for longest once every place is taken.
    #[inline(never)]
    #[optimize(size)]
    fn small(&mut self, g: u8, body: &[u8], cx: &Ctx) -> bool {
        let px = body.as_chunks::<2>().0;
        let Some(pics) = cx.pics.filter(|_| px.len() >= CELL_BYTES / 2) else {
            return false;
        };
        drop_thumb(&mut self.thumbs[THUMBS - 1], pics);
        let row = |y: u16| &px[usize::from(y) * usize::from(CELL.0)..][..usize::from(CELL.0)];
        let mut t = Thumb {
            id: self.id(g),
            pics: [None; SMALLS.len()],
            mini: None,
        };
        let mut all = true;
        let mut glass = Glass::new(CELL, false);
        for (k, r) in SMALLS.iter().enumerate() {
            t.pics[k] = pics.alloc(if k == 0 { r.w / 2 } else { r.w }, r.h);
            all &= t.pics[k]
                .is_some_and(|p| pics.write(p, |out| glass.lay(out, *r, k > 0, (0, 0..r.h), &row)));
        }
        // The foot's, from the same bytes: its middle, each pixel the mean
        // of the ones it stands for.
        t.mini = pics.alloc(MINI.0, MINI.1);
        if let Some(p) = t.mini {
            pics.write(p, |out| shrink(out, &row));
        }
        self.thumbs.rotate_right(1);
        self.thumbs[0] = Some(t);
        if !all {
            // (no room: its icon stays)
            drop_thumb(&mut self.thumbs[0], pics);
        }
        all
    }

    /// The tiles in view as they are now, to glide from; `down`: how far
    /// the page is scrolled.
    #[inline(never)]
    #[optimize(size)]
    fn placed(&self, down: i32) -> [Option<(u8, Rect)>; THUMBS] {
        let mut from = [None; THUMBS];
        let top = self.top();
        let seen = (0u16..).zip(self.shown()).filter_map(|(k, g)| {
            let r = place(k, top);
            let y = u16::try_from(i32::from(r.y) - down).ok()?;
            Some((g, Rect { y, ..r }))
        });
        for (o, one) in from.iter_mut().zip(seen) {
            *o = Some(one);
        }
        from
    }

    /// Where game `g`'s tile is at `ms`, `r` its place at rest.
    fn gliding(&self, g: u8, r: Rect, ms: u32) -> Rect {
        let Some(m) = &self.glide else { return r };
        let Some(&(_, was)) = m.from.iter().flatten().find(|f| f.0 == g) else {
            return r;
        };
        let e = way(ms.wrapping_sub(m.at) * GROW_MS / GLIDE_MS);
        Rect::new(between(was.x, r.x, e), between(was.y, r.y, e), r.w, r.h)
    }

    /// Whether tiles still glide at `ms`.
    pub fn glides(&mut self, ms: u32) -> bool {
        if self
            .glide
            .is_some_and(|m| ms.wrapping_sub(m.at) >= GLIDE_MS)
        {
            self.glide = None;
            return true;
        }
        self.glide.is_some()
    }

    #[inline(never)]
    #[optimize(size)]
    fn strip(&mut self, g: u8, y: u16, body: &[u8], cx: &Ctx) -> bool {
        let Some(pics) = cx.pics else { return false };
        let rows = y..(y + STRIP).min(HERO.h);
        let wide_px = usize::from(HERO.w);
        let px = body.as_chunks::<2>().0;
        if px.len() < rows.len() * wide_px {
            return false;
        }
        let begun = |l: &Large| l.game == g && (y > 0 || l.soft);
        if !self.large.as_ref().is_some_and(begun) {
            self.begin(g, pics);
        }
        let Some(l) = &mut self.large else {
            return false;
        };
        let row = |y: u16| &px[usize::from(y - rows.start) * wide_px..][..wide_px];
        let mut glass = Glass::new((HERO.w, HERO.h), true);
        let mut all = true;
        for (k, (r, p)) in PARTS.iter().zip(&mut l.pics).enumerate() {
            // (on the glass already, enlarged: only these rows are others)
            *p = p.and_then(|p| pics.renew(p));
            let Some(p) = *p else {
                all = false;
                continue;
            };
            if r.y >= rows.end || r.bottom() <= rows.start {
                continue;
            }
            all &= pics.write(p, |out| {
                glass.lay(out, *r, k > 0, (r.y, rows.clone()), &row);
            });
        }
        for p in l.pics.into_iter().flatten() {
            pics.rows(p, rows.start, rows.end - 1);
        }
        l.rows = rows.end;
        all
    }

    /// The large picture begun anew, game `g`'s, nothing on it.
    #[optimize(size)]
    fn begin(&mut self, g: u8, pics: &rp_app::Pics) {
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
            soft: false,
        });
    }

    /// Game `g` large at once from its small picture, which is here already:
    /// what is on the card sharpens it from the top down, so it never goes
    /// dark between two games. Once a game: nothing if it is begun.
    #[inline(never)]
    #[optimize(size)]
    fn soften(&mut self, g: u8, cx: &Ctx) {
        // One of the small picture's rows, its rim left out.
        const W: usize = CELL.0 as usize;
        const RIM: u32 = 2;
        const fn step(of: u16, to: u16) -> u32 {
            ((of as u32 - 2 * RIM - 1) << 16) / (to as u32 - 1)
        }
        const DX: u32 = step(CELL.0, HERO.w);
        const DY: u32 = step(CELL.1, HERO.h);
        let Some(pics) = cx.pics else { return };
        if self.large.as_ref().is_some_and(|l| l.game == g) {
            return;
        }
        let Some([Some(middle), Some(left), Some(right)]) = self.thumb(g).map(|t| t.pics) else {
            return;
        };
        self.begin(g, pics);
        let Some(l) = &mut self.large else { return };
        let row = |y: u32| {
            let mut out = [0u32; W];
            let y = y as usize;
            let side = usize::from(SIDE);
            let half = usize::from(middle.w);
            pics.read(middle, |px| {
                for (o, w) in out[side..]
                    .as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .zip(&px[y * half..(y + 1) * half])
                {
                    *o = [wide(*w as u16), wide((*w >> 16) as u16)];
                }
            });
            for (p, x) in [(left, 0), (right, W - side)] {
                pics.read(p, |px| {
                    out[x..x + side].copy_from_slice(&px[y * side..(y + 1) * side]);
                });
            }
            out
        };
        // Each of its rows: two of the small one's mixed and shaded while it
        // is still narrow, then spread; a pixel of the large one is one mix.
        let steps: [(u8, u8); HERO.w as usize] = core::array::from_fn(|x| {
            let u = x as u32 * DX;
            ((u >> 16) as u8 + RIM as u8, (u >> 8) as u8)
        });
        let paint = |r: &Rect, side: bool, out: &mut [u32]| {
            let half = usize::from(if side { r.w } else { r.w / 2 });
            let mut from = u32::MAX;
            let (mut a, mut b) = ([0; W], [0; W]);
            for (y, out) in (r.y..r.bottom()).zip(out.chunks_exact_mut(half)) {
                let v = u32::from(y) * DY;
                if v >> 16 != from {
                    from = v >> 16;
                    a = row(from + RIM);
                    b = row((from + RIM + 1).min(u32::from(CELL.1) - 1));
                }
                let (v, dark) = (v >> 8 & 0xFF, u32::from(shade(y)));
                let mut narrow = [0u32; W];
                for ((n, a), b) in narrow.iter_mut().zip(&a).zip(&b) {
                    *n = blend(blend(*a, *b, v), NIGHT, dark);
                }
                let at = |x: u16| {
                    let (i, u) = steps[usize::from(x)];
                    let i = usize::from(i).min(W - 2);
                    blend(narrow[i], narrow[i + 1], u.into())
                };
                if side {
                    for (x, o) in (r.x..).zip(out) {
                        *o = cornered(at(x), (x, y), (HERO.w, HERO.h), ROUND);
                    }
                } else {
                    for (x, o) in (r.x..).step_by(2).zip(out) {
                        *o = pack(at(x), x, y) | pack(at(x + 1), x + 1, y) << 16;
                    }
                }
            }
        };
        let mut all = true;
        for (k, (r, p)) in PARTS.iter().zip(l.pics).enumerate() {
            all &= p.is_some_and(|p| pics.write(p, |out| paint(r, k > 0, out)));
        }
        l.soft = all;
    }

    /// Pictures another program took while the page was away: read again.
    pub fn heal(&mut self, cx: &Ctx) {
        // (once a second, as the films': each picture asked for is one
        // opened to the app and shut again, some sixty of them a tick)
        if cx.ms.wrapping_sub(self.healed_at) < 1000 {
            return;
        }
        self.healed_at = cx.ms;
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
        for t in &mut self.thumbs {
            let one = |t: &Thumb| t.pics.iter().chain([&t.mini]).flatten().any(gone);
            if t.as_ref().is_some_and(one) {
                drop_thumb(t, pics);
            }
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

/// `t`'s slots given back (one gone already is nobody's to give).
#[inline(never)]
#[optimize(size)]
fn drop_thumb(t: &mut Option<Thumb>, pics: &rp_app::Pics) {
    if let Some(t) = t.take() {
        for p in t.pics.into_iter().chain([t.mini]).flatten() {
            pics.free(p);
        }
    }
}

/// What a large picture goes dark with under its words.
const NIGHT: Argb = 0xFF06_070A;
/// The shine on the glass, the rim round it.
const SHINE: (Argb, u8) = (0xFFFF_FFFF, 20);
const RIM_LIGHT: (Argb, u8) = (0xFFE1_E6EC, 190);

/// How dark a large picture is in row `y`: at the top and over the foot,
/// where its words are.
const fn shade(y: u16) -> u8 {
    let v = match y {
        0..40 => (40 - y) * 150 / 40,
        160.. => (y - 160) * 215 / 66,
        _ => 0,
    };
    if v > 215 { 215 } else { v as u8 }
}

/// `a` to `b`, `s` of 255 of the way: two colors a multiply.
const fn blend(a: Argb, b: Argb, s: u32) -> Argb {
    let s = s + (s >> 7);
    let rb = (a & 0xFF_00FF) * (256 - s) + (b & 0xFF_00FF) * s;
    let g = (a >> 8 & 0xFF) * (256 - s) + (b >> 8 & 0xFF) * s;
    0xFF00_0000 | rb >> 8 & 0xFF_00FF | g & 0xFF00
}

/// A pixel at 16 bits, dithered for its place.
fn pack(c: Argb, x: u16, y: u16) -> u32 {
    let (r, g, b) = ((c >> 16) as u8, (c >> 8) as u8, c as u8);
    u32::from(to565(r, g, b, usize::from(x), usize::from(y)))
}

/// A picture's pixels under the card's glass, as he picked it: the shine
/// down its left, slanted, a thin rim, and the large one's darkness.
///
/// Rule 0. A renderer runs its shader for every pixel, and so did ours: two
/// mixes, two divisions and four calls each, about 900 cycles, so a strip of
/// the large picture took 19 ms on the X51v and the small ones 13 ms each.
/// But the picture has 16 bits a pixel, and in one row the glass does one of
/// two things to a color: both are worked out for each of a channel's 32 or
/// 64 values once, and a pixel is three look-ups.
struct Glass {
    of: (u16, u16),
    dark: bool,
    /// The shade the tables are for.
    made: Option<u8>,
    /// Under the shine, and past it: red, green, blue.
    tables: [([u32; 32], [u32; 64], [u32; 32]); 2],
}

impl Glass {
    const fn new(of: (u16, u16), dark: bool) -> Self {
        Self {
            of,
            dark,
            made: None,
            tables: [([0; 32], [0; 64], [0; 32]); 2],
        }
    }

    /// Color `c` in a row this dark, at the rim or not.
    fn one(c: Argb, shine: bool, rim: bool, dark: u8) -> Argb {
        let c = if shine {
            kit::mix(c, SHINE.0, SHINE.1)
        } else {
            c
        };
        let c = if rim {
            kit::mix(c, RIM_LIGHT.0, RIM_LIGHT.1)
        } else {
            c
        };
        kit::mix(c, NIGHT, dark)
    }

    #[inline(never)]
    #[optimize(size)]
    fn make(&mut self, dark: u8) {
        if self.made == Some(dark) {
            return;
        }
        self.made = Some(dark);
        for (k, (r, g, b)) in self.tables.iter_mut().enumerate() {
            for i in 0..64u16 {
                let half = i / 2;
                let c = Self::one(wide(half << 11 | i << 5 | half), k == 0, false, dark);
                g[usize::from(i)] = c & 0xFF00;
                r[usize::from(half)] = c & 0xFF_0000;
                b[usize::from(half)] = c & 0xFF;
            }
        }
    }

    /// The rows `rows` of the part `r` painted into `out`, which begins at
    /// row `top`; `row`: the picture's own, two bytes a pixel. A `side` has
    /// a word a pixel and round corners, the middle two pixels a word.
    ///
    /// One copy of it for the large, the small and the enlarged (7 KB less
    /// than one each): `row` is asked once a row.
    #[inline(never)]
    fn lay<'p>(
        &mut self,
        out: &mut [u32],
        r: Rect,
        side: bool,
        (top, rows): (u16, core::ops::Range<u16>),
        row: &dyn Fn(u16) -> &'p [[u8; 2]],
    ) {
        let (w, h) = self.of;
        let long = usize::from(if side { r.w } else { r.w / 2 });
        let skip = usize::from(rows.start - top);
        for (y, out) in rows.zip(out.chunks_exact_mut(long).skip(skip)) {
            let dark = if self.dark { shade(y) } else { 0 };
            self.make(dark);
            let from = row(y);
            // (the shine's edge is slanted)
            let edge = u32::from(w) * (635 - 328 * u32::from(y) / u32::from(h)) / 1024;
            let level = y == 0 || y == h - 1;
            let at = |x: u16| {
                let c = u16::from_le_bytes(from[usize::from(x)]);
                let shine = u32::from(x) < edge;
                if level || x == 0 || x == w - 1 {
                    return Self::one(wide(c), shine, true, dark);
                }
                let (r, g, b) = &self.tables[usize::from(!shine)];
                let c = usize::from(c);
                0xFF00_0000 | r[c >> 11] | g[c >> 5 & 63] | b[c & 31]
            };
            if side {
                let round = y < ROUND || y >= h - ROUND;
                for (x, o) in (r.x..).zip(out) {
                    let c = at(x);
                    *o = if round {
                        cornered(c, (x, y), (w, h), ROUND)
                    } else {
                        c
                    };
                }
            } else {
                for (x, o) in (r.x..).step_by(2).zip(out) {
                    *o = pack(at(x), x, y) | pack(at(x + 1), x + 1, y) << 16;
                }
            }
        }
    }
}

/// The small picture `row` smaller still, for the foot: each pixel the mean
/// of those under it, weighed by how much of each is.
#[inline(never)]
fn shrink<'p>(out: &mut [u32], row: &dyn Fn(u16) -> &'p [[u8; 2]]) {
    const TALL: u32 = CELL.1 as u32;
    const OF: u32 = MINI.1 as u32;
    const CUT: u32 = (CELL.0 as u32 * OF - MINI.0 as u32 * TALL) / 2;
    /// The first pixel under the span from `v` on, and how much of each.
    const fn span(v: u32) -> (u16, [u32; 3]) {
        let (first, end) = (v / OF, v + TALL);
        let mut much = [0; 3];
        let mut k = 0;
        while k < 3 {
            let (a, b) = ((first + k) * OF, (first + k + 1) * OF);
            let (a, b) = (if a > v { a } else { v }, if b < end { b } else { end });
            much[k as usize] = b.saturating_sub(a);
            k += 1;
        }
        (first as u16, much)
    }
    let across: [_; MINI.0 as usize] = core::array::from_fn(|x| span(x as u32 * TALL + CUT));
    for (y, out) in (0..MINI.1).zip(out.chunks_exact_mut(MINI.0.into())) {
        let (first, tall) = span(u32::from(y) * TALL);
        let edge = u32::from(MINI.0) * (635 - 328 * u32::from(y) / u32::from(MINI.1)) / 1024;
        let level = y == 0 || y == MINI.1 - 1;
        for ((x, o), (from, wide_of)) in (0u16..).zip(out).zip(&across) {
            let mut sum = [0u32; 3];
            for (py, t) in (first..).zip(tall).filter(|p| p.1 > 0) {
                let line = row(py);
                for (px, w) in (usize::from(*from)..).zip(wide_of).filter(|p| *p.1 > 0) {
                    let (c, n) = (wide(u16::from_le_bytes(line[px])), t * w);
                    sum[0] += (c >> 16 & 0xFF) * n;
                    sum[1] += (c >> 8 & 0xFF) * n;
                    sum[2] += (c & 0xFF) * n;
                }
            }
            let [r, g, b] = sum.map(|s| s / (TALL * TALL));
            let c = 0xFF00_0000 | r << 16 | g << 8 | b;
            let rim = level || x == 0 || x == MINI.0 - 1;
            let c = if u32::from(x) < edge || rim {
                Glass::one(c, u32::from(x) < edge, rim, 0)
            } else {
                c
            };
            *o = cornered(c, (x, y), MINI, PILL);
        }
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

/// The focus's ring round a picture, following its round corners.
fn ring(f: &mut Frame, r: Rect) {
    const CUT: u16 = 5;
    let r = Rect::new(r.x - 2, r.y - 2, r.w + 4, r.h + 4);
    let (x1, y1) = (r.right() - 1, r.bottom() - 1);
    let mut dab = |x: u16, y: u16, w: u16, h: u16| {
        f.push(Cmd::Tint {
            r: Rect::new(x, y, w, h),
            color: kit::FOCUS,
        });
    };
    for y in [r.y, y1 - 1] {
        dab(r.x + CUT, y, r.w - 2 * CUT, 2);
    }
    for x in [r.x, x1 - 1] {
        dab(x, r.y + CUT, 2, r.h - 2 * CUT);
    }
    for k in 1..CUT - 1 {
        let (a, b) = (k, CUT - 1 - k);
        for (x, y) in [
            (r.x + a, r.y + b),
            (x1 - a - 1, r.y + b),
            (r.x + a, y1 - b),
            (x1 - a - 1, y1 - b),
        ] {
            dab(x, y, 2, 1);
        }
    }
}

/// A name's strip, its ends round: strips of one opaque color laid over each
/// other, so it takes no picture's slot (a disc's shape is too big for one
/// this low).
///
/// Iterate: it was a strip for each row its ends are round in, nine for a
/// name, and with eighteen names in view the frame was full before the page
/// was drawn (games5 on the X51v: 218 of the page's kept, the rest gone).
/// The rounder the row, the narrower and the taller its strip: four give the
/// very same pixels.
fn pill(f: &mut Frame, r: Rect, color: Argb) {
    for (k, cut) in [(0, 4), (1, 2), (2, 1), (4, 0)] {
        f.push(Cmd::Tint {
            r: Rect::new(r.x + cut, r.y + k, r.w - 2 * cut, r.h - 2 * k),
            color,
        });
    }
}

/// Where games show their frame rate (`rp_app::system::OLD_GAMES_FPS`).
fn fps_place(cx: &Ctx) -> u8 {
    let mut b = [0];
    rp_app::menu::load(cx, rp_app::system::OLD_GAMES_FPS, &mut b);
    b[0]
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
                let title: &[u8] = if self.shelf.looking() {
                    b"Looking for games"
                } else {
                    b"No games yet"
                };
                kit::centred(f, s, s.y + 132, cx.fonts.title, TEXT, title);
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
                kit::centred(f, s, s.y + 166, cx.fonts.ui, TEXT, b"Tap a game below");
            }
        }
        self.ready_keys(f, cx);
        self.s.panel(f, cx, FOOT);
        for (k, g) in self.shelf.four().into_iter().flatten().enumerate() {
            let r = Rect::new(FOOT.x + 10 + k as u16 * 84, FOOT.y + 8, MINI.0, MINI.1);
            let h = Hit::Game(g);
            self.s.spot_at(r, h);
            let Some(s) = self.s.screen(r) else { continue };
            if let Some(pic) = self.shelf.thumb(g).and_then(|t| t.mini) {
                let (x, y) = (s.x, s.y as i16);
                f.push(Cmd::Pic { x, y, pic });
                self.pressed(f, h, s);
            } else {
                kit::key(f, cx, s, self.s.state(h));
                self.game_icon(f, cx, g, s.x + 15, i32::from(s.y) + 6);
            }
            self.native(
                f,
                cx,
                g,
                kit::Rise::Icon48,
                s.x + s.w / 2,
                s.bottom().into(),
            );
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
        if !bare {
            self.shelf.soften(g, cx);
        }
        if bare {
            self.s.panel(f, cx, HERO);
        }
        let (strong, soft) = if bare { (TEXT, TEXT) } else { (PALE, PALE_DIM) };
        if let Some(s) = self.s.screen(HERO).filter(|s| s.h == HERO.h) {
            match &self.shelf.large {
                Some(l) if l.game == g && (l.soft || l.rows == HERO.h) => {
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
                .is_some_and(|l| l.game == g && (l.soft || l.rows > 0));
            let over: &[u8] = if come && self.shelf.left & 1 << g != 0 {
                b"WHERE YOU LEFT OFF"
            } else if (come || bare) && self.shelf.cannot(g).is_none() {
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
            self.native(f, cx, g, kit::Rise::Card, s.x + s.w / 2, s.bottom().into());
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

    /// A game made for RetroPane has its sunrise under its card (R1459),
    /// whose lower edge has its middle at `x`, `y`; an old program has none.
    #[inline(never)]
    #[optimize(size)]
    fn native(&self, f: &mut Frame, cx: &Ctx, g: u8, rise: kit::Rise, x: u16, y: i32) {
        if self.shelf.by_hand(g).is_none() {
            kit::sunrise(f, cx, rise, x, y);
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

    /// A picture's own answer to the pen and the D-pad: darker while it is
    /// down, the ring round it as on any key.
    fn pressed(&self, f: &mut Frame, h: Hit, r: Rect) {
        if self.s.down == Some(h) {
            f.tint(r, kit::keep(0x3000_0000));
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
        let hero = self.shelf.hero();
        for (k, &g) in (0u16..).zip(&games[..usize::from(n)]) {
            // (reached where it is going, drawn where it is)
            self.s.spot_at(place(k, at), Hit::Game(g));
            let r = self.shelf.gliding(g, place(k, at), self.ms);
            // The one that is large on the page, as he left it, and the
            // first one found, which DONE takes.
            let mark = if self.shelf.typed.get().is_empty() {
                hero == Some(g)
            } else {
                k == 0
            };
            self.one_game(f, cx, g, r, mark && self.s.fsel.is_none());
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

    /// Game `g`'s picture, or its own icon where it has none, at `r` on the
    /// page, its name under it; `mark`: ringed.
    #[optimize(size)]
    fn one_game(&mut self, f: &mut Frame, cx: &Ctx, g: u8, r: Rect, mark: bool) {
        // (its name's strip too)
        let Some(s) = self.s.screen(Rect::new(r.x, r.y, r.w, r.h + 24)) else {
            return;
        };
        let y = i32::from(VIEW.y) + i32::from(r.y) - self.s.list.offset();
        let name = Text::<TITLE>::of(self.shelf.name(g));
        let name = name.get();
        if let Some(s) = self.s.screen(r) {
            let small = self.shelf.thumb(g).map(|t| t.pics);
            if let Some(pics) = small {
                let y = i16::try_from(y).unwrap_or(i16::MAX);
                for (k, (part, p)) in SMALLS.iter().zip(pics).enumerate() {
                    let Some(pic) = p else { continue };
                    let x = r.x + part.x;
                    f.push(if k == 0 {
                        Cmd::Pic16 { x, y, pic }
                    } else {
                        Cmd::Pic { x, y, pic }
                    });
                }
                self.pressed(f, Hit::Game(g), s);
            } else {
                kit::key(f, cx, s, self.s.state(Hit::Game(g)));
                self.game_icon(f, cx, g, r.x + (r.w - FACE) / 2, y + 18);
            }
            if mark && s.h == r.h {
                ring(f, s);
            }
            self.native(f, cx, g, kit::Rise::Card, r.x + r.w / 2, y + i32::from(r.h));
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
            pill(f, strip, kit::keep(glass));
            kit::centred(f, strip, strip.y + 15, cx.fonts.ui, TEXT, name);
        }
    }

    /// From one of the page's scenes to another, `cell` the small picture
    /// its large one grows out of or goes into.
    fn games_to(&mut self, to: Scene, cell: Option<Rect>) -> Reply {
        let out = to == Scene::Left;
        let still = !self.sys.motion.moves(rp_app::system::Cause::Hand);
        // (the field coming or going moves every tile: they glide there)
        let slide = matches!(
            (self.shelf.scene, to),
            (Scene::All, Scene::Find) | (Scene::Find, Scene::All)
        );
        let from = self.shelf.placed(self.s.list.offset());
        self.shelf.glide = (slide && !still).then_some(Glide { from, at: self.ms });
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
        if self.shelf.moves() || self.shelf.glide.is_some() {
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

    /// Game `g` tapped among the others: it is the large one now, its
    /// picture growing out of its tile (the approved picture's way). A tap on
    /// that, or Play, starts it.
    pub(super) fn games_show(&mut self, g: u8) -> Reply {
        let cell = self.s.spots.find(Hit::Game(g)).and_then(|r| {
            let y = i32::from(VIEW.y) + i32::from(r.y) - self.s.list.offset();
            let y = u16::try_from(y).ok()?;
            Some(Rect { y, ..r }).filter(|r| r.bottom() <= self.games_view().bottom())
        });
        self.shelf.held_at = None;
        if self.shelf.scene == Scene::Left && self.shelf.count() == 1 {
            return self.games_pick(g);
        }
        self.shelf.picked = Some(g);
        self.games_to(Scene::Left, cell)
    }

    /// Game `g` played: it starts, or a message says why it can't, over the
    /// page as it is. Nothing of it is begun before that is known.
    pub(super) fn games_pick(&mut self, g: u8) -> Reply {
        if self.shelf.cannot(g).is_none() {
            return Reply::Open(match self.shelf.by_hand(g) {
                Some(a) => Place::OldGame(a.p.number),
                None => Place::Game(g),
            });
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
                    Some(g) => self.games_show(g),
                    None => self.games_to(Scene::All, None),
                };
            }
        }
        let from = self.shelf.placed(self.s.list.offset());
        self.shelf.typed = Text::of(&b[..n]);
        self.s.list.top();
        self.s.fsel = None;
        if self.shelf.scene == Scene::Find && self.sys.motion.moves(rp_app::system::Cause::Hand) {
            self.shelf.glide = Some(Glide { from, at: self.ms });
            return Reply::Animate;
        }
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
    pub(super) fn games_menu_of(&mut self, g: u8, holding: bool) -> Reply {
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
            Answer::Picked(rp_app::menu::Pick::Action(1)) => {
                // (right, left, off, and round; the menu stays, to be seen)
                let next = (fps_place(cx) + 1) % 3;
                let _ = rp_app::menu::save(cx, rp_app::system::OLD_GAMES_FPS, &[next]);
                self.game_menu.open();
                Some(Reply::Redraw)
            }
            Answer::Picked(rp_app::menu::Pick::Action(2)) => Some(self.games_to(Scene::Find, None)),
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
            let n = join(&mut b, &[b"Hide ", self.shelf.name(self.shelf.menu_of)]);
            let take = rp_app::menu::Action::new(&b[..n], b"Add a game shows it again");
            let find = rp_app::menu::Action::new(b"Find a game", b"By a letter of its name");
            let word: &[u8] = match fps_place(cx) {
                rp_app::system::FPS_RIGHT => b"Frame rate: right",
                rp_app::system::FPS_LEFT => b"Frame rate: left",
                _ => b"Frame rate: off",
            };
            let fps = rp_app::menu::Action::new(word, b"In every game: right, left or off");
            let rows = [take, fps, find];
            let n = 2 + usize::from(self.shelf.by_keys);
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

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec;
    use std::vec::Vec;

    /// A pixel as every one was painted until 2026-12-30: the picture he
    /// picked the glass in.
    fn was(c: Argb, (x, y): (u16, u16), (w, h): (u16, u16), dark: bool) -> Argb {
        let edge = u32::from(w) * (635 - 328 * u32::from(y) / u32::from(h)) / 1024;
        let mut c = c;
        if u32::from(x) < edge {
            c = kit::mix(c, 0xFFFF_FFFF, 20);
        }
        if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
            c = kit::mix(c, 0xFFE1_E6EC, 190);
        }
        let shade = match y {
            _ if !dark => 0,
            0..40 => (40 - y) * 150 / 40,
            160.. => ((y - 160) * 215 / 66).min(215),
            _ => 0,
        };
        kit::mix(c, 0xFF06_070A, shade as u8)
    }

    fn picture(n: usize) -> Vec<[u8; 2]> {
        let mut v = 7u32;
        let mut next = || {
            v = v.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((v >> 16) as u16).to_le_bytes()
        };
        (0..n).map(|_| next()).collect()
    }

    /// The tables paint what the sums did, to the pixel: the two sizes, the
    /// middle and the sides, whole and in strips.
    #[test]
    fn the_glass_by_tables_is_the_glass_by_sums() {
        for ((w, h), dark, parts) in [(CELL, false, &SMALLS), ((HERO.w, HERO.h), true, &PARTS)] {
            let px = picture(usize::from(w) * usize::from(h));
            let row = |y: u16| &px[usize::from(y) * usize::from(w)..][..usize::from(w)];
            let mut glass = Glass::new((w, h), dark);
            for (k, r) in parts.iter().enumerate() {
                let long = if k == 0 { r.w / 2 } else { r.w };
                let mut out = vec![0; usize::from(long) * usize::from(r.h)];
                let mut from = 0;
                while from < h {
                    let to = (from + STRIP).min(h);
                    glass.lay(&mut out, *r, k > 0, (0, from..to), &row);
                    from = to;
                }
                for y in 0..h {
                    for x in r.x..r.x + r.w {
                        let c = wide(u16::from_le_bytes(row(y)[usize::from(x)]));
                        let c = was(c, (x, y), (w, h), dark);
                        let at = usize::from(y) * usize::from(long);
                        if k == 0 {
                            let got = out[at + usize::from((x - r.x) / 2)] >> (16 * (x & 1));
                            assert_eq!(got & 0xFFFF, pack(c, x, y), "{x} {y}");
                        } else {
                            let want = cornered(c, (x, y), (w, h), ROUND);
                            assert_eq!(out[at + usize::from(x - r.x)], want, "{x} {y}");
                        }
                    }
                }
            }
        }
    }

    /// The foot's small ones too.
    #[test]
    fn the_small_ones_are_the_means_they_were() {
        let (side, of) = (u32::from(CELL.1), u32::from(MINI.1));
        let cut = (u32::from(CELL.0) * of - u32::from(MINI.0) * side) / 2;
        let px = picture(CELL_BYTES / 2);
        let row = |y: u16| &px[usize::from(y) * usize::from(CELL.0)..][..usize::from(CELL.0)];
        let mut out = vec![0; usize::from(MINI.0) * usize::from(MINI.1)];
        shrink(&mut out, &row);
        for (i, got) in out.iter().enumerate() {
            let (x, y) = (i as u16 % MINI.0, i as u16 / MINI.0);
            let (ax, ay) = (u32::from(x) * side + cut, u32::from(y) * side);
            let mut sum = [0u32; 3];
            for py in ay / of..(ay + side).div_ceil(of) {
                let tall = (ay + side).min((py + 1) * of) - ay.max(py * of);
                for px in ax / of..(ax + side).div_ceil(of) {
                    let n = tall * ((ax + side).min((px + 1) * of) - ax.max(px * of));
                    let c = wide(u16::from_le_bytes(row(py as u16)[px as usize]));
                    for (s, by) in sum.iter_mut().zip([16, 8, 0]) {
                        *s += (c >> by & 0xFF) * n;
                    }
                }
            }
            let [r, g, b] = sum.map(|s| s / (side * side));
            let c = was(r << 16 | g << 8 | b, (x, y), MINI, false);
            assert_eq!(*got, cornered(c, (x, y), MINI, PILL), "{x} {y}");
        }
    }
}
