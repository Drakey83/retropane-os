//! The Classic desktop (docs/design/classic-desktop.md, the owner's votes
//! C1-C10 of 2026-12-04, "Take all"; os-build.md O3-3): Windows Mobile 5's
//! home modernised at stylus scale. The still weather widget (W1, W2, W3's
//! gadget column or none) over free glossy icons (D1: 48 px in four columns, label
//! pills), one tap opens (D2), hold for an icon's menu, hold and drag to
//! move with the others making room (D3, C9 A), the desktop's own menu
//! (D4), WM5's Start menu with a find line (S1), blue glass bars in the
//! light look and black in the dark (B4), calm motion (C6: the Start menu
//! slides, nothing moves at rest). Every part by the D-pad and the stylus
//! alike (the owner's rule, 2026-12-03), and the desktop scrolls 1:1 on
//! the shared list when it is taller than its window.
//!
//! Iterate, don't imitate (rule 0), per part:
//! - **Windows Mobile 5's Today:** plug-in rows, no icons; Start a list
//!   from the top left with six recent programs over it; one tap opens.
//! - **Windows XP:** free icons, a double-click opens, a right-click menu
//!   (Arrange Icons By, Auto Arrange, Align to Grid), the blue Luna bar;
//!   Vista: search in Start, the black Aero bar.
//! - **SPB Mobile Shell / Android launchers:** a snapping grid, long press
//!   for an item's menu, the others making room on a drop.
//! - **Ours:** WM's one tap on XP's editable desktop, Android's make-room
//!   drop and long press (500 ms, interaction.md's ring), Vista's search
//!   typed into WM5's Start (programs found by any part of their name),
//!   "Most used" counted on the device only, never sent. The desktop draws
//!   nothing between changes (no frame at rest: Classic costs no CPU where
//!   the living sky costs ~12%), its icons cut once from the card's icon
//!   files into one picture each (only those shown: 13 at 48 px is 120 KB,
//!   where an atlas a size passed the 2700G's 384 KiB picture cache), and
//!   its arrangement kept with the system's settings on the card in a few
//!   dozen bytes ([`Home::keep`]).

#![no_std]
#![forbid(unsafe_code)]

use rp_app::desktop::{Bars, Home, KEEP, Running, WeatherNow};
use rp_app::kit::{self, DIM, Focus, Hits, KeyState, TEXT, keep};
use rp_app::scroll::{Answer, List};
use rp_app::system::{Motion, Name, Place, System};
use rp_app::{
    Argb, CONTENT, Cmd, Ctx, Event, Field, Frame, Key, NetAsk, Pic, Rect, Reply, Text, W,
};

/// The icon files' order (tools/mockups/classic_icon_atlas.py's NAMES;
/// `cargo xtask` cuts the card's `DKI` files in it).
pub const ICONS: [&str; 28] = [
    "Calendar",
    "Tasks",
    "Notes",
    "Inbox",
    "Contacts",
    "Weather",
    "Browser",
    "Media",
    "Games",
    "Settings",
    "My Device",
    "Trash can",
    "Folder",
    "Documents folder",
    "Calculator",
    "File Explorer",
    "Programs",
    "Today",
    "Start: orb",
    "Clock & Alarms",
    "Pictures & Videos",
    "Web page",
    "Help",
    "Search",
    "Themes & desktop",
    "Record",
    "Reader",
    // The games' own slots (`rp_app::system::GAME_ICONS`): the pack holds
    // the Games icon there until the shell puts the game's in.
    "Half-Life",
];

/// The icons the atlas draws ([`ICONS`] up to the games' slots).
pub const ATLAS_ICONS: usize = 27;

/// The icon files on the card, by size: their stems (`<stem>A.PAK`), each
/// every icon of [`ICONS`] in order, `size * size` pixels each, a pixel a
/// little-endian ARGB word, straight alpha (the store's own: no unpack, so
/// the program needs no buffer of its own; the 48s are 249 KB, under the
/// shell's 256 KiB answer).
pub const PACKS: [([u8; 5], u16); 3] = [(*b"DKI48", 48), (*b"DKI32", 32), (*b"DKI24", 24)];
/// The widget's weather picture (the Weather icon at 64 px), its own file.
pub const WX_PACK: [u8; 5] = *b"DKIWX";
/// The widget picture's side.
pub const WX_SIDE: u16 = 64;

const I_WEATHER: u8 = 5;
const I_PROGRAMS: u8 = 16;
const I_TODAY: u8 = 17;
const I_SETTINGS: u8 = 9;
const I_HELP: u8 = 22;
const I_SEARCH: u8 = 23;

/// What a desktop item is, for "Arrange icons by Type".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    App,
    Game,
    Place,
}

/// One thing a desktop icon or a Start row can open.
#[derive(Clone, Copy)]
struct Item {
    icon: u8,
    label: &'static [u8],
    to: Place,
    kind: Kind,
}

const fn not_yet(n: &[u8]) -> Place {
    Place::NotYet(Name::of(n))
}

/// Everything the desktop can show, by id (the kept arrangement's ids).
const ITEMS: [Item; 13] = [
    Item {
        icon: 0,
        label: b"Calendar",
        to: Place::App(0),
        kind: Kind::App,
    },
    Item {
        icon: 1,
        label: b"Tasks",
        to: Place::App(2),
        kind: Kind::App,
    },
    Item {
        icon: 2,
        label: b"Notes",
        to: Place::App(3),
        kind: Kind::App,
    },
    // Placeholders, said so by the shell ("Not yet: Inbox"): no mail yet.
    Item {
        icon: 3,
        label: b"Inbox",
        to: not_yet(b"Inbox"),
        kind: Kind::App,
    },
    Item {
        icon: 4,
        label: b"Contacts",
        to: Place::App(1),
        kind: Kind::App,
    },
    Item {
        icon: 6,
        label: b"Browser",
        to: not_yet(b"Browser"),
        kind: Kind::App,
    },
    Item {
        icon: 7,
        label: b"Media",
        to: not_yet(b"Media"),
        kind: Kind::App,
    },
    // The game port (Game Mode, os-build.md O6).
    Item {
        icon: rp_app::system::GAME_ICONS[0],
        label: b"Half-Life",
        to: Place::Game(0),
        kind: Kind::Game,
    },
    Item {
        icon: 13,
        label: b"Files",
        to: not_yet(b"Files"),
        kind: Kind::Place,
    },
    Item {
        icon: 14,
        label: b"Calculator",
        to: Place::App(4),
        kind: Kind::App,
    },
    Item {
        icon: 9,
        label: b"Settings",
        to: Place::App(5),
        kind: Kind::App,
    },
    Item {
        icon: 10,
        label: b"My Device",
        to: not_yet(b"My Device"),
        kind: Kind::Place,
    },
    Item {
        icon: I_WEATHER,
        label: b"Weather",
        to: Place::Weather,
        kind: Kind::App,
    },
];
const N_ITEMS: usize = ITEMS.len();
const WEATHER_ID: u8 = 12;
/// The default desktop: everything but Weather (its widget is above).
const DEFAULT_DESK: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
/// Start's list (S1): Today, then these.
const START_LIST: [u8; 6] = [0, 4, 3, 1, 2, WEATHER_ID];
/// The recent strip's start (WM5's six).
const DEFAULT_RECENT: [u8; 6] = [0, 3, 2, WEATHER_ID, 5, 9];

/// The hold that opens a menu or lifts an icon (interaction.md's ring).
const HOLD_MS: u32 = 500;
/// The Start menu's slide in (C6 calm: a menu slides).
const SLIDE_MS: u32 = 150;

const SHADOW: Argb = keep(0xB000_0000);
/// White kept white in either look (words on the wallpaper and bars).
const WHITE: Argb = keep(0xFFFF_FFFF);
/// The degree sign in the system's fonts (rp_weather::DEG).
const DEG: u8 = 0x7F;

/// The bars' glass (B4): blue in the light look, black in the dark, as
/// stops down the bar (percent, colour).
const BLUE: [(u16, Argb); 4] = [
    (0, 0xFF6C_A6EE),
    (45, 0xFF2D_6FD2),
    (50, 0xFF1C_57BC),
    (100, 0xFF2A_63C6),
];
const BLACK: [(u16, Argb); 4] = [
    (0, 0xFF4A_5260),
    (48, 0xFF23_2A34),
    (52, 0xFF0E_1218),
    (100, 0xFF18_2028),
];

/// The weather widget (C5).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Widget {
    /// W1: place and date, now, high and low, five days.
    Large = 0,
    /// W2: one glass line.
    Small = 1,
    /// W4: none.
    Off = 2,
    /// W3: gadgets in a column at the right (Vista's Sidebar): the
    /// weather, the next appointment, the tasks due and whose device it
    /// is (Windows Mobile 5's Today items), the icons in three columns.
    /// Kept as 3 (after Off: a desktop kept before it reads the same).
    Gadgets = 3,
}

/// The gadget column's width at the right (W3): a quarter of the screen,
/// so the icons keep their 120 px cells in three columns.
const GADGETS_W: u16 = W / 4;

/// What W3's gadgets show, read from the organizer at a draw (and on each
/// minute, compared, so the desktop draws only when one has changed).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Glance {
    /// The store read (false while the card is still being read).
    ready: bool,
    /// The next appointment still to come today: its key (0 all day,
    /// else its minute plus one) and title.
    next: Option<(u16, [u8; 40], u8)>,
    /// Tasks due today or before, how many of them late, the first title.
    due: u8,
    late: u8,
    first: ([u8; 40], u8),
    /// The owner's name (Settings > Owner).
    owner: ([u8; 40], u8),
}

impl Glance {
    const NONE: Self = Self {
        ready: false,
        next: None,
        due: 0,
        late: 0,
        first: ([0; 40], 0),
        owner: ([0; 40], 0),
    };

    /// `s` cut to 40 bytes, kept.
    fn keep(s: &[u8]) -> ([u8; 40], u8) {
        let mut b = [0u8; 40];
        let n = s.len().min(40);
        b[..n].copy_from_slice(&s[..n]);
        (b, n as u8)
    }

    /// Today's from the organizer: the next appointment (private ones by
    /// their kind, as everywhere outside their app), the tasks due, the
    /// owner's name.
    fn read(cx: &Ctx) -> Self {
        let mut g = Self::NONE;
        let mut owner = [0u8; 41];
        if rp_app::menu::load(cx, b"Owner", &mut owner) {
            let n = owner.iter().position(|&c| c < b' ').unwrap_or(40);
            g.owner = Self::keep(&owner[..n]);
        }
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return g;
        };
        let Some(s) = guard.as_ref().filter(|s| s.loaded()) else {
            return g;
        };
        g.ready = true;
        let now = cx.now.minute;
        let mut best: Option<(u16, [u8; 40], u8)> = None;
        rp_pim::agenda::each(s, cx.now.day, now, cx.utc_offset, |o| {
            if o.off != 0 || o.ended(now) {
                return;
            }
            // An all-day one counts only while nothing timed is left.
            let key = o.at.map_or(0, |a| a + 1);
            let better = match best {
                None => true,
                Some((k, ..)) => (k == 0 && key > 0) || (key > 0 && key < k),
            };
            if better {
                let (b, n) = Self::keep(o.title);
                best = Some((key, b, n));
            }
        });
        g.next = best;
        rp_pim::agenda::due(s, cx.now.day, |_, title, late| {
            if g.due == 0 {
                g.first = Self::keep(title);
            }
            g.due = g.due.saturating_add(1);
            g.late = g.late.saturating_add(u8::from(late));
        });
        g
    }
}

/// How the icons are kept in order ("Arrange icons by").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arrange {
    /// As the user placed them.
    Placed,
    /// By name.
    Name,
    /// Apps, then games, then places.
    Type,
    /// The most opened first.
    Used,
}

/// A tap target on the home.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HomeHit {
    Wall,
    Widget,
    /// One of W3's gadgets: the place it opens.
    Gadget(Place),
    /// The "now playing" line's key (0 Back, 1 Play or Pause, 2 Next) or
    /// the line itself (3).
    Now(u8),
    /// The icon at this place in the order.
    Icon(u8),
    /// A menu's row.
    Row(MenuRow),
    /// Outside an open menu.
    Away,
}

/// A row of the icon's or the desktop's menu (and their sub-menus).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MenuRow {
    Open,
    Rename,
    ChangeIcon,
    Move,
    Remove,
    IconProps,
    NewShortcut,
    NewFolder,
    ArrangeBy,
    AutoArrange,
    AlignGrid,
    IconSize,
    WidgetSize,
    /// The desktop's pages (R811).
    Pages,
    PageLeft,
    PageRight,
    PageRemove,
    /// Five already: said, and nothing to do.
    PagesFull,
    /// Item `n` on this page or not.
    Add(u8),
    /// The music player's line on or off (R810).
    MusicLine,
    Wallpaper,
    DeskProps,
    By(Arrange),
    Size(bool),
    Wid(Widget),
    Restore,
    Close,
}

/// A sub-menu of the desktop's menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sub {
    Arrange,
    Size,
    Widget,
    /// Add icons to the page shown (R811).
    Add,
    /// Add or remove a page (R811).
    Pages,
}

impl Sub {
    /// The desktop menu's row that opens it.
    const fn row(self) -> MenuRow {
        match self {
            Self::Arrange => MenuRow::ArrangeBy,
            Self::Size => MenuRow::IconSize,
            Self::Widget => MenuRow::WidgetSize,
            Self::Add => MenuRow::NewShortcut,
            Self::Pages => MenuRow::Pages,
        }
    }
}

/// The most pages (R811): the main one and four beside it.
const PAGES: usize = 5;
/// A drag this far turns the page when it is let go (px).
const TURN_PX: i32 = 120;
/// So does a flick this fast (px a second).
const FLICK: i32 = 400;
/// A turn's slide to rest (ms).
const TURN_MS: u32 = 220;
/// A carried icon this near the screen's side (px), held there this long
/// (ms), goes to the page that way.
const EDGE_PX: u16 = 24;
const EDGE_MS: u32 = 600;

