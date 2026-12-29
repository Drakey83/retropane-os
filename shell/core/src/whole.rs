//! An app with the whole screen (R1111: Videos' full screen): it has every
//! touch, at the panel's own places, and the D-pad; the shell draws nothing
//! while it lasts. What the user must see (the lock, standby, a reminder, a
//! saved recording) takes the screen back, and Home leaves it, the app
//! still open.

use rp_app::Program as _;

use super::{Action, Input, Key, Screen, Shell};

impl Shell {
    /// Whether the open app has the whole screen now.
    #[must_use]
    pub fn whole(&self) -> bool {
        self.screen == Screen::Program
            && self.lock.is_none()
            && self.standby.is_none()
            && self.align.is_none()
            && !self.menu_open
            && !self.reminder_shown()
            && !self.rec_banner_up()
            && self
                .program
                .try_borrow()
                .is_ok_and(|p| p.as_ref().is_some_and(|p| p.whole()))
    }

    /// The film picked on the ring's Videos page, taken
    /// ([`rp_app::system::Place::Film`]).
    pub fn take_film_pick(&mut self) -> Option<u8> {
        self.film_pick.take()
    }

    fn uncovered(&self) -> bool {
        self.lock.is_none() && self.standby.is_none() && self.align.is_none()
    }

    /// Whether the ring's Videos page is up, at rest on the screen: a film
    /// plays on its card (findings 12 and 21, ADR-0042 decision 18). Not
    /// while the ring or the open apps are lifted over it: they need the
    /// 2700G's memory and its plane, and the film is heard on meanwhile.
    #[must_use]
    pub fn film_card(&self) -> bool {
        self.ring_page_shown() == Some(rp_app::system::PAGE_VIDEOS)
            && self.carousel.is_none()
            && self.switcher().is_none()
    }

    /// The panel's row the film on that card begins on, while it may lie
    /// there ([`rp_app::Program::film_at`]).
    #[must_use]
    pub fn film_at(&self) -> Option<u16> {
        let p = self.program.try_borrow().ok()?;
        p.as_ref()?.film_at().filter(|_| self.film_card())
    }

    /// Whether Videos is the app in front, nothing in its place: its film
    /// goes on while it is (under the Start menu too, heard).
    #[must_use]
    pub fn film_front(&self) -> bool {
        (self.film_open() || self.film_card()) && self.uncovered()
    }

    /// Whether Videos was closed since the last look (its X, a swipe in the
    /// switcher, Stop): its film ends.
    pub fn take_stop_film(&mut self) -> bool {
        core::mem::take(&mut self.stop_film)
    }

    /// Whether Videos is the app open: locked or with standby over it its
    /// film stands held up; minimized, a film that plays is heard on.
    #[must_use]
    pub fn film_open(&self) -> bool {
        self.screen == Screen::Program
            && self
                .open_n
                .is_some_and(|(n, _)| n == rp_app::system::VIDEOS)
    }

    /// Whether its film's plane may lie over the page now: the app whole on
    /// the screen, nothing of the shell's drawn over it.
    #[must_use]
    pub fn film_clear(&self) -> bool {
        self.film_front()
            && !self.opening_app()
            && (self.whole() || !self.overlay_up())
            && (self.film_open() || self.film_at().is_some())
    }

    /// Its list has moved on and it was not told: a tick of its clock, on
    /// which it asks how things stand. It may be at rest, asking nothing.
    /// Whether one was set.
    pub fn film_news(&mut self) -> bool {
        let at_rest = self.film_open() && self.uncovered() && self.prog_anim.is_none();
        if at_rest {
            // (as often as it asks at most: `rp_app_videos`' LOOK_MS)
            self.prog_anim = Some(self.now.wrapping_add(200));
        }
        at_rest
    }

    /// Someone is watching: standby's wait begins again.
    pub fn watched(&mut self) {
        self.last_input = self.now;
    }

    /// Its input, before anything of the shell's.
    pub(crate) fn whole_input(&mut self, e: Input) -> Option<Action> {
        if !self.whole() {
            return None;
        }
        let e = match e {
            Input::PenDown { x, y } => rp_app::Event::PenDown { x, y },
            Input::PenMove { x, y } => rp_app::Event::PenMove { x, y },
            Input::PenUp { x, y } => rp_app::Event::PenUp { x, y },
            Input::Key(k) => rp_app::Event::Key(match k {
                Key::Up => rp_app::Key::Up,
                Key::Down => rp_app::Key::Down,
                Key::Left => rp_app::Key::Left,
                Key::Right => rp_app::Key::Right,
                Key::Enter => rp_app::Key::Enter,
                Key::Home => rp_app::Key::SoftLeft,
                _ => return None,
            }),
            _ => return None,
        };
        Some(self.program_event(e))
    }
}

#[cfg(test)]
mod tests {
    use std::boxed::Box;

    use super::*;
    use rp_app::{Ctx, Event, Frame, Reply};

    /// A film in full screen: it keeps what it was given.
    struct Film {
        whole: bool,
        got: &'static core::cell::RefCell<std::vec::Vec<Event>>,
    }

