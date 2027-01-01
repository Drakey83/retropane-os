//! The Classic desktop (docs/design/classic-desktop.md, the votes C1-C10 of
//! 2026-12-04, "Take all"; os-build.md O3-3): Windows Mobile 5's home modernised
//! at stylus scale. The still weather widget (W1, W2, W3's gadget column or none)
//! over free glossy icons (D1: 48 px in four columns, label pills), one tap opens
//! (D2), hold for an icon's menu, hold and drag to move with the others making
//! room (D3, C9 A), the desktop's own menu (D4), WM5's Start menu with a find line
//! (S1), blue glass bars in the light look and black in the dark (B4), calm motion
//! (C6: the Start menu slides, nothing moves at rest). Every part by the D-pad and
//! the stylus alike (the rule, 2026-12-03), and the desktop scrolls 1:1 on the
//! shared list when it is taller than its window.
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
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

use grid::{Desk, Size};
use home::{Chosen, Gallery, Glide, Moving, StripKey, Wall};
use rp_app::desktop::{Bars, Home, Running, START, WeatherNow};
use rp_app::dials::{self, Space};
use rp_app::did;
use rp_app::kit::{self, DIM, Focus, Hits, KeyState, TEXT, keep};
use rp_app::scroll::{Answer, List};
use rp_app::system::{Name, Place, System};
use rp_app::{
    Argb, CONTENT, Cmd, Ctx, Event, Field, Frame, Key, NetAsk, Now, Pic, Rect, Reply, Text, W,
};
use widget::{Glance, Kind};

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
    "LegacySync",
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
/// The widgets' pictures at 64 px, their own file: the weather's, then the
/// Game widget's.
pub const WX_PACK: [u8; 5] = rp_app::system::WIDGET_PACK;
/// The widget picture's side.
pub const WX_SIDE: u16 = 64;

/// How many pictures [`WX_PACK`] holds.
pub const BIG: usize = rp_app::system::WIDGET_GAMES + rp_app::system::GAMES.len();

const I_WEATHER: u8 = 5;
const I_GAMES: u8 = 8;
const I_PROGRAMS: u8 = 16;
const I_TODAY: u8 = 17;
const I_SETTINGS: u8 = 9;
const I_HELP: u8 = 22;
const I_SEARCH: u8 = 23;

/// What a desktop item is, for "Arrange icons by Type".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Group {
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
    kind: Group,
}

const fn not_yet(n: &[u8]) -> Place {
    Place::NotYet(Name::of(n))
}

/// Everything the desktop can show, by id (the kept arrangement's ids).
const ITEMS: [Item; 14] = [
    Item {
        icon: 0,
        label: b"Calendar",
        to: Place::App(0),
        kind: Group::App,
    },
    Item {
        icon: 1,
        label: b"Tasks",
        to: Place::App(2),
        kind: Group::App,
    },
    Item {
        icon: 2,
        label: b"Notes",
        to: Place::App(3),
        kind: Group::App,
    },
    // Placeholders, said so by the shell ("Not yet: Inbox"): no mail yet.
    Item {
        icon: 3,
        label: b"Inbox",
        to: not_yet(b"Inbox"),
        kind: Group::App,
    },
    Item {
        icon: 4,
        label: b"Contacts",
        to: Place::App(1),
        kind: Group::App,
    },
    Item {
        icon: 6,
        label: b"Browser",
        to: not_yet(b"Browser"),
        kind: Group::App,
    },
    Item {
        icon: 7,
        label: b"Media",
        to: Place::App(rp_app::system::MUSIC),
        kind: Group::App,
    },
    // The game port (Game Mode, os-build.md O6).
    Item {
        icon: rp_app::system::GAME_ICONS[0],
        label: b"Half-Life",
        to: Place::Game(0),
        kind: Group::Game,
    },
    Item {
        icon: 13,
        label: b"Files",
        to: Place::App(rp_app::system::FILES),
        kind: Group::Place,
    },
    Item {
        icon: 14,
        label: b"Calculator",
        to: Place::App(4),
        kind: Group::App,
    },
    Item {
        icon: 9,
        label: b"Settings",
        to: Place::App(5),
        kind: Group::App,
    },
    Item {
        icon: 10,
        label: b"My Device",
        to: Place::App(rp_app::system::FILES),
        kind: Group::Place,
    },
    Item {
        icon: I_WEATHER,
        label: b"Weather",
        to: Place::Weather,
        kind: Group::App,
    },
    Item {
        icon: 21,
        label: b"LegacySync",
        to: Place::App(rp_app::system::LEGACYSYNC),
        kind: Group::App,
    },
];
/// The items an arrangement kept before LegacySync's (R940) knew.
const OLD_ITEMS: usize = 13;
const MY_DEVICE: u8 = 11;
const LEGACYSYNC_ID: u8 = 13;
const N_ITEMS: usize = ITEMS.len();
const WEATHER_ID: u8 = 12;
/// The default desktop: everything but Weather (its widget is above) and My
/// Device, which isn't built: the page is full, so LegacySync has its place
/// (R1231).
const DEFAULT_DESK: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, LEGACYSYNC_ID];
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
    /// The icon or widget with this number on the page.
    Tile(u8),
    /// A widget's own key: its number and which (Music: 0 Back, 1 Play or
    /// Pause, 2 Next).
    Key(u8, u8),
    /// A key of the strip beside a chosen widget.
    Strip(StripKey),
    /// The options window's choice.
    Way(u8),
    /// The empty page's two keys.
    NewWidget,
    NewIcons,
    /// The gallery's widget, size, Add and next page.
    Pick(u8),
    SizeKey(u8),
    AddIt,
    More,
    /// The pages' dots between the softkeys.
    Dots,
    /// The wall's page, or the new one past them, and a page's X.
    Page(u8),
    PageX(u8),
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
    /// The gallery (R1146).
    NewWidget,
    NewFolder,
    ArrangeBy,
    AutoArrange,
    AlignGrid,
    IconSize,
    /// The page wall (2B, R1146).
    Pages,
    /// What Start calls `n` on this page or not.
    Add(u8),
    /// More of them.
    MoreIcons,
    /// File Explorer opened, to send one from there.
    Browse,
    Wallpaper,
    DeskProps,
    By(Arrange),
    Size(bool),
    Restore,
    Close,
}

