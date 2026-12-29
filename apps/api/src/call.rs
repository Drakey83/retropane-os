//! A call into an app as one message (O5 P1,
//! docs/design/app-processes.md): which of [`Program`]'s methods, what it
//! is given, and the answer as checked bytes ([`crate::wire`]). The app's
//! side is [`serve`], one function over its own [`Program`], so no app's
//! code changes; the shell's is [`crate::guard::Guarded`], the one place
//! every call already goes through.
//!
//! Rule 0: CE's GWES calls and a desktop's window messages each grew an
//! entry point of their own; ours is one entry an app, so the step into
//! its rights (P2) and the checks on the way out (P3) are made once.

use crate::desktop::{Bars, Home, Running, WeatherNow};
use crate::sheet::{Sheet, With};
use crate::wire::{Bytes, Wire};
use crate::{
    Ctx, DayWeather, Event, Fonts, Frame, Look, MapAsk, Pic, Pics, Program, Shapes, Text, radio,
    system,
};
use core::cell::RefCell;
use rp_pim::store::{Marks, Store};

/// The longest suggestion on the keyboard's strip.
pub const SUGGESTION: usize = 24;

/// What is asked of the app.
pub enum Op<'a, 'c, 's> {
    /// Nothing but its [`Face`].
    Face,
    /// [`Program::draw`].
    Draw(&'a mut Frame, &'a Ctx<'c, 's>),
    /// [`Program::event`].
    Event(Event, &'a Ctx<'c, 's>),
    /// [`Program::log`].
    Log(&'a mut [u8]),
    /// [`Program::sound`].
    Sound,
    /// [`Program::suggestions`].
    Suggestions,
    /// [`Program::caps`].
    Caps,
    /// [`Program::change`].
    Change,
    /// [`Program::system`].
    System(&'a system::System),
    /// [`Program::reopen`].
    Reopen(u8),
    /// [`Program::radio_ask`].
    RadioAsk,
    /// [`Program::radio`].
    Radio(radio::Note, &'a Ctx<'c, 's>),
    /// [`Program::net_ask`].
    NetAsk,
    /// [`Program::net_answer`].
    NetAnswer(bool, &'a [u8], &'a Ctx<'c, 's>),
    /// [`Program::map_ask`].
    MapAsk,
    /// [`Program::map_answer`].
    MapAnswer(MapAsk, Option<Pic>, &'a Ctx<'c, 's>),
    /// [`Program::card_ask`].
    CardAsk,
    /// [`Program::player_ask`].
    PlayerAsk,
    /// [`Program::net_body`].
    NetBody(usize, &'a mut [u8], &'a Ctx<'c, 's>),
    /// [`Home::start_draw`] (this and what follows: a desktop's alone).
    StartDraw(&'a mut Frame, &'a Ctx<'c, 's>),
    /// [`Home::start_event`].
    StartEvent(Event, &'a Ctx<'c, 's>),
    /// [`Home::start_opened`].
    StartOpened,
    /// [`Home::looked_at`].
    LookedAt(bool),
    /// [`Home::bars`].
    Bars(&'a mut Frame, Bars, &'a Ctx<'c, 's>),
    /// [`Home::weather`].
    Weather(&'a WeatherNow),
    /// [`Home::running`].
    Running(&'a [Running]),
    /// [`Home::keep`].
    Keep(&'a mut [u8]),
    /// [`Home::restore`].
    Restore(&'a [u8]),
    /// [`Home::kept_changed`].
    KeptChanged,
}

/// What an app says of itself without being changed: its title, its
/// softkeys and its standing answers. Every call brings the whole of it
/// back, since only a call can change it, and [`crate::guard::Guarded`]
/// answers from it until the next. Asked one by one, each was a crossing
/// of the wall of its own, several a frame (O5: openings on the X51v fell
/// from a median of 50.6 fps to 38.4, today-0124 and today-0125).
#[derive(Clone, Copy)]
pub struct Face {
    /// The title, then the softkeys: the app's own words, in its image.
    pub words: [&'static str; 3],
    /// [`Program::accent`].
    pub accent: Option<rp_draw::Argb>,
    /// [`Program::over_wallpaper`].
    pub over_wallpaper: bool,
    /// [`Program::quick`].
    pub quick: bool,
    /// [`Program::shows_radios`].
    pub shows_radios: bool,
    /// [`Program::paced`].
    pub paced: crate::Paced,
    /// [`Program::keyboard`].
    pub keyboard: Option<crate::Field>,
    /// [`Program::keyboard_next`].
    pub keyboard_next: bool,
    /// [`Program::player_waits`].
    pub player_waits: bool,
    /// [`Program::whole`].
    pub whole: bool,
    /// [`Program::film_at`].
    pub film_at: Option<u16>,
    /// [`Program::written_on`].
    pub written_on: bool,
    /// [`Home::sky`].
    pub sky: bool,
    /// [`Home::next`].
    pub next: Option<u32>,
    /// [`Home::press_opens`].
    pub press_opens: Option<system::Place>,
}

impl Face {
    /// What an app that does nothing says.
    pub const NONE: Self = Self {
        words: [""; 3],
        accent: None,
        over_wallpaper: false,
        quick: false,
        shows_radios: false,
        paced: crate::Paced::NONE,
        keyboard: None,
        keyboard_next: false,
        player_waits: false,
        whole: false,
        film_at: None,
        written_on: false,
        sky: false,
        next: None,
        press_opens: None,
    };

    #[cfg_attr(target_os = "none", optimize(size))]
    fn of(p: &Side<'_>) -> Self {
        match p {
            Side::App(p) => {
                let (left, right) = p.softkeys();
                Self {
                    words: [p.title(), left, right],
                    accent: p.accent(),
                    over_wallpaper: p.over_wallpaper(),
                    quick: p.quick(),
                    shows_radios: p.shows_radios(),
                    paced: p.paced(),
                    keyboard: p.keyboard(),
                    keyboard_next: p.keyboard_next(),
                    player_waits: p.player_waits(),
                    whole: p.whole(),
                    film_at: p.film_at(),
                    written_on: p.written_on(),
                    ..Self::NONE
                }
            }
            Side::Desk(h) => {
                let (left, right) = h.softkeys();
                Self {
                    words: [h.name(), left, right],
                    quick: h.quick(),
                    keyboard: h.keyboard(),
                    sky: h.sky(),
                    next: h.next(),
                    press_opens: h.press_opens(),
                    ..Self::NONE
                }
            }
        }
    }
}

/// What comes back.
pub struct Answer {
    /// The answer, to be checked.
    pub bytes: Bytes,
    /// Its [`Face`] but the words, to be checked.
    face: Bytes,
    /// The face's words ([`Face::words`]).
    pub words: [&'static str; 3],
}

impl Answer {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bytes: Bytes::new(),
            face: Bytes::new(),
            words: [""; 3],
        }
    }

    fn give<T: Wire>(&mut self, v: T) {
        self.bytes.give(&v);
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn show(&mut self, f: &Face) {
        self.words = f.words;
        let told = u8::from(f.over_wallpaper)
            | u8::from(f.quick) << 1
            | u8::from(f.shows_radios) << 2
            | u8::from(f.keyboard_next) << 3
            | u8::from(f.sky) << 4
            | u8::from(f.player_waits) << 5
            | u8::from(f.whole) << 6
            | u8::from(f.written_on) << 7;
        self.face.give(&Faced(
            told,
            f.accent,
            f.keyboard,
            f.press_opens,
            f.paced.bits(),
            // (one place for both: only an app has a film, only a desktop
            // a next moment)
            f.film_at.map(u32::from).or(f.next),
        ));
    }

    /// The app's face as the call left it; `None` when it isn't one.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn face(&mut self) -> Option<Face> {
        let Faced(told, accent, keyboard, press_opens, paced, film_at) = self.face.take()?;
        let is = |k: u8| told & 1 << k != 0;
        Some(Face {
            words: self.words,
            accent,
            over_wallpaper: is(0),
            quick: is(1),
            shows_radios: is(2),
            paced: crate::Paced::of(paced),
            keyboard,
            keyboard_next: is(3),
            sky: is(4),
            player_waits: is(5),
            whole: is(6),
            film_at: film_at.and_then(|y| u16::try_from(y).ok()),
            next: film_at,
            written_on: is(7),
            press_opens,
        })
    }
}

/// A [`Face`]'s answers as they cross: its yeses a bit each.
struct Faced(
    u8,
    Option<rp_draw::Argb>,
    Option<crate::Field>,
    Option<system::Place>,
    u32,
    Option<u32>,
);

impl Wire for Faced {
    fn put(&self, w: &mut Bytes) {
        self.0.put(w);
        self.1.put(w);
        self.2.put(w);
        self.3.put(w);
        self.4.put(w);
        self.5.put(w);
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        Some(Self(
            Wire::take(r)?,
            Wire::take(r)?,
            Wire::take(r)?,
            Wire::take(r)?,
            Wire::take(r)?,
            Wire::take(r)?,
        ))
    }
}

impl Default for Answer {
    fn default() -> Self {
        Self::new()
    }
}

/// Who is asked: an app, or a desktop (Classic).
pub enum Side<'a> {
    /// An app's program.
    App(&'a mut (dyn Program + 'static)),
    /// A desktop's.
    Desk(&'a mut (dyn Home + 'static)),
}

impl Side<'_> {
    /// Where its state lies, for the caller to tell whose it is.
    #[must_use]
    pub fn at(&self) -> usize {
        match self {
            Side::App(p) => core::ptr::from_ref(&**p).cast::<u8>().addr(),
            Side::Desk(h) => core::ptr::from_ref(&**h).cast::<u8>().addr(),
        }
    }

    pub(crate) fn lend(&mut self) -> Side<'_> {
        match self {
            Side::App(p) => Side::App(&mut **p),
            Side::Desk(h) => Side::Desk(&mut **h),
        }
    }
}

/// One call, as handed to the app: its program, what is asked, and where
/// the answer goes.
pub struct Call<'a, 'b, 'c, 's> {
    /// The app's program.
    pub p: Side<'a>,
    /// What is asked.
    pub op: &'a mut Op<'b, 'c, 's>,
    /// The answer.
    pub out: &'a mut Answer,
    /// Where what it draws is written down, and what its organizer became,
    /// when the app is behind its own rights ([`Call::through`]).
    pub back: Option<&'a mut Back>,
}

/// What an app leaves besides its answer, numbers and bytes alone: any
/// value there is one the shell can read.
pub struct Back {
    sheet: Sheet,
    marks: Marks,
}

impl Back {
    fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Back {
            sheet: @with Sheet::new_in,
            marks: [0; 5],
        })
    }
}

/// The app's answering entry (`rp_hal_user::app_entry!`).
pub fn answer(c: &mut Call<'_, '_, '_, '_>) {
    if c.back.is_some()
        && let Some(pics) = c.op.cx().and_then(|cx| cx.pics)
    {
        afar(pics);
    }
    match &mut c.p {
        Side::App(p) => serve(&mut **p, c.op, c.out),
        Side::Desk(h) => serve_desk(&mut **h, c.op, c.out),
    }
    c.out.show(&Face::of(&c.p));
    let Some(back) = c.back.as_deref_mut() else {
        return;
    };
    if let Op::Draw(f, cx) | Op::StartDraw(f, cx) | Op::Bars(f, _, cx) = &mut *c.op {
        let w = With {
            fonts: cx.fonts,
            look: cx.look,
        };
        // (past the clip it was handed)
        back.sheet.note(f, 1, &w);
    }
    if let Some(s) = c.op.cx().and_then(|cx| cx.pim)
        && let Some(s) = s.borrow().as_ref()
    {
        back.marks = s.marks();
    }
}

/// The app's picture store asks the OS from now on.
#[cfg(target_os = "none")]
fn afar(pics: &Pics<'static>) {
    use rp_hal_user::app;
    const ASK: rp_draw::pics::Afar = rp_draw::pics::Afar {
        alloc: |w, h, exact| {
            let k = app::picture(app::PIC_ALLOC | u32::from(exact), 0, w, h);
            (k != u32::MAX).then(|| Pic::of_key(k, w, h))
        },
        free: |p| {
            let _ = app::picture(app::PIC_FREE, p.key(), p.w, p.h);
        },
        alloc_lent: |w, h, warm| {
            let k = app::picture(app::PIC_LENT, warm.into(), w, h);
            (k != u32::MAX).then(|| Pic::of_key(k, w, h))
        },
        lent: |p| app::picture(app::PIC_IS_LENT, p.key(), p.w, p.h) == 1,
        renew: |p| {
            let k = app::picture(app::PIC_RENEW, p.key(), p.w, p.h);
            (k != u32::MAX).then(|| Pic::of_key(k, p.w, p.h))
        },
        rows: |p, y0, y1| app::picture_rows(p.key(), p.w, p.h, y0, y1),
        recipe: |p, a, b| app::picture_recipe(p.key(), a, b),
        write: |p, f| app::pixels(p.key(), p.w, p.h, f),
        read: |p, f| app::pixels_read(p.key(), p.w, p.h, f),
    };
    pics.ask(ASK);
}

#[cfg(not(target_os = "none"))]
fn afar(_: &Pics<'static>) {}

/// The most bytes an app hands over in one call (its log's line, a piece
/// of a file it writes), or is given as a copy.
pub const HANDED: usize = 2048;

/// The days of forecast an app is given.
const DAYS: usize = 16;

/// The programs a desktop is told run.
const RUN: usize = 16;

/// Room for what one call is made of, each aligned where it starts.
const PARTS: usize = core::mem::size_of::<Frame>()
    + core::mem::size_of::<Told>()
    + core::mem::size_of::<RefCell<Text<64>>>()
    + core::mem::size_of::<Around<'static>>()
    + core::mem::size_of::<Ctx<'static, 'static>>()
    + core::mem::size_of::<Op<'static, 'static, 'static>>()
    + core::mem::size_of::<Call<'static, 'static, 'static, 'static>>()
    + 7 * 8;

/// What an app left that the shell can't take, so it is closed with no
/// fault of the CPU's: for the run log, where it was "a DataAbort at 0"
/// (the X51v's Music, 2026-12-16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// Its organizer's records don't add up.
    Records,
    /// Its drawing: what isn't a command, where (bytes in) and its number.
    Drawing(usize, u8),
    /// Words that aren't its own constants.
    Words,
}

/// All an app sees of the OS during a call but the OS's own code and
/// constants: what it is given, copied here, and what it leaves, made here
/// and checked out. The shell reads back numbers and bytes alone.
pub struct Room {
    /// What the last call left that can't be taken.
    pub left: Option<Left>,
    out: Answer,
    back: Back,
    bytes: [u8; HANDED],
    /// A store of no slots ([`rp_draw::pics::Afar`]), for the app's code
    /// alone.
    pics: Pics<'static>,
    parts: [u8; PARTS],
}

impl Room {
    /// Made where it lies (about 24 KB).
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Room {
            left: None,
            out: Answer::new(),
            back: @with Back::new_in,
            bytes: [0; HANDED],
            pics: @with |m| { Pics::none_in(m); },
            parts: [0; PARTS],
        })
    }

    /// Nothing of the last app's left in it: before another is called.
    pub fn wipe(&mut self) {
        self.out = Answer::new();
        self.back.sheet.wipe();
        self.bytes.fill(0);
        self.parts.fill(0);
    }
}

