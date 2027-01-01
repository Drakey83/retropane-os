//! File Explorer (R1352; the owner's pick D of 2026-12-28, "One list
//! first"): the cards' folders and files, ten rows a page, two folders side
//! by side, or a search over every card.
//!
//! Iterate, don't imitate (rule 0; docs/design/files-rule0.md): Windows
//! Mobile showed one folder, its name cut to make room for nothing, and read
//! the whole of it before the first row; to pick three files the stylus had
//! to be dragged over them. Ours shows the first rows as they come, a box on
//! every row, the size, the day and what a folder holds beside each name,
//! and goes back into a folder without asking the card again. It names no
//! path to anyone: each row carries the ticket that opens it (ADR-0045).

#![no_std]
#![forbid(unsafe_code)]

use art::Art;
use hunt::{Hunt, Only};
use rp_app::door::{self, Ask, CARDS, Card, Edit, Row, Rows, State as Slot, Ticket, When};
use rp_app::kit::{self, DIM, KeyState, TEXT};
use rp_app::menu::{self, Action, Menu, Setting};
use rp_app::scroll::{self, List};
use rp_app::synced::Synced;
use rp_app::system::Place;
use rp_app::{
    Argb, Cmd, Ctx, Event, Field, Frame, Key, MARGIN, NetAsk, Program, Rect, Reply, Text, WIDE,
    words,
};
use shelf::{By, Shelf, Sort, State};
use work::{End, Kind, Stage, Work};

#[allow(missing_docs)] // (the icons' numbers, named for what they show)
pub mod art;
pub mod hunt;
pub mod kinds;
pub mod say;
pub mod shelf;
pub mod work;

/// The app's tint: the glass folders' teal.
pub const TINT: Argb = kit::tint::FILES;
const NAME: &[u8] = b"File Explorer";

/// The app's settings (`menu::load`), a byte each.
const SETTINGS: [Setting; 3] = [
    Setting {
        section: b"OPENING",
        word: b"Opens with",
        options: &[b"One list", b"Two panes"],
        tone: false,
    },
    Setting {
        section: b"LISTS",
        word: b"Sort by",
        options: &SORTS,
        tone: false,
    },
    Setting {
        section: b"LISTS",
        word: b"Hidden files",
        options: &[b"Off", b"On"],
        tone: false,
    },
];
const SORTS: [&[u8]; 4] = [b"Name", b"Size", b"Date", b"Kind"];
const BYS: [By; 4] = [By::Name, By::Size, By::Date, By::Kind];

/// The places, in their keys' order.
const PLACES: [(&[u8], &[u8]); 4] = [
    (b"Axim", b"Axim"),
    (b"SD", b"SD Card"),
    (b"CF", b"CF Card"),
    (b"PC", b"PC"),
];
const PC: u8 = 3;
/// Whether each place has files to show yet: one that hasn't gets no key
/// (the pick of 2026-12-28), and has it back, in its place, once its line
/// here says so. The Axim's own memory: R6, R21. The PC: R1361.
const WORKS: [bool; 4] = [false, true, true, false];

/// The three dots' rows shown: the last, a PC's folder, once the PC works.
const ACTIONS: usize = if WORKS[PC as usize] { 7 } else { 6 };

/// The places with a key, in order.
fn places() -> impl Iterator<Item = usize> + Clone {
    (0..PLACES.len()).filter(|&i| WORKS[i])
}

/// The key of the `k`th of `n` places along the top.
#[must_use]
pub fn place_key(n: usize, k: usize) -> Rect {
    kit::chip(Rect::new(MARGIN, 118, WIDE, 34), n, k)
}
const TOOLS: [&[u8]; 5] = [b"COPY", b"MOVE", b"RENAME", b"DELETE", b"NEW"];
const KINDS: [Kind; 5] = [
    Kind::Copy,
    Kind::Move,
    Kind::Rename,
    Kind::Delete,
    Kind::New,
];
const FOUND_KEYS: [&[u8]; 3] = [b"OPEN", b"SHOW FOLDER", b"COPY"];
const CHIPS: [&[u8]; 4] = [b"ALL", b"MUSIC", b"PICTURES", b"DOCS"];
const TABS: [&[u8]; 3] = [b"One list", b"Two panes", b"Search"];

/// What the keys that change a card say while writing is off (ADR-0045
/// rule 12).
const NO_WRITING: &[u8] = b"Changing files is switched off for now";

/// How long a row is held for its menu, in milliseconds (the desktop's own).
const HOLD: u32 = 500;
/// A row's height: ten to a page.
const ROW: u16 = 32;
/// A found thing's: its name, and where it lies under it.
const FOUND: u16 = 54;
/// The folders a pane goes down into.
const DEEP: usize = 20;
/// A folder that couldn't be counted: nothing said of it.
const UNCOUNTED: u32 = u32::MAX - 1;

/// The app's three views.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    One,
    Two,
    Search,
}

/// What the stylus and the D-pad reach.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    More,
    Place(u8),
    Head(u8),
    /// Pane, row.
    Row(u8, u16),
    Pick(u8, u16),
    /// A pane's own line: the folder above.
    Up(u8),
    Tool(u8),
    Tab(u8),
    Typing,
    Only(u8),
    Found(u16),
}

/// What was asked and is not answered yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Out {
    Cards,
    List(Ticket),
    Hunt,
    /// A folder's row counted: the folder it is in, its own ticket.
    Count(Ticket, Ticket),
    Open,
    /// The thing sent to the desktop.
    Desk,
    Pc,
    /// Whether files may be changed at all.
    May,
    /// A step of a change.
    Edit,
}

/// A folder on the way down.
#[derive(Clone, Copy)]
struct Step {
    ticket: Ticket,
    name: Text<48>,
    /// Where its list stood when the next was opened.
    top: i32,
}

/// One list of a folder.
struct Pane {
    /// Which of [`PLACES`].
    place: u8,
    path: [Step; DEEP],
    n: usize,
    list: List,
    /// The rows on the screen.
    shown: (u16, u16),
}

const STEP: Step = Step {
    ticket: Ticket([0; door::TICKET]),
    name: Text::EMPTY,
    top: 0,
};

impl Pane {
    const fn new(place: u8) -> Self {
        let mut list = List::new();
        list.fades = true;
        Self {
            place,
            path: [STEP; DEEP],
            n: 0,
            list,
            shown: (0, 0),
        }
    }

    fn folder(&self) -> Option<&Step> {
        self.path.get(self.n.checked_sub(1)?)
    }

    fn ticket(&self) -> Option<Ticket> {
        self.folder().map(|s| s.ticket)
    }

    const fn card(&self) -> Option<usize> {
        match self.place {
            1 => Some(0),
            2 => Some(1),
            _ => None,
        }
    }

    fn go(&mut self, place: u8) {
        (self.place, self.n) = (place, 0);
        self.list.top();
    }

    fn down(&mut self, ticket: Ticket, name: &[u8]) -> bool {
        if self.n == DEEP {
            return false;
        }
        if let Some(k) = self.n.checked_sub(1) {
            self.path[k].top = self.list.offset();
        }
        self.path[self.n] = Step {
            ticket,
            name: Text::of(name),
            top: 0,
        };
        self.n += 1;
        self.list.top();
        true
    }

    fn up(&mut self) -> bool {
        if self.n < 2 {
            return false;
        }
        self.n -= 1;
        self.list.top();
        true
    }
}

/// What the Properties page shows.
#[derive(Clone, Copy)]
struct Facts {
    name: Text<96>,
    place: Text<96>,
    kind: &'static [u8],
    size: Text<40>,
    when: When,
    attrs: u8,
}

/// The app's own pages over its lists.
#[derive(Clone, Copy)]
#[allow(clippy::large_enum_variant)] // (one, in the app's own room)
enum Page {
    Menu(menu::Pick),
    Facts(Facts),
}

/// The app.
pub struct Files {
    shelf: Shelf,
    hunt: Hunt,
    tab: Tab,
    panes: [Pane; 2],
    /// The pane being worked in.
    at: usize,
    cards: [Card; CARDS],
    /// The cards are to be asked after, and were at least once.
    look: bool,
    known: bool,
    /// Whether the PC is there, once asked.
    pc: Option<bool>,
    ask_pc: bool,
    /// Answers since a card's free space began to be counted; 0: known.
    counting: u8,
    opening: Option<(Ticket, Text<48>)>,
    /// What is sent to the desktop.
    sending: Option<(Ticket, Text<48>)>,
    /// The steps of a change since the page was last drawn for one.
    quiet: u8,
    /// What is being changed on the cards; whether the shell lets it be,
    /// once asked.
    work: Work,
    may: Option<bool>,
    out: Option<Out>,
    sort: Sort,
    /// The words looked for, as typed.
    typed: [u8; 32],
    typed_n: usize,
    /// The search's folder has more to come.
    hunting: bool,
    only: usize,
    typing: bool,
    found: List,
    /// The found thing chosen.
    sel: Option<u16>,
    /// Said under the title until the next touch.
    said: Text<64>,
    minute: u16,
    art: Art,
    hits: kit::Hits<Hit, 64>,
    focus: kit::Focus,
    /// The target the D-pad goes to once it is drawn.
    want: Option<Hit>,
    /// What the pen went down on, and that row's own ticket: rows still
    /// come in above it.
    down: Option<(Hit, Option<Ticket>)>,
    /// When it went down.
    down_at: u32,
    menu: Menu,
    page: Option<Page>,
    prefs: [u8; SETTINGS.len()],
    prefs_read: bool,
    set_rows: [Rect; SETTINGS.len()],
    set_focus: Option<usize>,
}

