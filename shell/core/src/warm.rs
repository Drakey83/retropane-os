//! R779 M5 (docs/design/multitasking.md, "Apps: warm, frozen, saved"):
//! a program left is kept as it was, warm, and opened again where it was.
//!
//! Rule 0: Windows Mobile never closed an app (its X only hid it) and ran
//! out of memory for it; Windows Phone 7.5 kept the last few suspended and
//! tombstoned the rest; Android and iOS keep processes cached and kill the
//! least recent under pressure. Ours: every program has a slot of its own
//! (the image's, M5a), so one left keeps its memory and nothing of it
//! runs; its pictures stay its own (an owner of its own in the picture
//! store) unless another program needs the slot: then the picture is
//! frozen (M5c, `rp_draw::frozen`: compressed, put back under its own
//! handle when it opens again), and only one that can't be kept marks it. It
//! is opened again warm only when nothing it saw at its opening has
//! moved: the same day, its pictures all there, no question of its left
//! unanswered, no fault, and the opening's intent one it takes
//! ([`rp_app::Program::reopen`]); then it is told the settings as they
//! are now. Anything else opens it fresh, as before: a warm opening is
//! never wrong, only faster (no card read, no layout, no first frame
//! rebuilt from nothing).

use crate::{PROGRAM_PICS, Shell};
use rp_app::guard::Guarded;

/// The programs that can be kept (by number): the picture store's warm
/// owners hold 16.
pub(crate) const WARM: usize = 16;

/// Program `n`'s owner in the picture store while open or warm.
pub(crate) const fn warm_owner(n: u8) -> u8 {
    rp_draw::pics::WARM_OWNERS.start + n
}

impl Shell {
    /// Opens app program `n`, `p` fresh from its file ([`Screen::Program`]):
    /// any warm copy of it let go first.
    ///
    /// [`Screen::Program`]: crate:Screen:Program
    pub fn open_program_n(&mut self, n: u8, p: &'static mut dyn rp_app::Program) {
        self.drop_warm(n);
        let g = Guarded::new(p, self.guard);
        self.open_guarded(Some(n), g);
    }

    /// Opens program `n` again from [`Self::take_warm`]: where it was.
    pub fn resume_program(&mut self, n: u8, g: Guarded) {
        self.open_guarded(Some(n), g);
    }

    /// Program `n` kept warm, taken to open again with `intent`, if it can
    /// carry on where it was (see the module); else let go (its pictures
    /// given back) and `None`: it opens fresh.
    pub fn take_warm(&mut self, n: u8, intent: u8) -> Option<Guarded> {
        let (mut g, day) = self.warm.get_mut(usize::from(n))?.take()?;
        let owner = warm_owner(n);
        // its pictures frozen meanwhile put back first (M5c); lost only
        // when one couldn't be kept or put back
        let lost = self.app_pics.is_some_and(|p| !p.thaw(owner));
        let ok = !g.fault()
            && !lost
            && day == self.today_days()
            && self.owning_as(owner, || rp_app::Program::reopen(&mut g, intent))
            && !g.fault();
        if !ok {
            if let Some(pics) = self.app_pics {
                pics.free_owned(owner);
            }
            return None;
        }
        let s = self.system();
        let _ = self.owning_as(owner, || rp_app::Program::system(&mut g, &s));
        (!g.fault()).then_some(g)
    }

    /// Whether program `n` is kept warm (its slot isn't free).
    #[must_use]
    pub fn is_warm(&self, n: u8) -> bool {
        self.warm.get(usize::from(n)).is_some_and(Option::is_some)
    }

    /// Whether program `n`'s memory is in use: it is open, held behind
    /// Today or kept warm.
    #[must_use]
    pub fn holds_program(&self, n: u8) -> bool {
        self.is_warm(n)
            || (self.program_open() && self.open_n.is_none_or(|(o, _)| o == n))
            || (self.holds_behind() && n == rp_app::system::PAGES)
    }

    /// Program `n`'s warm copy let go, with its pictures (its slot is
    /// wanted for something else).
    pub fn drop_warm(&mut self, n: u8) {
        if let Some(w) = self.warm.get_mut(usize::from(n))
            && w.take().is_some()
            && let Some(pics) = self.app_pics
        {
            pics.free_owned(warm_owner(n));
        }
    }

