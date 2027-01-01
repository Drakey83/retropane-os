//! The interface between the shell and an app program, and the shared app
//! kit of [design-language.md](../../../docs/design/design-language.md)
//! version 2.
//!
//! 2026-11-14: every app is its own program, loaded when opened and
//! released when left. The shell keeps the title bar and the softkeys (the
//! frame every screen shares) and hands the app the content area
//! ([`CONTENT`]), the fonts, the look, the clock and the picture store
//! ([`Ctx`]). The app draws into a [`Frame`] and answers [`Event`]s
//! ([`Program`]). Nothing here knows how the app got into memory: today the
//! shell holds it directly, next the program is loaded from internal
//! storage behind the same trait, and under the kernel it becomes a process
//! whose calls cross IPC (ADR-0016) with the same shapes.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's apps each drew their
//! own window through GWES and the menu bar was theirs; Android hands an
//! app the whole screen. Ours hands it only its area and keeps the bars,
//! so every app gets the same Start, clock and softkeys for free and an
//! app can't break them; the kit makes the version 2 look one call each,
//! so five apps cost one look.

#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "pc")]
extern crate std;

pub mod aurora;
pub mod call;
pub mod clock;
pub mod desktop;
pub mod dial;
#[cfg(test)]
mod dial_picked;
pub mod dials;
pub mod did;
pub mod door;
pub mod files;
pub mod guard;
pub mod install;
pub mod kit;
pub mod menu;
pub mod paced;
pub mod page;
pub mod radio;
pub mod scroll;
pub mod several;
pub mod sheet;
pub mod stations;
pub mod synced;
pub use paced::{Paced, Step};
pub mod system;
pub mod ticks;
pub mod timepad;
pub mod typed;
/// (in `rp_draw`, so a recording's replay makes the label too: R926)
pub use rp_draw::turn;
pub mod wire;
pub mod words;

pub use rp_draw::pics::{Pic, Pics};
pub use rp_draw::sleeve;
pub use rp_draw::{Argb, Cmd, FADE_H, Font, Frame, Image, LayerOp, PanelArt, Rect};

/// The screen.
pub const W: u16 = 480;
/// The screen's height.
pub const H: u16 = 640;
/// The app's area: under the title bar, above the softkey bar.
pub const CONTENT: Rect = Rect::new(0, 36, W, 564);
/// The side margin and the width inside it.
pub const MARGIN: u16 = 16;
/// The content's width inside the margins.
pub const WIDE: u16 = W - 2 * MARGIN;

/// The fonts the shell lends (design-language.md "Type").
#[derive(Clone, Copy)]
pub struct Fonts {
    /// Didact Gothic 18 px: everything read as words.
    pub ui: &'static Font,
    /// Spaced capitals: section labels, chips, weekdays.
    pub label: &'static Font,
    /// The big light numerals.
    pub big: &'static Font,
    /// 36 px numerals and signs (the calculator).
    pub num: &'static Font,
    /// 30 px: the large title, a contact's name.
    pub title: &'static Font,
}

/// The look the shell lends: light or dark and the glass's art.
#[derive(Clone, Copy)]
pub struct Look {
    /// The light look is on.
    pub light: bool,
    /// The glass panel.
    pub panel: &'static PanelArt,
    /// The glass panel under the pen.
    pub pressed: &'static PanelArt,
    /// An Aero glass key or chip (8 px corners, the gloss line).
    pub key: &'static PanelArt,
    /// A key under the pen.
    pub key_down: &'static PanelArt,
    /// The chosen chip, the main key: the blue glow glass.
    pub on: &'static PanelArt,
    /// A picture's place while it isn't in: the plain gel key in both
    /// looks, never lit glass. A page of them has more than the 3D
    /// compose's lit pieces (Classic's home with no icon file, dragged in
    /// the light look, went by the slow 2D path).
    pub blank: &'static PanelArt,
}

/// The wall clock as days and minutes, in the device's zone.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Now {
    /// Days since 1 January 1970.
    pub day: i32,
    /// Minutes since midnight.
    pub minute: u16,
}

