//! What a widget is and how each is drawn (R1146,
//! docs/design/arrange-and-widgets.md): a kind, the sizes it comes in,
//! what it opens and what it needs.
//!
//! Iterate, don't imitate (rule 0): each Vista gadget was a web page
//! running its own script all the time, and Microsoft withdrew them all
//! for that hole. Ours are drawn by the desktop itself from what the OS
//! already knows, in the few sizes each was drawn for, and only when a
//! value on the screen has changed.

use crate::grid::{Size, WIDGET};
use crate::{DEG, WHITE, WX_SIDE, music};
use rp_app::desktop::WeatherNow;
use rp_app::dial::{CLOCK, GAUGE};
use rp_app::dials::{Dials, Space};
use rp_app::kit::{self, DIM, KeyState, TEXT};
use rp_app::system::Place;
use rp_app::{Argb, Cmd, Ctx, Frame, Now, Pic, Rect, Text};
use rp_pim::store::tag;

/// A widget's kind, as kept.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    Weather = 0,
    Music = 1,
    Next = 2,
    Tasks = 3,
    Owner = 4,
    Clock = 5,
    Calendar = 6,
    Notes = 7,
    Contacts = 8,
    Timer = 9,
    Battery = 10,
    Memory = 11,
    Storage = 12,
    Wireless = 13,
    Puzzle = 14,
    Slides = 15,
    Stopwatch = 16,
    Game = 17,
    Radar = 18,
    Radio = 19,
}

impl Kind {
    /// Every kind, as the gallery shows them.
    pub const ALL: [Self; 20] = [
        Self::Clock,
        Self::Calendar,
        Self::Weather,
        Self::Music,
        Self::Next,
        Self::Tasks,
        Self::Notes,
        Self::Contacts,
        Self::Timer,
        Self::Stopwatch,
        Self::Battery,
        Self::Memory,
        Self::Storage,
        Self::Wireless,
        Self::Puzzle,
        Self::Slides,
        Self::Game,
        Self::Radar,
        Self::Radio,
        Self::Owner,
    ];

    /// A page's thing `id`, if it is a widget there is.
    #[must_use]
    pub fn of(id: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Its [`crate::grid::Tile::id`].
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8 | WIDGET
    }

    /// Its name.
    #[must_use]
    pub const fn name(self) -> &'static [u8] {
        match self {
            Self::Weather => b"Weather",
            Self::Music => b"Music",
            Self::Next => b"Next up",
            Self::Tasks => b"Tasks due",
            Self::Owner => b"Owner",
            Self::Clock => b"Clock",
            Self::Calendar => b"Calendar",
            Self::Notes => b"Notes",
            Self::Contacts => b"Favorite contacts",
            Self::Timer => b"Timer",
            Self::Battery => b"Battery",
            Self::Memory => b"Memory",
            Self::Storage => b"Storage",
            Self::Wireless => b"Wireless",
            Self::Puzzle => b"Picture puzzle",
            Self::Slides => b"Slide show",
            Self::Stopwatch => b"Stopwatch",
            Self::Game => b"Game",
            Self::Radar => b"Radar",
            Self::Radio => b"Radio",
        }
    }

    /// The sizes it was drawn for, smallest first. Every kind has
    /// [`Size::Small`]: the gallery shows that one.
    #[must_use]
    pub const fn sizes(self) -> &'static [Size] {
        match self {
            Self::Weather => &[Size::One, Size::Strip, Size::Small, Size::Wide],
            Self::Music => &[Size::Strip, Size::Small],
            Self::Contacts => &[Size::Strip, Size::Small],
            Self::Notes | Self::Slides => &[Size::Small, Size::Wide],
            // (the hour needs the width)
            Self::Radar => &[Size::Wide],
            Self::Timer
            | Self::Wireless
            | Self::Puzzle
            | Self::Stopwatch
            | Self::Game
            | Self::Radio => &[Size::Small],
            _ => &[Size::One, Size::Small],
        }
    }

    /// The ways it can be shown (its options window), the first a new
    /// one's; none where there is only the one.
    #[must_use]
    pub const fn ways(self) -> &'static [&'static [u8]] {
        match self {
            Self::Clock => &[b"Dial", b"Digits"],
            Self::Calendar => &[b"Month", b"Day"],
            Self::Battery | Self::Memory | Self::Storage => &[b"Gauge", b"Digits"],
            Self::Notes => &[b"Newest", b"Pinned"],
            Self::Slides => &[b"By the hour", b"By the day"],
            _ => &[],
        }
    }

    /// Its own keys, for the D-pad: how many.
    #[must_use]
    pub const fn keys(self) -> u8 {
        match self {
            Self::Music | Self::Timer | Self::Radio => 3,
            Self::Wireless | Self::Stopwatch | Self::Game => 2,
            Self::Radar => 1,
            Self::Puzzle => 10,
            _ => 0,
        }
    }

    /// What it can't do without.
    #[must_use]
    pub const fn needs(self) -> &'static [u8] {
        match self {
            Self::Weather | Self::Radar | Self::Radio => b"Needs a network",
            Self::Music => b"Needs songs",
            Self::Storage => b"Needs an SD card",
            Self::Slides => b"Needs pictures",
            Self::Game => b"Needs a game",
            _ => b"Needs nothing",
        }
    }

    /// Where a tap goes.
    #[must_use]
    pub const fn opens(self) -> Place {
        match self {
            Self::Weather => Place::Weather,
            Self::Radar => Place::WeatherRadar,
            Self::Radio => Place::MusicRadio,
            Self::Music => Place::Page(rp_app::system::PAGE_MUSIC),
            Self::Slides => Place::Page(rp_app::system::PAGE_PICTURES),
            Self::Game => Place::Page(rp_app::system::PAGE_GAMES),
            Self::Next | Self::Calendar => Place::App(0),
            Self::Tasks => Place::App(2),
            Self::Contacts => Place::App(1),
            Self::Notes => Place::App(3),
            Self::Wireless => Place::App(rp_app::system::WIRELESS),
            _ => Place::App(5),
        }
    }

    /// Whether it shows the organizer's [`Glance`].
    #[must_use]
    pub const fn glances(self) -> bool {
        matches!(
            self,
            Self::Next | Self::Tasks | Self::Owner | Self::Notes | Self::Contacts | Self::Timer
        )
    }

    /// How often what it shows can change by itself: at the minute, at
    /// midnight, or (`None`) only as its facts do.
    #[must_use]
    pub const fn ages(self, was: Now, now: Now) -> bool {
        match self {
            Self::Clock | Self::Timer => was.minute != now.minute,
            Self::Calendar | Self::Weather => was.day != now.day,
            _ => false,
        }
    }
}