    /// Every warm program let go, its pictures with it, and the picture
    /// store's free room zeroed: before a game (Android's way under memory
    /// pressure: the cached apps go first). Game Mode frees a zero page and
    /// keeps every other, so the game gets this memory (kit os-0031: the
    /// warm programs and their frozen pictures held 6 of the game's 1 MB
    /// sections and Half-Life ran out loading a map). The programs open
    /// fresh after the game. The warm programs' slots are the image's to
    /// zero (their numbers returned as a bit set).
    pub fn drop_all_warm(&mut self) -> u32 {
        let mut dropped = 0;
        for n in 0..WARM as u8 {
            if self.is_warm(n) {
                self.drop_warm(n);
                dropped |= 1 << n;
            }
        }
        if let Some(pics) = self.app_pics {
            pics.blank_free();
        }
        dropped
    }

    /// The frozen pictures' store (M5c), if the programs have one (R788:
    /// the image steps its card tier).
    #[must_use]
    pub fn frozen(&self) -> Option<&'static rp_draw::frozen::Frozen<'static>> {
        self.app_pics?.frozen()
    }

    /// Program `n`'s owner number in the picture store (the image's card
    /// tier reads its pictures back by it before [`Self::take_warm`]).
    #[must_use]
    pub const fn warm_owner_of(n: u8) -> u8 {
        warm_owner(n)
    }

    /// The frozen store's counts for the run log: frozen, put back,
    /// refused, bytes held.
    #[must_use]
    pub fn frozen_counts(&self) -> Option<(u32, u32, u32, usize)> {
        let z = self.app_pics?.frozen()?;
        let (f, t, r) = z.counts.get();
        Some((f, t, r, z.bytes()))
    }

    /// How many programs are kept warm (for the run log).
    #[must_use]
    pub fn warm_count(&self) -> usize {
        self.warm.iter().flatten().count()
    }

    /// The open program left: kept warm when it can carry on later (no
    /// fault, no question of its unanswered), else let go with its
    /// pictures.
    pub(crate) fn leave_program(&mut self) {
        // what it did last, said before it goes (R689: a row worked just
        // before Home or the X was never in the log)
        self.program_said();
        let g = self.program.borrow_mut().take();
        let owner = core::mem::replace(&mut self.prog_owner, PROGRAM_PICS);
        let open = self.open_n.take();
        let Some(mut g) = g else {
            return;
        };
        // The desktop's dials never take a picture of the app just left, nor
        // of a film's: coming back to it is as quick as without them.
        if let Some(pics) = self.app_pics {
            pics.spare(1 << (owner & 31) | 1 << warm_owner(rp_app::system::VIDEOS));
        }
        match open {
            Some((n, day)) if !g.fault() && self.prog_held.is_none() && usize::from(n) < WARM => {
                g.left();
                self.warm[usize::from(n)] = Some((g, day));
            }
            _ => {
                if let Some(pics) = self.app_pics {
                    pics.free_owned(owner);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use crate::tests::{drawn, shell};
    use core::sync::atomic::{AtomicU32, Ordering};
    use rp_app::{Ctx, Event, Frame, Program, Reply};
    use std::boxed::Box;

    /// Settings told to a [`Counter`] reopened (one test reads it).
    static TOLD: AtomicU32 = AtomicU32::new(0);

    /// A program that counts its events and takes intents up to `takes`.
    struct Counter {
        events: u32,
        takes: u8,
    }

    impl Program for Counter {
        fn title(&self) -> &'static str {
            "Counter"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &Ctx) {}
        fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
            self.events += 1;
            Reply::Nothing
        }
        fn reopen(&mut self, intent: u8) -> bool {
            intent <= self.takes
        }
        fn system(&mut self, _s: &rp_app::system::System) -> Reply {
            TOLD.fetch_add(1, Ordering::Relaxed);
            Reply::Nothing
        }
    }

    fn counter(takes: u8) -> &'static mut Counter {
        Box::leak(Box::new(Counter { events: 0, takes }))
    }

    /// A program titled as a ring page.
    struct Titled(&'static str);

    impl Program for Titled {
        fn title(&self) -> &'static str {
            self.0
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &Ctx) {}
        fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
            Reply::Nothing
        }
    }

    /// Kit os-0032: the full-screen Music app, titled "Music" as the ring's
    /// Music page is, showed the carousel's orb; only the Pages program's
    /// pages are ring pages.
    #[test]
    fn the_full_screen_music_app_is_no_ring_page_and_has_no_orb() {
        let mut s = shell(true);
        s.use_programs(true);
        drawn(&mut s);
        let music = rp_app::system::app(b"Music").unwrap();
        s.open_program_n(music, Box::leak(Box::new(Titled("Music"))));
        s.end_opening();
        assert_eq!(s.ring_page_shown(), None);
        assert!(!s.orb_shown());
        s.go_today();
        let pages = rp_app::system::app(b"Pages").unwrap();
        s.open_program_n(pages, Box::leak(Box::new(Titled("Music"))));
        s.end_opening();
        assert!(
            s.ring_page_shown().is_some(),
            "the Music page in Pages is one"
        );
    }