/// What the app is given each call.
#[derive(Clone, Copy)]
pub struct Ctx<'a, 's> {
    /// The fonts.
    pub fonts: &'a Fonts,
    /// The look.
    pub look: &'a Look,
    /// The clock.
    pub now: Now,
    /// The picture store the renderer draws from (avatars, marks), if any.
    pub pics: Option<&'a Pics<'static>>,
    /// The forecast the Weather app already holds, by day (the calendar's
    /// days show it: no fetch of the app's own).
    pub forecast: &'a [DayWeather],
    /// The region writes dates month first (the US) and starts the week on
    /// Sunday.
    pub us: bool,
    /// The 12-hour clock with AM and PM, else the 24-hour one (the
    /// settings' own switch, the region's by default): times are written
    /// through [`clock`].
    pub clock12: bool,
    /// The device's offset from UTC, minutes (a time kept in UTC, as an
    /// online calendar's, is moved by it).
    pub utc_offset: i32,
    /// The rounded shapes' corner pictures, painted once per colour and
    /// kept by the shell ([`Shapes`]).
    pub shapes: &'a Shapes,
    /// The clipboard every program shares (Copy puts text on it; the
    /// keyboard's Paste types it into the field being typed).
    pub clip: &'a core::cell::RefCell<Text<64>>,
    /// The organiser's one store (docs/design/pim-store.md), when it is
    /// given and loaded: read while drawing, changed while answering.
    pub pim: Option<&'a core::cell::RefCell<Option<rp_pim::store::Store<'s>>>>,
    /// The shell's milliseconds (wrapping): when an event came, for what
    /// moves by time (a list flung by the stylus, R414).
    pub ms: u32,
    /// The song's eight level meters now, four bits each from the lowest
    /// (the lowest note's in the lowest bits), while one plays (R813: asked
    /// of the player each time, they cost a question a frame; asked once a
    /// second, they moved once a second).
    pub levels: Option<u32>,
    /// How much the user lets move ([`Self::moves`]).
    pub motion: system::Motion,
}

impl Ctx<'_, '_> {
    /// Whether what `who` started may move (docs/design/motion.md): asked
    /// before any movement begins; refused, it is at its end at once.
    #[must_use]
    pub const fn moves(&self, who: system::Cause) -> bool {
        self.motion.moves(who)
    }
}

/// One day of the forecast, in the units the user chose.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DayWeather {
    /// Days since 1 January 1970.
    pub day: i32,
    /// The high.
    pub high: i16,
    /// The low.
    pub low: i16,
    /// The weather's icon at row size, if the store holds it.
    pub icon: Option<Pic>,
}

impl DayWeather {
    /// No day's.
    pub const NONE: Self = Self {
        day: 0,
        high: 0,
        low: 0,
        icon: None,
    };
}

/// The keys an app sees (Home and Start stay the shell's).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    /// D-pad up.
    Up,
    /// D-pad down.
    Down,
    /// D-pad left.
    Left,
    /// D-pad right.
    Right,
    /// D-pad centre.
    Enter,
    /// The left softkey.
    SoftLeft,
    /// The right softkey.
    SoftRight,
    /// The app's own program button, pressed while the app is open (the
    /// Calendar button in Calendar: Windows Mobile's cycles its views).
    App,
}

/// One event for the app.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// The stylus touched its area.
    PenDown {
        /// Screen x.
        x: u16,
        /// Screen y.
        y: u16,
    },
    /// The stylus moved while down.
    PenMove {
        /// Screen x.
        x: u16,
        /// Screen y.
        y: u16,
    },
    /// The stylus left the screen.
    PenUp {
        /// Screen x.
        x: u16,
        /// Screen y.
        y: u16,
    },
    /// A key went down.
    Key(Key),
    /// The minute changed, or motion the app started wants its next step.
    Tick,
    /// A keyboard typed a letter (capitals as the field's kind decided):
    /// into a field by [`words::put`], whole.
    Char(char),
    /// The keyboard's delete: the last letter, whole ([`words::rub`]).
    Delete,
    /// The keyboard's Done (or Return in a sentence field).
    Done,
    /// The keyboard strip's suggestion `n` was tapped.
    Suggestion(u8),
    /// A keyboard's shortcut (ADR-0033 P5's contextual tier, Ctrl+C, X
    /// or Z) for the program to act on; one it has no use for is ignored.
    Shortcut(Shortcut),
}

