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

use core::cell::Cell;

use crate::{Ctx, Event, Field, Frame, MapAsk, NetAsk, Pic, Program, Reply, radio, system};
use rp_draw::Argb;

/// Runs the call; `false` when it faulted (and was abandoned there).
pub type Guard = fn(&mut dyn FnMut()) -> bool;

/// A [`Guard`] that only runs the call (host builds and tests).
pub fn unguarded(f: &mut dyn FnMut()) -> bool {
    f();
    true
}

/// An app's program, every call into it guarded.
pub struct Guarded {
    p: &'static mut dyn Program,
    guard: Guard,
    /// It faulted: never called again.
    dead: Cell<bool>,
}

impl Guarded {
    /// `p`, guarded by `guard`.
    pub fn new(p: &'static mut dyn Program, guard: Guard) -> Self {
        Self {
            p,
            guard,
            dead: Cell::new(false),
        }
    }

    /// Whether the program has faulted (the shell closes it and says so).
    #[must_use]
    pub fn fault(&self) -> bool {
        self.dead.get()
    }

    /// `f` on the program by `&mut`, unless it has faulted; whether it ran
    /// to its end. One body for every call (each call's own code is only
    /// its closure: the image's size, ADR-0005).
    fn run(&mut self, f: &mut dyn FnMut(&mut dyn Program)) -> bool {
        if self.dead.get() {
            return false;
        }
        let p = &mut *self.p;
        let ok = (self.guard)(&mut || f(p));
        self.dead.set(!ok);
        ok
    }

    /// `f` on the program by `&`, as [`Self::run`].
    fn look<'a>(&'a self, f: &mut dyn FnMut(&'a dyn Program)) -> bool {
        if self.dead.get() {
            return false;
        }
        let p: &'a dyn Program = &*self.p;
        let ok = (self.guard)(&mut || f(p));
        self.dead.set(!ok);
        ok
    }
}

// Each answer starts as what an app that does nothing would give (an
// event's: close it) and is the program's only when its call ran to the
// end: a call abandoned by a fault never wrote it.
impl Program for Guarded {
    fn title(&self) -> &'static str {
        let mut out = "";
        self.look(&mut |p| out = p.title());
        out
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        let mut out = ("", "");
        self.look(&mut |p| out = p.softkeys());
        out
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.run(&mut |p| p.draw(f, cx));
    }
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let mut out = Reply::Close;
        self.run(&mut |p| out = p.event(e, cx));
        out
    }
    fn accent(&self) -> Option<Argb> {
        let mut out = None;
        self.look(&mut |p| out = p.accent());
        out
    }
    fn over_wallpaper(&self) -> bool {
        let mut out = false;
        self.look(&mut |p| out = p.over_wallpaper());
        out
    }
    fn keyboard(&self) -> Option<Field> {
        let mut out = None;
        self.look(&mut |p| out = p.keyboard());
        out
    }
    fn keyboard_next(&self) -> bool {
        let mut out = false;
        self.look(&mut |p| out = p.keyboard_next());
        out
    }
    fn shows_radios(&self) -> bool {
        let mut out = false;
        self.look(&mut |p| out = p.shows_radios());
        out
    }
    fn quick(&self) -> bool {
        let mut out = false;
        self.look(&mut |p| out = p.quick());
        out
    }
    fn log(&mut self, buf: &mut [u8]) -> usize {
        let mut out = 0;
        self.run(&mut |p| out = p.log(buf));
        out
    }
    fn sound(&mut self) -> Option<u8> {
        let mut out = None;
        self.run(&mut |p| out = p.sound());
        out
    }
    fn suggestions(&self) -> [&[u8]; 3] {
        let mut out: [&[u8]; 3] = [&[], &[], &[]];
        self.look(&mut |p| out = p.suggestions());
        out
    }
    fn caps(&self) -> Option<bool> {
        let mut out = None;
        self.look(&mut |p| out = p.caps());
        out
    }
    fn change(&mut self) -> Option<system::Change> {
        let mut out = None;
        self.run(&mut |p| out = p.change());
        out
    }
    fn system(&mut self, s: &system::System) -> Reply {
        let mut out = Reply::Close;
        self.run(&mut |p| out = p.system(s));
        out
    }
    fn reopen(&mut self, intent: u8) -> bool {
        let mut out = false;
        self.run(&mut |p| out = p.reopen(intent));
        out
    }
    fn radio_ask(&mut self) -> Option<radio::Ask> {
        let mut out = None;
        self.run(&mut |p| out = p.radio_ask());
        out
    }
    fn radio(&mut self, n: radio::Note, cx: &Ctx) -> Reply {
        let mut out = Reply::Close;
        self.run(&mut |p| out = p.radio(n, cx));
        out
    }
    fn net_ask(&mut self) -> Option<NetAsk> {
        let mut out = None;
        self.run(&mut |p| out = p.net_ask());
        out
    }
    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        let mut out = Reply::Close;
        self.run(&mut |p| out = p.net_answer(ok, body, cx));
        out
    }
    fn map_ask(&self) -> Option<MapAsk> {
        let mut out = None;
        self.look(&mut |p| out = p.map_ask());
        out
    }
    fn map_answer(&mut self, ask: MapAsk, map: Option<Pic>, cx: &Ctx) -> Reply {
        let mut out = Reply::Close;
        self.run(&mut |p| out = p.map_answer(ask, map, cx));
        out
    }
    fn card_ask(&mut self) -> Option<NetAsk> {
        let mut out = None;
        self.run(&mut |p| out = p.card_ask());
        out
    }
    fn net_body(&mut self, at: usize, buf: &mut [u8], cx: &Ctx) -> usize {
        let mut out = 0;
        self.run(&mut |p| out = p.net_body(at, buf, cx));
        out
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

    /// A guard whose call "faults" (is abandoned before it runs) once
    /// [`fault_after`]'s count is used up.
    fn faulting(f: &mut dyn FnMut()) -> bool {
        let left = LEFT.with(|c| {
            let v = c.get();
            c.set(v.saturating_sub(1));
            v
        });
        if left == 0 {
            return false;
        }
        f();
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