macro_rules! files_start {
    ($($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Files {
            shelf: @with Shelf::new_in,
            hunt: @with Hunt::new_in,
            tab: Tab::One,
            panes: [Pane::new(1), Pane::new(2)],
            at: 0,
            cards: [Card::NONE; CARDS],
            look: true,
            known: false,
            pc: None,
            ask_pc: false,
            counting: 0,
            opening: None,
            sending: None,
            work: @with Work::new_in,
            quiet: 0,
            may: None,
            out: None,
            sort: Sort { by: By::Name, back: false, hidden: false },
            typed: [0; 32],
            typed_n: 0,
            hunting: false,
            only: 0,
            typing: false,
            found: {
                let mut l = List::new();
                l.fades = true;
                l
            },
            sel: None,
            said: Text::EMPTY,
            minute: 0,
            art: Art::new(),
            hits: kit::Hits::new(),
            focus: kit::Focus::default(),
            want: None,
            down: None,
            down_at: 0,
            menu: Menu::new(),
            page: None,
            prefs: [0; SETTINGS.len()],
            prefs_read: false,
            set_rows: [Rect::new(0, 0, 0, 0); SETTINGS.len()],
            set_focus: None,
        })
    };
}

/// A thin line across a list.
fn line(f: &mut Frame, x: u16, y: i32, w: u16) {
    if let Ok(y) = u16::try_from(y) {
        f.push(Cmd::Tint {
            r: Rect::new(x, y, w, 1),
            color: kit::alpha(TEXT, 0x28),
        });
    }
}

/// The box a row is picked by.
fn tick(f: &mut Frame, x: u16, y: u16, on: bool) {
    for r in [
        Rect::new(x, y, 16, 1),
        Rect::new(x, y + 15, 16, 1),
        Rect::new(x, y + 1, 1, 14),
        Rect::new(x + 15, y + 1, 1, 14),
    ] {
        f.push(Cmd::Tint {
            r,
            color: kit::alpha(TEXT, 0x90),
        });
    }
    if on {
        f.push(Cmd::Tint {
            r: Rect::new(x + 4, y + 4, 8, 8),
            color: TEXT,
        });
    }
}

/// Rows at a pane's foot its round corner takes.
const CORNER: u16 = 12;

/// Where a list of `content` px stands, `off` down it: a bar at the window's
/// right edge.
fn bar(f: &mut Frame, view: Rect, content: u32, off: i32) {
    if content <= u32::from(view.h) {
        return;
    }
    // (its way ends before the pane's round corner, which it stood past)
    let h = u32::from(view.h.saturating_sub(CORNER));
    let long = (h * h / content).max(16);
    let most = (content - u32::from(view.h)).max(1);
    let y = off.max(0).cast_unsigned().min(most) * (h - long) / most;
    f.push(Cmd::Tint {
        r: Rect::new(view.right() - 4, view.y + y as u16, 3, long as u16),
        color: kit::alpha(TEXT, 0x70),
    });
}

/// A row of word keys in `r`.
fn keys(f: &mut Frame, cx: &Ctx, r: Rect, words: &[&[u8]], on: Option<usize>) {
    for (i, w) in words.iter().enumerate() {
        kit::gel(f, cx, kit::chip(r, words.len(), i), w, on == Some(i));
    }
}

impl Files {
    /// The app, opened, made straight into `slot`.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        files_start!(slot,)
    }

    /// Straight to the settings page (Settings' YOUR APPS opened it).
    pub fn show_settings(&mut self) {
        self.show(menu::Pick::Settings);
    }

    fn show(&mut self, page: menu::Pick) {
        (self.page, self.set_focus) = (Some(Page::Menu(page)), None);
    }

    fn say(&mut self, words: &[u8]) -> Reply {
        self.said = Text::of(words);
        Reply::Redraw
    }

    fn read_prefs(&mut self, cx: &Ctx) {
        if core::mem::replace(&mut self.prefs_read, true) {
            return;
        }
        menu::load(cx, NAME, &mut self.prefs);
        self.use_prefs();
        if self.prefs[0] == 1 {
            self.tab = Tab::Two;
        }
    }

    fn use_prefs(&mut self) {
        let by = BYS[usize::from(self.prefs[1]) % BYS.len()];
        let back = self.sort.back && by == self.sort.by;
        self.sort = Sort {
            by,
            back,
            hidden: self.prefs[2] == 1,
        };
        self.sorted();
    }

    /// The panes' folders shown as the lists are sorted now.
    fn sorted(&mut self) {
        for p in &self.panes {
            if let Some(t) = p.ticket() {
                self.shelf.sort(&t, self.sort);
            }
        }
    }

    fn sort_by(&mut self, by: By, cx: &Ctx) -> Reply {
        self.sort.back = by == self.sort.by && !self.sort.back;
        self.sort.by = by;
        self.prefs[1] = BYS.iter().position(|b| *b == by).unwrap_or(0) as u8;
        let _ = menu::save(cx, NAME, &self.prefs);
        self.sorted();
        self.panes[self.at].list.top();
        Reply::Redraw
    }

    /// The panes on the screen.
    fn up_now(&self) -> &'static [usize] {
        match (self.tab, self.at) {
            (Tab::Search, _) => &[],
            (Tab::One, 0) => &[0],
            (Tab::One, _) => &[1],
            (Tab::Two, 0) => &[0, 1],
            (Tab::Two, _) => &[1, 0],
        }
    }

    fn held(&self) -> [Ticket; 2] {
        [0, 1].map(|p: usize| self.panes[p].ticket().unwrap_or(STEP.ticket))
    }

    /// The panes put on the cards as they are now: a card gone or changed for
    /// another starts at its root again.
    fn settle(&mut self) {
        for p in &mut self.panes {
            let Some(c) = p.card() else { continue };
            let card = &self.cards[c];
            if card.state != Slot::In {
                p.n = 0;
            } else if p.n == 0 || p.path[0].ticket != card.root {
                p.n = 0;
                p.down(card.root, PLACES[usize::from(p.place)].1);
            }
        }
    }

    /// The search begun, or gone on with, for the words as they are.
    fn search(&mut self) {
        let mut roots = [(STEP.ticket, &b""[..]); CARDS];
        let mut n = 0;
        for (c, p) in self.cards.iter().zip(&PLACES[1..]) {
            if c.state == Slot::In {
                roots[n] = (c.root, p.1);
                n += 1;
            }
        }
        let was = self.hunt.len();
        let words = &self.typed[..self.typed_n];
        let on = self
            .hunt
            .look(words, Only::ALL[self.only], self.sort.hidden, &roots[..n]);
        // (begun again: the folder being walked is the old search's)
        self.hunting &= on;
        self.sel = None;
        if !on || self.hunt.len() < was {
            self.found.top();
        }
    }

    /// The next question, the most wanted first: what was tapped, the pane
    /// being worked in, the other one, the search, and what the folders on
    /// the screen hold.
    fn next(&mut self) -> Option<(Out, Text<64>)> {
        if core::mem::take(&mut self.look) {
            return Some((Out::Cards, Ask::Cards.words()));
        }
        if let Some((t, _)) = self.opening {
            return Some((Out::Open, Ask::Open(t).words()));
        }
        if let Some((t, _)) = self.sending {
            return Some((Out::Desk, Ask::Desk(t).words()));
        }
        let held = self.held();
        for &p in self.up_now() {
            let (Some(t), Some(c)) = (self.panes[p].ticket(), self.panes[p].card()) else {
                continue;
            };
            let change = self.cards[c].change;
            if !self.shelf.has(&t, change) {
                self.shelf.begin(t, change, self.sort, &held);
                return Some((Out::List(t), Ask::List(0, t).words()));
            }
            self.shelf.sort(&t, self.sort);
            if self.shelf.state(&t) == Some(State::Coming) {
                return Some((Out::List(t), Ask::More(0).words()));
            }
        }
        if self.may.is_none() {
            // (to stop nothing changes nothing: it is let through, or not)
            return Some((Out::May, Edit::Stop.words()));
        }
        if let Some(e) = self.work.ask() {
            return Some((Out::Edit, e.words()));
        }
        if self.tab == Tab::Search {
            if self.hunting {
                return Some((Out::Hunt, Ask::More(1).words()));
            }
            if let Some(t) = self.hunt.dir() {
                return Some((Out::Hunt, Ask::List(1, t).words()));
            }
            return None;
        }
        for &p in self.up_now() {
            let pane = &self.panes[p];
            let Some(t) = pane.ticket() else { continue };
            for i in pane.shown.0..pane.shown.1 {
                let i = usize::from(i);
                if let Some((r, _)) = self.shelf.row(&t, i)
                    && r.folder()
                    && self.shelf.count(&t, i).is_none()
                {
                    let of = r.ticket;
                    return Some((Out::Count(t, of), Ask::Count(of).words()));
                }
            }
        }
        (1..u8::MAX)
            .contains(&self.counting)
            .then_some((Out::Cards, Ask::Cards.words()))
    }
}