/// One page's icons, by item id, in order (R811).
#[derive(Clone, Copy)]
struct Desk {
    n: u8,
    ids: [u8; N_ITEMS],
}

impl Desk {
    const EMPTY: Self = Self {
        n: 0,
        ids: [0; N_ITEMS],
    };
}

/// A page on its way: following the stylus, or sliding to rest.
#[derive(Clone, Copy, Debug)]
struct Turn {
    /// The shown page's left edge from the screen's (px); the neighbor on
    /// the side it leaves open is drawn beside it.
    off: i32,
    /// Where the slide to rest started, and when (its first step's time).
    from: i32,
    t0: Option<u32>,
    /// The stylus leading it: where its stroke began, and a point of it
    /// some 40 ms back (its speed).
    pen: Option<(u16, u16, u32)>,
}

/// What is open over the home.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Menu {
    None,
    /// The icon at this place in the order (D2).
    Icon(u8),
    /// The desktop's (D4), a sub-menu open or not.
    Desk(Option<Sub>),
    /// The desktop's Properties.
    Props,
}

/// A touch on the home, from its landing.
#[derive(Clone, Copy, Debug)]
struct Press {
    hit: Option<HomeHit>,
    x: u16,
    y: u16,
    ms: u32,
    held: bool,
}

/// An icon being moved (D3): its place in the order, and the pen's point
/// while the stylus carries it (`None`: the D-pad's arrows move it).
#[derive(Clone, Copy, Debug)]
struct Moving {
    k: u8,
    pen: Option<(u16, u16)>,
}

/// A tap target in the Start menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum StartHit {
    Find,
    Recent(u8),
    Today,
    Item(u8),
    Programs,
    Back,
    Settings,
    Help,
    Panel,
}

/// The Start menu's page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Main,
    Programs,
}

/// The Classic desktop.
pub struct Classic {
    sys: System,
    /// The icons on the desktop, by item id, in order.
    order: [u8; N_ITEMS],
    n: u8,
    /// Every page's icons, left to right (R811); the shown page's are
    /// `order` and `n` above, put back here when another is shown.
    desks: [Desk; PAGES],
    pages: u8,
    /// The page shown, and the main one (its widget and music line).
    at: u8,
    main: u8,
    turn: Option<Turn>,
    /// How far down the page turned away from was scrolled.
    left_at: i32,
    /// A carried icon held at a side (-1 left, 1 right) since `ms`.
    edge: Option<(i32, u32)>,
    small: bool,
    widget: Widget,
    /// What W3's gadgets showed at the last draw.
    glance: Glance,
    arrange: Arrange,
    auto: bool,
    /// Times each item was opened (Most used), on the device only.
    uses: [u8; N_ITEMS],
    recent: [u8; 6],
    changed: bool,
    wx: WeatherNow,

    list: List,
    hits: Hits<HomeHit, 40>,
    /// The D-pad's target on the home.
    fsel: Option<HomeHit>,
    menu: Menu,
    /// The menu row the D-pad is on.
    row: u8,
    press: Option<Press>,
    moving: Option<Moving>,

    page: Page,
    find: Text<24>,
    typing: bool,
    shits: Hits<StartHit, 40>,
    /// The D-pad's target in the Start menu.
    sfsel: Option<StartHit>,
    slist: List,
    /// The slide's start (ms), once its first step came; `pending` until.
    slide: Option<u32>,
    slide_pending: bool,
    spress: Option<(StartHit, u16, u16)>,

    /// Each icon's picture at each size of [`PACKS`].
    pics: [[Option<Pic>; ICONS.len()]; 3],
    wx_pic: Option<Pic>,
    /// The pack asked and not answered.
    asking: Option<u8>,
    /// Packs the card hasn't got (asked once).
    missing: u8,
    /// The music player's line (R708), on or off in Edit Today (R810).
    now: music::Now,
    /// Running Programs, while it is up (C10).
    running: running::List,
}

/// The home's window (between the bars).
const VIEW: Rect = CONTENT;
/// The Start menu's panel.
const START: Rect = Rect::new(4, 38, 300, 556);
/// Start's rows.
const ROW_H: u16 = 44;
/// The Add list's rows: every program (R811).
const ADD_ROWS: [MenuRow; N_ITEMS] = {
    let mut a = [MenuRow::Close; N_ITEMS];
    let mut k = 0;
    while k < N_ITEMS {
        a[k] = MenuRow::Add(k as u8);
        k += 1;
    }
    a
};
/// The Programs page's list: under its back row, to the panel's foot.
const LIST_TOP: u16 = START.y + 56 + ROW_H + 4;
const LIST_VIEW: Rect = Rect::new(START.x, LIST_TOP, START.w, START.y + START.h - LIST_TOP - 6);

/// A Programs page heading's height.
const HEAD_H: u16 = 30;

/// The Programs page's folders, in order, and their headings: WM5's
/// Programs folder with Games apart, and the places (rule 0: WM opened
/// each folder as its own page; ours heads each in one list, every
/// program one scroll and one tap away).
const FOLDERS: [(Kind, &[u8]); 3] = [
    (Kind::App, b"PROGRAMS"),
    (Kind::Game, b"GAMES"),
    (Kind::Place, b"PLACES"),
];

/// One row of the Programs page: a folder's heading or a program.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ListRow {
    Head(usize),
    Item(u8),
}

/// The Programs page's rows, top to bottom: each folder's heading, then
/// its programs by name; each with its top from the list's top. Rows and
/// the list's whole height.
fn program_rows() -> ([(u16, ListRow); N_ITEMS + FOLDERS.len()], usize, u16) {
    let mut ids = [0u8; N_ITEMS];
    for (k, id) in ids.iter_mut().enumerate() {
        *id = k as u8;
    }
    ids.sort_unstable_by_key(|&id| ITEMS[usize::from(id)].label);
    let mut rows = [(0u16, ListRow::Head(0)); N_ITEMS + FOLDERS.len()];
    let (mut n, mut y) = (0, 0u16);
    for (f, &(kind, _)) in FOLDERS.iter().enumerate() {
        let mut first = true;
        for &id in ids
            .iter()
            .filter(|&&id| ITEMS[usize::from(id)].kind == kind)
        {
            if first {
                rows[n] = (y, ListRow::Head(f));
                n += 1;
                y += HEAD_H;
                first = false;
            }
            rows[n] = (y, ListRow::Item(id));
            n += 1;
            y += ROW_H;
        }
    }
    (rows, n, y)
}

/// The D-pad's arrow `k` from target `from` among `nav` (rectangle,
/// target): the kit's nearest-that-way walk ([`Focus`]), the first press
/// the topmost.
fn step<T: Copy + PartialEq>(from: Option<T>, k: Key, nav: &[(Rect, T)]) -> Option<(Rect, T)> {
    let mut f = Focus::default();
    if let Some(r) = from.and_then(|h| nav.iter().find(|e| e.1 == h)) {
        f.set(r.0);
    }
    if !f.step(k, nav.iter().map(|e| e.0)) {
        return None;
    }
    let r = f.rect()?;
    nav.iter().find(|e| e.0 == r).copied()
}

/// The D-pad's ring round `r`, if it is drawn.
fn ring(f: &mut Frame, r: Option<Rect>) {
    if let Some(r) = r {
        let mut fc = Focus::default();
        fc.set(r);
        fc.ring(f, core::iter::once(r));
    }
}

impl Classic {
    /// Where the Start menu's Settings row was last drawn (its main
    /// page): the emulator's walks tap it on a card that starts on this
    /// desktop, as on Today's they tap the shell's own row.
    #[must_use]
    pub fn settings_row(&self) -> Option<Rect> {
        self.shits.find(StartHit::Settings)
    }

    /// The desktop as it starts (the kept arrangement comes by
    /// [`Home::restore`]).
    #[must_use]
    pub fn new(sys: System) -> Self {
        let mut order = [0u8; N_ITEMS];
        order[..DEFAULT_DESK.len()].copy_from_slice(&DEFAULT_DESK);
        Self {
            sys,
            order,
            n: DEFAULT_DESK.len() as u8,
            desks: [Desk::EMPTY; PAGES],
            pages: 1,
            at: 0,
            main: 0,
            turn: None,
            left_at: 0,
            edge: None,
            small: false,
            widget: Widget::Large,
            glance: Glance::NONE,
            arrange: Arrange::Placed,
            auto: false,
            uses: [0; N_ITEMS],
            recent: DEFAULT_RECENT,
            changed: false,
            wx: WeatherNow::NONE,
            list: List::new(),
            hits: Hits::new(),
            fsel: None,
            menu: Menu::None,
            row: 0,
            press: None,
            moving: None,
            page: Page::Main,
            find: Text::EMPTY,
            typing: false,
            shits: Hits::new(),
            sfsel: None,
            slist: List::new(),
            slide: None,
            slide_pending: false,
            spress: None,
            pics: [[None; ICONS.len()]; 3],
            wx_pic: None,
            asking: None,
            missing: 0,
            now: music::Now::new(),
            running: running::List::NONE,
        }
    }

    // ---- the pages (R811) ----

    /// Page `p`'s icons.
    fn page_ids(&self, p: u8) -> &[u8] {
        if p == self.at {
            return self.desk();
        }
        let d = &self.desks[usize::from(p)];
        &d.ids[..usize::from(d.n)]
    }

    fn on_main(&self) -> bool {
        self.at == self.main
    }

    /// The page `dir` of the one shown, if there is one.
    fn beside(&self, dir: i32) -> Option<u8> {
        let p = i32::from(self.at) + dir;
        (p >= 0 && p < i32::from(self.pages)).then_some(p as u8)
    }

    /// Page `p`'s icons made the shown ones, nothing else changed.
    fn swap(&mut self, p: u8) {
        self.desks[usize::from(self.at)] = Desk {
            n: self.n,
            ids: self.order,
        };
        let d = self.desks[usize::from(p)];
        (self.at, self.n, self.order) = (p, d.n, d.ids);
    }

    /// Page `p` shown, sliding in from its side.
    fn show_page(&mut self, p: u8) {
        if p == self.at {
            return;
        }
        let w = i32::from(W);
        let from = if p > self.at { w } else { -w };
        self.swap(p);
        self.left_at = self.list.offset();
        self.list.top();
        self.fsel = None;
        self.slide_from(from);
    }

    /// The shown page slid to rest from `off` (there at once where motion
    /// is off).
    fn slide_from(&mut self, off: i32) {
        self.turn = (off != 0 && self.sys.motion != Motion::None).then_some(Turn {
            off,
            from: off,
            t0: None,
            pen: None,
        });
    }

    /// One step of a slide to rest; whether it goes on.
    fn turn_step(&mut self, ms: u32) -> bool {
        let Some(t) = self.turn.as_mut() else {
            return false;
        };
        if t.pen.is_some() {
            return false;
        }
        let gone = ms.wrapping_sub(*t.t0.get_or_insert(ms)).min(TURN_MS);
        // Ease out: the cube of what is left.
        let (left, span) = ((TURN_MS - gone) as i32, TURN_MS as i32);
        t.off = t.from * left / span * left / span * left / span;
        if t.off == 0 {
            self.turn = None;
        }
        true
    }

    /// An empty page made at place `p`, nothing shown changed.
    fn insert_page(&mut self, p: u8) {
        let (n, i) = (usize::from(self.pages), usize::from(p));
        self.desks.copy_within(i..n, i + 1);
        self.desks[i] = Desk::EMPTY;
        self.pages += 1;
        self.main += u8::from(self.main >= p);
        self.at += u8::from(self.at >= p);
        self.changed = true;
    }

    /// Page `p` (a side page) gone; when it was shown, the one beside it
    /// toward the main page comes in.
    fn remove_page(&mut self, p: u8) {
        if p == self.main || p >= self.pages {
            return;
        }
        if p == self.at {
            let to = if p < self.main { p + 1 } else { p - 1 };
            self.show_page(to);
        }
        let i = usize::from(p);
        self.desks.copy_within(i + 1..usize::from(self.pages), i);
        self.pages -= 1;
        self.main -= u8::from(self.main > p);
        self.at -= u8::from(self.at > p);
        self.changed = true;
    }

    /// Every side page left empty gone: none is left to clear up.
    fn prune(&mut self) {
        let mut p = self.pages;
        while p > 0 {
            p -= 1;
            if p != self.main && self.page_ids(p).is_empty() {
                self.remove_page(p);
            }
        }
    }

    /// Item `id` on the page shown: its place, put last if it wasn't.
    fn put(&mut self, id: u8) -> u8 {
        if let Some(k) = self.desk().iter().position(|&i| i == id) {
            return k as u8;
        }
        let k = self.n;
        self.order[usize::from(k)] = id;
        self.n += 1;
        self.changed = true;
        k
    }

    /// The icon being moved to the page `dir` of this one, a page made for
    /// it if none is there; `false` where there is none and can be none.
    fn carry(&mut self, dir: i32) -> bool {
        let Some(m) = self.moving else { return false };
        let to = match self.beside(dir) {
            Some(p) => p,
            None => {
                // (a side page's only icon would leave it to be made again)
                let alone = !self.on_main() && self.n == 1;
                if alone || usize::from(self.pages) == PAGES {
                    return false;
                }
                let p = if dir < 0 { 0 } else { self.pages };
                self.insert_page(p);
                p
            }
        };
        let id = self.order[usize::from(m.k)];
        let from = self.at;
        self.remove_icon(m.k);
        self.show_page(to);
        let k = self.put(id);
        self.moving = Some(Moving { k, ..m });
        if self.page_ids(from).is_empty() {
            self.remove_page(from);
        }
        self.changed = true;
        true
    }

