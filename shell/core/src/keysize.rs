//! The keyboard's size switched where it is used: the bar's keyboard button
//! held brings up Small, Medium and Large, and the keys glide to the one
//! chosen (the pick C, 2026-12-26, on
//! `docs/design/mockups/keyboard-size-switch.png`).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile has no way to the size
//! from its keyboard; a phone's keyboard opens a mode of handles to drag,
//! as its height moves the page, two taps in. Ours is one panel in every
//! size, so one hold and a slide is the whole of it: nothing to confirm,
//! no key given up for it, the page still, and the D-pad has it too.

use super::{Action, H, Input, Key, Shell, Target, W, keyboard};
use keyboard::Keyboard;
use rp_app::system::KeySize;
use rp_draw::{Frame, Rect};

/// How long the button is held: as long as a letter.
const HOLD_MS: u32 = super::DEL_HOLD_MS;
/// The keys' way from one size to the next.
const GLIDE_MS: u32 = 220;
/// The glide's end, in [`keyboard::Moving::done`]'s parts.
const WHOLE: i32 = 1024;

/// The three sizes' glass, over the button.
const BOX: Rect = Rect::new(W / 2 - 138, 542, 276, 52);

/// Size `k`'s key.
const fn choice(k: u8) -> Rect {
    Rect::new(BOX.x + 6 + k as u16 * 89, BOX.y + 6, 86, 40)
}

/// The sizes up over the button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Sizes {
    /// The one under the stylus, or the D-pad's; `None`: the size now is
    /// the one lit, and a lift chooses nothing.
    at: Option<u8>,
    /// Put away by the stroke going on: the rest of it does nothing.
    gone: bool,
}

/// The keys on their way to a size.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Glide {
    from: Keyboard,
    /// Its first tick (the clock doesn't run before it), and how far it is.
    start: Option<u32>,
    done: i32,
    /// For the run log: the frames drawn, the last one's time, and the
    /// longest time between two.
    frames: u16,
    last: u32,
    worst: u32,
}

impl Shell {
    /// Whether the keyboard's hold or glide needs the next tick.
    pub(crate) const fn sizes_moving(&self) -> bool {
        self.kb_button.is_some() || self.kb_glide.is_some()
    }