/// What an op points at, by value.
#[derive(Clone, Copy)]
struct Told {
    system: system::System,
    weather: WeatherNow,
    running: [Running; RUN],
}

/// What [`Ctx`] points at, by value.
struct Around<'a> {
    fonts: Fonts,
    look: Look,
    store: RefCell<Option<Store<'a>>>,
    forecast: [DayWeather; DAYS],
}

impl<'a, 'c, 's> Op<'a, 'c, 's> {
    /// The surroundings the call carries, if it does.
    const fn cx(&self) -> Option<&'a Ctx<'c, 's>> {
        match self {
            Op::Draw(_, cx)
            | Op::Event(_, cx)
            | Op::Radio(_, cx)
            | Op::NetAnswer(_, _, cx)
            | Op::MapAnswer(_, _, cx)
            | Op::NetBody(_, _, cx)
            | Op::StartDraw(_, cx)
            | Op::StartEvent(_, cx)
            | Op::Bars(_, _, cx) => Some(*cx),
            _ => None,
        }
    }
}

impl Op<'_, '_, '_> {
    /// The clip of the frame drawn on.
    fn clip(&self) -> Option<rp_draw::Rect> {
        match self {
            Op::Draw(f, _) | Op::StartDraw(f, _) | Op::Bars(f, ..) => Some(f.clip_now()),
            _ => None,
        }
    }
}

