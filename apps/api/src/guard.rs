//! An app whose fault closes the app, not the OS (R694; the owner,
//! 2026-12-11: "fix the crash and make it restart instead of dying").
//!
//! Kit os-0018 crashed twice in the Pages app's code and each time took
//! the whole OS back to the loader: an app's code runs in the shell's
//! thread (program.rs), and every call into it (its draw, its keys, its
//! card face) is a call the shell can't survive a fault in. [`Guarded`]
//! makes each of those calls through a [`Guard`]: the device's runs the
//! call with the CPU's fault path armed to come back to it
//! (`rp_hal_pxa27x::rt::guarded`), so a fault anywhere inside returns
//! `false` with the shell's stack as it was at the call. From then the app
//! is never called again: every call answers as an app that does nothing
//! would, its events answer [`Reply::Close`], and the shell, seeing
//! [`Guarded::fault`], closes it and says so.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile ran each app as a
//! process and showed "a native exception has occurred" when one faulted,
//! but a fault in the shell's own process (GWES) needed a soft reset;
//! Android kills a crashed app's process and shows "has stopped", and a
//! crash in its system server restarts the whole framework (a soft reboot
//! of about 10 s). Ours keeps the app in the shell's address space (no
//! process switch on every draw, ADR-0016's test stage) and still loses
//! only the app: no process boundary to pay for, the shell's own state
//! untouched by an app's fault, and the app's window closed within the
//! frame. Host builds guard with [`unguarded`] (a host test's panic is
//! its own report).

use core::cell::{Cell, RefCell};

use crate::call::{Answer, Call, Op, SUGGESTION, Side, answer};
use crate::desktop::{Bars, Home, Running, WeatherNow};
use crate::wire::Wire;
use crate::{Ctx, Event, Field, Frame, MapAsk, NetAsk, Pic, Program, Reply, Text, radio, system};
use rp_draw::Argb;

/// Runs the call; `false` when it faulted (and was abandoned there).
pub type Guard = fn(&mut Call<'_, '_, '_>) -> bool;

/// A [`Guard`] that only runs the call (host builds and tests). On the
/// device no app is called before the OS's own guard is set, so it refuses
/// there, and the shell carries no second copy of the apps' answering.
pub fn unguarded(c: &mut Call<'_, '_, '_>) -> bool {
    if cfg!(target_os = "none") {
        return false;
    }
    answer(c);
    true
}

/// An app's program, every call into it one guarded message
/// ([`crate::call`], O5 P1).
pub struct Guarded {
    p: RefCell<Side<'static>>,
    guard: Guard,
    /// It faulted: never called again.
    dead: Cell<bool>,
}

impl Guarded {
    /// `p`, guarded by `guard`.
    pub fn new(p: &'static mut dyn Program, guard: Guard) -> Self {
        Self {
            p: RefCell::new(Side::App(p)),
            guard,
            dead: Cell::new(false),
        }
    }

    /// Whether the program has faulted (the shell closes it and says so).
    #[must_use]
    pub fn fault(&self) -> bool {
        self.dead.get()
    }

    /// `op` asked of the program, unless it has faulted; whether it ran to
    /// its end. One body for every call (the image's size, ADR-0005).
    #[inline(never)]
    fn call(&self, mut op: Op<'_, '_>, out: &mut Answer) -> bool {
        if self.dead.get() {
            return false;
        }
        let Ok(mut p) = self.p.try_borrow_mut() else {
            return false;
        };
        let ok = (self.guard)(&mut Call {
            p: p.lend(),
            op: &mut op,
            out,
        });
        self.dead.set(!ok);
        ok
    }

    /// The answer to `op`, or `none`: what an app that does nothing would
    /// say, when the call was abandoned by a fault or its answer isn't one.
    fn ask<T: Wire>(&self, op: Op<'_, '_>, none: T) -> T {
        let mut out = Answer::new();
        if !self.call(op, &mut out) {
            return none;
        }
        out.bytes.take().unwrap_or(none)
    }

    /// The keyboard strip's suggestions ([`Program::suggestions`]), copied
    /// out of the program.
    #[must_use]
    pub fn suggested(&self) -> [Text<SUGGESTION>; 3] {
        self.ask(Op::Suggestions, [Text::EMPTY; 3])
    }
}

// (`suggestions` isn't here: it lends the program's own memory;
// [`Guarded::suggested`] copies.)
impl Program for Guarded {
    fn title(&self) -> &'static str {
        let mut out = Answer::new();
        self.call(Op::Title, &mut out);
        out.words[0]
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        let mut out = Answer::new();
        self.call(Op::Softkeys, &mut out);
        out.words.into()
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.call(Op::Draw(f, cx), &mut Answer::new());
    }
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.ask(Op::Event(e, cx), Reply::Close)
    }
    fn accent(&self) -> Option<Argb> {
        self.ask(Op::Accent, None)
    }
    fn over_wallpaper(&self) -> bool {
        self.ask(Op::OverWallpaper, false)
    }
    fn keyboard(&self) -> Option<Field> {
        self.ask(Op::Keyboard, None)
    }
    fn keyboard_next(&self) -> bool {
        self.ask(Op::KeyboardNext, false)
    }
    fn shows_radios(&self) -> bool {
        self.ask(Op::ShowsRadios, false)
    }
    fn quick(&self) -> bool {
        self.ask(Op::Quick, false)
    }
    fn log(&mut self, buf: &mut [u8]) -> usize {
        let room = buf.len();
        self.ask(Op::Log(buf), 0).min(room)
    }
    fn sound(&mut self) -> Option<u8> {
        self.ask(Op::Sound, None)
    }
    fn caps(&self) -> Option<bool> {
        self.ask(Op::Caps, None)
    }
    fn change(&mut self) -> Option<system::Change> {
        self.ask(Op::Change, None)
    }
    fn system(&mut self, s: &system::System) -> Reply {
        self.ask(Op::System(s), Reply::Close)
    }
    fn reopen(&mut self, intent: u8) -> bool {
        self.ask(Op::Reopen(intent), false)
    }
    fn radio_ask(&mut self) -> Option<radio::Ask> {
        self.ask(Op::RadioAsk, None)
    }
    fn radio(&mut self, n: radio::Note, cx: &Ctx) -> Reply {
        self.ask(Op::Radio(n, cx), Reply::Close)
    }
    fn net_ask(&mut self) -> Option<NetAsk> {
        self.ask(Op::NetAsk, None)
    }
    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        self.ask(Op::NetAnswer(ok, body, cx), Reply::Close)
    }
    fn map_ask(&self) -> Option<MapAsk> {
        self.ask(Op::MapAsk, None)
    }
    fn map_answer(&mut self, ask: MapAsk, map: Option<Pic>, cx: &Ctx) -> Reply {
        self.ask(Op::MapAnswer(ask, map, cx), Reply::Close)
    }
    fn card_ask(&mut self) -> Option<NetAsk> {
        self.ask(Op::CardAsk, None)
    }
    fn net_body(&mut self, at: usize, buf: &mut [u8], cx: &Ctx) -> usize {
        let room = buf.len();
        self.ask(Op::NetBody(at, buf, cx), 0).min(room)
    }
}

