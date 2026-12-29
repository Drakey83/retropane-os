//! The on-screen keyboard at work: the stylus and the D-pad on its keys,
//! what a key types, and a held letter's accents (R1128, the pick A on
//! `docs/design/mockups/accents-typing.png`: hold the letter, slide to one,
//! lift). One path for whoever types: the open program, a desktop's Start
//! menu, the shell's own fields.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile typed an accent from a
//! second layer of keys; a phone's hold wants a finger slid up onto a small
//! picture and has no keys. Ours chooses by the column the stylus is in, so
//! a slide along the key itself is enough, lifting where it was held types
//! the commonest, and the D-pad has the same choices: Enter held brings
//! them up, Left and Right choose, Enter types.

use super::{Action, Input, Key, Shell, Target, keyboard};
use keyboard::{Cap, Face};
use rp_app::Program as _;

/// How long a key is held before its choices come up (DEL's own hold, and
/// Enter's in the keypad's timing).
const HOLD_MS: u32 = super::DEL_HOLD_MS;

impl Shell {
    /// Whether the keyboard is up for one of the shell's own fields.
    fn own_keys(&self) -> bool {
        self.prog_field.is_none() && self.has_keyboard()
    }

    /// Draws the keyboard with `draw`, if one is up.
    pub(crate) fn with_keys(&self, draw: impl FnOnce(&keyboard::Keyboard, &Face)) {
        let program = self.prog_field.is_some() && !self.desk_start;
        if self.prog_field.is_none() && !self.has_keyboard() {
            return;
        }
        let cap = |t| match t {
            Some(Target::Cap(i)) => Some(i),
            _ => None,
        };
        let mut words = [rp_app::Text::EMPTY; 3];
        let mut next = false;
        if program && let Some(p) = self.program.borrow_mut().as_mut() {
            words = p.suggested();
            next = p.keyboard_next();
        }
        draw(
            &self.kb,
            &Face {
                ui: self.fonts.ui,
                label: self.fonts.label,
                look: &self.program_look(),
                pressed: cap(self.pressed),
                focus: cap(self.focus),
                hold: self.kb_hold.as_ref(),
                moving: self.moving(),
                done: if next { b"NEXT" } else { b"DONE" },
                words: &words,
            },
        );
    }

    /// The keyboard told which other alphabets its field takes: those
    /// switched on, but where only plain letters are any good (an e-mail
    /// address, a link, a password, a key). It is in the one typed last.
    pub(crate) fn kb_alphabets(&mut self) {
        use rp_app::Field;
        let plain = match self.prog_field {
            Some(f) => !matches!(
                f,
                Field::Name | Field::Address | Field::Sentence | Field::Line
            ),
            None => self.screen == super::Screen::KeyEntry,
        };
        let has = if plain { 0 } else { self.system.alphabets };
        self.kb.alphabets = has;
        self.kb.letters = match self.kb_letters {
            n if n > 0 && has >> (n - 1) & 1 != 0 => n,
            _ => 0,
        };
    }

    /// The alphabet's key pressed: kept for the next field, and the D-pad
    /// still on it (the rows over it have another number of keys now).
    pub(crate) fn kb_turned(&mut self) {
        self.kb_letters = self.kb.letters;
        if matches!(self.focus, Some(Target::Cap(_)))
            && let Some(i) = self.kb.alphabet_key()
        {
            self.focus = Some(Target::Cap(i));
        }
        self.dirty(keyboard::PANEL);
    }

    /// The keyboard told which words the program suggests now.
    pub(crate) fn keys_words(&mut self) {
        let mut has = 0;
        if self.prog_field.is_some()
            && !self.desk_start
            && let Some(p) = self.program.borrow().as_ref()
        {
            for (n, w) in p.suggested().iter().enumerate() {
                has |= u8::from(!w.get().is_empty()) << n;
            }
        }
        if has != self.kb.words {
            self.dirty(self.kb.words_at());
            self.kb.words = has;
        }
    }