/// The organizer as the shell keeps it.
type Kept<'a, 'c> = &'a RefCell<Option<Store<'c>>>;

/// The settings an app that may only read the organizer asked to keep in
/// its call (R844: the Music card's, inside Pages), written once the call
/// is over and the records are the shell's again. In the shell's own hands
/// all the while, never in the room the app can write.
pub struct Later {
    asks: [Asked; 2],
}

/// One of them: a name and what is kept under it, each its length first.
type Asked = ([u8; 1 + 20], [u8; 1 + 64]);

impl Later {
    const NONE: Self = Self {
        asks: [([0; 21], [0; 65]); 2],
    };

    /// `vals` to be kept under `name`, over what was asked for that name
    /// before; `false`: no room for it.
    pub fn keep(&mut self, name: &[u8], vals: &[u8]) -> bool {
        let of = |a: &Asked| a.0[1..][..usize::from(a.0[0])] == *name;
        let at = self.asks.iter().position(of);
        let Some(i) = at.or_else(|| self.asks.iter().position(|a| a.0[0] == 0)) else {
            return false;
        };
        let (n, v) = &mut self.asks[i];
        let (Some(to), Some(vs)) = (n[1..].get_mut(..name.len()), v[1..].get_mut(..vals.len()))
        else {
            return false;
        };
        if name.is_empty() {
            return false;
        }
        to.copy_from_slice(name);
        vs.copy_from_slice(vals);
        (n[0], v[0]) = (name.len() as u8, vals.len() as u8);
        true
    }

