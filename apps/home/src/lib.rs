//! The ring's seven pages beside Today (docs/design/spb-pages.md, the
//! owner's rulings for the carousel, 2026-12-04, and SPB-7f): Games,
//! Applications, Music, Videos, Pictures, Agenda and System, one program
//! the shell opens on a page ([`rp_app::INTENT_PAGE`]), drawn in the apps'
//! frosted Aero glass over the wallpaper (SPB-7e).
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
//!   D-pad alike (the owner's rule, 2026-12-03); the page past either end
//!   is Today, the ring closed.
//! - **Applications**: WM5's Start > Programs was a folder window; SPB's
//!   launcher a grid of big icons. Ours is the grid with the icons the
//!   Classic desktop already cut for the card (`DKI48`: no second set),
//!   favourites first.
//! - **Pictures**: WM5's Pictures & Videos read every file whole for its
//!   thumbnails; ours reads a picture a piece at a time into a 96 px
//!   square (the reader shrinks as it decodes: no full-size picture is
//!   ever held), and a picture chosen becomes the wallpaper in one tap.
//! - **System**: WM5 kept brightness five screens deep in Settings; ours
//!   puts what a PDA changes daily on one page, each switch the system's
//!   own checked change ([`Program::change`]), and what has no driver yet
//!   says so plainly rather than pretending.

#![no_std]
#![forbid(unsafe_code)]

use rp_app::kit::{self, DIM, FOCUS, KeyState, TEXT};
use rp_app::page::Surface;
use rp_app::radio;
use rp_app::scroll::Answer;
use rp_app::system::{Change, Name, Place, System};
use rp_app::{Argb, Cmd, Ctx, Event, Frame, Key, NetAsk, Program, Rect, Reply, Text, W, clock};

/// A ready card's row: title, note, value, target.
type ReadyRow<'a> = (&'a [u8], &'a [u8], &'a [u8], Option<Hit>);

use rp_app_music::music_events::{SWIPE, Stroke};
#[allow(clippy::wildcard_imports)]
use rp_app_music::shared::*;
pub use rp_app_music::shared::{
    AGENDA, APPLICATIONS, FILES, GAMES, MUSIC, PAGES, PICTURES, RADIO_SONG, STATIONS, SYSTEM,
    Station, THUMBS, VIDEOS, VIEW, station_why,
};
pub use rp_app_music::{MusicApp, Spot, Tab, Target};
use rp_app_music::{media, music_app};

/// The Music app's tabs in order (previews, the PC's compose tests).
#[must_use]
pub fn music_app_tabs() -> [Tab; 5] {
    music_app::TABS
}

/// The page dots' strip (the kit's foot).
const DOTS: Rect = kit::FOOT;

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
    (I_FILES, b"Files", not_yet(b"Files")),
    (I_RECORD, b"Record", not_yet(b"Record")),
    (I_READER, b"Reader", not_yet(b"Reader")),
];
/// The favourites (Applications' first row): [`PROGRAMS`]' first four.
const FAVOURITES: usize = 4;

/// A thumbnail's cell: four across.
const CELL: u16 = (WIDE - 3 * 8) / 4;

/// What a touch or the D-pad can act on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    /// Games: Play (Half-Life in Game Mode).
    Play,
    /// Games: game `n`'s tile.
    Game(u8),
    /// Games: "Add a game".
    AddGame,
    /// Applications: program `n` of [`PROGRAMS`].
    Program(u8),
    /// Music: the album cover's row (find it online).
    FindCover,
    /// Music: every song's missing cover looked up (R749).
    FindAll,
    /// Pictures: the chosen picture made the playing song's album cover.
    MakeCover,
    /// Music, Videos: file `n` of the page's list.
    File(u8),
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
    /// System: a status key (Wi-Fi and Bluetooth open Wireless; the
    /// others have no driver yet).
    Status(u8),
    /// Games' ready card's row `n` (the controller, the sound): Bluetooth.
    Ready(u8),
    /// System: a SCREEN row (brightness, contrast, look): Settings opens.
    Screen(u8),
    /// System: all of Settings.
    Settings,
    /// Page dot `n` (0: Today).
    Dot(u8),
    /// The apps' menu key (the Music app as its own program, R763).
    Menu,
    /// The Music app's targets (R787c: its own type).
    Music(music_app::Target),
}

/// System's status keys, and each one's state word: Wi-Fi and Bluetooth
/// open Wireless (its own program, docs/design/wireless.md); Sound says
/// the music's volume, its slider under the keys (R764); the battery has
/// no driver yet and says so.
const STATUS: [(&[u8], &[u8]); 4] = [
    (b"Battery", b"NOT YET"),
    (b"Wi-Fi", b"WIRELESS"),
    (b"Bluetooth", b"WIRELESS"),
    (b"Sound", b"VOLUME"),
];

