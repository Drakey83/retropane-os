//! The ring's seven pages beside Today (docs/design/spb-pages.md, the
//! rulings for the carousel, 2026-12-04, and SPB-7f): Games, Applications,
//! Music, Videos, Pictures, Agenda and System, one program the shell opens
//! on a page ([`rp_app::INTENT_PAGE`]), drawn in the apps' frosted Aero
//! glass over the wallpaper (SPB-7e).
//!
//! Iterate, don't imitate (rule 0), per part:
//! - **SPB Mobile Shell 3's panels** were each a plug-in of the shell, in
//!   memory all the time; Android's launcher pages are one app holding
//!   every widget. Ours is one program loaded only while a page beside
//!   Today is up (Today itself stays the shell's), so the seven pages cost
//!   no RAM at home, and each page reads only what it shows: the card's
//!   files listed when its page first opens, thumbnails cut once by the
//!   one JPEG reader (`rp_pim::jpeg`), the agenda from the one store.
//! - **Turning pages**: SPB swiped panels and had no keys for it; WM5 had
//!   no pages. Ours turns by a swipe, by the softkeys (named for the pages
//!   beside, so a key says where it goes), and by the D-pad past the last
//!   thing on a side, so every page is reachable by stylus, finger and
//!   D-pad alike (the rule, 2026-12-03); the page past either end is
//!   Today, the ring closed.
//! - **Applications**: WM5's Start > Programs was a folder window; SPB's
//!   launcher a grid of big icons. Ours is the grid with the icons the
//!   Classic desktop already cut for the card (`DKI48`: no second set),
//!   favourites first.
//! - **Pictures**: WM5's Pictures & Videos read every file whole for its
//!   thumbnails; ours reads a picture a piece at a time into a 96 px
//!   square (the reader shrinks as it decodes: no full-size picture is
//!   ever held), and a picture chosen becomes the wallpaper in one tap.
//! - **System**: WM5 kept brightness five screens deep in Settings; ours
//!   puts what a PDA is asked daily on one page (the pick for R682, three
//!   instruments): the battery, the memory and the card as dials at a
//!   look, the radios and the volume under them, no scrolling.

#![no_std]
#![forbid(unsafe_code)]
// (code that runs once a page is built for its bytes, not its speed)
#![feature(optimize_attribute)]

use rp_app::dial::GAUGE;
use rp_app::dials::{self, Dials, Space};
use rp_app::did;
use rp_app::kit::{self, DIM, KeyState, TEXT};
use rp_app::page::Surface;
use rp_app::radio;
use rp_app::scroll::Answer;
use rp_app::system::{Change, Name, Place, System};
use rp_app::{Argb, Cmd, Ctx, Event, Frame, Key, NetAsk, Program, Rect, Reply, Text, W, clock};

use rp_app_music::music_events::{SWIPE, Stroke};
#[allow(clippy::wildcard_imports)]
use rp_app_music::shared::*;
pub use rp_app_music::shared::{
    AGENDA, APPLICATIONS, FILES, GAMES, MUSIC, PAGES, PICTURES, RADIO_SONG, STATIONS, SYSTEM,
    Station, THUMBS, VIDEOS, VIEW, station_why,
};
pub use rp_app_music::{MusicApp, Spot, Tab, Target};
use rp_app_music::{media, music_app};

mod films;
mod games;
pub use films::{
    FLAT as FILM_FLAT, LARGE as FILM_LARGE, PIECES as FILM_PIECES, STRIP as FILM_STRIP,
};
pub use games::{FILE_BYTES as GAME_PICTURE_BYTES, Scene as GamesScene};

/// The Music app's tabs in order (previews, the PC's compose tests).
#[must_use]
pub fn music_app_tabs() -> [Tab; 6] {
    music_app::TABS
}

/// The page dots' strip (the kit's foot).
const DOTS: Rect = kit::FOOT;

/// Music's page (K1, R813): from under the title bar to the dots, the deck
/// and the four albums whole.
/// (Whole tiles, as a list's window is cut to: 520 rows lost the albums'
/// bottom edge.)
const CARD_VIEW: Rect = Rect::new(0, 40, W, 512);
const CARD_GAP: u16 = 6;
const _: () =
    assert!(CARD_VIEW.h.is_multiple_of(32) && DECK + CARD_GAP + music_app::LATELY_H <= CARD_VIEW.h);

/// Where a program's tile goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Go {
    /// Out of the pages.
    Place(Place),
    /// Another of the pages.
    Page(u8),
}

const fn not_yet(n: &[u8]) -> Go {
    Go::Place(Place::NotYet(Name::of(n)))
}

/// Applications' programs: icon, name, where it goes.
pub const PROGRAMS: [(u8, &[u8], Go); 16] = [
    (I_CALENDAR, b"Calendar", Go::Place(Place::App(0))),
    (I_CONTACTS, b"Contacts", Go::Place(Place::App(1))),
    (I_TASKS, b"Tasks", Go::Place(Place::App(2))),
    (I_WEATHER, b"Weather", Go::Place(Place::Weather)),
    (I_NOTES, b"Notes", Go::Place(Place::App(3))),
    (I_CALCULATOR, b"Calculator", Go::Place(Place::App(4))),
    (I_SETTINGS, b"Settings", Go::Place(Place::App(5))),
    (I_GAMES, b"Games", Go::Page(GAMES)),
    (I_MEDIA, b"Music", Go::Page(MUSIC)),
    (I_PICTURES, b"Pictures", Go::Page(PICTURES)),
    (I_CLOCK, b"Agenda", Go::Page(AGENDA)),
    (I_INBOX, b"Inbox", not_yet(b"Inbox")),
    (I_BROWSER, b"Browser", not_yet(b"Browser")),
    (
        I_FILES,
        b"Files",
        Go::Place(Place::App(rp_app::system::FILES)),
    ),
    (I_RECORD, b"Record", not_yet(b"Record")),
    // (in Reader's place until Reader is built: the page is full, R1231)
    (
        I_LEGACYSYNC,
        b"LegacySync",
        Go::Place(Place::App(rp_app::system::LEGACYSYNC)),
    ),
];
/// The favourites (Applications' first row): [`PROGRAMS`]' first four.
const FAVOURITES: usize = 4;

/// A thumbnail's cell: four across.
const CELL: u16 = (WIDE - 3 * 8) / 4;

/// What a touch or the D-pad can act on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    /// Games: the large picture and its Play (Game Mode).
    Play,
    /// Games: game `n`'s small picture.
    Game(u8),
    /// Games: "All 10", every game shown.
    AllGames,
    /// Games: "Add a game".
    AddGame,
    /// Add a game: the card's key `k` (0 all of them).
    GamesOn(u8),
    /// Add a game: the `n`th program, to add.
    Tile(u16),
    /// Applications: program `n` of [`PROGRAMS`].
    Program(u8),
    /// Pictures: the chosen picture made the playing song's album cover.
    MakeCover,
    /// Music: file `n` of the page's list; Videos: film `n` of the card.
    File(u8),
    /// Videos: all of them (the app).
    Films,
    /// Pictures: picture `n`.
    Picture(u8),
    /// Pictures: the chosen picture made the wallpaper.
    MakeWallpaper,
    /// Agenda: the clock.
    Clock,
    /// Agenda: an occurrence (Calendar opens).
    Event(u8),
    /// Agenda: a task due (Tasks opens).
    Task(u8),
    /// System: the battery's dial (0), Wi-Fi's key (1), Bluetooth's (2),
    /// the memory's dial (3), the SD card's (4).
    Status(u8),
    /// Games' key `n` (the controller, the sound, the memory): Bluetooth,
    /// the memory's Settings.
    Ready(u8),
    /// System: a key of the screen's (brightness, contrast, look):
    /// Settings opens.
    Screen(u8),
    /// Page dot `n` (0: Today).
    Dot(u8),
    /// The apps' menu key (the Music app as its own program, R763).
    Menu,
    /// The Music app's targets (R787c: its own type).
    Music(music_app::Target),
}

/// System's rows (content): the dials' glass, the two radios' keys, the
/// volume's glass and the screen's keys.
const INSTRUMENTS: u16 = 4;
const RADIOS: u16 = INSTRUMENTS + 196;
const VOLUME: u16 = RADIOS + 76;
const SCREEN: u16 = VOLUME + 68;
/// The volume's groove, across the glass (its row is the glass's).
const GROOVE: Rect = Rect::new(MARGIN + 16, 0, WIDE - 32, 5);
/// How old the memory's figure may be, minutes.
const SPACE_MIN: u16 = 10;

/// The volume (0-100) with the pen at `x`.
fn volume_at(x: u16) -> u8 {
    let along = x.clamp(GROOVE.x, GROOVE.x + GROOVE.w) - GROOVE.x;
    (u32::from(along) * 100 / u32::from(GROOVE.w)) as u8
}