    fn write(&self, s: &mut Store<'_>) {
        for (n, v) in self.asks.iter().filter(|a| a.0[0] > 0) {
            let (n, v) = (&n[1..][..usize::from(n[0])], &v[1..][..usize::from(v[0])]);
            let _ = crate::menu::save_to(s, n, v);
        }
    }
}

/// The longest record [`Large`] takes: Games' own (its page's state).
pub const LARGE: usize = 1600;

/// ... and one too long for [`Later`]'s frame (it is on the shell's stack):
/// it lies in the shell's own memory, as far from the app's as that is.
/// Games' list was refused by [`Later`]'s 64 bytes, and so gone at the next
/// start (R1283).
pub struct Large {
    name: ([u8; 20], u8),
    n: u16,
    vals: [u8; LARGE],
}

impl Large {
    /// Nothing asked for.
    pub const NONE: Self = Self {
        name: ([0; 20], 0),
        n: 0,
        vals: [0; LARGE],
    };

    /// As [`Later::keep`], for one record a call.
    pub fn keep(&mut self, name: &[u8], vals: &[u8]) -> bool {
        let k = name.len();
        if k == 0 || self.name.1 > 0 && self.name.0[..self.name.1.into()] != *name {
            return false;
        }
        let (Some(to), Some(vs)) = (self.name.0.get_mut(..k), self.vals.get_mut(..vals.len()))
        else {
            return false;
        };
        to.copy_from_slice(name);
        vs.copy_from_slice(vals);
        (self.name.1, self.n) = (k as u8, vals.len() as u16);
        true
    }