    /// The keyboard changes under whatever was held on it: let go.
    pub(crate) fn keys_let_go(&mut self) {
        self.set_hold(None);
        self.sizes_let_go();
        self.kb_enter = None;
        self.kb_since = None;
        if matches!(self.focus, Some(Target::Cap(_))) && !self.has_keyboard() {
            self.focus = None;
        }
    }

    pub(crate) fn set_hold(&mut self, h: Option<keyboard::Hold>) {
        if h == self.kb_hold {
            return;
        }
        for h in [self.kb_hold, h].into_iter().flatten() {
            self.dirty(h.r);
            // the letter shown large gives way to them, and back
            for r in [self.kb.pop_rect(h.cap), self.kb.cap(h.cap).map(|c| c.1)] {
                self.dirty(r.unwrap_or(h.r));
            }
        }
        self.kb_hold = h;
    }

    /// The key under the stylus held long enough: its choices come up.
    /// Whether they did.
    pub(crate) fn hold_tick(&mut self) -> bool {
        let Some(since) = self.kb_since else {
            return false;
        };
        let Some(Target::Cap(i)) = self.pressed.filter(|_| self.kb_touch.is_some()) else {
            self.kb_since = None;
            return false;
        };
        if self.now.wrapping_sub(since) < HOLD_MS {
            return false;
        }
        self.kb_since = None;
        self.set_hold(self.kb.hold(i, Some(self.kb_pen)));
        true
    }

    /// The keyboard's touch, for whichever types into it; `None` when the
    /// input isn't the keyboard's.
    ///
    /// From its landing to its lift (R416): the key under the stylus is
    /// shown large above it as it goes down and follows it as it slides,
    /// and the key under it when it lifts is the one typed. The touch
    /// filter reports a landing at its first steady sample, 11 ms in, and
    /// refines the place with the samples after (drivers/touch-cal); typing
    /// on the landing took a place still settling: run today-0016 went down
    /// at 414,536 (the space key) and lifted at 414,565 (DONE), so a space
    /// was typed and the number never kept. iOS and Android type on the
    /// lift too; Windows Mobile's SIP typed on the touch. A slide off the
    /// keyboard types nothing.
    pub(crate) fn keyboard_touch(&mut self, e: Input) -> Option<Action> {
        let typing = self.prog_field.is_some() || self.has_keyboard();
        if let Some(down) = self.kb_touch
            && let Input::PenMove { x, y } | Input::PenUp { x, y } = e
        {
            let lift = matches!(e, Input::PenUp { .. });
            self.kb_pen = (x, y);
            if let Some(mut h) = self.kb_hold.filter(|_| typing) {
                let key = self.kb.cap(h.cap).map_or(h.r, |c| c.1);
                h.follow((x, y), key);
                self.set_hold(Some(h));
                if lift {
                    self.kb_touch = None;
                    self.set_hold(None);
                    self.set_pressed(None);
                    if let Some(k) = h.at {
                        return Some(self.type_choice(h.say[usize::from(k)]));
                    }
                }
                return Some(Action::Redraw);
            }
            let on = typing && self.kb.covers(x, y);
            let under = if on { self.kb.at(x, y) } else { None };
            // Between two keys the one shown stays; off the panel, none.
            let cap = match (on, under, self.pressed) {
                (false, ..) => None,
                (true, Some(i), _) => Some(i),
                (true, None, Some(Target::Cap(i))) => Some(i),
                (true, None, _) => None,
            };
            if lift {
                self.kb_touch = None;
                self.set_pressed(None);
                let Some(i) = cap else {
                    return Some(Action::Redraw);
                };
                return Some(self.type_cap(i, down, (x, y)));
            }
            self.set_pressed(cap.map(Target::Cap));
            return Some(Action::Redraw);
        }
        match e {
            Input::PenDown { .. } if self.kb_hold.is_some() => {
                // the D-pad's choices put away by a touch anywhere, which
                // then does what it would have done
                self.set_hold(None);
                self.keyboard_touch(e)
            }
            Input::PenDown { x, y } if typing && self.kb.covers(x, y) => {
                self.keys_words();
                (self.kb_touch, self.kb_pen) = (Some((x, y)), (x, y));
                // The key under the stylus shown large above it while it
                // is down (the user on the X51v, 2026-11-15).
                self.set_pressed(self.kb.at(x, y).map(Target::Cap));
                Some(Action::Redraw)
            }
            Input::PenUp { x, y } | Input::PenMove { x, y } if typing && self.kb.covers(x, y) => {
                Some(Action::Nothing)
            }
            _ => None,
        }
    }