/// A keyboard shortcut a program may act on ([`Event::Shortcut`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shortcut {
    /// Ctrl+C.
    Copy,
    /// Ctrl+X.
    Cut,
    /// Ctrl+Z.
    Undo,
}

/// What a text field holds: the keyboard follows it (design-language.md
/// "The keyboard knows the field").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    /// A name, a title, a place: capitals at each word.
    Name,
    /// An address line: capitals at each word, numbers in reach.
    Address,
    /// Sentences: capitals at each sentence.
    Sentence,
    /// A phone number: the number pad, formatted as typed.
    Phone,
    /// An e-mail address: `@` and `.com`, no capitals.
    Email,
    /// A number: the pad with `.` and `-`.
    Number,
    /// A link: `/ . :`, no capitals.
    Link,
    /// A typed line read by a parser (quick add, search): no capitals.
    Line,
    /// A password: no capitals, no suggestions, nothing learned from it;
    /// the program shows dots unless asked to show it.
    Password,
}

/// What the shell should do after an event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reply {
    /// Nothing changed.
    Nothing,
    /// Draw a frame.
    Redraw,
    /// Draw a frame, and send a Tick about 30 ms later (motion).
    Animate,
    /// Draw nothing, and send a Tick about 30 ms later: an app waiting on
    /// an answer with nothing on its screen moving (R883; today-0179:
    /// Music's whole page drawn again every 30 ms while it waited, 90 ms a
    /// frame, and the volume sheet's steps queued behind them).
    Wait,
    /// The app is done: back to where it was opened from.
    Close,
    /// Send the user to another place (another app, the home, a game in
    /// Game Mode): checked and answered by the shell ([`system::Place`]).
    Open(system::Place),
    /// Let an open app go ([`system::APPS`]' number, or
    /// [`desktop::STOP_ALL`]): a desktop's Running Programs alone; from an
    /// app it does nothing.
    Stop(u8),
}

impl Reply {
    /// An app's answer `r` to an event (`tick`: the shell's Tick) where
    /// something `moves` by the clock or an answer `waits` (R883): moving,
    /// a frame and the next tick; waiting with nothing changed, the next
    /// tick alone (today-0179: Music's whole page drawn every 30 ms while
    /// it waited on the PC); a change it drew, a frame.
    #[must_use]
    pub const fn moving(tick: bool, r: Self, moves: bool, waits: bool) -> Self {
        let drew = matches!(r, Self::Redraw | Self::Animate);
        let idle = tick || matches!(r, Self::Nothing);
        if (drew && (moves || waits)) || (idle && moves) {
            Self::Animate
        } else if idle && waits {
            Self::Wait
        } else {
            r
        }
    }
}

#[cfg(test)]
#[test]
fn an_app_waiting_with_nothing_moving_asks_only_for_the_next_tick() {
    use Reply::{Animate, Close, Nothing, Redraw, Wait};
    // waiting: a tick or a still event draws nothing
    assert_eq!(Reply::moving(true, Nothing, false, true), Wait);
    assert_eq!(
        Reply::moving(true, Redraw, false, true),
        Animate,
        "a change drawn"
    );
    assert_eq!(Reply::moving(false, Nothing, false, true), Wait);
    // moving: a frame every tick
    assert_eq!(Reply::moving(true, Nothing, true, false), Animate);
    assert_eq!(Reply::moving(true, Nothing, true, true), Animate);
    // neither: as answered
    assert_eq!(Reply::moving(true, Nothing, false, false), Nothing);
    assert_eq!(Reply::moving(false, Redraw, false, false), Redraw);
    assert_eq!(Reply::moving(false, Close, true, true), Close);
}

/// The corner pictures of rounded shapes (`kit::round_rect`): a 24 px
/// disc per colour, painted once into the picture store and kept for every
/// app that draws that colour.
pub struct Shapes {
    discs: core::cell::RefCell<[(Argb, Option<Pic>); 32]>,
    /// The look's colour for a fill (the shell's light look maps every
    /// colour a program draws; a corner picture is painted in the colour
    /// its fills will have, so a shape stays one colour edge to edge).
    paint: core::cell::Cell<fn(Argb) -> Argb>,
}