/// A size's word on the gallery's keys.
#[must_use]
pub const fn size_word(s: Size) -> &'static [u8] {
    match s {
        Size::One => b"Tile",
        Size::Strip => b"Strip",
        Size::Small => b"Small",
        Size::Wide => b"Wide",
        Size::Large => b"Large",
    }
}

/// A line of the organizer's words, cut to 40 bytes.
pub type Line = ([u8; 40], u8);

fn line(l: &Line) -> &[u8] {
    &l.0[..usize::from(l.1)]
}

/// What the organizer's widgets show, read at a draw (and on each minute,
/// compared, so the desktop draws only when one has changed).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Glance {
    /// The store read (false while the card is still being read).
    pub ready: bool,
    /// The next two appointments still to come today: each its key (0 all
    /// day, else its minute plus one) and title.
    pub next: [Option<(u16, Line)>; 2],
    /// Tasks due today or before, how many of them late, the first titles.
    pub due: u8,
    pub late: u8,
    pub first: [Line; 3],
    /// The owner's name (Settings > Owner).
    pub owner: Line,
    /// The newest note's first lines, and the newest pinned one's.
    pub notes: [[Line; 5]; 2],
    /// The first four favorite contacts' names.
    pub people: [Line; 4],
    /// When the timer rings, minutes from 1970.
    pub timer: Option<u32>,
}

/// Now, in minutes from 1970.
#[must_use]
pub fn minutes(now: Now) -> u32 {
    rp_pim::date::start_of(now.day) + u32::from(now.minute)
}

impl Glance {
    pub const NONE: Self = Self {
        ready: false,
        next: [None; 2],
        due: 0,
        late: 0,
        first: [([0; 40], 0); 3],
        owner: ([0; 40], 0),
        notes: [[([0; 40], 0); 5]; 2],
        people: [([0; 40], 0); 4],
        timer: None,
    };

    /// `s` cut to 40 bytes, kept.
    fn keep(s: &[u8]) -> Line {
        let mut b = [0u8; 40];
        let n = s.len().min(40);
        b[..n].copy_from_slice(&s[..n]);
        (b, n as u8)
    }

    /// Today's from the organizer: the next appointments (private ones by
    /// their kind, as everywhere outside their app), the tasks due, the
    /// owner's name.
    pub fn read(cx: &Ctx) -> Self {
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
        rp_pim::agenda::each(s, cx.now.day, now, cx.utc_offset, |o| {
            if o.off != 0 || o.ended(now) {
                return;
            }
            // An all-day one counts only while nothing timed is left.
            let key = o.at.map_or(0, |a| a + 1);
            let before = |b: &Option<(u16, Line)>| match b {
                None => true,
                Some((k, _)) => (*k == 0 && key > 0) || (key > 0 && key < *k),
            };
            if before(&g.next[0]) {
                g.next = [Some((key, Self::keep(o.title))), g.next[0]];
            } else if before(&g.next[1]) {
                g.next[1] = Some((key, Self::keep(o.title)));
            }
        });
        rp_pim::agenda::due(s, cx.now.day, |_, title, late| {
            if let Some(l) = g.first.get_mut(usize::from(g.due)) {
                *l = Self::keep(title);
            }
            g.due = g.due.saturating_add(1);
            g.late = g.late.saturating_add(u8::from(late));
        });
        g.timer = rp_pim::alarm::timer(s, minutes(cx.now));
        // The newest note, and the newest pinned.
        let mut at = [None::<u32>; 2];
        for n in s.all(rp_pim::store::Kind::Note) {
            let changed = n.num(tag::CHANGED).unwrap_or(0);
            let pinned = n.num(tag::PINNED) == Some(1);
            for (k, at) in at.iter_mut().enumerate() {
                if (k == 0 || pinned) && at.is_none_or(|a| changed > a) {
                    *at = Some(changed);
                    g.notes[k] = Self::lines(&n);
                }
            }
        }
        let mut k = 0;
        for c in s.all(rp_pim::store::Kind::Contact) {
            if k < 4 && c.num(tag::FAVOURITE) == Some(1) {
                let mut b = [0u8; 40];
                let n = {
                    let mut o = rp_app::Bytes::new(&mut b);
                    for part in [c.text(tag::FIRST), b" ", c.text(tag::LAST)] {
                        for &x in part {
                            if !(o.is_empty() && x == b' ') {
                                o.push(&[x]);
                            }
                        }
                    }
                    o.len()
                };
                g.people[k] = Self::keep(b[..n].trim_ascii_end());
                k += 1;
            }
        }
        g
    }

