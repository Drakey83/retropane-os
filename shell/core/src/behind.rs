//! A ring page drawn behind Today for its carousel face (R504, the run
//! os-0007, 2026-12-05; and the cards).
//!
//! Iterate, don't imitate (rule 0): SPB Mobile Shell 3 kept every panel
//! a plug-in in memory and drew the carousel from them live; iOS's and
//! Android's app switchers save a snapshot when an app is left, so a card
//! never shown has none (exactly our first build's fault). Ours draws each
//! page while Today is up and nothing moves: the pages program held here,
//! never shown and given no input but its card answers, its page drawn
//! whole (its window, its glass, its files and pictures read) into the
//! kept picture, its face taken from that, the program dropped. Every face
//! is there before the ring first lifts, and again after a game took the
//! 2700G, at the cost of idle time only (one step a pass while still).

use rp_app::Program as _;
use rp_draw::{Frame, Rect};

use super::{H, Screen, Shell, W};

impl Shell {
    /// Holds `p` (the pages program, entered on a page) behind Today:
    /// `false` (and nothing held) unless Today is up with no program, on
    /// Modern (the ring's desktop).
    pub fn hold_behind(&mut self, p: &'static mut dyn rp_app::Program) -> bool {
        if !self.can_hold_behind() {
            return false;
        }
        self.behind = Some(rp_app::guard::Guarded::new(p, self.guard));
        // The radios and the devices connected told to it as to an app
        // opened (kit os-0019: the page's face was drawn by a program that
        // never heard of the headset). Quietly: Today, on the screen, is
        // not redrawn for it.
        let _ = self.with_behind(|s| {
            let marked = s.damaged;
            s.tell_radios();
            s.damaged = marked;
        });
        true
    }

    /// Whether a page could be held behind now ([`Self::hold_behind`]'s
    /// rule): asked before the program is loaded at all.
    #[must_use]
    pub fn can_hold_behind(&self) -> bool {
        self.screen == Screen::Today
            && self.program.borrow().is_none()
            && !self.has_desk()
            && self.behind.is_none()
    }

    /// The program behind turned to the page `intent` names, as opening it
    /// again would (its kept self's way, R779), told the settings, the
    /// radios and the devices as they are now: the next face needs no
    /// program read and laid out of its own (kit 20's log: 54 to 109 ms a
    /// face, the same file seven times a round). `false`, and it let go, if
    /// it can't or none is held.
    pub fn turn_behind(&mut self, intent: u8) -> bool {
        let turned = self.with_behind(|s| {
            let marked = s.damaged;
            let now = s.system();
            let ok = s.owning(|| {
                s.program.borrow_mut().as_mut().is_some_and(|p| {
                    let ok = p.reopen(intent);
                    let _ = rp_app::Program::system(p, &now);
                    ok && !p.fault()
                })
            });
            if ok {
                s.tell_radios();
            }
            s.damaged = marked;
            ok
        });
        self.behind_asking = false;
        if turned != Some(true) {
            self.drop_behind();
            return false;
        }
        true
    }

    /// Whether the page behind has a card question out, unanswered.
    #[must_use]
    pub fn behind_asking(&self) -> bool {
        self.behind_asking
    }

    /// The kept picture was drawn over for a page's face: a return to
    /// Today never starts from it (Today's picture is kept again as it is
    /// next left).
    pub fn kept_reused(&mut self) {
        self.today_kept_n = None;
        self.from_kept = false;
    }

    /// Whether a program is held behind Today.
    #[must_use]
    pub fn holds_behind(&self) -> bool {
        self.behind.is_some()
    }

    /// The program behind Today let go, with what it asked the picture
    /// store for: before anything else is loaded into the program slot.
    /// Whether one was held.
    pub fn drop_behind(&mut self) -> bool {
        if self.behind.take().is_none() {
            return false;
        }
        self.behind_asking = false;
        if let Some(pics) = self.app_pics {
            pics.free_owned(super::warm::warm_owner(rp_app::system::PAGES));
        }
        true
    }