impl Shapes {
    /// None painted yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            discs: core::cell::RefCell::new([(0, None); 32]),
            paint: core::cell::Cell::new(same),
        }
    }

    /// Forgets every disc (their pictures were given back: an app program
    /// closed).
    pub fn forget(&self) {
        if let Ok(mut d) = self.discs.try_borrow_mut() {
            *d = [(0, None); 32];
        }
    }

    /// The look's fill colour, set by the shell before a program draws
    /// (the identity in the dark look).
    pub fn set_paint(&self, paint: fn(Argb) -> Argb) {
        self.paint.set(paint);
    }

    /// The paint now ([`Self::set_paint`]).
    #[must_use]
    pub fn paint(&self) -> fn(Argb) -> Argb {
        self.paint.get()
    }

    /// The disc of colour `c` (in the look's paint), painted the first
    /// time it is asked for.
    pub fn disc(&self, pics: &Pics<'static>, c: Argb) -> Option<Pic> {
        let c = (self.paint.get())(c);
        let mut d = self.discs.try_borrow_mut().ok()?;
        if let Some((_, p)) = d.iter().find(|(k, p)| *k == c && p.is_some()) {
            return *p;
        }
        let free = d.iter().position(|(_, p)| p.is_none())?;
        let p = kit::flat_disc(pics, kit::CORNER * 2, c);
        d[free] = (c, p);
        p
    }
}

impl Shapes {
    /// The light of sunrise `k`, painted the first time it is asked for and
    /// kept among the discs (under a colour no fill has: see-through).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn sunrise(&self, pics: &Pics<'static>, k: kit::Rise) -> Option<Pic> {
        let key = k as Argb + 1;
        let mut d = self.discs.try_borrow_mut().ok()?;
        if let Some((_, p)) = d.iter().find(|(c, p)| *c == key && p.is_some()) {
            return *p;
        }
        let free = d.iter().position(|(_, p)| p.is_none())?;
        let p = kit::paint_sunrise(pics, k);
        d[free] = (key, p);
        p
    }
}

/// A colour as it is (the dark look's paint).
fn same(c: Argb) -> Argb {
    c
}

impl Default for Shapes {
    fn default() -> Self {
        Self::new()
    }
}

/// A short text kept with a list's entry, cut to `N` bytes: a store's own
/// bytes can't be held across a change, so views copy what they show.
#[derive(Clone, Copy, Debug)]
pub struct Text<const N: usize> {
    b: [u8; N],
    n: usize,
}

impl<const N: usize> PartialEq for Text<N> {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl<const N: usize> Eq for Text<N> {}

impl<const N: usize> Default for Text<N> {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl<const N: usize> Text<N> {
    /// No text.
    pub const EMPTY: Self = Self { b: [0; N], n: 0 };

    /// `s`, cut to `N` bytes (no letter in two).
    #[must_use]
    pub fn of(s: &[u8]) -> Self {
        let mut t = Self::EMPTY;
        words::add(&mut t.b, &mut t.n, s);
        t
    }

    /// The bytes.
    #[must_use]
    pub fn get(&self) -> &[u8] {
        &self.b[..self.n]
    }

    /// The same text with its length checked, never trusted: the shell
    /// calls it once on every `Text` a program hands over (a program built
    /// with another layout hands over garbage, os-0030's crash as a
    /// `Name`), so every later [`Text::get`] is in bounds. Out of line:
    /// one check at the boundary, not one at every read.
    #[must_use]
    #[inline(never)]
    pub fn sane(&self) -> Self {
        Self::of(&self.b[..self.n.min(N)])
    }

    /// A copy with the length a stale program's might carry (tests only).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn bad_len_for_test(mut self, n: usize) -> Self {
        self.n = n;
        self
    }

    /// Nothing in it.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// `s` added after what it holds, cut at `N` bytes (no letter in two).
    pub fn push(&mut self, s: &[u8]) {
        words::add(&mut self.b, &mut self.n, s);
    }

