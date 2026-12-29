//! Videos (R1111; the picks of 2026-12-25): the film edge to edge under the
//! band, its glass bar, the cards' other films under it; and the full
//! screen, the X51v held turned, under one glass bar. The film itself is
//! the shell's (`shell/player/src/film.rs`): this program draws round it
//! and says what is wanted (`CARDFILM ...`).
//!
//! Iterate, don't imitate (rule 0; docs/design/videos-rule0.md): Windows
//! Media Player 10 Mobile listed files in one screen and played in another,
//! with no controls in full screen; YouTube's and VLC's controls are drawn
//! again with every picture. Ours opens on the film last seen, held up
//! where it was left, one tap from playing; its bar is one picture the
//! display lays over the film, and only the strip a new time changes is
//! painted again. The keys, the D-pad and the stylus take one road through
//! one list of keys, on the page and turned.

#![no_std]
#![forbid(unsafe_code)]

use core::cell::RefCell;

use bar::{Bar, KEYS, Key as BarKey, Lay};
use films::{Film, Films, Known, Line, Phase, State};
use rp_app::kit::{self, DIM, TEXT, keep};
use rp_app::menu::{self, Menu, Setting};
use rp_app::scroll::{Answer, List};
use rp_app::system::{Change, System};
use rp_app::{Argb, Cmd, Ctx, Event, Frame, Key, NetAsk, Pic, Program, Rect, Reply, Text, W};

pub mod bar;
#[doc(hidden)]
pub mod films;

/// The film's window on the page; the shell lays the film in it
/// (`rp_player::film::lay`).
pub const FILM: Rect = Rect::new(0, kit::BAND_TOP + kit::TITLE_BAND, W, 270);
/// The bar under it, and the list's glass.
pub const BAR: Rect = Rect::new(8, FILM.y + FILM.h + 6, bar::PAGE.size.0, bar::PAGE.size.1);
const LIST: Rect = Rect::new(8, BAR.y + BAR.h + 6, W - 16, 132);
/// The list's window in it, and a row.
pub const VIEW: Rect = Rect::new(LIST.x, LIST.y, LIST.w, 2 * ROW);
/// The glass above the first row, and under the last.
const RIM: u16 = 2;
/// The height of a row.
pub const ROW: u16 = 64;
/// A film's small picture.
const SMALL: (u16, u16) = (96, 54);
/// Small pictures held: the rows on screen as they move, and a spare each
/// way.
const PICTURES: usize = 6;
/// The full screen's bar on the panel: the X51v held turned, the bar's row
/// `y` is the panel's column `388 + y`, its column `x` the row `627 - x`.
pub const FULL_AT: (u16, u16) = (388, 12);
const FULL_W: usize = bar::FULL.size.0 as usize;
const FULL_H: usize = bar::FULL.size.1 as usize;

/// The app's settings (`menu::load`), a byte each.
const SETTINGS: [Setting; 3] = [
    Setting {
        section: b"PLAYING",
        word: b"When a film ends",
        options: &[b"Stop", b"Play the next", b"Play it again"],
        tone: false,
    },
    Setting {
        section: b"FULL SCREEN",
        word: b"Films open",
        options: &[b"On the page", b"In full screen"],
        tone: false,
    },
    Setting {
        section: b"FULL SCREEN",
        word: b"Hide the controls after",
        options: &[b"3 seconds", b"5 seconds", b"10 seconds"],
        tone: false,
    },
];
/// The full screen's bar hides this long after the last touch or key (the
/// third setting's values).
const HIDE_MS: [u32; 3] = [3_000, 5_000, 10_000];
/// The page says why there is no full screen this long, over so many of the
/// film's rows.
const NOTE_MS: u32 = 6000;
const NOTE: u16 = 60;
/// The volume slider goes this long after it came up or a key moved it, and
/// after the stylus let it go; it fades in and out in so many ms.
const SOUND_MS: u32 = 3_000;
const LET_GO_MS: u32 = 1_000;
const FADE_MS: u32 = 200;
/// The stylus on the sound's key takes the slider with it past so many px.
const PULL: u16 = 6;
/// The film's lowest rows on the page the slider lies over: the display
/// shows the film over the page, so it is that much shorter meanwhile.
const FOOT: u16 = (FILM.y + FILM.h).wrapping_add_signed(-(BAR.y as i16) - bar::PAGE.level.1);
/// The film asked how it stands: while it plays or changes, and else.
const LOOK_MS: u32 = 200;
/// Left and right on the seek bar.
const STEP_MS: u32 = 10_000;

/// What the D-pad and the stylus reach.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spot {
    /// The band's three-dot key.
    More,
    /// The film itself.
    Film,
    /// A key of the bar.
    Bar(BarKey),
    /// A row of the list.
    Row(u8),
}

/// What is wanted of the player next, newest over older of its kind.
#[derive(Clone, Copy, Default)]
struct Wants {
    /// The film last seen opened again (or the one picked on the ring).
    last: bool,
    /// Film `n` opened, to play.
    open: Option<u8>,
    /// Played or held up.
    go: Option<bool>,
    seek: Option<u32>,
    full: Option<bool>,
    bar: Option<bool>,
}

/// A word to the player.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Say {
    Open(u8),
    Last,
    Full(bool),
    Bar(bool),
    Room(u16),
    Foot(u16),
    After(u8),
    Seek(u32),
    /// ... the stylus still on the bar.
    Drag(u32),
    Go(bool),
    State,
}

impl Say {
    fn words(self) -> Text<64> {
        let (word, n): (&[u8], u32) = match self {
            Self::Open(n) => (b"open ", n.into()),
            Self::Last => return Text::of(b"last"),
            Self::Full(on) => (b"full ", on.into()),
            Self::Bar(on) => (b"bar ", on.into()),
            Self::Room(rows) => (b"room ", rows.into()),
            Self::Foot(rows) => (b"foot ", rows.into()),
            Self::After(k) => (b"after ", k.into()),
            Self::Seek(ms) => (b"seek ", ms),
            Self::Drag(ms) => (b"drag ", ms),
            Self::Go(on) => (b"go ", on.into()),
            Self::State => return Text::of(b"state"),
        };
        Line::NEW.s(word).n(n).0
    }
}

/// A question out on the card's lane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Out {
    List(usize),
    Picture(u8),
    /// The bar's pixels, from this row of it.
    Bar,
}

/// The pictures this program made.
struct Made {
    bar: Option<Pic>,
    /// What the bar's picture shows, so it is painted once a change.
    shows: Option<Shows>,
    /// The volume slider's, and the volume and the step it shows.
    level: Option<Pic>,
    level_shows: (u8, u8),
    small: [Option<(u8, Pic)>; PICTURES],
    at: usize,
}

/// All that a bar's look depends on.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Shows {
    /// The volume slider over the bar (the full screen's).
    level: Option<(u8, u8)>,
    part: u16,
    playing: bool,
    words: [Text<8>; 2],
    ring: Option<BarKey>,
    name: Text<48>,
}

