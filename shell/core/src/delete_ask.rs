//! The question before files are deleted (ADR-0045 rule 15): drawn by the
//! shell and answered to the shell. File Explorer asks for it and is told
//! yes or no; what it says was counted by the OS, so a program gone wrong
//! can show what it likes and still delete nothing the owner didn't read
//! here.
//!
//! **Rule 0:** Windows Mobile's question was the program's own box: any
//! program could draw another over it, or leave it out. Phones put theirs
//! in the system for the same reason, and only for what isn't the app's
//! own. Ours is the saved recording's card (its glass, its two keys), takes
//! no press in its first half second, so a tap meant for the page under it
//! answers nothing, and has the D-pad on the key that keeps.

use rp_draw::{Cmd, Frame, Rect};

use super::recorder::{BANNER_GRACE_MS, RED};
use super::{Action, DIM, FOCUS, H, Input, Key, Shell, TEXT, W};

/// What is to go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Doomed {
    /// The first thing's name.
    pub name: rp_app::Text<64>,
    /// How many things were picked, files and folders in all, and their
    /// bytes.
    pub items: u32,
    #[allow(missing_docs)]
    pub files: u32,
    #[allow(missing_docs)]
    pub folders: u32,
    #[allow(missing_docs)]
    pub bytes: u64,
}

/// The question, and its answer till it is taken.
#[derive(Clone, Copy, Default)]
pub(crate) struct DeleteAsk {
    up: Option<Doomed>,
    /// When it was first there with a clock told: no press counts before.
    since: Option<u32>,
    /// DELETE has the D-pad.
    on_delete: bool,
    /// The pen went down on: a key (0 DELETE, 1 KEEP), or no key.
    press: Option<Option<u8>>,
    said: Option<bool>,
}

/// Its card, in the page's middle.
pub const CARD: Rect = Rect::new(8, (H - 176) / 2, W - 16, 176);

/// Its key `i` (0 DELETE, 1 KEEP).
#[must_use]
pub const fn key(i: u8) -> Rect {
    let w = (W - 48) / 2;
    Rect::new(16 + i as u16 * (w + 16), CARD.y + CARD.h - 8 - 40, w, 40)
}

fn count(t: &mut rp_app::Text<64>, n: u32, one: &[u8]) {
    rp_app::words::number(t, u64::from(n));
    t.push(b" ");
    t.push(one);
    if n != 1 {
        t.push(b"s");
    }
}

/// "14 files, 1 folder, 6.9 MB".
fn what(d: &Doomed) -> rp_app::Text<64> {
    let mut t = rp_app::Text::EMPTY;
    if d.files > 0 || d.folders == 0 {
        count(&mut t, d.files, b"file");
    }
    if d.folders > 0 {
        if d.files > 0 {
            t.push(b", ");
        }
        count(&mut t, d.folders, b"folder");
    }
    t.push(b", ");
    t.push(rp_app::words::size(d.bytes).get());
    t
}

impl Shell {
    /// Whether what `d` tells of may be deleted is asked of the owner, over
    /// File Explorer: the answer by [`Self::delete_said`].
    pub fn ask_delete(&mut self, d: Doomed) {
        self.del = DeleteAsk {
            up: Some(d),
            ..DeleteAsk::default()
        };
        self.dirty(CARD);
    }

    /// The clock, told each tick.
    pub(crate) fn delete_tick(&mut self, now: u32) {
        if self.del.up.is_some() && self.del.since.is_none() {
            self.del.since = Some(now);
        }
    }

    /// The owner's answer, taken; `None`: none yet.
    pub fn delete_said(&mut self) -> Option<bool> {
        self.del.said.take()
    }

    /// The question taken down with no answer (its change was dropped).
    pub fn delete_dropped(&mut self) {
        if self.del.up.is_some() {
            self.dirty(CARD);
        }
        self.del = DeleteAsk::default();
    }

    /// Whether the question is up: over the app that asked, and nothing
    /// else.
    #[must_use]
    pub fn delete_up(&self) -> bool {
        // (the Installer asks to take a program off the card)
        let of = [rp_app::system::FILES, rp_app::system::INSTALLER].map(Some);
        self.del.up.is_some() && of.contains(&self.open_app())
    }