    /// R865 (2026-12-18): a full-screen app's title bar has minimize and X,
    /// by stylus and D-pad; minimize keeps the app warm and its music on, X
    /// lets it go and, for Music, stops the music.
    #[test]
    fn minimize_keeps_an_app_and_x_ends_it_and_musics_music() {
        use crate::Target;
        let mut s = shell(true);
        s.use_programs(true);
        drawn(&mut s);
        let music = rp_app::system::app(b"Music").unwrap();
        s.open_program_n(music, Box::leak(Box::new(Titled("Music"))));
        s.end_opening();
        drawn(&mut s);
        assert!(s.targets().any(|t| t == Target::Minimize));
        assert!(s.targets().any(|t| t == Target::CloseApp));
        crate::tests::tap_target(&mut s, Target::Minimize);
        assert!(!s.program_open());
        assert!(s.is_warm(music), "minimized: kept alive");
        assert!(!s.take_stop_music(), "its music plays on");
        assert!(!s.targets().any(|t| t == Target::CloseApp), "none on Today");
        let g = s.take_warm(music, 0).expect("kept");
        s.resume_program(music, g);
        s.end_opening();
        drawn(&mut s);
        crate::tests::tap_target(&mut s, Target::CloseApp);
        assert!(!s.program_open());
        assert!(!s.is_warm(music), "closed: let go");
        assert!(s.take_stop_music(), "and its music stopped");
        // another app's X stops no music
        s.open_program_n(3, counter(0));
        s.end_opening();
        drawn(&mut s);
        crate::tests::tap_target(&mut s, Target::CloseApp);
        assert!(!s.is_warm(3));
        assert!(!s.take_stop_music());
    }

    /// Today's Music page, all of it the card that opens the app.
    struct Card;

