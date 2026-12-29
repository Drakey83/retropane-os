//! The desktop's role (docs/design/classic-desktop.md C1, F-D): the home,
//! the Start menu and the bars' art, held by the shell as one [`Home`] and
//! asked for by method, never by which desktop it is. Modern's is the
//! shell's own; every other desktop is its own program (C1: Classic's code
//! costs no RAM while Modern is up), loaded into the desktop's slot and
//! kept there while it is home, under the app open.
//!
//! Apps never see this: [`crate::Ctx`] has no field naming the desktop,
//! so no app can grow a second look (the ruling, 2026-10-30: every app
//! has one design, the same under either).
//!
//! Iterate, don't imitate (rule 0). Windows Mobile had one shell and its
//! "themes" only recoloured it; XP's Classic and Luna were skins over one
//! Explorer; an Android launcher is a whole app the system swaps and
//! restarts. Ours keeps the system (bars' words, status, the shade,
//! programs, Game Mode) in the shell and only what a desktop is (its
//! home, its Start, its bars' glass) in the desktop: a new desktop is a
//! program of a few methods, nothing restarts on a switch, and the shell's
//! promises (the clock, the softkeys, Start always reachable) hold under
//! any desktop because they are not the desktop's to keep.

use crate::system::Name;
use crate::{Ctx, Event, Field, Frame, NetAsk, Pic, Rect, Reply};

/// The most bytes a desktop keeps of its own arrangement with the
/// system's settings ([`Home::keep`]): Classic's five pages, every cell a
/// widget (R1146), are 387. The rest of the settings' sector is other
/// records' (`syscard.rs`).
pub const KEEP: usize = 392;

/// The weather now, for a desktop's widget (classic-desktop.md C5: a still
/// picture, redrawn only when this changes).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WeatherNow {
    /// The place's name.
    pub place: Name,
    /// The temperature now, in the user's units.
    pub temp: i16,
    /// The sky in words ("Partly cloudy").
    pub sky: Name,
    /// Today's high and low.
    pub high: i16,
    /// Today's low.
    pub low: i16,
    /// The weather's picture at the hero's size, if the store holds one.
    pub icon: Option<Pic>,
    /// The same picture at Hourly's size (160 px wide), for the large
    /// widget (R544, the run os-0008: the sky icon too small).
    pub big: Option<Pic>,
    /// Whether any forecast is in yet (none: the widget says so).
    pub known: bool,
}

impl WeatherNow {
    /// No forecast yet.
    pub const NONE: Self = Self {
        place: Name::of(b""),
        temp: 0,
        sky: Name::of(b""),
        high: 0,
        low: 0,
        icon: None,
        big: None,
        known: false,
    };
}

/// One program running (the task switcher's list, C10).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Running {
    /// Its title.
    pub name: Name,
    /// Its number ([`crate::system::APPS`]).
    pub app: u8,
    /// What it is on, under its name (empty: nothing to say).
    pub on: Name,
}

/// [`Reply::Stop`]: every app open.
pub const STOP_ALL: u8 = u8::MAX;

/// What the bars show this frame, for a desktop drawing its own bars'
/// glass under the shell's words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bars {
    /// The title bar.
    pub title: Rect,
    /// The softkey bar.
    pub softkeys: Rect,
    /// The Start menu is open (Start drawn in the blue glow).
    pub start_open: bool,
}

/// A desktop's Start menu once it is out: its glass.
pub const START: Rect = Rect::new(4, 38, 300, 556);