    /// The question's touches and keys: all of them while it is up. `None`:
    /// not up, or a key that leaves the app (which keeps the files).
    pub(crate) fn delete_input(&mut self, e: Input) -> Option<Action> {
        if !self.delete_up() {
            return None;
        }
        let pressed = matches!(
            e,
            Input::PenDown { .. } | Input::PenMove { .. } | Input::PenUp { .. } | Input::Key(_)
        );
        if !pressed {
            return None;
        }
        let read = |t| self.now.wrapping_sub(t) >= BANNER_GRACE_MS;
        if !self.del.since.is_some_and(read) {
            self.del.press = None;
            return Some(Action::Nothing);
        }
        let at = |x, y| (0..2).find(|&i| key(i).contains_point(x, y));
        let answer = |s: &mut Self, yes: bool| {
            s.del = DeleteAsk {
                said: Some(yes),
                ..DeleteAsk::default()
            };
            s.dirty(CARD);
            Some(Action::Redraw)
        };
        match e {
            Input::PenDown { x, y } => {
                self.del.press = Some(at(x, y));
                Some(Action::Nothing)
            }
            Input::PenUp { x, y } => match (self.del.press.take(), at(x, y)) {
                (Some(Some(a)), Some(b)) if a == b => answer(self, a == 0),
                _ => Some(Action::Nothing),
            },
            Input::Key(Key::Left | Key::Right) => {
                self.del.on_delete = e == Input::Key(Key::Left);
                self.dirty(CARD);
                Some(Action::Redraw)
            }
            Input::Key(Key::Enter) => answer(self, self.del.on_delete),
            // (a button that opens something else: the files stay)
            Input::Key(Key::Up | Key::Down) | Input::PenMove { .. } => Some(Action::Nothing),
            _ => {
                let _ = answer(self, false);
                None
            }
        }
    }

    /// The question drawn.
    pub(crate) fn delete_scene(&self, f: &mut Frame) {
        let Some(d) = self.del.up.filter(|_| self.delete_up()) else {
            return;
        };
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        super::panel::draw_sheet(f, CARD, self.glass, self.light());
        f.push(Cmd::Fill {
            r: Rect::new(CARD.x + 12, CARD.y + 12, 5, 104),
            color: RED,
        });
        let x = CARD.x + 28;
        let room = CARD.w - 44;
        f.text(x, CARD.y + 26, label, FOCUS, b"DELETE FOR GOOD?");
        let mut more: rp_app::Text<64> = rp_app::Text::EMPTY;
        if d.items > 1 {
            more.push(b" and ");
            rp_app::words::number(&mut more, u64::from(d.items - 1));
            more.push(b" more");
        }
        let left = room.saturating_sub(ui.width(more.get()));
        let mut name = d.name;
        let n = rp_app::words::fit(ui, name.get(), left);
        if n < name.get().len() {
            let n = rp_app::words::fit(ui, name.get(), left.saturating_sub(ui.width(b"...")));
            name = rp_app::Text::of(&d.name.get()[..n]);
            name.push(b"...");
        }
        f.text(x, CARD.y + 56, ui, TEXT, name.get());
        f.text(x + ui.width(name.get()), CARD.y + 56, ui, TEXT, more.get());
        f.text(x, CARD.y + 82, ui, TEXT, what(&d).get());
        f.text(
            x,
            CARD.y + 108,
            label,
            DIM,
            b"THERE IS NO WAY TO GET THEM BACK",
        );
        let look = self.program_look();
        for (i, word) in [&b"DELETE"[..], b"KEEP"].into_iter().enumerate() {
            let r = key(i as u8);
            f.push(Cmd::Panel {
                r,
                art: if i == 1 { look.on } else { look.key },
                cut: 0,
                left: 0,
            });
            if self.del.on_delete == (i == 0) {
                f.push(Cmd::Outline { r, color: FOCUS });
            }
            let w = label.width(word);
            f.text(r.x + (r.w - w) / 2, r.y + r.h / 2 + 5, label, TEXT, word);
        }
    }
}
