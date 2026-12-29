//! All that a program's windows, messages and drawing remember.

use alloc::boxed::Box;
use alloc::vec::Vec;

use super::Cx;
use super::ask::Up;
use super::draw::{Object, Pool};
use super::gles::Drawing;
use super::letters::Letters;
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
    /// Its windows' function; one of [`super::controls`]' for ours.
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
    /// The screen.
    pub screen: Screen,
    /// What of it changed since it was last shown.
    pub changed: Rect,
    /// Drawing's things.
    pub objects: Pool<Object>,
    /// Letters worked out.
    pub letters: Letters,
    /// The program's registry.
    pub reg: Reg,
    /// Its sound.
    pub waves: Waves,
    /// The question it has up.
    pub asked: Option<Up>,
    /// Its 3D drawing; none, or taken by the call being answered.
    pub drawing: Option<Box<Drawing>>,
    /// The recording made of it.
    pub tape: Option<Box<Tape>>,
    /// Playing a recording: whether the build for the emulator made it.
    #[cfg(not(target_os = "none"))]
    pub for_the_model: Option<bool>,
}

impl Default for Desk {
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
            active: 0,
            capture: 0,
            pen: ((0, 0), false),
            tap: (0, (0, 0), 0),
            down: [0; 8],
            pressed: [0; 8],
            again: None,
            hot: Vec::new(),
            screen: Screen { at: 0, w: 0, h: 0 },
            changed: Rect::new(0, 0, 0, 0),
            objects: Pool::new(),
            letters: Letters::new(),
            reg: Reg::new(),
            waves: Waves::new(),
            asked: None,
            drawing: None,
            tape: None,
            #[cfg(not(target_os = "none"))]
            for_the_model: None,
        }
    }

    /// The messages of the thread at `place`.
    pub fn queue(&mut self, place: usize) -> &mut Queue {
        while self.queues.len() <= place {
            self.queues.push(Queue::new());
        }
        &mut self.queues[place]
    }

    /// Whether key `k` is down.
    #[must_use]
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
    pub fn seen(&self, h: u32) -> Vec<Rect> {
        if !self.windows.is_shown(h) {
            return Vec::new();
        }
        let Some(all) = self.windows.bounds(h) else {
            return Vec::new();
        };
        let mut parts = alloc::vec![all.both(self.whole())];
        // (those over it, and over each window it is in)
        let mut at = h;
        while let Some(w) = self.windows.get(at) {
            let over = self.windows.inside(w.parent).take_while(|&o| o != at);
            self.cut(over, &mut parts);
            at = w.parent;
        }
        let clips = |w: &crate::windows::Window| w.style & crate::windows::WS_CLIPCHILDREN != 0;
        if self.windows.get(h).is_some_and(clips) {
            self.cut(self.windows.inside(h), &mut parts);
        }
        parts.retain(|p| !p.is_empty());
        parts
    }

    fn cut(&self, over: impl Iterator<Item = u32>, parts: &mut Vec<Rect>) {
        for o in over.filter(|&o| self.windows.is_shown(o)) {
            if let Some((f, _)) = self.windows.place(o) {
                for p in core::mem::take(parts) {
                    let b = p.both(f);
                    if b.is_empty() {
                        parts.push(p);
                        continue;
                    }
                    parts.extend([
                        Rect::new(p.l, p.t, p.r, b.t),
                        Rect::new(p.l, b.b, p.r, p.b),
                        Rect::new(p.l, b.t, b.l, b.b),
                        Rect::new(b.r, b.t, p.r, b.b),
                    ]);
                    parts.retain(|p| !p.is_empty());
                }
            }
        }
    }

    /// `r` of the screen was drawn on.
    pub fn touch(&mut self, r: Rect) {
        self.changed = self.changed.around(r.both(self.whole()));
    }
}

/// `f` with the desk. Short, and asks nothing of the machine: the program's
/// other threads wait meanwhile.
pub fn desk<R>(cx: &Cx<'_>, f: impl FnOnce(&mut Desk) -> R) -> R {
    let mut f = Some(f);
    let mut got = None;
    cx.m.desk(&mut |d| got = f.take().map(|f| f(d)));
    match got {
        Some(r) => r,
        // (a machine calls what it is given, once)
        None => cx.m.exit(0xCE00_0003),
    }
}