    /// `c` typed at its end, whole or (no room) not at all.
    pub fn put(&mut self, c: char) -> bool {
        words::put(&mut self.b, &mut self.n, c)
    }

    /// Its last letter deleted.
    pub fn rub(&mut self) {
        words::rub(&self.b, &mut self.n);
    }
}

/// What the shell hands an app program's entry when it opens it, and the
/// program it hands back (`rp_hal_user::app_entry!`).
///
/// The shell and the program are built from the same sources by the same
/// compiler in one `cargo xtask` run, so the types they share have one
/// layout; [`Opening::layout`] is checked anyway, and a program built
/// apart from its shell refuses to open rather than read a wrong shape.
pub struct Opening {
    /// The shell's [`Opening::layout`].
    pub layout: [u32; 8],
    /// The program's own, written when it refuses (the shell logs both).
    pub theirs: [u32; 8],
    /// Today, days since 1970 (the app's first screen).
    pub today: i32,
    /// What the opening is for: [`INTENT_NEW`] (the Today screen's Note
    /// button: a new note at once), else 0.
    pub intent: u8,
    /// The program, when the entry agreed to open.
    pub program: Option<&'static mut dyn Program>,
    /// The system's settings now (Settings' pages show them; a program
    /// changes them only by asking, [`Program::change`]).
    pub system: system::System,
    /// The desktop, when the program is one ([`desktop::Home`]: Classic):
    /// the shell keeps it in the desktop's slot as home.
    pub desktop: Option<&'static mut dyn desktop::Home>,
    /// The program's own corner pictures, in its own memory ([`Self::fits`]).
    pub shapes: Option<&'static Shapes>,
}

impl Opening {
    /// The sizes of the types the shell and a program share, then what the
    /// questions they pass by number are ([`wire::LANGUAGE`]).
    #[must_use]
    pub const fn layout() -> [u32; 8] {
        [
            core::mem::size_of::<Frame>() as u32,
            core::mem::size_of::<Ctx>() as u32,
            core::mem::size_of::<Event>() as u32,
            core::mem::size_of::<Fonts>() as u32,
            core::mem::size_of::<rp_draw::Cmd>() as u32,
            core::mem::size_of::<Look>() as u32,
            core::mem::size_of::<radio::Note>() as u32,
            wire::LANGUAGE,
        ]
    }

    /// An opening record for `today`.
    #[must_use]
    pub const fn new(today: i32) -> Self {
        Self {
            layout: Self::layout(),
            theirs: [0; 8],
            today,
            intent: 0,
            program: None,
            system: system::System::DEFAULT,
            desktop: None,
            shapes: None,
        }
    }

    /// Whether the shell's shapes are this program's; when not, the
    /// program's own are written for the shell to log. Its own corner
    /// pictures are handed over with them.
    pub fn fits(&mut self) -> bool {
        self.theirs = Self::layout();
        #[cfg(target_os = "none")]
        {
            static OWN: rp_hal_user::app::AppOnce<Shapes> = rp_hal_user::app::AppOnce::new();
            self.shapes = Some(OWN.get(Shapes::new));
        }
        self.layout == self.theirs
    }
}

/// A question an app puts to the network (the shell sends it over
/// whatever connection there is, one at a time): what, by name, and its
/// argument. The app names what it wants, never an address (security.md:
/// the relay, or later the device's own client, maps each name to a fixed
/// service).
#[derive(Clone, Copy, Debug)]
pub struct NetAsk {
    /// `ADDR` (address suggestions), `RATES` (money), `ICAL` (a calendar
    /// link by its number).
    pub what: &'static [u8],
    /// Its argument: the typed text, a number.
    pub arg: Text<64>,
}

/// The body of a failed answer ([`Program::net_answer`] `ok` false) when
/// there was no link at all: the question was never sent. The shell holds
/// the app's next question and sends it when the link comes back, so an
/// app can ask again at once and be answered then (Contacts' map, R398);
/// any other failure (the service refused, no answer in time) comes with
/// an empty body, and asking again at once would only fail again.
pub const NO_LINK: &[u8] = b"no link";

/// A map a program wants shown (Contacts' address: contacts-rule0.md
/// "Where they are"): the radar's own map (docs/design/radar-maps.md: the
/// layers the dock's relay draws from Natural Earth, coloured on the device
/// in the look shown, kept on the card), centred on a place. The shell
/// lends it back as a picture of [`kit::MAP_PIC`]'s size
/// ([`Program::map_answer`]); the place is at its middle, to within a
/// pixel (the map's key is in thousandths of a degree, ~100 m, a pixel at
/// zoom 10).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MapAsk {
    /// Latitude, millionths of a degree.
    pub lat: i32,
    /// Longitude, millionths of a degree.
    pub lon: i32,
    /// The map's zoom (web Mercator: 10 is ~50 km across the picture at
    /// mid-latitudes; the relay draws 3-10,
    /// street tiles 11-16, their place to a pixel: R477).
    pub zoom: u8,
}