/// The volume slider while it is up (finding 15).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Sound {
    /// When it began to come up, and when it begins to go (ms).
    from: u32,
    until: u32,
    /// The stylus on it: where it took hold, and the volume there.
    grip: Option<(u16, u8)>,
}

/// The app.
pub struct Videos {
    films: Films,
    state: State,
    /// The state was asked for once: before that nothing is said to be
    /// missing.
    known: bool,
    wants: Wants,
    /// The player's lane has a question out.
    asked: bool,
    out: Option<Out>,
    looked: u32,
    /// When this program last heard of time (ms).
    ms: u32,
    focus: Option<Spot>,
    down: Option<Spot>,
    list: List,
    /// The place under the stylus on the seek bar, in thousandths.
    drag: Option<u16>,
    /// The film waits, told of a drag: it goes on at the next seek.
    held: bool,
    /// The volume slider, while it is up; the stylus down on the sound's key
    /// (where), which may pull it.
    sound: Option<Sound>,
    pull: Option<u16>,
    /// No fades (Settings' Movement).
    still: bool,
    /// Since when the page says why there is no full screen.
    noted: Option<u32>,
    volume: u8,
    change: Option<Change>,
    /// The full screen: its bar is up, and the last touch or key.
    full: bool,
    bar_up: bool,
    touched: u32,
    /// A touch that only brought the bar up: the rest of it does nothing.
    waking: bool,
    /// The three-dot menu, the Settings or About page shown.
    menu: Menu,
    page: Option<menu::Pick>,
    prefs: [u8; SETTINGS.len()],
    prefs_read: bool,
    set_rows: [Rect; SETTINGS.len()],
    set_focus: Option<usize>,
    /// The film's free rows ([`Videos::room`]) as last told.
    roomed: u16,
    /// And its rows under the slider.
    footed: u16,
    /// The setting for a film's end as last told: the player goes by it
    /// while this app is minimized and hears of no end.
    after: u8,
    made: RefCell<Made>,
    /// The full screen's bar as the display takes it, and what it shows;
    /// `dirty`: rows of the bar not sent yet.
    pixels: [u16; FULL_W * FULL_H],
    painted: Option<Shows>,
    dirty: Option<(u16, u16)>,
    sending: (u16, u16),
}

/// The app made in `slot` (the program's own memory).
#[inline(never)]
pub fn make_in(slot: &mut core::mem::MaybeUninit<Videos>, system: System) -> &mut Videos {
    rp_hal_mem::in_place!(slot, Videos {
        films: @with Films::make,
        state: State::NONE,
        known: false,
        wants: Wants { last: true, ..Wants::default() },
        asked: false,
        out: None,
        looked: 0,
        ms: 0,
        focus: None,
        down: None,
        list: List::new(),
        drag: None,
        held: false,
        sound: None,
        pull: None,
        still: false,
        noted: None,
        volume: if system.muted { 0 } else { system.volume },
        change: None,
        full: false,
        bar_up: false,
        touched: 0,
        waking: false,
        menu: Menu::new(),
        page: None,
        prefs: [0; SETTINGS.len()],
        prefs_read: false,
        set_rows: [Rect::new(0, 0, 0, 0); SETTINGS.len()],
        set_focus: None,
        roomed: FILM.h,
        footed: 0,
        after: 0,
        made: RefCell::new(Made {
            bar: None,
            shows: None,
            level: None,
            level_shows: (0, 0),
            small: [None; PICTURES],
            at: 0,
        }),
        pixels: @each 0,
        painted: None,
        dirty: None,
        sending: (0, 0),
    })
}

impl Videos {
    fn row_now(&self) -> Option<usize> {
        if self.state.phase == Phase::None {
            return None;
        }
        self.films.row_of(self.state.n)
    }

    /// The films under the bar: all but the one open, from the one after
    /// it round to the one before.
    fn others(&self) -> usize {
        self.films.n - usize::from(self.row_now().is_some())
    }

    fn other(&self, k: usize) -> Option<&Film> {
        let n = self.films.n;
        let at = self.row_now().map_or(k, |c| (c + 1 + k) % n.max(1));
        self.films.films[..n].get(at)
    }

    /// The film next to the one open that can be played, `on` or back.
    fn beside(&self, on: bool) -> Option<u8> {
        let count = self.others();
        (0..count)
            .filter_map(|k| self.other(if on { k } else { count - 1 - k }))
            .find(|f| !matches!(f.known, Known::No(_)))
            .map(|f| f.n)
    }

    /// Where the film is to be shown (ms): under the stylus at once.
    fn at(&self) -> u32 {
        match (self.drag, self.wants.seek) {
            (Some(part), _) => (u64::from(self.state.length) * u64::from(part) / 1000) as u32,
            (_, Some(to)) => to,
            _ => self.state.at,
        }
    }

    fn plays(&self) -> bool {
        self.wants
            .go
            .unwrap_or(matches!(self.state.phase, Phase::Playing | Phase::Opening))
    }

    /// Whether the film can be played, held up and sought in.
    fn on(&self) -> bool {
        !matches!(self.state.phase, Phase::None | Phase::Failed)
    }

    fn shows(&self, ring: Option<BarKey>) -> Shows {
        let (part, words) = if self.state.length > 0 {
            let at = self.at().min(self.state.length);
            let part = u64::from(at) * 1000 / u64::from(self.state.length);
            let time = |ms: u32| Line::NEW.time(ms / 1000).0;
            (part as u16, [time(at), time(self.state.length)])
        } else {
            (0, [Text::EMPTY; 2])
        };
        Shows {
            // (the page's is a picture of its own: `draw_level`)
            level: self
                .full
                .then(|| self.level_up())
                .flatten()
                .map(|up| (self.volume, up)),
            part,
            playing: self.plays(),
            words,
            ring,
            name: self
                .films
                .film(self.state.n)
                .map_or(Text::EMPTY, |f| f.name),
        }
    }

    fn go(&mut self) {
        if self.state.phase == Phase::None {
            self.wants.open = self.beside(true);
        } else if self.on() {
            self.wants.go = Some(!self.plays());
        }
    }

    fn open(&mut self, n: u8) {
        if self.films.film(n).is_some() {
            self.wants = Wants {
                open: Some(n),
                ..Wants::default()
            };
            (self.drag, self.sound) = (None, None);
            self.list.top();
            self.list.scroll.set(0);
        }
    }

    /// The next film down the list, when one ends (the setting): the last
    /// one ends there.
    fn play_next(&mut self) {
        let after = self.row_now().map_or(0, |r| r + 1);
        let next = self.films.films[..self.films.n]
            .iter()
            .skip(after)
            .find(|f| !matches!(f.known, Known::No(_)))
            .map(|f| f.n);
        if let Some(n) = next {
            self.open(n);
        }
    }

    fn seek_by(&mut self, on: bool) {
        if self.on() {
            let at = self.at();
            let to = if on {
                match self.state.length {
                    0 => at + STEP_MS,
                    l => (at + STEP_MS).min(l),
                }
            } else {
                at.saturating_sub(STEP_MS)
            };
            self.wants.seek = Some(to);
        }
    }

