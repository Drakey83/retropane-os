//! Keyboards and mice to the OS's input (ADR-0033 P5, option A; R1): the
//! states [`crate::read`] gives, for USB and Bluetooth alike, turned into
//! actions: arrows and Enter as the D-pad, Esc as back, the Windows key
//! for Start, Alt+Tab, Ctrl+C/X/V/Z for the focused program, the media
//! keys for the audio service, typing in the US layout with Shift and
//! Caps Lock (its light sent back), key repeat, and the mouse's motion.
//!
//! Rule 0. Windows Mobile maps a Bluetooth keyboard's keys to its virtual
//! keys and nothing more: no Start key, no program switching, no media
//! keys, Caps Lock's light left dark. Ours follows P5's two tiers (the
//! shell takes the global shortcuts whatever has focus; the contextual
//! ones go to the program) and works from whole states, not key events,
//! so a report lost or repeated can't leave a key stuck down: each
//! report's held set is compared with the last.

use crate::State;

/// Key repeat: the wait before the first repeat, ms.
pub const REPEAT_DELAY: u32 = 500;
/// Key repeat: the time between repeats, ms (30 a second).
pub const REPEAT_EVERY: u32 = 33;

/// A media key (the consumer page).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Media {
    /// Play or pause.
    PlayPause,
    /// Next track.
    Next,
    /// Previous track.
    Previous,
    /// Stop.
    Stop,
    /// Volume up.
    VolumeUp,
    /// Volume down.
    VolumeDown,
    /// Mute.
    Mute,
}

/// What a key or the mouse asks of the OS.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// The D-pad's up.
    Up,
    /// The D-pad's down.
    Down,
    /// The D-pad's left.
    Left,
    /// The D-pad's right.
    Right,
    /// Enter: the D-pad's centre, or Done in a text field (the shell's
    /// call, by focus).
    Enter,
    /// Esc: back or cancel (global).
    Back,
    /// The Windows key alone: Start (global).
    Start,
    /// Alt+Tab: the next program (global).
    SwitchApps,
    /// A letter typed.
    Char(char),
    /// Backspace.
    Delete,
    /// Tab: the next field.
    Tab,
    /// Ctrl+C (contextual).
    Copy,
    /// Ctrl+X.
    Cut,
    /// Ctrl+V.
    Paste,
    /// Ctrl+Z.
    Undo,
    /// A media key (global, to the audio service).
    Media(Media),
    /// The mouse: motion and wheel since the last, and the buttons held.
    Pointer {
        /// Across.
        dx: i32,
        /// Down.
        dy: i32,
        /// The wheel.
        wheel: i32,
        /// Buttons held (bit 0 the first).
        buttons: u32,
    },
}

/// Keyboard usages used here (the HID usage tables' keyboard page).
mod u {
    pub const A: u8 = 0x04;
    pub const Z: u8 = 0x1D;
    pub const ONE: u8 = 0x1E;
    pub const ZERO: u8 = 0x27;
    pub const ENTER: u8 = 0x28;
    pub const ESC: u8 = 0x29;
    pub const BACKSPACE: u8 = 0x2A;
    pub const TAB: u8 = 0x2B;
    pub const SPACE: u8 = 0x2C;
    pub const SLASH: u8 = 0x38;
    pub const CAPS: u8 = 0x39;
    pub const RIGHT: u8 = 0x4F;
    pub const LEFT: u8 = 0x50;
    pub const DOWN: u8 = 0x51;
    pub const UP: u8 = 0x52;
    pub const KP_ENTER: u8 = 0x58;
    pub const LCTRL: u8 = 0xE0;
    pub const LSHIFT: u8 = 0xE1;
    pub const LALT: u8 = 0xE2;
    pub const LGUI: u8 = 0xE3;
    pub const RCTRL: u8 = 0xE4;
    pub const RSHIFT: u8 = 0xE5;
    pub const RALT: u8 = 0xE6;
    pub const RGUI: u8 = 0xE7;
}

/// The US layout's punctuation, usages 0x2D-0x38: plain, then shifted
/// (0x32, the non-US key, as backslash).
const PUNCT: [(u8, u8); 12] = [
    (b'-', b'_'),
    (b'=', b'+'),
    (b'[', b'{'),
    (b']', b'}'),
    (b'\\', b'|'),
    (b'\\', b'|'),
    (b';', b':'),
    (b'\'', b'"'),
    (b'`', b'~'),
    (b',', b'<'),
    (b'.', b'>'),
    (b'/', b'?'),
];
const SHIFTED_DIGITS: &[u8; 10] = b"!@#$%^&*()";