    impl rp_app::Program for Film {
        fn title(&self) -> &'static str {
            "Videos"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("Back", "")
        }
        fn draw(&mut self, _: &mut Frame, _: &Ctx) {}
        fn event(&mut self, e: Event, _: &Ctx) -> Reply {
            if e != Event::Tick {
                self.got.borrow_mut().push(e);
            }
            if e == Event::Key(rp_app::Key::SoftLeft) {
                self.whole = false;
            }
            Reply::Wait
        }
        fn whole(&self) -> bool {
            self.whole
        }
    }

    #[test]
    fn a_whole_screen_app_has_every_touch_and_home_leaves_it_first() {
        let mut s = crate::tests::shell(false);
        s.use_programs(true);
        let got: &'static _ = Box::leak(Box::default());
        s.open_program_n(
            rp_app::system::VIDEOS,
            Box::leak(Box::new(Film { whole: true, got })),
        );
        s.end_opening();
        assert!(s.whole());
        // On Start's place, on the softkeys', and a key of the D-pad.
        s.input(Input::PenDown { x: 20, y: 10 });
        s.input(Input::PenUp { x: 20, y: 10 });
        s.input(Input::PenDown { x: 470, y: 630 });
        s.input(Input::PenUp { x: 470, y: 630 });
        s.input(Input::Key(Key::Up));
        assert!(!s.menu_open());
        assert_eq!(
            got.borrow()[..],
            [
                Event::PenDown { x: 20, y: 10 },
                Event::PenUp { x: 20, y: 10 },
                Event::PenDown { x: 470, y: 630 },
                Event::PenUp { x: 470, y: 630 },
                Event::Key(rp_app::Key::Up),
            ]
        );
        // Home: out of the full screen, the app still open.
        s.input(Input::Key(Key::Home));
        assert!(!s.whole());
        assert_eq!(s.screen, Screen::Program);
        // Its film lies over the page, and gives way to the Start menu.
        assert!(s.film_front() && s.film_clear());
        s.set_volume_open(true);
        assert!(s.film_front() && !s.film_clear());
        s.set_volume_open(false);
        // The next touch on Start is Start's.
        s.input(Input::PenDown { x: 20, y: 10 });
        s.input(Input::PenUp { x: 20, y: 10 });
        assert!(s.menu_open());
    }

    /// Videos at rest hears that its list moved on, once a call, and only
    /// in front (its list's pictures stayed black: emu-videos, 2026-12-25).
    #[test]
    fn a_film_app_at_rest_is_told_of_news() {
        struct Rests;
        impl rp_app::Program for Rests {
            fn title(&self) -> &'static str {
                "Videos"
            }
            fn softkeys(&self) -> (&'static str, &'static str) {
                ("Back", "")
            }
            fn draw(&mut self, _: &mut Frame, _: &Ctx) {}
            fn event(&mut self, _: Event, _: &Ctx) -> Reply {
                Reply::Nothing
            }
        }
        let mut s = crate::tests::shell(true);
        s.use_programs(true);
        s.open_program_n(rp_app::system::VIDEOS, Box::leak(Box::new(Rests)));
        s.end_opening();
        crate::tests::drawn(&mut s);
        let _ = s.tick(10_000);
        assert_eq!(s.prog_anim, None, "at rest");
        assert!(s.film_news());
        let _ = s.tick(10_100);
        assert!(!s.film_news());
        assert_eq!(s.prog_anim, Some(10_200), "one, not put off");
        let _ = s.tick(10_200);
        assert_eq!(s.prog_anim, None, "had, and at rest again");
        s.input(Input::Key(Key::Home));
        assert!(!s.film_news());
        assert_eq!(s.prog_anim, None, "minimized");
    }

    /// R1111 (2026-12-25): only an end of the app's ends its film.
    #[test]
    fn minimized_a_film_goes_on_and_closed_it_ends() {
        use crate::Target;
        let mut s = crate::tests::shell(true);
        s.use_programs(true);
        let got: &'static _ = Box::leak(Box::default());
        let videos = rp_app::system::VIDEOS;
        let open = |s: &mut Shell| {
            s.open_program_n(videos, Box::leak(Box::new(Film { whole: false, got })));
            s.end_opening();
            crate::tests::drawn(s);
            assert!(s.film_open());
        };
        for home in [true, false] {
            open(&mut s);
            if home {
                s.input(Input::Key(Key::Home));
            } else {
                crate::tests::tap_target(&mut s, Target::Minimize);
            }
            assert!(!s.film_open() && !s.take_stop_film(), "minimized");
            assert!(s.is_warm(videos));
        }
        open(&mut s);
        crate::tests::tap_target(&mut s, Target::CloseApp);
        assert!(!s.film_open() && s.take_stop_film(), "closed");
        assert!(!s.take_stop_film(), "once");
        // Minimized and then ended from the list of open apps.
        open(&mut s);
        crate::tests::tap_target(&mut s, Target::Minimize);
        s.stop_app(videos);
        assert!(s.take_stop_film());
        // Another app's X ends no film.
        s.open_program_n(3, Box::leak(Box::new(Film { whole: false, got })));
        s.end_opening();
        crate::tests::drawn(&mut s);
        crate::tests::tap_target(&mut s, Target::CloseApp);
        assert!(!s.take_stop_film());
    }

    #[test]
    fn a_film_picked_on_the_ring_is_told_once() {
        let mut s = crate::tests::shell(false);
        s.use_programs(true);
        let a = s.open_place(rp_app::system::Place::Film(7));
        assert_eq!(a, Action::OpenProgram(rp_app::system::VIDEOS));
        assert_eq!(s.take_film_pick(), Some(7));
        assert_eq!(s.take_film_pick(), None);
    }
}