    /// The volume slider up (again: it begins to go anew), `grip`: held by
    /// the stylus.
    fn show_level(&mut self, grip: Option<(u16, u8)>) {
        let now = self.ms;
        // (caught as it goes: it comes back from there)
        let up = self.level_up().map_or(0, u32::from);
        self.sound = Some(Sound {
            from: now.wrapping_sub(FADE_MS * up / u32::from(bar::STEPS)),
            until: now.wrapping_add(SOUND_MS),
            grip,
        });
    }

    /// How far the slider is up, of [`bar::STEPS`]; `None`: it isn't, or has
    /// gone.
    fn level_up(&self) -> Option<u8> {
        let s = self.sound?;
        let all = bar::STEPS;
        let step = |ms: u32| (ms.min(FADE_MS) * u32::from(all) / FADE_MS) as u8;
        let past = self.ms.wrapping_sub(s.until);
        let going = s.grip.is_none() && past < u32::MAX / 2;
        match (self.still, going) {
            (true, true) => None,
            (true, false) => Some(all),
            (false, true) => (past < FADE_MS).then(|| all - step(past)),
            (false, false) => Some(step(self.ms.wrapping_sub(s.from))),
        }
    }

    /// Whether the slider is coming or going now.
    fn level_moves(&self) -> bool {
        self.level_up().is_some_and(|up| up < bar::STEPS)
    }

    /// The stylus on the slider or, from the sound's key, pulling it: `lay`
    /// the bar, (`x`, `y`) from its corner. `None`: not its event.
    fn level_pen(&mut self, lay: &Lay, e: Event, (x, y): (i16, i16)) -> Option<bool> {
        let at = x.max(0) as u16;
        match e {
            Event::PenDown { .. } => {
                self.pull = None;
                let on_key = |s: &Self| {
                    u16::try_from(y).is_ok_and(|y| x >= 0 && lay.at(at, y) == Some(BarKey::Sound))
                        && !s.menu.is_open()
                };
                if self.sound.is_some() {
                    if lay.on_level(x, y) {
                        let v = lay.level_at(at).unwrap_or(self.volume);
                        self.show_level(Some((at, v)));
                        self.set_volume(v);
                        (self.down, self.focus) = (None, None);
                        return Some(true);
                    }
                    // (its own key puts it away as it lifts)
                    if !on_key(self) {
                        self.sound = None;
                    }
                }
                if on_key(self) {
                    self.pull = Some(at);
                }
                None
            }
            Event::PenMove { .. } => {
                if let Some(from) = self.pull
                    && at.abs_diff(from) > PULL
                {
                    self.pull = None;
                    self.down = None;
                    self.show_level(Some((from, self.volume)));
                }
                let (from, v) = self.sound?.grip?;
                let long = i32::from(bar::LEVEL_LONG);
                let to = i32::from(v) + (i32::from(at) - i32::from(from)) * 100 / long;
                let to = to.clamp(0, 100) as u8;
                let news = to != self.volume;
                self.set_volume(to);
                Some(news)
            }
            Event::PenUp { .. } => {
                self.pull = None;
                let s = self.sound.as_mut()?;
                s.grip.take()?;
                s.until = self.ms.wrapping_add(LET_GO_MS);
                Some(true)
            }
            _ => None,
        }
    }

    fn set_volume(&mut self, v: u8) {
        if v != self.volume {
            self.volume = v;
            self.change = Some(Change::Volume(v));
        }
    }

    /// The seek bar taken at `part` of its length.
    fn seek_at(&mut self, part: u16) {
        self.drag = Some(part);
        if self.on() && self.state.length > 0 {
            // (of a length not known no place can be told: not the start)
            let to = u64::from(self.state.length) * u64::from(part) / 1000;
            self.wants.seek = Some(to as u32);
        }
    }

    /// The stylus off the seek bar: the film goes on from the very place
    /// (it waits while it is held). Whether it was on it.
    fn lift(&mut self) -> bool {
        let Some(part) = self.drag.take() else {
            return false;
        };
        if self.on() && self.state.length > 0 {
            let to = u64::from(self.state.length) * u64::from(part) / 1000;
            self.wants.seek = Some(to as u32);
        }
        true
    }

    fn set_full(&mut self, on: bool) {
        if on {
            if self.on() {
                self.begin_full();
            }
            return;
        }
        self.full = false;
        self.wants.full = Some(false);
        self.lift();
        (self.down, self.sound) = (None, None);
    }

    fn begin_full(&mut self) {
        self.full = true;
        self.noted = None;
        self.wants.full = Some(true);
        self.lift();
        (self.down, self.sound) = (None, None);
        (self.bar_up, self.touched) = (true, self.ms);
        self.wants.bar = Some(true);
        self.painted = None;
        self.focus = self.focus.map(|_| Spot::Bar(BarKey::Go));
    }

    /// What `spot` does, tapped or entered.
    fn act(&mut self, spot: Spot) {
        match spot {
            Spot::Film if self.on() => self.set_full(true),
            Spot::Film => {}
            Spot::More => self.menu.open(),
            Spot::Row(n) => {
                // (one refused is tried again, and the page says why not)
                if let Some(f) = self.films.film(n) {
                    let bad = matches!(f.known, Known::No(_));
                    self.open(n);
                    if self.prefs[1] == 1 && !bad {
                        self.begin_full();
                    }
                }
            }
            Spot::Bar(BarKey::Seek | BarKey::Go) => self.go(),
            Spot::Bar(BarKey::Back) => {
                if self.on() && self.at() > 3_000 {
                    self.wants.seek = Some(0);
                } else if let Some(n) = self.beside(false) {
                    self.open(n);
                }
            }
            Spot::Bar(BarKey::Next) => {
                if let Some(n) = self.beside(true) {
                    self.open(n);
                }
            }
            Spot::Bar(BarKey::Sound) => {
                if self.sound.take().is_none() {
                    self.show_level(None);
                }
            }
            Spot::Bar(BarKey::Whole) => self.set_full(!self.full),
        }
    }