/// [`Opening::intent`]: start something new at once.
pub const INTENT_NEW: u8 = 1;
/// [`Opening::intent`]: Settings opened on its Wallpaper page (a
/// desktop's "Change wallpaper...", [`system::Place::Wallpaper`]).
pub const INTENT_WALLPAPER: u8 = 2;
/// [`Opening::intent`]: an app opened on its own settings page (Settings'
/// YOUR APPS, [`system::Place::AppSettings`]; One Settings, R586).
pub const INTENT_SETTINGS: u8 = 3;
/// [`Opening::intent`]: Wireless opened on its Bluetooth page
/// ([`system::Place::Bluetooth`]).
pub const INTENT_BLUETOOTH: u8 = 4;
/// [`Opening::intent`]: Settings opened on its Sounds & notifications page
/// ([`system::Place::Sounds`]: the title bar's volume sheet's SETTINGS,
/// R781).
pub const INTENT_SOUNDS: u8 = 5;
/// [`Opening::intent`]: Music opened on its library
/// ([`system::Place::MusicLibrary`]: the Music card's LIBRARY, R813).
pub const INTENT_LIBRARY: u8 = 6;
/// [`Opening::intent`]: Music opened on Radio's dial
/// ([`system::Place::MusicRadio`]: the Music card's STATIONS, R1060).
pub const INTENT_RADIO: u8 = 7;
/// [`Opening::intent`]: Settings opened on its Clock & alarms page
/// ([`system::Place::Clock`]: the Agenda page's clock).
pub const INTENT_CLOCK: u8 = 8;
/// [`Opening::intent`]: an app opened on the one file File Explorer handed
/// over (ADR-0045 rule 7): it reads it as number [`door::HANDED`] of its own
/// kind.
pub const INTENT_FILE: u8 = 9;
/// [`Opening::intent`]: the ring's pages program opened on page `n`
/// (`INTENT_PAGE + n`: 0 Games..= 6 System, docs/design/spb-pages.md
/// SPB-7f).
pub const INTENT_PAGE: u8 = 16;
/// [`Opening::intent`]: the pages program as app `n`'s empty window
/// (`INTENT_EMPTY + n`, [`system::APPS`]), never shown itself: its card in
/// the open apps until the app's own picture is there (finding 20).
pub const INTENT_EMPTY: u8 = INTENT_PAGE + system::RING_PAGES.len() as u8;
/// How many rows of its window hold the app's icon and name; what is under
/// them is every app's alike.
pub const EMPTY_HEAD: u16 = 80;
/// The ring's pages that show the radios or a connected device, a bit a
/// page (bit `n`: `INTENT_PAGE + n`): Games, Music and Videos (where the
/// sound goes) and System (its Wi-Fi and Bluetooth rows). The others are
/// drawn the same whatever the radios do (a test of the pages holds it to
/// that).
pub const RADIO_PAGES: u8 = 1 | 1 << 2 | 1 << 3 | 1 << 6;

/// Text written into a byte buffer with `write!` ([`Program::log`]'s
/// lines): no allocation, cut short rather than overrun.
pub struct Bytes<'a> {
    out: &'a mut [u8],
    n: usize,
}

impl<'a> Bytes<'a> {
    /// Writing from the start of `out`.
    pub const fn new(out: &'a mut [u8]) -> Self {
        Self { out, n: 0 }
    }