/// `s` in capitals, as much as `out` holds.
fn upper<'a>(s: &[u8], out: &'a mut [u8]) -> &'a [u8] {
    let n = s.len().min(out.len());
    for (o, c) in out.iter_mut().zip(s) {
        *o = c.to_ascii_uppercase();
    }
    &out[..n]
}

/// "1 device", "2 devices".
fn devices(n: u8, out: &mut [u8]) -> usize {
    let mut d = [0u8; 4];
    let word: &[u8] = if n == 1 { b" device" } else { b" devices" };
    join(out, &[num(usize::from(n), &mut d), word])
}

/// Every field's start, made as a value or straight into a slot
/// (`rp_hal_mem::in_place!`): one list for [`Pages::opened`] and
/// [`Pages::opened_in`].
macro_rules! pages_start {
    ($page:expr, $sys:expr; $($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Pages {
            sys: $sys,
            s: Surface::new(VIEW),
            card: 0,
            empty: None,
            stroke: None,
            chosen: None,
            change: None,
            said: $page,
            air: Air::NONE,
            ms: 0,
            reel: films::Reel::NEW,
            shelf: games::Shelf::NEW,
            toggled: None,
            game_menu: rp_app::menu::Menu::alone(),
            dials: Dials::OWN,
            space: None,
            space_at: None,
            space_ask: None,
            spacing: false,
            lib: @with media::Media::make,
        })
    };
}

/// The pages.
pub struct Pages {
    sys: System,
    /// The page's scroll, its targets (the D-pad reaches what is scrolled
    /// away), the page dots, the D-pad's focus, the target under the pen
    /// and the page's height (R787c: one part, rp_app::page).
    s: Surface<Hit, 72>,
    /// The player's card as last drawn, how tall (Music's page; 0 on any
    /// other): all of it opens the Music app ([`Self::hit_at`]).
    card: u16,
    /// The empty window of this app instead ([`rp_app::INTENT_EMPTY`]).
    empty: Option<u8>,
    stroke: Option<Stroke>,
    /// Pictures' chosen picture.
    chosen: Option<u8>,
    change: Option<Change>,
    /// The page last said in the run log ([`Program::log`]).
    said: u8,
    /// The radios as the OS told them (R682: System's tiles and Games'
    /// ready card read them live).
    air: Air,
    /// The clock as the last event or frame told it (ms).
    ms: u32,
    /// The card pipeline both programs share (R787c: files, pictures, the
    /// player, Music): its own part, `media`.
    lib: media::Media,
    /// The Videos card.
    reel: films::Reel,
    /// The Games card.
    shelf: games::Shelf,
    /// A picker's tile tapped, till the records are at hand.
    toggled: Option<games::Prog>,
    /// A game's menu (the shared one).
    game_menu: rp_app::menu::Menu,
    /// System's instruments, and what the memory's and the card's show:
    /// the last answer, when it was asked for, what to ask next, and
    /// whether an answer is on its way.
    dials: Dials,
    space: Option<Space>,
    space_at: Option<(i32, u16)>,
    space_ask: Option<u8>,
    spacing: bool,
}

impl Pages {
    /// The pages as an opening asks: on page `intent - INTENT_PAGE`
    /// (Games when it names none).
    #[must_use]
    pub fn opened(sys: System, intent: u8) -> Self {
        let page = Self::first_page(intent);
        let mut p = pages_start!(page, sys; value);
        p.lib.here = page;
        p.lib.wanted = wanted;
        p.empty = Self::empty_of(intent);
        p
    }

    /// [`Self::opened`] made straight into the program's slot, a field at a
    /// time (`rp_hal_mem::in_place!`): made whole and moved it took a
    /// 7,240 B frame in the program's entry (`cargo xtask ci`'s stack
    /// rule, 2026-12-05).
    pub fn opened_in(
        slot: &mut core::mem::MaybeUninit<Self>,
        sys: System,
        intent: u8,
    ) -> &mut Self {
        let page = Self::first_page(intent);
        let p = pages_start!(page, sys; slot,);
        p.lib.here = page;
        p.lib.wanted = wanted;
        p.empty = Self::empty_of(intent);
        p
    }

    /// The app whose empty window an opening names.
    fn empty_of(intent: u8) -> Option<u8> {
        intent
            .checked_sub(rp_app::INTENT_EMPTY)
            .filter(|&n| usize::from(n) < rp_app::system::APPS.len())
    }

    /// The page an opening names (Games when it names none; Applications,
    /// which asks for the icons alone, for an empty window).
    fn first_page(intent: u8) -> u8 {
        if Self::empty_of(intent).is_some() {
            return APPLICATIONS;
        }
        intent
            .checked_sub(rp_app::INTENT_PAGE)
            .filter(|&p| usize::from(p) < PAGES.len())
            .unwrap_or(GAMES)
    }