    /// `f` run with the program behind as the open one on its own screen
    /// (nothing else changed: menus, focus, the press, the opening),
    /// then put back behind.
    pub(crate) fn with_behind<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let p = self.behind.take()?;
        // (what changes in a page nobody sees changes nothing on Today: a
        // radio told to it had Today's list made again for each face)
        let restated = self.restated;
        let (p, r) = self.as_open(p, rp_app::system::PAGES, f);
        self.restated = restated;
        self.behind = p;
        Some(r)
    }

    /// `f` run with `p`, program `n`, as the open one on its own screen;
    /// `p` back. Only with no program open.
    fn as_open<R>(
        &mut self,
        p: rp_app::guard::Guarded,
        n: u8,
        f: impl FnOnce(&mut Self) -> R,
    ) -> (Option<rp_app::guard::Guarded>, R) {
        let saved = (self.screen, self.menu_open, self.focus, self.pressed);
        (self.screen, self.menu_open, self.focus, self.pressed) =
            (Screen::Program, false, None, None);
        // its pictures the ring page's own owner's (M5)
        let owner = core::mem::replace(&mut self.prog_owner, super::warm::warm_owner(n));
        *self.program.borrow_mut() = Some(p);
        let r = f(self);
        let p = self.program.borrow_mut().take();
        self.prog_owner = owner;
        (self.screen, self.menu_open, self.focus, self.pressed) = saved;
        (p, r)
    }

    /// The page behind drawn whole into `f` as its screen would show it
    /// (its window, bars and glass): for the kept picture. `false` if none
    /// is held.
    pub fn behind_frame(&mut self, f: &mut Frame) -> bool {
        self.with_behind(|s| {
            s.gauges_up();
            s.unseen_frame(f);
        })
        .is_some()
    }

    /// System's gauges painted and up in the page behind: they come a piece
    /// a tick, and a page nobody sees gets none (its card on the ring had
    /// the numbers alone). The other pages are drawn as they open.
    fn gauges_up(&mut self) {
        /// More ticks than the five pictures' pieces and their coming up
        /// take.
        const MOST: u32 = 40;
        let is = |p: &rp_app::guard::Guarded| {
            let page = usize::from(rp_app::system::PAGE_SYSTEM);
            rp_app::Program::title(p) == rp_app::system::RING_PAGES[page]
        };
        if !self.program.borrow().as_ref().is_some_and(is) {
            return;
        }
        let now = self.now;
        for k in 1..=MOST {
            self.now = now.wrapping_add(40 * k);
            let _ = self.program_answers(rp_app::Event::Tick);
            let more = |p: &rp_app::guard::Guarded| rp_app::Program::quick(p);
            if !self.program.borrow().as_ref().is_some_and(more) {
                break;
            }
        }
        self.now = now;
    }

    /// The open program's screen whole into `f`: as `frame` draws it (its
    /// window floor, the scene, the look, the program), without `frame`'s
    /// bookkeeping (drawn screen, kept list, damage): that is Today's.
    fn unseen_frame(&mut self, f: &mut Frame) {
        f.clear();
        f.damage(Rect::new(0, 0, W, H));
        let floor = self.floor();
        f.set_floor(floor);
        f.set_floor_picture(self.backdrops && floor.is_some());
        f.set_streak_look(self.streaks());
        self.scene(f);
        self.look(f);
        self.program_content(f);
        f.tint_the_glass(); // (as `frame` ends, R487)
    }

    /// The kept app `n`'s screen drawn whole into `f` as opening it again
    /// would show it, in the look and the settings now, for its card in the
    /// task switcher (R479), and the window backdrop it wants. It isn't
    /// opened: it gets no input and is asked nothing. `None`: not kept, not
    /// behind Today, or a picture of its was lost (it would open fresh).
    ///
    /// Rule 0: iOS wakes each app in the background after a look switch to
    /// draw its snapshot again, Android shows the old one. An app kept here
    /// is whole in memory, so its own drawing is all it takes.
    pub fn kept_frame(&mut self, n: u8, f: &mut Frame) -> Option<Option<rp_app::aurora::Backdrop>> {
        if !self.can_hold_behind() {
            return None;
        }
        let k = usize::from(n);
        let (g, day) = self.warm.get_mut(k)?.take()?;
        if self
            .app_pics
            .is_some_and(|p| !p.thaw(super::warm::warm_owner(n)))
        {
            self.warm[k] = Some((g, day));
            return None;
        }
        let (g, key) = self.as_open(g, n, |s| {
            let now = s.system();
            s.owning(|| {
                if let Some(p) = s.program.borrow_mut().as_mut() {
                    let _ = rp_app::Program::system(p, &now);
                }
            });
            s.unseen_frame(f);
            s.backdrop_key()
        });
        self.warm[k] = g.map(|mut g| {
            g.left();
            (g, day)
        });
        // (stopped as it drew: it opens fresh next time)
        if self.warm[k].as_ref().is_some_and(|(g, _)| g.fault()) {
            self.drop_warm(n);
            return None;
        }
        Some(key)
    }

    /// The window backdrop the page behind wants ([`Self::backdrop_key`]).
    pub fn behind_backdrop_key(&mut self) -> Option<rp_app::aurora::Backdrop> {
        self.with_behind(|s| s.backdrop_key()).flatten()
    }

    /// The page behind's card question, taken ([`Self::card_ask`]'s form).
    pub(crate) fn behind_card_ask(&mut self) -> Option<rp_app::NetAsk> {
        let a = self.with_behind(|s| s.program.borrow_mut().as_mut().and_then(|p| p.card_ask()));
        let a = a.flatten();
        self.behind_asking = a.is_some();
        a
    }

    /// The device's answer to the page behind's card question.
    pub(crate) fn behind_card_answer(&mut self, ok: bool, body: &[u8]) {
        self.behind_asking = false;
        // Quietly: Today, on the screen, is not redrawn for it.
        let _ = self.with_behind(|s| s.program_net_reply(ok, body));
    }
}