    /// The D-pad on the keyboard (design rule: the D-pad reaches whatever
    /// the stylus does); `None` when the key isn't the keyboard's.
    pub(crate) fn keyboard_key(&mut self, e: Input) -> Option<Action> {
        if self.prog_field.is_none() && !self.has_keyboard() {
            return None;
        }
        let key = match e {
            Input::Held(Key::Enter) => {
                let h = self.kb_enter.take()?;
                self.set_hold(Some(h));
                return Some(Action::Redraw);
            }
            Input::Key(k) => k,
            _ => return None,
        };
        self.kb_enter = None;
        if let Some(mut h) = self.kb_hold {
            match key {
                Key::Left | Key::Right => {
                    h.step(key == Key::Right);
                    self.set_hold(Some(h));
                }
                Key::Up | Key::Down => self.set_hold(None),
                Key::Enter => {
                    self.set_hold(None);
                    let c = h.say[usize::from(h.at.unwrap_or(0))];
                    if h.typed {
                        // Enter's press typed the plain letter
                        self.type_delete();
                    }
                    return Some(self.type_choice(c));
                }
                _ => {
                    self.set_hold(None);
                    return None;
                }
            }
            return Some(Action::Redraw);
        }
        let Some(Target::Cap(i)) = self.focus else {
            // In a program its own first: Down, where it has nothing lower
            // to go to, comes to the keyboard, as it does to the orb; and
            // the centre, where it has nothing to press, so the field a form
            // stands on is typed in from there (its Down is the next field).
            let own = match key {
                Key::Down => rp_app::Key::Down,
                Key::Enter => rp_app::Key::Enter,
                _ => return None,
            };
            if self.prog_field.is_none() || self.focus.is_some() {
                return None;
            }
            let a = self.kb_event(rp_app::Event::Key(own));
            if a == Action::Nothing && self.prog_field.is_some() {
                self.set_focus(Some(Target::Cap(self.kb.home())));
                return Some(Action::Redraw);
            }
            return Some(a);
        };
        if key == Key::Enter {
            self.kb_enter = self.kb.hold(i, None);
            return Some(self.type_cap(i, (0, 0), (0, 0)));
        }
        // The shell's own screens walk every target with their own arrows.
        if self.own_keys() || !matches!(key, Key::Up | Key::Down | Key::Left | Key::Right) {
            return None;
        }
        if self.kb.cap(i).is_none() {
            // its key went (the words did)
            self.set_focus(Some(Target::Cap(self.kb.home())));
        } else if let Some(j) = self.kb.beside(i, key) {
            self.set_focus(Some(Target::Cap(j)));
        } else if key == Key::Down && self.keys_shown() {
            // past the bottom: the keyboard's own button, in the bar
            self.set_focus(Some(Target::Keys));
        } else if key == Key::Up {
            // past the top: the arrows are the program's again
            self.set_focus(None);
        }
        Some(Action::Redraw)
    }

    /// A held key's choice typed.
    fn type_choice(&mut self, c: char) -> Action {
        self.kb.press(Cap::Char(b' '));
        self.dirty(keyboard::PANEL);
        self.prog_last = 0;
        if self.own_keys() {
            self.own_field(c.encode_utf8(&mut [0; 4]).as_bytes(), false)
        } else {
            self.kb_event(rp_app::Event::Char(c))
        }
    }

    fn type_delete(&mut self) {
        if self.own_keys() {
            self.own_field(&[], true);
        } else {
            self.kb_event(rp_app::Event::Delete);
        }
    }