    /// The D-pad's step, as the eye sees the bar: `false` when there is
    /// nothing that way.
    fn step(&mut self, k: Key) -> bool {
        let Some(at) = self.focus else {
            self.focus = Some(Spot::Bar(BarKey::Go));
            return true;
        };
        // The slider up: the arrows are the volume's (finding 15); up or
        // down leaves it.
        if self.sound.is_some() {
            if let Key::Left | Key::Right = k {
                let by = if k == Key::Right { 5 } else { -5 };
                let to = (i16::from(self.volume) + by).clamp(0, 100) as u8;
                self.show_level(None);
                self.set_volume(to);
                return true;
            }
            self.sound = None;
        }
        let row = |s: &Self, n: u8| (0..s.others()).find(|&k| s.other(k).is_some_and(|f| f.n == n));
        let to = match (at, k) {
            (Spot::Bar(BarKey::Seek), Key::Left | Key::Right) => {
                self.seek_by(k == Key::Right);
                return true;
            }
            (Spot::Bar(BarKey::Seek), Key::Up) if !self.full => Some(Spot::Film),
            (Spot::Film, Key::Up) => Some(Spot::More),
            (Spot::More, Key::Down) => Some(Spot::Film),
            (Spot::Film, Key::Down) => Some(Spot::Bar(BarKey::Seek)),
            (Spot::Bar(BarKey::Seek), Key::Down) => Some(Spot::Bar(BarKey::Go)),
            (Spot::Bar(key), Key::Left | Key::Right) => {
                let i = KEYS.iter().position(|&o| o == key).unwrap_or(0);
                let i = if k == Key::Right {
                    i + 1
                } else {
                    i.wrapping_sub(1)
                };
                // (at the end of the row the arrow is still the bar's)
                Some(Spot::Bar(KEYS.get(i).copied().unwrap_or(key)))
            }
            (Spot::Bar(key), Key::Up) if key != BarKey::Seek => Some(Spot::Bar(BarKey::Seek)),
            (Spot::Bar(_), Key::Down) if !self.full => {
                let first = (self.list.offset().max(0) as usize).div_ceil(ROW.into());
                self.other(first).map(|f| Spot::Row(f.n))
            }
            (Spot::Row(n), Key::Up | Key::Down) => match (row(self, n), k) {
                (Some(0) | None, Key::Up) => Some(Spot::Bar(BarKey::Go)),
                (Some(i), Key::Up) => self.other(i - 1).map(|f| Spot::Row(f.n)),
                (Some(i), _) if i + 1 < self.others() => self.other(i + 1).map(|f| Spot::Row(f.n)),
                _ => None,
            },
            _ => None,
        };
        let Some(to) = to else {
            return false;
        };
        if let Spot::Row(n) = to
            && let Some(i) = row(self, n)
        {
            let row = i32::from(ROW);
            self.list
                .show(i as i32 * row, row + 2 * i32::from(RIM), i32::from(VIEW.h));
        }
        self.focus = Some(to);
        true
    }

    /// The spot of the page under a touch.
    fn under(&self, x: u16, y: u16) -> Option<Spot> {
        if (BAR.y - bar::OVER..BAR.y).contains(&y) {
            return bar::PAGE.at(x.checked_sub(BAR.x)?, 0).map(Spot::Bar);
        }
        if FILM.contains_point(x, y) {
            return Some(Spot::Film);
        }
        if BAR.contains_point(x, y) {
            return bar::PAGE.at(x - BAR.x, y - BAR.y).map(Spot::Bar);
        }
        VIEW.contains_point(x, y).then_some(())?;
        let at = i32::from(y) - i32::from(VIEW.y + RIM) + self.list.offset();
        let k = usize::try_from(at).ok()? / usize::from(ROW);
        (k < self.others())
            .then(|| self.other(k))
            .flatten()
            .map(|f| Spot::Row(f.n))
    }

    /// The stylus on a bar (`lay`, the touch from its corner): the seek
    /// bar follows it, a key acts as it lifts.
    fn pen(&mut self, lay: &Lay, e: Event, at: Option<(u16, u16)>, spot: Option<Spot>) -> bool {
        match e {
            Event::PenDown { .. } => {
                self.down = spot;
                self.focus = None;
                if spot == Some(Spot::Bar(BarKey::Seek))
                    && let Some((x, _)) = at
                {
                    self.seek_at(lay.part(x));
                }
                spot.is_some()
            }
            Event::PenMove { .. } if self.drag.is_some() => {
                // (past the bar's ends or off it the drag goes on)
                if let Some((x, _)) = at {
                    let part = lay.part(x);
                    if self.drag != Some(part) {
                        self.seek_at(part);
                        return true;
                    }
                }
                false
            }
            Event::PenMove { .. } => {
                let off = self.down.is_some() && spot != self.down;
                if off {
                    self.down = None;
                }
                off
            }
            Event::PenUp { .. } => {
                let down = self.down.take();
                if self.lift() {
                    return true;
                }
                if let Some(s) = down.filter(|_| spot == down) {
                    self.act(s);
                }
                down.is_some()
            }
            _ => false,
        }
    }

    /// The Settings or About page: the film, not seen there, is held up.
    fn show(&mut self, page: menu::Pick) {
        self.page = Some(page);
        self.set_focus = None;
        if self.on() && self.plays() {
            self.wants.go = Some(false);
        }
    }

    /// Straight to the settings page (Settings' YOUR APPS opened it:
    /// [`rp_app::INTENT_SETTINGS`]); Back leaves it for the films.
    pub fn show_settings(&mut self) {
        self.show(menu::Pick::Settings);
    }