    /// The glide now, for the keyboard's drawing.
    pub(crate) fn moving(&self) -> Option<keyboard::Moving<'_>> {
        self.kb_glide.as_ref().map(|g| keyboard::Moving {
            from: &g.from,
            done: g.done,
        })
    }

    /// The sizes put away, and the keys where they are going: whatever was
    /// under them changes.
    pub(crate) fn sizes_let_go(&mut self) {
        self.set_sizes(None);
        self.kb_button = None;
        self.kb_glide = None;
    }

    fn set_sizes(&mut self, s: Option<Sizes>) {
        if s != self.kb_sizes {
            self.kb_sizes = s;
            self.dirty(BOX);
        }
    }

    /// The button held long enough: the sizes come up. And the glide's next
    /// step. Whether there is something to draw.
    pub(crate) fn sizes_tick(&mut self) -> bool {
        let mut drawn = false;
        if let Some(since) = self.kb_button
            && self.now.wrapping_sub(since) >= HOLD_MS
        {
            self.kb_button = None;
            // by the D-pad the size now is where the arrows start
            let pen = self.stroke_at.is_some();
            self.set_sizes(Some(Sizes {
                at: (!pen).then_some(self.system.keys as u8),
                gone: false,
            }));
            drawn = true;
        }
        if let Some(mut g) = self.kb_glide {
            let start = *g.start.get_or_insert(self.now);
            let gone = self.now.wrapping_sub(start);
            // the windows' curve: off at once, to rest without a stop
            let x = |t: f32| 1.0 - (1.0 + 5.83 * t) * rp_ring::motion::exp_neg(5.83 * t);
            let t = gone.min(GLIDE_MS) as f32 / GLIDE_MS as f32;
            g.done = (x(t) / x(1.0) * WHOLE as f32) as i32;
            self.dirty(keyboard::PANEL);
            if self.kb.words != 0 {
                self.dirty(keyboard::BAND);
            }
            self.kb_glide = Some(g);
            if gone >= GLIDE_MS {
                self.kb_glide = None;
                self.log_glide(&g, gone);
            }
            drawn = true;
        }
        drawn
    }

    /// A frame of the glide drawn.
    pub(crate) fn glide_drawn(&mut self) {
        let now = self.now;
        if let Some(g) = self.kb_glide.as_mut().filter(|g| g.start.is_some()) {
            if g.frames > 0 {
                g.worst = g.worst.max(now.wrapping_sub(g.last));
            }
            g.frames += 1;
            g.last = now;
        }
    }

    /// The glide in the run log, so the X51v says how it moved.
    fn log_glide(&mut self, g: &Glide, ms: u32) {
        let name = |s: KeySize| core::str::from_utf8(s.name()).unwrap_or("");
        let mut buf = [0u8; 128];
        let mut line = rp_app::Bytes::new(&mut buf);
        let _ = core::fmt::Write::write_fmt(
            &mut line,
            format_args!(
                "keyboard: {} to {}, {} frames in {ms} ms, the longest {} ms after the one before\n",
                name(g.from.size),
                name(self.kb.size),
                g.frames,
                // (the end's own frame comes with this tick)
                g.worst.max(self.now.wrapping_sub(g.last)),
            ),
        );
        let n = line.len();
        self.push_log(&buf[..n]);
    }

    /// The sizes' own input while they are up; `None`: not theirs.
    pub(crate) fn sizes_input(&mut self, e: Input) -> Option<Action> {
        let mut s = self.kb_sizes?;
        let button = self.rect_of(Target::Keys);
        let under = |x: u16, y: u16| {
            (0..3).find(|&k| {
                let r = choice(k);
                // (its whole column, the gaps too)
                x + 1 >= r.x && x < r.x + 88 && y + 6 >= BOX.y && y < button.y
            })
        };
        match e {
            Input::PenDown { x, y } => {
                // a tap outside puts them away and does nothing else
                s.gone = !BOX.contains_point(x, y);
                s.at = under(x, y).filter(|_| !s.gone);
                self.set_sizes(Some(s));
                if s.gone {
                    self.dirty(BOX);
                }
            }
            Input::PenMove { x, y } => {
                if s.gone {
                    return Some(Action::Nothing);
                }
                s.at = under(x, y);
                self.set_sizes(Some(s));
            }
            Input::PenUp { x, y } => {
                self.set_pressed(None);
                if s.gone {
                    self.set_sizes(None);
                } else if let Some(k) = under(x, y) {
                    self.choose_size(KeySize::of(k));
                } else if !button.contains_point(x, y) {
                    self.set_sizes(None);
                }
                // lifted where it was held: they wait for a tap
            }
            Input::Key(k @ (Key::Left | Key::Right)) => {
                let at = s.at.unwrap_or(self.system.keys as u8);
                s.at = Some(if k == Key::Right {
                    (at + 1).min(2)
                } else {
                    at.saturating_sub(1)
                });
                self.set_sizes(Some(s));
            }
            Input::Key(Key::Enter) => {
                self.choose_size(s.at.map_or(self.system.keys, KeySize::of));
            }
            Input::Key(Key::Up | Key::Down) => {
                self.set_pressed(None);
                self.set_sizes(None);
            }
            Input::Key(_) => {
                self.set_pressed(None);
                self.set_sizes(None);
                return None;
            }
            // (Enter let go after its hold)
            Input::Lifted(_) => self.set_pressed(None),
            _ => return Some(Action::Nothing),
        }
        Some(Action::Redraw)
    }

    /// The size chosen: kept, the open program told, and the keys on their
    /// way. What is typed isn't touched.
    fn choose_size(&mut self, size: KeySize) {
        self.set_pressed(None);
        self.set_sizes(None);
        // put away, the keyboard comes up in it
        let away = core::mem::take(&mut self.kb_away);
        if size != self.system.keys {
            self.system.keys = size;
            self.system_owed = true;
            let from = self.kb;
            self.kb.size = size;
            // (Large's symbols have a second page where Shift is)
            self.kb.shift &= !self.kb.symbols;
            if !away && (self.prog_field.is_some() || self.has_keyboard()) {
                self.kb_glide = Some(Glide {
                    from,
                    start: None,
                    done: 0,
                    frames: 0,
                    last: 0,
                    worst: 0,
                });
                self.dirty(keyboard::PANEL);
            }
            self.tell_program_system();
        }
        if away {
            self.dirty(Rect::new(0, 0, W, H));
        }
        self.program_keyboard();
    }

    /// Esc with the sizes up: whether it put them away.
    pub(crate) fn sizes_back(&mut self) -> bool {
        let up = self.kb_sizes.is_some_and(|s| !s.gone);
        if up {
            self.set_pressed(None);
            self.set_sizes(None);
        }
        up
    }

    /// Whether a key let go means anything: on the bar's keyboard button, or
    /// with its sizes up.
    pub(crate) fn wants_lift(&self) -> bool {
        self.kb_sizes.is_some() || self.focus == Some(Target::Keys)
    }

    /// Whether the sizes are up.
    pub(crate) fn sizes_up(&self) -> bool {
        self.kb_sizes.is_some_and(|s| !s.gone)
    }

    /// The button by the D-pad (Down past the keys, or past the page's own
    /// with the keys away): Enter taps it as it is let go, held it brings
    /// the sizes up, Up goes back.
    pub(crate) fn keys_button_key(&mut self, e: Input) -> Option<Action> {
        if self.focus != Some(Target::Keys) || !self.keys_shown() {
            return None;
        }
        match e {
            Input::Key(Key::Enter) => self.set_pressed(Some(Target::Keys)),
            Input::Lifted(Key::Enter) => {
                if self.pressed == Some(Target::Keys) {
                    self.set_pressed(None);
                    return Some(self.activate(Target::Keys));
                }
            }
            // (the shell's own screens walk every target themselves)
            _ if self.field_screen() => return None,
            Input::Key(Key::Up) => {
                self.set_pressed(None);
                let foot = self.kb.at(W / 2, H - 60).or(Some(self.kb.home()));
                let up = foot.filter(|_| self.prog_field.is_some());
                self.set_focus(up.map(Target::Cap));
            }
            Input::Key(Key::Down | Key::Left | Key::Right) => return Some(Action::Nothing),
            _ => return None,
        }
        Some(Action::Redraw)
    }

    /// The sizes, over the page and the keys.
    pub(crate) fn sizes_scene(&self, f: &mut Frame) {
        let Some(s) = self.kb_sizes.filter(|s| !s.gone) else {
            return;
        };
        let look = self.program_look();
        keyboard::art(f, BOX, look.key);
        for (k, size) in (0..).zip(KeySize::ALL) {
            let on = s.at.unwrap_or(self.system.keys as u8) == k;
            keyboard::choice(f, choice(k), &look, self.fonts.ui, on, size.name());
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::Screen;
    use crate::hwkeys::Typed;
    use crate::keyboard::{CAPS, Cap, Moving, PANEL};
    use crate::keys::tests::{seen, typing};
    use crate::tests::drawn;
    use rp_app::Field;
    use std::{string::String, vec::Vec};

    const BUTTON: (u16, u16) = (240, 620);

    /// The D-pad's middle let go after it opened something is no input: where
    /// the opening app grows from stays.
    #[test]
    fn a_let_go_key_leaves_an_opening_app_its_place() {
        let mut s = typing(KeySize::Small, Field::Line);
        let from = Some(Rect::new(10, 20, 30, 40));
        s.set_focus(None);
        s.open_from = from;
        assert_eq!(s.input(Input::Lifted(Key::Enter)), Action::Nothing);
        assert_eq!(s.open_from, from);
    }

    /// The bar's stroke up is the open apps' (R1197), but not once the
    /// button was held: the slide goes to a size. A quick one from the
    /// button, before its hold, is the bar's, and no size comes up after it.
    #[test]
    fn a_slide_to_a_size_is_not_the_bar_s_stroke() {
        for k in 0..3 {
            let mut s = typing(KeySize::Medium, Field::Line);
            held(&mut s);
            let (x, y) = mid(k);
            s.input(Input::PenMove { x, y });
            assert!(s.sizes_up() && s.switcher().is_none());
            s.input(Input::PenUp { x, y });
            assert_eq!(s.system().keys, KeySize::of(k));
            assert_eq!(s.screen(), Screen::Program);
        }
        let mut s = typing(KeySize::Medium, Field::Line);
        let (x, y) = BUTTON;
        s.input(Input::PenDown { x, y });
        s.input(Input::PenMove { x, y: y - 60 });
        wait(&mut s, HOLD_MS + 16);
        assert!(!s.sizes_up());
        s.input(Input::PenUp { x, y: y - 60 });
        assert_eq!(s.screen(), Screen::Today, "no app of the list's is open");
        assert_eq!(s.system().keys, KeySize::Medium);
    }

    fn wait(s: &mut Shell, ms: u32) {
        let end = s.now + ms;
        while s.now < end {
            s.tick(s.now + 16);
            drawn(s);
        }
    }

    fn held(s: &mut Shell) {
        let (x, y) = BUTTON;
        s.input(Input::PenDown { x, y });
        wait(s, HOLD_MS + 16);
        assert!(s.sizes_up(), "held: the sizes");
    }

    fn mid(k: u8) -> (u16, u16) {
        let r = choice(k);
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    fn log(s: &mut Shell) -> String {
        let mut out = String::new();
        s.take_log(|l| out.push_str(core::str::from_utf8(l).unwrap()));
        out
    }

    #[test]
    fn a_hold_and_a_slide_choose_and_the_field_never_hears_of_it() {
        for from in KeySize::ALL {
            for to in KeySize::ALL {
                let mut s = typing(from, Field::Line);
                log(&mut s);
                s.system_owed();
                held(&mut s);
                let (x, y) = mid(to as u8);
                s.input(Input::PenMove { x, y });
                assert_eq!(s.kb_sizes.unwrap().at, Some(to as u8));
                s.input(Input::PenUp { x, y });
                assert!(!s.sizes_up());
                wait(&mut s, GLIDE_MS + 32);
                assert_eq!((s.kb.size, s.system().keys), (to, to));
                assert_eq!(s.system_owed(), from != to, "kept once, if it changed");
                assert_eq!(seen(), [], "nothing typed, nothing lost");
                assert!(s.prog_field.is_some() && !s.sizes_moving() && s.pressed.is_none());
                let said = log(&mut s);
                assert_eq!(said.contains(" frames in "), from != to, "{said}");
            }
        }
    }

    #[test]
    fn let_go_where_it_was_held_they_wait_for_a_tap() {
        let mut s = typing(KeySize::Small, Field::Line);
        let up = |s: &mut Shell| {
            held(s);
            s.input(Input::PenUp {
                x: BUTTON.0,
                y: BUTTON.1,
            });
            assert!(s.sizes_up());
        };
        let tap = |s: &mut Shell, (x, y)| {
            s.input(Input::PenDown { x, y });
            s.input(Input::PenUp { x, y });
        };
        up(&mut s);
        tap(&mut s, mid(1));
        assert_eq!(s.system().keys, KeySize::Medium);
        // a tap outside, on the page, a key, the button, a softkey: away,
        // and nothing else
        for at in [(200, 200), (40, 470), BUTTON, (400, 620)] {
            up(&mut s);
            tap(&mut s, at);
            assert!(!s.sizes_up() && s.kb_sizes.is_none());
            assert_eq!(seen(), [], "{at:?}");
            assert!(s.prog_field.is_some(), "{at:?}: the keys stay");
            assert_eq!(s.system().keys, KeySize::Medium);
        }
        // Esc the same, and the page stays; Enter takes the one lit
        up(&mut s);
        s.typed(Typed::Back);
        assert!(!s.sizes_up() && s.screen() == Screen::Program);
        assert_eq!(seen(), []);
        // slid off to nowhere: nothing chosen
        held(&mut s);
        s.input(Input::PenMove { x: 20, y: 300 });
        s.input(Input::PenUp { x: 20, y: 300 });
        assert!(!s.sizes_up());
        assert_eq!((seen(), s.system().keys), (Vec::new(), KeySize::Medium));
    }

    #[test]
    fn a_tap_still_puts_the_keyboard_away_and_a_size_brings_it_back() {
        let mut s = typing(KeySize::Small, Field::Line);
        let (x, y) = BUTTON;
        s.input(Input::PenDown { x, y });
        wait(&mut s, HOLD_MS / 2);
        s.input(Input::PenUp { x, y });
        assert!(s.prog_field.is_none() && !s.sizes_up());
        held(&mut s);
        let (x, y) = mid(2);
        s.input(Input::PenUp { x, y });
        assert!(s.prog_field.is_some() && s.kb.size == KeySize::Large);
    }

    #[test]
    fn the_shell_s_own_fields_have_the_button_too() {
        for page in [Screen::AddPlace, Screen::KeyEntry] {
            let mut s = crate::tests::shell(true);
            s.open(page);
            s.typed(Typed::Char('o'));
            drawn(&mut s);
            assert!(s.keys_shown());
            // held and slid: Large, on its way, what is typed kept
            held(&mut s);
            let (x, y) = mid(2);
            s.input(Input::PenMove { x, y });
            s.input(Input::PenUp { x, y });
            assert!(s.sizes_moving(), "{page:?}: the keys glide");
            wait(&mut s, GLIDE_MS + 32);
            assert_eq!(
                (s.kb.size, s.system().keys),
                (KeySize::Large, KeySize::Large)
            );
            assert_eq!((s.typed_n, s.screen()), (1, page));
            // tapped: away, a key's place types nothing; tapped: back
            let tap = |s: &mut Shell, (x, y)| {
                s.input(Input::PenDown { x, y });
                s.input(Input::PenUp { x, y });
                drawn(s);
            };
            tap(&mut s, BUTTON);
            assert!(!s.has_keyboard() && s.keys_shown());
            tap(&mut s, (240, 500));
            assert_eq!((s.typed_n, s.screen()), (1, page));
            tap(&mut s, BUTTON);
            assert!(s.has_keyboard());
            // the D-pad: Down to it, held, Left to Medium
            s.focus = Some(Target::Cap(s.kb.at(W / 2, H - 60).unwrap()));
            for _ in 0..4 {
                if s.focus != Some(Target::Keys) {
                    s.input(Input::Key(Key::Down));
                }
            }
            assert_eq!(s.focus, Some(Target::Keys), "{page:?}: Down comes to it");
            s.input(Input::Key(Key::Enter));
            wait(&mut s, HOLD_MS + 16);
            s.input(Input::Held(Key::Enter));
            s.input(Input::Key(Key::Left));
            s.input(Input::Key(Key::Enter));
            s.input(Input::Lifted(Key::Enter));
            assert_eq!(s.system().keys, KeySize::Medium);
            assert!(s.has_keyboard());
            s.input(Input::Key(Key::Up));
            assert!(matches!(s.focus, Some(Target::Cap(_))));
            // put away, the page opened again has it up
            tap(&mut s, BUTTON);
            s.open(page);
            assert!(s.has_keyboard());
        }
    }

    #[test]
    fn the_d_pad_holds_enter_on_the_button() {
        for size in KeySize::ALL {
            let mut s = typing(size, Field::Line);
            let down_to = |s: &mut Shell| {
                for _ in 0..12 {
                    if s.focus == Some(Target::Keys) {
                        return;
                    }
                    s.input(Input::Key(Key::Down));
                }
                panic!("{size:?}: Down never comes to the button");
            };
            down_to(&mut s);
            seen();
            // held: the sizes, the one now lit
            s.input(Input::Key(Key::Enter));
            assert!(s.prog_field.is_some(), "not before it is let go");
            wait(&mut s, HOLD_MS + 16);
            s.input(Input::Held(Key::Enter));
            assert_eq!(s.kb_sizes.unwrap().at, Some(size as u8));
            s.input(Input::Key(Key::Left));
            s.input(Input::Key(Key::Left));
            s.input(Input::Key(Key::Right));
            s.input(Input::Key(Key::Enter));
            assert_eq!(s.system().keys, KeySize::Medium);
            s.input(Input::Lifted(Key::Enter));
            assert!(s.prog_field.is_some(), "that Enter's lift taps nothing");
            // tapped: away, and back from the page's end
            s.input(Input::Key(Key::Enter));
            s.input(Input::Lifted(Key::Enter));
            assert!(s.prog_field.is_none());
            s.set_focus(None);
            down_to(&mut s);
            s.input(Input::Key(Key::Enter));
            s.input(Input::Lifted(Key::Enter));
            assert!(s.prog_field.is_some());
            // Up: the keys again
            s.input(Input::Key(Key::Up));
            assert!(matches!(s.focus, Some(Target::Cap(_))));
        }
    }

    #[test]
    fn on_the_way_no_key_lies_on_another_and_it_ends_where_it_stays() {
        let mut n = 0;
        for (field, symbols) in [
            (Field::Line, false),
            (Field::Email, false),
            (Field::Phone, false),
            // (its signs change rows between the sizes, so they cross)
            (Field::Line, true),
        ] {
            for from in KeySize::ALL {
                for to in KeySize::ALL.into_iter().filter(|t| *t != from) {
                    let mut old = typing(from, field).kb;
                    old.symbols = symbols;
                    let new = Keyboard { size: to, ..old };
                    for done in (0..=WHOLE).step_by(64) {
                        let m = Moving { from: &old, done };
                        let all = new.moved(m);
                        for (i, (_, a)) in all.iter().enumerate() {
                            assert!(a.y >= PANEL.y && a.y + a.h <= PANEL.y + PANEL.h);
                            assert!(a.right() <= W);
                            for (_, b) in all[i + 1..].iter().filter(|_| !symbols) {
                                assert!(
                                    a.intersect(b).is_empty(),
                                    "{from:?} {to:?} {done}: {a:?} {b:?}"
                                );
                            }
                        }
                        n += 1;
                    }
                    let end: Vec<_> = new
                        .moved(Moving {
                            from: &old,
                            done: WHOLE,
                        })
                        .into_iter()
                        .filter(|k| !k.1.is_empty())
                        .collect();
                    let mut rest: Vec<_> = (0..CAPS)
                        .filter_map(|i| new.cap(i))
                        .filter(|k| !matches!(k.0, Cap::Suggest(_)))
                        .collect();
                    assert_eq!(end.len(), rest.len());
                    rest.retain(|k| !end.contains(k));
                    assert!(rest.is_empty(), "{rest:?}");
                }
            }
        }
        assert_eq!(n, 4 * 6 * 17);
    }
}