    /// The Games card with other games than this OS's own, and when each
    /// was played (minutes since 1970): the previews' ten.
    pub fn with_games(&mut self, names: &'static [&'static str], played: &[u32]) {
        self.shelf.with(names, played);
    }

    /// "Add a game" open, as its key opens it (the previews).
    pub fn with_picker(&mut self) {
        self.games_add();
    }

    /// The large game's menu open (the previews).
    pub fn with_menu(&mut self) {
        self.game_menu.open();
    }

    /// Game `g` played at minute `at` (the previews).
    pub fn with_played(&mut self, g: u8, at: u32) {
        self.shelf.played_at(g, at);
    }

    /// Every game shown (the previews).
    pub fn with_all(&mut self) {
        self.shelf.scene = games::Scene::All;
    }

    /// A program added by hand (the previews): its number, card and title.
    pub fn with_added(&mut self, number: u32, card: u8, title: &[u8]) {
        self.shelf.with_added(number, card, title);
    }

    /// The page up.
    #[must_use]
    pub const fn page(&self) -> u8 {
        self.lib.here
    }

    /// The D-pad's focus.
    #[must_use]
    pub const fn focus(&self) -> Option<Hit> {
        self.s.fsel
    }

    /// Where `h` was drawn last, on the screen as the shell hosts the
    /// program (the emulator's happy path taps it), if it is in the
    /// window now.
    #[must_use]
    pub fn spot(&self, h: Hit) -> Option<Rect> {
        self.s.spot(h)
    }

    /// The memory and the card asked about while System shows them: at
    /// first, then every [`SPACE_MIN`] (the OS answers the memory from what
    /// it knows; the card is counted once a day, or once it is put in).
    fn space_due(&mut self, cx: &Ctx) {
        if self.page() != SYSTEM || self.spacing || self.space_ask.is_some() {
            return;
        }
        let now = (cx.now.day, cx.now.minute);
        let known = self.space.is_some_and(|s| s.card.0 > 0 && s.whole);
        self.space_ask = match self.space_at {
            Some((d, m)) if d == now.0 && m.abs_diff(now.1) < SPACE_MIN => return,
            Some((d, _)) if d == now.0 && known => Some(1),
            _ => Some(0),
        };
        self.space_at = Some(now);
    }

    // ---- turning ----

    /// The card `by` places on, in the user's own order (R1146): 0 Today,
    /// else a page plus one.
    fn beside(&self, by: i8) -> u8 {
        self.sys.ring.beside(self.page() + 1, by)
    }

    fn turn(&mut self, by: i8) -> Reply {
        match self.beside(by) {
            // Today, the ring closed.
            0 => Reply::Close,
            card => {
                self.go(card - 1);
                Reply::Redraw
            }
        }
    }

    /// A sideways swipe (R701; the D-pad turns straight, R730): the carousel
    /// lifted with the page beside in the glow (Today past either end),
    /// Today's way on every page; the softkeys, named for the pages
    /// beside, still turn straight to them.
    fn ring(&self, by: i8) -> Reply {
        Reply::Open(Place::Ring(self.beside(by)))
    }

    fn go(&mut self, p: u8) {
        if p != self.page() {
            self.lib.here = p;
            self.s.list.top();
            self.s.fsel = None;
            self.chosen = None;
            self.s.spots.clear();
            self.reel.come();
            self.shelf.come();
            // the player may have moved on while another page showed
            self.lib.m.asked_player = false;
        }
    }

    /// A key of the Music page's player, or a song tapped: the word for
    /// the OS's player. Back and next stay inside the card's list.
    fn play(&mut self, h: Hit) -> Reply {
        match h {
            Hit::File(n) => {
                self.lib.m.want = Some(Want::Song(n));
                did::did(did::b(7));
                did::did(did::w(13));
                Reply::Redraw
            }
            Hit::Music(t) => self.view().play(t),
            _ => Reply::Nothing,
        }
    }

    #[optimize(size)]
    fn act(&mut self, h: Hit) -> Reply {
        let open = |p: Place| Reply::Open(p);
        match h {
            Hit::Play => self.games_pick(self.shelf.first()),
            Hit::GamesOn(k) => self.games_tab(k),
            Hit::Tile(k) => self.games_toggle(k),
            Hit::Game(g) => self.games_show(g),
            Hit::AllGames => self.games_all(),
            Hit::Ready(2) => open(Place::App(5)),
            Hit::AddGame => self.games_add(),
            Hit::Program(n) => match PROGRAMS.get(usize::from(n)).map(|p| p.2) {
                Some(Go::Place(p)) => {
                    if !matches!(p, Place::NotYet(_)) {
                        did::did(did::b(4));
                        did::did(did::w(1));
                    }
                    open(p)
                }
                Some(Go::Page(p)) => {
                    self.go(p);
                    Reply::Redraw
                }
                None => Reply::Nothing,
            },
            Hit::Music(music_app::Target::Player(_)) | Hit::File(_) if self.page() == MUSIC => {
                self.play(h)
            }
            Hit::Music(music_app::Target::Album(al)) if self.page() == MUSIC => {
                self.view().play_album(al);
                Reply::Redraw
            }
            // Videos (R1111): the card's keys the app on the film last seen
            // (played on the card, finding 21; what can't be, in the app,
            // which says why)
            Hit::File(k) if self.reel.press(k) => Reply::Animate,
            Hit::File(k) => self
                .reel
                .row(k)
                .map_or(Reply::Nothing, |row| open(Place::Film(row))),
            Hit::Films => open(Place::App(rp_app::system::VIDEOS)),
            Hit::Music(music_app::Target::Player(_)) => open(Place::App(rp_app::system::VIDEOS)),
            Hit::Picture(n) => {
                self.chosen = Some(n);
                self.s.fsel = Some(h);
                self.lib.picked = None;
                Reply::Redraw
            }
            Hit::MakeCover => match (self.chosen, self.lib.m.playing) {
                (Some(pic), Some(p)) if self.lib.picked.is_none_or(|k| k.2 != Find::Asking) => {
                    self.lib.picked = Some((pic, p.n, Find::Asking));
                    Reply::Redraw
                }
                _ => Reply::Nothing,
            },
            Hit::MakeWallpaper => match self.chosen {
                Some(n) => {
                    self.change = Some(Change::OwnWallpaper(u16::from(n)));
                    did::did(did::b(5));
                    did::did(did::w(7));
                    Reply::Redraw
                }
                None => Reply::Nothing,
            },
            Hit::Clock => open(Place::Clock),
            Hit::Event(_) => open(Place::App(0)),
            Hit::Task(_) => open(Place::App(2)),
            Hit::Status(1) => open(Place::App(rp_app::system::WIRELESS)),
            Hit::Status(2) | Hit::Ready(_) => open(Place::Bluetooth),
            // (the battery's power choices, the memory's and the card's
            // page, the screen's: all in Settings)
            Hit::Status(_) | Hit::Screen(_) => open(Place::App(5)),
            Hit::Dot(0) => Reply::Close,
            Hit::Dot(n) => {
                self.go(n - 1);
                Reply::Redraw
            }
            // the full-screen Music app's (R756)
            _ => self.view().app_act(h).unwrap_or(Reply::Nothing),
        }
    }

    /// The ring's page: its band (unless the Music app's opening draws
    /// its own), its scrolling content, the D-pad's ring, the dots.
    fn ring_page(&mut self, f: &mut Frame, cx: &Ctx) {
        let mut sum = Text::<64>::EMPTY;
        self.summary(cx, &mut sum);
        // (Music's is the deck and the albums whole, the title bar naming
        // it: K1, R813; so is Videos' its films)
        self.s.view = if matches!(self.page(), MUSIC | VIDEOS) {
            CARD_VIEW
        } else {
            kit::large_title(
                f,
                cx,
                kit::BAND_TOP,
                PAGES[usize::from(self.page())].as_bytes(),
                sum.get(),
                TINTS[usize::from(self.page())],
            );
            if self.page() == GAMES {
                self.games_view()
            } else {
                VIEW
            }
        };
        let view = self.s.view;
        self.s.spots.clear();
        self.card = 0;
        let outer = self.s.list.window(f, view);
        let top = i32::from(view.y) - self.s.list.offset();
        self.s.tall = self.draw_page(f, cx, top);
        match self.page() {
            GAMES => did::shown(did::w(3)),
            AGENDA => {
                did::shown(did::b(8));
                did::shown(did::w(15));
            }
            SYSTEM => {
                did::shown(did::b(9));
                did::shown(did::w(17));
            }
            MUSIC | VIDEOS if self.lib.files[usize::from(self.page() == VIDEOS)].n > 0 => {
                did::shown(did::b(6));
                if self.page() == MUSIC && self.lib.m.playing.is_some() {
                    did::shown(did::w(14));
                    did::shown(did::w(12));
                }
            }
            _ => {}
        }
        self.s.list.fit(self.s.tall, view.h);
        self.s.list.close(f, cx, view, outer);
        self.s.focus_ring(f);
        // (every game shown is a place of its own, not a card of the ring)
        if self.games_deep() {
            self.s.dots.clear();
        } else {
            self.draw_dots(f, cx);
        }
    }

    /// App `n`'s window before its own picture is there: its icon and name,
    /// and two panels of glass with nothing in them (finding 20).
    fn empty_window(&self, f: &mut Frame, cx: &Ctx, n: u8) {
        use rp_app::system as s;
        let top = rp_app::CONTENT.y;
        let icon = match n {
            0 => I_CALENDAR,
            1 => I_CONTACTS,
            2 => I_TASKS,
            3 => I_NOTES,
            4 => I_CALCULATOR,
            s::MUSIC => I_MEDIA,
            s::VIDEOS => I_PICTURES,
            s::LEGACYSYNC => I_LEGACYSYNC,
            // (Settings, and Wireless, opened from it)
            _ => I_SETTINGS,
        };
        let name = s::APPS[usize::from(n)].as_bytes();
        kit::panel(f, cx, rp_app::CONTENT);
        self.icon(f, cx, icon, name, 18, i32::from(top) + 15);
        f.text(81, top + 49, cx.fonts.title, TEXT, name);
        kit::panel(f, cx, Rect::new(21, top + 82, 438, 143));
        kit::panel(f, cx, Rect::new(21, top + 240, 438, 195));
    }

    // ---- input ----

    #[optimize(size)]
    fn hit_at(&self, x: u16, y: u16) -> Option<Hit> {
        if let Some(h) = self.s.dots.at(x, y) {
            return Some(h);
        }
        let (x, cy) = self.s.content(x, y)?;
        self.s.spots.at(x, cy).or_else(|| {
            // R1194 (2026-12-26, kit 21): only the sleeve and half the
            // record took a tap; the song's words, the glass and the meters
            // did nothing.
            //
            // Iterate: a card is made one key the usual way by laying a key
            // over all of it and cutting its other keys out of that, and a
            // tap a hair off Play then opens the app. Here the card is what
            // lies under its keys: asked last, after the key within the
            // slop ([`kit::TAP_SLOP`]). The D-pad's stop stays the sleeve.
            let on = cy < self.card && (MARGIN..MARGIN + WIDE).contains(&x);
            on.then(|| match self.s.spots.near(x, cy) {
                // (the needle has its own wide room, and jumps on a touch)
                None | Some(Hit::Music(music_app::Target::Seek)) => {
                    Hit::Music(music_app::Target::Full)
                }
                Some(h) => h,
            })
        })
    }

    fn key(&mut self, k: Key) -> Reply {
        match k {
            Key::SoftLeft => self.games_soft(false).unwrap_or_else(|| self.turn(-1)),
            Key::SoftRight => self.games_soft(true).unwrap_or_else(|| self.turn(1)),
            Key::Enter => self.s.fsel.map_or(Reply::Nothing, |h| self.act(h)),
            // the needle stepped on the page's deck too
            Key::Left | Key::Right
                if matches!(
                    self.s.fsel,
                    Some(
                        Hit::Music(music_app::Target::Seek) | Hit::Music(music_app::Target::Volume)
                    )
                ) && self.view().app_side_key(k == Key::Right, 0) =>
            {
                Reply::Redraw
            }
            Key::Up | Key::Down | Key::Left | Key::Right => {
                if self.s.step_focus(k) {
                    return Reply::Redraw;
                }
                if k == Key::Up && self.games_up() {
                    return Reply::Redraw;
                }
                match k {
                    // Past the last thing on a side: straight to the card
                    // beside, Today past either end (R730, 2026-12-11;
                    // the stylus's swipe still lifts the carousel).
                    // (every game shown: its own place, left by Back)
                    _ if self.games_deep() => Reply::Nothing,
                    // (the two cards turned as the ring's faces, finding 42)
                    Key::Left => Reply::Open(Place::Turn(self.beside(-1))),
                    Key::Right => Reply::Open(Place::Turn(self.beside(1))),
                    _ => Reply::Nothing,
                }
            }
            Key::App => Reply::Nothing,
        }
    }

    fn pen(&mut self, e: Event, cx: &Ctx) -> Reply {
        let ms = cx.ms;
        match e {
            Event::PenDown { x, y } => {
                self.stroke = Some(Stroke {
                    x,
                    y,
                    across: false,
                });
                self.s.down = self.hit_at(x, y);
                // the needle and the letters follow the pen (R756)
                match self.s.down {
                    Some(Hit::Music(music_app::Target::Seek)) if self.lib.m.playing.is_some() => {
                        self.lib.m.seeking = true;
                        self.lib.m.want = Some(Want::Seek(self.view().seek_part(x)));
                        return Reply::Redraw;
                    }
                    // the volume on a page that scrolls (System) follows
                    // the pen only once it goes sideways, so a drag up the
                    // page started on the slider still scrolls it (a tap
                    // sets it as the pen lifts)
                    _ => {}
                }
                let _ = self.s.list.event(e, self.s.view, ms);
                if self.games_hold() {
                    return Reply::Animate;
                }
                let scrub = self.lib.m.playing.is_some()
                    && matches!(
                        self.s.down,
                        Some(Hit::Music(music_app::Target::Player(0 | 2)))
                    );
                if scrub {
                    // the hold timed by the ticks (R763)
                    self.lib.m.held_at = Some(ms);
                    return Reply::Animate;
                }
                Reply::Redraw
            }
            Event::PenMove { x, y } => {
                if self.lib.m.seeking {
                    self.lib.m.want = Some(Want::Seek(self.view().seek_part(x)));
                    return Reply::Redraw;
                }
                if self.lib.m.voluming {
                    self.view().set_volume(volume_at(x));
                    return Reply::Redraw;
                }
                if self.s.down == Some(Hit::Music(music_app::Target::Volume))
                    && let Some(s) = self.stroke
                {
                    let (dx, dy) = (x.abs_diff(s.x), y.abs_diff(s.y));
                    if dx > rp_app::scroll::DRAG_PX && dx > dy {
                        self.lib.m.voluming = true;
                        self.view().set_volume(volume_at(x));
                        return Reply::Redraw;
                    }
                }
                if let Some(s) = self.stroke.as_mut()
                    && !s.across
                    && x.abs_diff(s.x) > rp_app::scroll::DRAG_PX
                    && x.abs_diff(s.x) > y.abs_diff(s.y)
                {
                    s.across = true;
                    self.s.down = None;
                }
                if self.stroke.is_some_and(|s| s.across) {
                    return Reply::Nothing;
                }
                match self.s.list.event(e, self.s.view, ms) {
                    Answer::Moved => {
                        self.s.down = None;
                        Reply::Animate
                    }
                    _ => Reply::Nothing,
                }
            }
            Event::PenUp { x, y } => {
                if core::mem::take(&mut self.lib.m.voluming) {
                    self.stroke = None;
                    self.s.down = None;
                    self.view().set_volume(volume_at(x));
                    return Reply::Redraw;
                }
                if core::mem::take(&mut self.lib.m.seeking) {
                    self.stroke = None;
                    self.s.down = None;
                    self.lib.m.want = Some(Want::Seek(self.view().seek_part(x)));
                    return Reply::Redraw;
                }
                self.lib.m.held_at = None;
                if self.lib.m.scrub.take().is_some() {
                    // the scrub ends where it is: no Back or Next
                    self.stroke = None;
                    self.s.down = None;
                    self.lib.m.asked_player = false;
                    return Reply::Redraw;
                }
                let s = self.stroke.take();
                let a = self.s.list.event(e, self.s.view, ms);
                let down = self.s.down.take();
                // a tap on the slider (a page's: it waited for the pen)
                if down == Some(Hit::Music(music_app::Target::Volume)) && a != Answer::Moved {
                    self.s.fsel = Some(Hit::Music(music_app::Target::Volume));
                    self.view().set_volume(volume_at(x));
                    return Reply::Redraw;
                }
                if let Some(s) = s
                    && s.across
                {
                    if x.abs_diff(s.x) >= SWIPE && !self.games_deep() {
                        // A swipe left: the carousel, the page on the
                        // right in the glow (R701).
                        return self.ring(if x < s.x { 1 } else { -1 });
                    }
                    return Reply::Redraw;
                }
                match a {
                    Answer::Moved => Reply::Animate,
                    _ => match (down, self.hit_at(x, y)) {
                        // Acts where the touch went down and came up.
                        (Some(d), Some(u)) if d == u => self.act(d),
                        _ => Reply::Redraw,
                    },
                }
            }
            Event::Tick => {
                // Back or Next held: the needle scrubs (R763)
                if let Some((ahead, last, steps)) = self.lib.m.scrub {
                    if ms.wrapping_sub(last) >= music_app::SCRUB_MS {
                        self.lib.m.scrub = Some((ahead, ms, steps.saturating_add(1)));
                        self.view().scrub_step(ahead, steps);
                    }
                    return Reply::Animate;
                }
                if let Some(t) = self.lib.m.held_at
                    && matches!(
                        self.s.down,
                        Some(Hit::Music(music_app::Target::Player(0 | 2)))
                    )
                {
                    if ms.wrapping_sub(t) >= music_app::HOLD_MS {
                        self.lib.m.held_at = None;
                        let ahead = self.s.down == Some(Hit::Music(music_app::Target::Player(2)));
                        self.s.down = None;
                        self.lib.m.scrub = Some((ahead, ms, 1));
                        self.view().scrub_step(ahead, 0);
                    }
                    return Reply::Animate;
                }
                self.lib.m.held_at = None;
                match self.s.list.event(e, self.s.view, ms) {
                    Answer::Moved => Reply::Animate,
                    _ => Reply::Nothing,
                }
            }
            _ => Reply::Nothing,
        }
    }

    // ---- drawing ----

    /// Icon `i` with its top left at x, y (content), or its initial on a
    /// plain key while the card's icons aren't in (a missing part draws
    /// plainly, never vanishes).
    fn icon(&self, f: &mut Frame, cx: &Ctx, i: u8, name: &[u8], x: u16, y: i32) {
        icon_in(&self.lib.icons, f, cx, i, name, x, y);
    }

    pub(crate) fn view(&mut self) -> music_app::View<'_, Hit> {
        music_app::View {
            m: &mut self.lib.m,
            s: &mut self.s,
            files: &mut self.lib.files,
            air: self.air,
            icons: &self.lib.icons,
            cloud: None,
        }
    }

    /// What System's dials are to show now.
    fn dials_want(&mut self, cx: &Ctx) {
        let (on, all) = (self.page() == SYSTEM, PAGES.len() as u8);
        // (a page beside it on the ring: they are there before it is)
        let away = (self.page() + all - SYSTEM) % all;
        let near = away <= 1 || away + 1 == all;
        let of = |memory| self.space.and_then(|s| s.share(memory)).unwrap_or(0);
        let shares = [self.sys.charge.map_or(0, |c| c.0), of(true), of(false)];
        let [b, m, s] = shares.map(|v| near.then_some(u16::from(v)));
        self.dials
            .want(cx, [None, b, m, s, None], [false, on, on, on, false]);
    }

    fn draw_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        match self.page() {
            GAMES => self.games(f, cx, top),
            APPLICATIONS => self.applications(f, cx, top),
            MUSIC => self.media(f, cx, top),
            VIDEOS => self.films(f, cx, top),
            PICTURES => self.pictures(f, cx, top),
            AGENDA => self.agenda(f, cx, top),
            _ => self.system_page(f, cx),
        }
    }
}

