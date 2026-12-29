//! A keyboard's keys (USB or Bluetooth, read by `rp-hid` and turned into
//! actions by its keymap) as the shell takes them, ADR-0033 P5 (option A)
//! in its two tiers: arrows and Enter drive the D-pad's actions; Esc is
//! back, the Windows key opens Start, Alt+Tab switches programs, whatever
//! has focus (global); typing, Delete, Tab and Ctrl+C/X/V/Z go to the
//! field or program that has focus (contextual). The Axim's own buttons
//! keep their jobs ([`Input::Key`]).
//!
//! Rule 0. Windows Mobile hands a keyboard's keys to the focused window
//! as virtual keys and stops there: no Start key, no switching, and a key
//! means whatever each program makes of it. Ours does what the same key
//! does on a desktop everywhere in the OS, through the paths the stylus
//! and the on-screen keyboard already use (a typed letter is the on-screen
//! key's letter), so nothing has a second, keyboard-only behavior to get
//! wrong.

use super::{Action, Input, Key, Screen, Shell, Target};
use rp_app::Program as _;

/// One keyboard action.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Typed {
    /// An arrow: the D-pad's direction ([`Key::Up`] to [`Key::Right`]).
    Arrow(Key),
    /// Enter: Done in a field, else the D-pad's centre.
    Enter,
    /// A letter.
    Char(char),
    /// Backspace.
    Delete,
    /// Tab: the next field, where the program has one.
    Tab,
    /// Esc: back or cancel.
    Back,
    /// The Windows key alone: Start.
    Start,
    /// Alt+Tab: to the last program, or back to Today from one.
    SwitchApps,
    /// Ctrl+C.
    Copy,
    /// Ctrl+X.
    Cut,
    /// Ctrl+V: the shared clipboard typed into the field.
    Paste,
    /// Ctrl+Z.
    Undo,
}

/// The right softkeys that leave where they are (Esc presses them).
const LEAVING: [&str; 5] = ["Done", "Cancel", "Back", "Close", "OK"];

impl Shell {
    /// Whether Calculator is the program up.
    fn sums(&self) -> bool {
        self.screen == Screen::Program
            && self
                .program
                .borrow()
                .as_ref()
                .is_some_and(|p| p.title() == "Calculator")
    }

    /// A keyboard's action.
    pub fn typed(&mut self, t: Typed) -> Action {
        // (the on-screen keyboard's choices go as another keyboard types)
        if !matches!(t, Typed::Arrow(_)) {
            self.set_hold(None);
            // the sizes: Enter takes one, Esc only puts them away
            if self.sizes_up() {
                if t == Typed::Enter {
                    return self.input(Input::Key(Key::Enter));
                }
                self.sizes_back();
                if t == Typed::Back {
                    return Action::Redraw;
                }
            }
        }
        let own_field = self.field_screen();
        let field = self.kb_field().is_some();
        match t {
            Typed::Arrow(k @ (Key::Up | Key::Down | Key::Left | Key::Right)) => {
                self.input(Input::Key(k))
            }
            Typed::Arrow(_) => Action::Nothing,
            Typed::Enter if self.focus == Some(Target::Keys) => self.activate(Target::Keys),
            Typed::Enter if own_field => {
                self.field_done();
                Action::Redraw
            }
            Typed::Enter if field => self.kb_event(rp_app::Event::Done),
            Typed::Enter => self.input(Input::Key(Key::Enter)),
            Typed::Char(c) if own_field => {
                self.own_field(c.encode_utf8(&mut [0; 4]).as_bytes(), false)
            }
            Typed::Char(c) if field => self.kb_event(rp_app::Event::Char(c)),
            Typed::Delete if own_field => self.own_field(&[], true),
            Typed::Delete if field => self.kb_event(rp_app::Event::Delete),
            Typed::Tab
                if field
                    && self
                        .program
                        .borrow()
                        .as_ref()
                        .is_some_and(|p| p.keyboard_next()) =>
            {
                self.kb_event(rp_app::Event::Done)
            }
            Typed::Paste if own_field || field => {
                let clip = *self.lent.clip.borrow();
                let text = clip.get();
                if text.is_empty() {
                    self.show_notice("Clipboard empty");
                    return Action::Redraw;
                }
                if own_field {
                    return self.own_field(text, false);
                }
                let mut a = Action::Nothing;
                for c in text.utf8_chunks().flat_map(|c| c.valid().chars()) {
                    a = self.kb_event(rp_app::Event::Char(c));
                }
                a
            }
            Typed::Copy | Typed::Cut | Typed::Undo if self.screen == Screen::Program => {
                let s = match t {
                    Typed::Copy => rp_app::Shortcut::Copy,
                    Typed::Cut => rp_app::Shortcut::Cut,
                    _ => rp_app::Shortcut::Undo,
                };
                self.program_event(rp_app::Event::Shortcut(s))
            }
            Typed::Back => self.back(),
            Typed::Start => self.activate(Target::Start),
            // (the stack up: its next card; in an app: the one used before
            // it, or Today with no other open)
            Typed::SwitchApps if self.switcher().is_some() => self.input(Input::Key(Key::Down)),
            Typed::SwitchApps => match (self.screen, self.last_app) {
                (Screen::Program, _) => match self.open_apps().apps() {
                    [_, n, ..] if self.app_shown().is_some() => {
                        let n = *n;
                        self.input(Input::Key(Key::Home));
                        self.last_app = Some(n);
                        Action::OpenProgram(n)
                    }
                    _ => self.input(Input::Key(Key::Home)),
                },
                (Screen::Today, Some(n)) if self.programs => Action::OpenProgram(n),
                _ => Action::Nothing,
            },
            // Calculator has no field: what is typed is its sum. No other
            // program is sent a letter it has nowhere to show.
            Typed::Char(c) if self.sums() => self.program_event(rp_app::Event::Char(c)),
            Typed::Delete if self.sums() => self.program_event(rp_app::Event::Delete),
            // Typing with nothing to type into, Tab without a next field,
            // a shortcut outside a program: nothing.
            _ => Action::Nothing,
        }
    }