// What is drawn.
impl Files {
    /// The line under the title.
    fn live(&self) -> Text<64> {
        if !self.said.is_empty() {
            return self.said;
        }
        if self.work.stage != Stage::Idle {
            return self.work.words();
        }
        let mut t = Text::EMPTY;
        if self.tab == Tab::Search {
            if self.typed_n == 0 {
                t.push(b"Every folder of both cards");
                return t;
            }
            say::number(&mut t, self.hunt.len() as u64);
            t.push(b" found");
            t.push(if self.hunt.going() {
                b", still looking"
            } else if self.hunt.cut {
                b", there are more: type more"
            } else if self.hunt.broken > 0 {
                b", some folders can't be read"
            } else {
                b" on the cards"
            });
            return t;
        }
        let p = &self.panes[self.at];
        if p.place == PC {
            // (its name is the title)
            t.push(match self.pc {
                None => b"Looking for it",
                Some(true) => b"Connected",
                Some(false) => b"Not connected",
            });
            return t;
        }
        if p.place == 0 {
            t.push(b"Its own memory");
            return t;
        }
        t.push(PLACES[usize::from(p.place)].1);
        let (Some(k), Some(c)) = (p.ticket(), p.card()) else {
            return t;
        };
        t.push(b", ");
        let (n, bytes) = self.shelf.picked(&k);
        if n > 0 {
            say::number(&mut t, n as u64);
            t.push(b" of ");
            say::number(&mut t, self.shelf.len(&k) as u64);
            t.push(b" picked");
            if bytes > 0 {
                t.push(b", ");
                t.push(say::size(bytes).get());
            }
            return t;
        }
        say::items(&mut t, self.shelf.len(&k) as u64);
        match self.shelf.state(&k) {
            None | Some(State::Coming) => t.push(b", reading"),
            Some(State::Broken) => t.push(b", the rest can't be read"),
            Some(State::Cut) => t.push(b", no room for the rest"),
            Some(State::Whole) => {
                if let Some(free) = self.cards[c].free {
                    t.push(b", ");
                    t.push(say::size(free).get());
                    t.push(b" free");
                }
            }
        }
        t
    }

    fn title(&self) -> Text<64> {
        if self.tab == Tab::Search {
            let mut t = Text::of(b"Search");
            if self.typed_n > 0 {
                t = Text::of(b"Find: ");
                t.push(&self.typed[..self.typed_n]);
            }
            return t;
        }
        let p = &self.panes[self.at];
        Text::of(
            p.folder()
                .map_or(PLACES[usize::from(p.place)].1, |s| s.name.get()),
        )
    }

    /// Why pane `p` has no list, in two lines; `None`: it has one.
    fn why(&self, p: usize) -> Option<[&'static [u8]; 2]> {
        let pane = &self.panes[p];
        Some(match pane.place {
            0 => [
                b"The Axim's own memory can't be read yet",
                b"Your files are on the SD and CF cards",
            ],
            PC => match self.pc {
                None => [b"Looking for your PC", b""],
                Some(true) => [
                    b"Your PC is connected",
                    b"Listing its files isn't built yet",
                ],
                Some(false) => [
                    b"No PC is connected",
                    b"It comes through LegacySync on your PC",
                ],
            },
            n => match self.cards[usize::from(n) - 1].state {
                _ if !self.known => [b"Looking for the cards", b""],
                Slot::Out if n == 1 => [b"No SD card is in", b""],
                Slot::Out => [b"No CF card is in", b""],
                Slot::Unreadable => [
                    b"This card can't be read",
                    b"RetroPane reads FAT and exFAT cards",
                ],
                Slot::In => {
                    let t = pane.ticket()?;
                    let done = self.shelf.state(&t).is_some_and(|s| s != State::Coming);
                    if self.shelf.len(&t) > 0 || !done {
                        return None;
                    }
                    [b"Nothing in this folder", b""]
                }
            },
        })
    }

    /// Pane `p`'s rows in `view`, a box on each if `boxes`.
    fn rows(&mut self, f: &mut Frame, cx: &Ctx, p: usize, view: Rect, boxes: bool) {
        if let Some(why) = self.why(p) {
            self.panes[p].shown = (0, 0);
            let y = view.y + view.h / 2;
            kit::centred(f, view, y, cx.fonts.ui, TEXT, why[0]);
            kit::centred(f, view, y + 26, cx.fonts.ui, DIM, why[1]);
            return;
        }
        let Some(t) = self.panes[p].ticket() else {
            return;
        };
        let n = self.shelf.len(&t);
        let content = n as u32 * u32::from(ROW);
        let list = &mut self.panes[p].list;
        list.fit_long(content, view.h);
        let off = list.offset();
        let first = (off.max(0) / i32::from(ROW)) as usize;
        let last = (first + usize::from(view.h / ROW) + 2).min(n);
        self.panes[p].shown = (first as u16, last as u16);
        let outer = self.panes[p].list.window(f, view);
        let win = scroll::whole_tiles(view).intersect(&outer);
        for i in first..last {
            let y = i32::from(view.y) + i as i32 * i32::from(ROW) - off;
            if !self.panes[p].list.shows(win, y, i32::from(ROW)) {
                continue;
            }
            let Some((r, on)) = self.shelf.row(&t, i) else {
                break;
            };
            let Ok(y) = u16::try_from(y) else { continue };
            let row = Rect::new(view.x + 3, y, view.w - 6, ROW);
            let hit = Hit::Row(p as u8, i as u16);
            if on {
                f.push(Cmd::Tint {
                    r: row,
                    color: kit::keep(0x9020_60B8),
                });
            } else if self.down.is_some_and(|d| d.0 == hit) {
                f.push(Cmd::Tint {
                    r: row,
                    color: kit::alpha(TEXT, 0x28),
                });
            }
            if i > 0 {
                line(f, view.x + 8, i32::from(y), view.w - 16);
            }
            let mut x = view.x + 9;
            let seen = row.intersect(&win);
            self.hits.add(seen, hit);
            if boxes {
                tick(f, x, y + 8, on);
                let mark = Rect::new(view.x + 3, y, 29, ROW).intersect(&win);
                self.hits.add(mark, Hit::Pick(p as u8, i as u16));
                x += 24;
            }
            self.art
                .draw(f, cx, kinds::icon(r.name, r.folder()), x, i32::from(y) + 4);
            let ink = if r.hidden() { DIM } else { TEXT };
            let room = view.right() - 148 - x - 34;
            kit::fitted(f, x + 32, y + 22, cx.fonts.ui, ink, r.name, room);
            let mut size: Text<16> = Text::EMPTY;
            if !r.folder() {
                size = say::size(r.size);
            } else if let Some(n) = self.shelf.count(&t, i)
                && n != UNCOUNTED
            {
                say::items(&mut size, u64::from(n));
            }
            let end = view.right() - 10;
            kit::right(f, end - 64, y + 22, cx.fonts.ui, DIM, size.get());
            let day = say::day(r.when, cx.now.day, cx.us);
            kit::right(f, end, y + 22, cx.fonts.ui, DIM, day.get());
        }
        self.panes[p].list.close_rows(f, (view, outer), ROW);
        bar(f, scroll::whole_tiles(view), content, off);
    }

    /// One list: the places, the heads, ten rows.
    fn one(&mut self, f: &mut Frame, cx: &Ctx) {
        let p = self.at;
        let naming = self.work.stage == Stage::Naming;
        let n = places().count();
        for (k, i) in places().enumerate().filter(|_| !naming) {
            let (word, c) = (PLACES[i].0, place_key(n, k));
            // (its picture and its word in the key's middle)
            let x = c.x + (c.w - 52 - cx.fonts.ui.width(word).min(c.w - 52)) / 2;
            let on = usize::from(self.panes[p].place) == i;
            kit::key(f, cx, c, if on { KeyState::On } else { KeyState::Rest });
            self.art
                .draw(f, cx, art::AXIM + i, x + 10, i32::from(c.y) + 5);
            kit::text(f, x + 42, c.y + 23, cx.fonts.ui, TEXT, word);
            self.hits.add(c, Hit::Place(i as u8));
        }
        let r = Rect::new(MARGIN, 156, WIDE, 352);
        kit::panel(f, cx, r);
        let heads = [
            (&b"NAME"[..], By::Name, r.x + 66, false),
            (b"SIZE", By::Size, r.right() - 74, true),
            (b"DATE", By::Date, r.right() - 10, true),
        ];
        for (i, (word, by, x, right)) in heads.into_iter().enumerate() {
            let on = self.sort.by == by;
            let w = cx.fonts.label.width(word);
            let x = if right { x.saturating_sub(w) } else { x };
            // (all three bright: a streak of the glass left the others at
            // 4.02:1; the arrow says which one sorts)
            kit::text(f, x, r.y + 19, cx.fonts.label, TEXT, word);
            let hit = match i {
                0 => Rect::new(r.x + 36, r.y + 2, 200, 26),
                1 => Rect::new(r.right() - 146, r.y + 2, 74, 26),
                _ => Rect::new(r.right() - 70, r.y + 2, 66, 26),
            };
            if on {
                // (the name's to its right; the others have none there)
                let at = if right { x - 20 } else { x + w + 14 };
                kit::arrow(f, at, r.y + 9, !self.sort.back, TEXT);
            }
            self.hits.add(hit, Hit::Head(i as u8));
        }
        line(f, r.x + 4, i32::from(r.y) + 27, r.w - 8);
        self.rows(f, cx, p, Rect::new(r.x, 185, r.w, 320), true);
        self.tools(f, cx, 512);
    }