/// Keys a [`KeyMap`] names: usages 0x04-0x38, then 0x64 (the key beside the
/// left Shift that US keyboards lack).
pub const MAP_KEYS: usize = 54;

/// A national layout: what each key types plain, with Shift and with AltGr
/// (UTF-16 units, 0 for nothing). Without one, the US layout above.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyMap {
    /// Plain, Shift, AltGr.
    pub levels: [[u16; MAP_KEYS]; 3],
}

impl KeyMap {
    /// The US layout, for a national one to say only what differs.
    pub const US: Self = {
        let mut levels = [[0; MAP_KEYS]; 3];
        let mut i = 0;
        while i < 26 {
            levels[0][i] = b'a' as u16 + i as u16;
            levels[1][i] = b'A' as u16 + i as u16;
            i += 1;
        }
        i = 0;
        while i < 10 {
            levels[0][26 + i] = b'0' as u16 + (i as u16 + 1) % 10;
            levels[1][26 + i] = SHIFTED_DIGITS[i] as u16;
            i += 1;
        }
        i = 0;
        while i < PUNCT.len() {
            levels[0][0x2D - 4 + i] = PUNCT[i].0 as u16;
            levels[1][0x2D - 4 + i] = PUNCT[i].1 as u16;
            i += 1;
        }
        Self { levels }
    };

    /// Usage `u`'s place in a level.
    #[must_use]
    pub const fn slot(u: u8) -> Option<usize> {
        match u {
            0x04..=0x38 => Some((u - 0x04) as usize),
            0x64 => Some(MAP_KEYS - 1),
            _ => None,
        }
    }

    /// The character for usage `u`. Caps Lock turns only letters (a pair
    /// whose Shift is its own capital), as Windows' layouts do.
    fn typed(&self, u: u8, shift: bool, caps: bool, altgr: bool) -> Option<char> {
        let i = Self::slot(u)?;
        let (plain, upper) = (self.levels[0][i], self.levels[1][i]);
        let letter =
            matches!(plain, 0x61..=0x7A | 0xE0..=0xF6 | 0xF8..=0xFE) && plain - 0x20 == upper;
        let c = if altgr {
            self.levels[2][i]
        } else if shift != (caps && letter) {
            upper
        } else {
            plain
        };
        char::from_u32(c.into()).filter(|c| *c >= ' ')
    }
}

/// One of [`DEAD`]: the key's mark, the accent alone, the letters it makes.
type Dead = (char, char, &'static [(u8, char)]);

/// The accents a layout's key holds for the next letter (`lists/keys.txt`
/// writes them so), what each types alone, and the small letters it goes on
/// with what they become.
///
/// Rule 0: Windows' layouts hold a table of every pair, capitals and the
/// space among them (25 a French keyboard); the capitals follow from the
/// small ones, so these are 23 for every layout.
const DEAD: [Dead; 5] = [
    (
        '\u{2C6}',
        '^',
        &[
            (b'a', 'â'),
            (b'e', 'ê'),
            (b'i', 'î'),
            (b'o', 'ô'),
            (b'u', 'û'),
        ],
    ),
    (
        '\u{2CB}',
        '`',
        &[
            (b'a', 'à'),
            (b'e', 'è'),
            (b'i', 'ì'),
            (b'o', 'ò'),
            (b'u', 'ù'),
        ],
    ),
    (
        '´',
        '´',
        &[
            (b'a', 'á'),
            (b'e', 'é'),
            (b'i', 'í'),
            (b'o', 'ó'),
            (b'u', 'ú'),
            (b'y', 'ý'),
        ],
    ),
    (
        '¨',
        '¨',
        &[
            (b'a', 'ä'),
            (b'e', 'ë'),
            (b'i', 'ï'),
            (b'o', 'ö'),
            (b'u', 'ü'),
            (b'y', 'ÿ'),
        ],
    ),
    ('\u{2DC}', '~', &[(b'a', 'ã'), (b'n', 'ñ'), (b'o', 'õ')]),
];

/// `c` as an accent that waits for its letter: its row of [`DEAD`].
fn dead(c: char) -> Option<usize> {
    DEAD.iter().position(|d| d.0 == c)
}

/// Accent `d` ([`DEAD`]) on `c`, if there is such a letter.
fn accented(d: usize, c: char) -> Option<char> {
    let small = c.to_ascii_lowercase();
    let on = |p: &&(u8, char)| char::from(p.0) == small;
    let to = DEAD[d].2.iter().find(on)?.1;
    Some(match to {
        _ if small == c => to,
        'ÿ' => 'Ÿ',
        _ => char::from_u32(to as u32 - 0x20)?,
    })
}

/// The keyboard's lights output report byte: Num Lock (bit 0), Caps Lock
/// (bit 1).
pub const LED_CAPS: u8 = 0x02;

/// One keyboard (or mouse): the last state and what repeats.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keys {
    last: State,
    caps: bool,
    /// The Windows key went down with nothing else pressed since.
    gui_alone: bool,
    /// The key that repeats, its action, and when it next fires.
    repeat: Option<(u8, Action, u32)>,
    /// The accent waiting for its letter ([`DEAD`]).
    dead: Option<u8>,
}