    /// A mouse's report (ADR-0033 P4): its motion, wheel and buttons held.
    pub fn pointed(&mut self, dx: i32, dy: i32, wheel: i32, buttons: u32) -> Action {
        let mut strokes = [crate::pointer::Stroke::Wheel(true); 12];
        let mut n = 0;
        let now = self.now;
        self.ptr.report(dx, dy, wheel, buttons, now, &mut |s| {
            if n < strokes.len() {
                strokes[n] = s;
                n += 1;
            }
        });
        let mut out = Action::Nothing;
        for &s in &strokes[..n] {
            let a = self.stroke(s);
            if !matches!(a, Action::Nothing) {
                out = a;
            }
        }
        out
    }

    /// Where a mouse's pointer shows now, and its alpha (the cursor
    /// plane's place and plane alpha); `None`: off.
    #[must_use]
    pub fn pointer(&self) -> Option<(u16, u16, u8)> {
        self.ptr.shown(self.now)
    }

    /// One of the pointer's strokes, as the stylus's or the D-pad's.
    pub(crate) fn stroke(&mut self, s: crate::pointer::Stroke) -> Action {
        use crate::pointer::Stroke;
        let e = match s {
            Stroke::Down(x, y) => Input::PenDown { x, y },
            Stroke::Move(x, y) => Input::PenMove { x, y },
            Stroke::Up(x, y) => Input::PenUp { x, y },
            Stroke::Wheel(up) => Input::Key(if up { Key::Up } else { Key::Down }),
        };
        self.ptr_pen = true;
        let a = self.input(e);
        self.ptr_pen = false;
        a
    }

    /// Esc: closes the Start menu; in a program presses its right
    /// softkey when that leaves (Done, Cancel, Back), else goes Home; on
    /// the shell's own screens goes back; leaves the stack of open apps; on
    /// Today, nothing.
    fn back(&mut self) -> Action {
        if self.menu_open {
            self.set_menu(false);
            return Action::Redraw;
        }
        // (the stack of open apps stands over Today)
        if let Some(a) = self.switcher_back() {
            return a;
        }
        match self.screen {
            // A card held out of the ring: Cancel (R1146).
            Screen::Today if self.carousel_held => self.input(Input::Key(Key::Home)),
            Screen::Today => Action::Nothing,
            Screen::Program => {
                if LEAVING.contains(&self.softkeys().1) {
                    self.program_event(rp_app::Event::Key(rp_app::Key::SoftRight))
                } else {
                    self.input(Input::Key(Key::Home))
                }
            }
            _ => {
                self.go_back();
                Action::Redraw
            }
        }
    }