    /// The PC's clipboard, as it came, typed into the program's field (one
    /// line of it, but in a note).
    pub(crate) fn pc_clip_typed(&mut self, text: &[u8]) {
        let lines = self.prog_field == Some(rp_app::Field::Sentence);
        let text = text.trim_ascii();
        for c in text.utf8_chunks().flat_map(|c| c.valid().chars()) {
            if c == '\n' && !lines {
                break;
            }
            if c >= ' ' || c == '\n' {
                self.kb_event(rp_app::Event::Char(c));
            }
        }
    }

    /// The program keyboard's key at a point, if any.
    pub(crate) fn cap_at(&self, x: u16, y: u16) -> Option<u8> {
        self.kb.at(x, y)
    }

    /// Key `i` of the keyboard typed (the touch went down at `down` and
    /// lifted at `up`, for the run log).
    fn type_cap(&mut self, i: u8, down: (u16, u16), up: (u16, u16)) -> Action {
        if self.own_keys() {
            self.cap_tapped(i);
            return Action::Redraw;
        }
        let field = self.prog_field;
        let Some((cap, _)) = self.kb.cap(i) else {
            return Action::Redraw;
        };
        let before = self.kb;
        let ev = match self.kb.press(cap) {
            Cap::Char(c) => {
                // Capitals at each word (names, addresses) and each
                // sentence; the shift comes back by itself.
                let next = match field {
                    Some(rp_app::Field::Name | rp_app::Field::Address) => c == b' ',
                    Some(rp_app::Field::Sentence) => {
                        (c == b' ' && matches!(self.prog_last, b'.' | b'!' | b'?')) || c == b'\n'
                    }
                    _ => false,
                };
                self.prog_last = c;
                if next && !self.kb.symbols {
                    self.kb.shift = true;
                }
                Some(rp_app::Event::Char(char::from(c)))
            }
            Cap::Letter(c) => {
                self.prog_last = 0;
                Some(rp_app::Event::Char(c))
            }
            Cap::Alphabet => {
                self.kb_turned();
                None
            }
            Cap::Com => {
                for c in ".co".chars() {
                    self.kb_event(rp_app::Event::Char(c));
                }
                Some(rp_app::Event::Char('m'))
            }
            Cap::Suggest(n) => Some(rp_app::Event::Suggestion(n)),
            // The shared clipboard typed into the field.
            Cap::Paste => {
                let clip = *self.lent.clip.borrow();
                let text = clip.get();
                if text.is_empty() {
                    self.show_notice("Clipboard empty");
                    None
                } else {
                    // the last one goes the way a typed key does
                    let mut last = None;
                    for c in text.utf8_chunks().flat_map(|c| c.valid().chars()) {
                        if let Some(c) = last.replace(c) {
                            self.kb_event(rp_app::Event::Char(c));
                        }
                    }
                    last.map(rp_app::Event::Char)
                }
            }
            Cap::FromPc => {
                self.want(super::weather_net::Ask::Clip);
                self.show_notice("Asking your PC");
                None
            }
            // a held DEL's lift: its deletes are made (R1026)
            Cap::Delete if core::mem::take(&mut self.del_swallow) => None,
            Cap::Delete => Some(rp_app::Event::Delete),
            Cap::Done => Some(rp_app::Event::Done),
            Cap::Shift | Cap::Symbols => None,
        };
        if before.shift != self.kb.shift || before.symbols != self.kb.symbols {
            self.dirty(keyboard::PANEL);
        }
        let Some(ev) = ev else {
            return Action::Redraw;
        };
        let done = ev == rp_app::Event::Done;
        let next = done
            && !self.desk_start
            && self
                .program
                .borrow()
                .as_ref()
                .is_some_and(|p| p.keyboard_next());
        let a = self.kb_event(ev);
        // DONE and NEXT in the run log with the program's answer (R416:
        // nothing named the DONE, so the log could not say whether it
        // reached Contacts or what keep did).
        if done {
            self.log_done(next, down, up);
        }
        a
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    /// R1282: Greek typed by the stylus and by the D-pad; the alphabet kept
    /// for the next field, but a password's keyboard is plain; switched off
    /// in Settings, it is gone at once.
    #[test]
    fn another_alphabet_is_typed_by_its_own_key() {
        use rp_app::Field;
        for size in KeySize::ALL {
            let mut s = typing(size, Field::Line);
            let has = |s: &Shell| s.kb.alphabet_key();
            assert_eq!(has(&s), None, "off until asked for");
            let set = |s: &mut Shell, v| {
                let sys = s.system().with(Change::Alphabets(v)).unwrap();
                s.set_system(sys);
            };
            set(&mut s, 1);
            // by the D-pad: on the key still after each press
            s.set_focus(Some(Target::Cap(has(&s).unwrap())));
            for want in [1, 0, 1] {
                s.input(Input::Key(Key::Enter));
                assert_eq!(s.kb.letters, want);
                assert_eq!(s.focus, has(&s).map(Target::Cap));
            }
            let key = |s: &Shell, c: char| {
                (0..super::keyboard::CAPS)
                    .find_map(|i| s.kb.cap(i).filter(|k| k.0 == Cap::Letter(c)))
                    .unwrap()
                    .1
            };
            let r = key(&s, 'λ');
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            s.input(Input::PenDown { x, y });
            s.input(Input::PenUp { x, y });
            assert!(seen().contains(&rp_app::Event::Char('λ')), "{size:?}");
            // its capital
            s.kb.shift = true;
            key(&s, 'Λ');
            for (field, letters) in [
                (Field::Password, 0),
                (Field::Email, 0),
                (Field::Link, 0),
                (Field::Name, 1),
            ] {
                s.prog_field = Some(field);
                s.kb_alphabets();
                assert_eq!(s.kb.letters, letters, "{field:?}");
                assert_eq!(has(&s).is_some(), letters == 1);
            }
            set(&mut s, 2);
            assert_eq!(s.kb.letters, 0, "Greek is off");
            set(&mut s, 0);
            assert_eq!(has(&s), None);
        }
    }

    use super::keyboard::Cap;
    use crate::tests::{drawn, shell, tap};
    use crate::{Input, Key, Screen, Shell, Target};
    use core::cell::{Cell, RefCell};
    use rp_app::Event::{self, Char, Delete};
    use rp_app::system::{Change, KeySize};
    use rp_draw::{Cmd, Frame, Rect};
    use std::boxed::Box;
    use std::vec::Vec;

    std::thread_local! {
        static SEEN: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
        static WORDS: Cell<[&'static [u8]; 3]> = const { Cell::new([b""; 3]) };
    }

    /// A page of one field, painted over its whole area.
    struct Page(rp_app::Field);

    impl rp_app::Program for Page {
        fn title(&self) -> &'static str {
            "Page"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("Back", "Save")
        }
        fn draw(&mut self, f: &mut Frame, _cx: &rp_app::Ctx) {
            f.push(Cmd::Fill {
                r: rp_app::CONTENT,
                color: 0xFF12_3456,
            });
        }
        fn event(&mut self, e: Event, _cx: &rp_app::Ctx) -> rp_app::Reply {
            SEEN.with(|s| s.borrow_mut().push(e));
            match e {
                Event::Key(_) | Event::Tick => rp_app::Reply::Nothing,
                _ => rp_app::Reply::Redraw,
            }
        }
        fn keyboard(&self) -> Option<rp_app::Field> {
            Some(self.0)
        }
        fn suggestions(&self) -> [&[u8]; 3] {
            WORDS.get()
        }
    }

    pub(crate) fn seen() -> Vec<Event> {
        SEEN.with(|s| core::mem::take(&mut *s.borrow_mut()))
            .into_iter()
            .filter(|e| *e != Event::Tick)
            .collect()
    }

    pub(crate) fn typing(size: KeySize, field: rp_app::Field) -> Shell {
        WORDS.set([b""; 3]);
        let mut s = shell(true);
        s.use_programs(true);
        let sys = s.system().with(Change::Keys(size)).unwrap();
        s.set_system(sys);
        s.open_program(Box::leak(Box::new(Page(field))));
        s.settle();
        drawn(&mut s);
        assert_eq!(s.kb.size, size);
        seen();
        s
    }

    fn key(s: &Shell, c: u8) -> Rect {
        s.kb.cap(s.kb.cap_of(c).expect("the key")).unwrap().1
    }

    fn mid(r: Rect) -> (u16, u16) {
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    /// The stylus down on `r` and kept there until its choices are up.
    fn hold(s: &mut Shell, r: Rect) {
        let (x, y) = mid(r);
        s.tick(1_000);
        s.input(Input::PenDown { x, y });
        assert!(s.animating(), "the device ticks while it waits");
        s.tick(1_000 + super::HOLD_MS - 1);
        assert_eq!(s.kb_hold, None, "not before its time");
        s.tick(1_000 + super::HOLD_MS);
        assert!(s.kb_hold.is_some());
        assert!(!s.animating());
    }

    #[test]
    fn a_held_letter_offers_its_accents_and_the_lift_types_one() {
        for size in KeySize::ALL {
            let mut s = typing(size, rp_app::Field::Line);
            // lifted where it was held: the first
            let e = key(&s, b'e');
            hold(&mut s, e);
            let (x, y) = mid(e);
            s.input(Input::PenUp { x, y });
            let first = if size == KeySize::Large { '3' } else { 'é' };
            assert_eq!(seen(), [Char(first)]);
            assert!(s.kb_hold.is_none() && s.pressed.is_none());
            // slid to another, along the key
            hold(&mut s, e);
            let h = s.kb_hold.unwrap();
            let k = h.say.iter().position(|c| *c == 'ë').unwrap() as u8;
            let x = mid(h.key(k)).0;
            s.input(Input::PenMove { x, y });
            assert_eq!(s.kb_hold.unwrap().at, Some(k));
            s.input(Input::PenUp { x, y });
            assert_eq!(seen(), [Char('ë')]);
            // slid well away: nothing
            hold(&mut s, e);
            s.input(Input::PenMove { x, y: 120 });
            s.input(Input::PenUp { x, y: 120 });
            assert_eq!(seen(), []);
            // a tap types the letter alone
            tap(&mut s, e);
            assert_eq!(seen(), [Char('e')]);
        }
    }

    #[test]
    fn a_held_capital_offers_capitals_and_shift_goes_back() {
        // a name starts with Shift on
        let mut s = typing(KeySize::Small, rp_app::Field::Name);
        let e = key(&s, b'E');
        hold(&mut s, e);
        let (x, y) = mid(e);
        s.input(Input::PenUp { x, y });
        assert_eq!(seen(), [Char('É')]);
        assert!(!s.kb.shift);
    }

    #[test]
    fn a_key_with_nothing_to_offer_types_however_long_it_is_held() {
        let mut s = typing(KeySize::Small, rp_app::Field::Line);
        let (x, y) = mid(key(&s, b'q'));
        s.input(Input::PenDown { x, y });
        assert!(!s.animating());
        s.tick(9_000);
        s.input(Input::PenUp { x, y });
        assert_eq!(seen(), [Char('q')]);
    }

    #[test]
    fn the_d_pad_types_and_takes_an_accent_too() {
        use rp_app::Key as K;
        let mut s = typing(KeySize::Small, rp_app::Field::Line);
        // the app's own fields first, then the keyboard
        s.input(Input::Key(Key::Down));
        assert_eq!(seen(), [Event::Key(K::Down)]);
        let e = s.kb.cap_of(b'e').unwrap();
        for _ in 0..40 {
            let Some(Target::Cap(at)) = s.focus else {
                panic!("on the keyboard: {:?}", s.focus)
            };
            if at == e {
                break;
            }
            let (_, to) = s.kb.cap(e).unwrap();
            let (_, r) = s.kb.cap(at).unwrap();
            s.input(Input::Key(if to.y < r.y {
                Key::Up
            } else if to.x < r.x {
                Key::Left
            } else {
                Key::Right
            }));
        }
        assert_eq!(s.focus, Some(Target::Cap(e)));
        assert_eq!(seen(), [], "the arrows are the keyboard's");
        // Enter types; held, the accents come up in its place
        s.input(Input::Key(Key::Enter));
        assert_eq!(seen(), [Char('e')]);
        s.input(Input::Held(Key::Enter));
        s.input(Input::Key(Key::Right));
        s.input(Input::Key(Key::Enter));
        assert_eq!(seen(), [Delete, Char('è')]);
        assert_eq!(s.focus, Some(Target::Cap(e)), "and it goes on from there");
        // put away: the letter stays
        s.input(Input::Key(Key::Enter));
        s.input(Input::Held(Key::Enter));
        s.input(Input::Key(Key::Down));
        assert_eq!(seen(), [Char('e')]);
        assert_eq!(s.kb_hold, None);
        // an Enter that wasn't on a letter holds nothing
        s.input(Input::Held(Key::Enter));
        assert_eq!(s.kb_hold, None);
        // Up past the top: the arrows are the app's again
        for _ in 0..6 {
            s.input(Input::Key(Key::Up));
        }
        assert_ne!(seen(), []);
        assert!(!matches!(s.focus, Some(Target::Cap(_))));
    }

    #[test]
    fn words_take_the_signs_place_or_come_up_over_the_keys() {
        for size in KeySize::ALL {
            let mut s = typing(size, rp_app::Field::Line);
            let has = |s: &Shell, c: Cap| {
                (0..super::keyboard::CAPS).find_map(|i| s.kb.cap(i).filter(|k| k.0 == c))
            };
            assert_eq!(has(&s, Cap::Suggest(0)), None);
            assert_eq!(has(&s, Cap::Char(b'?')).is_some(), size == KeySize::Small);
            WORDS.set([b"Zoe", b"", b"Zoran"]);
            let z = key(&s, b'z');
            tap(&mut s, z);
            let f = drawn(&mut s);
            let shown: Vec<&[u8]> = f
                .cmds()
                .filter_map(|c| match c {
                    Cmd::Text { text, .. } => Some(f.text_of(*text)),
                    _ => None,
                })
                .collect();
            assert!(shown.contains(&&b"Zoe"[..]) && shown.contains(&&b"Zoran"[..]));
            let (_, r) = has(&s, Cap::Suggest(2)).expect("the third word's key");
            assert!(has(&s, Cap::Suggest(1)).is_none(), "no blank place");
            // drawn after the page it may lie over
            let page = f
                .cmds()
                .position(|c| {
                    matches!(
                        c,
                        Cmd::Fill {
                            color: 0xFF12_3456,
                            ..
                        }
                    )
                })
                .unwrap();
            let word = f
                .cmds()
                .position(|c| matches!(c, Cmd::Text { text, .. } if f.text_of(*text) == b"Zoran"))
                .unwrap();
            assert!(size == KeySize::Small || word > page);
            seen();
            tap(&mut s, r);
            assert_eq!(seen(), [Event::Suggestion(2)]);
            // no words over the page: the page's own again
            if size != KeySize::Small {
                WORDS.set([b""; 3]);
                tap(&mut s, z);
                seen();
                tap(&mut s, r);
                assert!(matches!(
                    seen()[..],
                    [Event::PenDown { .. }, Event::PenUp { .. }]
                ));
            }
        }
    }

    #[test]
    fn from_pc_types_into_the_app_that_asked() {
        let mut s = typing(KeySize::Small, rp_app::Field::Line);
        s.pc_clip_typed("né\r\nnext".as_bytes());
        assert_eq!(seen(), [Char('n'), Char('é')]);
        let mut s = typing(KeySize::Small, rp_app::Field::Sentence);
        s.pc_clip_typed(b"a\nb\n");
        assert_eq!(seen(), [Char('a'), Char('\n'), Char('b')]);
    }

    #[test]
    fn the_shells_own_fields_have_the_accents_too() {
        for size in KeySize::ALL {
            let mut s = shell(true);
            let sys = s.system().with(Change::Keys(size)).unwrap();
            s.set_system(sys);
            s.open(Screen::AddPlace);
            drawn(&mut s);
            let u = key(&s, b'u');
            hold(&mut s, u);
            let h = s.kb_hold.unwrap();
            let k = h.say.iter().position(|c| *c == 'ü').unwrap() as u8;
            let (x, y) = mid(h.key(k));
            s.input(Input::PenMove { x, y });
            s.input(Input::PenUp { x, y });
            assert_eq!(&s.typed[..s.typed_n], "ü".as_bytes());
            // and by the D-pad
            s.focus = Some(Target::Cap(s.kb.cap_of(b'o').unwrap()));
            s.input(Input::Key(Key::Enter));
            s.input(Input::Held(Key::Enter));
            s.input(Input::Key(Key::Enter));
            let want = if size == KeySize::Large {
                "ü9"
            } else {
                "üó"
            };
            assert_eq!(&s.typed[..s.typed_n], want.as_bytes());
            // the search asks for it as it is written
            if size == KeySize::Small {
                s.tick(s.now + 60_000);
                let mut asked = false;
                while let Some(q) = s.next_ask().filter(|_| !asked) {
                    asked = q.line() == b"RPNET FIND %C3%BC%C3%B3\n";
                    s.net_answer(false, b"");
                }
                assert!(asked);
            }
            // DEL held takes whole letters
            s.del_once();
            assert_eq!(&s.typed[..s.typed_n], "ü".as_bytes());
            s.del_once();
            assert_eq!(s.typed_n, 0);
        }
    }

    /// Every size, with its choices up, in a frame with room to spare for
    /// the app's own page.
    #[test]
    fn a_keyboard_leaves_a_frame_room_for_its_page() {
        for size in KeySize::ALL {
            for field in [
                rp_app::Field::Line,
                rp_app::Field::Email,
                rp_app::Field::Phone,
            ] {
                let mut s = typing(size, field);
                WORDS.set([b"Zoe", b"Zora", b"Zoran"]);
                let r = s.kb.cap(s.kb.home()).unwrap().1;
                tap(&mut s, r);
                let i = (0..super::keyboard::CAPS).find(|&i| s.kb.hold(i, None).is_some());
                let r = s.kb.cap(i.unwrap()).unwrap().1;
                hold(&mut s, r);
                let n = drawn(&mut s).cmds().count();
                assert!(n <= 176, "{size:?} {field:?}: {n} commands");
            }
        }
    }

    /// The busiest page there is with a keyboard, a new person's form: the
    /// whole of it drawn in every size, words and a held letter's choices
    /// up, 40 commands to spare (the first drawing ran out of the frame's 256
    /// and lost the choices).
    #[test]
    fn a_new_persons_form_is_drawn_whole_in_every_size() {
        for size in KeySize::ALL {
            let mut s = crate::tests::contacts_shell();
            let sys = s.system().with(Change::Keys(size)).unwrap();
            s.set_system(sys);
            // Bluetooth linked, as a real one is (its rune was 47
            // commands: the choices were cut off with it on)
            s.set_radios(rp_app::radio::Now {
                bt: rp_app::radio::BtNow::Connected {
                    name: [b'K'; 32],
                    len: 3,
                },
                wifi: rp_app::radio::WifiNow::Off,
            });
            tap(&mut s, crate::SOFT_RIGHT);
            drawn(&mut s);
            assert_eq!(s.kb.size, size);
            // field after field, the form scrolled under each
            let mut most = 0;
            for _ in 0..24 {
                let k = s.kb.cap_of(b'e').or(s.kb.cap_of(b'E'));
                if let Some(i) = k.filter(|_| s.prog_field.is_some()) {
                    let r = s.kb.cap(i).unwrap().1;
                    hold(&mut s, r);
                    s.kb.words = 0b111;
                    let f = drawn(&mut s);
                    let n = f.cmds().count();
                    assert!(!f.overflowed(), "{size:?}: {n}");
                    most = most.max(n);
                    let (x, y) = mid(r);
                    s.input(Input::PenUp { x, y });
                }
                s.input(Input::Key(Key::Down));
                s.focus = None;
                drawn(&mut s);
            }
            assert!(most > 0 && most <= 216, "{size:?}: {most}");
        }
    }
}
