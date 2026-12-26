//! The open program's sentence capitals ([`rp_app::Program::caps`]) given
//! to the keyboard.

use super::{Shell, keyboard};
use rp_app::Program as _;

impl Shell {
    /// The keyboard's shift as the open program says its caret wants it
    /// (a sentence's start), while it types a sentence.
    pub(crate) fn program_caps(&mut self) {
        if self.prog_field != Some(rp_app::Field::Sentence) {
            return;
        }
        let caps = self.program.borrow().as_ref().and_then(|p| p.caps());
        if let Some(c) = caps
            && self.kb.shift != c
            // (on the symbols it is their other page)
            && !self.kb.symbols
        {
            self.kb.shift = c;
            self.dirty(keyboard::PANEL);
        }
    }
}