    fn tools(&mut self, f: &mut Frame, cx: &Ctx, y: u16) {
        let r = Rect::new(MARGIN, y, WIDE, 36);
        let on = self.pressed(|h| match h {
            Hit::Tool(k) => Some(usize::from(k)),
            _ => None,
        });
        let words = self.tool_words();
        keys(f, cx, r, words, on);
        for i in 0..words.len() {
            self.hits
                .add(kit::chip(r, words.len(), i), Hit::Tool(i as u8));
        }
    }

    /// The keys under the list: the tools, or what the change under way
    /// waits for.
    fn tool_words(&self) -> &'static [&'static [u8]] {
        match (self.work.stage, self.work.kind) {
            (Stage::Idle, _) => &TOOLS,
            (Stage::Carry, Kind::Move) => &[b"MOVE HERE", b"CANCEL"],
            (Stage::Carry, _) => &[b"COPY HERE", b"CANCEL"],
            (Stage::Naming, _) => &[b"OK", b"CANCEL"],
            (Stage::Run | Stage::Count | Stage::Sure, _) => &[b"STOP"],
            (Stage::Stop, _) => &[b"STOPPING"],
        }
    }

    /// The name being typed, over the places, and how far a copy is.
    fn over(&mut self, f: &mut Frame, cx: &Ctx) {
        match self.work.stage {
            Stage::Naming => {
                let r = Rect::new(MARGIN, 118, WIDE, 34);
                let name = &self.work.name[..self.work.name_n];
                kit::typed(f, cx, r, name, b"A name", true);
            }
            Stage::Run => {
                let r = Rect::new(MARGIN, 112, WIDE, 3);
                kit::progress_bar(f, r, self.work.share(), 1000, TINT);
            }
            _ => {}
        }
    }

    fn pressed(&self, of: impl Fn(Hit) -> Option<usize>) -> Option<usize> {
        self.down.and_then(|d| of(d.0))
    }

    /// Two panes: the one being worked in bigger, on top.
    fn two(&mut self, f: &mut Frame, cx: &Ctx) {
        for (p, r, main) in [
            (self.at, Rect::new(MARGIN, 118, WIDE, 258), true),
            (1 - self.at, Rect::new(MARGIN, 420, WIDE, 129), false),
        ] {
            kit::panel(f, cx, r);
            let icon = match self.panes[p].place {
                0 => art::AXIM,
                PC => usize::from(PC),
                _ => art::OPEN_FOLDER,
            };
            self.art.draw(f, cx, icon, r.x + 9, i32::from(r.y) + 3);
            let pane = &self.panes[p];
            // (the way down, its last folders if they don't all fit)
            let mut path: Text<96> = Text::of(PLACES[usize::from(pane.place)].1);
            let from = pane.n.saturating_sub(2).max(1);
            if from > 1 {
                path.push(b" / ..");
            }
            for s in pane.path.get(from..pane.n).unwrap_or(&[]) {
                path.push(b" / ");
                path.push(s.name.get());
            }
            kit::fitted(
                f,
                r.x + 41,
                r.y + 21,
                cx.fonts.ui,
                TEXT,
                path.get(),
                r.w - 160,
            );
            if let Some(free) = pane.card().and_then(|c| self.cards[c].free) {
                let mut t: Text<24> = Text::of(say::size(free).get());
                t.push(b" free");
                kit::right(f, r.right() - 10, r.y + 21, cx.fonts.ui, DIM, t.get());
            }
            line(f, r.x + 4, i32::from(r.y) + 29, r.w - 8);
            self.hits
                .add(Rect::new(r.x + 2, r.y + 1, r.w - 4, 27), Hit::Up(p as u8));
            self.rows(f, cx, p, Rect::new(r.x, r.y + 30, r.w, r.h - 30), main);
            if main {
                f.push(Cmd::Outline {
                    r,
                    color: kit::alpha(TINT, 0xC0),
                });
                self.tools(f, cx, 380);
            }
        }
    }

    fn searching(&mut self, f: &mut Frame, cx: &Ctx) {
        let r = Rect::new(MARGIN, 118, WIDE, 38);
        kit::panel(f, cx, r);
        kit::typed(
            f,
            cx,
            r,
            &self.typed[..self.typed_n],
            b"A name, or part of one",
            self.typing,
        );
        if !self.typing {
            self.art
                .draw(f, cx, art::SEARCH, r.right() - 34, i32::from(r.y) + 7);
        }
        self.hits.add(r, Hit::Typing);
        let r = Rect::new(MARGIN, 160, WIDE, 34);
        kit::chips(f, cx, r, &CHIPS, self.only, TINT);
        for i in 0..CHIPS.len() {
            self.hits
                .add(kit::chip(r, CHIPS.len(), i), Hit::Only(i as u8));
        }
        let r = Rect::new(MARGIN, 198, WIDE, 290);
        let view = Rect::new(r.x, 206, r.w, 270);
        kit::panel(f, cx, r);
        let n = self.hunt.len();
        if n == 0 {
            let words: &[u8] = if self.typed_n == 0 {
                b"Type a name to look for"
            } else if self.hunt.going() {
                b"Looking"
            } else {
                b"Nothing by that name"
            };
            kit::centred(f, r, view.y + 60, cx.fonts.ui, DIM, words);
        }
        let content = n as u32 * u32::from(FOUND);
        self.found.fit_long(content, view.h);
        let off = self.found.offset();
        let first = (off.max(0) / i32::from(FOUND)) as usize;
        let outer = self.found.window(f, view);
        let win = view.intersect(&outer);
        for i in first..(first + 7).min(n) {
            let y = i32::from(view.y) + i as i32 * i32::from(FOUND) - off;
            if !self.found.shows(win, y, i32::from(FOUND)) {
                continue;
            }
            let (Some(r), Ok(y)) = (self.hunt.row(i), u16::try_from(y)) else {
                continue;
            };
            let row = Rect::new(view.x + 4, y, view.w - 8, FOUND);
            if self.sel == Some(i as u16) {
                f.push(Cmd::Tint {
                    r: row,
                    color: kit::keep(0x9020_60B8),
                });
            }
            if i > 0 {
                line(f, view.x + 8, i32::from(y), view.w - 16);
            }
            self.hits.add(row.intersect(&win), Hit::Found(i as u16));
            self.art.draw(
                f,
                cx,
                kinds::icon(r.name, r.folder()),
                view.x + 10,
                i32::from(y) + 15,
            );
            let size = if r.folder() {
                Text::of(b"Folder")
            } else {
                say::size(r.size)
            };
            let end = view.right() - 10;
            kit::right(f, end, y + 22, cx.fonts.ui, DIM, size.get());
            let room = end - view.x - 46 - 90;
            kit::fitted(f, view.x + 46, y + 22, cx.fonts.ui, TEXT, r.name, room);
            let at = self.place_of(i);
            kit::fitted(
                f,
                view.x + 46,
                y + 44,
                cx.fonts.ui,
                DIM,
                at.get(),
                end - view.x - 46,
            );
        }
        self.found.close_rows(f, (view, outer), FOUND);
        bar(f, view, content, off);
        let r = Rect::new(MARGIN, 512, WIDE, 36);
        let on = self.pressed(|h| match h {
            Hit::Tool(k) => Some(usize::from(k)),
            _ => None,
        });
        keys(f, cx, r, &FOUND_KEYS, on);
        for i in 0..FOUND_KEYS.len() {
            self.hits
                .add(kit::chip(r, FOUND_KEYS.len(), i), Hit::Tool(i as u8));
        }
    }

    /// Where found thing `i` lies: its card, then its folders.
    fn place_of(&self, i: usize) -> Text<96> {
        let mut all: [&[u8]; DEEP] = [b""; DEEP];
        let mut n = 0;
        for (_, name) in self.hunt.above(i).take(DEEP) {
            all[n] = name;
            n += 1;
        }
        let mut t = Text::EMPTY;
        for (k, name) in all[..n].iter().rev().enumerate() {
            if k > 0 {
                t.push(b" / ");
            }
            t.push(name);
        }
        t
    }

    fn facts(&mut self, f: &mut Frame, cx: &Ctx, p: &Facts) {
        kit::large_title(f, cx, kit::BAND_TOP, p.name.get(), p.kind, TINT);
        let mut told: Text<48> = Text::EMPTY;
        for (bit, word) in [
            (door::READ_ONLY, &b"Read only"[..]),
            (door::HIDDEN, b"Hidden"),
            (door::SYSTEM, b"System"),
            (door::OWN, b"RetroPane's own"),
        ] {
            if p.attrs & bit != 0 {
                if !told.is_empty() {
                    told.push(b", ");
                }
                told.push(word);
            }
        }
        if told.is_empty() {
            told.push(b"None");
        }
        let when = say::whole(p.when, cx.us, cx.clock12);
        let rows: [(&[u8], &[u8]); 5] = [
            (b"Kind", p.kind),
            (b"In", p.place.get()),
            (b"Size", p.size.get()),
            (b"Changed", when.get()),
            (b"Marks", told.get()),
        ];
        let g = kit::group(f, cx, MARGIN, kit::CONTENT.y, WIDE, rows.len() as u16, 0);
        for (k, (word, value)) in rows.into_iter().enumerate() {
            let r = kit::group_row(g, k as u16);
            kit::text(f, r.x + 14, r.y + 32, cx.fonts.ui, DIM, word);
            kit::fitted(f, r.x + 110, r.y + 32, cx.fonts.ui, TEXT, value, r.w - 124);
        }
    }

    /// What Properties is asked of: the row the D-pad is on, what is picked,
    /// what was found, else the folder itself.
    fn about(&self) -> Option<Facts> {
        let facts = |r: &Row<'_>, place: Text<96>, count: Option<u32>| {
            let mut size: Text<40> = Text::EMPTY;
            if r.folder() {
                match count.filter(|n| *n != UNCOUNTED) {
                    Some(n) => say::items(&mut size, u64::from(n)),
                    None => size.push(b"Not counted"),
                }
            } else {
                size.push(say::size(r.size).get());
                if r.size >= 1024 {
                    size.push(b" (");
                    say::number(&mut size, r.size);
                    size.push(b" bytes)");
                }
            }
            Facts {
                name: Text::of(r.name),
                place,
                kind: kinds::of(r.name, r.folder()).words(),
                size,
                when: r.when,
                attrs: r.attrs,
            }
        };
        if self.tab == Tab::Search {
            let i = usize::from(self.sel?);
            return Some(facts(&self.hunt.row(i)?, self.place_of(i), None));
        }
        let (p, i) = match self.hits.held(&self.focus) {
            Some(Hit::Row(p, i) | Hit::Pick(p, i)) => (usize::from(p), usize::from(i)),
            _ => {
                let t = self.panes[self.at].ticket()?;
                let mut all = 0..self.shelf.len(&t);
                let i = all.find(|&i| self.shelf.row(&t, i).is_some_and(|r| r.1))?;
                (self.at, i)
            }
        };
        let pane = &self.panes[p];
        let t = pane.ticket()?;
        let (r, _) = self.shelf.row(&t, i)?;
        let mut place = Text::EMPTY;
        for (k, s) in pane.path[..pane.n].iter().enumerate() {
            if k > 0 {
                place.push(b" / ");
            }
            place.push(s.name.get());
        }
        Some(facts(&r, place, self.shelf.count(&t, i)))
    }

    fn actions(&self) -> [Action<'static>; 7] {
        let by = BYS.iter().position(|b| *b == self.sort.by).unwrap_or(0);
        [
            Action::new(b"Send to desktop", b""),
            Action::new(b"Select all", b""),
            Action::new(b"Sort by", SORTS[by]),
            Action::new(
                b"Hidden files",
                if self.sort.hidden { b"On" } else { b"Off" },
            ),
            Action::new(b"Small pictures", b"Not yet"),
            Action::new(b"Properties", b""),
            Action::new(b"Open a PC folder", b""),
        ]
    }
}