/// A desktop: what the home is.
pub trait Home {
    /// Its name (Settings' page, the run log).
    fn name(&self) -> &'static str;
    /// The home's softkeys (left, right).
    fn softkeys(&self) -> (&'static str, &'static str);
    /// The home drawn between the bars, over the wallpaper (the shell has
    /// drawn the wallpaper and will draw the bars' words over
    /// [`Home::bars`]).
    fn draw(&mut self, f: &mut Frame, cx: &Ctx);
    /// An event on the home (the pen between the bars, the D-pad, the
    /// softkeys).
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply;
    /// The Start menu drawn over whatever is up.
    fn start_draw(&mut self, f: &mut Frame, cx: &Ctx);
    /// An event while the Start menu is open: [`Reply::Close`] closes it,
    /// [`Reply::Open`] closes it and goes there.
    fn start_event(&mut self, e: Event, cx: &Ctx) -> Reply;
    /// The Start menu has just opened (its find line empty, its focus at
    /// the top). Under motion the shell sends [`Event::Tick`]s to
    /// [`Home::start_event`] from now (its slide in, C6's calm motion)
    /// until it answers with no [`Reply::Animate`].
    fn start_opened(&mut self) {}
    /// Whether someone is there to see it: the home is up, the screen is
    /// on, and it was touched within the living sky's own rest. Told as it
    /// changes; what moves or reads by itself waits while it is `false`.
    fn looked_at(&mut self, yes: bool) {
        let _ = yes;
    }
    /// The system's settings, when the desktop is loaded and after each
    /// change (its motion follows [`crate::system::System::motion`]).
    fn system(&mut self, s: &crate::system::System) {
        let _ = s;
    }
    /// The bars' glass, drawn before the shell's words on them; `false`
    /// leaves the shell's own (Modern's smoked glass).
    fn bars(&mut self, f: &mut Frame, b: Bars, cx: &Ctx) -> bool {
        let _ = (f, b, cx);
        false
    }
    /// The weather changed (the widget is redrawn only then).
    fn weather(&mut self, w: &WeatherNow) -> Reply {
        let _ = w;
        Reply::Nothing
    }
    /// The programs running, the last used first, as the user asks for them
    /// (C10) and again after a [`Reply::Stop`]: shown over the home until
    /// left. None: put away.
    fn running(&mut self, list: &[Running]) {
        let _ = list;
    }
    /// The keyboard to show while the Start menu's find line is typed.
    fn keyboard(&self) -> Option<Field> {
        None
    }
    /// Whether the living sky may show (Classic: never).
    fn sky(&self) -> bool {
        false
    }
    /// Whether it is sliding a page (the shell then steps it a frame at 60
    /// a second, not at 30).
    fn quick(&self) -> bool {
        false
    }
    /// When it next has something to show by itself, by the shell's clock
    /// ([`Ctx::ms`]): one [`Event::Tick`] comes then, and none before (a
    /// stopwatch's second; [`Reply::Wait`] is thirty ticks a second).
    fn next(&self) -> Option<u32> {
        None
    }
    /// The home's area: between the bars.
    fn area(&self) -> Rect {
        crate::CONTENT
    }
    /// A card question (as [`crate::Program::card_ask`]: the desktop's own
    /// pictures by `CARDPACK`), asked when no app is asking.
    fn card_ask(&mut self) -> Option<NetAsk> {
        None
    }
    /// The card's answer to [`Home::card_ask`].
    fn card_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        let _ = (ok, body, cx);
        Reply::Nothing
    }
    /// What the desktop asks of the radios (its Wireless widget's
    /// switches), taken after each of its events.
    fn radio_ask(&mut self) -> Option<crate::radio::Ask> {
        None
    }
    /// The desktop's own arrangement (its icons' order, sizes, widget),
    /// written into `out` ([`KEEP`] bytes): its length. Kept on the card
    /// with the system's settings whenever [`Home::kept_changed`] says.
    fn keep(&self, out: &mut [u8]) -> usize {
        let _ = out;
        0
    }
    /// The arrangement [`Home::keep`] wrote, at start (anything it can't
    /// read is ignored: the default arrangement stays).
    fn restore(&mut self, kept: &[u8]) {
        let _ = kept;
    }
    /// What it did since last asked, for the run log ([`crate::did`]): the
    /// bytes written.
    fn log(&mut self, out: &mut [u8]) -> usize {
        crate::did::say(out, 0)
    }
    /// Whether the arrangement changed since last asked (asked after each
    /// event).
    fn kept_changed(&mut self) -> bool {
        false
    }
    /// Where the press in progress opens when it lifts where it is, if
    /// anywhere (R779 M3b: the shell starts reading that app's program
    /// while the stylus is down). Never a guess: `None` unless the lift
    /// would open exactly this.
    fn press_opens(&self) -> Option<crate::system::Place> {
        None
    }
}