    /// The Settings and About pages' events: a row's tap steps it, kept at
    /// once; Back goes to the films.
    fn settings_event(&mut self, e: Event, cx: &Ctx) -> bool {
        let on = self.page == Some(menu::Pick::Settings);
        let at = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.page = None;
                return true;
            }
            Event::PenDown { .. } => return self.set_focus.take().is_some(),
            Event::PenUp { x, y } if on => (x, y),
            Event::Key(Key::Enter) if on => match self.set_focus {
                Some(k) => (self.set_rows[k].x + 4, self.set_rows[k].y + 4),
                None => return false,
            },
            Event::Key(k @ (Key::Down | Key::Up)) if on => {
                let last = SETTINGS.len() - 1;
                self.set_focus = Some(match (self.set_focus, k) {
                    (None, _) => 0,
                    (Some(f), Key::Down) => (f + 1).min(last),
                    (Some(f), _) => f.saturating_sub(1),
                });
                return true;
            }
            _ => return false,
        };
        let hit = menu::settings_tap(&SETTINGS, &mut self.prefs, &self.set_rows, at.0, at.1);
        if hit.is_some() {
            let _ = menu::save(cx, b"Videos", &self.prefs);
        }
        hit.is_some()
    }

    fn page_event(&mut self, e: Event, _cx: &Ctx) -> bool {
        match e {
            Event::PenDown { x, y } | Event::PenMove { x, y } | Event::PenUp { x, y } => {
                if let Event::PenDown { .. } = e {
                    // (a touch before it may have lifted off the page)
                    self.list.let_go(self.ms);
                    self.lift();
                }
                let listed = VIEW.contains_point(x, y) || self.list.scroll.held();
                let sounds = self.pull.is_some() || self.sound.is_some_and(|s| s.grip.is_some());
                if listed && self.drag.is_none() && !(sounds && !matches!(e, Event::PenDown { .. }))
                {
                    if let Event::PenDown { .. } = e {
                        self.sound = None;
                    }
                    match self.list.event(e, VIEW, self.ms) {
                        Answer::Moved => {
                            self.down = None;
                            return true;
                        }
                        Answer::Tap(x, _) => {
                            // (the list's own tap: its slop, not ours)
                            self.down = None;
                            let _ = x;
                            if let Event::PenUp { x, y } = e
                                && let Some(s) = self.under(x, y)
                            {
                                self.act(s);
                            }
                            return true;
                        }
                        Answer::Nothing | Answer::Not => {}
                    }
                    if let Event::PenDown { .. } = e {
                        self.focus = None;
                        self.down = self.under(x, y);
                        return self.down.is_some();
                    }
                    return false;
                }
                let off = (x as i16 - BAR.x as i16, y as i16 - BAR.y as i16);
                if let Some(drew) = self.level_pen(&bar::PAGE, e, off) {
                    return drew;
                }
                let at = (x.saturating_sub(BAR.x), y.saturating_sub(BAR.y));
                self.pen(&bar::PAGE, e, Some(at), self.under(x, y))
            }
            Event::Key(Key::SoftRight) => {
                self.set_full(true);
                true
            }
            Event::Key(Key::Enter) => match self.focus {
                Some(s) => {
                    self.act(s);
                    true
                }
                None => {
                    self.focus = Some(Spot::Bar(BarKey::Go));
                    true
                }
            },
            Event::Key(k @ (Key::Up | Key::Down | Key::Left | Key::Right)) => self.step(k),
            _ => false,
        }
    }

    /// The bar up, its time to hide begun again: whether it was down.
    fn wake(&mut self) -> bool {
        self.touched = self.ms;
        let was = self.bar_up;
        if !was {
            self.bar_up = true;
            self.wants.bar = Some(true);
        }
        !was
    }

    fn full_event(&mut self, e: Event) {
        match e {
            Event::PenDown { x, y } | Event::PenMove { x, y } | Event::PenUp { x, y } => {
                let begins = matches!(e, Event::PenDown { .. });
                if begins {
                    self.waking = self.wake();
                }
                self.touched = self.ms;
                if self.waking {
                    self.waking &= !matches!(e, Event::PenUp { .. });
                    return;
                }
                // As the X51v is held: across is up the panel.
                let (hx, hy) = (639 - i32::from(y.min(639)), i32::from(x));
                let off = (hx - i32::from(FULL_AT.1), hy - i32::from(FULL_AT.0));
                let at = (off.0.clamp(0, i32::from(u16::MAX)) as u16, off.1);
                let on_bar = off.1 >= -i32::from(bar::OVER);
                let near = (off.0 as i16, off.1 as i16);
                if self.level_pen(&bar::FULL, e, near).is_some() {
                    return;
                }
                let spot = u16::try_from(off.1.max(0))
                    .ok()
                    .filter(|_| on_bar && off.0 >= 0)
                    .and_then(|y| bar::FULL.at(at.0, y))
                    .map(Spot::Bar);
                let _ = self.pen(&bar::FULL, e, Some((at.0, 0)), spot);
                // A tap on the film puts the bar away.
                if begins && !on_bar && self.plays() {
                    self.hide();
                    self.waking = true;
                }
            }
            Event::Key(Key::SoftLeft | Key::SoftRight) => self.set_full(false),
            Event::Key(k) => {
                if self.wake() {
                    return;
                }
                // Turned with the picture.
                let k = match k {
                    Key::Left => Key::Up,
                    Key::Up => Key::Right,
                    Key::Right => Key::Down,
                    Key::Down => Key::Left,
                    k => k,
                };
                match (k, self.focus) {
                    (Key::Enter, Some(s)) => self.act(s),
                    (Key::Enter, None) => self.focus = Some(Spot::Bar(BarKey::Go)),
                    _ => {
                        self.step(k);
                    }
                }
            }
            _ => {}
        }
    }

    fn hide(&mut self) {
        self.bar_up = false;
        self.wants.bar = Some(false);
        self.sound = None;
    }

    /// The clock's step: whether what is shown changed.
    fn tick(&mut self) -> bool {
        if self.sound.is_some() {
            let up = self.level_up();
            if up.is_none() {
                self.sound = None;
            }
            // (its bar stays under it)
            self.touched = self.ms;
            if up.is_none() || !self.full && self.made.borrow().level_shows.1 != up.unwrap_or(0) {
                return true;
            }
        }
        if self
            .noted
            .is_some_and(|t| self.ms.wrapping_sub(t) > NOTE_MS)
        {
            self.noted = None;
            return true;
        }
        if self.full
            && self.bar_up
            && self.state.phase == Phase::Playing
            && self.drag.is_none()
            && self.ms.wrapping_sub(self.touched)
                > HIDE_MS[usize::from(self.prefs[2]).min(HIDE_MS.len() - 1)]
        {
            self.hide();
        }
        self.list.scroll.step(self.ms)
    }

    /// The full screen's bar painted again where it changed.
    fn paint(&mut self, cx: &Ctx) {
        let ring = match self.focus {
            Some(Spot::Bar(k)) => Some(k),
            _ => None,
        };
        let shows = self.shows(ring);
        if self.painted == Some(shows) || !(self.bar_up || self.painted.is_none()) {
            return;
        }
        let rows = match self.painted {
            Some(was) if (was.playing, was.ring, was.name) == (shows.playing, ring, shows.name) => {
                let s = bar::FULL.strip();
                if was.level == shows.level {
                    s
                } else {
                    0..s.end.max(bar::LEVEL.1)
                }
            }
            _ => 0..bar::FULL.size.1,
        };
        self.painted = Some(shows);
        let bar = bar_of(&bar::FULL, cx, &shows);
        let mut row = [0; FULL_W];
        for y in rows.clone() {
            bar.row(y, &mut row);
            for (x, &p) in row.iter().enumerate() {
                let up = FULL_W - 1 - x;
                self.pixels[up * FULL_H + usize::from(y)] = bar::sixteen(p, y, up as u16);
            }
        }
        self.dirty = Some(match self.dirty {
            Some((a, b)) => (a.min(rows.start), b.max(rows.end)),
            None => (rows.start, rows.end),
        });
    }

    /// The page's bar: its picture painted where it changed, and shown.
    fn draw_bar(&self, f: &mut Frame, cx: &Ctx) {
        let shows = self.shows(None);
        let mut m = self.made.borrow_mut();
        let Some(pics) = cx.pics else { return };
        let (w, h) = bar::PAGE.size;
        let live = m.bar.filter(|p| pics.is_live(*p));
        let (pic, was) = match live {
            Some(p) => (p, m.shows),
            None => match pics.alloc(w, h) {
                Some(p) => (p, None),
                None => return,
            },
        };
        m.bar = Some(pic);
        if was != Some(shows) {
            // (a picture once shown is final: its next is a new one there)
            let Some(pic) = (if was.is_some() {
                pics.renew(pic)
            } else {
                Some(pic)
            }) else {
                m.bar = None;
                return;
            };
            m.bar = Some(pic);
            m.shows = Some(shows);
            let rows = match was {
                Some(was) if was.playing == shows.playing => bar::PAGE.strip(),
                _ => 0..h,
            };
            let b = bar_of(&bar::PAGE, cx, &shows);
            pics.write(pic, |px| {
                let wide = usize::from(w);
                for y in rows.clone() {
                    let at = usize::from(y) * wide;
                    if let Some(out) = px.get_mut(at..at + wide) {
                        b.row(y, out);
                    }
                }
            });
            if rows.len() < usize::from(h) {
                pics.rows(pic, rows.start, rows.end);
            }
        }
        if let Some(pic) = m.bar {
            f.push(Cmd::Pic {
                x: BAR.x,
                y: BAR.y as i16,
                pic,
            });
        }
    }

    /// The volume slider over the page's bar and the film's lowest rows: a
    /// picture of its own, painted as it changes.
    fn draw_level(&self, f: &mut Frame, cx: &Ctx) {
        let mut m = self.made.borrow_mut();
        let Some(pics) = cx.pics else { return };
        let Some(up) = self.level_up() else {
            if let Some(p) = m.level.take() {
                pics.free(p);
            }
            m.level_shows = (0, 0);
            return;
        };
        let (w, h) = bar::LEVEL;
        let live = m.level.filter(|p| pics.is_live(*p));
        let shows = (self.volume, up);
        let pic = match live {
            Some(p) if m.level_shows == shows => Some(p),
            Some(p) => pics.renew(p),
            None => pics.alloc(w, h),
        };
        if (live.is_none() || m.level_shows != shows)
            && let Some(p) = pic
        {
            pics.write(p, |px| {
                for (y, out) in px.chunks_exact_mut(w.into()).take(h.into()).enumerate() {
                    bar::level_row(y as u16, out, cx.fonts, shows.0, up);
                }
            });
        }
        (m.level, m.level_shows) = (pic, shows);
        if let Some(pic) = pic {
            f.push(Cmd::Pic {
                x: BAR.x + bar::PAGE.level.0,
                y: BAR.y as i16 + bar::PAGE.level.1,
                pic,
            });
        }
    }

    fn draw_row(&self, f: &mut Frame, cx: &Ctx, k: usize, film: &Film) {
        let y = i32::from(VIEW.y + RIM) + k as i32 * i32::from(ROW) - self.list.offset();
        if !self.list.shows(VIEW, y, ROW.into()) {
            return;
        }
        let Ok(top) = u16::try_from(y) else { return };
        let r = Rect::new(LIST.x, top, LIST.w, ROW);
        if k > 0 {
            f.push(Cmd::Tint {
                r: Rect::new(r.x + 118, r.y, r.w - 130, 1),
                color: keep(0x40FF_FFFF),
            });
        }
        let spot = Spot::Row(film.n);
        if self.down == Some(spot) {
            kit::row_key(f, cx, r, kit::KeyState::Down);
        } else if self.focus == Some(spot) {
            kit::row_key(f, cx, r, kit::KeyState::On);
        }
        let p = Rect::new(r.x + 8, r.y + 5, SMALL.0, SMALL.1);
        let made = self.made.borrow();
        let small = made.small.iter().flatten().find(|s| s.0 == film.n);
        match small.filter(|s| cx.pics.is_some_and(|p| p.is_live(s.1))) {
            Some(&(_, pic)) => f.push(Cmd::Pic16 {
                x: p.x,
                y: p.y as i16,
                pic,
            }),
            // Nothing yet, or a film with none: a dark window, never a hole.
            None => f.push(Cmd::Fill {
                r: p,
                color: keep(0xFF0A_0C10),
            }),
        }
        f.push(Cmd::Outline {
            r: p,
            color: keep(0x90FF_FFFF),
        });
        let x = p.right() + 14;
        let room = r.right() - 70 - x;
        let bad = matches!(film.known, Known::No(_));
        let ink = if bad { DIM } else { TEXT };
        kit::fitted(f, x, r.y + 27, cx.fonts.ui, ink, film.name.get(), room);
        let label = cx.fonts.label;
        match film.known {
            Known::Plays((w, h), rate, secs) => {
                let l = Line::<40>::NEW.n(w.into()).s(b" x ").n(h.into());
                let l = if rate > 0 {
                    l.s(b", ").n(rate.into()).s(b" fps")
                } else {
                    l
                };
                kit::text(f, x, r.y + 48, label, DIM, l.0.get());
                let t = Line::<12>::NEW.time(secs);
                kit::right(f, r.right() - 14, r.y + 36, label, DIM, t.0.get());
            }
            Known::No(why) => {
                kit::fitted(f, x, r.y + 48, label, DIM, why.get(), r.right() - 14 - x);
            }
            Known::NotYet => {}
        }
    }

    fn draw_list(&mut self, f: &mut Frame, cx: &Ctx) {
        let count = self.others();
        let long = count as u16 * ROW + 2 * RIM;
        // Rows that all fit stand on the page's panel. More, and the glass
        // moves with them, so an edge fades to the page, not into the glass.
        let fits = long <= LIST.h;
        if fits {
            kit::panel(f, cx, LIST);
        }
        if count == 0 {
            let mid = LIST.y + LIST.h / 2 + 6;
            let words: &[u8] = match (self.films.looking || !self.films.read, self.films.n) {
                (true, _) => b"Looking for films on the cards",
                (_, 0) => b"Put AVI or MP4 films on the SD Card",
                _ => b"No other films on the cards",
            };
            kit::centred(f, LIST, mid, cx.fonts.ui, DIM, words);
            return;
        }
        if fits {
            self.list.fit(VIEW.h, VIEW.h);
            for k in 0..count {
                if let Some(film) = self.other(k) {
                    self.draw_row(f, cx, k, film);
                }
            }
            return;
        }
        self.list.fit(long, VIEW.h);
        let outer = self.list.window(f, VIEW);
        let top = i32::from(VIEW.y) - self.list.offset();
        kit::panel_at(f, cx, LIST.x, top, LIST.w, long);
        for k in 0..count {
            if let Some(film) = self.other(k) {
                self.draw_row(f, cx, k, film);
            }
        }
        self.list.close(f, cx, VIEW, outer);
    }

    /// The film's part of the page: black, the film's own plane over it;
    /// words where there is no film to see.
    fn draw_film(&self, f: &mut Frame, cx: &Ctx) {
        f.push(Cmd::Fill {
            r: FILM,
            color: keep(0xFF00_0000),
        });
        // Over the film's first rows, which it lends while the words stand.
        let mid = if self.noted.is_some() {
            FILM.y + 24
        } else {
            FILM.y + FILM.h / 2
        };
        let why = self.state.why.get();
        let (a, b): (&[u8], &[u8]) = match self.state.phase {
            _ if self.noted.is_some() => (why, b""),
            Phase::Failed => (b"This film can't be played", self.state.why.get()),
            Phase::None if self.films.read && !self.films.looking && self.films.n == 0 => {
                (b"No films on the cards", b"")
            }
            _ => return,
        };
        let pale = keep(0xFFF0_F2F4);
        kit::centred(f, FILM, mid, cx.fonts.ui, pale, a);
        kit::centred(f, FILM, mid + 26, cx.fonts.label, keep(0xFFB4_BCC8), b);
    }

    /// The small picture to ask for: a row's on the page now, else the
    /// ones it scrolls to next.
    fn small_wanted(&self) -> Option<u8> {
        let made = self.made.borrow();
        let first = (self.list.offset().max(0) as usize) / usize::from(ROW);
        (first..self.others().min(first + 4))
            .filter_map(|k| self.other(k))
            .find(|f| f.pictured && !made.small.iter().flatten().any(|s| s.0 == f.n))
            .map(|f| f.n)
    }

    fn small_came(&mut self, n: u8, body: &[u8], cx: &Ctx) {
        let bytes = usize::from(SMALL.0) * usize::from(SMALL.1) * 2;
        let shown = |s: &Self, n: u8| {
            let first = (s.list.offset().max(0) as usize) / usize::from(ROW);
            (first..first + 4).any(|k| s.other(k).is_some_and(|f| f.n == n))
        };
        // The next place not on the page.
        let mut at = self.made.borrow().at;
        for _ in 0..PICTURES {
            at = (at + 1) % PICTURES;
            let taken = self.made.borrow().small[at];
            if taken.is_none_or(|s| !shown(self, s.0)) {
                break;
            }
        }
        let mut m = self.made.borrow_mut();
        m.at = at;
        let made = (|| {
            let pics = cx.pics.filter(|_| body.len() == bytes)?;
            let pic = match m.small[at].filter(|s| pics.is_live(s.1)) {
                Some((_, old)) => {
                    pics.free(old);
                    pics.alloc(SMALL.0 / 2, SMALL.1)
                }
                None => pics.alloc(SMALL.0 / 2, SMALL.1),
            }?;
            pics.write(pic, |px| {
                for (p, b) in px.iter_mut().zip(body.as_chunks::<4>().0) {
                    *p = u32::from_le_bytes(*b);
                }
            });
            Some(pic)
        })();
        m.small[at] = made.map(|p| (n, p));
        drop(m);
        if made.is_none()
            && let Some(k) = self.films.row_of(n)
        {
            // Not asked for again: the dark window stays.
            self.films.films[k].pictured = false;
        }
    }

    /// The film's rows free of the menu or the pages over it, from its
    /// foot up: the film's plane lies over the page, so the shell cuts it.
    fn room(&self) -> u16 {
        if self.page.is_some() {
            0
        } else if self.menu.is_open() {
            FILM.bottom() - Menu::sheet(0).bottom()
        } else if self.noted.is_some() {
            FILM.h - NOTE
        } else {
            FILM.h
        }
    }

    /// The film's lowest rows the slider lies over, which it lends.
    fn foot(&self) -> u16 {
        if self.sound.is_some() && !self.full && self.page.is_none() {
            FOOT
        } else {
            0
        }
    }

    /// The next word to say, the order they are said in.
    fn next(&self) -> Option<Say> {
        let w = &self.wants;
        let room = self.room();
        let on = self.drag.is_some();
        let foot = self.foot();
        w.open
            .map(Say::Open)
            .or(w.last.then_some(Say::Last))
            .or(w.full.map(Say::Full))
            .or(w.bar.map(Say::Bar))
            .or((room != self.roomed).then_some(Say::Room(room)))
            .or((foot != self.footed).then_some(Say::Foot(foot)))
            .or(w.seek.map(if on { Say::Drag } else { Say::Seek }))
            // (however the drag ended: the film waits for this)
            .or((self.held && !on).then_some(Say::Seek(self.state.at)))
            .or(w.go.map(Say::Go))
            .or((self.prefs[0] != self.after).then_some(Say::After(self.prefs[0])))
            .or((self.ms.wrapping_sub(self.looked) >= LOOK_MS).then_some(Say::State))
    }

    /// Whether ticks are wanted: the film or the finder may move on.
    fn waits(&self) -> bool {
        self.full
            || self.sound.is_some()
            || self.noted.is_some()
            || self.films.looking
            || !self.known
            || self.asked
            || matches!(self.state.phase, Phase::Playing | Phase::Opening)
            || self.next().is_some_and(|w| w != Say::State)
    }

    fn reply(&self, tick: bool, drew: bool) -> Reply {
        if self.full {
            // The shell draws nothing under the full screen: only the bar.
            return Reply::Wait;
        }
        let r = if drew { Reply::Redraw } else { Reply::Nothing };
        let moves = self.list.moving() || self.level_moves();
        Reply::moving(tick, r, moves, self.waits())
    }
}