    /// Written, and empty again.
    fn write(&mut self, s: &mut Store<'_>) {
        let k = usize::from(core::mem::take(&mut self.name.1));
        if k > 0 {
            let _ = crate::menu::save_to(s, &self.name.0[..k], &self.vals[..self.n.into()]);
        }
    }
}

/// What the runner answers the app's requests from.
#[derive(Clone, Copy)]
pub struct From<'a, 'c> {
    /// The picture store (its owner set to the app called).
    pub pics: Option<&'a Pics<'static>>,
    /// The organizer, when the app isn't given it: its settings alone are
    /// asked for ([`crate::menu::load`]).
    pub kept: Option<Kept<'a, 'c>>,
    /// Where an app that may only read the organizer has its settings kept
    /// ([`Later`]).
    pub later: Option<&'a RefCell<Later>>,
    /// ... and a long one ([`Large`]).
    pub large: Option<&'a RefCell<Large>>,
}

/// Runs a call behind the app's rights. The bytes are those too long to
/// copy, which the app may read for the call's length; `false`: it faulted.
pub type Run<'r> = dyn FnMut(&mut Call<'_, '_, '_, '_>, &[u8], From<'_, '_>) -> bool + 'r;

/// What an app is given besides its call.
#[derive(Clone, Copy)]
pub struct Own<'l> {
    /// Its own corner pictures ([`Opening::shapes`](crate:Opening)), in
    /// its memory: the shell sets their paint and reads nothing there.
    pub shapes: Option<&'static Shapes>,
    /// It keeps or shows the organizer's records, so it is given them.
    pub records: bool,
    /// It may change them too (false: shows them only, a change refused by
    /// the lent store itself, [`Store::lend_to_read`]).
    pub writes: bool,
    /// Where a long record it asks to keep lies till the call is over, if
    /// it only shows the organizer's.
    pub large: Option<&'l RefCell<Large>>,
}

