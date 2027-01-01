//! An app whose fault closes the app, not the OS (R694; 2026-12-11).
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

use crate::call::{Answer, Call, Face, Op, SUGGESTION, Side};
use crate::desktop::{Bars, Home, Running, WeatherNow};
use crate::wire::Wire;
use crate::{Ctx, Event, Field, Frame, MapAsk, NetAsk, Pic, Program, Reply, Text, radio, system};
use rp_draw::Argb;

/// Runs the call; `false` when it faulted (and was abandoned there).
pub type Guard = fn(&mut Call<'_, '_, '_, '_>) -> bool;

/// The [`Guard`] before the OS sets its own. On the device no app is called
/// before that, so it refuses there, and the shell carries no second copy
/// of the apps' answering. On the PC it makes the call as the device's does,
/// through the wall with a room between ([`Call::through`]), and an app's
/// leaving something the wall can't take is a panic that names it: so every
/// host test of a screen is a test of the wall too. (Until 2026-12-16 the
/// PC's only ran the call: the X51v's Music was closed at its Songs tab with
/// every host test of that tab green.)
pub fn unguarded(c: &mut Call<'_, '_, '_, '_>) -> bool {
    #[cfg(target_os = "none")]
    {
        let _ = c;
        false
    }
    #[cfg(not(target_os = "none"))]
    walled(c)
}

/// A design mock-up's page, called with no wall between: its pictures are
/// files of the PC's, which no app on the device may draw from its own
/// memory. Never an app's, whose tests go through [`unguarded`].
#[cfg(not(target_os = "none"))]
pub fn mocked(c: &mut Call<'_, '_, '_, '_>) -> bool {
    crate::call::answer(c);
    true
}