impl Pages {
    /// The page's summary under its name.
    fn summary(&self, cx: &Ctx, out: &mut Text<64>) {
        let mut b = [0u8; 64];
        let mut n = 0;
        let mut put = |s: &[u8]| {
            for &c in s {
                if n < b.len() {
                    b[n] = c;
                    n += 1;
                }
            }
        };
        let mut d = [0u8; 4];
        match self.page() {
            GAMES => put(self.shelf.line(cx.now.day).get()),
            APPLICATIONS => {
                put(num(PROGRAMS.len(), &mut d));
                put(b" programs");
            }
            // (Videos', as Music's, is its card)
            VIDEOS => {}
            MUSIC | PICTURES => {
                let f = &self.lib.files[usize::from(self.page() == PICTURES)];
                match f.got {
                    Got::Yes => {
                        put(num(usize::from(f.n), &mut d));
                        put(b" on the card");
                    }
                    Got::Failed => put(b"The card can't be read"),
                    _ => put(b"Reading the card"),
                }
            }
            AGENDA => {
                let dt = rp_pim::date::date_of(cx.now.day);
                put(WEEKDAYS[usize::from(rp_pim::date::weekday(cx.now.day))]);
                put(b", ");
                put(MONTHS[usize::from(dt.month.clamp(1, 12)) - 1]);
                put(b" ");
                put(num(usize::from(dt.day), &mut d));
            }
            // how it is now: "82%, on Home, 2 devices connected"
            _ => {
                let mut first = true;
                let mut part = |s: &[&[u8]]| {
                    if !core::mem::take(&mut first) {
                        put(b", ");
                    }
                    s.iter().for_each(|s| put(s));
                };
                if let Some((v, _)) = self.sys.charge {
                    part(&[num(usize::from(v), &mut d), b"%"]);
                }
                if let Some((n, l)) = &self.air.net {
                    part(&[b"on ", &n[..usize::from(*l)]]);
                }
                let mut c = [0u8; 16];
                if self.air.count() > 0 {
                    let k = devices(self.air.count(), &mut c);
                    part(&[&c[..k], b" connected"]);
                }
            }
        }
        *out = Text::of(&b[..n]);
    }