    /// The D-pad over the page's edge (Launcher3's rule: the row is kept),
    /// or `false` where there is no page that way.
    fn key_turn(&mut self, dir: i32) -> bool {
        let c = self.cols();
        let row = match self.fsel {
            Some(HomeHit::Icon(k)) => {
                let k16 = u16::from(k);
                let edge = if dir < 0 {
                    k16 % c == 0
                } else {
                    k16 % c == c - 1 || k + 1 == self.n
                };
                if !edge {
                    return false;
                }
                let r = self.cell(k16);
                Some(r.y + r.h / 2)
            }
            _ => None,
        };
        let Some(to) = self.beside(dir) else {
            return false;
        };
        self.show_page(to);
        if let Some(y) = row
            && self.n > 0
        {
            let rows = u16::from(self.n).div_ceil(c);
            let (_, h) = self.cell_wh();
            let r = (y.saturating_sub(self.icons_top()) / h).min(rows - 1);
            let k = if dir > 0 { r * c } else { r * c + c - 1 };
            self.fsel = Some(HomeHit::Icon(k.min(u16::from(self.n) - 1) as u8));
        }
        true
    }

    /// The stylus's stroke at `x` leading the page: 1:1 with one beside it,
    /// a third as far with none.
    fn turn_to_pen(&mut self, x: u16, ms: u32) {
        let Some(Turn {
            pen: Some((x0, ax, at)),
            ..
        }) = self.turn
        else {
            return;
        };
        let d = i32::from(x) - i32::from(x0);
        let off = match self.beside(if d < 0 { 1 } else { -1 }) {
            Some(_) => d,
            None => d / 3,
        };
        let back = if ms.wrapping_sub(at) > 40 {
            (x, ms)
        } else {
            (ax, at)
        };
        self.turn = Some(Turn {
            off,
            from: off,
            t0: None,
            pen: Some((x0, back.0, back.1)),
        });
    }

    /// The stylus let go at `x`: on to the page beside it past
    /// [`TURN_PX`] or flicked, else back.
    fn turn_let_go(&mut self, x: u16, ms: u32) {
        let Some(Turn {
            off,
            pen: Some((_, ax, at)),
            ..
        }) = self.turn
        else {
            return;
        };
        let dir = if off < 0 { 1 } else { -1 };
        let v = (i32::from(x) - i32::from(ax)) * 1000 / ms.wrapping_sub(at).max(1) as i32;
        let on = if v.abs() >= FLICK {
            (v < 0) == (off < 0)
        } else {
            off.abs() >= TURN_PX
        };
        let mut rest = off;
        if on && let Some(p) = self.beside(dir) {
            self.show_page(p);
            rest = off + dir * i32::from(W);
        }
        self.slide_from(rest);
    }

    /// The side pages as kept (R811), the main page being shown: all of
    /// them, or none where anything about them can't be.
    fn restore_pages(&mut self, kept: &[u8]) {
        let Some((&head, mut rest)) = kept.split_first() else {
            return;
        };
        let (pages, main) = (head & 15, head >> 4);
        if pages < 2 || usize::from(pages) > PAGES || main >= pages {
            return;
        }
        let mut desks = [Desk::EMPTY; PAGES];
        for p in (0..pages).filter(|&p| p != main) {
            let Some((&n, more)) = rest.split_first() else {
                return;
            };
            let Some(ids) = more.get(..usize::from(n)).filter(|i| i.len() <= N_ITEMS) else {
                return;
            };
            let d = &mut desks[usize::from(p)];
            for &id in ids {
                if usize::from(id) >= N_ITEMS || d.ids[..usize::from(d.n)].contains(&id) {
                    return;
                }
                d.ids[usize::from(d.n)] = id;
                d.n += 1;
            }
            rest = &more[ids.len()..];
        }
        self.desks = desks;
        (self.pages, self.at, self.main) = (pages, main, main);
    }

    /// The icons on the desktop, by item id.
    fn desk(&self) -> &[u8] {
        &self.order[..usize::from(self.n)]
    }

    fn size(&self) -> u16 {
        if self.small { 32 } else { 48 }
    }

    fn cols(&self) -> u16 {
        let side = u16::from(self.gadgets_rect().is_some());
        if self.small { 5 - side } else { 4 - side }
    }

    fn cell_wh(&self) -> (u16, u16) {
        if self.small {
            return (self.icons_w() / self.cols(), 72);
        }
        // Rows of 94, or as little as 80 where that keeps every icon on the
        // page (the owner's rule, 2026-12-15: nothing off the bottom).
        let rows = u16::from(self.n).div_ceil(self.cols()).max(1);
        let fit = (VIEW.h - self.icons_top() - 8) / rows;
        (
            self.icons_w() / self.cols(),
            if fit >= 80 { fit.min(94) } else { 94 },
        )
    }

    /// The widget's rectangle in content rows (from the home's top).
    fn widget_rect(&self) -> Option<Rect> {
        if !self.on_main() {
            return None;
        }
        match self.widget {
            Widget::Large => Some(Rect::new(12, 10, 456, 200)),
            Widget::Small => Some(Rect::new(12, 10, 456, 72)),
            Widget::Off | Widget::Gadgets => None,
        }
    }

    /// W3's column, in content rows, while it is on the main page.
    fn gadgets_rect(&self) -> Option<Rect> {
        (self.widget == Widget::Gadgets && self.on_main())
            .then(|| Rect::new(W - GADGETS_W, 10, GADGETS_W - 12, 4 * 104 - 8))
    }

    /// The icons' width: the screen's, less W3's column beside them.
    fn icons_w(&self) -> u16 {
        W - self.gadgets_rect().map_or(0, |_| GADGETS_W)
    }

    /// The "now playing" line's rectangle in content rows, under the
    /// weather widget, while it is on the desktop.
    fn now_rect(&self) -> Option<Rect> {
        let top = self.widget_rect().map_or(10, |r| r.y + r.h + 8);
        (self.now.shown() && self.on_main())
            .then(|| Rect::new(12, top, self.icons_w() - 24, music::LINE_H))
    }

    /// The icons' top in content rows.
    fn icons_top(&self) -> u16 {
        if !self.on_main() {
            return 18;
        }
        match self.now_rect() {
            Some(r) => r.y + r.h + 12,
            None => self.widget_rect().map_or(10, |r| r.y + r.h + 12),
        }
    }

    /// Where the icon named `label` is on the screen, unscrolled (the
    /// emulator's tests press it there), when it is on the main page.
    #[must_use]
    pub fn icon_at(&self, label: &str) -> Option<Rect> {
        let k = self.order[..usize::from(self.n)]
            .iter()
            .position(|&i| ITEMS[usize::from(i)].label == label.as_bytes())?;
        let r = self.cell(k as u16);
        Some(Rect::new(r.x, VIEW.y + r.y, r.w, r.h))
    }

    /// Icon place `k`'s cell in content rows.
    fn cell(&self, k: u16) -> Rect {
        let (w, h) = self.cell_wh();
        let c = self.cols();
        Rect::new((k % c) * w, self.icons_top() + (k / c) * h, w, h)
    }

    fn content_h(&self) -> u16 {
        let (_, h) = self.cell_wh();
        let icons = self.icons_top() + u16::from(self.n).div_ceil(self.cols()) * h + 8;
        icons.max(self.gadgets_rect().map_or(0, |g| g.y + g.h + 8))
    }

    /// The place in the order a point on screen falls on (a drop).
    fn place_at(&self, x: u16, y: u16) -> u8 {
        let top = i32::from(VIEW.y) - self.list.offset() + i32::from(self.icons_top());
        let (w, h) = self.cell_wh();
        let row = ((i32::from(y) - top).max(0) / i32::from(h)) as u16;
        let col = (x / w).min(self.cols() - 1);
        (row * self.cols() + col).min(u16::from(self.n).saturating_sub(1)) as u8
    }

    // ---- what changes the arrangement ----

    fn sort(&mut self) {
        let by = self.arrange;
        let uses = self.uses;
        let n = usize::from(self.n);
        let key = |id: u8| -> (u32, &'static [u8]) {
            let it = &ITEMS[usize::from(id)];
            match by {
                Arrange::Placed | Arrange::Name => (0, it.label),
                Arrange::Type => (it.kind as u32, it.label),
                Arrange::Used => (255 - u32::from(uses[usize::from(id)]), it.label),
            }
        };
        if by == Arrange::Placed {
            return;
        }
        // Insertion sort: 13 at most.
        let o = &mut self.order[..n];
        for i in 1..n {
            let mut j = i;
            while j > 0 && key(o[j]) < key(o[j - 1]) {
                o.swap(j, j - 1);
                j -= 1;
            }
        }
    }

    /// Every page's icons in order.
    fn sort_all(&mut self) {
        let here = self.at;
        for p in 0..self.pages {
            self.swap(p);
            self.sort();
        }
        self.swap(here);
    }

    fn set_arrange(&mut self, a: Arrange) {
        self.arrange = a;
        self.sort_all();
        self.changed = true;
    }

    /// Icon place `from` moved to `to`, the others making room (C9 A); a
    /// move by hand turns Auto arrange off (as XP).
    fn move_icon(&mut self, from: u8, to: u8) {
        let n = usize::from(self.n);
        let (from, to) = (usize::from(from), usize::from(to));
        if from >= n || to >= n || from == to {
            return;
        }
        let id = self.order[from];
        if from < to {
            self.order.copy_within(from + 1..=to, from);
        } else {
            self.order.copy_within(to..from, to + 1);
        }
        self.order[to] = id;
        self.auto = false;
        self.arrange = Arrange::Placed;
        self.changed = true;
    }

    fn remove_icon(&mut self, k: u8) {
        let n = usize::from(self.n);
        let k = usize::from(k);
        if k < n {
            self.order.copy_within(k + 1..n, k);
            self.n -= 1;
            self.changed = true;
        }
    }

    fn restore_defaults(&mut self) {
        (self.pages, self.at, self.main, self.turn) = (1, 0, 0, None);
        self.order = [0; N_ITEMS];
        self.order[..DEFAULT_DESK.len()].copy_from_slice(&DEFAULT_DESK);
        self.n = DEFAULT_DESK.len() as u8;
        self.arrange = Arrange::Placed;
        self.auto = false;
        self.changed = true;
    }

    /// Item `id` opened: counted, put first in the recent strip, and the
    /// shell sent there.
    fn open(&mut self, id: u8) -> Reply {
        let Some(it) = ITEMS.get(usize::from(id)) else {
            return Reply::Nothing;
        };
        let u = &mut self.uses[usize::from(id)];
        *u = u.saturating_add(1);
        let at = self.recent.iter().position(|&r| r == id).unwrap_or(5);
        self.recent.copy_within(0..at, 1);
        self.recent[0] = id;
        if self.auto && self.arrange == Arrange::Used {
            self.sort_all();
        }
        self.changed = true;
        Reply::Open(it.to)
    }

    // ---- pictures ----

    /// The icons wanted at size index `s`, as a mask of [`ICONS`].
    fn wanted(&self, s: usize) -> u32 {
        let bit = |i: u8| 1u32 << i;
        let desk = || {
            // (every page's, so a turn never waits for the card)
            (0..self.pages)
                .flat_map(|p| self.page_ids(p))
                .fold(0, |m, &id| m | bit(ITEMS[usize::from(id)].icon))
        };
        match s {
            0 if !self.small => desk(),
            1 => {
                let strip = self
                    .recent
                    .iter()
                    .fold(0, |m, &id| m | bit(ITEMS[usize::from(id)].icon));
                strip | if self.small { desk() } else { 0 }
            }
            2 => {
                ITEMS.iter().fold(0, |m, it| m | bit(it.icon))
                    | bit(I_TODAY)
                    | bit(I_PROGRAMS)
                    | bit(I_SETTINGS)
                    | bit(I_HELP)
                    | bit(I_SEARCH)
            }
            _ => 0,
        }
    }

    fn have(&self, s: usize) -> u32 {
        self.pics[s]
            .iter()
            .enumerate()
            .fold(0, |m, (i, p)| if p.is_some() { m | 1 << i } else { m })
    }

    /// The next file to ask the card for, if a picture is wanted.
    fn next_pack(&self) -> Option<u8> {
        for s in 0..PACKS.len() {
            if self.missing & 1 << s == 0 && self.wanted(s) & !self.have(s) != 0 {
                return Some(s as u8);
            }
        }
        (self.missing & 1 << 3 == 0
            && self.wx_pic.is_none()
            && matches!(self.widget, Widget::Large | Widget::Small))
        .then_some(3)
    }

    /// The pictures no longer wanted given back to the store.
    fn tidy(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        for s in 0..PACKS.len() {
            let w = self.wanted(s);
            for (i, p) in self.pics[s].iter_mut().enumerate() {
                if w & 1 << i == 0
                    && let Some(q) = p.take()
                {
                    pics.free(q);
                }
            }
        }
    }

    /// The card's file `s` (of [`PACKS`], 3 the widget's): its wanted
    /// icons cut into pictures.
    fn take_pack(&mut self, s: u8, body: &[u8], cx: &Ctx) {
        let Some(pics) = cx.pics else {
            // No store (a PC check): drawn plainly, never asked again.
            self.missing |= 1 << s;
            return;
        };
        let put = |side: u16, from: &[u8]| -> Option<Pic> {
            let n = usize::from(side) * usize::from(side);
            if from.len() < n * 4 {
                return None;
            }
            let p = pics.alloc(side, side)?;
            pics.write(p, |px| {
                for (o, b) in px.iter_mut().zip(from.as_chunks::<4>().0).take(n) {
                    *o = u32::from_le_bytes(*b);
                }
            });
            Some(p)
        };
        if s == 3 {
            self.wx_pic = put(WX_SIDE, body);
            return;
        }
        let k = usize::from(s);
        let side = PACKS[k].1;
        let each = usize::from(side) * usize::from(side) * 4;
        let want = self.wanted(k) & !self.have(k);
        for i in 0..ICONS.len() {
            if want & 1 << i != 0 {
                let p = body
                    .get(i * each..(i + 1) * each)
                    .and_then(|b| put(side, b));
                if p.is_none() {
                    // A short file or a full store: drawn plainly from now.
                    self.missing |= 1 << s;
                }
                self.pics[k][i] = p;
            }
        }
    }

    // ---- drawing ----