impl Call<'_, '_, '_, '_> {
    /// Makes the call by `run`, with nothing of the shell's in the app's
    /// hands: what it needs is copied into `room`, and its answer, drawing,
    /// clipboard and organizer are taken out checked, only when the call
    /// came back. `false`: it faulted, or left something that can't be.
    pub fn through(&mut self, room: &mut Room, own: Own<'_>, run: &mut Run<'_>) -> bool {
        self.made(room, own, run).unwrap_or(false)
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn made(&mut self, room: &mut Room, own: Own<'_>, run: &mut Run<'_>) -> Option<bool> {
        use rp_hal_mem::uninit_in;
        let Room {
            left,
            out,
            back,
            bytes,
            pics,
            parts,
        } = room;
        *left = None;
        *out = Answer::new();
        back.sheet.clear();
        back.marks = [0; 5];
        let given = self.op.cx().copied();
        // what the op points at, for the three that point at something (a
        // frame's calls don't: 1 KB and more made and copied for nothing)
        let (m, rest) = uninit_in::<Told>(parts)?;
        let mut many = 0;
        let told: Option<&Told> =
            if matches!(*self.op, Op::System(_) | Op::Weather(_) | Op::Running(_)) {
                let told = m.write(Told {
                    system: system::System::DEFAULT,
                    weather: WeatherNow::NONE,
                    running: [Running {
                        name: system::Name::of(b""),
                        app: 0,
                        on: system::Name::of(b""),
                    }; RUN],
                });
                match &*self.op {
                    Op::System(s) => told.system = **s,
                    Op::Weather(w) => told.weather = **w,
                    Op::Running(list) => {
                        many = list.len().min(RUN);
                        told.running[..many].copy_from_slice(&list[..many]);
                    }
                    _ => {}
                }
                Some(told)
            } else {
                None
            };
        let (m, rest) = uninit_in::<RefCell<Text<64>>>(rest)?;
        let clip = m.write(RefCell::new(
            given.map_or(Text::EMPTY, |cx| cx.clip.borrow().sane()),
        ));
        let (frame, rest) = uninit_in::<Frame>(rest)?;
        let (around, rest) = uninit_in::<Around<'_>>(rest)?;
        let (theirs, rest) = uninit_in::<Ctx<'_, '_>>(rest)?;
        // the organizer waits while the app has it
        let kept = given.and_then(|cx| cx.pim);
        let mut held = kept
            .filter(|_| own.records)
            .and_then(|s| s.try_borrow_mut().ok());
        let reads = held.is_some() && !own.writes;
        let cx = match given {
            Some(cx) => {
                let shapes = own.shapes.unwrap_or(cx.shapes);
                if own.shapes.is_some() {
                    shapes.set_paint(cx.shapes.paint());
                }
                let store = held.as_mut().and_then(|s| s.as_mut()).map(|s| {
                    if own.writes {
                        s.lend()
                    } else {
                        s.lend_to_read()
                    }
                });
                back.marks = store.as_ref().map_or([0; 5], Store::marks);
                let mut forecast = [DayWeather::NONE; DAYS];
                let days = cx.forecast.len().min(DAYS);
                forecast[..days].copy_from_slice(&cx.forecast[..days]);
                let a: &Around<'_> = around.write(Around {
                    fonts: *cx.fonts,
                    look: *cx.look,
                    store: RefCell::new(store),
                    forecast,
                });
                let to: &Ctx<'_, '_> = theirs.write(Ctx {
                    fonts: &a.fonts,
                    look: &a.look,
                    now: cx.now,
                    pics: if cfg!(target_os = "none") {
                        cx.pics.map(|_| &*pics)
                    } else {
                        cx.pics
                    },
                    forecast: &a.forecast[..days],
                    us: cx.us,
                    clock12: cx.clock12,
                    utc_offset: cx.utc_offset,
                    shapes,
                    clip,
                    pim: kept.filter(|_| own.records).map(|_| &a.store),
                    ms: cx.ms,
                    levels: cx.levels,
                    motion: cx.motion,
                });
                Some(to)
            }
            None => None,
        };
        let mut long: &[u8] = &[];
        let op = match &*self.op {
            Op::Draw(..) => Op::Draw(Self::page(frame, given.and(self.op.clip())?), cx?),
            Op::StartDraw(..) => Op::StartDraw(Self::page(frame, given.and(self.op.clip())?), cx?),
            Op::Bars(_, b, _) => Op::Bars(Self::page(frame, given.and(self.op.clip())?), *b, cx?),
            Op::Event(e, _) => Op::Event(*e, cx?),
            Op::StartEvent(e, _) => Op::StartEvent(*e, cx?),
            Op::Radio(n, _) => Op::Radio(*n, cx?),
            Op::MapAnswer(a, m, _) => Op::MapAnswer(*a, *m, cx?),
            Op::NetAnswer(ok, b, _) => Op::NetAnswer(*ok, lent(b, bytes, &mut long), cx?),
            Op::Restore(b) => Op::Restore(lent(b, bytes, &mut long)),
            Op::Log(b) => Op::Log(&mut bytes[..b.len().min(HANDED)]),
            Op::Keep(b) => Op::Keep(&mut bytes[..b.len().min(HANDED)]),
            Op::NetBody(at, b, _) => Op::NetBody(*at, &mut bytes[..b.len().min(HANDED)], cx?),
            Op::System(_) => Op::System(&told?.system),
            Op::Weather(_) => Op::Weather(&told?.weather),
            Op::Running(_) => Op::Running(&told?.running[..many]),
            Op::Face => Op::Face,
            Op::Sound => Op::Sound,
            Op::Suggestions => Op::Suggestions,
            Op::Caps => Op::Caps,
            Op::Change => Op::Change,
            Op::Reopen(i) => Op::Reopen(*i),
            Op::RadioAsk => Op::RadioAsk,
            Op::NetAsk => Op::NetAsk,
            Op::MapAsk => Op::MapAsk,
            Op::CardAsk => Op::CardAsk,
            Op::PlayerAsk => Op::PlayerAsk,
            Op::StartOpened => Op::StartOpened,
            Op::LookedAt(yes) => Op::LookedAt(*yes),
            Op::KeptChanged => Op::KeptChanged,
        };
        let (m, rest) = uninit_in::<Op<'_, '_, '_>>(rest)?;
        let op = m.write(op);
        let (m, _) = uninit_in::<Call<'_, '_, '_, '_>>(rest)?;
        let call = m.write(Call {
            p: self.p.lend(),
            op,
            out,
            back: Some(back),
        });
        let later = RefCell::new(Later::NONE);
        let from = From {
            pics: given.and_then(|cx| cx.pics),
            kept: kept.filter(|_| !own.records),
            later: reads.then_some(&later),
            large: own.large.filter(|_| reads),
        };
        let doubt = |held: &mut Option<core::cell::RefMut<'_, Option<Store<'_>>>>| {
            if let Some(s) = held.as_mut().and_then(|s| s.as_mut()) {
                s.doubt();
            }
        };
        if !run(call, long, from) {
            doubt(&mut held);
            return None;
        }
        // what it left
        if let Op::Log(b) | Op::Keep(b) | Op::NetBody(_, b, _) = &mut *self.op {
            let n = b.len().min(HANDED);
            b[..n].copy_from_slice(&bytes[..n]);
        }
        if let Some(cx) = given {
            *cx.clip.borrow_mut() = clip.get_mut().sane();
            if let Some(s) = held.as_mut().and_then(|s| s.as_mut())
                && !s.adopt(back.marks)
            {
                s.doubt();
                *left = Some(Left::Records);
                return None;
            }
            if let Some(s) = held.as_mut().and_then(|s| s.as_mut()) {
                later.borrow().write(s);
                if let Some(l) = own.large.filter(|_| reads) {
                    l.borrow_mut().write(s);
                }
            }
            let w = With {
                fonts: cx.fonts,
                look: cx.look,
            };
            if let Op::Draw(f, _) | Op::StartDraw(f, _) | Op::Bars(f, ..) = &mut *self.op
                && !back.sheet.draw_on(f, &w)
            {
                let (at, kind) = back.sheet.stopped();
                *left = Some(Left::Drawing(at, kind));
                return None;
            }
        }
        core::mem::swap(self.out, out);
        Some(true)
    }

    /// The app's own frame, empty but for the clip it draws in.
    fn page(slot: &mut core::mem::MaybeUninit<Frame>, clip: rp_draw::Rect) -> &mut Frame {
        let f = Frame::new_in(slot);
        f.clip(Some(clip));
        f
    }
}