    /// A section's name in content row `y` (on screen at `top + y`).
    fn section(f: &mut Frame, cx: &Ctx, top: i32, y: u16, s: &[u8]) {
        if let Ok(sy) = u16::try_from(top + i32::from(y)) {
            kit::section_on_wall(f, cx, sy, s, DIM);
        }
    }

    /// A: the favourites, then every program, four across.
    fn applications(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let cw = WIDE / 4;
        // R809: rows of 84, so the 16 programs fit with nothing to scroll
        // (three rows of 100 ran 52 px off the page; the user: everything
        // fits its page)
        let (pitch, pad) = (84, 4);
        let (fav, all) = (92, 124);
        let tile = |k: usize, y0: u16| {
            let (col, row) = ((k % 4) as u16, (k / 4) as u16);
            Rect::new(
                MARGIN + col * cw + 4,
                y0 + row * pitch + pad,
                cw - 8,
                pitch - 8,
            )
        };
        let draw = |this: &mut Self, f: &mut Frame, k: usize, r: Rect| {
            let (icon, name, _) = PROGRAMS[k];
            let h = Hit::Program(k as u8);
            this.s.spot_at(r, h);
            if let Some(s) = this.s.screen(r)
                && (this.s.fsel == Some(h) || this.s.down == Some(h))
            {
                kit::key(f, cx, s, this.s.state(h));
            }
            this.icon(
                f,
                cx,
                icon,
                name,
                r.x + (r.w - ICON) / 2,
                top + i32::from(r.y) + 4,
            );
            let w = cx.fonts.label.width(name).min(r.w);
            text(
                f,
                top,
                r.x + (r.w - w) / 2,
                r.y + 69,
                cx.fonts.label,
                TEXT,
                name,
            );
        };
        Self::section(f, cx, top, 0, b"FAVORITES");
        self.s.panel(f, cx, Rect::new(MARGIN, 24, WIDE, fav));
        for k in 0..FAVOURITES {
            draw(self, f, k, tile(k, 24));
        }
        Self::section(f, cx, top, all, b"ALL PROGRAMS");
        let rest = PROGRAMS.len() - FAVOURITES;
        let rows = rest.div_ceil(4) as u16;
        self.s.panel(
            f,
            cx,
            Rect::new(MARGIN, all + 24, WIDE, rows * pitch + 2 * pad),
        );
        for k in 0..rest {
            draw(self, f, FAVOURITES + k, tile(k, all + 24));
        }
        all + 24 + rows * pitch + 8
    }

    fn media(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let playing = self.lib.m.playing;
        let said = playing.and_then(|p| Some(self.lib.m.song).filter(|s| s.n == Some(p.n)));
        // The black-glass deck the user picked (R708), whatever pictures
        // there are: R1014 (2026-12-23 photo: a station playing, the card
        // said the card's first song, "Ready: tap Play"): a station is on the
        // deck as Music's Now page shows it
        if let Some(s) = self.lib.m.station.filter(|_| playing.is_none()) {
            self.view().station_on_deck(f, cx, top, s);
        } else {
            self.view().deck(f, cx, top, playing, said);
        }
        // (all of the card opens Music, R1194)
        self.card = DECK;
        self.view().lately_card(f, cx, DECK + CARD_GAP)
    }

    /// PLAYS TO (R682, the fuller cards) under a card ending at `y`: where
    /// the sound goes, read live from the radios (a connected headset, its
    /// name, else the speaker); the row opens Bluetooth. Where its glass
    /// ends.
    #[inline(never)]
    #[optimize(size)]
    fn plays_to(&mut self, f: &mut Frame, cx: &Ctx, top: i32, y: u16) -> u16 {
        Self::section(f, cx, top, y + 12, b"PLAYS TO");
        let to = Rect::new(MARGIN, y + 36, WIDE, kit::ROW + 8);
        self.s.panel(f, cx, to);
        let air = self.air;
        let headset = air.connected(radio::Kind::Headset);
        let row = Rect::new(MARGIN, to.y + 4, WIDE, kit::ROW);
        let h = Hit::Ready(1);
        self.s.spot_at(row, h);
        if let Some(sr) = self.s.screen(row).filter(|sr| sr.h == row.h) {
            if self.s.fsel == Some(h) {
                kit::key(f, cx, sr, KeyState::On);
            }
            kit::row_words(
                f,
                cx,
                sr,
                12,
                b"Sound",
                headset.unwrap_or(b"The X51v's speaker"),
                if headset.is_some() {
                    b"HEADSET"
                } else {
                    b"SPEAKER"
                },
                DIM,
            );
        }
        to.bottom()
    }

    /// P: the card's pictures four across; one chosen becomes the
    /// wallpaper.
    fn pictures(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        // Its count and state, not the list (R761: as `deck`'s).
        let (got, files_n) = (self.lib.files[1].got, self.lib.files[1].n);
        let can = self.chosen.is_some();
        let key = Rect::new(MARGIN, 0, WIDE, 44);
        self.s.spot_at(key, Hit::MakeWallpaper);
        if let Some(s) = self.s.screen(key) {
            kit::key(
                f,
                cx,
                s,
                if can {
                    self.s.state(Hit::MakeWallpaper)
                } else {
                    KeyState::Rest
                },
            );
            if s.h == key.h {
                kit::centred(
                    f,
                    s,
                    s.y + 28,
                    cx.fonts.label,
                    if can { TEXT } else { DIM },
                    if can {
                        b"MAKE IT THE WALLPAPER"
                    } else {
                        b"CHOOSE A PICTURE FOR THE WALLPAPER"
                    },
                );
            }
        }
        let mut d = [0u8; 4];
        let mut head = [0u8; 24];
        let n = join(
            &mut head,
            &[b"ON THE CARD  ", num(usize::from(files_n), &mut d)],
        );
        // R749: with a song playing, the chosen picture can be its album's
        // cover (copied on the card, kept as an online find is)
        let mut y = 56;
        if can && let Some(p) = self.lib.m.playing {
            let key = Rect::new(MARGIN, 52, WIDE, 44);
            let said: &[u8] = match self.lib.picked {
                Some((_, n, Find::Asking)) if n == p.n => b"KEEPING IT AS THE COVER",
                Some((_, n, Find::Idle)) if n == p.n => b"KEPT AS THE ALBUM COVER",
                Some((_, n, Find::NotKept)) if n == p.n => b"THE CARD DID NOT KEEP IT",
                _ => b"MAKE IT THE SONG'S ALBUM COVER",
            };
            self.s.spot_at(key, Hit::MakeCover);
            if let Some(s) = self.s.screen(key) {
                kit::key(f, cx, s, self.s.state(Hit::MakeCover));
                if s.h == key.h {
                    kit::centred(f, s, s.y + 28, cx.fonts.label, TEXT, said);
                }
            }
            y = 108;
        }
        Self::section(f, cx, top, y, &head[..n]);
        let y0 = y + 24;
        if got != Got::Yes || files_n == 0 {
            let r = Rect::new(MARGIN, y0, WIDE, 76);
            self.s.panel(f, cx, r);
            let (a, b): (&[u8], &[u8]) = match got {
                Got::Yes => (
                    b"No pictures on the card",
                    b"JPEG files in its root or RetroPane folder",
                ),
                Got::Failed => (b"The card can't be read", b"Is a card in?"),
                _ => (b"Reading the card...", b""),
            };
            text(f, top, r.x + 16, r.y + 32, cx.fonts.ui, TEXT, a);
            text(f, top, r.x + 16, r.y + 58, cx.fonts.label, DIM, b);
            return r.bottom() + 8;
        }
        for i in 0..files_n {
            let (col, row) = (u16::from(i) % 4, u16::from(i) / 4);
            let r = Rect::new(MARGIN + col * (CELL + 8), y0 + row * (CELL + 8), CELL, CELL);
            let h = Hit::Picture(i);
            self.s.spot_at(r, h);
            let Some(s) = self.s.screen(r) else { continue };
            let st = if self.chosen == Some(i) || self.s.fsel == Some(h) {
                KeyState::On
            } else {
                self.s.state(h)
            };
            kit::key(f, cx, s, st);
            let (px, py) = (
                r.x + (CELL - THUMB) / 2,
                top + i32::from(r.y + (CELL - THUMB) / 2),
            );
            match self.lib.thumbs.get(usize::from(i)) {
                Some(Thumb::Made(pic)) => {
                    if let Ok(py) = i16::try_from(py) {
                        f.push(Cmd::Pic16 {
                            x: px,
                            y: py,
                            pic: *pic,
                        });
                    }
                }
                _ => {
                    // Not cut yet (or past the first 16): its name.
                    fitted(
                        f,
                        top,
                        r.x + 8,
                        r.y + CELL / 2 + 6,
                        cx.fonts.label,
                        DIM,
                        self.lib.files[1]
                            .names
                            .get(usize::from(i))
                            .copied()
                            .unwrap_or(FileName::EMPTY)
                            .get(),
                        CELL - 16,
                    );
                }
            }
        }
        y0 + u16::from(files_n).div_ceil(4) * (CELL + 8) + 8
    }

