//! All that a program's windows, messages and drawing remember.

use alloc::boxed::Box;
use alloc::vec::Vec;

use super::Cx;
use super::ask::Up;
use super::draw::{Dc, Object, Pool};
use super::gles::Drawing;
use super::images::Images;
use super::letters::Letters;
use super::menu::Menus;
use super::play::Playing;
use super::reg::Reg;
use super::tape::Tape;
use super::wave::Waves;
use crate::queue::{Filter, Message, Queue};
use crate::windows::{Rect, Windows};

/// The most windows a program may have at once.
pub const WINDOWS: usize = 128;

/// What the device's keys and stylus did, on the program's own screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// A key, by its Windows number, down (`true`) or up.
    Key(u8, bool),
    /// The stylus: down, or moved while down.
    Pen(i32, i32),
    /// It left.
    Up,
    /// The OS asks the program to end (Power held), once.
    Close,
}

/// A window class.
#[derive(Clone, Debug, Default)]
pub struct Class {
    /// `CS_...`.
    pub style: u32,
    /// Its windows' function; one of [`super::dialog`]'s for ours.
    pub function: u32,
    /// Bytes of each window's own.
    pub extra: u32,
    /// The module that made it.
    pub module: u32,
    /// What its windows are wiped with: a brush, or a system color and one.
    pub back: u32,
    /// Its name, small letters.
    pub name: Vec<u16>,
}

/// A message another thread waits for the answer of.
#[derive(Clone, Copy, Debug)]
pub struct Sent {
    /// Who waits.
    pub from: usize,
    /// The window's thread.
    pub to: usize,
    /// Window, message and its two words.
    pub what: [u32; 4],
    /// 0 waits; 1 is being answered; 2 is answered.
    pub state: u8,
    /// The answer.
    pub answer: u32,
}

/// The screen as the program has it: 16-bit, in its own memory.
#[derive(Clone, Copy, Debug, Default)]
pub struct Screen {
    /// Where it lies; 0: not made yet.
    pub at: u32,
    /// How wide.
    pub w: i32,
    /// How high.
    pub h: i32,
}

/// `RegisterHotKey`'s: its window, number, what is held with it, its key.
#[derive(Clone, Copy, Debug)]
pub struct Hot {
    /// The window told.
    pub window: u32,
    /// The program's number for it.
    pub id: u32,
    /// `MOD_...`.
    pub with: u32,
    /// The key.
    pub key: u8,
}

/// It all.
pub struct Desk {
    /// The windows.
    pub windows: Windows<WINDOWS>,
    /// Their classes.
    pub classes: Vec<Class>,
    /// Each window's name and own bytes.
    pub words: Vec<(u32, Vec<u16>, Vec<u8>)>,
    /// Each thread's messages, by its place.
    pub queues: Vec<Queue>,
    /// Those waited for.
    pub sent: Vec<Sent>,
    /// The window the keys go to.
    pub focus: u32,
    /// Where `_ecvt` leaves its digits, once it was asked.
    pub digits: u32,
    /// The one in front.
    pub active: u32,
    /// The one the stylus goes to wherever it is.
    pub capture: u32,
    /// Where the stylus is, and whether it is down.
    pub pen: ((i32, i32), bool),
    /// The last tap: its window, place and time, for a double one.
    pub tap: (u32, (i32, i32), u32),
    /// Which keys are down.
    pub down: [u32; 8],
    /// Which were pressed since they were last asked after.
    pub pressed: [u32; 8],
    /// The key held, and when it comes again.
    pub again: Option<(u8, u32)>,
    /// `RegisterHotKey`'s.
    pub hot: Vec<Hot>,
    /// The names messages were asked for by.
    pub named: Vec<Vec<u16>>,
    /// `SaveDC`'s: whose, and as it was.
    pub saved: Vec<(u32, Dc)>,
    /// The screen.
    pub screen: Screen,
    /// What of it changed since it was last shown.
    pub changed: Rect,
    /// Its bands of [`BAND`] rows: [`DRAWN`] since they were shown, and
    /// whether the glass has them as they are here ([`KNOWN`]).
    pub bands: [u8; 128],
    /// Drawing's things.
    pub objects: Pool<Object>,
    /// Letters worked out.
    pub letters: Letters,
    /// Its menus, and their bars.
    pub menus: Menus,
    /// The sound file it plays.
    pub playing: Option<Playing>,
    /// Its list boxes' and combo boxes' lines.
    pub lists: Vec<super::lists::List>,
    /// The window last told to paint, and how many had been painted then.
    pub owing: (u32, u32),
    /// When what changed was last shown.
    pub shown: u32,
    /// It draws on the screen's own memory (`GXBeginDraw`), and has never
    /// said that a frame is done.
    pub straight: bool,
    /// Its picture as it was looked at last.
    pub still: super::gx::Still,
    /// It has said so once.
    pub says_done: bool,
    /// It asked for the buttons of a program held upright.
    pub upright: bool,
    /// How often `ShowCursor` was asked for the pointer more than against it.
    pub pointer: i32,
    /// Its picture lists.
    pub images: Vec<Images>,
    /// Its windows' scroll bars: whose, which, then least, most, a page and
    /// where it stands.
    pub scrolls: Vec<(u32, u32, [i32; 4])>,
    /// The program's registry.
    pub reg: Reg,
    /// Its sound.
    pub waves: Waves,
    /// The question it has up.
    pub asked: Option<Up>,
    /// The frame counter over its 2D pictures: whether it is wanted is
    /// known. The counter is taken while it is drawn.
    pub counts: bool,
    /// That counter.
    pub counter: Option<Box<super::fps::Flat>>,
    /// Its 3D drawing; none, or taken by the call being answered.
    pub drawing: Option<Box<Drawing>>,
    /// The recording made of it.
    pub tape: Option<Box<Tape>>,
    /// Playing a recording: whether the build for the emulator made it.
    #[cfg(not(target_os = "none"))]
    pub for_the_model: Option<bool>,
}