    /// A note's first lines with words: its title, then its text (the
    /// marks a line can begin with left out).
    fn lines(n: &rp_pim::store::Rec<'_>) -> [Line; 5] {
        let mut out = [([0; 40], 0); 5];
        let text = n.text(tag::TEXT).split(|&c| c == b'\n');
        let mut k = 0;
        for l in core::iter::once(n.text(tag::TITLE)).chain(text) {
            let at = l.iter().position(|&c| c > b' ').unwrap_or(l.len());
            let l = &l[at..];
            if k < out.len() && !l.is_empty() && !(k == 1 && line(&out[0]) == l) {
                out[k] = Self::keep(l);
                k += 1;
            }
        }
        out
    }
}

/// What the widgets draw from.
pub struct Show<'a> {
    pub wx: &'a WeatherNow,
    /// The Weather icon, until the sky's own picture is made.
    pub wx_pic: Option<Pic>,
    pub glance: &'a Glance,
    pub now: &'a mut music::Now,
    pub dials: &'a Dials,
    pub faces: &'a mut Faces,
    /// The battery's charge and whether the dock's power is in, as told.
    pub charge: Option<(u8, bool)>,
    pub radios: rp_app::radio::Now,
    pub space: Option<Space>,
    pub puzzle: &'a crate::puzzle::Puzzle,
    pub slides: &'a crate::slides::Slides,
    pub watch: &'a crate::watch::Watch,
    pub games: &'a crate::games::Games,
    pub radar: &'a crate::radar::Radar,
    pub radio: &'a crate::radio::Radio,
    /// The games' own icons, and the Games icon last.
    pub game_pics: [Option<Pic>; rp_app::system::GAMES.len() + 1],
}

/// The favorites' discs, and the color of each.
pub struct Faces([Option<(Pic, Argb)>; 4]);

impl Faces {
    pub const NONE: Self = Self([None; 4]);

    fn face(&mut self, cx: &Ctx, k: usize, color: Argb) -> Option<Pic> {
        let pics = cx.pics?;
        let held = &mut self.0[k];
        if held.is_none_or(|(_, c)| c != color) {
            if let Some((old, _)) = held.take() {
                pics.free(old);
            }
            *held = kit::gloss_disc(pics, 64, color).map(|p| (p, color));
        }
        held.map(|h| h.0)
    }

    /// All given back.
    pub fn free(&mut self, cx: &Ctx) {
        for (p, _) in self.0.iter_mut().filter_map(Option::take) {
            if let Some(pics) = cx.pics {
                pics.free(p);
            }
        }
    }
}

const DAYS: [&[u8]; 7] = [b"MON", b"TUE", b"WED", b"THU", b"FRI", b"SAT", b"SUN"];
const MONTHS: [&[u8]; 12] = [
    b"JAN", b"FEB", b"MAR", b"APR", b"MAY", b"JUN", b"JUL", b"AUG", b"SEP", b"OCT", b"NOV", b"DEC",
];

/// `args` written into `b`: its bytes.
fn put<'b>(b: &'b mut [u8], args: core::fmt::Arguments) -> &'b [u8] {
    let mut o = rp_app::Bytes::new(b);
    let _ = core::fmt::Write::write_fmt(&mut o, args);
    let n = o.len();
    &b[..n]
}

/// `t` degrees, its sign after it.
fn degrees(t: i16) -> Text<12> {
    let mut b = [0u8; 12];
    let n = put(&mut b[..11], format_args!("{t}")).len();
    b[n] = DEG;
    Text::of(&b[..=n])
}

/// `t` degrees for the big digits' font, which has its sign after the
/// colon (rp_weather:DEG_BIG).
fn degrees_big(t: i16) -> Text<12> {
    let mut b = [0u8; 12];
    let n = put(&mut b, format_args!("{t};")).len();
    Text::of(&b[..n])
}

/// `t` degrees in the title's face, which has no sign of its own: the
/// words' sign after it, up at the figures' tops.
fn warmth(f: &mut Frame, cx: &Ctx, x: u16, y: u16, t: i16) {
    let deg = degrees(t);
    let n = deg.get().len() - 1;
    let font = cx.fonts.title;
    f.text(x, y, font, TEXT, &deg.get()[..n]);
    kit::text(
        f,
        x + font.width(&deg.get()[..n]),
        y - 5,
        cx.fonts.ui,
        TEXT,
        &[DEG],
    );
}

/// `s` in the label's face at (`x`, `y`), on as many lines, whole words
/// each, as `r` has room for (a tile's words are never cut with dots).
fn lines(f: &mut Frame, cx: &Ctx, r: Rect, mut y: u16, c: rp_app::Argb, s: &[u8]) {
    let x = r.x + 10;
    kit::wrap(cx.fonts.label, s, r.w - 20, &mut |piece| {
        if y < r.bottom() - 4 {
            kit::text(f, x, y, cx.fonts.label, c, piece);
        }
        y += 16;
    });
}