/// `b` as the app reads it: copied into `room`, or, longer than that, where
/// it lies (`long`: to be opened to it).
fn lent<'b>(b: &'b [u8], room: &'b mut [u8; HANDED], long: &mut &'b [u8]) -> &'b [u8] {
    match room.get_mut(..b.len()) {
        Some(to) => {
            to.copy_from_slice(b);
            to
        }
        None => {
            *long = b;
            b
        }
    }
}

/// The app's side: `op` done by `p`, its answer written.
#[cfg_attr(target_os = "none", optimize(size))]
pub fn serve(p: &mut dyn Program, op: &mut Op<'_, '_, '_>, out: &mut Answer) {
    match op {
        Op::Draw(f, cx) => p.draw(f, cx),
        Op::Event(e, cx) => out.give(p.event(*e, cx)),
        // (its own words, then the sheet's rows it did: `did`)
        Op::Log(b) => {
            let n = p.log(b);
            out.give(crate::did::say(b, n));
        }
        Op::Sound => out.give(p.sound()),
        Op::Suggestions => out.give(p.suggestions().map(Text::<SUGGESTION>::of)),
        Op::Caps => out.give(p.caps()),
        Op::Change => out.give(p.change()),
        Op::System(s) => out.give(p.system(s)),
        Op::Reopen(i) => out.give(p.reopen(*i)),
        Op::RadioAsk => out.give(p.radio_ask()),
        Op::Radio(n, cx) => out.give(p.radio(*n, cx)),
        Op::NetAsk => out.give(p.net_ask()),
        Op::NetAnswer(ok, body, cx) => out.give(p.net_answer(*ok, body, cx)),
        Op::MapAsk => out.give(p.map_ask()),
        Op::MapAnswer(a, m, cx) => out.give(p.map_answer(*a, *m, cx)),
        Op::CardAsk => out.give(p.card_ask()),
        Op::PlayerAsk => out.give(p.player_ask()),
        Op::NetBody(at, b, cx) => out.give(p.net_body(*at, b, cx)),
        // (a desktop's: an app has no answer)
        _ => {}
    }
}