    impl Program for Card {
        fn title(&self) -> &'static str {
            "Music"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &Ctx) {}
        fn event(&mut self, e: Event, _cx: &Ctx) -> Reply {
            if matches!(e, Event::PenUp { .. }) {
                return Reply::Open(rp_app::system::Place::App(rp_app::system::MUSIC));
            }
            Reply::Nothing
        }
    }

    /// R1194 (2026-12-26, kit 21, with Music, Calendar, Tasks and Pages
    /// open): the card's word reaches the image as Music's opening
    /// whatever is kept, and Music comes back as it was left.
    #[test]
    fn the_music_card_opens_music_with_it_and_three_more_kept_open() {
        use crate::{Action, Input};
        let mut s = shell(true);
        s.use_programs(true);
        drawn(&mut s);
        let music = rp_app::system::MUSIC;
        let named = |n: &[u8]| rp_app::system::app(n).unwrap();
        for n in [music, named(b"Calendar"), named(b"Tasks")] {
            s.open_program_n(n, counter(0));
            s.end_opening();
            s.go_today();
        }
        // twice: the card again after Music was left again
        for round in 0..2 {
            s.open_program_n(rp_app::system::PAGES, Box::leak(Box::new(Card)));
            s.end_opening();
            drawn(&mut s);
            assert!(s.is_warm(music), "{round}");
            s.input(Input::PenDown { x: 200, y: 300 });
            let a = s.input(Input::PenUp { x: 200, y: 300 });
            assert_eq!(a, Action::OpenProgram(music), "{round}");
            let intent = s.take_intent();
            let g = s.take_warm(music, intent).expect("as it was left");
            s.resume_program(music, g);
            s.end_opening();
            drawn(&mut s);
            assert!(s.program_open() && s.ring_page_shown().is_none());
            s.go_today();
        }
    }

    /// Steps counted by a program that moves by the clock (one test).
    static STEPS: AtomicU32 = AtomicU32::new(0);

    /// A program whose motion is under way: it moves by the clock and asks
    /// for each next step (Music's deck while a song plays).
    struct Turning;

    impl Program for Turning {
        fn title(&self) -> &'static str {
            "Music"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &Ctx) {}
        fn quick(&self) -> bool {
            true
        }
        fn event(&mut self, e: Event, _cx: &Ctx) -> Reply {
            if e == Event::Tick {
                STEPS.fetch_add(1, Ordering::Relaxed);
                return Reply::Animate;
            }
            Reply::Nothing
        }
    }

    /// R928 (2026-12-21): an app whose motion is under way steps again by
    /// itself once reopened warm, with no tap or answer to start it.
    #[test]
    fn an_app_moving_by_the_clock_moves_on_once_reopened_warm() {
        use crate::Target;
        let mut s = shell(true);
        s.use_programs(true);
        drawn(&mut s);
        let music = rp_app::system::app(b"Music").unwrap();
        s.open_program_n(music, Box::leak(Box::new(Turning)));
        s.end_opening();
        drawn(&mut s);
        crate::tests::tap_target(&mut s, Target::Minimize);
        assert!(s.is_warm(music));
        let g = s.take_warm(music, 0).expect("kept");
        s.resume_program(music, g);
        s.end_opening();
        drawn(&mut s);
        let before = STEPS.load(Ordering::Relaxed);
        let mut ms = s.now;
        for _ in 0..10 {
            ms += 20;
            s.tick(ms);
        }
        let steps = STEPS.load(Ordering::Relaxed) - before;
        assert!(steps >= 5, "it moved on {steps} steps in 200 ms");
    }

    /// Draws a marker colour over its whole area.
    struct Painter;

    const MARK: rp_draw::Argb = 0xFF12_3456;

    impl Program for Painter {
        fn title(&self) -> &'static str {
            "Settings"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, f: &mut Frame, _cx: &Ctx) {
            f.push(rp_draw::Cmd::Fill {
                r: rp_draw::Rect::new(0, 36, 480, 500),
                color: MARK,
            });
        }
        fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
            Reply::Nothing
        }
    }

    fn marked(f: &Frame) -> bool {
        f.cmds()
            .any(|c| matches!(c, rp_draw::Cmd::Fill { color, .. } if *color == MARK))
    }

    /// Kit os-0032, the photo of Set a PIN: Settings' Owner page drawn
    /// over the lock's keys. The lock is modal: the open program draws
    /// nothing while its pad is up, and again once it's gone.
    #[test]
    fn set_a_pin_s_pad_is_never_drawn_over_by_the_open_program() {
        let mut s = shell(true);
        s.use_programs(true);
        drawn(&mut s);
        let settings = rp_app::system::app(b"Settings").unwrap();
        s.open_program_n(settings, Box::leak(Box::new(Painter)));
        s.end_opening();
        assert!(
            marked(&drawn(&mut s)),
            "the program draws when no pad is up"
        );
        let _ = s.open_place(rp_app::system::Place::Lock(rp_app::system::LOCK_SET));
        assert!(s.lock_shown());
        s.dirty(rp_draw::Rect::new(0, 0, 480, 640));
        assert!(!marked(&drawn(&mut s)), "the program drew over the PIN pad");
    }

    #[test]
    fn a_program_left_is_kept_warm_and_opens_again_where_it_was() {
        let mut s = shell(true);
        s.use_programs(true);
        drawn(&mut s);
        s.open_program_n(3, counter(0));
        assert!(s.program_open());
        s.go_today();
        assert!(!s.program_open());
        assert!(s.is_warm(3), "left, kept");
        assert_eq!(s.warm_count(), 1);
        let before = TOLD.load(Ordering::Relaxed);
        let g = s.take_warm(3, 0).expect("back where it was");
        assert!(
            TOLD.load(Ordering::Relaxed) > before,
            "told the settings now"
        );
        assert!(!s.is_warm(3));
        s.resume_program(3, g);
        assert!(s.program_open());
    }

    #[test]
    fn an_intent_it_doesn_t_take_or_a_new_day_opens_it_fresh() {
        let mut s = shell(true);
        s.use_programs(true);
        drawn(&mut s);
        s.open_program_n(5, counter(0));
        s.go_today();
        assert!(s.is_warm(5));
        assert!(s.take_warm(5, 7).is_none(), "intent 7 not taken: fresh");
        assert!(!s.is_warm(5), "and let go");
        // one that takes intent 7 carries on with it
        s.open_program_n(5, counter(7));
        s.go_today();
        assert!(s.take_warm(5, 7).is_some());
        // opened fresh while warm: the warm copy goes
        s.open_program_n(2, counter(0));
        s.go_today();
        assert!(s.is_warm(2));
        s.open_program_n(2, counter(0));
        assert!(!s.is_warm(2), "the fresh one replaced it");
        // one app to another: the first kept warm
        s.open_program_n(4, counter(0));
        assert!(s.is_warm(2), "2 kept as 4 opened over it");
        s.go_today();
        assert!(s.is_warm(4));
    }
}