/// Widget `kind` at `size` in `r`; its own keys, if it has any, given to
/// `key` (a rectangle and which).
pub fn draw(
    f: &mut Frame,
    cx: &Ctx,
    (kind, size, opt): (Kind, Size, u8),
    r: Rect,
    show: &mut Show,
    key: &mut dyn FnMut(Rect, u8),
) {
    if kind == Kind::Music {
        for (h, k) in show.now.draw(f, cx, r) {
            if h.w > 0 && k != 3 {
                key(h, k);
            }
        }
        return;
    }
    if kind == Kind::Slides {
        return show.slides.draw(f, cx, r);
    }
    kit::panel(f, cx, r);
    match kind {
        Kind::Weather => weather(f, cx, size, r, show),
        Kind::Next => next(f, cx, size, r, show.glance),
        Kind::Tasks => tasks(f, cx, size, r, show.glance),
        Kind::Clock => clock(f, cx, size, r, opt, show),
        Kind::Calendar => calendar(f, cx, size, r, opt),
        Kind::Notes => notes(f, cx, r, opt, show.glance),
        Kind::Contacts => people(f, cx, size, r, show),
        Kind::Timer => timer(f, cx, r, opt, show.glance, key),
        Kind::Stopwatch => stopwatch(f, cx, r, show, key),
        Kind::Battery => battery(f, cx, size, r, opt, show),
        Kind::Memory | Kind::Storage => space(f, cx, (kind, size, opt), r, show),
        Kind::Wireless => wireless(f, cx, r, show.radios, key),
        Kind::Puzzle => show.puzzle.draw(f, cx, r, key),
        Kind::Game => crate::games::draw(f, cx, r, show, key),
        Kind::Radar => show.radar.draw(f, cx, r, key),
        Kind::Radio => show.radio.draw(f, cx, r, key),
        Kind::Owner | Kind::Music | Kind::Slides => {
            let g = show.glance;
            kit::text(f, r.x + 12, r.y + 20, cx.fonts.label, DIM, b"OWNER");
            let (s, c): (&[u8], _) = if g.owner.1 > 0 {
                (line(&g.owner), TEXT)
            } else {
                (b"Set in Settings", DIM)
            };
            let mut y = r.y + 46;
            kit::wrap(cx.fonts.ui, s, r.w - 24, &mut |piece| {
                if y < r.bottom() - 8 {
                    kit::text(f, r.x + 12, y, cx.fonts.ui, c, piece);
                }
                y += 24;
            });
        }
    }
}

/// The sky's picture `side` across at (`x`, `y`): the forecast cards' 66
/// px one, or the Weather icon at 64.
fn sky(f: &mut Frame, show: &Show, x: u16, y: u16) {
    // (the forecast's own, of whatever size it is, in the middle of the
    // room; else the Weather icon. One of another size was not drawn, and
    // kept the icon from being drawn)
    let fits = |p: &Pic| p.w.max(p.h) <= WX_SIDE + 12;
    if let Some(p) = show.wx.icon.filter(fits).or(show.wx_pic) {
        f.push(Cmd::Pic {
            x: x + WX_SIDE / 2 - p.w / 2,
            y: (y + WX_SIDE / 2 - p.h / 2) as i16,
            pic: p,
        });
    }
}

fn weather(f: &mut Frame, cx: &Ctx, size: Size, r: Rect, show: &Show) {
    let (ui, label, big) = (cx.fonts.ui, cx.fonts.label, cx.fonts.big);
    let w = show.wx;
    let x = r.x + if size == Size::One { 10 } else { 14 };
    if !w.known {
        kit::text(f, x, r.y + 22, label, DIM, b"WEATHER");
        kit::fitted(f, x, r.y + 50, ui, TEXT, b"No forecast yet", r.w - 20);
        return;
    }
    let deg = degrees_big(w.temp);
    let mut b = [0u8; 48];
    let place = {
        let mut o = rp_app::Bytes::new(&mut b);
        for &c in w.place.get() {
            o.push(&[c.to_ascii_uppercase()]);
        }
        if size == Size::Wide {
            let d = rp_pim::date::date_of(cx.now.day);
            o.push(b"  ");
            o.push(DAYS[usize::from(rp_pim::date::weekday(cx.now.day))]);
            let _ = core::fmt::Write::write_fmt(&mut o, format_args!(" {} ", d.day));
            o.push(MONTHS[usize::from(d.month.clamp(1, 12) - 1)]);
        }
        let n = o.len();
        &b[..n]
    };
    let mut hl = [0u8; 32];
    let (d, foot) = (DEG as char, r.bottom());
    match size {
        Size::One => {
            // (no heading: the degrees and the sky's words say what it is,
            // and the words have its line)
            warmth(f, cx, x, r.y + 34, w.temp);
            lines(f, cx, r, r.y + 56, DIM, w.sky.get());
        }
        Size::Strip => {
            sky(f, show, r.x + 8, r.y + 10);
            warmth(f, cx, r.x + 80, r.y + 54, w.temp);
            let tx = r.x + 174;
            kit::fitted(f, tx, r.y + 36, ui, TEXT, w.sky.get(), r.right() - tx - 12);
            let hl = put(&mut hl, format_args!("  H {}  L {}", w.high, w.low));
            kit::fitted(f, tx, r.y + 62, label, DIM, place, 180);
            kit::text(
                f,
                tx + label.width(place).min(180),
                r.y + 62,
                label,
                DIM,
                hl,
            );
        }
        Size::Small => {
            kit::fitted(f, x, r.y + 24, label, DIM, place, r.w - 96);
            sky(f, show, r.right() - 78, r.y + 14);
            f.text(x - 2, r.y + 104, big, TEXT, deg.get());
            kit::fitted(f, x, foot - 38, ui, TEXT, w.sky.get(), r.w - 28);
            let hl = put(
                &mut hl,
                format_args!("High {}{d}  Low {}{d}", w.high, w.low),
            );
            kit::fitted(f, x, foot - 14, ui, DIM, hl, r.w - 28);
        }
        Size::Wide | Size::Large => {
            // The sky at Hourly's 160 px (R544: the 66 px one was too
            // small), any big one drawn whatever its shape (R596, the
            // third time, 2026-12-11: decided for
            // good). It has the right of the widget to itself, so the
            // five days stand beside it.
            let left = r.w - 176;
            match w.big {
                Some(p) => f.push(Cmd::Pic {
                    x: r.right() - 8 - p.w,
                    y: r.y as i16 + (r.h as i16 - p.h as i16) / 2,
                    pic: p,
                }),
                None => sky(f, show, r.right() - 116, r.y + (r.h - WX_SIDE) / 2),
            }
            kit::fitted(f, x, r.y + 24, label, DIM, place, left);
            f.text(x - 2, r.y + 88, big, TEXT, deg.get());
            let tx = x + 8 + big.width(deg.get());
            let room = r.x + left - tx;
            kit::fitted(f, tx, r.y + 62, ui, TEXT, w.sky.get(), room);
            let hl = put(&mut hl, format_args!("H {}{d}  L {}{d}", w.high, w.low));
            kit::fitted(f, tx, r.y + 86, ui, DIM, hl, room);
            f.tint(Rect::new(x, r.y + 108, left - 20, 1), 0x40FF_FFFF);
            // The next five days, from the forecast the shell holds.
            let step = (left - 8) / 5;
            for (k, d) in (0u16..).zip(cx.forecast.iter().filter(|d| d.day > cx.now.day).take(5)) {
                let c = Rect::new(r.x + 8 + k * step, foot - 54, step, 48);
                let wd = DAYS[usize::from(rp_pim::date::weekday(d.day))];
                kit::centred(f, c, c.y + 14, label, DIM, wd);
                let mut t = [0u8; 16];
                let t = put(&mut t, format_args!("{}/{}", d.high, d.low));
                // (three figures on a hot day: the smaller words)
                let font = if ui.width(t) > step { label } else { ui };
                kit::centred(f, c, c.y + 38, font, TEXT, t);
            }
        }
    }
}