    /// Icon `icon` at `side` (48, 32 or 24) with its top left at x, y; a
    /// plain key with its initial while its picture isn't in (never
    /// nothing: the owner's rule, a missing part draws plainly).
    fn icon(&self, f: &mut Frame, cx: &Ctx, icon: u8, side: u16, x: u16, y: i32) {
        let k = PACKS.iter().position(|p| p.1 == side).unwrap_or(2);
        if let Some(p) = self.pics[k].get(usize::from(icon)).copied().flatten() {
            if let Ok(y) = i16::try_from(y) {
                f.push(Cmd::Pic { x, y, pic: p });
            }
            return;
        }
        let Ok(y) = u16::try_from(y) else { return };
        let r = Rect::new(x, y, side, side);
        kit::key(f, cx, r, KeyState::Rest);
        let name = ICONS
            .get(usize::from(icon))
            .map_or(&b"?"[..], |n| &n.as_bytes()[..1]);
        let font = if side >= 32 {
            cx.fonts.ui
        } else {
            cx.fonts.label
        };
        kit::centred(f, r, y + side / 2 + 7, font, TEXT, name);
    }

    /// Words with a soft pill and shadow (a label on any wallpaper: XP's
    /// shadow alone was unreadable on the bright sunset). On a key (the
    /// pressed icon's glass, `on_key`) no pill: the key's glass is the
    /// words' backing, as Windows 7 writes a selected icon's name on its
    /// highlight (the owner, 2026-12-04: a box behind the words on the key
    /// is against the design language; R487 had shown the wallpaper
    /// through it).
    fn label(f: &mut Frame, cx: &Ctx, cell: Rect, y: u16, s: &[u8], on_key: bool) {
        let w = cx.fonts.ui.width(s);
        let x = cell.x + cell.w.saturating_sub(w) / 2;
        // A name over the wallpaper has no box behind it (the owner, kit
        // os-0021: "big ugly boxes behind other text ... they should ALL
        // be fixed"; the desktop's names had kept theirs): the shell gives
        // every word over the wallpaper its glyphs' own soft glow (R722).
        // On a key the word has its 1 px shadow, as every key's has.
        if on_key {
            f.text(x + 1, y + 1, cx.fonts.ui, SHADOW, s);
        }
        f.text(x, y, cx.fonts.ui, WHITE, s);
    }

    fn widget_draw(&mut self, f: &mut Frame, cx: &Ctx, top: i32) {
        let Some(c) = self.widget_rect() else { return };
        let y = top + i32::from(c.y);
        // Cut where its top is above the screen's (R540), never left out.
        let Some(r) = kit::panel_at(f, cx, c.x, y, c.w, c.h) else {
            return;
        };
        self.hits.add(r.intersect(&VIEW), HomeHit::Widget);
        // A row `d` px under the widget's top, if on the screen (its top may
        // be above it, R540: what lies there is under the bar).
        let at = |d: i32| u16::try_from(y + d).ok();
        let w = &self.wx;
        let mut deg = Text::<12>::EMPTY;
        let temp = |out: &mut Text<12>, t: i16| {
            let mut b = [0u8; 12];
            let mut o = rp_app::Bytes::new(&mut b);
            let _ = core::fmt::Write::write_fmt(&mut o, format_args!("{t}"));
            let n = o.len();
            let mut v = [0u8; 12];
            v[..n].copy_from_slice(&b[..n]);
            v[n] = DEG;
            *out = Text::of(&v[..=n]);
        };
        let pic = w.icon.or(self.wx_pic);
        // The sky's picture (the forecast cards' 66 px) or the Weather
        // icon (64), centred on the box of `side`.
        let draw_pic = |f: &mut Frame, side: u16, x: u16, y: u16| match pic {
            Some(p) if p.w.abs_diff(side) <= 2 && p.h.abs_diff(side) <= 2 => f.push(Cmd::Pic {
                x: (i32::from(x) - (i32::from(p.w) - i32::from(side)) / 2) as u16,
                y: (i32::from(y) - (i32::from(p.h) - i32::from(side)) / 2) as i16,
                pic: p,
            }),
            _ => {}
        };
        if !w.known {
            if let Some(ty) = at(28) {
                kit::text(f, r.x + 16, ty, cx.fonts.label, DIM, b"WEATHER");
            }
            if let Some(ty) = at(56) {
                kit::text(f, r.x + 16, ty, cx.fonts.ui, TEXT, b"No forecast yet");
            }
            return;
        }
        temp(&mut deg, w.temp);
        match self.widget {
            Widget::Large => {
                // PLACE  MON 1 JAN
                let mut head = [0u8; 40];
                let mut o = rp_app::Bytes::new(&mut head);
                for &b in w.place.get() {
                    o.push(&[b.to_ascii_uppercase()]);
                }
                o.push(b"  ");
                let d = rp_pim::date::date_of(cx.now.day);
                const DAYS: [&[u8]; 7] = [b"MON", b"TUE", b"WED", b"THU", b"FRI", b"SAT", b"SUN"];
                const MONTHS: [&[u8]; 12] = [
                    b"JAN", b"FEB", b"MAR", b"APR", b"MAY", b"JUN", b"JUL", b"AUG", b"SEP", b"OCT",
                    b"NOV", b"DEC",
                ];
                o.push(DAYS[usize::from(rp_pim::date::weekday(cx.now.day))]);
                let _ = core::fmt::Write::write_fmt(&mut o, format_args!(" {} ", d.day));
                o.push(MONTHS[usize::from(d.month.clamp(1, 12) - 1)]);
                let n = o.len();
                if let Some(ty) = at(26) {
                    kit::text(f, r.x + 16, ty, cx.fonts.label, DIM, &head[..n]);
                }
                if let Some(ty) = at(96) {
                    // the big digits' font has its sign after the colon
                    // (rp_weather::DEG_BIG)
                    let mut big = [0u8; 12];
                    let n = deg.get().len();
                    big[..n].copy_from_slice(deg.get());
                    big[n - 1] = b';';
                    f.text(r.x + 14, ty, cx.fonts.big, TEXT, &big[..n]);
                }
                if let Some(ty) = at(124) {
                    kit::text(f, r.x + 18, ty, cx.fonts.ui, TEXT, w.sky.get());
                }
                let mut hl = [0u8; 32];
                let mut o = rp_app::Bytes::new(&mut hl);
                let _ = core::fmt::Write::write_fmt(&mut o, format_args!("High {}", w.high));
                o.push(&[DEG]);
                let _ = core::fmt::Write::write_fmt(&mut o, format_args!("  Low {}", w.low));
                o.push(&[DEG]);
                let n = o.len();
                if let Some(ty) = at(148) {
                    kit::text(f, r.x + 18, ty, cx.fonts.ui, DIM, &hl[..n]);
                }
                // The sky's picture at Hourly's 160 px in the top right,
                // centred on the 150 rows above the five days (R544: the
                // 66 px one was "too small"); the 66 px one only until the
                // big one is made. Any big one is drawn: a size check here
                // (it was `p.h <= 150`) turned every square sky, the sun's
                // 160 x 160, into the small one, on every sunny day (R596,
                // the owner, the third time, 2026-12-11: "this needs to be
                // permanently fixed"); its rays' clear rows may reach 5
                // into the margins.
                match w.big {
                    Some(p) => {
                        let room = 150 - i32::from(p.h);
                        if let Ok(ty) = i16::try_from(y + room / 2) {
                            f.push(Cmd::Pic {
                                x: r.right() - 12 - p.w,
                                y: ty,
                                pic: p,
                            });
                        }
                    }
                    _ => {
                        if let Some(ty) = at(26) {
                            draw_pic(f, WX_SIDE, r.right() - 92, ty);
                        }
                    }
                }
                // The next five days, from the forecast the shell holds.
                let step = (r.w - 24) / 5;
                for (k, d) in
                    (0u16..).zip(cx.forecast.iter().filter(|d| d.day > cx.now.day).take(5))
                {
                    let c = Rect::new(r.x + 12 + k * step, r.y + r.h - 40, step, 36);
                    let wd = DAYS[usize::from(rp_pim::date::weekday(d.day))];
                    kit::centred(f, c, c.y + 14, cx.fonts.label, DIM, wd);
                    let mut t = [0u8; 16];
                    let mut o = rp_app::Bytes::new(&mut t);
                    let _ =
                        core::fmt::Write::write_fmt(&mut o, format_args!("{}/{}", d.high, d.low));
                    let n = o.len();
                    kit::centred(f, c, c.y + 34, cx.fonts.ui, TEXT, &t[..n]);
                }
                f.tint(
                    Rect::new(r.x + 14, r.y + r.h - 46, r.w - 28, 1),
                    0x40FF_FFFF,
                );
            }
            Widget::Small => {
                if let Some(ty) = at(4) {
                    draw_pic(f, WX_SIDE, r.x + 6, ty);
                }
                if let Some(ty) = at(46) {
                    f.text(r.x + 76, ty, cx.fonts.title, TEXT, deg.get());
                }
                if let Some(ty) = at(30) {
                    kit::text(f, r.x + 170, ty, cx.fonts.ui, TEXT, w.sky.get());
                }
                let mut hl = [0u8; 40];
                let mut o = rp_app::Bytes::new(&mut hl);
                for &b in w.place.get() {
                    o.push(&[b.to_ascii_uppercase()]);
                }
                let _ = core::fmt::Write::write_fmt(
                    &mut o,
                    format_args!("  H {}  L {}", w.high, w.low),
                );
                let n = o.len();
                if let Some(ty) = at(54) {
                    kit::text(f, r.x + 170, ty, cx.fonts.label, DIM, &hl[..n]);
                }
            }
            Widget::Off | Widget::Gadgets => {}
        }
    }

    /// W3's column at content `top`: four glass gadgets, each opening its
    /// app (the weather, the next appointment, the tasks due, whose
    /// device it is), each cut where the screen's top cuts it (R540).
    fn gadgets_draw(&mut self, f: &mut Frame, cx: &Ctx, top: i32) {
        let Some(c) = self.gadgets_rect() else { return };
        let g = Glance::read(cx);
        self.glance = g;
        let hit_of = [
            HomeHit::Gadget(Place::Weather),
            HomeHit::Gadget(Place::App(0)),
            HomeHit::Gadget(Place::App(2)),
            HomeHit::Gadget(Place::App(5)),
        ];
        let w = c.w;
        for (k, hit) in hit_of.into_iter().enumerate() {
            let y = top + i32::from(c.y) + k as i32 * 104;
            let Some(r) = kit::panel_at(f, cx, c.x, y, w, 96) else {
                continue;
            };
            self.hits.add(r.intersect(&VIEW), hit);
            let at = |d: i32| u16::try_from(y + d).ok();
            let x = c.x + 10;
            let label: &[u8] = [&b"WEATHER"[..], b"NEXT", b"TASKS", b"OWNER"][k];
            if let Some(ty) = at(20) {
                kit::text(f, x, ty, cx.fonts.label, DIM, label);
            }
            let inner = w - 20;
            match k {
                0 => {
                    let wx = &self.wx;
                    if !wx.known {
                        if let Some(ty) = at(52) {
                            kit::fitted(f, x, ty, cx.fonts.ui, TEXT, b"No forecast", inner);
                        }
                        continue;
                    }
                    let mut b = [0u8; 12];
                    let mut o = rp_app::Bytes::new(&mut b);
                    let _ = core::fmt::Write::write_fmt(&mut o, format_args!("{}", wx.temp));
                    let mut n = o.len();
                    b[n] = DEG;
                    n += 1;
                    if let Some(ty) = at(60) {
                        f.text(x, ty, cx.fonts.title, TEXT, &b[..n]);
                    }
                    if let Some(ty) = at(84) {
                        kit::fitted(f, x, ty, cx.fonts.label, DIM, wx.sky.get(), inner);
                    }
                }
                1 => match (g.ready, g.next) {
                    (false, _) => {
                        if let Some(ty) = at(52) {
                            kit::fitted(f, x, ty, cx.fonts.ui, DIM, b"Loading", inner);
                        }
                    }
                    (true, None) => {
                        if let Some(ty) = at(52) {
                            kit::fitted(f, x, ty, cx.fonts.ui, DIM, b"Nothing more", inner);
                        }
                        if let Some(ty) = at(74) {
                            kit::fitted(f, x, ty, cx.fonts.ui, DIM, b"today", inner);
                        }
                    }
                    (true, Some((key, t, n))) => {
                        let when: Text<12> = match key {
                            0 => Text::of(b"All day"),
                            m => Text::of(rp_app::clock::time(m - 1, cx.clock12).get()),
                        };
                        if let Some(ty) = at(48) {
                            kit::fitted(f, x, ty, cx.fonts.ui, TEXT, when.get(), inner);
                        }
                        // The title on two lines at most.
                        let mut row = 0;
                        kit::wrap(cx.fonts.label, &t[..usize::from(n)], inner, &mut |piece| {
                            if row < 2
                                && let Some(ty) = at(70 + row * 20)
                            {
                                kit::text(f, x, ty, cx.fonts.label, TEXT, piece);
                            }
                            row += 1;
                        });
                    }
                },
                2 => {
                    let mut b = [0u8; 16];
                    let mut o = rp_app::Bytes::new(&mut b);
                    let _ = if g.due == 0 {
                        core::fmt::Write::write_str(&mut o, "None due")
                    } else {
                        core::fmt::Write::write_fmt(&mut o, format_args!("{} due", g.due))
                    };
                    let n = o.len();
                    if let Some(ty) = at(50) {
                        kit::fitted(f, x, ty, cx.fonts.ui, TEXT, &b[..n], inner);
                    }
                    if g.late > 0 {
                        let mut l = [0u8; 16];
                        let mut o = rp_app::Bytes::new(&mut l);
                        let _ =
                            core::fmt::Write::write_fmt(&mut o, format_args!("{} late", g.late));
                        let n = o.len();
                        if let Some(ty) = at(70) {
                            kit::fitted(f, x, ty, cx.fonts.label, kit::LATE, &l[..n], inner);
                        }
                    }
                    if g.due > 0
                        && let Some(ty) = at(88)
                    {
                        let (t, n) = &g.first;
                        kit::fitted(f, x, ty, cx.fonts.label, DIM, &t[..usize::from(*n)], inner);
                    }
                }
                _ => {
                    let (t, n) = &g.owner;
                    let (shown, col): (&[u8], _) = if *n > 0 {
                        (&t[..usize::from(*n)], TEXT)
                    } else {
                        (b"Set in Settings", DIM)
                    };
                    let mut row = 0;
                    kit::wrap(cx.fonts.ui, shown, inner, &mut |piece| {
                        if row < 2
                            && let Some(ty) = at(50 + row * 24)
                        {
                            kit::text(f, x, ty, cx.fonts.ui, col, piece);
                        }
                        row += 1;
                    });
                }
            }
        }
    }