/// System's DEVICE rows: what the X51v is (facts, never settings).
const DEVICE: [(&[u8], &[u8]); 3] = [
    (b"Device", b"Dell Axim X51v"),
    (b"Screen", b"480 x 640, 16-bit"),
    (b"Memory", b"64 MB"),
];

/// Every field's start, made as a value or straight into a slot
/// (`rp_hal_mem::in_place!`): one list for [`Pages::opened`] and
/// [`Pages::opened_in`].
macro_rules! pages_start {
    ($page:expr, $sys:expr; $($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Pages {
            sys: $sys,
            s: Surface::new(VIEW),
            stroke: None,
            chosen: None,
            change: None,
            said: $page,
            air: Air::NONE,
            ms: 0,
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
        p
    }

    /// The page an opening names (Games when it names none).
    fn first_page(intent: u8) -> u8 {
        intent
            .checked_sub(rp_app::INTENT_PAGE)
            .filter(|&p| usize::from(p) < PAGES.len())
            .unwrap_or(GAMES)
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

    // ---- turning ----

    fn turn(&mut self, by: i8) -> Reply {
        let next = i16::from(self.page()) + i16::from(by);
        if !(0..PAGES.len() as i16).contains(&next) {
            // Past either end: Today, the ring closed.
            return Reply::Close;
        }
        self.go(next as u8);
        Reply::Redraw
    }

    /// A sideways swipe (R701; the D-pad turns straight, R730): the carousel
    /// lifted with the page beside in the glow (Today past either end),
    /// Today's way on every page; the softkeys, named for the pages
    /// beside, still turn straight to them.
    fn ring(&self, by: i8) -> Reply {
        let next = i16::from(self.page()) + i16::from(by);
        let card = if (0..PAGES.len() as i16).contains(&next) {
            next as u8 + 1
        } else {
            0
        };
        Reply::Open(Place::Ring(card))
    }

    fn go(&mut self, p: u8) {
        if p != self.page() {
            self.lib.here = p;
            self.s.list.top();
            self.s.fsel = None;
            self.chosen = None;
            self.s.spots.clear();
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
                Reply::Redraw
            }
            Hit::Music(t) => self.view().play(t),
            _ => Reply::Nothing,
        }
    }

    fn act(&mut self, h: Hit) -> Reply {
        let open = |p: Place| Reply::Open(p);
        match h {
            Hit::Play | Hit::Game(_) => open(Place::Game(0)),
            Hit::AddGame => open(Place::NotYet(Name::of(b"Add a game"))),
            Hit::Program(n) => match PROGRAMS.get(usize::from(n)).map(|p| p.2) {
                Some(Go::Place(p)) => open(p),
                Some(Go::Page(p)) => {
                    self.go(p);
                    Reply::Redraw
                }
                None => Reply::Nothing,
            },
            Hit::Music(music_app::Target::Player(_)) | Hit::File(_) if self.page() == MUSIC => {
                self.play(h)
            }
            // Asked only here, on the user's own key: the artist's and
            // album's names leave the device (security.md).
            Hit::FindCover => {
                if !matches!(self.lib.find, Find::Asking | Find::Keeping)
                    && !self.lib.m.song.album.get().is_empty()
                {
                    self.lib.find = Find::Asking;
                }
                Reply::Redraw
            }
            Hit::FindAll => {
                let of = self.lib.files[0].n;
                if of > 0
                    && self
                        .lib
                        .sweep
                        .is_none_or(|s| s.at >= s.of || s.find == Find::NoLink)
                {
                    self.lib.sweep = Some(Sweep {
                        at: 0,
                        of,
                        found: 0,
                        find: Find::Idle,
                        words: Song::none(None),
                    });
                }
                Reply::Redraw
            }
            Hit::Music(music_app::Target::Player(_)) | Hit::File(_) => {
                open(Place::NotYet(Name::of(b"Video player")))
            }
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
                    Reply::Redraw
                }
                None => Reply::Nothing,
            },
            Hit::Clock => open(Place::NotYet(Name::of(b"Clock & Alarms"))),
            Hit::Event(_) => open(Place::App(0)),
            Hit::Task(_) => open(Place::App(2)),
            Hit::Status(1) => open(Place::App(rp_app::system::WIRELESS)),
            Hit::Status(2) | Hit::Ready(_) => open(Place::Bluetooth),
            // Sound: its slider is the row under the keys (R764)
            Hit::Status(3) => {
                self.s.fsel = Some(Hit::Music(music_app::Target::Volume));
                Reply::Redraw
            }
            Hit::Status(n) => open(Place::NotYet(Name::of(
                STATUS.get(usize::from(n)).map_or(b"That", |s| s.0),
            ))),
            Hit::Screen(_) => open(Place::App(5)),
            Hit::Settings => open(Place::App(5)),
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
        let mut sum = Text::<48>::EMPTY;
        self.summary(cx, &mut sum);
        kit::large_title(
            f,
            cx,
            kit::BAND_TOP,
            PAGES[usize::from(self.page())].as_bytes(),
            sum.get(),
            TINTS[usize::from(self.page())],
        );
        if kit::cue() > 0 {
            return self.cued_page(f, cx);
        }
        self.s.spots.clear();
        let outer = self.s.list.window(f, VIEW);
        let top = i32::from(VIEW.y) - self.s.list.offset();
        self.s.tall = self.draw_page(f, cx, top);
        f.push(Cmd::Clip { r: outer });
        self.s.list.fit(self.s.tall, VIEW.h);
        self.s.focus_ring(f);
        self.draw_dots(f, cx);
    }

    /// R809's mock-ups (PC only, [`kit::cue`]): the page at rest ends on a
    /// whole row, with the cue under it.
    fn cued_page(&mut self, f: &mut Frame, cx: &Ctx) {
        let view = rp_app::scroll::whole_tiles(VIEW);
        let from = self.s.list.offset().max(0) as u16;
        let top = i32::from(VIEW.y) - i32::from(from);
        // drawn once aside, for its rows and headings
        kit::forget_sections();
        self.s.spots.clear();
        self.s.tall = self.draw_page(&mut Frame::new(), cx, top);
        self.s.list.fit(self.s.tall, VIEW.h);
        let spots = &self.s.spots;
        let to = if from + view.h >= self.s.tall {
            from + view.h
        } else {
            kit::whole_rows(from, from + view.h, &mut |each| {
                spots.rects().for_each(each)
            })
        };
        let shown = Rect::new(VIEW.x, VIEW.y, VIEW.w, to - from);
        let outer = f.clip_now();
        self.s.spots.clear();
        f.push(Cmd::Clip { r: shown });
        self.s.tall = self.draw_page(f, cx, top);
        f.push(Cmd::Clip { r: outer });
        self.s.focus_ring(f);
        kit::draw_cue(f, cx, shown, (from, to, self.s.tall));
        self.draw_dots(f, cx);
    }

    // ---- input ----

    fn hit_at(&self, x: u16, y: u16) -> Option<Hit> {
        if let Some(h) = self.s.dots.at(x, y) {
            return Some(h);
        }
        let (x, cy) = self.s.content(x, y)?;
        self.s.spots.at(x, cy)
    }

    fn key(&mut self, k: Key) -> Reply {
        match k {
            Key::SoftLeft => self.turn(-1),
            Key::SoftRight => self.turn(1),
            Key::Enter => self.s.fsel.map_or(Reply::Nothing, |h| self.act(h)),
            // the needle stepped on the page's deck too
            Key::Left | Key::Right
                if matches!(
                    self.s.fsel,
                    Some(
                        Hit::Music(music_app::Target::Seek) | Hit::Music(music_app::Target::Volume)
                    )
                ) && self.view().app_side_key(k == Key::Right) =>
            {
                Reply::Redraw
            }
            Key::Up | Key::Down | Key::Left | Key::Right => {
                if self.s.step_focus(k) {
                    return Reply::Redraw;
                }
                match k {
                    // Past the last thing on a side: straight to the card
                    // beside, Today past either end (R730, the owner,
                    // 2026-12-11: "pushing left and right out of the
                    // screen should just switch to a different card"; the
                    // stylus's swipe still lifts the carousel).
                    Key::Left => self.turn(-1),
                    Key::Right => self.turn(1),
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
                let _ = self.s.list.event(e, VIEW, ms);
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
                    self.view().set_volume(music_app::volume_at(x));
                    return Reply::Redraw;
                }
                if self.s.down == Some(Hit::Music(music_app::Target::Volume))
                    && let Some(s) = self.stroke
                {
                    let (dx, dy) = (x.abs_diff(s.x), y.abs_diff(s.y));
                    if dx > rp_app::scroll::DRAG_PX && dx > dy {
                        self.lib.m.voluming = true;
                        self.view().set_volume(music_app::volume_at(x));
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
                match self.s.list.event(e, VIEW, ms) {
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
                    self.view().set_volume(music_app::volume_at(x));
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
                let a = self.s.list.event(e, VIEW, ms);
                let down = self.s.down.take();
                // a tap on the slider (a page's: it waited for the pen)
                if down == Some(Hit::Music(music_app::Target::Volume)) && a != Answer::Moved {
                    self.s.fsel = Some(Hit::Music(music_app::Target::Volume));
                    self.view().set_volume(music_app::volume_at(x));
                    return Reply::Redraw;
                }
                if let Some(s) = s
                    && s.across
                {
                    if x.abs_diff(s.x) >= SWIPE {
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
                match self.s.list.event(e, VIEW, ms) {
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
        }
    }

    fn draw_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        match self.page() {
            GAMES => self.games(f, cx, top),
            APPLICATIONS => self.applications(f, cx, top),
            MUSIC | VIDEOS => self.media(f, cx, top),
            PICTURES => self.pictures(f, cx, top),
            AGENDA => self.agenda(f, cx, top),
            _ => self.system_page(f, cx, top),
        }
    }
}

impl Pages {
    /// The page's summary under its name.
    fn summary(&self, cx: &Ctx, out: &mut Text<48>) {
        let mut b = [0u8; 48];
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
            // R663: a line that only restates the page goes in the plain look.
            GAMES if kit::plain() => {}
            GAMES => put(b"Half-Life, in Game Mode"),
            APPLICATIONS => {
                put(num(PROGRAMS.len(), &mut d));
                put(b" programs");
            }
            MUSIC | VIDEOS | PICTURES => {
                let k = usize::from(self.page() - MUSIC);
                let f = &self.lib.files[k];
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
            _ if kit::plain() => {}
            _ => put(b"Status, and all of Settings"),
        }
        *out = Text::of(&b[..n]);
    }

    /// A section's name in content row `y` (on screen at `top + y`).
    fn section(f: &mut Frame, cx: &Ctx, top: i32, y: u16, s: &[u8]) {
        kit::note_section(y, s);
        if let Ok(sy) = u16::try_from(top + i32::from(y)) {
            kit::section_on_wall(f, cx, sy, s, DIM);
        }
    }

    /// G: the game to continue, then every game.
    fn games(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        Self::section(f, cx, top, 0, b"CONTINUE");
        let card = Rect::new(MARGIN, 24, WIDE, 168);
        self.s.panel(f, cx, card);
        self.icon(f, cx, I_HALF_LIFE, b"Half-Life", card.x + 20, top + 24 + 28);
        text(
            f,
            top,
            card.x + 88,
            24 + 44,
            cx.fonts.title,
            TEXT,
            b"Half-Life",
        );
        text(
            f,
            top,
            card.x + 88,
            24 + 72,
            cx.fonts.ui,
            DIM,
            b"From Ports on the card, in Game Mode",
        );
        self.s.word_key(
            f,
            cx,
            Rect::new(card.x + 88, 24 + 100, 168, 48),
            b"Play",
            Hit::Play,
        );
        // READY TO PLAY (R682, the owner's "fuller" cards): what a game
        // will play with, read live from the radios: the controller, where
        // the sound goes, and Game Mode's memory. A row opens Bluetooth.
        Self::section(f, cx, top, 204, b"READY TO PLAY");
        let ready = Rect::new(MARGIN, 228, WIDE, 3 * kit::ROW + 8);
        self.s.panel(f, cx, ready);
        let air = self.air;
        let pad = air.connected(radio::Kind::Controller);
        let sound = air.connected(radio::Kind::Headset);
        let rows: [ReadyRow; 3] = [
            (
                b"Controller",
                pad.unwrap_or(b"None: the X51v's own keys and the screen"),
                if pad.is_some() { b"CONNECTED" } else { b"PAIR" },
                Some(Hit::Ready(0)),
            ),
            (
                b"Sound",
                sound.unwrap_or(b"The X51v's speaker"),
                if sound.is_some() {
                    b"HEADSET"
                } else {
                    b"SPEAKER"
                },
                Some(Hit::Ready(1)),
            ),
            (b"Memory", b"Game Mode: all 64 MB to the game", b"", None),
        ];
        for (k, (title, note, value, h)) in rows.into_iter().enumerate() {
            let r = Rect::new(MARGIN, ready.y + 4 + k as u16 * kit::ROW, WIDE, kit::ROW);
            if let Some(h) = h {
                self.s.spot_at(r, h);
            }
            if let Some(sr) = self.s.screen(r).filter(|sr| sr.h == r.h) {
                if h.is_some() && self.s.fsel == h {
                    kit::key(f, cx, sr, KeyState::On);
                }
                kit::row_words(f, cx, sr, 12, title, note, value, DIM);
            }
        }
        let gy = ready.bottom() + 12;
        Self::section(f, cx, top, gy, b"GAMES");
        let grid = Rect::new(MARGIN, gy + 24, WIDE, 184);
        self.s.panel(f, cx, grid);
        for (k, (name, h)) in [
            (&b"Half-Life"[..], Hit::Game(0)),
            (b"Add a game", Hit::AddGame),
        ]
        .into_iter()
        .enumerate()
        {
            let t = Rect::new(grid.x + 12 + k as u16 * 148, grid.y + 12, 136, 136);
            self.s.spot_at(t, h);
            if let Some(s) = self.s.screen(t) {
                kit::key(f, cx, s, self.s.state(h));
            }
            let i = if k == 0 { I_HALF_LIFE } else { I_FILES };
            self.icon(f, cx, i, name, t.x + 44, top + i32::from(t.y) + 24);
            text(
                f,
                top,
                t.x + (t.w - cx.fonts.ui.width(name)) / 2,
                t.y + 110,
                cx.fonts.ui,
                TEXT,
                name,
            );
        }
        text(
            f,
            top,
            grid.x + 16,
            grid.y + 174,
            cx.fonts.label,
            DIM,
            b"A GAME'S PORT ON THE CARD SHOWS UP HERE",
        );
        grid.bottom() + 8
    }

    /// A: the favourites, then every program, four across.
    fn applications(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let cw = WIDE / 4;
        // R809: rows of 84, so the 16 programs fit with nothing to scroll
        // (three rows of 100 ran 52 px off the page; the owner: everything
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
        let video = self.page() == VIDEOS;
        let playing = self.lib.m.playing.filter(|_| !video);
        let said = playing.and_then(|p| Some(self.lib.m.song).filter(|s| s.n == Some(p.n)));
        // The black-glass deck you picked (R708) once its baked pieces are
        // read; until then (or with an old card) the plain card.
        let glass = !video && !self.view().deck_failed();
        let shift = if glass {
            self.view().deck(f, cx, top, playing, said);
            DECK - 128
        } else {
            self.view().plain_card(f, cx, top, playing, said, video);
            0
        };
        // PLAYS TO (R682, the owner's "fuller" cards): where the sound
        // goes, read live from the radios (a connected headset, its name,
        // else the speaker); the row opens Bluetooth. On the deck it is the
        // deck's own corner (R755), so the row is the plain card's only.
        let mut below = if glass { DECK } else { 0 };
        if !glass {
            Self::section(f, cx, top, 140 + shift, b"PLAYS TO");
            let to = Rect::new(MARGIN, 164 + shift, WIDE, kit::ROW + 8);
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
            below = to.bottom();
        }
        // The album's cover, when the song and the card have none (R749):
        // found online on this row's key, and kept on the card.
        if let Some(s) = said.filter(|s| s.kind != b'J') {
            let g = Rect::new(MARGIN, below + 8, WIDE, kit::ROW + 8);
            self.s.panel(f, cx, g);
            let row = Rect::new(MARGIN, g.y + 4, WIDE, kit::ROW);
            let h = Hit::FindCover;
            let (why, key): (&[u8], &[u8]) = match self.lib.find {
                _ if s.album.get().is_empty() => (b"The song names no album to look up", b""),
                Find::Idle if s.kind == b'P' => {
                    (b"The song's is a PNG: not shown yet", b"FIND ONLINE")
                }
                Find::Idle => (b"None in the song or on the card", b"FIND ONLINE"),
                Find::Asking => (b"Looking it up", b""),
                Find::Keeping => (b"Found: keeping it on the card", b""),
                Find::NotFound => (b"None found online for this album", b"TRY AGAIN"),
                Find::NoLink => (b"No connection: dock the X51v", b"TRY AGAIN"),
                Find::NotKept => (b"Found, but the card did not keep it", b"TRY AGAIN"),
            };
            if !key.is_empty() {
                self.s.spot_at(row, h);
            }
            if let Some(sr) = self.s.screen(row).filter(|sr| sr.h == row.h) {
                if self.s.fsel == Some(h) && !key.is_empty() {
                    kit::key(f, cx, sr, KeyState::On);
                }
                kit::row_words(f, cx, sr, 12, b"Album cover", why, key, DIM);
            }
            below = g.bottom();
        }
        let k = usize::from(self.page() - MUSIC);
        // Its count and state, not the list (R761: as `deck`'s).
        let (got, files_n) = (self.lib.files[k].got, self.lib.files[k].n);
        if k == 0 && got == Got::Yes && files_n > 0 {
            below = self.sweep_row(f, cx, below);
        }
        let mut d = [0u8; 4];
        let mut head = [0u8; 24];
        let n = join(
            &mut head,
            &[b"ON THE CARD  ", num(usize::from(files_n), &mut d)],
        );
        let hy = below + 12;
        Self::section(f, cx, top, hy, &head[..n]);
        let y0 = hy + 24;
        match got {
            Got::Yes if files_n > 0 => {
                let rows = u16::from(files_n);
                let g = Rect::new(MARGIN, y0, WIDE, rows * kit::ROW + 8);
                self.s.panel(f, cx, g);
                for i in 0..files_n {
                    let r = Rect::new(g.x, g.y + 4 + u16::from(i) * kit::ROW, g.w, kit::ROW);
                    let h = Hit::File(i);
                    self.s.spot_at(r, h);
                    if self.s.fsel == Some(h)
                        && let Some(s) = self.s.screen(r)
                    {
                        kit::key(f, cx, s, KeyState::On);
                    }
                    if i > 0
                        && let Some(s) = self.s.screen(Rect::new(g.x + 16, r.y, g.w - 32, 1))
                    {
                        f.push(Cmd::Tint {
                            r: s,
                            color: kit::alpha(TEXT, 0x28),
                        });
                    }
                    fitted(
                        f,
                        top,
                        g.x + 16,
                        r.y + 33,
                        cx.fonts.ui,
                        TEXT,
                        self.lib.files[k]
                            .names
                            .get(usize::from(i))
                            .copied()
                            .unwrap_or(FileName::EMPTY)
                            .get(),
                        g.w - 32,
                    );
                }
                g.bottom() + 8
            }
            got => {
                let r = Rect::new(MARGIN, y0, WIDE, 76);
                self.s.panel(f, cx, r);
                let (a, b): (&[u8], &[u8]) = match got {
                    Got::Yes if video => (
                        b"No videos on the card",
                        b"Put them in its root or RetroPane folder",
                    ),
                    Got::Yes => (
                        b"No music on the card",
                        b"Put songs in its root or RetroPane folder",
                    ),
                    Got::Failed => (b"The card can't be read", b"Is a card in?"),
                    _ => (b"Reading the card...", b""),
                };
                text(f, top, r.x + 16, r.y + 32, cx.fonts.ui, TEXT, a);
                text(f, top, r.x + 16, r.y + 58, cx.fonts.label, DIM, b);
                r.bottom() + 8
            }
        }
    }

    /// P: the card's pictures four across; one chosen becomes the
    /// wallpaper.
    fn pictures(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        // Its count and state, not the list (R761: as `deck`'s).
        let (got, files_n) = (self.lib.files[2].got, self.lib.files[2].n);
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
                        self.lib.files[2]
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

    /// S: the status keys and the key into Settings (One Settings, R586).
    fn system_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        Self::section(f, cx, top, 0, b"STATUS");
        let w = (WIDE - 3 * 8) / 4;
        let mut b = [0u8; 16];
        let air = self.air;
        for (k, (name, state)) in STATUS.iter().enumerate() {
            // Wi-Fi and Bluetooth as they are now (R682); the others say
            // plainly they have no driver yet.
            let state: &[u8] = match k {
                1 if !air.wifi => b"OFF",
                1 => match &air.net {
                    Some((n, l)) => &n[..usize::from(*l)],
                    None => b"ON",
                },
                // the music's volume (R764), its slider below
                3 => match self.lib.m.volume {
                    Some(0) => b"MUTED",
                    Some(v) => {
                        let mut d = [0u8; 4];
                        let k = join(&mut b, &[num(usize::from(v), &mut d), b"%"]);
                        &b[..k]
                    }
                    None => b"...",
                },
                2 if !air.bt => b"OFF",
                2 => match air.count() {
                    0 => b"ON",
                    1 => b"1 DEVICE",
                    c => {
                        b[0] = b'0' + c.min(9);
                        b[1..9].copy_from_slice(b" DEVICES");
                        &b[..9]
                    }
                },
                _ => state,
            };
            let r = Rect::new(MARGIN + k as u16 * (w + 8), 24, w, 88);
            let h = Hit::Status(k as u8);
            self.s.spot_at(r, h);
            if let Some(s) = self.s.screen(r) {
                kit::key(f, cx, s, self.s.state(h));
            }
            let nw = cx.fonts.ui.width(name).min(w);
            text(
                f,
                top,
                r.x + (w - nw) / 2,
                r.y + 38,
                cx.fonts.ui,
                TEXT,
                name,
            );
            let dw = cx.fonts.label.width(state).min(w - 8);
            fitted(
                f,
                top,
                r.x + (w - dw) / 2,
                r.y + 66,
                cx.fonts.label,
                if matches!(state, b"OFF" | b"NOT YET" | b"MUTED" | b"...") {
                    DIM
                } else {
                    kit::painted(cx, FOCUS)
                },
                state,
                w - 8,
            );
        }
        // SCREEN: the picture as it is now, read out (the owner's "fuller"
        // cards, 2026-12-08); a row opens Settings, where it changes (One
        // Settings, the owner's pick A for R586: nothing is set here).
        // SOUND (R764: "there is no volume slider for bt sound or sound at
        // all"): the one volume, the speaker's and a headset's, set here as
        // on Now Playing; the system's place for it, as Windows Mobile's
        // title-bar speaker was (one drag here, not a tap and a popup).
        let mut y = 24 + 88 + 16;
        Self::section(f, cx, top, y, b"SOUND");
        y = self.view().volume_row(f, cx, top, y + 16);
        Self::section(f, cx, top, y, b"SCREEN");
        y += 24;
        let mut level = [0u8; 4];
        let lv = self.sys.light_level.min(100);
        let n = if lv == 100 {
            level[..3].copy_from_slice(b"100");
            3
        } else if lv >= 10 {
            level[0] = b'0' + lv / 10;
            level[1] = b'0' + lv % 10;
            2
        } else {
            level[0] = b'0' + lv;
            1
        };
        level[n] = b'%';
        let mut contrast = *b"1.75";
        let st = 100 + 25 * u16::from(self.sys.contrast.min(rp_app::system::CONTRAST_MAX));
        contrast[0] = b'0' + (st / 100) as u8;
        contrast[2] = b'0' + (st / 10 % 10) as u8;
        contrast[3] = b'0' + (st % 10) as u8;
        let look: &[u8] = match self.sys.light {
            rp_app::system::Light::Auto => b"Auto",
            rp_app::system::Light::Light => b"Light",
            rp_app::system::Light::Dark => b"Dark",
        };
        let cv: &[u8] = if self.sys.original {
            b"Original"
        } else {
            &contrast
        };
        let rows: [(&[u8], &[u8]); 3] = [
            (b"Brightness", &level[..=n]),
            (b"Contrast", cv),
            (b"Look", look),
        ];
        let card = Rect::new(MARGIN, y, WIDE, 3 * kit::ROW + 8);
        self.s.panel(f, cx, card);
        for (k, (title, value)) in rows.iter().enumerate() {
            let r = Rect::new(MARGIN, y + 4 + k as u16 * kit::ROW, WIDE, kit::ROW);
            let h = Hit::Screen(k as u8);
            self.s.spot_at(r, h);
            if let Some(sr) = self.s.screen(r).filter(|sr| sr.h == r.h) {
                if self.s.fsel == Some(h) {
                    kit::key(f, cx, sr, KeyState::On);
                }
                kit::row_words(f, cx, sr, 12, title, b"", value, DIM);
            }
        }
        y += card.h + 16;
        // DEVICE: what this is, plainly (facts, no targets).
        Self::section(f, cx, top, y, b"DEVICE");
        y += 24;
        let card = Rect::new(MARGIN, y, WIDE, 3 * kit::ROW + 8);
        self.s.panel(f, cx, card);
        for (k, (title, value)) in DEVICE.iter().enumerate() {
            let r = Rect::new(MARGIN, y + 4 + k as u16 * kit::ROW, WIDE, kit::ROW);
            if let Some(sr) = self.s.screen(r).filter(|sr| sr.h == r.h) {
                kit::row_words(f, cx, sr, 12, title, b"", value, DIM);
            }
        }
        y += card.h + 16;
        Self::section(f, cx, top, y, b"SETTINGS");
        self.s.word_key(
            f,
            cx,
            Rect::new(MARGIN, y + 24, WIDE, 48),
            b"All settings",
            Hit::Settings,
        );
        y + 24 + 56
    }

    /// The page dots: Today first, this page lit.
    fn draw_dots(&mut self, f: &mut Frame, cx: &Ctx) {
        self.s.dots.clear();
        let n = PAGES.len() as u16 + 1;
        let each = 40;
        let x0 = (W - n * each) / 2;
        for k in 0..n {
            let r = Rect::new(x0 + k * each, DOTS.y, each, DOTS.h);
            self.s.dots.add(r, Hit::Dot(k as u8));
            let on = k == u16::from(self.page()) + 1;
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
        match intent {
            0 => {}
            i if i >= rp_app::INTENT_PAGE => {
                if usize::from(i - rp_app::INTENT_PAGE) >= PAGES.len() {
                    return false;
                }
                self.go(Self::first_page(i));
            }
            _ => return false,
        }
        true
    }

    fn title(&self) -> &'static str {
        PAGES[usize::from(self.page())]
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        let p = usize::from(self.page());
        (
            if p == 0 { "Today" } else { PAGES[p - 1] },
            PAGES.get(p + 1).copied().unwrap_or("Today"),
        )
    }

    fn accent(&self) -> Option<Argb> {
        Some(TINTS[usize::from(self.page())])
    }

    /// The ring's pages are the home's cards, not full-screen apps: the
    /// wallpaper behind their glass, as Today's (the owner, 2026-12-08:
    /// "the different category cards in the modern theme ... should show
    /// the wallpaper right, not the different full screen app
    /// background"; spb-pages.md R2/R3 drew them over the wallpaper). The
    /// Music app is its own program ([`MusicApp`]).
    fn over_wallpaper(&self) -> bool {
        true
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.ms = cx.ms;
        self.view().keep_volume(cx);
        self.view().keep_resume(cx);
        self.ring_page(f, cx);
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.view().keep_stations(cx);
        self.ms = cx.ms;
        match e {
            Event::Key(k) => self.key(k),
            Event::PenDown { .. } | Event::PenMove { .. } | Event::PenUp { .. } | Event::Tick => {
                if matches!(e, Event::Tick) {
                    // a song may have ended since: asked again, once a
                    // second
                    self.lib.ticked(cx.ms);
                }
                let r = self.pen(e, cx);
                match (e, self.lib.deck_moves()) {
                    (Event::Tick, true) => Reply::Animate,
                    (_, true) if matches!(r, Reply::Redraw | Reply::Nothing) => Reply::Animate,
                    _ => r,
                }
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
            return 0;
        }
        join(out, &[b"on ", PAGES[usize::from(self.page())].as_bytes()])
    }

    fn radio(&mut self, n: radio::Note, _cx: &Ctx) -> Reply {
        if self.air.note(n) && matches!(self.page(), GAMES | SYSTEM) {
            Reply::Redraw
        } else {
            Reply::Nothing
        }
    }

    fn system(&mut self, s: &System) -> Reply {
        self.sys = *s;
        Reply::Redraw
    }

    fn card_ask(&mut self) -> Option<NetAsk> {
        self.lib.card_ask()
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        self.lib.net_answer(ok, body, cx)
    }

    fn net_ask(&mut self) -> Option<NetAsk> {
        self.lib.net_ask()
    }

    fn net_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        self.lib.net_body(at, out, cx)
    }
}

impl Pages {
    /// The "Find all missing covers" row below `below`: its key, or how
    /// the sweep stands. Where the next row starts.
    fn sweep_row(&mut self, f: &mut Frame, cx: &Ctx, below: u16) -> u16 {
        let g = Rect::new(MARGIN, below + 8, WIDE, kit::ROW + 8);
        self.s.panel(f, cx, g);
        let row = Rect::new(MARGIN, g.y + 4, WIDE, kit::ROW);
        let mut w = [0u8; 48];
        let (mut d1, mut d2, mut d3) = ([0u8; 4], [0u8; 4], [0u8; 4]);
        let (why, key): (&[u8], &[u8]) = match self.lib.sweep {
            None => (b"Look up every song's missing one", b"FIND ALL"),
            Some(s) if s.find == Find::NoLink => (b"No connection: dock the X51v", b"TRY AGAIN"),
            Some(s) if s.at >= s.of => {
                let n = join(
                    &mut w,
                    &[
                        b"All looked up: ",
                        num(usize::from(s.found), &mut d1),
                        b" found",
                    ],
                );
                (&w[..n], b"AGAIN")
            }
            Some(s) => {
                let n = join(
                    &mut w,
                    &[
                        b"Song ",
                        num(usize::from(s.at) + 1, &mut d1),
                        b" of ",
                        num(usize::from(s.of), &mut d2),
                        b": ",
                        num(usize::from(s.found), &mut d3),
                        b" found",
                    ],
                );
                (&w[..n], b"")
            }
        };
        let h = Hit::FindAll;
        if !key.is_empty() {
            self.s.spot_at(row, h);
        }
        if let Some(sr) = self.s.screen(row).filter(|sr| sr.h == row.h) {
            if self.s.fsel == Some(h) && !key.is_empty() {
                kit::key(f, cx, sr, KeyState::On);
            }
            kit::row_words(f, cx, sr, 12, b"Album covers", why, key, DIM);
        }
        g.bottom()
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