/// An appointment's time as its [`Glance`] key says it.
fn when(cx: &Ctx, key: u16) -> Text<12> {
    match key {
        0 => Text::of(b"All day"),
        m => Text::of(rp_app::clock::time(m - 1, cx.clock12).get()),
    }
}

fn next(f: &mut Frame, cx: &Ctx, size: Size, r: Rect, g: &Glance) {
    let (ui, label) = (cx.fonts.ui, cx.fonts.label);
    let one = size == Size::One;
    let x = r.x + if one { 10 } else { 14 };
    let w = r.w - 2 * (x - r.x);
    kit::text(f, x, r.y + if one { 18 } else { 24 }, label, DIM, b"NEXT");
    let Some((key, t)) = g.next[0] else {
        let y = r.y + if one { 44 } else { 64 };
        if g.ready {
            let mut y = y;
            kit::wrap(ui, b"Nothing more today", w, &mut |piece| {
                kit::text(f, x, y, ui, DIM, piece);
                y += 22;
            });
        } else {
            kit::fitted(f, x, y, ui, DIM, b"Loading", w);
        }
        return;
    };
    let at = when(cx, key);
    if one {
        kit::fitted(f, x, r.y + 41, ui, TEXT, at.get(), w);
        lines(f, cx, r, r.y + 60, TEXT, line(&t));
        return;
    }
    f.text(x, r.y + 62, cx.fonts.title, TEXT, at.get());
    kit::fitted(f, x, r.y + 88, ui, TEXT, line(&t), w);
    if let Some((key, t)) = g.next[1] {
        f.tint(Rect::new(x, r.y + 104, w, 1), 0x40FF_FFFF);
        kit::text(f, x, r.y + 130, ui, DIM, when(cx, key).get());
        kit::fitted(f, x, r.y + 156, ui, DIM, line(&t), w);
    }
}

fn tasks(f: &mut Frame, cx: &Ctx, size: Size, r: Rect, g: &Glance) {
    let (ui, label) = (cx.fonts.ui, cx.fonts.label);
    let one = size == Size::One;
    let x = r.x + if one { 10 } else { 14 };
    let w = r.w - 2 * (x - r.x);
    kit::text(f, x, r.y + if one { 18 } else { 24 }, label, DIM, b"TASKS");
    let mut b = [0u8; 16];
    let due = if g.due == 0 {
        &b"None due"[..]
    } else {
        put(&mut b, format_args!("{} due", g.due))
    };
    let mut l = [0u8; 16];
    let late = put(&mut l, format_args!("{} LATE", g.late));
    if one {
        kit::fitted(f, x, r.y + 42, ui, TEXT, due, w);
        // the late ones, else the first due
        if g.late > 0 {
            kit::text(f, x, r.y + 62, label, kit::late(cx), late);
        } else if g.due > 0 {
            lines(f, cx, r, r.y + 60, DIM, line(&g.first[0]));
        }
        return;
    }
    f.text(x, r.y + 60, cx.fonts.title, TEXT, due);
    if g.late > 0 {
        kit::right(f, r.right() - 14, r.y + 24, label, kit::late(cx), late);
    }
    for (k, t) in (0u16..).zip(&g.first).take(usize::from(g.due)) {
        kit::fitted(f, x, r.y + 94 + k * 28, ui, DIM, line(t), w);
    }
}

/// `c` as much of it as a dial coming up over it, `lit` of 255, leaves.
fn under(c: Argb, lit: u8) -> Argb {
    if lit == 0 {
        c
    } else {
        kit::alpha(c, (255 - lit) & 0xF0)
    }
}