    /// Bytes typed into (or one deleted from) the shell's own field.
    pub(crate) fn own_field(&mut self, bytes: &[u8], delete: bool) -> Action {
        if delete {
            rp_app::words::rub(&self.typed, &mut self.typed_n);
        } else {
            self.type_bytes(bytes);
        }
        self.typed[self.typed_n..].fill(0);
        self.field_changed();
        Action::Redraw
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::Typed;
    use crate::tests::shell;
    use crate::{Action, Input, Key, SOFT_LEFT, Screen};
    use core::cell::RefCell;
    use rp_draw::Frame;
    use std::boxed::Box;
    use std::vec::Vec;

    std::thread_local! {
        static SEEN: RefCell<Vec<rp_app::Event>> = const { RefCell::new(Vec::new()) };
    }

    /// A program with a name field (when `field`), its right softkey
    /// `right`; every event kept.
    struct Typist {
        field: bool,
        right: &'static str,
    }

    impl rp_app::Program for Typist {
        fn title(&self) -> &'static str {
            "Typist"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", self.right)
        }
        fn draw(&mut self, _f: &mut Frame, _cx: &rp_app::Ctx) {}
        fn event(&mut self, e: rp_app::Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
            SEEN.with(|s| s.borrow_mut().push(e));
            rp_app::Reply::Redraw
        }
        fn keyboard(&self) -> Option<rp_app::Field> {
            self.field.then_some(rp_app::Field::Name)
        }
    }

    fn seen() -> Vec<rp_app::Event> {
        SEEN.with(|s| core::mem::take(&mut *s.borrow_mut()))
    }

    fn with(field: bool, right: &'static str) -> crate::Shell {
        let mut s = shell(true);
        s.use_programs(true);
        s.open_program(Box::leak(Box::new(Typist { field, right })));
        s.settle();
        seen();
        s
    }

    #[test]
    fn typing_reaches_the_field_as_the_on_screen_keys_do() {
        use rp_app::Event::{Char, Delete, Done, Shortcut};
        let mut s = with(true, "Done");
        for t in [
            Typed::Char('h'),
            Typed::Char('i'),
            Typed::Delete,
            Typed::Enter,
        ] {
            s.typed(t);
        }
        assert_eq!(seen(), [Char('h'), Char('i'), Delete, Done]);
        // Ctrl+V: nothing on the clipboard says so; then its text typed
        s.typed(Typed::Paste);
        assert!(seen().is_empty());
        *s.lent.clip.borrow_mut() = rp_app::Text::of(b"ok");
        s.typed(Typed::Paste);
        assert_eq!(seen(), [Char('o'), Char('k')]);
        // letters past ASCII go whole, typed or pasted (R1128)
        *s.lent.clip.borrow_mut() = rp_app::Text::of("né".as_bytes());
        s.typed(Typed::Paste);
        s.typed(Typed::Char('ü'));
        assert_eq!(seen(), [Char('n'), Char('é'), Char('ü')]);
        // Ctrl+C, X, Z: to the program
        for t in [Typed::Copy, Typed::Cut, Typed::Undo] {
            s.typed(t);
        }
        assert_eq!(
            seen(),
            [
                Shortcut(rp_app::Shortcut::Copy),
                Shortcut(rp_app::Shortcut::Cut),
                Shortcut(rp_app::Shortcut::Undo)
            ]
        );
    }

    #[test]
    fn with_no_field_letters_type_nothing_and_enter_is_the_dpads() {
        let mut s = with(false, "Done");
        assert_eq!(s.typed(Typed::Char('x')), Action::Nothing);
        assert_eq!(s.typed(Typed::Tab), Action::Nothing);
        s.typed(Typed::Enter);
        assert_eq!(seen(), [rp_app::Event::Key(rp_app::Key::Enter)]);
        s.typed(Typed::Arrow(Key::Down));
        assert_eq!(seen(), [rp_app::Event::Key(rp_app::Key::Down)]);
    }

    #[test]
    fn esc_presses_a_leaving_softkey_or_goes_home() {
        let mut s = with(false, "Done");
        s.typed(Typed::Back);
        assert_eq!(seen(), [rp_app::Event::Key(rp_app::Key::SoftRight)]);
        // a right softkey that doesn't leave (a menu): Esc goes Home
        let mut s = with(false, "Menu");
        s.typed(Typed::Back);
        assert!(seen().is_empty(), "the menu not opened");
        s.settle();
        assert_eq!(s.screen(), Screen::Today);
        // on Today: nothing
        assert_eq!(s.typed(Typed::Back), Action::Nothing);
    }

    #[test]
    fn the_windows_key_opens_start_and_esc_closes_it() {
        let mut s = shell(true);
        s.typed(Typed::Start);
        assert!(s.menu_open());
        s.typed(Typed::Back);
        assert!(!s.menu_open());
    }