/// A desktop's program (Classic), guarded as an app's is. A type of its
/// own: an app's and a desktop's calls share names, not meanings.
pub struct GuardedDesk(Guarded);

impl GuardedDesk {
    /// `h`, guarded by `guard`.
    pub fn new(h: &'static mut dyn Home, guard: Guard) -> Self {
        Self(Guarded {
            p: RefCell::new(Side::Desk(h)),
            guard,
            dead: Cell::new(false),
        })
    }

    /// Whether it has faulted (the shell makes Modern home).
    #[must_use]
    pub fn fault(&self) -> bool {
        self.0.fault()
    }
}

impl Home for GuardedDesk {
    fn name(&self) -> &'static str {
        self.0.title()
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        self.0.softkeys()
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.0.draw(f, cx);
    }
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.0.ask(Op::Event(e, cx), Reply::Nothing)
    }
    fn start_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.0.call(Op::StartDraw(f, cx), &mut Answer::new());
    }
    fn start_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.0.ask(Op::StartEvent(e, cx), Reply::Close)
    }
    fn start_opened(&mut self) {
        self.0.call(Op::StartOpened, &mut Answer::new());
    }
    fn system(&mut self, s: &system::System) {
        self.0.call(Op::System(s), &mut Answer::new());
    }
    fn bars(&mut self, f: &mut Frame, b: Bars, cx: &Ctx) -> bool {
        self.0.ask(Op::Bars(f, b, cx), false)
    }
    fn weather(&mut self, w: &WeatherNow) -> Reply {
        self.0.ask(Op::Weather(w), Reply::Nothing)
    }
    fn running(&mut self, list: &[Running]) {
        self.0.call(Op::Running(list), &mut Answer::new());
    }
    fn keyboard(&self) -> Option<Field> {
        self.0.keyboard()
    }
    fn sky(&self) -> bool {
        self.0.ask(Op::Sky, false)
    }
    fn quick(&self) -> bool {
        self.0.quick()
    }
    fn card_ask(&mut self) -> Option<NetAsk> {
        self.0.card_ask()
    }
    fn card_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        self.0.ask(Op::NetAnswer(ok, body, cx), Reply::Nothing)
    }
    fn keep(&self, out: &mut [u8]) -> usize {
        let room = out.len();
        self.0.ask(Op::Keep(out), 0).min(room)
    }
    fn restore(&mut self, kept: &[u8]) {
        self.0.call(Op::Restore(kept), &mut Answer::new());
    }
    fn kept_changed(&mut self) -> bool {
        self.0.ask(Op::KeptChanged, false)
    }
    fn press_opens(&self) -> Option<system::Place> {
        self.0.ask(Op::PressOpens, None)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;

    /// An app that counts its sounds.
    struct Counting(u8);

    impl Program for Counting {
        fn title(&self) -> &'static str {
            "Counting"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("Menu", "Done")
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &Ctx) {}
        fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
            Reply::Nothing
        }
        fn sound(&mut self) -> Option<u8> {
            self.0 += 1;
            Some(self.0)
        }
    }

    std::thread_local! {
        /// Calls the test's guard lets through before one "faults".
        static LEFT: Cell<u32> = const { Cell::new(u32::MAX) };
    }

    /// An app that says and hands over more than it may.
    struct Wordy;

    impl Program for Wordy {
        fn title(&self) -> &'static str {
            "Wordy"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("A", "B")
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &Ctx) {}
        fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
            Reply::Nothing
        }
        fn log(&mut self, buf: &mut [u8]) -> usize {
            buf.fill(b'x');
            usize::MAX
        }
    }

    std::thread_local! {
        static ROOM: RefCell<crate::call::Room> = const { RefCell::new(crate::call::Room::new()) };
        static CRASHES: Cell<bool> = const { Cell::new(false) };
    }

    /// The device's way: through a room of the app's own, the call perhaps
    /// lost after the app wrote there.
    fn through_a_room(c: &mut Call<'_, '_, '_>) -> bool {
        ROOM.with_borrow_mut(|r| {
            c.through(r, &mut |c| {
                answer(c);
                !CRASHES.get()
            })
        })
    }

    #[test]
    fn a_call_through_the_room_answers_as_a_plain_one() {
        let mut g = Guarded::new(Box::leak(Box::new(Counting(6))), through_a_room);
        assert_eq!((g.title(), g.softkeys()), ("Counting", ("Menu", "Done")));
        assert_eq!((g.sound(), g.sound()), (Some(7), Some(8)));
        let mut g = Guarded::new(Box::leak(Box::new(Wordy)), through_a_room);
        let mut small = [b'-'; 8];
        assert_eq!(g.log(&mut small[..5]), 5);
        assert_eq!(&small, b"xxxxx---");
        // longer than the room: what fits, the rest as it was
        let mut long = std::vec![b'-'; crate::call::HANDED + 10];
        assert_eq!(g.log(&mut long), crate::call::HANDED + 10);
        assert!(long[..crate::call::HANDED].iter().all(|&b| b == b'x'));
        assert!(long[crate::call::HANDED..].iter().all(|&b| b == b'-'));
    }

    #[test]
    fn a_faulted_call_leaves_the_shells_bytes_alone() {
        let mut g = Guarded::new(Box::leak(Box::new(Wordy)), through_a_room);
        CRASHES.set(true);
        let mut b = [b'-'; 8];
        assert_eq!(g.log(&mut b), 0);
        CRASHES.set(false);
        assert_eq!(&b, b"--------");
        assert!(g.fault());
    }

    /// A guard whose call "faults" (is abandoned before it runs) once
    /// [`fault_after`]'s count is used up.
    fn faulting(c: &mut Call<'_, '_, '_>) -> bool {
        let left = LEFT.with(|c| {
            let v = c.get();
            c.set(v.saturating_sub(1));
            v
        });
        if left == 0 {
            return false;
        }
        answer(c);
        true
    }

    fn fault_after(n: u32) {
        LEFT.with(|c| c.set(n));
    }

    fn leak(c: Counting) -> &'static mut Counting {
        Box::leak(Box::new(c))
    }

    #[test]
    fn a_guarded_app_answers_as_itself_until_it_faults_then_never_runs_again() {
        fault_after(2); // a sound, its softkeys; the next faults
        let mut g = Guarded::new(leak(Counting(0)), faulting);
        assert!(!g.fault());
        assert_eq!(g.sound(), Some(1));
        assert_eq!(g.softkeys(), ("Menu", "Done"));
        // the fault: the call abandoned, the app marked, its title kept
        assert_eq!(g.sound(), None);
        assert!(g.fault());
        // never called again, whatever the guard would do now
        fault_after(u32::MAX);
        assert_eq!(g.sound(), None);
        assert_eq!(g.softkeys(), ("", ""));
        assert_eq!(g.title(), "");
    }

    #[test]
    fn an_app_whose_first_call_faults_is_never_called_again() {
        fault_after(0);
        let mut g = Guarded::new(leak(Counting(0)), faulting);
        assert_eq!(g.title(), "");
        assert!(g.fault());
        fault_after(u32::MAX);
        assert_eq!(g.sound(), None);
    }

    #[test]
    fn unguarded_runs_the_call() {
        let mut g = Guarded::new(leak(Counting(0)), unguarded);
        assert_eq!(g.sound(), Some(1));
        assert_eq!(g.sound(), Some(2));
        assert_eq!(g.title(), "Counting");
        assert!(!g.fault());
    }
}
