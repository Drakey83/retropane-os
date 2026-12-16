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
use crate::wire::{Bytes, Wire};
use crate::{Ctx, Event, Frame, MapAsk, Pic, Program, Text, radio, system};

/// The longest suggestion on the keyboard's strip.
pub const SUGGESTION: usize = 24;

/// What is asked of the app.
pub enum Op<'a, 'c> {
    /// [`Program::title`].
    Title,
    /// [`Program::softkeys`].
    Softkeys,
    /// [`Program::draw`].
    Draw(&'a mut Frame, &'a Ctx<'c>),
    /// [`Program::event`].
    Event(Event, &'a Ctx<'c>),
    /// [`Program::accent`].
    Accent,
    /// [`Program::over_wallpaper`].
    OverWallpaper,
    /// [`Program::quick`].
    Quick,
    /// [`Program::shows_radios`].
    ShowsRadios,
    /// [`Program::keyboard`].
    Keyboard,
    /// [`Program::keyboard_next`].
    KeyboardNext,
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
    Radio(radio::Note, &'a Ctx<'c>),
    /// [`Program::net_ask`].
    NetAsk,
    /// [`Program::net_answer`].
    NetAnswer(bool, &'a [u8], &'a Ctx<'c>),
    /// [`Program::map_ask`].
    MapAsk,
    /// [`Program::map_answer`].
    MapAnswer(MapAsk, Option<Pic>, &'a Ctx<'c>),
    /// [`Program::card_ask`].
    CardAsk,
    /// [`Program::net_body`].
    NetBody(usize, &'a mut [u8], &'a Ctx<'c>),
    /// [`Home::start_draw`] (this and what follows: a desktop's alone).
    StartDraw(&'a mut Frame, &'a Ctx<'c>),
    /// [`Home::start_event`].
    StartEvent(Event, &'a Ctx<'c>),
    /// [`Home::start_opened`].
    StartOpened,
    /// [`Home::bars`].
    Bars(&'a mut Frame, Bars, &'a Ctx<'c>),
    /// [`Home::weather`].
    Weather(&'a WeatherNow),
    /// [`Home::running`].
    Running(&'a [Running]),
    /// [`Home::sky`].
    Sky,
    /// [`Home::keep`].
    Keep(&'a mut [u8]),
    /// [`Home::restore`].
    Restore(&'a [u8]),
    /// [`Home::kept_changed`].
    KeptChanged,
    /// [`Home::press_opens`].
    PressOpens,
}

/// What comes back.
pub struct Answer {
    /// The answer, to be checked.
    pub bytes: Bytes,
    /// The app's own words (its title; its softkeys), in its image.
    pub words: [&'static str; 2],
}

impl Answer {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bytes: Bytes::new(),
            words: [""; 2],
        }
    }

    fn give<T: Wire>(&mut self, v: T) {
        self.bytes.give(&v);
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
pub struct Call<'a, 'b, 'c> {
    /// The app's program.
    pub p: Side<'a>,
    /// What is asked.
    pub op: &'a mut Op<'b, 'c>,
    /// The answer.
    pub out: &'a mut Answer,
}

/// The app's answering entry (`rp_hal_user::app_entry!`).
pub fn answer(c: &mut Call<'_, '_, '_>) {
    match &mut c.p {
        Side::App(p) => serve(&mut **p, c.op, c.out),
        Side::Desk(h) => serve_desk(&mut **h, c.op, c.out),
    }
}

/// The most bytes an app hands over in one call (its log's line, a piece
/// of a file it writes).
pub const HANDED: usize = 2048;

/// Memory an app may write during a call: the answer and the bytes it
/// hands over are made here, then copied to the shell's own.
pub struct Room {
    out: Answer,
    bytes: [u8; HANDED],
}

impl Room {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            out: Answer::new(),
            bytes: [0; HANDED],
        }
    }
}

impl Default for Room {
    fn default() -> Self {
        Self::new()
    }
}

impl Call<'_, '_, '_> {
    /// Makes the call by `run`, nothing of the shell's own given the app to
    /// write but what the op lends it (the frame): its answer and bytes
    /// land in `room` and are copied out only when the call came back.
    pub fn through(
        &mut self,
        room: &mut Room,
        run: &mut dyn FnMut(&mut Call<'_, '_, '_>) -> bool,
    ) -> bool {
        let Room { out, bytes } = room;
        *out = Answer::new();
        let p = self.p.lend();
        // (its bytes handed over: as many as it was asked for, at most)
        let ok = match &mut *self.op {
            Op::Log(b) => {
                let n = b.len().min(HANDED);
                let op = &mut Op::Log(&mut bytes[..n]);
                let ok = run(&mut Call { p, op, out });
                if ok {
                    b[..n].copy_from_slice(&bytes[..n]);
                }
                ok
            }
            Op::NetBody(at, b, cx) => {
                let n = b.len().min(HANDED);
                let op = &mut Op::NetBody(*at, &mut bytes[..n], cx);
                let ok = run(&mut Call { p, op, out });
                if ok {
                    b[..n].copy_from_slice(&bytes[..n]);
                }
                ok
            }
            Op::Keep(b) => {
                let n = b.len().min(HANDED);
                let op = &mut Op::Keep(&mut bytes[..n]);
                let ok = run(&mut Call { p, op, out });
                if ok {
                    b[..n].copy_from_slice(&bytes[..n]);
                }
                ok
            }
            op => run(&mut Call { p, op, out }),
        };
        if ok {
            core::mem::swap(self.out, out);
        }
        ok
    }
}

/// The app's side: `op` done by `p`, its answer written.
#[cfg_attr(target_os = "none", optimize(size))]
pub fn serve(p: &mut dyn Program, op: &mut Op<'_, '_>, out: &mut Answer) {
    match op {
        Op::Title => out.words[0] = p.title(),
        Op::Softkeys => out.words = p.softkeys().into(),
        Op::Draw(f, cx) => p.draw(f, cx),
        Op::Event(e, cx) => out.give(p.event(*e, cx)),
        Op::Accent => out.give(p.accent()),
        Op::OverWallpaper => out.give(p.over_wallpaper()),
        Op::Quick => out.give(p.quick()),
        Op::ShowsRadios => out.give(p.shows_radios()),
        Op::Keyboard => out.give(p.keyboard()),
        Op::KeyboardNext => out.give(p.keyboard_next()),
        Op::Log(b) => out.give(p.log(b)),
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
        Op::NetBody(at, b, cx) => out.give(p.net_body(*at, b, cx)),
        // (a desktop's: an app has no answer)
        _ => {}
    }
}

/// A desktop's side, as [`serve`].
#[cfg_attr(target_os = "none", optimize(size))]
pub fn serve_desk(h: &mut dyn Home, op: &mut Op<'_, '_>, out: &mut Answer) {
    match op {
        Op::Title => out.words[0] = h.name(),
        Op::Softkeys => out.words = h.softkeys().into(),
        Op::Draw(f, cx) => h.draw(f, cx),
        Op::Event(e, cx) => out.give(h.event(*e, cx)),
        Op::StartDraw(f, cx) => h.start_draw(f, cx),
        Op::StartEvent(e, cx) => out.give(h.start_event(*e, cx)),
        Op::StartOpened => h.start_opened(),
        Op::System(s) => h.system(s),
        Op::Bars(f, b, cx) => out.give(h.bars(f, *b, cx)),
        Op::Weather(w) => out.give(h.weather(w)),
        Op::Running(list) => h.running(list),
        Op::Keyboard => out.give(h.keyboard()),
        Op::Sky => out.give(h.sky()),
        Op::Quick => out.give(h.quick()),
        Op::CardAsk => out.give(h.card_ask()),
        Op::NetAnswer(ok, body, cx) => out.give(h.card_answer(*ok, body, cx)),
        Op::Keep(b) => out.give(h.keep(b)),
        Op::Restore(b) => h.restore(b),
        Op::KeptChanged => out.give(h.kept_changed()),
        Op::PressOpens => out.give(h.press_opens()),
        _ => {}
    }
}