/// A sub-menu of the desktop's menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sub {
    Arrange,
    Size,
    /// Add icons to the page shown (R811).
    Add,
}

impl Sub {
    /// The desktop menu's row that opens it.
    const fn row(self) -> MenuRow {
        match self {
            Self::Arrange => MenuRow::ArrangeBy,
            Self::Size => MenuRow::IconSize,
            Self::Add => MenuRow::NewShortcut,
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
    /// The icon with this number on the page (D2).
    Icon(u8),
    /// The desktop's (D4), a sub-menu open or not.
    Desk(Option<Sub>),
    /// The desktop's Properties.
    Props,
    /// The widgets to add (3A).
    Gallery(Gallery),
    /// Every page, small (2B).
    Wall(Wall),
    /// A widget's options window (3A): how it was shown before.
    Options(u8),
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
    /// Every page, left to right (R811, R1146).
    desks: [Desk; PAGES],
    pages: u8,
    /// The page shown, and the main one (Today's).
    at: u8,
    main: u8,
    turn: Option<Turn>,
    /// A carried thing held at a side (-1 left, 1 right) since `ms`.
    edge: Option<(i32, u32)>,
    small: bool,
    /// What the organizer's widgets showed at the last draw.
    glance: Glance,
    /// When that was: what ages by itself is drawn again after it.
    drawn: Now,
    /// The battery's charge at the last draw.
    charge: Option<(u8, bool)>,
    /// The radios then.
    radios: rp_app::radio::Now,
    /// The memory and the card, asked again while a widget shows them
    /// every ten minutes.
    space: Option<Space>,
    space_at: Option<u32>,
    /// The question to ask next: 0 from the start, 1 on; and it asked.
    space_ask: Option<u8>,
    spacing: bool,
    radio: Option<rp_app::radio::Ask>,
    puzzle: puzzle::Puzzle,
    slides: slides::Slides,
    watch: watch::Watch,
    games: games::Games,
    /// Start's Programs page: the cards' games, the installed programs.
    mine: mine::Mine,
    radar: radar::Radar,
    /// (the Radio widget: `radio` is the radios' switch)
    tuner: radio::Radio,
    /// The clock at the last event.
    ms: u32,
    dials: dials::Dials,
    faces: widget::Faces,
    /// The timer to be set (its minutes) or stopped (0), once the store is
    /// at hand.
    timer: Option<u8>,
    arrange: Arrange,
    auto: bool,
    /// Align to grid is off: an icon stays where it is let go.
    free: bool,
    /// Which game each of the desktop's [`grid::OWN`] ids is, by its number
    /// (0: none); one taken off the desktop keeps its place here, so it
    /// isn't put on again.
    own: [u32; OWN_MOST],
    /// Times each item was opened (Most used), on the device only.
    uses: [u8; N_ITEMS],
    recent: [u8; 6],
    changed: bool,
    wx: WeatherNow,

    hits: Hits<HomeHit, 64>,
    /// The D-pad's target on the home.
    fsel: Option<HomeHit>,
    menu: Menu,
    /// The menu row the D-pad is on.
    row: u8,
    press: Option<Press>,
    moving: Option<Moving>,
    glide: Glide,
    chosen: Option<Chosen>,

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
    pics: [[Option<mine::Held>; ICONS.len()]; 3],
    /// [`WX_PACK`]'s, those a widget shows.
    big: [Option<Pic>; BIG],
    /// The pack asked and not answered.
    asking: Option<u8>,
    /// Packs the card hasn't got (asked once).
    missing: u8,
    /// The music player (R708), asked only while its widget is up.
    now: music::Now,
    /// Running Programs, while it is up (C10).
    running: running::List,
}

/// The home's window (between the bars).
const VIEW: Rect = CONTENT;
/// Start's rows.
const ROW_H: u16 = 44;
/// The Add list's rows: every program (R811), then the cards' own.
const ADD_ROWS: [MenuRow; 1 + N_ITEMS + mine::MOST] = {
    let mut a = [MenuRow::Browse; 1 + N_ITEMS + mine::MOST];
    let mut k = 0;
    while k < a.len() - 1 {
        a[1 + k] = MenuRow::Add(if k < N_ITEMS {
            k
        } else {
            k - N_ITEMS + MINE as usize
        } as u8);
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
const FOLDERS: [(Group, &[u8]); 3] = [
    (Group::App, b"PROGRAMS"),
    (Group::Game, b"GAMES"),
    (Group::Place, b"PLACES"),
];

/// The ids from here on are the cards' own ([`mine::Mine`]).
const MINE: u8 = 64;
/// The targets the D-pad steps through in Start, at most.
const NAV: usize = ROWS + 4;
/// The cards' own with an icon on the desktop, at most.
const OWN_MOST: usize = 32;
/// The Programs page's rows at most.
const ROWS: usize = N_ITEMS + mine::MOST + FOLDERS.len();

/// What Start shows and opens for `id`: its icon in [`ICONS`], its name,
/// where it goes, its folder.
fn item(mine: &mine::Mine, id: u8) -> (u8, Text<40>, Place, Group) {
    if let Some(o) = id.checked_sub(MINE).and_then(|k| mine.get(k)) {
        // (a file has its app's icon)
        use rp_app::system::{CALENDAR, CONTACTS, MUSIC, NOTES, VIDEOS};
        let (icon, kind) = if let Some(app) = o.file() {
            let icon = match app {
                CALENDAR => 0,
                NOTES => 2,
                CONTACTS => 4,
                MUSIC => 7,
                VIDEOS => 20,
                _ => I_PROGRAMS,
            };
            (icon, Group::Place)
        } else if o.game() {
            (I_GAMES, Group::Game)
        } else {
            (I_PROGRAMS, Group::App)
        };
        return (icon, o.title(), Place::OldGame(o.number()), kind);
    }
    let it = ITEMS[usize::from(id) % N_ITEMS];
    (it.icon, Text::of(it.label), it.to, it.kind)
}

/// Names in order, a letter's two cases alike.
fn by_name(a: &[u8], b: &[u8]) -> core::cmp::Ordering {
    let low = |c: &u8| c.to_ascii_lowercase();
    a.iter().map(low).cmp(b.iter().map(low))
}

/// One row of the Programs page: a folder's heading or a program.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ListRow {
    Head(usize),
    Item(u8),
}

/// The Programs page's rows, top to bottom: each folder's heading, then
/// its programs by name; each with its top from the list's top. Rows and
/// the list's whole height.
fn program_rows(mine: &mine::Mine) -> ([(u16, ListRow); ROWS], usize, u16) {
    let mut all = [0u8; N_ITEMS + mine::MOST];
    let mut count = 0;
    // (a file sent to the desktop is on the desktop alone)
    let program = |k: &u8| mine.get(*k).is_some_and(|o| o.file().is_none());
    let cards = (0..mine.len()).filter(program).map(|k| MINE + k);
    for id in (0..N_ITEMS as u8).chain(cards) {
        all[count] = id;
        count += 1;
    }
    let ids = &mut all[..count];
    ids.sort_unstable_by(|&a, &b| {
        let (a, b) = (item(mine, a).1, item(mine, b).1);
        by_name(a.get(), b.get())
    });
    let mut rows = [(0u16, ListRow::Head(0)); ROWS];
    let (mut n, mut y) = (0, 0u16);
    for (f, &(kind, _)) in FOLDERS.iter().enumerate() {
        let mut first = true;
        for &id in ids.iter().filter(|&&id| item(mine, id).3 == kind) {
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

/// Every field's start, made as a value or straight into a slot
/// (`rp_hal_mem::in_place!`): one list for [`Classic::new`] and
/// [`Classic::new_in`].
macro_rules! classic_start {
    ($sys:expr, $($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Classic {
            sys: $sys,
            desks: @each Desk::EMPTY,
            pages: 1,
            at: 0,
            main: 0,
            turn: None,
            edge: None,
            small: false,
            glance: Glance::NONE,
            drawn: Now { day: 0, minute: 0 },
            charge: None,
            radios: rp_app::radio::Now::OFF,
            space: None,
            space_at: None,
            space_ask: None,
            spacing: false,
            radio: None,
            puzzle: puzzle::Puzzle::NEW,
            slides: slides::Slides::NEW,
            watch: watch::Watch::NEW,
            games: games::Games::NEW,
            mine: mine::Mine::NEW,
            radar: radar::Radar::NEW,
            tuner: radio::Radio::NEW,
            ms: 0,
            dials: dials::Dials::NONE,
            faces: widget::Faces::NONE,
            timer: None,
            arrange: Arrange::Placed,
            auto: false,
            free: false,
            own: [0; OWN_MOST],
            uses: @each 0,
            recent: DEFAULT_RECENT,
            changed: false,
            wx: WeatherNow::NONE,
            hits: Hits::new(),
            fsel: None,
            menu: Menu::None,
            row: 0,
            press: None,
            moving: None,
            glide: Glide::NONE,
            chosen: None,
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
            big: @each None,
            asking: None,
            missing: 0,
            now: music::Now::new(),
            running: running::List::NONE,
        })
    };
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
        let mut d = classic_start!(sys, value);
        d.lay_first();
        d
    }

    /// [`Classic::new`] made straight into `slot` (the program's, in
    /// `.bss`), a field at a time: made on the stack and moved it was a
    /// 5.8 KB frame before the last three widgets (the stack rule, P6:
    /// 4 KB).
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>, sys: System) -> &mut Self {
        let d = classic_start!(sys, slot,);
        d.lay_first();
        d
    }

    /// The first page as it comes: the weather over the desk's icons.
    #[inline(never)]
    fn lay_first(&mut self) {
        self.desks[0] = home::first_page(Some(Size::Wide), false, true, &DEFAULT_DESK, |_| ());
        self.mine.come();
    }

    // ---- pictures ----

    /// The icons wanted at size index `s`, as a mask of [`ICONS`].
    fn wanted(&self, s: usize) -> u32 {
        let bit = |i: u8| 1u32 << i;
        let desk = || {
            let on = self.all_icons();
            // (a card's own that has no icon, or not yet)
            let own = match self.own_shown() {
                0 => 0,
                on => (0..self.mine.len())
                    .filter(|k| on & 1 << k != 0)
                    .fold(bit(I_GAMES) | bit(I_PROGRAMS), |m, k| {
                        m | bit(item(&self.mine, MINE + k).0)
                    }),
            };
            (0u8..)
                .zip(&ITEMS)
                .filter(|&(id, _)| on & 1 << id != 0)
                .fold(own, |m, (_, it)| m | bit(it.icon))
        };
        match s {
            // (the Game widget's, from a card whose 64s are from before it)
            0 => {
                let game = self.missing & 1 << 3 != 0
                    && (self.has(Kind::Game) || matches!(self.menu, Menu::Gallery(_)));
                let game = rp_app::system::GAME_ICONS
                    .iter()
                    .fold(bit(I_GAMES), |m, &i| m | bit(i))
                    * u32::from(game);
                game | if self.small { 0 } else { desk() }
            }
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

    /// The pictures the cards' own need: the desktop's of those on it,
    /// Start's while Start or the wall shows them.
    fn own_wanted(&mut self) {
        let side = if self.small { PACKS[1].1 } else { PACKS[0].1 };
        self.mine.desk = (self.own_shown(), side);
        self.mine.start |= matches!(self.menu, Menu::Wall(_));
    }

    /// The next file to ask the card for, if a picture is wanted.
    fn next_pack(&self) -> Option<u8> {
        for s in 0..PACKS.len() {
            if self.missing & 1 << s == 0 && self.wanted(s) & !self.have(s) != 0 {
                return Some(s as u8);
            }
        }
        (self.missing & 1 << 3 == 0 && (0..BIG).any(|k| self.big[k].is_none() && self.wants_big(k)))
            .then_some(3)
    }

    /// Whether a widget shows picture `k` of [`WX_PACK`].
    fn wants_big(&self, k: usize) -> bool {
        let kind = if k == 0 { Kind::Weather } else { Kind::Game };
        self.has(kind) || matches!(self.menu, Menu::Gallery(_))
    }

    /// The memory and the card asked about, if a widget shows them and the
    /// last answer is ten minutes old (each ask is one the OS answers from
    /// what it knows; the card is counted once).
    fn space_due(&mut self, cx: &Ctx) {
        let gallery = matches!(self.menu, Menu::Gallery(_));
        if self.spacing
            || self.space_ask.is_some()
            || !(gallery || self.shows(|k| matches!(k, Kind::Memory | Kind::Storage)))
        {
            return;
        }
        // (the memory every ten minutes; the card counted anew each day)
        let now = widget::minutes(cx.now);
        let day = |m: u32| m / rp_pim::date::DAY_MIN;
        match self.space_at {
            Some(t) if now.abs_diff(t) < 10 => return,
            Some(t) if day(t) == day(now) => self.space_ask = Some(1),
            _ => self.space_ask = Some(0),
        }
        self.space_at = Some(now);
    }

    /// The slide show told where the page shown has it.
    fn slides_check(&mut self, cx: &Ctx) {
        let docked = self.sys.charge.is_some_and(|c| c.1);
        self.slides.check(cx, self.slides_here(), docked);
    }

    /// The Radar widget told whether the page shown has it (the gallery
    /// asks for no rain).
    fn radar_check(&mut self, cx: &Ctx) {
        let here = !matches!(self.menu, Menu::Gallery(_)) && self.shows(|k| k == Kind::Radar);
        self.radar.check(cx, here, &self.wx);
        let here = !matches!(self.menu, Menu::Gallery(_)) && self.shows(|k| k == Kind::Radio);
        self.tuner.check(cx, here);
    }

    fn shows_puzzle(&self) -> bool {
        self.has(Kind::Puzzle) || matches!(self.menu, Menu::Gallery(_))
    }

    /// The wallpaper chosen, as the puzzle numbers them (the picture has
    /// no small one kept: the built-in's).
    fn wall(&self) -> u8 {
        match self.sys.wallpaper {
            rp_app::system::Wallpaper::Pack(n) => n + 1,
            _ => 0,
        }
    }

    /// The pictures no longer wanted given back to the store.
    fn tidy(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        for k in 0..BIG {
            if !self.wants_big(k)
                && let Some(p) = self.big[k].take()
            {
                pics.free(p);
            }
        }
        for s in 0..PACKS.len() {
            let w = self.wanted(s);
            for (i, p) in self.pics[s].iter_mut().enumerate() {
                if w & 1 << i == 0
                    && let Some(q) = p.take()
                {
                    pics.free(q.pic());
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
            let each = usize::from(WX_SIDE) * usize::from(WX_SIDE) * 4;
            for k in 0..BIG {
                if self.big[k].is_none() && self.wants_big(k) {
                    self.big[k] = body.get(k * each..).and_then(|b| put(WX_SIDE, b));
                    if self.big[k].is_none() {
                        // An older file or a full store: not asked again.
                        self.missing |= 1 << 3;
                    }
                }
            }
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
                self.pics[k][i] = p.and_then(mine::Held::of);
            }
        }
    }

    // ---- drawing ----

    /// Icon `icon` at `side` (48, 32 or 24) with its top left at x, y; a
    /// plain key with its initial while its picture isn't in (never
    /// nothing: the rule, a missing part draws plainly).
    fn icon(&self, f: &mut Frame, cx: &Ctx, icon: u8, side: u16, x: u16, y: i32) {
        if rp_app::system::GAME_ICONS.contains(&icon) {
            // (a native game: R1459)
            let rise = match side {
                48 => kit::Rise::Icon48,
                32 => kit::Rise::Icon32,
                _ => kit::Rise::Icon24,
            };
            kit::sunrise(f, cx, rise, x + side / 2, y + i32::from(side) * 3 / 4);
        }
        let k = PACKS.iter().position(|p| p.1 == side).unwrap_or(2);
        if let Some(p) = self.pics[k]
            .get(usize::from(icon))
            .copied()
            .flatten()
            .map(mine::Held::pic)
        {
            if let Ok(y) = i16::try_from(y) {
                f.push(Cmd::Pic { x, y, pic: p });
            }
            return;
        }
        let Ok(y) = u16::try_from(y) else { return };
        let r = Rect::new(x, y, side, side);
        kit::blank(f, cx, r);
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
    ///
    /// A long name (a game's folder) stands on two lines, as Windows' did,
    /// its last cut with "..": the first line is as much of it as fits.
    fn label(f: &mut Frame, cx: &Ctx, cell: Rect, s: &[u8], on_key: bool) {
        let font = cx.fonts.ui;
        let room = cell.w - 4;
        let y = cell.y + cell.h - 16;
        if font.width(s) <= room {
            return Self::label_line(f, cx, cell, y, s, on_key);
        }
        let fits = |&k: &usize| s[k] == b' ' && font.width(&s[..k]) <= room;
        let Some(k) = (1..s.len()).rev().find(fits) else {
            return Self::label_line(f, cx, cell, y, s, on_key);
        };
        Self::label_line(f, cx, cell, y - 8, &s[..k], on_key);
        Self::label_line(f, cx, cell, y + 10, &s[k + 1..], on_key);
    }

    /// One line of it, cut to the cell.
    fn label_line(f: &mut Frame, cx: &Ctx, cell: Rect, y: u16, s: &[u8], on_key: bool) {
        let room = cell.w - 4;
        let w = cx.fonts.ui.width(s).min(room);
        let x = cell.x + cell.w.saturating_sub(w) / 2;
        // A name over the wallpaper has no box behind it (kit os-0021; the
        // desktop's names had kept theirs): the shell gives every word
        // over the wallpaper its glyphs' own soft glow (R722). On a key
        // the word has its 1 px shadow, as every key's has.
        if on_key {
            kit::fitted(f, x + 1, y + 1, cx.fonts.ui, SHADOW, s, room);
        }
        kit::fitted(f, x, y, cx.fonts.ui, WHITE, s, room);
    }

    fn programs_page(&self) -> bool {
        self.page == Page::Programs && self.find.is_empty()
    }

    /// The Start menu's targets, the Programs page's unscrolled.
    fn start_nav(&self) -> ([(Rect, StartHit); NAV], usize) {
        let mut out = [(Rect::new(0, 0, 0, 0), StartHit::Panel); NAV];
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
            let (rows, n_rows, _) = program_rows(&self.mine);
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

    // ---- the Start menu ----

    /// The rows the find line's words match (any part of a name, any case).
    fn found(&self) -> impl Iterator<Item = u8> + '_ {
        let q = self.find.get();
        let mine = (0..self.mine.len()).map(|k| MINE + k);
        (0..N_ITEMS as u8)
            .chain(mine)
            .filter(move |&id| rp_app::words::find(item(&self.mine, id).1.get(), q).is_some())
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
        let y = r.y + (r.h - 24) / 2;
        let own = match hit {
            StartHit::Item(id) => id.checked_sub(MINE).and_then(|k| self.mine.pic(k)),
            _ => None,
        };
        match (own, i16::try_from(y)) {
            (Some(pic), Ok(y)) => f.push(Cmd::Pic {
                x: r.x + 10,
                y,
                pic,
            }),
            _ => self.icon(f, cx, icon, 24, r.x + 10, i32::from(y)),
        }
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
                self.mine.start = true;
                did::did(did::b(4));
                Reply::Redraw
            }
            StartHit::Recent(i) => match self.recent.get(usize::from(i)) {
                Some(&id) => {
                    did::did(did::w(6));
                    self.open(id)
                }
                None => Reply::Nothing,
            },
            StartHit::Today => {
                // Today is the main page (R811)
                self.show_page(self.main);
                self.turn = None;
                Reply::Open(Place::Home)
            }
            // (the shell keeps when each was played: none of Recent's)
            StartHit::Item(id) if id >= MINE => self.open_mine(id),
            StartHit::Item(id) => self.open(id),
            StartHit::Programs => {
                self.page = Page::Programs;
                self.mine.come();
                self.mine.start = true;
                did::did(did::w(7));
                self.slist.top();
                self.sfsel = None;
                Reply::Redraw
            }
            StartHit::Back => {
                self.page = Page::Main;
                self.sfsel = None;
                Reply::Redraw
            }
            StartHit::Settings => {
                did::did(did::w(8));
                self.open(10)
            }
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
        if p.held || self.menu != Menu::None || self.moving.is_some() || self.chosen.is_some() {
            return None;
        }
        match p.hit? {
            HomeHit::Tile(k) => {
                let t = self.desk().get(k)?;
                match Kind::of(t.id) {
                    Some(kind) => Some(kind.opens()),
                    None => {
                        let id = mine::shown(&self.own, &self.mine, t.id)?;
                        Some(item(&self.mine, id).2)
                    }
                }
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
        } else if self.moving.is_some() {
            ("Done", "Cancel")
        } else if let Menu::Wall(w) = self.menu {
            (
                "Done",
                if w.from.is_some() {
                    "Cancel"
                } else if w.on < self.pages && w.on != self.main {
                    "Remove"
                } else {
                    ""
                },
            )
        } else if matches!(self.menu, Menu::Gallery(_)) {
            ("Cancel", "Add")
        } else if matches!(self.menu, Menu::Options(_)) {
            ("Cancel", "Save")
        } else if let Some(c) = self.chosen {
            (
                "Done",
                if self.ways(c.k).is_empty() {
                    ""
                } else {
                    "Options"
                },
            )
        } else {
            ("Calendar", "Edit Today")
        }
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.put_games();
        self.own_wanted();
        self.mine.tidy(cx);
        self.tidy(cx);
        self.now.tidy(cx);
        self.watch.passed(cx.ms);
        self.dials.want(cx, self.dials_had(cx), self.dials_here());
        if !self.has(Kind::Contacts) && !matches!(self.menu, Menu::Gallery(_)) {
            self.faces.free(cx);
        }
        let here = self.shows(|k| k == Kind::Puzzle);
        self.puzzle.check(cx, here);
        self.slides_check(cx);
        let game = self.shows(|k| k == Kind::Game);
        self.games.check(cx, game);
        self.radar_check(cx);
        if !self.has(Kind::Radar) {
            self.radar.put_away(cx);
        }
        if !self.has(Kind::Slides) {
            self.slides.put_away(cx);
        }
        self.drawn = cx.now;
        self.charge = self.sys.charge;
        self.radios = self.sys.radios;
        self.space_due(cx);
        if !self.shows_puzzle() {
            self.puzzle.put_away(cx);
        }
        self.home_draw(f, cx);
        self.running_draw(f, cx);
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.ms = cx.ms;
        // Running Programs is over the home: every touch and key is its
        if self.running.up() && !matches!(e, Event::Tick) {
            return self.running.event(e);
        }
        match e {
            Event::Tick => {
                // The organizer's widgets drawn again only when what they
                // show has changed (the minute passing an appointment, a
                // task ticked elsewhere): nothing drawn at rest otherwise.
                let glance = self.shows(|k| k.ages(self.drawn, cx.now))
                    || self.charge != self.sys.charge && self.shows(|k| k == Kind::Battery)
                    || self.radios != self.sys.radios && self.shows(|k| k == Kind::Wireless)
                    || self.shows(Kind::glances) && Glance::read(cx) != self.glance;
                // the record and meters, beside any other motion
                self.space_due(cx);
                self.slides_check(cx);
                // the stopwatch's second: its ring first, a piece a step,
                // then all of it at once; drawn now if it has no ring
                let mut glance = glance;
                self.radar_check(cx);
                glance |= self.radar.tick(cx.ms);
                let watch = self.shows(|k| k == Kind::Stopwatch) && self.watch.next().is_some();
                if watch && self.watch.passed(cx.ms) {
                    self.dials.want(cx, self.dials_had(cx), self.dials_here());
                    glance |= !self.dials.due();
                }
                let slid = self.puzzle.tick(cx.ms);
                let still = !self.sys.motion.moves(rp_app::system::Cause::Hand);
                let dial = match () {
                    () if !self.at_rest() => dials::Step::Rest,
                    // (one slot a step: the puzzle's, a dial's, or some
                    // rows of the slide show's)
                    () => match self.puzzle.step(cx, still) {
                        dials::Step::Rest => match self.dials.step(cx, still) {
                            dials::Step::Rest => self.slides.step(cx, still),
                            s => s,
                        },
                        s => s,
                    },
                };
                let glance = glance || dial == dials::Step::Changed;
                let moving = slid || self.shows(|k| k == Kind::Music) && self.now.tick();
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
                    // (a piece painted: the next one's step, nothing drawn)
                    Reply::Nothing if dial == dials::Step::Painted => Reply::Wait,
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
        kit::key(f, cx, fr, KeyState::Rest);
        self.icon(f, cx, I_SEARCH, 24, fr.x + 8, i32::from(fr.y + 8));
        let at = Rect::new(fr.x + 26, fr.y, fr.w - 26, fr.h);
        kit::typed(f, cx, at, self.find.get(), b"Type to find", self.typing);
        self.shits.add(fr, StartHit::Find);
        let mut y = p.y + 56;
        if !self.find.is_empty() {
            let mut any = false;
            let ids: [u8; N_ITEMS] = {
                let mut a = [u8::MAX; N_ITEMS];
                for (a, id) in a.iter_mut().zip(self.found()) {
                    *a = id;
                }
                a
            };
            for &id in ids.iter().take_while(|&&i| i != u8::MAX).take(5) {
                let it = item(&self.mine, id);
                self.start_row(
                    f,
                    cx,
                    Rect::new(x, y, iw, ROW_H),
                    (it.0, it.1.get(), false),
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
            let (rows, n_rows, height) = program_rows(&self.mine);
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
                        let it = item(&self.mine, id);
                        let r = Rect::new(x, ry, iw, ROW_H);
                        self.start_row(f, cx, r, (it.0, it.1.get(), false), StartHit::Item(id));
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
        let _by = did::by(&e);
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
                self.find.put(c);
                self.sfsel = None;
                Reply::Redraw
            }
            Event::Delete => {
                self.find.rub();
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
                    return self.start_tap(StartHit::Item(id));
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

    fn looked_at(&mut self, yes: bool) {
        // (a running stopwatch goes on while its page is lit)
        self.slides.looked_at(yes);
        // (a card put in, a program installed since)
        if yes {
            self.mine.come();
        }
        self.radar.looked_at(yes);
        self.tuner.looked_at(yes);
    }

    fn start_opened(&mut self) {
        self.page = Page::Main;
        self.find = Text::EMPTY;
        self.typing = false;
        self.sfsel = None;
        self.slist.top();
        self.spress = None;
        self.slide = None;
        self.slide_pending = self.sys.motion.moves(rp_app::system::Cause::Hand);
    }

    fn system(&mut self, s: &System) {
        self.sys = *s;
    }

    fn bars(&mut self, f: &mut Frame, b: Bars, cx: &Ctx) -> bool {
        did::shown(did::b(5));
        did::shown(did::w(9));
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
        // The pages (the pick A, R811): a dot each between the softkeys,
        // the one shown larger and white; a plus for the empty one past
        // them (the pick 2A, R1146). (while Start's find line is typed the
        // keyboard's button is there)
        let more = self.one_more();
        if (self.pages > 1 || more) && !(self.typing && b.start_open) {
            let y = b.softkeys.y + b.softkeys.h / 2;
            if self.fsel == Some(HomeHit::Dots) && self.menu == Menu::None {
                ring(f, Some(home::DOTS));
            }
            let n = self.pages + u8::from(more);
            let x0 = W / 2 - 10 * u16::from(n - 1);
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
            if more {
                let x = x0 + 20 * u16::from(self.pages);
                for r in [
                    Rect::new(x - 5, y - 1, 10, 2),
                    Rect::new(x - 1, y - 5, 2, 10),
                ] {
                    f.push(Cmd::Tint {
                        r,
                        color: keep(0xFF8A_94A4),
                    });
                }
            }
        }
        if b.start_open {
            kit::key(f, cx, Rect::new(2, 2, 104, b.title.h - 4), KeyState::On);
        }
        true
    }

    fn quick(&self) -> bool {
        self.turn.is_some()
            || self.slide.is_some()
            || self.glide.moving()
            || self.slist.moving()
            || self.puzzle.sliding()
            || ((self.dials.due() || self.puzzle.due() || self.slides.due()) && self.at_rest())
    }

    fn next(&self) -> Option<u32> {
        let watch = self
            .watch
            .next()
            .filter(|_| self.shows(|k| k == Kind::Stopwatch));
        // (the soonest of them)
        let sooner = |a: Option<u32>, b: Option<u32>| match (a, b) {
            (Some(a), Some(b)) => Some(if a.wrapping_sub(b) < u32::MAX / 2 {
                b
            } else {
                a
            }),
            (a, b) => a.or(b),
        };
        sooner(sooner(watch, self.radar.next()), self.tuner.next())
    }

    fn running(&mut self, list: &[Running]) {
        // (any menu or carried icon put away first)
        self.put_back();
        (self.menu, self.chosen, self.press) = (Menu::None, None, None);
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
        if self.spacing
            || self.puzzle.asked()
            || self.slides.asked()
            || self.games.asked()
            || self.radar.asked()
            || self.tuner.asked()
            || self.mine.asked()
        {
            return None;
        }
        let Some(s) = self.next_pack() else {
            self.own_wanted();
            if !self.mine.waits()
                && let Some(a) = self.mine.ask()
            {
                return Some(a);
            }
            if let Some(n) = self.space_ask.take() {
                self.spacing = true;
                return Some(NetAsk {
                    what: b"CARDSPACE",
                    arg: Text::of(&[b'0' + n]),
                });
            }
            if self.turn.is_none()
                && let Some(a) = self.radar.ask().or_else(|| self.tuner.ask())
            {
                return Some(a);
            }
            if self.shows(|k| k == Kind::Game)
                && let Some(a) = self.games.ask()
            {
                return Some(a);
            }
            if self.shows(|k| k == Kind::Puzzle)
                && let Some(a) = self.puzzle.ask(self.wall())
            {
                return Some(a);
            }
            // (the song's own questions first: a picture is thousands)
            let song = self.now.ask();
            if song.is_none() && self.at_rest() {
                return self.slides.ask().or_else(|| self.mine.ask());
            }
            return song.or_else(|| self.mine.ask());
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
        if self.spacing {
            self.spacing = false;
            let was = self.space;
            self.space = Space::of(if ok { body } else { &[] }).or(was);
            // (counted a piece a question: on until it is whole)
            if ok && self.space.is_some_and(|s| !s.whole) {
                self.space_ask = Some(1);
            }
            // (a card put in since)
            if ok && was.is_some_and(|w| w.card.0 == 0) && self.space.is_some_and(|s| s.card.0 > 0)
            {
                self.space_ask = Some(0);
            }
            return if self.space == was {
                Reply::Nothing
            } else {
                Reply::Redraw
            };
        }
        if self.mine.asked() {
            if self.mine.opening() {
                let _ = self.mine.answer(ok, body, cx);
                return Reply::Open(Place::Handed(match (ok, body) {
                    (true, [app]) => *app,
                    _ => rp_app::system::GONE,
                }));
            }
            return if self.mine.answer(ok, body, cx) {
                Reply::Redraw
            } else {
                Reply::Wait
            };
        }
        if self.games.asked() {
            return if self.games.answer(ok, body) {
                Reply::Redraw
            } else if self.games.due() {
                Reply::Wait
            } else {
                Reply::Nothing
            };
        }
        if self.tuner.asked() {
            return if self.tuner.answer(ok, body, cx) {
                Reply::Redraw
            } else {
                Reply::Nothing
            };
        }
        if self.radar.asked() {
            return if self.radar.answer(ok, body, cx) {
                Reply::Redraw
            } else {
                Reply::Nothing
            };
        }
        if self.slides.asked() {
            return if self.slides.answer(ok, body, cx) {
                Reply::Redraw
            } else if self.slides.due() {
                Reply::Wait
            } else {
                Reply::Nothing
            };
        }
        if self.puzzle.asked() {
            self.puzzle.answer(ok, body, cx);
            return Reply::Redraw;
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

    fn radio_ask(&mut self) -> Option<rp_app::radio::Ask> {
        self.radio.take()
    }

    fn keep(&self, out: &mut [u8]) -> usize {
        self.keep_into(out)
    }

    fn restore(&mut self, kept: &[u8]) {
        self.restore_from(kept);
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

mod games;
mod grid;
mod home;
mod mine;
pub mod music;
mod puzzle;
mod radar;
mod radio;
mod running;
mod slides;
mod watch;
mod widget;

#[cfg(test)]
mod tests;