    /// Y: the clock, today's events, the tasks due, from the one store.
    fn agenda(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let clock_r = Rect::new(MARGIN, 0, WIDE, 104);
        self.s.spot_at(clock_r, Hit::Clock);
        // The clock's card is the page's glass, as the cards under it are
        // (R509): pressed glass under the pen, not a key's gloss.
        // Drawn cut where the page has scrolled it under the top (R540).
        let y = i32::from(VIEW.y) + i32::from(clock_r.y) - self.s.list.offset();
        let (x, w, h) = (clock_r.x, clock_r.w, clock_r.h);
        let _ = if self.s.state(Hit::Clock) == kit::KeyState::Rest {
            kit::panel_at(f, cx, x, y, w, h)
        } else {
            kit::pressed_at(f, cx, x, y, w, h)
        };
        let t = clock::time(cx.now.minute, cx.clock12);
        let (digits, ampm) = split_time(t.get());
        let (x0, base) = (clock_r.x + 20, 62u16);
        let mut x = x0;
        for part in digits.split(|&c| c == b':') {
            if x > x0 {
                // The number font has digits only: the colon two dots.
                for dy in [26u16, 10] {
                    if let Some(s) = self.s.screen(Rect::new(x + 2, base - dy, 5, 5)) {
                        f.push(Cmd::Tint { r: s, color: TEXT });
                    }
                }
                x += 12;
            }
            text(f, top, x, base, cx.fonts.num, TEXT, part);
            x += cx.fonts.num.width(part) + 2;
        }
        text(f, top, x + 8, base, cx.fonts.title, TEXT, ampm);
        // Today's occurrences and the tasks due, sorted by time.
        let mut ev: [(u16, Text<40>); 8] = [(0, Text::EMPTY); 8];
        let mut tasks: [(bool, Text<40>); 6] = [(false, Text::EMPTY); 6];
        let (mut ne, mut nt, mut more_e, mut more_t) = (0usize, 0usize, 0usize, 0usize);
        let ready = cx.pim.and_then(|c| c.try_borrow().ok()).is_some_and(|g| {
            let Some(s) = g.as_ref().filter(|s| s.loaded()) else {
                return false;
            };
            rp_pim::agenda::each(s, cx.now.day, cx.now.minute, cx.utc_offset, |o| {
                if o.off != 0 {
                    return;
                }
                let key = o.at.map_or(0, |a| a + 1);
                if ne < ev.len() {
                    ev[ne] = (key, Text::of(o.title));
                    ne += 1;
                } else {
                    more_e += 1;
                }
            });
            rp_pim::agenda::due(s, cx.now.day, |_, title, late| {
                if nt < tasks.len() {
                    tasks[nt] = (late, Text::of(title));
                    nt += 1;
                } else {
                    more_t += 1;
                }
            });
            true
        });
        ev[..ne].sort_unstable_by_key(|e| e.0);
        // The next one still to come, under the clock.
        let next = ev[..ne].iter().find(|e| e.0 > cx.now.minute).copied();
        let mut line = [0u8; 64];
        let n = match (ready, next) {
            (false, _) => join(&mut line, &[b"Calendar loading"]),
            (true, Some(e)) => {
                let at = clock::time(e.0.saturating_sub(1), cx.clock12);
                join(&mut line, &[b"Next: ", e.1.get(), b" at ", at.get()])
            }
            (true, None) => join(&mut line, &[b"Nothing more today"]),
        };
        fitted(
            f,
            top,
            clock_r.x + 20,
            90,
            cx.fonts.ui,
            DIM,
            &line[..n],
            WIDE - 40,
        );
        let mut d = [0u8; 4];
        let mut head = [0u8; 24];
        let k = join(&mut head, &[b"TODAY  ", num(ne + more_e, &mut d)]);
        Self::section(f, cx, top, 116, &head[..k]);
        let mut y = 140u16;
        y = self.rows(f, cx, top, y, ne, b"Nothing on today", |i| {
            let (key, title) = ev[i];
            let when = if key == 0 {
                Text::of(b"All day")
            } else {
                let t = clock::time(key - 1, cx.clock12);
                Text::<40>::of(t.get())
            };
            (Hit::Event(i as u8), when, title, false)
        });
        let k = join(&mut head, &[b"TASKS DUE  ", num(nt + more_t, &mut d)]);
        Self::section(f, cx, top, y + 4, &head[..k]);
        y += 28;
        self.rows(f, cx, top, y, nt, b"Nothing due", |i| {
            let (late, title) = tasks[i];
            (
                Hit::Task(i as u8),
                Text::of(if late { b"Late" } else { b"Today" }),
                title,
                late,
            )
        })
    }

    /// A grouped card of `n` rows from content row `y` (or one row saying
    /// `none`): each row's target, its lead word, its title, whether it is
    /// late. Returns the row under it.
    #[allow(clippy::too_many_arguments)]
    fn rows(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        top: i32,
        y: u16,
        n: usize,
        none: &[u8],
        row: impl Fn(usize) -> (Hit, Text<40>, Text<40>, bool),
    ) -> u16 {
        let shown = n.max(1) as u16;
        let g = Rect::new(MARGIN, y, WIDE, shown * kit::ROW + 8);
        self.s.panel(f, cx, g);
        if n == 0 {
            text(f, top, g.x + 16, g.y + 34, cx.fonts.ui, DIM, none);
            return g.bottom() + 8;
        }
        for i in 0..n {
            let (h, lead, title, late) = row(i);
            let r = Rect::new(g.x, g.y + 4 + i as u16 * kit::ROW, g.w, kit::ROW);
            self.s.spot_at(r, h);
            // The row's highlight inset in its card, its corners clear of
            // the card's (R705; on the glass, so a press or the D-pad on
            // the first or last row keeps the 3D scroll, R702).
            if let Some(s) = self
                .s
                .screen(Rect::new(r.x + 6, r.y + 2, r.w - 12, r.h - 4))
                && (self.s.fsel == Some(h) || self.s.down == Some(h))
            {
                kit::key(f, cx, s, self.s.state(h));
            }
            if let Some(s) = self
                .s
                .screen(Rect::new(g.x + 10, r.y + 12, 4, kit::ROW - 24))
            {
                kit::colour_bar(
                    f,
                    s,
                    if late {
                        kit::LATE
                    } else {
                        TINTS[usize::from(AGENDA)]
                    },
                );
            }
            text(
                f,
                top,
                g.x + 24,
                r.y + 33,
                cx.fonts.ui,
                if late { kit::LATE } else { DIM },
                lead.get(),
            );
            fitted(
                f,
                top,
                g.x + 120,
                r.y + 33,
                cx.fonts.ui,
                TEXT,
                title.get(),
                g.w - 136,
            );
        }
        g.bottom() + 8
    }