impl Default for Desk {
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn default() -> Self {
        Self::new()
    }
}

impl Desk {
    /// Nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            windows: Windows::new(1),
            classes: Vec::new(),
            words: Vec::new(),
            queues: Vec::new(),
            sent: Vec::new(),
            focus: 0,
            digits: 0,
            active: 0,
            capture: 0,
            pen: ((0, 0), false),
            tap: (0, (0, 0), 0),
            down: [0; 8],
            pressed: [0; 8],
            again: None,
            hot: Vec::new(),
            named: Vec::new(),
            saved: Vec::new(),
            screen: Screen { at: 0, w: 0, h: 0 },
            changed: Rect::new(0, 0, 0, 0),
            bands: [0; 128],
            objects: Pool::new(),
            letters: Letters::new(),
            menus: Menus::new(),
            playing: None,
            lists: Vec::new(),
            owing: (0, 0),
            shown: 0,
            straight: false,
            still: super::gx::Still::NEW,
            says_done: false,
            upright: false,
            // (as on a Windows with no mouse)
            pointer: -1,
            images: Vec::new(),
            scrolls: Vec::new(),
            reg: Reg::new(),
            waves: Waves::new(),
            asked: None,
            counts: false,
            counter: None,
            drawing: None,
            tape: None,
            #[cfg(not(target_os = "none"))]
            for_the_model: None,
        }
    }

    /// The messages of the thread at `place`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn queue(&mut self, place: usize) -> &mut Queue {
        while self.queues.len() <= place {
            self.queues.push(Queue::new());
        }
        &mut self.queues[place]
    }

    /// Whether key `k` is down.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn is_down(&self, k: u8) -> bool {
        self.down[usize::from(k >> 5)] & 1 << (k & 31) != 0
    }

    /// The whole screen.
    #[must_use]
    pub const fn whole(&self) -> Rect {
        Rect::new(0, 0, self.screen.w, self.screen.h)
    }

    /// The next message for the thread at `place`, as `PeekMessage` says:
    /// for `window` (0: any of the thread's) and those inside it.
    pub fn next(
        &mut self,
        place: usize,
        window: u32,
        (from, to): (u32, u32),
        now: u32,
        take: bool,
    ) -> Option<Message> {
        self.queue(place);
        let windows = &self.windows;
        let family = |h: u32| match window {
            0 => true,
            u32::MAX => h == 0,
            w => windows.is_in(h, w),
        };
        let f = Filter {
            family: &family,
            from,
            to,
        };
        let thread = place as u8;
        self.queues[place].next(&f, now, take, |wanted| windows.to_paint(thread, wanted))
    }

    /// The parts of window `h`'s inside that are not under another window,
    /// on the screen. Nearly always one.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn seen(&self, h: u32) -> Vec<Rect> {
        if !self.windows.is_shown(h) {
            return Vec::new();
        }
        self.windows
            .bounds(h)
            .map_or_else(Vec::new, |all| self.uncovered(h, all, true))
    }

    /// The same of all of window `h`, its edge too.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn seen_whole(&self, h: u32) -> Vec<Rect> {
        let all = self.windows.place(h).map(|p| p.0);
        let all = all.filter(|_| self.windows.is_shown(h));
        all.and_then(|f| self.windows.past_edges(h, f))
            .map_or_else(Vec::new, |all| self.uncovered(h, all, false))
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn uncovered(&self, h: u32, all: Rect, inside: bool) -> Vec<Rect> {
        let mut parts = alloc::vec![all.both(self.whole())];
        // (those over it, and over each window it is in)
        let mut at = h;
        while let Some(w) = self.windows.get(at) {
            let over = self.windows.inside(w.parent).take_while(|&o| o != at);
            self.cut(over, &mut parts);
            at = w.parent;
        }
        let clips = |w: &crate::windows::Window| w.style & crate::windows::WS_CLIPCHILDREN != 0;
        if inside && self.windows.get(h).is_some_and(clips) {
            self.cut(self.windows.inside(h), &mut parts);
        }
        parts.retain(|p| !p.is_empty());
        parts
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn cut(&self, over: impl Iterator<Item = u32>, parts: &mut Vec<Rect>) {
        let covers =
            |&o: &u32| self.windows.is_shown(o) && !self.windows.get(o).is_some_and(|w| w.round);
        for o in over.filter(covers) {
            if let Some((f, _)) = self.windows.place(o) {
                cut(parts, f);
            }
        }
    }

    /// `r` of the screen was drawn on.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn touch(&mut self, r: Rect) {
        self.changed = self.changed.around(r.both(self.whole()));
        self.drawn(r.t, r.b, 0);
    }

    /// Rows `t..b` were drawn on; `not` [`KNOWN`]: unless the glass has
    /// them as they are.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn drawn(&mut self, t: i32, b: i32, not: u8) {
        for k in t / BAND..(b + BAND - 1) / BAND {
            if let Some(band) = self.bands.get_mut(k as usize).filter(|b| **b & not == 0) {
                *band |= DRAWN;
            }
        }
    }

    /// What is to be shown: the screen, the part drawn on, and the runs of
    /// rows in it that aren't on the glass yet.
    ///
    /// Iterate: Windows Mobile sends whatever a program draws over the bus
    /// to the display's memory, 33 MB a second at best, so a still picture
    /// drawn again costs as much as a new one (a full screen: 18.6 ms).
    /// Rows that came out as they were ([`super::gdi`]'s copy says) stay.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn due(&mut self) -> (Screen, Rect, Vec<Rect>) {
        let part = core::mem::take(&mut self.changed);
        let (w, h) = (self.screen.w, self.screen.h);
        let mut runs: Vec<Rect> = Vec::new();
        for (k, band) in (0..).step_by(BAND as usize).zip(&mut self.bands) {
            let all = Rect::new(0, k, w, (k + BAND).min(h));
            let r = all.both(part);
            if *band & DRAWN == 0 || r.is_empty() {
                continue;
            }
            *band = if r == all { KNOWN } else { *band & KNOWN };
            match runs.last_mut() {
                Some(run) if run.b == r.t => run.b = r.b,
                _ => runs.push(r),
            }
        }
        (self.screen, part, runs)
    }
}

/// Rows shown together.
const BAND: i32 = 8;
/// A band's bit: drawn on since it was shown.
pub const DRAWN: u8 = 1;
/// The other: the glass has it as it is here.
pub const KNOWN: u8 = 2;

/// `f` cut out of `parts`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn cut(parts: &mut Vec<Rect>, f: Rect) {
    let all = core::mem::take(parts);
    parts.extend(
        all.iter()
            .flat_map(|p| p.without(f))
            .filter(|p| !p.is_empty()),
    );
}

/// The desk, held: other threads wait until it is dropped.
#[cfg(target_os = "none")]
pub type Held<'a> = rp_hal_ce::Taken<'a, Desk>;
#[cfg(not(target_os = "none"))]
/// The same on the PC.
pub type Held<'a> = core::cell::RefMut<'a, Desk>;

/// `f` with the desk. Short, and asks nothing of the machine: the program's
/// other threads wait meanwhile.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn desk<R>(cx: &Cx<'_>, f: impl FnOnce(&mut Desk) -> R) -> R {
    f(&mut cx.m.desk())
}