    fn icons_draw(&mut self, f: &mut Frame, cx: &Ctx, top: i32) {
        let size = self.size();
        let lifted = self.moving.map(|m| m.k);
        for k in 0..self.n {
            let c = self.cell(u16::from(k));
            let y = top + i32::from(c.y);
            if !self.list.shows(VIEW, y, i32::from(c.h)) {
                continue;
            }
            let id = self.order[usize::from(k)];
            let it = ITEMS[usize::from(id)];
            let on =
                matches!(self.press, Some(Press { hit: Some(HomeHit::Icon(p)), .. }) if p == k);
            if let Ok(sy) = u16::try_from(y) {
                let cell = Rect::new(c.x, sy, c.w, c.h);
                self.hits.add(cell.intersect(&VIEW), HomeHit::Icon(k));
                if lifted == Some(k) {
                    // Its place outlined where it will land (D3).
                    f.push(Cmd::Outline {
                        r: Rect::new(cell.x + 4, cell.y, cell.w - 8, cell.h - 4),
                        color: 0xFF7F_D0FF,
                    });
                    f.push(Cmd::Tint {
                        r: Rect::new(cell.x + 5, cell.y + 1, cell.w - 10, cell.h - 6),
                        color: 0x307F_D0FF,
                    });
                    if self.moving.is_some_and(|m| m.pen.is_some()) {
                        continue;
                    }
                }
                if on {
                    kit::key(
                        f,
                        cx,
                        Rect::new(cell.x + 6, cell.y, cell.w - 12, cell.h - 2),
                        KeyState::On,
                    );
                }
            }
            let x = c.x + (c.w - size) / 2;
            self.icon(f, cx, it.icon, size, x, y + 6);
            if let Ok(ly) = u16::try_from(y + i32::from(c.h) - 16) {
                Self::label(f, cx, Rect::new(c.x, 0, c.w, 0), ly, it.label, on);
            }
        }
    }

    /// The stylus carrying an icon: drawn under the pen, a shadow below
    /// (over the pages, which may be turning under it).
    fn carried_draw(&self, f: &mut Frame, cx: &Ctx) {
        let size = self.size();
        if let Some(Moving {
            k,
            pen: Some((px, py)),
        }) = self.moving
        {
            let it = ITEMS[usize::from(self.order[usize::from(k)])];
            let x = px.saturating_sub(size / 2);
            let y = py.saturating_sub(size / 2 + 10);
            f.push(Cmd::Fill {
                r: Rect::new(x + 6, y + size + 4, size - 12, 5),
                color: 0x4000_0000,
            });
            self.icon(f, cx, it.icon, size, x, i32::from(y));
        }
    }

    /// A menu row (D2, D4): its words, the blue glow on the D-pad's row,
    /// an arrow for one that opens another, a tick for one that is on.
    fn row_draw(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        r: Rect,
        words: (&[u8], bool, Option<bool>),
        on: bool,
        hit: MenuRow,
    ) {
        let (word, more, check) = words;
        if on {
            kit::key(f, cx, r, KeyState::On);
        }
        let mut x = r.x + 12;
        if let Some(c) = check {
            let b = Rect::new(x, r.y + (r.h - 18) / 2, 18, 18);
            f.push(Cmd::Outline { r: b, color: TEXT });
            if c {
                f.push(Cmd::Tint {
                    r: Rect::new(b.x + 4, b.y + 4, 10, 10),
                    color: TEXT,
                });
            }
            x += 28;
        }
        kit::text(f, x, r.y + r.h / 2 + 7, cx.fonts.ui, TEXT, word);
        if more {
            kit::right(f, r.right() - 12, r.y + r.h / 2 + 7, cx.fonts.ui, DIM, b">");
        }
        self.hits.add(r, HomeHit::Row(hit));
    }