/// `p`'s drawing put on `f` as the device puts it there, through the wall:
/// what an app's own tests draw its screens with, so each of them is a test
/// of the wall.
#[cfg(not(target_os = "none"))]
pub fn draw_through(p: &mut (dyn Program + 'static), f: &mut Frame, cx: &Ctx<'_, '_>) {
    let _ = walled(&mut Call {
        p: Side::App(p),
        op: &mut Op::Draw(f, cx),
        out: &mut Answer::new(),
        back: None,
    });
}

#[cfg(not(target_os = "none"))]
fn walled(c: &mut Call<'_, '_, '_, '_>) -> bool {
    extern crate std;
    use crate::call::{Own, Room, answer};
    use std::boxed::Box;
    std::thread_local! {
        static ROOM: RefCell<&'static mut Room> =
            RefCell::new(Room::new_in(Box::leak(Box::new_uninit())));
    }
    let own = Own {
        shapes: None,
        records: true,
        writes: true,
        large: None,
    };
    ROOM.with_borrow_mut(|room| {
        let ok = c.through(room, own, &mut |c, _, _| {
            answer(c);
            if let Op::Draw(f, _) | Op::StartDraw(f, _) | Op::Bars(f, ..) = &*c.op {
                // (past its first, the clip it was given)
                f.audit_lend(1);
            }
            true
        });
        assert!(ok, "the wall can't take what the app left: {:?}", room.left);
        ok
    })
}

/// An app's program, every call into it one guarded message
/// ([`crate::call`], O5 P1).
pub struct Guarded {
    p: RefCell<Side<'static>>,
    guard: Guard,
    /// It faulted: never called again.
    dead: Cell<bool>,
    /// What it said of itself at the last call ([`Face`]); `None` before
    /// its first.
    face: Cell<Option<Face>>,
    /// The questions ([`Poll`]) it had nothing to say to, a bit each: once
    /// since its last other call, and twice.
    quiet: Cell<[u8; 2]>,
    /// The title and softkeys of an app left ([`Guarded::left`]), in the
    /// shell's memory: the app's own goes when it is put away.
    own: [Text<32>; 3],
}

/// The questions the shell asks again and again, most of them answered with
/// nothing. What an app has to say changes only in a call, so one that has
/// said nothing twice running isn't asked again before its next other call
/// (O5: 223,243 such calls in one replay on the X51v beside 1,663 drawings,
/// 75 us each behind the wall, card log 0128). Twice, not once: an app may
/// step through several things it could ask, one an asking.
#[derive(Clone, Copy)]
enum Poll {
    Log,
    Sound,
    Change,
    Radio,
    Net,
    Map,
    Card,
    Kept,
}

impl Guarded {
    /// `p`, guarded by `guard`.
    pub fn new(p: &'static mut dyn Program, guard: Guard) -> Self {
        Self {
            p: RefCell::new(Side::App(p)),
            guard,
            dead: Cell::new(false),
            face: Cell::new(None),
            quiet: Cell::new([0; 2]),
            own: [Text::EMPTY; 3],
        }
    }

    /// It is left, and may be put away with its memory: its words copied
    /// out, and nothing of it pointed at any more (R1508: a card flicked
    /// aside showed the next app's bar with words read from memory given
    /// back, a data abort). Its next call says them anew.
    pub fn left(&mut self) {
        let mut face = self.face();
        self.own = face.words.map(|w| Text::of(w.as_bytes()));
        face.words = [""; 3];
        self.face.set(Some(face));
    }

    /// The title and softkeys it had when [`Self::left`].
    #[must_use]
    pub fn left_words(&self) -> [&str; 3] {
        [0, 1, 2].map(|i| core::str::from_utf8(self.own[i].get()).unwrap_or(""))
    }

    /// Whether the program has faulted (the shell closes it and says so).
    #[must_use]
    pub fn fault(&self) -> bool {
        self.dead.get()
    }

    /// `op` asked of the program, unless it has faulted; whether it ran to
    /// its end. One body for every call (the image's size, ADR-0005).
    #[inline(never)]
    fn call(&self, mut op: Op<'_, '_, '_>, out: &mut Answer) -> bool {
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
            back: None,
        });
        self.dead.set(!ok);
        self.face.set(out.face().filter(|_| ok));
        self.quiet.set([0; 2]);
        ok
    }

    /// `q` asked, unless it has nothing to say ([`Poll`]); `said`: whether
    /// an answer is something.
    fn poll<T: Wire>(&self, q: Poll, op: Op<'_, '_, '_>, none: T, said: fn(&T) -> bool) -> T {
        let (bit, [once, twice]) = (1u8 << q as u8, self.quiet.get());
        if twice & bit != 0 {
            return none;
        }
        let v = self.ask(op, none);
        if !said(&v) {
            self.quiet.set([once | bit, twice | once & bit]);
        }
        v
    }

    /// What it says of itself now: kept from its last call, since only a
    /// call changes it. One that has faulted says nothing.
    fn face(&self) -> Face {
        if self.dead.get() {
            return Face::NONE;
        }
        if self.face.get().is_none() {
            self.call(Op::Face, &mut Answer::new());
        }
        self.face.get().unwrap_or(Face::NONE)
    }

    /// The answer to `op`, or `none`: what an app that does nothing would
    /// say, when the call was abandoned by a fault or its answer isn't one.
    fn ask<T: Wire>(&self, op: Op<'_, '_, '_>, none: T) -> T {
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
        self.face().words[0]
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        let [_, left, right] = self.face().words;
        (left, right)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.call(Op::Draw(f, cx), &mut Answer::new());
    }
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.ask(Op::Event(e, cx), Reply::Close)
    }
    fn accent(&self) -> Option<Argb> {
        self.face().accent
    }
    fn over_wallpaper(&self) -> bool {
        self.face().over_wallpaper
    }
    fn keyboard(&self) -> Option<Field> {
        self.face().keyboard
    }
    fn keyboard_next(&self) -> bool {
        self.face().keyboard_next
    }
    fn shows_radios(&self) -> bool {
        self.face().shows_radios
    }
    fn written_on(&self) -> bool {
        self.face().written_on
    }
    fn paced(&self) -> crate::Paced {
        self.face().paced
    }
    fn quick(&self) -> bool {
        self.face().quick
    }
    fn log(&mut self, buf: &mut [u8]) -> usize {
        let room = buf.len();
        self.poll(Poll::Log, Op::Log(buf), 0, |n| *n > 0).min(room)
    }
    fn sound(&mut self) -> Option<u8> {
        self.poll(Poll::Sound, Op::Sound, None, Option::is_some)
    }
    fn caps(&self) -> Option<bool> {
        self.ask(Op::Caps, None)
    }
    fn change(&mut self) -> Option<system::Change> {
        self.poll(Poll::Change, Op::Change, None, Option::is_some)
    }
    fn system(&mut self, s: &system::System) -> Reply {
        self.ask(Op::System(s), Reply::Close)
    }
    fn reopen(&mut self, intent: u8) -> bool {
        self.ask(Op::Reopen(intent), false)
    }
    fn radio_ask(&mut self) -> Option<radio::Ask> {
        self.poll(Poll::Radio, Op::RadioAsk, None, Option::is_some)
    }
    fn radio(&mut self, n: radio::Note, cx: &Ctx) -> Reply {
        self.ask(Op::Radio(n, cx), Reply::Close)
    }
    fn net_ask(&mut self) -> Option<NetAsk> {
        self.poll(Poll::Net, Op::NetAsk, None, Option::is_some)
    }
    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        self.ask(Op::NetAnswer(ok, body, cx), Reply::Close)
    }
    fn map_ask(&self) -> Option<MapAsk> {
        self.poll(Poll::Map, Op::MapAsk, None, Option::is_some)
    }
    fn map_answer(&mut self, ask: MapAsk, map: Option<Pic>, cx: &Ctx) -> Reply {
        self.ask(Op::MapAnswer(ask, map, cx), Reply::Close)
    }
    fn card_ask(&mut self) -> Option<NetAsk> {
        self.poll(Poll::Card, Op::CardAsk, None, Option::is_some)
    }
    fn player_waits(&self) -> bool {
        self.face().player_waits
    }
    fn whole(&self) -> bool {
        self.face().whole
    }
    fn film_at(&self) -> Option<u16> {
        self.face().film_at
    }
    fn player_ask(&mut self) -> Option<NetAsk> {
        self.ask(Op::PlayerAsk, None)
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
            face: Cell::new(None),
            quiet: Cell::new([0; 2]),
            own: [Text::EMPTY; 3],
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
    fn looked_at(&mut self, yes: bool) {
        self.0.call(Op::LookedAt(yes), &mut Answer::new());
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
        self.0.face().sky
    }
    fn quick(&self) -> bool {
        self.0.quick()
    }
    fn next(&self) -> Option<u32> {
        self.0.face().next
    }
    fn card_ask(&mut self) -> Option<NetAsk> {
        self.0.card_ask()
    }
    fn card_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        self.0.ask(Op::NetAnswer(ok, body, cx), Reply::Nothing)
    }
    fn radio_ask(&mut self) -> Option<radio::Ask> {
        self.0.ask(Op::RadioAsk, None)
    }
    fn keep(&self, out: &mut [u8]) -> usize {
        let room = out.len();
        self.0.ask(Op::Keep(out), 0).min(room)
    }
    fn restore(&mut self, kept: &[u8]) {
        self.0.call(Op::Restore(kept), &mut Answer::new());
    }
    fn log(&mut self, out: &mut [u8]) -> usize {
        let room = out.len();
        self.0.ask(Op::Log(out), 0).min(room)
    }
    fn kept_changed(&mut self) -> bool {
        self.0.poll(Poll::Kept, Op::KeptChanged, false, |k| *k)
    }
    fn press_opens(&self) -> Option<system::Place> {
        self.0.face().press_opens
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::call::answer;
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
        static CRASHES: Cell<bool> = const { Cell::new(false) };
    }

    /// The device's way: through a room of the app's own, the call perhaps
    /// lost after the app wrote there.
    fn through_a_room(c: &mut Call<'_, '_, '_, '_>) -> bool {
        let mut m = Box::new_uninit();
        let r = crate::call::Room::new_in(&mut m);
        let own = crate::call::Own {
            shapes: None,
            records: true,
            writes: true,
            large: None,
        };
        c.through(r, own, &mut |c, _, _| {
            answer(c);
            !CRASHES.get()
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
    fn faulting(c: &mut Call<'_, '_, '_, '_>) -> bool {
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
        fault_after(1); // a sound, its softkeys with it; the next faults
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

    /// An app whose standing answers follow what it is told, counting how
    /// often it is crossed into.
    struct Standing(bool);

    std::thread_local! {
        static CROSSED: Cell<u32> = const { Cell::new(0) };
    }

    impl Program for Standing {
        fn title(&self) -> &'static str {
            if self.0 { "Typing" } else { "Resting" }
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("L", if self.0 { "Done" } else { "Edit" })
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &Ctx) {}
        fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
            Reply::Nothing
        }
        fn reopen(&mut self, _intent: u8) -> bool {
            self.0 = !self.0;
            true
        }
        fn accent(&self) -> Option<Argb> {
            self.0.then_some(0xFF12_3456)
        }
        fn over_wallpaper(&self) -> bool {
            self.0
        }
        fn quick(&self) -> bool {
            !self.0
        }
        fn shows_radios(&self) -> bool {
            self.0
        }
        fn written_on(&self) -> bool {
            self.0
        }
        fn keyboard(&self) -> Option<Field> {
            self.0.then_some(Field::Phone)
        }
        fn keyboard_next(&self) -> bool {
            !self.0
        }
    }

    /// What an app says of itself is the app's own word after every call,
    /// and costs no crossing of its own but before the first.
    #[test]
    fn standing_answers_come_back_with_every_call_and_cost_none() {
        fn counted(c: &mut Call<'_, '_, '_, '_>) -> bool {
            CROSSED.with(|n| n.set(n.get() + 1));
            through_a_room(c)
        }
        let all = |g: &dyn Program| {
            let (a, b) = g.softkeys();
            (
                [g.title(), a, b],
                g.accent(),
                [
                    g.over_wallpaper(),
                    g.quick(),
                    g.shows_radios(),
                    g.written_on(),
                    g.keyboard_next(),
                ],
                g.keyboard(),
            )
        };
        let mut g = Guarded::new(Box::leak(Box::new(Standing(false))), counted);
        for k in 0..4u32 {
            // the app itself, asked beside it
            let twin = Standing(k % 2 == 1);
            for _ in 0..3 {
                assert_eq!(all(&g), all(&twin), "after {k} calls");
            }
            assert_eq!(CROSSED.get(), k + 1, "its first look, then its calls alone");
            g.reopen(0);
        }
    }

    /// An app with nothing to say is asked twice, then not again before its
    /// next other call; one with several things to say gives them all.
    #[test]
    fn an_app_with_nothing_to_say_is_left_alone_until_something_happens() {
        /// Sounds owed, and the changes a card question makes.
        struct Owing(u8);
        impl Program for Owing {
            fn title(&self) -> &'static str {
                "Owing"
            }
            fn softkeys(&self) -> (&'static str, &'static str) {
                ("", "")
            }
            fn draw(&mut self, _f: &mut Frame, _cx: &Ctx) {}
            fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
                Reply::Nothing
            }
            fn sound(&mut self) -> Option<u8> {
                self.0 = self.0.checked_sub(1)?;
                Some(self.0)
            }
            fn reopen(&mut self, n: u8) -> bool {
                self.0 = n;
                true
            }
        }
        std::thread_local! {
            static N: Cell<u32> = const { Cell::new(0) };
        }
        fn counted(c: &mut Call<'_, '_, '_, '_>) -> bool {
            N.with(|n| n.set(n.get() + 1));
            through_a_room(c)
        }
        let mut g = Guarded::new(Box::leak(Box::new(Owing(0))), counted);
        for _ in 0..50 {
            assert!(g.sound().is_none() && g.card_ask().is_none() && g.map_ask().is_none());
            assert_eq!(g.log(&mut [0; 8]), 0);
        }
        assert_eq!(N.get(), 8, "four questions, twice each");
        // something happened: each thing it owes is given, in turn
        assert!(g.reopen(3));
        let owed: std::vec::Vec<_> = (0..50).filter_map(|_| g.sound()).collect();
        assert_eq!(owed, [2, 1, 0]);
        assert_eq!(N.get(), 8 + 1 + 3 + 2);
        // and again later
        assert!(g.reopen(1));
        assert_eq!((g.sound(), g.sound()), (Some(0), None));
    }

    /// R1049: a word for the player crosses the wall as itself, asked for
    /// with no crossing of its own while there is none (the face says so).
    #[test]
    fn a_word_for_the_player_is_asked_only_when_there_is_one() {
        struct Presser(bool);
        impl Program for Presser {
            fn title(&self) -> &'static str {
                "Presser"
            }
            fn softkeys(&self) -> (&'static str, &'static str) {
                ("", "")
            }
            fn draw(&mut self, _f: &mut Frame, _cx: &Ctx) {}
            fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
                Reply::Nothing
            }
            fn reopen(&mut self, _n: u8) -> bool {
                self.0 = true;
                true
            }
            fn player_waits(&self) -> bool {
                self.0
            }
            fn player_ask(&mut self) -> Option<NetAsk> {
                core::mem::take(&mut self.0).then(|| NetAsk {
                    what: b"CARDPLAY",
                    arg: Text::of(b"pause"),
                })
            }
        }
        std::thread_local! {
            static N: Cell<u32> = const { Cell::new(0) };
        }
        fn counted(c: &mut Call<'_, '_, '_, '_>) -> bool {
            N.with(|n| n.set(n.get() + 1));
            through_a_room(c)
        }
        let mut g = Guarded::new(Box::leak(Box::new(Presser(false))), counted);
        for _ in 0..50 {
            assert!(!g.player_waits());
        }
        assert_eq!(N.get(), 1, "its first look alone");
        assert!(g.reopen(0) && g.player_waits());
        let a = g.player_ask().expect("the word");
        assert_eq!((a.what, a.arg.get()), (&b"CARDPLAY"[..], &b"pause"[..]));
        assert!(!g.player_waits());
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