fn clock(f: &mut Frame, cx: &Ctx, size: Size, r: Rect, opt: u8, show: &mut Show) {
    let now = cx.now;
    let d = rp_pim::date::date_of(now.day);
    let day = DAYS[usize::from(rp_pim::date::weekday(now.day))];
    let mut b = [0u8; 16];
    let month = MONTHS[usize::from(d.month - 1)];
    let words = date_words(&mut b, day, month, d.day, cx.us);
    let t = rp_app::clock::time(now.minute, cx.clock12);
    // (the figures alone large, AM or PM small after them)
    let (at, half) = match t.get().iter().position(|&c| c == b' ') {
        Some(k) => (&t.get()[..k], &t.get()[k + 1..]),
        None => (t.get(), &b""[..]),
    };
    if size == Size::One {
        kit::centred(f, r, r.y + 48, cx.fonts.title, TEXT, at);
        kit::centred(f, r, r.y + 70, cx.fonts.label, DIM, words);
        return;
    }
    // (its digits until the dial is made, and under it as it comes up)
    let lit = if opt == 0 { show.dials.lit(0) } else { 0 };
    if lit == 255 {
        show.dials.draw(f, cx, 0, r, (r.h - CLOCK) / 2);
        return;
    }
    let (text, dim) = (under(TEXT, lit), under(DIM, lit));
    let big = cx.fonts.big;
    let w = big.width(at);
    let x = r.x + r.w.saturating_sub(w) / 2;
    f.text(x, r.y + 100, big, text, at);
    let foot = r.bottom() - 22;
    kit::text(f, r.x + 16, foot, cx.fonts.label, dim, words);
    kit::right(f, r.right() - 16, foot, cx.fonts.label, dim, half);
    if lit > 0 {
        show.dials.draw(f, cx, 0, r, (r.h - CLOCK) / 2);
    }
}

/// "FRI DEC 25" (or 25 DEC) into `b`.
fn date_words<'b>(b: &'b mut [u8], day: &[u8], month: &[u8], d: u8, us: bool) -> &'b [u8] {
    let mut o = rp_app::Bytes::new(b);
    o.push(day);
    o.push(b" ");
    if us {
        o.push(month);
        o.push(b" ");
    }
    let _ = core::fmt::Write::write_fmt(&mut o, format_args!("{d}"));
    if !us {
        o.push(b" ");
        o.push(month);
    }
    let n = o.len();
    &b[..n]
}