    /// S: the pick for R682 (System A, three instruments): the battery,
    /// the memory and the SD card as dials, Wi-Fi and Bluetooth as they
    /// are now, the volume, and what the screen is set to. Nothing but the
    /// volume is set here: a key opens where it changes (One Settings,
    /// R586).
    fn system_page(&mut self, f: &mut Frame, cx: &Ctx) -> u16 {
        let (ui, label) = (cx.fonts.ui, cx.fonts.label);
        let card = Rect::new(MARGIN, INSTRUMENTS, WIDE, 186);
        self.s.panel(f, cx, card);
        let charge = self.sys.charge;
        let battery: &[u8] = match charge {
            None => b"Not read",
            Some((100.., true)) => b"Full",
            Some((_, true)) => b"Charging",
            Some((_, false)) => b"On battery",
        };
        let space = self.space;
        for (k, name) in [&b""[..], b"MEMORY", b"SD CARD"].into_iter().enumerate() {
            let n = k as u16;
            let r = Rect::new(card.x + 2 + n * 148, card.y, 148, card.h);
            self.s.spot_at(r, Hit::Status([0, 3, 4][k]));
            let Some(s) = self.s.screen(r).filter(|s| s.h == r.h) else {
                continue;
            };
            let (share, foot) = if k == 0 {
                (charge.map(|c| c.0), Text::<20>::of(battery))
            } else {
                let memory = k == 1;
                (
                    space.and_then(|s| s.share(memory)),
                    Space::foot(space.as_ref(), memory),
                )
            };
            // (the figure in one place whether the dial is up yet or not:
            // it comes up behind it, and nothing jumps)
            self.dials.draw(f, cx, k + 1, s, 10);
            let mid = s.y + 10 + GAUGE / 2;
            let mut b = [0u8; 4];
            let mut d = [0u8; 4];
            let figure: &[u8] = match share {
                Some(v) => {
                    let n = join(&mut b, &[num(usize::from(v.min(100)), &mut d), b"%"]);
                    &b[..n]
                }
                None => b"-",
            };
            kit::centred(f, s, mid + 11, cx.fonts.title, TEXT, figure);
            kit::centred(f, s, mid + 46, label, TEXT, name);
            kit::centred(f, s, s.y + 172, ui, TEXT, foot.get());
        }
        let air = self.air;
        let mut b = [0u8; 32];
        let wifi: &[u8] = match &air.net {
            _ if !air.wifi => b"OFF",
            Some((n, l)) => upper(&n[..usize::from(*l)], &mut b),
            None => b"ON",
        };
        let (mut c, mut e) = ([0u8; 16], [0u8; 16]);
        let bt: &[u8] = match air.count() {
            _ if !air.bt => b"OFF",
            0 => b"ON",
            n => {
                let k = devices(n, &mut c);
                upper(&c[..k], &mut e)
            }
        };
        self.s_key(
            f,
            cx,
            Rect::new(MARGIN, RADIOS, 220, 66),
            Hit::Status(1),
            b"Wi-Fi",
            wifi,
            wifi != b"OFF",
        );
        self.s_key(
            f,
            cx,
            Rect::new(MARGIN + 228, RADIOS, 220, 66),
            Hit::Status(2),
            b"Bluetooth",
            bt,
            bt != b"OFF",
        );
        self.volume(f, cx);
        let mut d = [0u8; 4];
        let level = num(usize::from(self.sys.light_level.min(100)), &mut d);
        let mut l = [0u8; 5];
        let n = join(&mut l, &[level, b"%"]);
        let mut contrast = *b"1.75";
        let st = 100 + 25 * u16::from(self.sys.contrast.min(rp_app::system::CONTRAST_MAX));
        contrast[0] = b'0' + (st / 100) as u8;
        contrast[2] = b'0' + (st / 10 % 10) as u8;
        contrast[3] = b'0' + (st % 10) as u8;
        let look: &[u8] = match self.sys.light {
            rp_app::system::Light::Auto => b"AUTO",
            rp_app::system::Light::Light => b"LIGHT",
            rp_app::system::Light::Dark => b"DARK",
        };
        let cv: &[u8] = if self.sys.original {
            b"ORIGINAL"
        } else {
            &contrast
        };
        let screen: [(&[u8], &[u8]); 3] =
            [(b"Brightness", &l[..n]), (b"Contrast", cv), (b"Look", look)];
        for (k, (name, value)) in (0u8..).zip(screen) {
            let r = Rect::new(MARGIN + u16::from(k) * 152, SCREEN, 144, 64);
            self.s_key(f, cx, r, Hit::Screen(k), name, value, false);
        }
        SCREEN + 64
    }

    /// One of System's glass keys: its name, and under it how it is now, in
    /// the color of what is on (`lit`) or plain.
    #[allow(clippy::too_many_arguments)]
    fn s_key(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        r: Rect,
        h: Hit,
        name: &[u8],
        state: &[u8],
        lit: bool,
    ) {
        self.s.spot_at(r, h);
        let Some(s) = self.s.screen(r).filter(|s| s.h == r.h) else {
            return;
        };
        kit::key(f, cx, s, self.s.state(h));
        kit::centred(f, s, s.y + 30, cx.fonts.ui, TEXT, name);
        let c = match lit {
            false => DIM,
            // (the light look's own blue for a small word, dark enough to
            // read on its glass over any picture: a bright one didn't)
            true if cx.look.light => kit::FOCUS,
            true => kit::keep(0xFF78_C7EF),
        };
        let w = cx.fonts.label.width(state).min(s.w - 16);
        kit::fitted(
            f,
            s.x + (s.w - w) / 2,
            s.y + 51,
            cx.fonts.label,
            c,
            state,
            s.w - 16,
        );
    }

    /// The one volume (R764, the speaker's and a headset's), its glass one
    /// target: a tap sets it where the pen is, a drag across follows it.
    fn volume(&mut self, f: &mut Frame, cx: &Ctx) {
        let r = Rect::new(MARGIN, VOLUME, WIDE, 58);
        self.s.panel(f, cx, r);
        self.s.spot_at(r, Hit::Music(music_app::Target::Volume));
        let Some(s) = self.s.screen(r).filter(|s| s.h == r.h) else {
            return;
        };
        kit::text(f, s.x + 16, s.y + 28, cx.fonts.ui, TEXT, b"Volume");
        let mut b = [0u8; 4];
        let mut d = [0u8; 4];
        let said: &[u8] = match self.lib.m.volume {
            None => b"Reading",
            Some(0) => b"Muted",
            Some(v) => {
                let n = join(&mut b, &[num(usize::from(v.min(100)), &mut d), b"%"]);
                &b[..n]
            }
        };
        kit::right(f, GROOVE.x + GROOVE.w, s.y + 28, cx.fonts.ui, DIM, said);
        if let Some(v) = self.lib.m.volume {
            let t = Rect::new(GROOVE.x, s.y + 42, GROOVE.w, GROOVE.h);
            kit::slider(f, cx, t, v);
        }
    }

    /// The page dots: Today first, this page lit.
    fn draw_dots(&mut self, f: &mut Frame, cx: &Ctx) {
        self.s.dots.clear();
        let n = PAGES.len() as u16 + 1;
        let each = 40;
        let x0 = (W - n * each) / 2;
        for (k, card) in (0..n).zip(self.sys.ring.cards()) {
            let r = Rect::new(x0 + k * each, DOTS.y, each, DOTS.h);
            self.s.dots.add(r, Hit::Dot(card));
            let on = card == self.page() + 1;
            let side = if on { 12 } else { 8 };
            let d = Rect::new(r.x + (each - side) / 2, r.y + (r.h - side) / 2, side, side);
            f.push(Cmd::Tint {
                r: d,
                color: if on {
                    TINTS[usize::from(self.page())]
                } else {
                    kit::alpha(TEXT, if cx.look.light { 0x90 } else { 0x60 })
                },
            });
        }
    }

    // ---- the card ----
}

const WEEKDAYS: [&[u8]; 7] = [
    b"Monday",
    b"Tuesday",
    b"Wednesday",
    b"Thursday",
    b"Friday",
    b"Saturday",
    b"Sunday",
];
const MONTHS: [&[u8]; 12] = [
    b"January",
    b"February",
    b"March",
    b"April",
    b"May",
    b"June",
    b"July",
    b"August",
    b"September",
    b"October",
    b"November",
    b"December",
];

/// "9:41 AM" as its digits and its "AM" ("15:05": all digits).
fn split_time(t: &[u8]) -> (&[u8], &[u8]) {
    match t.iter().position(|&c| c == b' ') {
        Some(k) => (&t[..k], &t[k + 1..]),
        None => (t, &[]),
    }
}

impl Program for Pages {
    /// Kept warm (R779 M5b): a page of the ring opened turns to it (the
    /// carousel's opening, the busiest of all); a plain opening carries on
    /// where it was.
    fn reopen(&mut self, intent: u8) -> bool {
        // (a film may have been watched meanwhile, a game played)
        self.reel.come();
        self.shelf.come();
        self.empty = Self::empty_of(intent);
        match intent {
            0 => {}
            i if i >= rp_app::INTENT_PAGE => {
                if usize::from(i - rp_app::INTENT_PAGE) >= PAGES.len() && self.empty.is_none() {
                    return false;
                }
                self.go(Self::first_page(i));
            }
            _ => return false,
        }
        self.lib.m.lately_read = false;
        // R1143 (2026-12-25, kit 19: out of the Music app with a station
        // playing, the card said): the player may have been started in
        // another program, and the clock asks after only what is already
        // known to play. The page the same as before asks too (`go` asks
        // for another's alone).
        self.lib.m.asked_player = false;
        true
    }