impl Keys {
    /// Nothing held.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// What was held at the last report, for [`crate::read_held`].
    #[must_use]
    pub const fn last(&self) -> &State {
        &self.last
    }

    /// A controller's report held here too: its own actions come from its
    /// map, not from [`Self::report`].
    pub const fn hold(&mut self, now: &State) {
        self.last = *now;
    }

    /// The lights to send the keyboard now (its output report).
    #[must_use]
    pub fn leds(&self) -> u8 {
        if self.caps { LED_CAPS } else { 0 }
    }

    fn held(s: &State, a: u8, b: u8) -> bool {
        s.key(a) || s.key(b)
    }

    /// A new state from the device at `ms`: the actions, in order; returns
    /// whether the lights changed (send [`Self::leds`]).
    pub fn report(&mut self, now: &State, ms: u32, out: &mut dyn FnMut(Action)) -> bool {
        self.report_in(None, now, ms, out)
    }

    /// [`Self::report`] in a national layout: its letters, its AltGr (the
    /// right Alt), and Ctrl's shortcuts by the letter on the key (Undo is
    /// Ctrl and the key that types Z, wherever that is).
    pub fn report_in(
        &mut self,
        map: Option<&KeyMap>,
        now: &State,
        ms: u32,
        out: &mut dyn FnMut(Action),
    ) -> bool {
        let before = self.last;
        let mut leds = false;
        let shift = Self::held(now, u::LSHIFT, u::RSHIFT);
        let ctrl = Self::held(now, u::LCTRL, u::RCTRL);
        let altgr = map.is_some() && now.key(u::RALT);
        let alt = now.key(u::LALT) || (now.key(u::RALT) && !altgr);
        let gui_now = Self::held(now, u::LGUI, u::RGUI);
        let gui_before = Self::held(&before, u::LGUI, u::RGUI);
        for (usage, pressed) in crate::changes(&before, now) {
            if !pressed {
                if self.repeat.is_some_and(|r| r.0 == usage) {
                    self.repeat = None;
                }
                continue;
            }
            if matches!(usage, u::LGUI | u::RGUI) {
                self.gui_alone = true;
                continue;
            }
            if (u::LCTRL..=u::RGUI).contains(&usage) {
                continue;
            }
            self.gui_alone = false;
            if usage == u::CAPS {
                self.caps = !self.caps;
                leds = true;
                continue;
            }
            let action = if alt && usage == u::TAB {
                Some(Action::SwitchApps)
            } else if ctrl {
                // the US key that types the same letter
                let letter = map
                    .and_then(|m| m.typed(usage, false, false, false))
                    .filter(char::is_ascii_lowercase)
                    .map_or(usage, |c| c as u8 - b'a' + u::A);
                match letter {
                    0x06 => Some(Action::Copy),
                    0x1B => Some(Action::Cut),
                    0x19 => Some(Action::Paste),
                    0x1D => Some(Action::Undo),
                    _ => None,
                }
            } else if gui_now || alt {
                // Other Windows- and Alt-chords: nothing yet.
                None
            } else {
                match map {
                    Some(m) if usage != u::SPACE && KeyMap::slot(usage).is_some() => m
                        .typed(usage, shift, self.caps, altgr)
                        .map(Action::Char)
                        .or_else(|| self.control_key(usage)),
                    _ => self.plain(usage, shift),
                }
            };
            // an accent waits; the next letter takes it, or types it first
            // (a space: it alone), and Backspace takes it back
            let action = match (self.dead.take().map(usize::from), action) {
                (Some(_), Some(Action::Delete)) => None,
                (Some(d), Some(Action::Char(c))) => {
                    let alone = DEAD[d].1;
                    Some(Action::Char(if c == ' ' {
                        alone
                    } else if let Some(c) = accented(d, c) {
                        c
                    } else {
                        out(Action::Char(alone));
                        dead(c).map_or(c, |d| DEAD[d].1)
                    }))
                }
                (None, Some(Action::Char(c))) if dead(c).is_some() => {
                    self.dead = dead(c).map(|d| d as u8);
                    None
                }
                (_, a) => a,
            };
            if let Some(a) = action {
                out(a);
                if !matches!(
                    a,
                    Action::Back
                        | Action::SwitchApps
                        | Action::Copy
                        | Action::Cut
                        | Action::Paste
                        | Action::Undo
                ) {
                    self.repeat = Some((usage, a, ms.wrapping_add(REPEAT_DELAY)));
                }
            }
        }
        if gui_before && !gui_now && self.gui_alone {
            out(Action::Start);
        }
        if !gui_now {
            self.gui_alone = false;
        }
        if now.media != 0 && now.media != before.media {
            let m = match now.media {
                0xCD => Some(Media::PlayPause),
                0xB5 => Some(Media::Next),
                0xB6 => Some(Media::Previous),
                0xB7 => Some(Media::Stop),
                0xE9 => Some(Media::VolumeUp),
                0xEA => Some(Media::VolumeDown),
                0xE2 => Some(Media::Mute),
                _ => None,
            };
            if let Some(m) = m {
                out(Action::Media(m));
            }
        }
        if now.dx != 0 || now.dy != 0 || now.wheel != 0 || now.buttons != before.buttons {
            out(Action::Pointer {
                dx: now.dx,
                dy: now.dy,
                wheel: now.wheel,
                buttons: now.buttons,
            });
        }
        self.last = *now;
        leds
    }