// What is done.
impl Files {
    fn open_row(&mut self, p: usize, i: usize) -> Reply {
        self.at = p;
        let Some(t) = self.panes[p].ticket() else {
            return Reply::Nothing;
        };
        let Some((r, _)) = self.shelf.row(&t, i) else {
            return Reply::Nothing;
        };
        let (ticket, name): (_, Text<48>) = (r.ticket, Text::of(r.name));
        if !r.folder() {
            return self.open_file(ticket, name.get());
        }
        // (what is picked is picked in the folder shown)
        self.shelf.pick_all(&t, false);
        if !self.panes[p].down(ticket, name.get()) {
            return self.say(b"Too many folders deep to open here");
        }
        self.focus.clear();
        self.want = self.want.map(|_| Hit::Row(p as u8, 0));
        Reply::Redraw
    }

    fn open_file(&mut self, ticket: Ticket, name: &[u8]) -> Reply {
        if self.work.asks() {
            return self.say(b"Not done yet: STOP it first");
        }
        self.opening = Some((ticket, Text::of(name)));
        Reply::Redraw
    }

    /// The folder above, its list where it stood; whether there is one.
    fn up(&mut self, p: usize) -> bool {
        if let Some(t) = self.panes[p].ticket() {
            self.shelf.pick_all(&t, false);
        }
        if !self.panes[p].up() {
            return false;
        }
        let pane = &mut self.panes[p];
        if let Some(t) = pane.ticket() {
            let top = pane.path[pane.n - 1].top;
            let h = if self.tab == Tab::Two { 224 } else { 320 };
            pane.list
                .fit_long(self.shelf.len(&t) as u32 * u32::from(ROW), h);
            pane.list.scroll.set(top);
        }
        true
    }

    fn go(&mut self, p: usize, place: u8) -> Reply {
        if let Some(t) = self.panes[p].ticket() {
            self.shelf.pick_all(&t, false);
        }
        self.panes[p].go(place);
        self.ask_pc |= place == PC;
        self.look = true;
        self.settle();
        Reply::Redraw
    }

    fn turn_to(&mut self, tab: Tab) -> Reply {
        if self.work.stage == Stage::Naming {
            self.work.stop();
        }
        (self.tab, self.typing) = (tab, tab == Tab::Search && self.typed_n == 0);
        self.focus.clear();
        self.look = true;
        Reply::Redraw
    }

    /// The found thing chosen, opened.
    fn open_found(&mut self) -> Reply {
        let Some(r) = self.sel.and_then(|i| self.hunt.row(usize::from(i))) else {
            return self.say(b"Tap one of the things found first");
        };
        if r.folder() {
            return self.show_folder(true);
        }
        let (t, name): (_, Text<48>) = (r.ticket, Text::of(r.name));
        self.open_file(t, name.get())
    }

    /// The folder the found thing chosen lies in (or, `inside`, the found
    /// folder itself) in the list.
    fn show_folder(&mut self, inside: bool) -> Reply {
        let Some(i) = self.sel.map(usize::from) else {
            return self.say(b"Tap one of the things found first");
        };
        let mut way = [STEP; DEEP];
        let mut n = 0;
        if inside && let Some(r) = self.hunt.row(i) {
            way[0] = Step {
                ticket: r.ticket,
                name: Text::of(r.name),
                top: 0,
            };
            n = 1;
        }
        for (ticket, name) in self.hunt.above(i) {
            if n < DEEP {
                way[n] = Step {
                    ticket,
                    name: Text::of(name),
                    top: 0,
                };
            }
            n += 1;
        }
        if n > DEEP {
            return self.say(b"Too many folders deep to open here");
        }
        let Some(root) = n.checked_sub(1).map(|k| way[k]) else {
            return Reply::Nothing;
        };
        let pane = &mut self.panes[self.at];
        pane.go(root.ticket.card() + 1);
        for s in way[..n].iter().rev() {
            pane.down(s.ticket, s.name.get());
        }
        self.turn_to(Tab::One)
    }

    fn act(&mut self, hit: Hit, cx: &Ctx) -> Reply {
        match hit {
            Hit::More => {
                self.menu.open();
                Reply::Redraw
            }
            Hit::Place(n) => self.go(self.at, n),
            Hit::Head(k) => self.sort_by([By::Name, By::Size, By::Date][usize::from(k) % 3], cx),
            Hit::Row(p, i) => self.open_row(usize::from(p), usize::from(i)),
            Hit::Pick(p, i) => {
                self.at = usize::from(p);
                if let Some(t) = self.panes[self.at].ticket() {
                    let on = self.shelf.row(&t, usize::from(i)).is_some_and(|r| r.1);
                    self.shelf.pick(&t, usize::from(i), !on);
                }
                Reply::Redraw
            }
            Hit::Up(p) => {
                let p = usize::from(p);
                self.at = p;
                if !self.up(p) {
                    // at the top: the next place
                    let here = usize::from(self.panes[p].place);
                    let next = places().find(|&i| i > here).or(places().next());
                    let next = next.unwrap_or(here) as u8;
                    return self.go(p, next);
                }
                Reply::Redraw
            }
            Hit::Tool(k) if self.tab == Tab::Search => match k {
                0 => self.open_found(),
                1 => self.show_folder(false),
                _ => self.copy_found(),
            },
            Hit::Tool(k) => self.tool(k),
            Hit::Tab(k) => self.turn_to([Tab::One, Tab::Two, Tab::Search][usize::from(k) % 3]),
            Hit::Typing => {
                self.typing = true;
                Reply::Redraw
            }
            Hit::Only(k) => {
                self.only = usize::from(k);
                self.search();
                Reply::Redraw
            }
            Hit::Found(i) if self.sel == Some(i) => self.open_found(),
            Hit::Found(i) => {
                self.sel = Some(i);
                Reply::Redraw
            }
        }
    }

