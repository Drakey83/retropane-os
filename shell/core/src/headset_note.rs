//! The headset isn't taking the music (R856): said in the reminder banner's card, the
//! pick A (2026-11-23), with PLAY ON SPEAKER beside KEEP TRYING. When it is said is the
//! player's (`rp_player::untaken`); the speaker is the volume sheet's own road
//! ([`super::volume::VolAct::Speaker`]), so its PLAYING ON shows the choice and gives the
//! headset back.

use rp_app::radio::{Kind, Note};
use rp_draw::{Cmd, Frame, Rect};
use rp_weather::Line;

use super::recorder::{CARD, banner_key};
use super::{Action, DIM, FOCUS, Input, Key, Shell, TEXT, panel};

/// The headset's name as kept for the card.
const NAME: usize = 32;

/// The card's state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HeadsetNote {
    /// Up, with the headset's name (none: "Your headset").
    name: Option<([u8; NAME], u8)>,
    /// The pen went down on the card, on this key if any.
    press: Option<Option<u8>>,
    /// The D-pad's key.
    focus: u8,
}

impl HeadsetNote {
    /// Down.
    pub(crate) const fn new() -> Self {
        Self {
            name: None,
            press: None,
            focus: 0,
        }
    }
}

impl Shell {
    /// The connected headset takes no sound (`true`), or takes it again, or
    /// nothing is to be played (`false`).
    pub fn headset_silent(&mut self, silent: bool) {
        if silent == self.headset_note_up() {
            return;
        }
        // (a pen still down on it as it goes keeps its lift from what is
        // under it)
        self.hs_note = HeadsetNote {
            press: self.hs_note.press.map(|_| None),
            ..HeadsetNote::new()
        };
        if silent {
            // its name, as the radio told it
            let found = self.devices.iter().flatten().find_map(|d| match *d {
                Note::Found {
                    kind: Kind::Headset,
                    connected: true,
                    name,
                    len,
                    ..
                } => Some((name, len)),
                _ => None,
            });
            self.hs_note.name = Some(found.unwrap_or(([0; NAME], 0)));
        }
        self.dirty(CARD);
    }

    /// The card is up.
    pub(crate) const fn headset_note_up(&self) -> bool {
        self.hs_note.name.is_some()
    }

    fn headset_note_key(&mut self, k: u8) -> Action {
        self.hs_note = HeadsetNote::new();
        if k == 0 {
            self.ask_speaker();
        }
        self.dirty(CARD);
        Action::Redraw
    }

    /// The card's touches and keys, before what lies under it. `None`:
    /// not the card's.
    pub(crate) fn headset_note_input(&mut self, e: Input) -> Option<Action> {
        // (a lift after the card went down by itself is still the card's)
        if !self.headset_note_up() && self.hs_note.press.is_none() {
            return None;
        }
        let key = |x, y| (0..2).find(|&i| banner_key(i).contains_point(x, y));
        match e {
            Input::PenDown { x, y } if CARD.contains_point(x, y) => {
                self.hs_note.press = Some(key(x, y));
                self.dirty(CARD);
                Some(Action::Redraw)
            }
            Input::PenMove { .. } if self.hs_note.press.is_some() => Some(Action::Nothing),
            Input::PenUp { x, y } if self.hs_note.press.is_some() => {
                self.dirty(CARD);
                match (self.hs_note.press.take().flatten(), key(x, y)) {
                    (Some(a), Some(b)) if a == b => Some(self.headset_note_key(a)),
                    _ => Some(Action::Redraw),
                }
            }
            Input::Key(k @ (Key::Left | Key::Right)) => {
                self.hs_note.focus = u8::from(k == Key::Right);
                self.dirty(CARD);
                Some(Action::Redraw)
            }
            Input::Key(Key::Enter) => Some(self.headset_note_key(self.hs_note.focus)),
            _ => None,
        }
    }

    /// The card over whatever screen is up.
    pub(crate) fn headset_note_scene(&self, f: &mut Frame) {
        let Some((name, len)) = self.hs_note.name else {
            return;
        };
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        panel::draw_sheet(f, CARD, self.glass, self.light());
        let x = CARD.x + 16;
        let who = &name[..usize::from(len).min(NAME)];
        let mut head = Line::new();
        if who.is_empty() {
            head = head.push(b"YOUR HEADSET");
        }
        for c in who {
            head = head.push(&[c.to_ascii_uppercase()]);
        }
        f.text(x, CARD.y + 22, label, FOCUS, head.as_bytes());
        f.text(
            x,
            CARD.y + 48,
            ui,
            TEXT,
            b"Connected, but not taking the music",
        );
        f.text(x, CARD.y + 70, label, DIM, b"Still trying");
        let look = self.program_look();
        let down = self.hs_note.press.flatten();
        for (i, word) in [&b"PLAY ON SPEAKER"[..], b"KEEP TRYING"]
            .into_iter()
            .enumerate()
        {
            let r: Rect = banner_key(i as u8);
            f.push(Cmd::Panel {
                r,
                art: match (i, down == Some(i as u8)) {
                    (0, _) => look.on,
                    (_, true) => look.key_down,
                    _ => look.key,
                },
                cut: 0,
                left: 0,
            });
            if usize::from(self.hs_note.focus) == i {
                f.push(Cmd::Outline { r, color: FOCUS });
            }
            let w = label.width(word);
            f.text(r.x + (r.w - w) / 2, r.y + r.h / 2 + 5, label, TEXT, word);
        }
    }
}