    /// Time passing (`ms`): a held key's repeats.
    pub fn tick(&mut self, ms: u32, out: &mut dyn FnMut(Action)) {
        if let Some((usage, a, next)) = self.repeat {
            if !self.last.key(usage) {
                self.repeat = None;
            } else if ms.wrapping_sub(next) < u32::MAX / 2 {
                out(a);
                self.repeat = Some((usage, a, next.wrapping_add(REPEAT_EVERY)));
            }
        }
    }

    /// Enter, Esc, Backspace and Tab: the same in every layout, among the
    /// usages a [`KeyMap`] spans.
    fn control_key(&self, usage: u8) -> Option<Action> {
        matches!(usage, u::ENTER | u::ESC | u::BACKSPACE | u::TAB)
            .then(|| self.plain(usage, false))
            .flatten()
    }

    /// A key with no Ctrl, Alt or Windows key held.
    fn plain(&self, usage: u8, shift: bool) -> Option<Action> {
        Some(match usage {
            u::UP => Action::Up,
            u::DOWN => Action::Down,
            u::LEFT => Action::Left,
            u::RIGHT => Action::Right,
            u::ENTER | u::KP_ENTER => Action::Enter,
            u::ESC => Action::Back,
            u::BACKSPACE => Action::Delete,
            u::TAB => Action::Tab,
            u::SPACE => Action::Char(' '),
            u::A..=u::Z => {
                let upper = shift != self.caps;
                let c = b'a' + (usage - u::A);
                Action::Char(char::from(if upper { c.to_ascii_uppercase() } else { c }))
            }
            u::ONE..=u::ZERO => {
                let i = usize::from(usage - u::ONE);
                let plain = if usage == u::ZERO {
                    b'0'
                } else {
                    b'1' + i as u8
                };
                Action::Char(char::from(if shift { SHIFTED_DIGITS[i] } else { plain }))
            }
            0x2D..=u::SLASH => {
                let (p, s) = PUNCT[usize::from(usage - 0x2D)];
                Action::Char(char::from(if shift { s } else { p }))
            }
            _ => return None,
        })
    }
}