    #[test]
    fn a_keyboard_alone_reaches_back_to_loader() {
        // the OS's Bluetooth check (emu-today-bt, R667) drives the shell
        // with a bonded keyboard's keys only: the Windows key, Down past
        // the menu's end (the last entry stays), Enter
        let mut s = shell(true);
        s.use_programs(true);
        s.typed(Typed::Start);
        assert!(s.menu_open());
        // the first Down places the focus; the model sends 24 (the menu
        // has 16 entries in the OS)
        for _ in 0..24 {
            s.typed(Typed::Arrow(Key::Down));
        }
        assert_eq!(s.focus, Some(crate::Target::Menu(s.menu_len() - 1)));
        assert_eq!(s.typed(Typed::Enter), Action::BackToLoader);
    }

    #[test]
    fn alt_tab_goes_between_today_and_the_last_program() {
        let mut s = shell(true);
        s.use_programs(true);
        assert_eq!(
            s.typed(Typed::SwitchApps),
            Action::Nothing,
            "none opened yet"
        );
        // Today's left softkey opens Calendar: remembered
        let (x, y) = (SOFT_LEFT.x + 20, SOFT_LEFT.y + 20);
        s.input(Input::PenDown { x, y });
        assert_eq!(s.input(Input::PenUp { x, y }), Action::OpenProgram(0));
        s.open_program(Box::leak(Box::new(Typist {
            field: false,
            right: "Done",
        })));
        s.settle();
        // from the program: Today; from Today: the program again
        s.typed(Typed::SwitchApps);
        s.settle();
        assert_eq!(s.screen(), Screen::Today);
        assert_eq!(s.typed(Typed::SwitchApps), Action::OpenProgram(0));
    }

    /// The pointer moved to `(x, y)` from the screen's middle, with fast
    /// reports and then single counts.
    fn point_to(s: &mut crate::Shell, x: u16, y: u16) {
        for _ in 0..400 {
            let (px, py) = s.ptr.at();
            if (px, py) == (x, y) {
                return;
            }
            let d = |a: u16, b: u16| i32::from(b > a) - i32::from(b < a);
            s.pointed(d(px, x), d(py, y), 0, 0);
        }
        panic!("never reached ({x}, {y}): {:?}", s.ptr.at());
    }

    #[test]
    fn a_mouse_click_is_the_stylus_tap() {
        let mut s = shell(true);
        s.use_programs(true);
        assert_eq!(s.pointer(), None, "no pointer until the mouse moves");
        let (x, y) = (SOFT_LEFT.x + 20, SOFT_LEFT.y + 20);
        for _ in 0..80 {
            s.pointed(-12, 12, 0, 0);
        }
        point_to(&mut s, x, y);
        assert_eq!(s.pointer().map(|p| (p.0, p.1, p.2)), Some((x, y, 255)));
        s.pointed(0, 0, 0, 1);
        assert_eq!(s.pointed(0, 0, 0, 0), Action::OpenProgram(0));
        assert!(s.pointer().is_some(), "its own taps leave it shown");
        // the stylus touching: gone
        s.input(Input::PenDown { x: 10, y: 300 });
        s.input(Input::PenUp { x: 10, y: 300 });
        assert_eq!(s.pointer(), None);
    }

    #[test]
    fn a_right_click_holds_and_lifts_in_the_ticks() {
        let mut s = with(false, "Done");
        s.tick(1_000);
        s.pointed(0, 0, 0, 2);
        s.pointed(0, 0, 0, 0);
        let (x, y) = s.ptr.at();
        let ev = seen();
        // (after the program's first tick as it opened, R928)
        let first = ev.iter().find(|e| **e != rp_app::Event::Tick);
        assert_eq!(first, Some(&rp_app::Event::PenDown { x, y }));
        assert!(!ev.iter().any(|e| matches!(e, rp_app::Event::PenUp { .. })));
        s.tick(1_000 + crate::pointer::HOLD_MS);
        assert!(seen().contains(&rp_app::Event::PenUp { x, y }), "lifted");
    }

    #[test]
    fn the_wheel_moves_as_the_dpad() {
        let mut s = with(false, "Done");
        s.pointed(0, 0, -2, 0);
        s.pointed(0, 0, 1, 0);
        let keys: Vec<_> = seen()
            .into_iter()
            .filter(|e| matches!(e, rp_app::Event::Key(_)))
            .collect();
        use rp_app::Event::Key as K;
        assert_eq!(
            keys,
            [
                K(rp_app::Key::Down),
                K(rp_app::Key::Down),
                K(rp_app::Key::Up)
            ]
        );
    }

    #[test]
    fn arrows_are_the_dpads_keys() {
        let (mut a, mut b) = (shell(true), shell(true));
        for k in [Key::Down, Key::Right, Key::Up, Key::Left] {
            assert_eq!(a.typed(Typed::Arrow(k)), b.input(Input::Key(k)));
        }
        assert_eq!(a.typed(Typed::Arrow(Key::Home)), Action::Nothing);
    }
}