    fn title(&self) -> &'static str {
        PAGES[usize::from(self.page())]
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        if self.page() == GAMES && self.shelf.says() {
            return ("Back", "OK");
        }
        if self.games_deep() {
            let menu =
                matches!(self.s.fsel, Some(Hit::Game(_))) && self.shelf.scene == games::Scene::All;
            return ("Back", if menu { "Menu" } else { "Find" });
        }
        let name = |card: u8| match card {
            0 => "Today",
            c => PAGES[usize::from(c) - 1],
        };
        (name(self.beside(-1)), name(self.beside(1)))
    }

    fn accent(&self) -> Option<Argb> {
        Some(TINTS[usize::from(self.page())])
    }

    /// The ring's pages are the home's cards, not full-screen apps: the
    /// wallpaper behind their glass, as Today's (2026-12-08; spb-pages.md
    /// R2/R3 drew them over the wallpaper). The Music app is its own
    /// program ([`MusicApp`]).
    fn over_wallpaper(&self) -> bool {
        // (an app has its own window)
        self.empty.is_none()
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.ms = cx.ms;
        if let Some(n) = self.empty {
            self.empty_window(f, cx, n);
            return;
        }
        let mut v = self.view();
        v.keep_resume(cx);
        v.keep_lately(cx);
        self.space_due(cx);
        self.dials_want(cx);
        self.ring_page(f, cx);
        self.games_kept(cx);
        self.games_menu_draw(f, cx);
        self.games_motion(f, cx.ms);
    }

    fn keyboard(&self) -> Option<rp_app::Field> {
        self.games_field()
    }

    fn film_at(&self) -> Option<u16> {
        self.film_lies(self.ms)
    }

    fn quick(&self) -> bool {
        self.s.list.moving()
            || self.lib.quick()
            || self.page() == VIDEOS && self.reel.moves()
            || self.dials.due()
            || self.shelf.quick()
    }

    #[optimize(size)]
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let _by = did::by(&e);
        self.view().keep_stations(cx);
        self.ms = cx.ms;
        self.reel.stands(self.s.list.offset(), cx.ms);
        if let Some(r) = self.games_says(e) {
            return r;
        }
        if let Some(r) = self.games_menu(e, cx) {
            return r;
        }
        match e {
            Event::Key(k) => self.key(k),
            Event::Char(_) | Event::Delete | Event::Done => self.games_typed(e),
            // a picture growing into its place goes on by the clock; a
            // touch meanwhile is for where it lands
            Event::Tick if self.shelf.moves() => {
                self.shelf.tick(cx.ms);
                Reply::Animate
            }
            Event::PenDown { .. } | Event::PenMove { .. } | Event::PenUp { .. } | Event::Tick => {
                if matches!(e, Event::Tick) {
                    // a song may have ended since: asked again, once a
                    // second
                    self.lib.ticked(cx.ms);
                    self.lib.heal(cx);
                    self.reel.heal(cx);
                    self.shelf.heal(cx);
                }
                let (glows, busy) = if matches!(e, Event::Tick) && self.page() == VIDEOS {
                    self.reel.tick(cx.ms, cx.moves(rp_app::system::Cause::Hand))
                } else {
                    (false, false)
                };
                let r = self.pen(e, cx);
                // (a dial's piece only with nothing held or moving: a
                // swipe loses no frame to one)
                let dial =
                    if matches!(e, Event::Tick) && self.stroke.is_none() && !self.s.list.moving() {
                        self.space_due(cx);
                        // (a step may come before the redraw)
                        self.dials_want(cx);
                        let still = !self.sys.motion.moves(rp_app::system::Cause::Hand);
                        self.dials.step(cx, still)
                    } else {
                        dials::Step::Rest
                    };
                // (what plays on the card's deck keeps it asking, as the
                // Music app: R1059)
                let sounding =
                    self.page() == MUSIC && self.lib.m.deck_playing().is_some_and(|p| !p.held);
                let waits = self.lib.waits()
                    || sounding
                    || busy
                    || self.spacing
                    || self.dials.due()
                    || self.shelf.waits()
                    || self.shelf.quick();
                // R883: waiting with nothing moving draws nothing (as Music)
                let moves = self.lib.deck_moves(cx.ms, cx.levels)
                    || glows
                    || dial == dials::Step::Changed
                    || self.shelf.glides(cx.ms);
                Reply::moving(matches!(e, Event::Tick), r, moves, waits)
            }
            _ => Reply::Nothing,
        }
    }

    fn change(&mut self) -> Option<Change> {
        self.change.take()
    }

    fn log(&mut self, out: &mut [u8]) -> usize {
        // A page turned since the last event: which (the happy path and
        // the kit read it).
        let page = self.page();
        if core::mem::replace(&mut self.said, page) == page {
            // (System's gauges with no room to stand in)
            let Some(n) = self.dials.refusals() else {
                return 0;
            };
            let mut d = [0u8; 4];
            let n = num(usize::from(n.min(999)), &mut d);
            return join(out, &[b"no picture slot for a gauge, ", n, b" times"]);
        }
        join(out, &[b"on ", PAGES[usize::from(self.page())].as_bytes()])
    }

    fn radio(&mut self, n: radio::Note, _cx: &Ctx) -> Reply {
        if self.air.note(n) && rp_app::RADIO_PAGES & 1 << self.page() != 0 {
            Reply::Redraw
        } else {
            Reply::Nothing
        }
    }

    fn system(&mut self, s: &System) -> Reply {
        // (a card that left or came back is told so)
        self.shelf.cards_moved();
        let was = core::mem::replace(&mut self.sys, *s).charge;
        // (System's dial repaints its arc in the steps that follow: with a
        // redraw alone nothing asked for them, and at a new charge the arc
        // was missing or stood where it had been until a touch)
        if self.page() == SYSTEM && was != s.charge {
            Reply::Animate
        } else {
            Reply::Redraw
        }
    }

    #[optimize(size)]
    fn card_ask(&mut self) -> Option<NetAsk> {
        if self.reel.waits() {
            return None;
        }
        if self.page() == VIDEOS
            && self.lib.asking.is_none()
            && let Some(a) = self.reel.ask(self.ms)
        {
            return Some(a);
        }
        if self.spacing || self.shelf.waits() {
            return None;
        }
        if self.page() == GAMES
            && self.lib.asking.is_none()
            && let Some(a) = {
                let down = self.s.list.offset();
                // (the pictures in view before all else)
                let ms = self.ms;
                let picture = self.shelf.ask(down);
                picture.or_else(|| self.shelf.ask_cards(down, ms))
            }
        {
            return Some(a);
        }
        if self.page() == SYSTEM
            && self.lib.asking.is_none()
            && let Some(n) = self.space_ask.take()
        {
            self.spacing = true;
            return Some(NetAsk {
                what: b"CARDSPACE",
                arg: Text::of(&[b'0' + n]),
            });
        }
        self.lib.card_ask()
    }

    fn player_waits(&self) -> bool {
        self.lib.player_next().is_some()
    }

    fn player_ask(&mut self) -> Option<NetAsk> {
        self.lib.player_ask()
    }

    #[optimize(size)]
    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        // (the player's answer comes before the one it overtook)
        if self.reel.waits() && !self.lib.worded {
            let news = self.reel.answer(ok, body, cx);
            if let Some(row) = self.reel.failed.take() {
                return Reply::Open(Place::Film(row));
            }
            return if news { Reply::Animate } else { Reply::Nothing };
        }
        if self.shelf.waits() && !self.lib.worded {
            return if self.shelf.answer(ok, body, cx) {
                Reply::Redraw
            } else {
                Reply::Nothing
            };
        }
        if self.spacing && !self.lib.worded {
            self.spacing = false;
            let was = self.space;
            self.space = Space::of(if ok { body } else { &[] }).or(was);
            // (the card is counted a piece a question: on until it is whole)
            if ok && self.space.is_some_and(|s| s.card.0 > 0 && !s.whole) {
                self.space_ask = Some(1);
            }
            return if self.space == was {
                Reply::Nothing
            } else {
                // (and its dials' steps, as a new charge's)
                Reply::Animate
            };
        }
        match self.lib.net_answer(ok, body, cx) {
            // (its ticks write an album's small cover, played or not)
            Reply::Redraw if self.lib.writes() => Reply::Animate,
            r => r,
        }
    }

    fn net_ask(&mut self) -> Option<NetAsk> {
        if self.reel.waits() {
            return None;
        }
        self.lib.net_ask()
    }

    #[optimize(size)]
    fn net_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        self.lib.net_body(at, out, cx)
    }
}

/// Whether icon `i` is drawn by any page (only those are cut).
fn wanted(i: u8) -> bool {
    PROGRAMS.iter().any(|p| p.0 == i)
        || i == I_GAMES
        || i == I_HALF_LIFE
        || i == I_FILES
        || i == I_MEDIA
}

/// The ring's targets host the Music page's deck (its own targets the
/// app's, [`Hit::Music`]).
impl music_app::Host for Hit {
    fn of(t: Target) -> Self {
        Hit::Music(t)
    }
    fn music(self) -> Option<Target> {
        match self {
            Hit::Music(t) => Some(t),
            _ => None,
        }
    }
    const MENU: Self = Hit::Menu;
    fn ready(n: u8) -> Self {
        Hit::Ready(n)
    }
}

#[cfg(test)]
mod tests;