    /// Why no change can be begun; `None`: one can.
    fn no_change(&self) -> Option<&'static [u8]> {
        match self.may {
            Some(true) if self.work.asks() => Some(b"One thing at a time: STOP is in the list"),
            Some(true) => None,
            Some(false) => Some(NO_WRITING),
            None => Some(b"Looking at the cards: once more in a moment"),
        }
    }

    /// Key `k` under the list.
    fn tool(&mut self, k: u8) -> Reply {
        match self.work.stage {
            Stage::Idle => return self.begin(KINDS[usize::from(k) % KINDS.len()]),
            Stage::Carry if k == 0 => return self.put_down(self.at),
            Stage::Naming if k == 0 => self.work.call(),
            Stage::Stop => {}
            _ => self.work.stop(),
        }
        Reply::Redraw
    }

    /// `kind` for what is picked.
    fn begin(&mut self, kind: Kind) -> Reply {
        if let Some(no) = self.no_change() {
            return self.say(no);
        }
        let Some(t) = self.panes[self.at].ticket() else {
            return self.say(b"Go to a folder on a card first");
        };
        let (n, bytes) = self.shelf.picked(&t);
        match kind {
            Kind::New => {}
            _ if n == 0 => return self.say(b"Tick the box of a file or a folder first"),
            Kind::Rename if n > 1 => return self.say(b"One at a time: tick one box"),
            _ => {}
        }
        let n = if kind == Kind::New { 0 } else { usize::MAX };
        let rows = (0..self.shelf.len(&t)).filter_map(|i| self.shelf.row(&t, i));
        let items = rows.filter(|r| r.1).take(n).map(|r| r.0.ticket);
        if !self.work.pick(kind, t, items, bytes) {
            return self.say(b"Too many at once: 512 at most");
        }
        self.work.name_n = 0;
        if kind == Kind::Rename {
            let mut rows = (0..self.shelf.len(&t)).filter_map(|i| self.shelf.row(&t, i));
            if let Some((r, _)) = rows.find(|r| r.1) {
                let n = r.name.len();
                let Some(to) = self.work.name.get_mut(..n) else {
                    self.work.stop();
                    return self.say(b"Its name is too long to change here");
                };
                to.copy_from_slice(r.name);
                self.work.name_n = n;
            }
        }
        // (the other pane is where it goes: it is in sight)
        if self.tab == Tab::Two && matches!(kind, Kind::Copy | Kind::Move) {
            return self.put_down(1 - self.at);
        }
        Reply::Redraw
    }

    /// The found thing chosen, to be copied.
    fn copy_found(&mut self) -> Reply {
        if let Some(no) = self.no_change() {
            return self.say(no);
        }
        let Some(i) = self.sel.map(usize::from) else {
            return self.say(b"Tap one of the things found first");
        };
        let (Some(r), Some((from, _))) = (self.hunt.row(i), self.hunt.above(i).next()) else {
            return Reply::Nothing;
        };
        let bytes = if r.folder() { 0 } else { r.size };
        self.work
            .pick(Kind::Copy, from, core::iter::once(r.ticket), bytes);
        self.turn_to(Tab::One)
    }

    /// What is carried put into the folder pane `p` shows.
    fn put_down(&mut self, p: usize) -> Reply {
        let pane = &self.panes[p];
        let (Some(to), Some(c)) = (pane.ticket(), pane.card()) else {
            if self.tab == Tab::Two {
                self.work.stop();
                return self.say(b"The other side isn't a folder on a card");
            }
            return self.say(b"Go to a folder on a card first");
        };
        // (a move on one card writes no byte of it)
        let moves =
            self.work.kind == Kind::Move && self.work.from.is_some_and(|f| f.card() == to.card());
        if !moves && self.cards[c].free.is_some_and(|f| f < self.work.bytes) {
            if self.tab == Tab::Two {
                self.work.stop();
            }
            return self.say(b"There isn't room for it on that card");
        }
        self.work.put(to);
        Reply::Redraw
    }

    /// A step's answer: the page drawn again only where it says more.
    fn stepped(&mut self, ok: bool, body: &[u8]) -> Reply {
        // (the page takes as long to draw as a step to work: drawn for each
        // hundredth, the drawing was most of a copy)
        const STEPS: u8 = 4;
        let was = self.work.part();
        let end = self.work.answered(ok, body);
        self.quiet = self.quiet.saturating_add(1);
        match end {
            End::More if self.work.part() == was => {
                if self.quiet < STEPS {
                    return Reply::Nothing;
                }
                self.quiet = 0;
                return Reply::Redraw;
            }
            End::More => {
                self.quiet = 0;
                return Reply::Redraw;
            }
            End::Done => self.said = self.work.told(),
            End::Failed(why) => self.said = Text::of(why),
        }
        // (what is on the cards now, asked for: every list that changed is
        // read again)
        self.look = true;
        if self.work.kind != Kind::New
            && let Some(t) = self.work.from
        {
            self.shelf.pick_all(&t, false);
        }
        Reply::Redraw
    }

    fn picked_action(&mut self, k: u8, cx: &Ctx) -> Reply {
        match k {
            0 => match self.chosen() {
                None => self.say(b"Hold a file or a program, or tick its box first"),
                Some((.., true)) => self.say(b"A folder can't go on the desktop yet"),
                Some((t, name, _)) => {
                    self.sending = Some((t, name));
                    Reply::Redraw
                }
            },
            1 => {
                if self.tab == Tab::Search {
                    return self.say(b"Select all works in a folder's list");
                }
                if let Some(t) = self.panes[self.at].ticket() {
                    // (all of them picked already: none)
                    let all = self.shelf.picked(&t).0 < self.shelf.len(&t);
                    self.shelf.pick_all(&t, all);
                }
                Reply::Redraw
            }
            2 => {
                let at = BYS.iter().position(|b| *b == self.sort.by).unwrap_or(0);
                self.sort.back = false;
                self.sort_by(BYS[(at + 1) % BYS.len()], cx)
            }
            3 => {
                self.prefs[2] ^= 1;
                let _ = menu::save(cx, NAME, &self.prefs);
                self.use_prefs();
                self.search();
                Reply::Redraw
            }
            4 => self.say(b"Small pictures aren't built yet"),
            5 => match self.about() {
                Some(facts) => {
                    self.page = Some(Page::Facts(facts));
                    Reply::Redraw
                }
                None => self.say(b"Pick a file or a folder first"),
            },
            _ => {
                self.turn_to(Tab::One);
                self.go(self.at, PC)
            }
        }
    }

    /// The Settings, About and Properties pages' events.
    fn page_event(&mut self, page: Page, e: Event, cx: &Ctx) -> Reply {
        let on = matches!(page, Page::Menu(menu::Pick::Settings));
        let (x, y) = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.page = None;
                return Reply::Redraw;
            }
            Event::PenDown { .. } if self.set_focus.take().is_some() => return Reply::Redraw,
            Event::PenUp { x, y } if on => (x, y),
            Event::Key(Key::Enter) if on && self.set_focus.is_some() => {
                let r = self.set_rows[self.set_focus.unwrap_or(0)];
                (r.x + 4, r.y + 4)
            }
            Event::Key(k @ (Key::Down | Key::Up)) if on => {
                let last = SETTINGS.len() - 1;
                self.set_focus = Some(match (self.set_focus, k) {
                    (None, _) => 0,
                    (Some(at), Key::Down) => (at + 1).min(last),
                    (Some(at), _) => at.saturating_sub(1),
                });
                return Reply::Redraw;
            }
            _ => return Reply::Nothing,
        };
        if menu::settings_tap(&SETTINGS, &mut self.prefs, &self.set_rows, x, y).is_none() {
            return Reply::Nothing;
        }
        let _ = menu::save(cx, NAME, &self.prefs);
        self.use_prefs();
        self.search();
        Reply::Redraw
    }

    /// The row's own ticket, so a tap is what the pen went down on.
    fn row_ticket(&self, hit: Hit) -> Option<Ticket> {
        match hit {
            Hit::Row(p, i) | Hit::Pick(p, i) => {
                let t = self.panes[usize::from(p)].ticket()?;
                Some(self.shelf.row(&t, usize::from(i))?.0.ticket)
            }
            _ => None,
        }
    }

    /// Where what the pen went down on is now.
    fn still(&self, hit: Hit, of: Option<Ticket>) -> Option<Hit> {
        let Some(of) = of else { return Some(hit) };
        let (Hit::Row(p, i) | Hit::Pick(p, i)) = hit else {
            return Some(hit);
        };
        let t = self.panes[usize::from(p)].ticket()?;
        let is = |k: usize| self.shelf.row(&t, k).is_some_and(|r| r.0.ticket == of);
        let k = if is(usize::from(i)) {
            i
        } else {
            (0..self.shelf.len(&t)).find(|&k| is(k))? as u16
        };
        Some(match hit {
            Hit::Pick(..) => Hit::Pick(p, k),
            _ => Hit::Row(p, k),
        })
    }

    /// The D-pad: along a list row by row, scrolling it; else to the nearest
    /// target that way.
    fn step(&mut self, k: Key) -> Reply {
        let by = match k {
            Key::Down => 1,
            Key::Up => -1,
            _ => 0i32,
        };
        let held = self.hits.held(&self.focus);
        if by != 0
            && let Some(hit @ (Hit::Row(..) | Hit::Pick(..) | Hit::Found(_))) = held
        {
            let (i, n) = match hit {
                Hit::Row(p, i) | Hit::Pick(p, i) => {
                    let t = self.panes[usize::from(p)].ticket();
                    (i, t.map_or(0, |t| self.shelf.len(&t)))
                }
                Hit::Found(i) => (i, self.hunt.len()),
                _ => (0, 0),
            };
            let to = i32::from(i) + by;
            if to >= 0 && to < n as i32 {
                let (h, list, view) = match hit {
                    Hit::Row(p, _) | Hit::Pick(p, _) => {
                        let view = match (self.tab, usize::from(p) == self.at) {
                            (Tab::One, _) => 320,
                            (_, true) => 228,
                            _ => 99,
                        };
                        (ROW, &mut self.panes[usize::from(p)].list, view)
                    }
                    _ => (FOUND, &mut self.found, 272),
                };
                list.show(to * i32::from(h), i32::from(h), view);
                let to = to as u16;
                self.want = Some(match hit {
                    Hit::Row(p, _) => Hit::Row(p, to),
                    Hit::Pick(p, _) => Hit::Pick(p, to),
                    _ => {
                        self.sel = Some(to);
                        Hit::Found(to)
                    }
                });
                return Reply::Redraw;
            }
        }
        if !self.focus.step(k, self.hits.rects()) {
            return Reply::Nothing;
        }
        if let Some(Hit::Found(i)) = self.hits.held(&self.focus) {
            self.sel = Some(i);
        }
        Reply::Redraw
    }

    /// A list's own share of a touch; `None`: not a list's.
    fn lists(&mut self, e: Event, cx: &Ctx) -> Option<Reply> {
        let answer = if self.tab == Tab::Search {
            self.found
                .event(e, Rect::new(MARGIN, 202, WIDE, 272), cx.ms)
        } else {
            let mut got = scroll::Answer::Not;
            for (k, &p) in self.up_now().iter().enumerate() {
                let view = match (self.tab, k) {
                    (Tab::One, _) => Rect::new(MARGIN, 185, WIDE, 320),
                    (_, 0) => Rect::new(MARGIN, 148, WIDE, 228),
                    _ => Rect::new(MARGIN, 450, WIDE, 99),
                };
                match self.panes[p].list.event(e, view, cx.ms) {
                    scroll::Answer::Not => {}
                    a if got == scroll::Answer::Not || a == scroll::Answer::Moved => got = a,
                    _ => {}
                }
            }
            got
        };
        Some(match answer {
            scroll::Answer::Not => return None,
            scroll::Answer::Nothing => Reply::Redraw,
            scroll::Answer::Moved => {
                self.down = None;
                Reply::Redraw
            }
            scroll::Answer::Tap(..) => {
                let hit = self.down.take().and_then(|(h, of)| self.still(h, of));
                match hit {
                    Some(h) if cx.ms.wrapping_sub(self.down_at) >= HOLD => self.held_on(h),
                    Some(h) => self.act(h, cx),
                    None => Reply::Redraw,
                }
            }
        })
    }

    /// A row held: it alone is picked, and what can be done with it opens
    /// (Windows' right button).
    fn held_on(&mut self, h: Hit) -> Reply {
        match h {
            Hit::Row(p, i) | Hit::Pick(p, i) => {
                self.at = usize::from(p);
                if let Some(t) = self.panes[self.at].ticket() {
                    self.shelf.pick_all(&t, false);
                    self.shelf.pick(&t, usize::from(i), true);
                }
            }
            Hit::Found(i) => self.sel = Some(i),
            _ => {}
        }
        self.menu.open();
        Reply::Redraw
    }

    /// What is sent to the desktop: as [`Self::about`], but never the folder
    /// the list is of.
    fn chosen(&self) -> Option<(Ticket, Text<48>, bool)> {
        let of = |r: Row<'_>| (r.ticket, Text::of(r.name), r.folder());
        if self.tab == Tab::Search {
            return self.hunt.row(usize::from(self.sel?)).map(of);
        }
        if let Some(Hit::Row(p, i) | Hit::Pick(p, i)) = self.hits.held(&self.focus) {
            let t = self.panes[usize::from(p)].ticket()?;
            return self.shelf.row(&t, usize::from(i)).map(|r| of(r.0));
        }
        let t = self.panes[self.at].ticket()?;
        let mut rows = (0..self.shelf.len(&t)).filter_map(|i| self.shelf.row(&t, i));
        rows.find(|r| r.1).map(|r| of(r.0))
    }

    fn moving(&self) -> bool {
        match self.tab {
            Tab::Search => self.found.moving(),
            _ => self.up_now().iter().any(|&p| self.panes[p].list.moving()),
        }
    }

    fn main_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        if matches!(e, Event::PenDown { .. } | Event::Key(_)) {
            self.said = Text::EMPTY;
        }
        if self.work.stage == Stage::Naming {
            match e {
                Event::Char(c) => {
                    words::put(&mut self.work.name, &mut self.work.name_n, c);
                    return Reply::Redraw;
                }
                Event::Delete => {
                    words::rub(&self.work.name, &mut self.work.name_n);
                    return Reply::Redraw;
                }
                Event::Done | Event::Key(Key::SoftRight) => return self.tool(0),
                Event::Key(Key::SoftLeft) => return self.tool(1),
                Event::Key(Key::Enter) if self.hits.held(&self.focus).is_none() => {
                    return self.tool(0);
                }
                _ => {}
            }
        }
        if self.typing {
            match e {
                Event::Char(c) => {
                    if words::put(&mut self.typed, &mut self.typed_n, c) {
                        self.search();
                    }
                    return Reply::Redraw;
                }
                Event::Delete => {
                    words::rub(&self.typed, &mut self.typed_n);
                    self.search();
                    return Reply::Redraw;
                }
                Event::Done | Event::Key(Key::Enter | Key::SoftRight | Key::SoftLeft) => {
                    self.typing = false;
                    return Reply::Redraw;
                }
                _ => {}
            }
        }
        if let Event::PenDown { x, y } = e {
            self.focus.clear();
            let hit = self.hits.at(x, y).or_else(|| self.hits.near(x, y));
            self.down = hit.map(|h| (h, self.row_ticket(h)));
            self.down_at = cx.ms;
        }
        if let Some(r) = self.lists(e, cx) {
            return r;
        }
        match e {
            Event::PenDown { .. } => Reply::Redraw,
            Event::PenUp { x, y } => {
                let was = self.down.take().map(|d| d.0);
                let hit = self.hits.at(x, y).or_else(|| self.hits.near(x, y));
                match hit.filter(|h| was.is_none_or(|w| w == *h)) {
                    Some(h) => self.act(h, cx),
                    None => Reply::Redraw,
                }
            }
            Event::Key(Key::SoftLeft) => {
                if self.tab != Tab::Search && self.up(self.at) {
                    Reply::Redraw
                } else if self.work.asks() {
                    self.say(b"Not done yet: STOP it first")
                } else {
                    Reply::Close
                }
            }
            Event::Key(Key::Enter | Key::SoftRight) => match self.hits.held(&self.focus) {
                // (a box is ticked by the middle key; Open opens its row)
                Some(Hit::Pick(p, i)) if e == Event::Key(Key::SoftRight) => {
                    self.act(Hit::Row(p, i), cx)
                }
                Some(h) => {
                    if matches!(h, Hit::Row(..)) {
                        self.want = Some(h);
                    }
                    self.act(h, cx)
                }
                None if e == Event::Key(Key::Enter) => Reply::Nothing,
                None if self.tab == Tab::Search => self.open_found(),
                None => self.open_picked(),
            },
            Event::Key(k) => self.step(k),
            _ => Reply::Nothing,
        }
    }

    /// Open, with nothing under the D-pad: the one thing picked.
    fn open_picked(&mut self) -> Reply {
        if let Some(t) = self.panes[self.at].ticket()
            && self.shelf.picked(&t).0 == 1
        {
            let mut all = 0..self.shelf.len(&t);
            if let Some(i) = all.find(|&i| self.shelf.row(&t, i).is_some_and(|r| r.1)) {
                return self.open_row(self.at, i);
            }
        }
        self.say(b"Tap a file to open it")
    }

    /// An answer the card gave, or `ok` false: why it gave none.
    fn answered(&mut self, out: Out, ok: bool, body: &[u8]) -> Reply {
        let held = self.held();
        match out {
            Out::Cards => {
                let first = !core::mem::replace(&mut self.known, true);
                let Some(cards) = door::cards_of(body).filter(|_| ok) else {
                    // (no key yet: the shell tells of the cards once it has
                    // one, [`Program::system`]; the page still says it looks)
                    self.known = body != b"not ready yet";
                    return Reply::Redraw;
                };
                let same = cards == self.cards;
                // (a card whose free space is still being counted: on with
                // it, a piece an answer, and never for ever)
                self.counting = if cards
                    .iter()
                    .any(|c| c.state == Slot::In && c.free.is_none())
                {
                    self.counting.saturating_add(1)
                } else {
                    0
                };
                self.cards = cards;
                // (nothing in the SD slot, a card in the CF's: that one)
                if first && cards[0].state != Slot::In && cards[1].state == Slot::In {
                    self.panes[0].go(2);
                    self.panes[1].go(1);
                }
                self.settle();
                if same && !first {
                    return Reply::Nothing;
                }
                if self.tab == Tab::Search {
                    self.hunt.stop();
                    self.search();
                }
                Reply::Redraw
            }
            Out::List(t) => match Rows::of(body).filter(|_| ok) {
                Some(rows) => {
                    if self.shelf.state(&t) == Some(State::Coming) {
                        self.shelf.take(rows, &held);
                    }
                    Reply::Redraw
                }
                None => {
                    self.shelf.forget(&t);
                    // the folder isn't there as it was: the one above, and
                    // the cards asked after again
                    self.look = true;
                    let mut root = false;
                    for p in &mut self.panes {
                        if p.ticket() == Some(t) && !p.up() {
                            root = true;
                            p.n = 0;
                        }
                    }
                    if root {
                        // (the card itself: nothing asked again by itself)
                        self.look = false;
                        return self.say(b"The card can't be read");
                    }
                    self.say(b"That folder changed, so here is the one above")
                }
            },
            Out::Hunt => {
                match Rows::of(body).filter(|_| ok) {
                    Some(rows) => self.hunting = self.hunt.take(rows),
                    None => {
                        self.hunting = false;
                        self.hunt.missed();
                    }
                }
                Reply::Redraw
            }
            Out::Count(t, of) => {
                let n = match door::count_of(body).filter(|_| ok) {
                    Some((_, true)) => return Reply::Nothing,
                    Some((n, false)) => n,
                    None => UNCOUNTED,
                };
                self.shelf.counted(&t, &of, n);
                Reply::Redraw
            }
            Out::Open => {
                self.opening = None;
                match (ok, body) {
                    (true, [app]) => Reply::Open(Place::Handed(*app)),
                    (true, &[a, b, c, d]) => {
                        Reply::Open(Place::OldGame(u32::from_le_bytes([a, b, c, d])))
                    }
                    (_, b"no program") => self.say(b"This program can't be started here"),
                    (_, b"changed") => {
                        if let Some(t) = self.panes[self.at].ticket() {
                            self.shelf.forget(&t);
                        }
                        self.say(b"That file changed: the list is read again")
                    }
                    (_, b"RetroPane's own file") => {
                        self.say(b"RetroPane's own file: it stays shut")
                    }
                    (_, b"not in Music") => {
                        self.say(b"Music plays the SD Card's Music folder only")
                    }
                    (_, b"no app") => self.say(b"No app here opens this kind of file yet"),
                    _ => self.say(b"The file can't be read"),
                }
            }
            Out::Desk => {
                let name = self.sending.take().map_or(Text::EMPTY, |s| s.1);
                if ok {
                    self.said = Text::of(b"On Classic's desktop: ");
                    self.said.push(name.get());
                    return Reply::Redraw;
                }
                self.say(match body {
                    b"no program" => b"This program can't be started here",
                    b"changed" => b"That file changed: open its folder again",
                    b"RetroPane's own file" => b"RetroPane's own file: it stays here",
                    b"no app" => b"No app here opens this kind of file yet",
                    b"too long a name" => b"Its name is too long for an icon",
                    b"full" => b"The desktop has as many files as it can hold",
                    b"no SD card" => b"An SD card is needed to keep the icon",
                    b"not kept" => b"The SD card didn't keep it",
                    _ => b"The file can't be read",
                })
            }
            Out::May => {
                self.may = Some(body != b"writing is off");
                Reply::Nothing
            }
            Out::Edit => self.stepped(ok, body),
            Out::Pc => {
                let there = Synced::of(body).is_some_and(|s| ok && s.stage.here());
                self.pc = Some(there);
                Reply::Redraw
            }
        }
    }
}