    /// The bytes written.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.n
    }

    /// Nothing written yet.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// `s` added, as much as fits.
    pub fn push(&mut self, s: &[u8]) {
        let k = s.len().min(self.out.len() - self.n);
        self.out[self.n..self.n + k].copy_from_slice(&s[..k]);
        self.n += k;
    }
}

impl core::fmt::Write for Bytes<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.push(s.as_bytes());
        Ok(())
    }
}

/// An app program.
pub trait Program {
    /// The name in the title bar.
    fn title(&self) -> &'static str;
    /// The softkeys' words (left, right); empty for none.
    fn softkeys(&self) -> (&'static str, &'static str);
    /// Draw the content area into `f` (the shell has drawn the bars, and
    /// the app's own window is under it: no wallpaper, R201).
    fn draw(&mut self, f: &mut Frame, cx: &Ctx);
    /// Answer an event.
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply;
    /// The app's accent (its window may be tinted by it); none by default.
    fn accent(&self) -> Option<Argb> {
        None
    }
    /// Whether the window shows the wallpaper behind its glass instead of
    /// its own backdrop: only where the wallpaper is what is being chosen
    /// (Settings' picker, the run of 2026-12-05). Every other app keeps
    /// its own window (R201).
    fn over_wallpaper(&self) -> bool {
        false
    }
    /// Whether what moves now moves by the clock ([`Ctx::ms`]: a list
    /// carried on by a flick, Music's record): the shell then steps it as
    /// often as the screen can show it (16 ms), not every 30 ms (R801: every
    /// flick and the hero ran at 33 fps at best, the loop idle a third of
    /// each frame). A motion counted in ticks says `false`, or it would run
    /// twice as fast.
    fn quick(&self) -> bool {
        false
    }
    /// Whether the program has the whole screen now (Videos' full screen,
    /// R1111): the shell draws nothing and hands it every touch, at the
    /// panel's own places, and every key, the soft keys too.
    fn whole(&self) -> bool {
        false
    }
    /// The panel's row the ring's film card begins on ([`system::FILM_CARD`])
    /// while a film may lie on it: whole on the screen and still. `None`:
    /// no film's place now.
    fn film_at(&self) -> Option<u16> {
        None
    }
    /// Whether the stylus writes or draws in it now (Notes' ink): each touch
    /// is a stroke of its own however soon it follows the last, where
    /// everywhere else the shell joins a stroke the panel broke (R1239).
    fn written_on(&self) -> bool {
        false
    }
    /// Whether the program shows the radios' steps itself (the Wireless
    /// app: "looking" and pairing on its own rows), so the OS's toast
    /// doesn't say them twice over its list (R757: kit os-0026's toast
    /// lay over the Bluetooth page for a whole search, and every frame of
    /// it went by the 2D path; iOS and Android raise none in their
    /// Bluetooth settings).
    fn shows_radios(&self) -> bool {
        false
    }
    /// What the frame last drawn was of a motion the program paces itself
    /// (the Music app's lyrics, R1064): the image grades it.
    fn paced(&self) -> Paced {
        Paced::NONE
    }
    /// The keyboard to show (docked above the softkeys, 208 px), if a
    /// field is being typed, and up to three suggestions for its strip.
    fn keyboard(&self) -> Option<Field> {
        None
    }
    /// Whether the keyboard's last key moves on to another field (the
    /// shell labels it NEXT) rather than finishing (DONE). R410: Contacts'
    /// DONE on a phone's label moved to its number and kept nothing, so
    /// the first presses didn't save.
    fn keyboard_next(&self) -> bool {
        false
    }
    /// What the program did with the event just sent, when it is worth a
    /// run-log line (the keyboard's DONE: "kept Ada Kit", or why not),
    /// written into `out`; how many bytes (0: nothing to say). Asked once,
    /// right after the event. R416: the DONE left no line saying whether a
    /// keep was even tried.
    fn log(&mut self, out: &mut [u8]) -> usize {
        let _ = out;
        0
    }
    /// A tone to play now (its index in `rp_audio::chime::TONES`: a
    /// Settings page's Sound row tapped, R411 "tap to hear"), taken.
    fn sound(&mut self) -> Option<u8> {
        None
    }
    /// The keyboard strip's suggestions for the field being typed.
    fn suggestions(&self) -> [&[u8]; 3] {
        [&[], &[], &[]]
    }
    /// Whether the next letter typed is a capital (the app knows where its
    /// caret is: a sentence's start), when the app says; `None` leaves it
    /// to the keyboard's own rule.
    fn caps(&self) -> Option<bool> {
        None
    }
    /// A change to the system's settings the program asks for, taken
    /// (Settings' pages: the desktop, the wallpaper, the glass); the shell
    /// checks it ([`system::System::with`]) and answers with a Tick.
    fn change(&mut self) -> Option<system::Change> {
        None
    }
    /// The system's settings changed (answered after [`Program::change`],
    /// or changed elsewhere): the program's page shows them.
    fn system(&mut self, s: &system::System) -> Reply {
        let _ = s;
        Reply::Nothing
    }
    /// Opened again while it was kept warm (R779 M5: left, its memory and
    /// pictures as they were, nothing of it running): whether it carries
    /// on where it was with `intent` ([`Opening::intent`]). By default only
    /// a plain opening (`0`) does; an opening for something (a new note, a
    /// settings page, a page of the ring) loads the program fresh, as
    /// before, unless the program takes the intent here itself. The shell
    /// sends the settings as they are now ([`Program::system`]) after a yes.
    fn reopen(&mut self, intent: u8) -> bool {
        intent == 0
    }
    /// What the app asks of the radios, if anything (taken: the shell
    /// hands it to the OS's radio service after each event).
    fn radio_ask(&mut self) -> Option<radio::Ask> {
        None
    }
    /// What the radios say (a device found, a pairing's end, the
    /// generator's bytes).
    fn radio(&mut self, _n: radio::Note, _cx: &Ctx) -> Reply {
        Reply::Nothing
    }
    /// A question for the network, if the app has one (taken: asked once).
    fn net_ask(&mut self) -> Option<NetAsk> {
        None
    }
    /// The answer to the app's last question (`ok` false: no connection or
    /// the service refused; the body [`NO_LINK`] when there was no link).
    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        let _ = (ok, body, cx);
        Reply::Nothing
    }
    /// The map the app wants on screen now, if any (asked again whenever
    /// it changes: a place, a zoom).
    fn map_ask(&self) -> Option<MapAsk> {
        None
    }
    /// The map asked for, coloured in the look shown (again after a look
    /// change), or `None`: none can be had (no connection and none kept on
    /// the card, or the relay drew none). The picture is the app's until
    /// it closes (or the next answer replaces it).
    fn map_answer(&mut self, ask: MapAsk, map: Option<Pic>, cx: &Ctx) -> Reply {
        let _ = (ask, map, cx);
        Reply::Nothing
    }
    /// A question for the device's own card, if the app has one (taken):
    /// `CARDFILES` (the files of a kind: `vcf`, `ics`, `pic`, as "n|name"
    /// lines), `CARDFILE` ("n kind": file n's bytes), `CARDPUT` ("length
    /// name": the body, [`Program::net_body`], kept as the card's
    /// `RetroPane\name`). Answered through [`Program::net_answer`], as the
    /// network's are; the card needs no dock.
    fn card_ask(&mut self) -> Option<NetAsk> {
        None
    }
    /// Whether the app has a word for the music player now
    /// ([`Program::player_ask`]).
    fn player_waits(&self) -> bool {
        false
    }
    /// A word for the music player, taken (R1049): a key pressed, a queue,
    /// a station, or its state. A lane of its own: the OS takes it right
    /// after the event that made it, whatever moves on the screen, reads
    /// the card or waits on the network, and answers it through
    /// [`Program::net_answer`] before anything else is said to the app; a
    /// question of the app's already on its way goes on behind it.
    fn player_ask(&mut self) -> Option<NetAsk> {
        None
    }
    /// The body of the question in flight that sends one (the network's
    /// `PUT`, the card's `CARDPUT`): its bytes from `at` into `out`, how
    /// many (0: no more). Asked in order, `at` rising, so an app writes
    /// a file a piece at a time and never holds it whole.
    fn net_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        let _ = (at, out, cx);
        0
    }
}