    /// The rows of the menu open, in the D-pad's order.
    fn menu_rows(&self) -> &'static [MenuRow] {
        use MenuRow as M;
        match self.menu {
            Menu::Icon(_) => &[
                M::Open,
                M::Rename,
                M::ChangeIcon,
                M::Move,
                M::Remove,
                M::IconProps,
            ],
            Menu::Desk(None) => &[
                M::NewShortcut,
                M::NewFolder,
                M::ArrangeBy,
                M::AutoArrange,
                M::AlignGrid,
                M::IconSize,
                M::WidgetSize,
                M::MusicLine,
                M::Pages,
                M::Wallpaper,
                M::DeskProps,
            ],
            Menu::Desk(Some(Sub::Add)) => &ADD_ROWS,
            Menu::Desk(Some(Sub::Pages)) => {
                match (usize::from(self.pages) == PAGES, self.on_main()) {
                    (true, true) => &[M::PagesFull],
                    (true, false) => &[M::PageRemove],
                    (false, true) => &[M::PageLeft, M::PageRight],
                    (false, false) => &[M::PageLeft, M::PageRight, M::PageRemove],
                }
            }
            Menu::Desk(Some(Sub::Arrange)) => &[
                M::By(Arrange::Name),
                M::By(Arrange::Type),
                M::By(Arrange::Used),
            ],
            Menu::Desk(Some(Sub::Size)) => &[M::Size(false), M::Size(true)],
            Menu::Desk(Some(Sub::Widget)) => &[
                M::Wid(Widget::Large),
                M::Wid(Widget::Small),
                M::Wid(Widget::Gadgets),
                M::Wid(Widget::Off),
            ],
            Menu::Props => &[M::Restore, M::Close],
            Menu::None => &[],
        }
    }

    fn row_words(&self, m: MenuRow) -> (&'static [u8], bool, Option<bool>) {
        use MenuRow as M;
        match m {
            M::Open => (b"Open", false, None),
            M::Rename => (b"Rename", false, None),
            M::ChangeIcon => (b"Change icon...", false, None),
            M::Move => (b"Move", false, None),
            M::Remove => (b"Remove from desktop", false, None),
            M::IconProps => (b"Properties", false, None),
            M::NewShortcut => (b"Add icons", true, None),
            M::Pages => (b"Pages", true, None),
            M::PageLeft => (b"Add on the left", false, None),
            M::PageRight => (b"Add on the right", false, None),
            M::PageRemove => (b"Remove this page", false, None),
            M::PagesFull => (b"Five at most", false, None),
            M::Add(id) => (
                ITEMS[usize::from(id)].label,
                false,
                Some(self.desk().contains(&id)),
            ),
            M::NewFolder => (b"New folder", false, None),
            M::ArrangeBy => (b"Arrange icons by", true, None),
            M::AutoArrange => (b"Auto arrange", false, Some(self.auto)),
            M::AlignGrid => (b"Align to grid", false, Some(true)),
            M::IconSize => (b"Icon size", true, None),
            M::WidgetSize => (b"Weather widget", true, None),
            M::MusicLine => (b"Music player", false, Some(self.now.shown())),
            M::Wallpaper => (b"Change wallpaper...", false, None),
            M::DeskProps => (b"Properties", false, None),
            M::By(a) => (
                match a {
                    Arrange::Name | Arrange::Placed => b"Name",
                    Arrange::Type => b"Type",
                    Arrange::Used => b"Most used",
                },
                false,
                Some(self.arrange == a),
            ),
            M::Size(s) => (
                if s { b"Small (32)" } else { b"Large (48)" },
                false,
                Some(self.small == s),
            ),
            M::Wid(w) => (
                match w {
                    Widget::Large => b"Large",
                    Widget::Small => b"Small",
                    Widget::Gadgets => b"Gadgets",
                    Widget::Off => b"Off",
                },
                false,
                Some(self.widget == w),
            ),
            M::Restore => (b"Restore default icons", false, None),
            M::Close => (b"Close", false, None),
        }
    }

    fn menu_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        if self.menu == Menu::None {
            return;
        }
        // A tap outside closes it (that tap does nothing else).
        self.hits.add(VIEW, HomeHit::Away);
        let rh = 42u16;
        let (main, sub): (&[MenuRow], Option<&[MenuRow]>) = match self.menu {
            Menu::Desk(Some(_)) => {
                let keep_sub = self.menu;
                let s = self.menu_rows();
                self.menu = Menu::Desk(None);
                let m = self.menu_rows();
                self.menu = keep_sub;
                (m, Some(s))
            }
            _ => (self.menu_rows(), None),
        };
        let gaps = |rows: &[MenuRow]| {
            rows.iter()
                .filter(|r| {
                    matches!(
                        r,
                        MenuRow::Rename
                            | MenuRow::IconProps
                            | MenuRow::ArrangeBy
                            | MenuRow::WidgetSize
                            | MenuRow::DeskProps
                    )
                })
                .count() as u16
        };
        let h = main.len() as u16 * rh + gaps(main) * 5 + 16;
        let (x, y) = match self.menu {
            Menu::Icon(k) => {
                let c = self.cell(u16::from(k));
                let top = i32::from(VIEW.y) - self.list.offset() + i32::from(c.y + c.h / 2);
                let x = if c.x + c.w / 2 > W / 2 { 16 } else { 180 };
                let y = top.clamp(
                    i32::from(VIEW.y) + 4,
                    i32::from(VIEW.bottom()) - i32::from(h) - 4,
                );
                (x, y as u16)
            }
            Menu::Props => (60, 200),
            _ => (40, 96),
        };
        let w = if matches!(self.menu, Menu::Props) {
            360
        } else {
            284
        };
        let p = Rect::new(x, y, w, h + if self.menu == Menu::Props { 60 } else { 0 });
        kit::panel(f, cx, p);
        self.hits.add(p, HomeHit::Row(MenuRow::Close));
        let mut ry = p.y + 8;
        if self.menu == Menu::Props {
            kit::text(f, p.x + 14, ry + 22, cx.fonts.label, DIM, b"DESKTOP");
            let mut t = [0u8; 48];
            let mut o = rp_app::Bytes::new(&mut t);
            let _ = core::fmt::Write::write_fmt(
                &mut o,
                format_args!("{} icons, {} px", self.n, self.size()),
            );
            let n = o.len();
            kit::text(f, p.x + 14, ry + 50, cx.fonts.ui, TEXT, &t[..n]);
            ry += 60;
        }
        let on_main = if sub.is_some() { None } else { Some(self.row) };
        for (k, &m) in main.iter().enumerate() {
            if matches!(
                m,
                MenuRow::Rename
                    | MenuRow::IconProps
                    | MenuRow::ArrangeBy
                    | MenuRow::WidgetSize
                    | MenuRow::DeskProps
            ) {
                f.tint(Rect::new(p.x + 8, ry + 2, p.w - 16, 1), 0x40FF_FFFF);
                ry += 5;
            }
            let (word, more, check) = self.row_words(m);
            let open_sub = matches!(self.menu, Menu::Desk(Some(s)) if s.row() == m);
            let r = Rect::new(p.x + 8, ry, p.w - 16, rh);
            self.row_draw(
                f,
                cx,
                r,
                (word, more, check),
                on_main == Some(k as u8) || open_sub,
                m,
            );
            ry += rh;
        }
        // The sub-menu over the main one.
        if let Some(s) = sub {
            let open = main
                .iter()
                .position(|&m| matches!(self.menu, Menu::Desk(Some(s)) if s.row() == m))
                .unwrap_or(0) as u16;
            let at_y = p.y + 8 + open * rh + 10;
            // (the list of every program: its rows a little closer, so it
            // stands whole on the page)
            let rh = if s.len() > 10 { 40 } else { rh };
            let sw = match self.menu {
                Menu::Desk(Some(Sub::Add | Sub::Pages)) => 216,
                _ => 190,
            };
            let sp = Rect::new(
                (p.right() - 24).min(W - sw - 6),
                at_y.min(VIEW.bottom() - s.len() as u16 * rh - 20),
                sw,
                s.len() as u16 * rh + 16,
            );
            kit::panel(f, cx, sp);
            self.hits.add(sp, HomeHit::Row(MenuRow::Close));
            for (k, &m) in s.iter().enumerate() {
                let (word, more, check) = self.row_words(m);
                let r = Rect::new(sp.x + 8, sp.y + 8 + k as u16 * rh, sp.w - 16, rh);
                self.row_draw(f, cx, r, (word, more, check), self.row == k as u8, m);
            }
        }
    }

    // ---- the home's input ----

    /// A menu row chosen (by the stylus or the centre key).
    fn act(&mut self, m: MenuRow) -> Reply {
        use MenuRow as M;
        let at = match self.menu {
            Menu::Icon(k) => Some(k),
            _ => None,
        };
        let close = |s: &mut Self| {
            s.menu = Menu::None;
            s.row = 0;
        };
        match m {
            M::Open => {
                close(self);
                match at {
                    Some(k) => self.open(self.order[usize::from(k)]),
                    None => Reply::Redraw,
                }
            }
            M::Rename => {
                close(self);
                Reply::Open(not_yet(b"Rename"))
            }
            M::ChangeIcon => {
                close(self);
                Reply::Open(not_yet(b"Change icon"))
            }
            M::IconProps => {
                close(self);
                Reply::Open(not_yet(b"Properties"))
            }
            M::Move => {
                close(self);
                if let Some(k) = at {
                    self.moving = Some(Moving { k, pen: None });
                }
                Reply::Redraw
            }
            M::Remove => {
                close(self);
                if let Some(k) = at {
                    self.remove_icon(k);
                    self.fsel = None;
                }
                Reply::Redraw
            }
            M::NewShortcut => {
                self.menu = Menu::Desk(Some(Sub::Add));
                self.row = 0;
                Reply::Redraw
            }
            M::Add(id) => {
                match self.desk().iter().position(|&i| i == id) {
                    Some(k) => self.remove_icon(k as u8),
                    None => {
                        self.put(id);
                        if self.auto {
                            self.sort();
                        }
                    }
                }
                // the list stays open for the next
                Reply::Redraw
            }
            M::Pages => {
                self.menu = Menu::Desk(Some(Sub::Pages));
                self.row = 0;
                Reply::Redraw
            }
            M::PageLeft | M::PageRight => {
                let p = self.at + u8::from(m == M::PageRight);
                self.insert_page(p);
                self.show_page(p);
                // the new page, and what to put on it
                self.menu = Menu::Desk(Some(Sub::Add));
                self.row = 0;
                Reply::Animate
            }
            M::PageRemove => {
                close(self);
                let (gone, n, ids) = (self.at, self.n, self.order);
                // its icons the main page lacks go there
                self.swap(self.main);
                for &id in &ids[..usize::from(n)] {
                    self.put(id);
                }
                self.swap(gone);
                self.remove_page(gone);
                Reply::Animate
            }
            M::PagesFull => {
                close(self);
                Reply::Redraw
            }
            M::NewFolder => {
                close(self);
                Reply::Open(not_yet(b"New folder"))
            }
            M::ArrangeBy => {
                self.menu = Menu::Desk(Some(Sub::Arrange));
                self.row = 0;
                Reply::Redraw
            }
            M::IconSize => {
                self.menu = Menu::Desk(Some(Sub::Size));
                self.row = u8::from(self.small);
                Reply::Redraw
            }
            M::MusicLine => {
                let on = !self.now.shown();
                close(self);
                self.now.set_on(on);
                self.changed = true;
                self.list.top();
                self.fsel = None;
                Reply::Redraw
            }
            M::WidgetSize => {
                self.menu = Menu::Desk(Some(Sub::Widget));
                self.row = match self.widget {
                    Widget::Large => 0,
                    Widget::Small => 1,
                    Widget::Gadgets => 2,
                    Widget::Off => 3,
                };
                Reply::Redraw
            }
            M::AutoArrange => {
                self.auto = !self.auto;
                if self.auto && self.arrange == Arrange::Placed {
                    self.arrange = Arrange::Name;
                }
                if self.auto {
                    self.sort_all();
                }
                self.changed = true;
                Reply::Redraw
            }
            M::AlignGrid => {
                close(self);
                // Free placement isn't built: icons always sit on the grid.
                Reply::Open(not_yet(b"Free placement"))
            }
            M::Wallpaper => {
                close(self);
                Reply::Open(Place::Wallpaper)
            }
            M::DeskProps => {
                self.menu = Menu::Props;
                self.row = 0;
                Reply::Redraw
            }
            M::By(a) => {
                close(self);
                self.set_arrange(a);
                Reply::Redraw
            }
            M::Size(s) => {
                close(self);
                self.small = s;
                self.changed = true;
                self.list.top();
                self.fsel = None;
                Reply::Redraw
            }
            M::Wid(w) => {
                close(self);
                self.widget = w;
                self.changed = true;
                self.list.top();
                self.fsel = None;
                Reply::Redraw
            }
            M::Restore => {
                close(self);
                self.restore_defaults();
                Reply::Redraw
            }
            M::Close => {
                close(self);
                Reply::Redraw
            }
        }
    }

    /// A tap on the home's target `h`.
    fn tap(&mut self, h: HomeHit) -> Reply {
        match h {
            HomeHit::Widget => Reply::Open(Place::Weather),
            HomeHit::Gadget(p) => Reply::Open(p),
            // the line opens the Music page; its keys are the player's
            // (R1008: `Ring` lifts the carousel since R701; the page is `Page`)
            HomeHit::Now(3) => Reply::Open(Place::Page(rp_app::system::PAGE_MUSIC)),
            HomeHit::Now(k) => {
                self.now.press(k);
                Reply::Redraw
            }
            HomeHit::Icon(k) => match self.order.get(usize::from(k)) {
                Some(&id) if k < self.n => self.open(id),
                _ => Reply::Nothing,
            },
            HomeHit::Row(m) => self.act(m),
            HomeHit::Away => {
                self.menu = Menu::None;
                Reply::Redraw
            }
            HomeHit::Wall => Reply::Nothing,
        }
    }

    fn home_key(&mut self, k: Key) -> Reply {
        // An icon carried by the arrows (Move): left and right one place,
        // up and down a row; the centre or a softkey puts it down.
        if let Some(Moving { k: at, pen: None }) = self.moving {
            let c = self.cols();
            let n = u16::from(self.n);
            let at16 = u16::from(at);
            // Over the page's edge: to the page there (R811), one made past
            // the first place or the last.
            let dir = match k {
                Key::Left if at16 % c == 0 => -1,
                Key::Right if at16 % c == c - 1 || at16 + 1 == n => 1,
                _ => 0,
            };
            if dir != 0
                && (self.beside(dir).is_some() || at == 0 || at16 + 1 == n)
                && self.carry(dir)
            {
                return Reply::Animate;
            }
            let to = match k {
                Key::Left => at16.checked_sub(1),
                Key::Right => (at16 + 1 < n).then_some(at16 + 1),
                Key::Up => at16.checked_sub(c),
                Key::Down => (at16 + c < n).then_some(at16 + c),
                Key::Enter | Key::SoftLeft | Key::SoftRight => {
                    self.moving = None;
                    return Reply::Redraw;
                }
                Key::App => None,
            };
            if let Some(to) = to {
                self.move_icon(at, to as u8);
                self.moving = Some(Moving {
                    k: to as u8,
                    pen: None,
                });
                let c = self.cell(to);
                self.list
                    .show(i32::from(c.y), i32::from(c.h), i32::from(VIEW.h));
            }
            return Reply::Redraw;
        }
        if self.menu != Menu::None {
            let rows = self.menu_rows().len() as u8;
            return match k {
                Key::Up => {
                    self.row = self.row.checked_sub(1).unwrap_or(rows - 1);
                    Reply::Redraw
                }
                Key::Down => {
                    self.row = (self.row + 1) % rows;
                    Reply::Redraw
                }
                Key::Right | Key::Enter => {
                    let m = self.menu_rows()[usize::from(self.row.min(rows - 1))];
                    let (_, more, _) = self.row_words(m);
                    if k == Key::Right && !more {
                        return Reply::Nothing;
                    }
                    self.act(m)
                }
                Key::Left => {
                    if let Menu::Desk(Some(s)) = self.menu {
                        self.menu = Menu::Desk(None);
                        let rows = self.menu_rows();
                        self.row = rows.iter().position(|&m| m == s.row()).unwrap_or(0) as u8;
                        Reply::Redraw
                    } else {
                        Reply::Nothing
                    }
                }
                Key::SoftLeft | Key::SoftRight | Key::App => {
                    self.menu = Menu::None;
                    self.row = 0;
                    Reply::Redraw
                }
            };
        }
        match k {
            Key::Left if self.key_turn(-1) => Reply::Animate,
            Key::Right if self.key_turn(1) => Reply::Animate,
            Key::Up | Key::Down | Key::Left | Key::Right => {
                // Walked on the home's own layout, unscrolled, so a row
                // outside the window is reached as one inside it; the list
                // then scrolls to it.
                let (nav, n) = self.home_nav();
                let nav = &nav[..n];
                let Some(to) = step(self.fsel, k, nav) else {
                    // Up from the top row: the shell's (Start).
                    if k == Key::Up {
                        self.fsel = None;
                    }
                    return Reply::Nothing;
                };
                self.fsel = Some(to.1);
                self.list.show(
                    i32::from(to.0.y - VIEW.y),
                    i32::from(to.0.h),
                    i32::from(VIEW.h),
                );
                Reply::Redraw
            }
            Key::Enter => match self.fsel {
                Some(h) => self.tap(h),
                None => Reply::Nothing,
            },
            // Calendar, the home's left softkey (decided 2026-10-12).
            Key::SoftLeft => Reply::Open(Place::App(0)),
            // Edit Today: the focused icon's menu, else the desktop's (D4:
            // "or Edit Today"), so both are reached by the keys.
            Key::SoftRight => {
                self.menu = match self.fsel {
                    Some(HomeHit::Icon(k)) => Menu::Icon(k),
                    _ => Menu::Desk(None),
                };
                self.row = 0;
                Reply::Redraw
            }
            Key::App => Reply::Nothing,
        }
    }

    /// The home's targets on its own layout, unscrolled (the D-pad's): the
    /// weather, the music line and every icon (one slot short until R810: a
    /// desktop with all its icons and a song playing panicked at an arrow).
    fn home_nav(&self) -> ([(Rect, HomeHit); N_ITEMS + 6], usize) {
        let mut out = [(Rect::new(0, 0, 0, 0), HomeHit::Wall); N_ITEMS + 6];
        let mut n = 0;
        let at = |r: Rect| Rect::new(r.x, r.y + VIEW.y, r.w, r.h);
        if let Some(w) = self.widget_rect() {
            out[n] = (at(w), HomeHit::Widget);
            n += 1;
        }
        if let Some(r) = self.now_rect() {
            // the line as one stop for the D-pad: centre opens Music
            out[n] = (at(r), HomeHit::Now(3));
            n += 1;
        }
        for k in 0..self.n {
            out[n] = (at(self.cell(u16::from(k))), HomeHit::Icon(k));
            n += 1;
        }
        if let Some(c) = self.gadgets_rect() {
            let places = [Place::Weather, Place::App(0), Place::App(2), Place::App(5)];
            for (k, p) in places.into_iter().enumerate() {
                let r = Rect::new(c.x, c.y + k as u16 * 104, c.w, 96);
                out[n] = (at(r), HomeHit::Gadget(p));
                n += 1;
            }
        }
        (out, n)
    }

    /// The shown page: the main one's widget and music line, the icons.
    fn page_draw(&mut self, f: &mut Frame, cx: &Ctx, top: i32) {
        self.widget_draw(f, cx, top);
        self.gadgets_draw(f, cx, top);
        if let Some(r) = self.now_rect() {
            for (h, k) in self.now.draw(f, cx, r, top + i32::from(r.y)) {
                if h.w > 0 {
                    self.hits.add(h.intersect(&VIEW), HomeHit::Now(k));
                }
            }
        }
        if self.moving.is_some() {
            // The grid while an icon is carried (Align to grid).
            let (w, h) = self.cell_wh();
            let rows = u16::from(self.n).div_ceil(self.cols()) + 1;
            for row in 0..=rows {
                for col in 0..=self.cols() {
                    let y = top + i32::from(self.icons_top() + row * h);
                    if let Ok(y) = u16::try_from(y) {
                        f.push(Cmd::Fill {
                            r: Rect::new((col * w).min(W - 3), y, 3, 3),
                            color: 0x90FF_FFFF,
                        });
                    }
                }
            }
        }
        self.icons_draw(f, cx, top);
    }

    /// A turn's frame: the shown page `off` px from its place and the one
    /// on the side it leaves open, each drawn as at rest and moved whole.
    fn turn_draw(&mut self, f: &mut Frame, cx: &Ctx, off: i32) {
        let outer = f.clip_now();
        f.push(Cmd::Clip {
            r: VIEW.intersect(&outer),
        });
        let dir = if off < 0 { 1 } else { -1 };
        if off != 0
            && let Some(p) = self.beside(dir)
        {
            let (here, moving) = (self.at, self.moving.take());
            self.swap(p);
            let from = f.mark();
            self.page_draw(f, cx, i32::from(VIEW.y) - self.left_at);
            f.shift_from(from, off + dir * i32::from(W));
            self.swap(here);
            self.moving = moving;
            self.hits.clear();
            self.hits.add(VIEW, HomeHit::Wall);
        }
        let from = f.mark();
        self.page_draw(f, cx, i32::from(VIEW.y) - self.list.offset());
        f.shift_from(from, off);
        f.push(Cmd::Clip { r: outer });
    }

    /// One event on the home, then the pages left empty gone once nothing
    /// is being changed.
    fn home_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let r = match e {
            Event::Key(k) => self.home_key(k),
            _ => self.home_pen(e, cx),
        };
        if self.pages > 1 && self.menu == Menu::None && self.moving.is_none() && self.turn.is_none()
        {
            self.prune();
            if self.turn.is_some() && !matches!(r, Reply::Open(_)) {
                return Reply::Animate;
            }
        }
        r
    }

    fn programs_page(&self) -> bool {
        self.page == Page::Programs && self.find.is_empty()
    }

    /// The Start menu's targets, the Programs page's unscrolled.
    fn start_nav(&self) -> ([(Rect, StartHit); 40], usize) {
        let mut out = [(Rect::new(0, 0, 0, 0), StartHit::Panel); 40];
        let mut n = 0;
        let mut add = |r: Rect, h: StartHit| {
            if n < out.len() {
                out[n] = (r, h);
                n += 1;
            }
        };
        if self.programs_page() {
            if let Some(r) = self.shits.find(StartHit::Find) {
                add(r, StartHit::Find);
            }
            if let Some(r) = self.shits.find(StartHit::Back) {
                add(r, StartHit::Back);
            }
            let (rows, n_rows, _) = program_rows();
            for &(y, row) in &rows[..n_rows] {
                if let ListRow::Item(id) = row {
                    let r = Rect::new(START.x + 8, LIST_TOP + y, START.w - 16, ROW_H);
                    add(r, StartHit::Item(id));
                }
            }
        } else {
            for r in self.shits.rects() {
                // The panel and the dimmed screen are no targets.
                if let Some(h) = self.shits.at(r.x + r.w / 2, r.y + r.h / 2)
                    && h != StartHit::Panel
                    && r != START
                    && r.w < W
                {
                    add(r, h);
                }
            }
        }
        (out, n)
    }

    fn hit_at(&self, x: u16, y: u16) -> Option<HomeHit> {
        self.hits.at(x, y)
    }

    fn home_pen(&mut self, e: Event, cx: &Ctx) -> Reply {
        let ms = cx.ms;
        match e {
            Event::PenDown { x, y } => {
                self.fsel = None;
                // a page still sliding to rest is there (its targets are)
                self.turn = None;
                let hit = self.hit_at(x, y);
                if self.menu != Menu::None {
                    self.press = Some(Press {
                        hit,
                        x,
                        y,
                        ms,
                        held: true,
                    });
                    return Reply::Nothing;
                }
                if let Some(Moving { pen: None, .. }) = self.moving {
                    // Carried by the keys: a tap puts it where it lands.
                    let to = self.place_at(x, y);
                    if let Some(m) = self.moving.take() {
                        self.move_icon(m.k, to);
                    }
                    return Reply::Redraw;
                }
                let _ = self.list.event(e, VIEW, ms);
                self.press = Some(Press {
                    hit,
                    x,
                    y,
                    ms,
                    held: false,
                });
                // The clock's steps for the hold.
                Reply::Animate
            }
            Event::PenMove { x, y } => {
                if let Some(Moving { k, pen: Some(_) }) = self.moving {
                    self.moving = Some(Moving {
                        k,
                        pen: Some((x, y)),
                    });
                    // Held at the screen's side: on to the page there.
                    let dir = i32::from(x >= W - EDGE_PX) - i32::from(x < EDGE_PX);
                    self.edge = match self.edge {
                        _ if dir == 0 => None,
                        Some((d, since)) if d == dir => Some((d, since)),
                        _ => Some((dir, ms)),
                    };
                    return if dir == 0 {
                        Reply::Redraw
                    } else {
                        Reply::Animate
                    };
                }
                if self.turn.is_some_and(|t| t.pen.is_some()) {
                    self.turn_to_pen(x, ms);
                    return Reply::Redraw;
                }
                let Some(p) = self.press else {
                    return Reply::Nothing;
                };
                if self.menu != Menu::None {
                    return Reply::Nothing;
                }
                if p.held {
                    if let Some(HomeHit::Icon(k)) = p.hit
                        && (x.abs_diff(p.x) > rp_app::scroll::DRAG_PX
                            || y.abs_diff(p.y) > rp_app::scroll::DRAG_PX)
                    {
                        // Held, then dragged: lifted (D3).
                        self.moving = Some(Moving {
                            k,
                            pen: Some((x, y)),
                        });
                        self.press = None;
                        return Reply::Redraw;
                    }
                    return Reply::Nothing;
                }
                // Across, with pages to turn: the page follows (R811).
                let (dx, dy) = (x.abs_diff(p.x), y.abs_diff(p.y));
                if self.pages > 1 && dx > rp_app::scroll::DRAG_PX && dx > dy {
                    self.press = None;
                    self.list.let_go(ms);
                    self.left_at = 0;
                    self.turn = Some(Turn {
                        off: 0,
                        from: 0,
                        t0: None,
                        pen: Some((p.x, p.x, p.ms)),
                    });
                    self.turn_to_pen(x, ms);
                    return Reply::Redraw;
                }
                match self.list.event(e, VIEW, ms) {
                    Answer::Moved => {
                        self.press = None;
                        Reply::Animate
                    }
                    _ => Reply::Nothing,
                }
            }
            Event::PenUp { x, y } => {
                self.edge = None;
                if self.turn.is_some_and(|t| t.pen.is_some()) {
                    self.turn_let_go(x, ms);
                    return Reply::Animate;
                }
                if let Some(Moving { k, pen: Some(_) }) = self.moving {
                    let to = self.place_at(x, y);
                    self.moving = None;
                    self.move_icon(k, to);
                    return Reply::Redraw;
                }
                let p = self.press.take();
                if self.menu != Menu::None {
                    // A row acts where the touch went down and came up.
                    return match (p.and_then(|p| p.hit), self.hit_at(x, y)) {
                        (Some(a), Some(b)) if a == b => self.tap(a),
                        _ => Reply::Nothing,
                    };
                }
                let a = self.list.event(e, VIEW, ms);
                let Some(p) = p else {
                    return if a == Answer::Moved {
                        Reply::Animate
                    } else {
                        Reply::Nothing
                    };
                };
                if p.held {
                    // Held and let go where it was: the menu (D2, D4).
                    self.menu = match p.hit {
                        Some(HomeHit::Icon(k)) => Menu::Icon(k),
                        _ => Menu::Desk(None),
                    };
                    self.row = 0;
                    return Reply::Redraw;
                }
                match a {
                    Answer::Tap(..) => p.hit.map_or(Reply::Redraw, |h| self.tap(h)),
                    Answer::Moved => Reply::Animate,
                    _ => Reply::Redraw,
                }
            }
            Event::Tick => {
                if self.turn_step(ms) {
                    return Reply::Animate;
                }
                if let Some((dir, since)) = self.edge {
                    if ms.wrapping_sub(since) >= EDGE_MS {
                        self.edge = self.carry(dir).then_some((dir, ms));
                    }
                    return Reply::Animate;
                }
                if let Some(p) = self.press
                    && !p.held
                {
                    if ms.wrapping_sub(p.ms) >= HOLD_MS {
                        self.press = Some(Press { held: true, ..p });
                        return Reply::Redraw;
                    }
                    return Reply::Animate;
                }
                if self.list.event(e, VIEW, ms) == Answer::Moved {
                    return Reply::Animate;
                }
                Reply::Nothing
            }
            _ => Reply::Nothing,
        }
    }

    // ---- the Start menu ----

    /// The rows the find line's words match (any part of a name, any case).
    fn found(&self) -> impl Iterator<Item = u8> + '_ {
        let q = self.find.get();
        (0..N_ITEMS as u8).filter(move |&id| {
            let l = ITEMS[usize::from(id)].label;
            !q.is_empty()
                && l.windows(q.len())
                    .any(|w| w.iter().zip(q).all(|(a, b)| a.eq_ignore_ascii_case(b)))
        })
    }

    fn start_row(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        r: Rect,
        (icon, word, more): (u8, &[u8], bool),
        hit: StartHit,
    ) {
        let pressed = matches!(self.spress, Some((h, ..)) if h == hit);
        if pressed {
            kit::key(f, cx, r, KeyState::On);
        }
        self.icon(f, cx, icon, 24, r.x + 10, i32::from(r.y + (r.h - 24) / 2));
        kit::text(f, r.x + 44, r.y + r.h / 2 + 7, cx.fonts.ui, TEXT, word);
        if more {
            kit::right(f, r.right() - 12, r.y + r.h / 2 + 7, cx.fonts.ui, DIM, b">");
        }
        self.shits.add(r, hit);
    }

    fn start_tap(&mut self, h: StartHit) -> Reply {
        match h {
            StartHit::Find => {
                self.typing = true;
                Reply::Redraw
            }
            StartHit::Recent(i) => match self.recent.get(usize::from(i)) {
                Some(&id) => self.open(id),
                None => Reply::Nothing,
            },
            StartHit::Today => {
                // Today is the main page (R811)
                self.show_page(self.main);
                self.turn = None;
                Reply::Open(Place::Home)
            }
            StartHit::Item(id) => self.open(id),
            StartHit::Programs => {
                self.page = Page::Programs;
                self.slist.top();
                self.sfsel = None;
                Reply::Redraw
            }
            StartHit::Back => {
                self.page = Page::Main;
                self.sfsel = None;
                Reply::Redraw
            }
            StartHit::Settings => self.open(10),
            StartHit::Help => Reply::Open(not_yet(b"Help")),
            StartHit::Panel => Reply::Nothing,
        }
    }

    /// How much of the panel's width the slide still hides, from its
    /// first step (all of it until then).
    fn slide_off(&self, ms: u32) -> u16 {
        if self.slide_pending && self.slide.is_none() {
            return START.w;
        }
        let Some(t0) = self.slide else { return 0 };
        let t = ms.wrapping_sub(t0).min(SLIDE_MS);
        // Ease out: (1 - t)^2 of the way still to go.
        let left = SLIDE_MS - t;
        (u32::from(START.w) * left * left / (SLIDE_MS * SLIDE_MS)) as u16
    }
}