impl Program for Files {
    fn title(&self) -> &'static str {
        "File Explorer"
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        match self.page {
            Some(_) => ("Back", ""),
            None if self.typing => ("Back", "Done"),
            None if self.work.stage == Stage::Naming => ("Cancel", "OK"),
            None => ("Back", "Open"),
        }
    }

    fn accent(&self) -> Option<Argb> {
        Some(TINT)
    }

    fn quick(&self) -> bool {
        self.moving()
    }

    fn keyboard(&self) -> Option<Field> {
        let types = self.typing && self.tab == Tab::Search || self.work.stage == Stage::Naming;
        (types && self.page.is_none()).then_some(Field::Line)
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.read_prefs(cx);
        let held = self.want.take().or_else(|| self.hits.held(&self.focus));
        self.hits.clear();
        match self.page {
            Some(Page::Menu(menu::Pick::About)) => {
                let lines: [&[u8]; 3] = [
                    b"The folders and files on your SD and CF cards",
                    b"A tap opens a file in the app that shows it",
                    if self.may == Some(true) {
                        b"A copy is read back from the card and compared"
                    } else {
                        b"Nothing on a card can be changed from here yet"
                    },
                ];
                return menu::about(f, cx, NAME, TINT, &lines);
            }
            Some(Page::Menu(_)) => {
                return menu::settings_page(
                    f,
                    cx,
                    NAME,
                    TINT,
                    &SETTINGS,
                    &self.prefs,
                    self.set_focus,
                    &mut self.set_rows,
                );
            }
            Some(Page::Facts(p)) => return self.facts(f, cx, &p),
            None => {}
        }
        let (title, live) = (self.title(), self.live());
        // (room for the three-dot key beside a long folder's name)
        let n = words::fit(cx.fonts.title, title.get(), WIDE - 76);
        kit::large_title(f, cx, kit::BAND_TOP, &title.get()[..n], live.get(), TINT);
        self.menu.key(f, cx);
        self.hits.add(menu::MORE, Hit::More);
        match self.tab {
            Tab::One => self.one(f, cx),
            Tab::Two => self.two(f, cx),
            Tab::Search => self.searching(f, cx),
        }
        self.over(f, cx);
        kit::foot_keys(f, cx, &TABS, self.tab as usize);
        for i in 0..TABS.len() {
            self.hits
                .add(kit::foot_tab(TABS.len(), i), Hit::Tab(i as u8));
        }
        if let Some(r) = held.and_then(|h| self.hits.find(h)) {
            self.focus.set(r);
        }
        self.focus.ring(f, self.hits.rects());
        let actions = self.actions();
        self.menu.draw(f, cx, &actions[..ACTIONS], NAME);
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        if e == Event::Tick && self.minute != cx.now.minute {
            // a card may have been put in or taken out
            self.minute = cx.now.minute;
            self.look = true;
        }
        if let Some(page) = self.page {
            return self.page_event(page, e, cx);
        }
        let r = match self.menu.event(e) {
            menu::Answer::Not => self.main_event(e, cx),
            menu::Answer::Nothing => Reply::Nothing,
            menu::Answer::Redraw => Reply::Redraw,
            menu::Answer::Picked(menu::Pick::Action(k)) => self.picked_action(k, cx),
            menu::Answer::Picked(p) => {
                self.show(p);
                Reply::Redraw
            }
        };
        Reply::moving(e == Event::Tick, r, self.moving(), false)
    }

    /// Among other things a card that left or came back, or the shell able
    /// to answer at last: the cards asked after now, nothing drawn unless
    /// they changed.
    fn system(&mut self, _: &rp_app::system::System) -> Reply {
        self.look = true;
        Reply::Nothing
    }

    fn reopen(&mut self, intent: u8) -> bool {
        (self.look, self.out, self.opening) = (true, None, None);
        self.sending = None;
        match intent {
            0 => true,
            rp_app::INTENT_SETTINGS => {
                self.show_settings();
                true
            }
            _ => false,
        }
    }

    fn card_ask(&mut self) -> Option<NetAsk> {
        if self.out.is_some() || !self.prefs_read {
            return None;
        }
        if core::mem::take(&mut self.ask_pc) {
            self.out = Some(Out::Pc);
            return Some(NetAsk {
                what: b"CARDSYNC",
                arg: Text::EMPTY,
            });
        }
        let (out, ask) = self.next()?;
        self.out = Some(out);
        Some(NetAsk {
            what: if matches!(out, Out::May | Out::Edit) {
                door::EDIT
            } else {
                door::ASK
            },
            arg: ask,
        })
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], _cx: &Ctx) -> Reply {
        match self.out.take() {
            Some(out) => self.answered(out, ok, body),
            None => Reply::Nothing,
        }
    }
}

#[cfg(test)]
mod tests;