/// A bar that says `shows`.
fn bar_of<'a>(lay: &'static Lay, cx: &'a Ctx, shows: &'a Shows) -> Bar<'a> {
    Bar {
        lay,
        fonts: cx.fonts,
        part: shows.part,
        level: shows.level,
        playing: shows.playing,
        words: [shows.words[0].get(), shows.words[1].get()],
        name: shows.name.get(),
        ring: shows.ring,
    }
}

impl Program for Videos {
    fn title(&self) -> &'static str {
        "Videos"
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        let on = self.on() && self.page.is_none();
        ("Back", if on { "Full screen" } else { "" })
    }

    fn accent(&self) -> Option<Argb> {
        Some(kit::tint::NOTES)
    }

    fn quick(&self) -> bool {
        self.list.moving() || self.level_moves()
    }

    fn whole(&self) -> bool {
        self.full
    }

    fn reopen(&mut self, intent: u8) -> bool {
        self.wants = Wants {
            last: true,
            ..Wants::default()
        };
        (self.asked, self.out, self.known) = (false, None, false);
        (self.full, self.page) = (false, None);
        self.menu.close();
        // (the player may still have the slider's rows: told anew)
        (self.roomed, self.footed, self.after) = (FILM.h, u16::MAX, 0);
        (self.sound, self.pull) = (None, None);
        if intent == rp_app::INTENT_SETTINGS {
            self.show_settings();
        }
        matches!(intent, 0 | rp_app::INTENT_SETTINGS)
    }

    fn system(&mut self, s: &System) -> Reply {
        let v = if s.muted { 0 } else { s.volume };
        let news = v != self.volume && self.sound.is_some();
        self.volume = v;
        self.reply(false, news)
    }

    fn change(&mut self) -> Option<Change> {
        self.change.take()
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.ms = cx.ms;
        if !core::mem::replace(&mut self.prefs_read, true) {
            menu::load(cx, b"Videos", &mut self.prefs);
        }
        let tint = kit::tint::NOTES;
        match self.page {
            Some(menu::Pick::About) => {
                return menu::about(
                    f,
                    cx,
                    b"Videos",
                    tint,
                    &[
                        b"MPEG-4 films in AVI and MP4 files, up to 640 x 480",
                        b"Decoded by the X51v's own video chip",
                    ],
                );
            }
            Some(_) => {
                return menu::settings_page(
                    f,
                    cx,
                    b"Videos",
                    tint,
                    &SETTINGS,
                    &self.prefs,
                    self.set_focus,
                    &mut self.set_rows,
                );
            }
            None => {}
        }
        f.push(Cmd::Tint {
            r: rp_app::CONTENT,
            color: keep(0x5800_0000),
        });
        let mut said = Line::<96>::NEW;
        if self.on()
            && let Some(film) = self.films.film(self.state.n)
        {
            said = said.s(film.name.get());
            if self.state.length > 0 {
                said = said
                    .s(b", ")
                    .time(self.at() / 1000)
                    .s(b" of ")
                    .time(self.state.length / 1000);
            }
        }
        kit::large_title(f, cx, kit::BAND_TOP, b"Videos", said.0.get(), tint);
        self.draw_film(f, cx);
        self.draw_bar(f, cx);
        self.draw_list(f, cx);
        self.draw_level(f, cx);
        match self.focus {
            // (the film's plane lies over the page: the ring round it)
            Some(Spot::Film) => kit::focus_ring(f, FILM_RING),
            Some(Spot::More) => kit::focus_ring(f, menu::MORE),
            Some(Spot::Bar(k)) => {
                let r = bar::PAGE.rect(k);
                kit::focus_ring(f, Rect::new(BAR.x + r.x, BAR.y + r.y, r.w, r.h));
            }
            _ => {}
        }
        self.menu.key(f, cx);
        self.menu.draw(f, cx, &[], b"Videos");
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.ms = cx.ms;
        self.still = !cx.motion.moves(rp_app::system::Cause::Hand);
        let tick = e == Event::Tick;
        if self.full {
            if tick {
                self.tick();
            } else {
                self.full_event(e);
            }
            if self.full {
                self.paint(cx);
                return Reply::Wait;
            }
            // Out of it: the page again.
            return self.reply(false, true);
        }
        if self.page.is_some() && !tick {
            let drew = self.settings_event(e, cx);
            return self.reply(false, drew);
        }
        if e == Event::Key(Key::SoftLeft) && !self.menu.is_open() {
            return Reply::Close;
        }
        let drew = if tick {
            self.tick()
        } else {
            match self.menu.event(e) {
                menu::Answer::Not => self.page_event(e, cx),
                menu::Answer::Nothing => false,
                menu::Answer::Redraw => {
                    self.sound = None;
                    true
                }
                menu::Answer::Picked(p) => {
                    self.show(p);
                    true
                }
            }
        };
        if self.full {
            self.paint(cx);
        }
        self.reply(tick, drew)
    }

    fn player_waits(&self) -> bool {
        !self.asked && self.next().is_some()
    }

    fn player_ask(&mut self) -> Option<NetAsk> {
        if self.asked {
            return None;
        }
        let say = self.next()?;
        let w = &mut self.wants;
        match say {
            // (a film opened is the last one's place taken)
            Say::Open(_) => (w.open, w.last, self.held) = (None, false, false),
            Say::Last => w.last = false,
            Say::Full(_) => w.full = None,
            Say::Bar(_) => w.bar = None,
            Say::Room(r) => self.roomed = r,
            Say::Foot(r) => self.footed = r,
            Say::After(k) => self.after = k,
            Say::Seek(_) | Say::Drag(_) => {
                w.seek = None;
                self.held = matches!(say, Say::Drag(_));
            }
            Say::Go(_) => w.go = None,
            Say::State => {}
        }
        let arg = say.words();
        self.asked = true;
        self.looked = self.ms;
        Some(NetAsk {
            what: b"CARDFILM",
            arg,
        })
    }

    fn card_ask(&mut self) -> Option<NetAsk> {
        if self.out.is_some() {
            return None;
        }
        // The bar first: it follows a finger.
        if self.full
            && let Some(rows) = self.dirty.take()
        {
            self.sending = rows;
            self.out = Some(Out::Bar);
            let arg = Line::NEW.n(rows.0.into()).s(b" ").n(rows.1.into()).0;
            return Some(NetAsk {
                what: b"CARDFILMBAR",
                arg,
            });
        }
        if let Some(from) = self.films.wants() {
            self.out = Some(Out::List(from));
            return Some(NetAsk {
                what: b"CARDFILMS",
                arg: Line::NEW.n(from as u32).0,
            });
        }
        if self.full {
            return None;
        }
        let n = self.small_wanted()?;
        self.out = Some(Out::Picture(n));
        Some(NetAsk {
            what: b"CARDFILMPIC",
            arg: Line::NEW.n(n.into()).0,
        })
    }

    /// The bar's rows asked for, a panel row at a time: each bar row is a
    /// column of the panel.
    fn net_body(&mut self, at: usize, out: &mut [u8], _cx: &Ctx) -> usize {
        let (a, b) = (usize::from(self.sending.0), usize::from(self.sending.1));
        let wide = b - a;
        let all = wide * FULL_W;
        let n = (out.len() / 2).min(all.saturating_sub(at / 2));
        for (k, o) in out[..2 * n].as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let i = at / 2 + k;
            let p = self.pixels[i / wide * FULL_H + a + i % wide];
            *o = p.to_le_bytes();
        }
        2 * n
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        self.ms = cx.ms;
        // The player's answer comes before anything else is said.
        if core::mem::take(&mut self.asked) {
            let was = (self.state, self.known);
            let Some(s) = State::read(body).filter(|_| ok) else {
                self.known = true;
                return self.reply(false, false);
            };
            self.known = true;
            self.films.at_version(s.version);
            self.state = s;
            if s.phase == Phase::Over && was.0.phase == Phase::Playing {
                match self.prefs[0] {
                    1 => self.play_next(),
                    2 => (self.wants.seek, self.wants.go) = (Some(0), Some(true)),
                    _ => {}
                }
            }
            if self.full && !s.full && self.wants.full.is_none() {
                // The shell took the screen back (an alert, a game), or
                // has none to give: then it says why, and the film plays on.
                self.full = false;
                self.noted =
                    (s.phase != Phase::Failed && !s.why.get().is_empty()).then_some(self.ms);
                return self.reply(false, true);
            }
            if self.full {
                self.paint(cx);
            }
            let same = State {
                at: s.at / 1000,
                ..s
            } == State {
                at: was.0.at / 1000,
                ..was.0
            };
            return self.reply(false, !(same && was.1));
        }
        match self.out.take() {
            Some(Out::List(from)) => {
                if ok {
                    self.films.take(from, body);
                } else {
                    self.films.failed();
                }
                self.reply(false, true)
            }
            Some(Out::Picture(n)) => {
                self.small_came(n, if ok { body } else { &[] }, cx);
                self.reply(false, true)
            }
            Some(Out::Bar) => {
                // (no plane for it yet: sent again)
                if !ok || !body.is_empty() {
                    let (a, b) = self.sending;
                    self.dirty = Some(self.dirty.map_or((a, b), |d| (d.0.min(a), d.1.max(b))));
                }
                self.reply(false, false)
            }
            None => self.reply(false, false),
        }
    }
}

/// The ring on the film, inside its window's edge.
const FILM_RING: Rect = Rect::new(FILM.x + 2, FILM.y + 2, FILM.w - 4, FILM.h - 4);

#[cfg(test)]
mod tests;