impl Home for Classic {
    fn press_opens(&self) -> Option<Place> {
        let p = self.press?;
        if p.held || self.menu != Menu::None || self.moving.is_some() {
            return None;
        }
        match p.hit? {
            HomeHit::Icon(k) if k < self.n => {
                let id = *self.order.get(usize::from(k))?;
                Some(ITEMS.get(usize::from(id))?.to)
            }
            _ => None,
        }
    }
    fn name(&self) -> &'static str {
        "Classic"
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        if self.running.up() {
            ("Back", "Stop")
        } else {
            ("Calendar", "Edit Today")
        }
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.tidy(cx);
        self.hits.clear();
        self.hits.add(VIEW, HomeHit::Wall);
        self.now.tidy(cx);
        if let Some(t) = self.turn {
            self.turn_draw(f, cx, t.off);
        } else {
            // the player asked again whenever the desktop is drawn (a song
            // started from the Music page shows up on the way back)
            self.now.refresh();
            let outer = self.list.window(f, VIEW);
            let top = i32::from(VIEW.y) - self.list.offset();
            self.page_draw(f, cx, top);
            self.list.fit(self.content_h(), VIEW.h);
            self.list.close(f, cx, VIEW, outer);
        }
        self.carried_draw(f, cx);
        // The D-pad's ring (never under a menu: its rows glow instead).
        if self.menu == Menu::None && self.moving.is_none() && self.turn.is_none() {
            ring(f, self.fsel.and_then(|h| self.hits.find(h)));
        }
        self.menu_draw(f, cx);
        if let Some(Moving { pen: None, .. }) = self.moving {
            let hint = Rect::new(70, 552, 340, 36);
            kit::key(f, cx, hint, KeyState::Rest);
            kit::centred(
                f,
                hint,
                hint.y + 23,
                cx.fonts.label,
                TEXT,
                b"ARROWS MOVE IT: CENTRE PUTS IT DOWN",
            );
        }
        self.running_draw(f, cx);
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        // Running Programs is over the home: every touch and key is its
        if self.running.up() && !matches!(e, Event::Tick) {
            return self.running.event(e);
        }
        match e {
            Event::Tick => {
                // W3's gadgets drawn again only when what they show has
                // changed (the minute passing an appointment, a task
                // ticked elsewhere): nothing drawn at rest otherwise.
                let glance = self.gadgets_rect().is_some() && Glance::read(cx) != self.glance;
                // the line's record and meters, beside any scroll's motion
                let moving = self.now_rect().is_some() && self.now.tick();
                if glance && !moving {
                    let r = self.home_event(e, cx);
                    return if matches!(r, Reply::Nothing) {
                        Reply::Redraw
                    } else {
                        r
                    };
                }
                match self.home_event(e, cx) {
                    Reply::Nothing | Reply::Redraw if moving => Reply::Animate,
                    r => r,
                }
            }
            Event::Key(_) | Event::PenDown { .. } | Event::PenMove { .. } | Event::PenUp { .. } => {
                self.home_event(e, cx)
            }
            _ => Reply::Nothing,
        }
    }

    fn start_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.shits.clear();
        f.tint(Rect::new(0, VIEW.y, W, VIEW.h), 0x6000_0000);
        // Anywhere outside the panel closes it.
        self.shits
            .add(Rect::new(0, VIEW.y, W, VIEW.h), StartHit::Panel);
        // The slide in (C6 calm): the panel opened from the Start corner,
        // its right edge moving out to its place.
        let off = self.slide_off(cx.ms);
        if off >= START.w {
            return;
        }
        if off > 0 {
            f.clip(Some(Rect::new(0, START.y, START.right() - off, START.h)));
        }
        let p = START;
        kit::panel(f, cx, p);
        self.shits.add(p, StartHit::Panel);
        let x = p.x + 8;
        let iw = p.w - 16;
        // The find line (the beat WM5 and XP lacked).
        let fr = Rect::new(x, p.y + 8, iw, 40);
        kit::key(
            f,
            cx,
            fr,
            if self.typing {
                KeyState::On
            } else {
                KeyState::Rest
            },
        );
        self.icon(f, cx, I_SEARCH, 24, fr.x + 8, i32::from(fr.y + 8));
        if self.find.is_empty() {
            kit::text(f, fr.x + 40, fr.y + 27, cx.fonts.ui, DIM, b"Type to find");
        } else {
            kit::text(f, fr.x + 40, fr.y + 27, cx.fonts.ui, TEXT, self.find.get());
        }
        self.shits.add(fr, StartHit::Find);
        let mut y = p.y + 56;
        if !self.find.is_empty() {
            let mut any = false;
            let ids: [u8; N_ITEMS] = {
                let mut a = [u8::MAX; N_ITEMS];
                for (k, id) in self.found().enumerate() {
                    a[k] = id;
                }
                a
            };
            for &id in ids.iter().take_while(|&&i| i != u8::MAX).take(5) {
                let it = ITEMS[usize::from(id)];
                self.start_row(
                    f,
                    cx,
                    Rect::new(x, y, iw, ROW_H),
                    (it.icon, it.label, false),
                    StartHit::Item(id),
                );
                y += ROW_H;
                any = true;
            }
            if !any {
                kit::text(f, x + 10, y + 28, cx.fonts.ui, DIM, b"Nothing by that name");
            }
        } else if self.page == Page::Main {
            // WM5's strip of six recent programs.
            for k in 0..6u8 {
                let id = self.recent[usize::from(k)];
                let r = Rect::new(x + 2 + u16::from(k) * 47, y, 45, 40);
                if matches!(self.spress, Some((StartHit::Recent(i), ..)) if i == k) {
                    kit::key(f, cx, r, KeyState::On);
                }
                self.icon(
                    f,
                    cx,
                    ITEMS[usize::from(id)].icon,
                    32,
                    r.x + 6,
                    i32::from(r.y + 4),
                );
                self.shits.add(r, StartHit::Recent(k));
            }
            y += 44;
            f.tint(Rect::new(x, y - 2, iw, 1), 0x40FF_FFFF);
            y += 4;
            self.start_row(
                f,
                cx,
                Rect::new(x, y, iw, ROW_H),
                (I_TODAY, b"Today", false),
                StartHit::Today,
            );
            y += ROW_H;
            for id in START_LIST {
                let it = ITEMS[usize::from(id)];
                self.start_row(
                    f,
                    cx,
                    Rect::new(x, y, iw, ROW_H),
                    (it.icon, it.label, false),
                    StartHit::Item(id),
                );
                y += ROW_H;
            }
            f.tint(Rect::new(x, y + 3, iw, 1), 0x40FF_FFFF);
            y += 8;
            self.start_row(
                f,
                cx,
                Rect::new(x, y, iw, ROW_H),
                (I_PROGRAMS, b"Programs", true),
                StartHit::Programs,
            );
            y += ROW_H;
            self.start_row(
                f,
                cx,
                Rect::new(x, y, iw, ROW_H),
                (I_SETTINGS, b"Settings", false),
                StartHit::Settings,
            );
            y += ROW_H;
            self.start_row(
                f,
                cx,
                Rect::new(x, y, iw, ROW_H),
                (I_HELP, b"Help", false),
                StartHit::Help,
            );
        } else {
            // Programs: every program by name, scrolled 1:1 when taller.
            self.start_row(
                f,
                cx,
                Rect::new(x, y, iw, ROW_H),
                (I_PROGRAMS, b"< Programs", false),
                StartHit::Back,
            );
            let view = LIST_VIEW;
            let outer = self.slist.window(f, view);
            let top = i32::from(view.y) - self.slist.offset();
            let (rows, n_rows, height) = program_rows();
            for &(y, row) in &rows[..n_rows] {
                let ry = top + i32::from(y);
                let h = match row {
                    ListRow::Head(_) => HEAD_H,
                    ListRow::Item(_) => ROW_H,
                };
                if !self.slist.shows(view, ry, i32::from(h)) {
                    continue;
                }
                let Ok(ry) = u16::try_from(ry) else { continue };
                match row {
                    ListRow::Head(k) => {
                        let word = FOLDERS[k].1;
                        let w = cx.fonts.label.width(word);
                        kit::text(f, x + 10, ry + 20, cx.fonts.label, DIM, word);
                        f.push(Cmd::Tint {
                            r: Rect::new(x + 18 + w, ry + 14, iw.saturating_sub(26 + w), 1),
                            color: kit::alpha(DIM, 0x60),
                        });
                    }
                    ListRow::Item(id) => {
                        let it = ITEMS[usize::from(id)];
                        let r = Rect::new(x, ry, iw, ROW_H);
                        self.start_row(f, cx, r, (it.icon, it.label, false), StartHit::Item(id));
                    }
                }
            }
            self.slist.fit(height, view.h);
            self.slist.close(f, cx, view, outer);
        }
        ring(f, self.sfsel.and_then(|h| self.shits.find(h)));
        if off > 0 {
            f.clip(None);
        }
    }

    fn start_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let ms = cx.ms;
        match e {
            Event::Tick => {
                if self.slide_pending {
                    self.slide_pending = false;
                    self.slide = Some(ms);
                    return Reply::Animate;
                }
                if let Some(t0) = self.slide {
                    if ms.wrapping_sub(t0) >= SLIDE_MS {
                        self.slide = None;
                        return Reply::Redraw;
                    }
                    return Reply::Animate;
                }
                if self.page == Page::Programs
                    && self.slist.event(e, LIST_VIEW, ms) == Answer::Moved
                {
                    return Reply::Animate;
                }
                Reply::Nothing
            }
            Event::Char(c) => {
                let mut b = [0u8; 24];
                let q = self.find.get();
                if q.len() < 24 {
                    b[..q.len()].copy_from_slice(q);
                    b[q.len()] = c;
                    self.find = Text::of(&b[..=q.len()]);
                }
                self.sfsel = None;
                Reply::Redraw
            }
            Event::Delete => {
                let q = self.find.get();
                self.find = Text::of(&q[..q.len().saturating_sub(1)]);
                Reply::Redraw
            }
            Event::Done => {
                self.typing = false;
                // Done with one program found: opened, as a search box does.
                let one = {
                    let mut it = self.found();
                    match (it.next(), it.next()) {
                        (Some(id), None) => Some(id),
                        _ => None,
                    }
                };
                if let Some(id) = one {
                    return self.open(id);
                }
                Reply::Redraw
            }
            Event::Key(k) => match k {
                Key::Up | Key::Down | Key::Left | Key::Right => {
                    let (nav, n) = self.start_nav();
                    let Some(to) = step(self.sfsel, k, &nav[..n]) else {
                        if k == Key::Left && self.page == Page::Programs {
                            return self.start_tap(StartHit::Back);
                        }
                        return Reply::Nothing;
                    };
                    self.sfsel = Some(to.1);
                    if self.programs_page() && to.0.y >= LIST_TOP {
                        self.slist.show(
                            i32::from(to.0.y - LIST_TOP),
                            i32::from(ROW_H),
                            i32::from(LIST_VIEW.h),
                        );
                    }
                    Reply::Redraw
                }
                Key::Enter => match self.sfsel {
                    Some(StartHit::Panel) | None => Reply::Nothing,
                    Some(h) => self.start_tap(h),
                },
                Key::SoftLeft | Key::SoftRight => Reply::Close,
                Key::App => Reply::Nothing,
            },
            Event::PenDown { x, y } => {
                self.sfsel = None;
                let h = self.shits.at(x, y);
                if self.page == Page::Programs {
                    let view = LIST_VIEW;
                    let _ = self.slist.event(e, view, ms);
                }
                match h {
                    Some(StartHit::Panel) if !START.contains_point(x, y) => Reply::Close,
                    Some(h) => {
                        self.spress = Some((h, x, y));
                        Reply::Redraw
                    }
                    None => Reply::Close,
                }
            }
            Event::PenMove { .. } => {
                if self.page == Page::Programs {
                    let view = LIST_VIEW;
                    if self.slist.event(e, view, ms) == Answer::Moved {
                        self.spress = None;
                        return Reply::Animate;
                    }
                }
                Reply::Nothing
            }
            Event::PenUp { x, y } => {
                let mut moved = false;
                if self.page == Page::Programs {
                    let view = LIST_VIEW;
                    moved = self.slist.event(e, view, ms) == Answer::Moved;
                }
                let p = self.spress.take();
                if moved {
                    return Reply::Animate;
                }
                match (p, self.shits.at(x, y)) {
                    (Some((a, ..)), Some(b)) if a == b && a != StartHit::Panel => self.start_tap(a),
                    _ => Reply::Redraw,
                }
            }
            _ => Reply::Nothing,
        }
    }

    fn start_opened(&mut self) {
        self.page = Page::Main;
        self.find = Text::EMPTY;
        self.typing = false;
        self.sfsel = None;
        self.slist.top();
        self.spress = None;
        self.slide = None;
        self.slide_pending = self.sys.motion != Motion::None;
    }

    fn system(&mut self, s: &System) {
        self.sys = *s;
    }

    fn bars(&mut self, f: &mut Frame, b: Bars, cx: &Ctx) -> bool {
        let stops: &[(u16, Argb)] = if cx.look.light { &BLUE } else { &BLACK };
        for r in [b.title, b.softkeys] {
            // In bands of 3 rows (a picture would need a store class of the
            // bars' size; a band a row ran a frame out of its commands).
            let mut y = 0;
            while y < r.h {
                let h = 3.min(r.h - y);
                let t = (y + h / 2) * 100 / r.h.max(1);
                let mut c = stops[0].1;
                for w in stops.windows(2) {
                    if t >= w[0].0 && t <= w[1].0 {
                        let k = u32::from(t - w[0].0) * 255 / u32::from((w[1].0 - w[0].0).max(1));
                        c = lerp(w[0].1, w[1].1, k);
                    }
                }
                f.push(Cmd::Fill {
                    r: Rect::new(r.x, r.y + y, r.w, h),
                    color: keep(c),
                });
                y += h;
            }
        }
        // The glass's edge: a light line under the title, over the keys.
        f.push(Cmd::Tint {
            r: Rect::new(0, b.title.bottom() - 1, W, 1),
            color: keep(0x60FF_FFFF),
        });
        f.push(Cmd::Tint {
            r: Rect::new(0, b.softkeys.y, W, 1),
            color: keep(0x60FF_FFFF),
        });
        // The pages (the owner's pick A, R811): a dot each between the
        // softkeys, the one shown larger and white.
        if self.pages > 1 {
            let y = b.softkeys.y + b.softkeys.h / 2;
            let x0 = W / 2 - 10 * u16::from(self.pages - 1);
            for k in 0..self.pages {
                let (d, color) = if k == self.at {
                    (12, WHITE)
                } else {
                    (8, keep(0xFF8A_94A4))
                };
                let (x, y) = (x0 + 20 * u16::from(k) - d / 2, y - d / 2);
                for r in [Rect::new(x + 2, y, d - 4, d), Rect::new(x, y + 2, d, d - 4)] {
                    f.push(Cmd::Tint { r, color });
                }
            }
        }
        if b.start_open {
            kit::key(f, cx, Rect::new(2, 2, 104, b.title.h - 4), KeyState::On);
        }
        true
    }

    fn quick(&self) -> bool {
        self.turn.is_some() || self.slide.is_some() || self.list.moving() || self.slist.moving()
    }

    fn running(&mut self, list: &[Running]) {
        // (any menu or carried icon put away first)
        (self.menu, self.moving, self.press) = (Menu::None, None, None);
        self.running.set(list);
    }

    fn weather(&mut self, w: &WeatherNow) -> Reply {
        self.wx = *w;
        Reply::Redraw
    }

    fn keyboard(&self) -> Option<Field> {
        self.typing.then_some(Field::Line)
    }

    fn card_ask(&mut self) -> Option<NetAsk> {
        if self.asking.is_some() || self.now.asked() {
            return None;
        }
        let Some(s) = self.next_pack() else {
            return self.now.ask();
        };
        self.asking = Some(s);
        let stem = if s == 3 {
            WX_PACK
        } else {
            PACKS[usize::from(s)].0
        };
        Some(NetAsk {
            what: b"CARDPACK",
            arg: Text::of(&stem),
        })
    }

    fn card_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        if self.now.asked() {
            let shown = self.now.shown();
            return match self.now.answer(ok, body, cx) {
                // a song begun: the record turns
                (_, true) => Reply::Animate,
                (true, false) => Reply::Redraw,
                // the line went with its song: the icons move up
                _ if shown != self.now.shown() => Reply::Redraw,
                _ => Reply::Nothing,
            };
        }
        let Some(s) = self.asking.take() else {
            return Reply::Nothing;
        };
        if ok {
            self.take_pack(s, body, cx);
        } else {
            self.missing |= 1 << s;
        }
        Reply::Redraw
    }

    fn keep(&self, out: &mut [u8]) -> usize {
        let mut b = [0u8; 40 + PAGES * (N_ITEMS + 1)];
        b[0] = 1;
        b[1] = u8::from(self.small)
            | (self.widget as u8) << 1
            | (self.arrange as u8) << 3
            | u8::from(self.auto) << 5
            // (the off bit: a desktop saved before R810 has the line)
            | u8::from(!self.now.shown()) << 6;
        // (the main page first, as a desktop of one page was kept)
        let main = self.page_ids(self.main);
        b[2] = main.len() as u8;
        let mut k = 3;
        for &id in main {
            b[k] = id;
            k += 1;
        }
        b[k..k + 6].copy_from_slice(&self.recent);
        k += 6;
        b[k..k + N_ITEMS].copy_from_slice(&self.uses);
        k += N_ITEMS;
        // R811: how many pages, which is the main one, the others' icons.
        b[k] = self.pages | self.main << 4;
        k += 1;
        for p in (0..self.pages).filter(|&p| p != self.main) {
            let ids = self.page_ids(p);
            b[k] = ids.len() as u8;
            b[k + 1..k + 1 + ids.len()].copy_from_slice(ids);
            k += 1 + ids.len();
        }
        let n = k.min(out.len()).min(KEEP);
        out[..n].copy_from_slice(&b[..n]);
        n
    }

    fn restore(&mut self, kept: &[u8]) {
        let Some((&1, rest)) = kept.split_first() else {
            return;
        };
        let (Some(&flags), Some(&n)) = (rest.first(), rest.get(1)) else {
            return;
        };
        let n = usize::from(n);
        let Some(ids) = rest.get(2..2 + n) else {
            return;
        };
        let Some(recent) = rest.get(2 + n..8 + n) else {
            return;
        };
        let Some(uses) = rest.get(8 + n..8 + n + N_ITEMS) else {
            return;
        };
        // Every id real and once (anything else: the default stays).
        let mut seen = 0u32;
        for &id in ids.iter().chain(recent) {
            if usize::from(id) >= N_ITEMS {
                return;
            }
        }
        for &id in ids {
            if seen & 1 << id != 0 {
                return;
            }
            seen |= 1 << id;
        }
        if n > N_ITEMS {
            return;
        }
        self.small = flags & 1 != 0;
        self.widget = match flags >> 1 & 3 {
            1 => Widget::Small,
            2 => Widget::Off,
            3 => Widget::Gadgets,
            _ => Widget::Large,
        };
        self.arrange = match flags >> 3 & 3 {
            1 => Arrange::Name,
            2 => Arrange::Type,
            3 => Arrange::Used,
            _ => Arrange::Placed,
        };
        self.auto = flags & 1 << 5 != 0;
        self.now.set_on(flags & 1 << 6 == 0);
        self.order = [0; N_ITEMS];
        self.order[..n].copy_from_slice(ids);
        self.n = n as u8;
        self.recent.copy_from_slice(recent);
        self.uses.copy_from_slice(uses);
        (self.pages, self.at, self.main, self.turn) = (1, 0, 0, None);
        self.restore_pages(&rest[8 + n + N_ITEMS..]);
        self.list.top();
    }

    fn kept_changed(&mut self) -> bool {
        core::mem::take(&mut self.changed)
    }
}

fn lerp(a: Argb, b: Argb, k: u32) -> Argb {
    let ch = |s: u32| {
        let (x, y) = ((a >> s) & 0xFF, (b >> s) & 0xFF);
        ((x * (255 - k) + y * k) / 255) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

pub mod music;
mod running;

#[cfg(test)]
mod tests;