/// A desktop's side, as [`serve`].
#[cfg_attr(target_os = "none", optimize(size))]
pub fn serve_desk(h: &mut dyn Home, op: &mut Op<'_, '_, '_>, out: &mut Answer) {
    match op {
        Op::Draw(f, cx) => h.draw(f, cx),
        Op::Event(e, cx) => out.give(h.event(*e, cx)),
        Op::StartDraw(f, cx) => h.start_draw(f, cx),
        Op::StartEvent(e, cx) => out.give(h.start_event(*e, cx)),
        Op::StartOpened => h.start_opened(),
        Op::LookedAt(yes) => h.looked_at(*yes),
        Op::System(s) => h.system(s),
        Op::Bars(f, b, cx) => out.give(h.bars(f, *b, cx)),
        Op::Weather(w) => out.give(h.weather(w)),
        Op::Running(list) => h.running(list),
        Op::CardAsk => out.give(h.card_ask()),
        Op::RadioAsk => out.give(h.radio_ask()),
        Op::NetAnswer(ok, body, cx) => out.give(h.card_answer(*ok, body, cx)),
        Op::Keep(b) => out.give(h.keep(b)),
        Op::Restore(b) => h.restore(b),
        Op::KeptChanged => out.give(h.kept_changed()),
        Op::Log(b) => out.give(h.log(b)),
        _ => {}
    }
}