/// The months' names in full, for the calendar's head.
const LONG: [&[u8]; 12] = [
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

fn calendar(f: &mut Frame, cx: &Ctx, size: Size, r: Rect, opt: u8) {
    let label = cx.fonts.label;
    let d = rp_pim::date::date_of(cx.now.day);
    let day = DAYS[usize::from(rp_pim::date::weekday(cx.now.day))];
    let month = LONG[usize::from(d.month - 1)];
    let mut b = [0u8; 4];
    let n = put(&mut b, format_args!("{}", d.day));
    if size == Size::One {
        kit::centred(
            f,
            r,
            r.y + 20,
            label,
            kit::late(cx),
            MONTHS[usize::from(d.month - 1)],
        );
        kit::centred(f, r, r.y + 52, cx.fonts.title, TEXT, n);
        kit::centred(f, r, r.y + 72, label, DIM, day);
        return;
    }
    if opt == 1 {
        kit::centred(f, r, r.y + 26, label, DIM, day);
        let big = cx.fonts.big;
        f.text(r.x + (r.w - big.width(n)) / 2, r.y + 112, big, TEXT, n);
        kit::centred(f, r, r.bottom() - 18, cx.fonts.ui, TEXT, month);
        return;
    }
    // The month, today lit; the week begins as the region's does.
    let (step, row) = ((r.w - 16) / 7, (r.h - 54) / 6);
    kit::centred(f, r, r.y + 22, cx.fonts.ui, TEXT, month);
    let first = cx.now.day - i32::from(d.day) + 1;
    let begin = if cx.us { 6 } else { 0 };
    let lead = (u16::from(rp_pim::date::weekday(first)) + 7 - begin) % 7;
    let column = |k: u16, y: u16, h: u16| Rect::new(r.x + 8 + k * step, y, step, h);
    for k in 0..7 {
        let name = DAYS[usize::from((k + begin) % 7)];
        kit::centred(f, column(k, r.y, 20), r.y + 42, label, DIM, &name[..1]);
    }
    for n in 1..=rp_pim::date::days_in_month(d.year, d.month) {
        let k = u16::from(n) - 1 + lead;
        let c = column(k % 7, r.y + 47 + k / 7 * row, row);
        let today = n == d.day;
        if today {
            kit::key(f, cx, c, KeyState::On);
        }
        let mut b = [0u8; 4];
        let s = put(&mut b, format_args!("{n}"));
        kit::centred(
            f,
            c,
            c.y + row / 2 + 6,
            label,
            if today { WHITE } else { TEXT },
            s,
        );
    }
}

fn notes(f: &mut Frame, cx: &Ctx, r: Rect, opt: u8, g: &Glance) {
    let x = r.x + 14;
    let (ui, label) = (cx.fonts.ui, cx.fonts.label);
    let pinned = opt == 1;
    kit::text(
        f,
        x,
        r.y + 24,
        label,
        DIM,
        if pinned { b"PINNED NOTE" } else { b"NOTE" },
    );
    let lines = &g.notes[usize::from(pinned)];
    if lines[0].1 == 0 {
        let s: &[u8] = match (g.ready, pinned) {
            (false, _) => b"Loading",
            (_, true) => b"None pinned",
            _ => b"No notes yet",
        };
        kit::text(f, x, r.y + 54, ui, DIM, s);
        return;
    }
    let room = usize::from((r.h - 40) / 25);
    for (k, l) in (0u16..).zip(lines).take(room) {
        if l.1 > 0 {
            let c = if k == 0 { TEXT } else { DIM };
            kit::fitted(f, x, r.y + 52 + k * 25, ui, c, line(l), r.w - 28);
        }
    }
}

fn people(f: &mut Frame, cx: &Ctx, size: Size, r: Rect, show: &mut Show) {
    let g = show.glance;
    if g.people[0].1 == 0 {
        let s: &[u8] = if g.ready {
            b"No favorites yet"
        } else {
            b"Loading favorites"
        };
        kit::centred(f, r, r.y + r.h / 2 + 7, cx.fonts.ui, DIM, s);
        return;
    }
    let (across, down) = if size == Size::Strip { (4, 1) } else { (2, 2) };
    let (w, h) = (r.w / across, (r.h - 4) / down);
    for (k, p) in g.people.iter().enumerate().filter(|(_, p)| p.1 > 0) {
        let n = k as u16;
        let c = Rect::new(r.x + n % across * w, r.y + 2 + n / across * h, w, h);
        let name = line(p);
        let pic = show.faces.face(cx, k, kit::colour_of(name));
        let first = name.split(|&c| c == b' ').next().unwrap_or(name);
        // the disc, its foot behind the name's line
        let y = c.y + (h.saturating_sub(82)) / 2;
        let ax = c.x + (w - 64) / 2;
        if pic.is_some() {
            kit::avatar(f, cx, pic, ax, y, 64, cx.fonts.title, name);
        } else {
            // (no slot for the disc: the initials in the panel's own ink,
            // the disc's is dark on the dark look's glass)
            let ini = kit::initials(name);
            let at = Rect::new(ax, y, 64, 64);
            kit::centred(f, at, y + 42, cx.fonts.title, TEXT, ini.get());
        }
        let tw = cx.fonts.label.width(first).min(w - 6);
        let tx = c.x + (w - tw) / 2;
        kit::fitted(f, tx, y + 77, cx.fonts.label, TEXT, first, w - 6);
    }
}

/// The timer's minutes, as kept in its options (0: a new one's ten).
#[must_use]
pub const fn timer_minutes(opt: u8) -> u8 {
    if opt == 0 { 10 } else { opt }
}

/// Those a step more or less: by one under ten, else by five, to an hour
/// and a half.
#[must_use]
pub fn timer_step(opt: u8, more: bool) -> u8 {
    let m = timer_minutes(opt);
    match more {
        true if m < 10 => m + 1,
        true => (m + 5).min(90),
        false if m <= 10 => (m - 1).max(1),
        false => m - 5,
    }
}

fn timer(f: &mut Frame, cx: &Ctx, r: Rect, opt: u8, g: &Glance, key: &mut dyn FnMut(Rect, u8)) {
    let (ui, title) = (cx.fonts.ui, cx.fonts.title);
    kit::text(f, r.x + 14, r.y + 24, cx.fonts.label, DIM, b"TIMER");
    let mut b = [0u8; 16];
    let go = Rect::new(r.x + 14, r.bottom() - 56, r.w - 28, 44);
    let word: &[u8] = if let Some(at) = g.timer {
        let left = at.saturating_sub(minutes(cx.now));
        let s = put(&mut b, format_args!("{left} min left"));
        kit::centred(f, r, r.y + 74, title, TEXT, s);
        let at = rp_app::clock::time((at % rp_pim::date::DAY_MIN) as u16, cx.clock12);
        kit::centred(f, r, r.y + 100, ui, DIM, at.get());
        b"Stop"
    } else {
        let s = put(&mut b, format_args!("{} min", timer_minutes(opt)));
        kit::centred(f, r, r.y + 82, title, TEXT, s);
        for (k, x) in [(0u8, r.x + 14), (1, r.right() - 54)] {
            let c = Rect::new(x, r.y + 52, 40, 44);
            kit::key(f, cx, c, KeyState::Rest);
            crate::home::ink(f, cx, false, Rect::new(c.x + 13, c.y + 21, 14, 2));
            if k == 1 {
                crate::home::ink(f, cx, false, Rect::new(c.x + 19, c.y + 15, 2, 6));
                crate::home::ink(f, cx, false, Rect::new(c.x + 19, c.y + 23, 2, 6));
            }
            key(c, k);
        }
        b"Start"
    };
    kit::key(f, cx, go, KeyState::On);
    kit::centred(f, go, go.y + 29, ui, WHITE, word);
    key(go, 2);
}

/// The stopwatch (look B): the battery's gauge, round once a minute,
/// the time in its middle, its two keys' words in the corners and the last
/// lap between them.
fn stopwatch(f: &mut Frame, cx: &Ctx, r: Rect, show: &Show, key: &mut dyn FnMut(Rect, u8)) {
    let (ui, title, big) = (cx.fonts.ui, cx.fonts.title, cx.fonts.big);
    let (w, dials) = (show.watch, show.dials);
    let mut b = [0u8; 12];
    let s = crate::watch::figures(&mut b, w.second());
    let lit = dials.lit(WATCH_DIAL);
    // (level with the battery's gauge beside it)
    let y = (r.h - 30 - GAUGE) / 2 + 2;
    if lit == 255 {
        dials.draw(f, cx, WATCH_DIAL, r, y);
        // (past an hour it would run over the lit ring)
        let font = if title.width(s) > GAUGE * 2 / 3 {
            ui
        } else {
            title
        };
        kit::centred(f, r, r.y + y + GAUGE / 2 + 11, font, TEXT, s);
    } else {
        // (its digits until the dial is made, and under it as it comes up)
        let font = if big.width(s) > r.w - 16 { title } else { big };
        let name = b"STOPWATCH";
        kit::text(f, r.x + 14, r.y + 24, cx.fonts.label, under(DIM, lit), name);
        f.text(
            r.x + (r.w - font.width(s)) / 2,
            r.y + 96,
            font,
            under(TEXT, lit),
            s,
        );
        if lit > 0 {
            dials.draw(f, cx, WATCH_DIAL, r, y);
        }
    }
    let (base, [left, right]) = (r.bottom() - 12, w.words());
    kit::text(f, r.x + 16, base, ui, TEXT, left);
    kit::right(f, r.right() - 16, base, ui, TEXT, right);
    if let Some(l) = w.lap() {
        let mut b = [0u8; 12];
        kit::centred(f, r, base, ui, DIM, crate::watch::figures(&mut b, l));
    }
    let half = Rect::new(r.x + 4, r.bottom() - 40, r.w / 2 - 6, 38);
    key(half, 0);
    if !right.is_empty() {
        key(Rect::new(r.x + r.w / 2 + 2, half.y, half.w, half.h), 1);
    }
}

/// The stopwatch's among the dials.
const WATCH_DIAL: usize = 4;

/// The bar under a gauge's figure, shown as digits.
const BAR: Argb = 0xFF2F_8FE0;

fn battery(f: &mut Frame, cx: &Ctx, size: Size, r: Rect, opt: u8, show: &mut Show) {
    let (share, foot, short): (_, &[u8], &[u8]) = match show.charge {
        None => (None, b"Not read", b""),
        Some((v, true)) => (Some(v), b"On the dock", b"DOCK"),
        Some((v, false)) => (Some(v), b"On battery", b""),
    };
    let words = [b"BATTERY", foot, short];
    gauge(f, cx, (size, r), (opt, 0), share, words, show.dials);
}

fn space(f: &mut Frame, cx: &Ctx, (kind, size, opt): (Kind, Size, u8), r: Rect, show: &mut Show) {
    let memory = kind == Kind::Memory;
    let name: &[u8] = if memory { b"MEMORY" } else { b"SD CARD" };
    let words = Space::foot(show.space.as_ref(), memory);
    let share = show.space.and_then(|s| s.share(memory));
    let foot = words.get();
    let short = foot.strip_suffix(b" free").unwrap_or(b"");
    let at = (opt, if memory { 1 } else { 2 });
    gauge(f, cx, (size, r), at, share, [name, foot, short], show.dials);
}

/// A share as an instrument: its gauge (`n` of the three), or its digits
/// and a bar; `words` its name, the line at its foot, and a tile's.
fn gauge(
    f: &mut Frame,
    cx: &Ctx,
    (size, r): (Size, Rect),
    (opt, n): (u8, usize),
    share: Option<u8>,
    [name, foot, short]: [&[u8]; 3],
    dials: &Dials,
) {
    let mut b = [0u8; 8];
    let s = match share {
        Some(v) => put(&mut b, format_args!("{v}%")),
        None => b"-",
    };
    if size == Size::One {
        kit::centred(f, r, r.y + 20, cx.fonts.label, DIM, name);
        kit::centred(f, r, r.y + 52, cx.fonts.title, TEXT, s);
        kit::centred(f, r, r.y + 72, cx.fonts.label, DIM, short);
        return;
    }
    // The battery is known by its foot; the other two by name, beside it
    // (inside the dial it ran over the lit arc and the marks).
    let (base, ui, label) = (r.bottom() - 12, cx.fonts.ui, cx.fonts.label);
    if n > 0 {
        kit::text(f, r.x + 14, base, label, DIM, name);
        kit::right(f, r.right() - 14, base, ui, DIM, foot);
    } else {
        kit::centred(f, r, base, ui, DIM, foot);
    }
    // (its digits until the dial is made, and under it as it comes up)
    let lit = if opt == 0 { dials.lit(n + 1) } else { 0 };
    let y = (r.h - 30 - GAUGE) / 2 + 2;
    if lit == 255 {
        dials.draw(f, cx, n + 1, r, y);
        let mid = r.y + y + GAUGE / 2;
        kit::centred(f, r, mid + 11, cx.fonts.title, TEXT, s);
        return;
    }
    let big = cx.fonts.big;
    let digits = s.strip_suffix(b"%").unwrap_or(b"");
    if n == 0 {
        kit::text(f, r.x + 14, r.y + 24, label, under(DIM, lit), name);
    }
    f.text(
        r.x + (r.w - big.width(digits)) / 2,
        r.y + 108,
        big,
        under(TEXT, lit),
        digits,
    );
    let bar = Rect::new(r.x + 14, r.y + 124, r.w - 28, 6);
    f.tint(bar, if lit > 0 { 0x10FF_FFFF } else { 0x40FF_FFFF });
    let w = bar.w * u16::from(share.unwrap_or(0).min(100)) / 100;
    if w > 0 {
        // (laid over the panel, never in its place: see-through as the dial
        // comes up over it)
        f.tint(Rect::new(bar.x, bar.y, w, bar.h), under(BAR, lit));
    }
    if lit > 0 {
        dials.draw(f, cx, n + 1, r, y);
    }
}

fn wireless(
    f: &mut Frame,
    cx: &Ctx,
    r: Rect,
    now: rp_app::radio::Now,
    key: &mut dyn FnMut(Rect, u8),
) {
    use rp_app::radio::{BtNow, WifiNow};
    let wifi: (&[u8], bool) = match &now.wifi {
        WifiNow::Off => (b"Off", false),
        WifiNow::Looking => (b"Not connected", true),
        WifiNow::Joined { name, len, .. } => (&name[..usize::from(*len).min(32)], true),
    };
    let bt: (&[u8], bool) = match &now.bt {
        BtNow::Off => (b"Off", false),
        BtNow::On => (b"Nothing connected", true),
        BtNow::Connected { name, len } => (&name[..usize::from(*len).min(32)], true),
    };
    let h = (r.h - 30) / 2;
    for (n, name, (state, on)) in [(0u8, &b"Wi-Fi"[..], wifi), (1, b"Bluetooth", bt)] {
        let c = Rect::new(r.x + 10, r.y + 10 + u16::from(n) * (h + 10), r.w - 20, h);
        kit::key(f, cx, c, if on { KeyState::On } else { KeyState::Rest });
        let (a, b) = if on { (WHITE, WHITE) } else { (TEXT, DIM) };
        kit::text(f, c.x + 14, c.y + 29, cx.fonts.ui, a, name);
        kit::fitted(f, c.x + 14, c.y + 53, cx.fonts.ui, b, state, c.w - 28);
        key(c, n);
    }
}
