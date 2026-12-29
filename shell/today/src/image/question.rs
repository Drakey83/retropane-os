//! "Half-Life has stopped answering" (R482): the question's keys, by D-pad
//! and by stylus, while a game holds the machine
//! ([`rp_graphics::question`] draws it). The shell's RAM is frozen here, so
//! nothing below reaches it: registers, the image's own statics and the
//! shell's stack.

use rp_drv_pxa_keypad::{Button, Pressed};
use rp_graphics::question::{Memory, Question, key_at};
use rp_hal_pxa27x::Mmio;
use rp_hal_x51v::devices::{MbxCopies, question_mbx};
use rp_kernel_os::ShellShared;
use rp_touch_cal::Calibration;

use super::{H, W, pen};

struct Chip(MbxCopies);

impl Memory for Chip {
    fn word(&self, at: usize) -> u32 {
        let mut b = [0; 4];
        self.0.read(at, &mut b);
        u32::from_le_bytes(b)
    }
    fn put(&mut self, at: usize, v: u32) {
        self.0.write(at, v);
    }
}

/// The 2700G's handle for it, taken at the first game and kept.
static CHIP: ShellShared<(Mmio, Chip)> = ShellShared::new();

/// The question while a game runs.
pub(super) struct Asking {
    up: Option<Question>,
    /// What was held at the last look, and the key the stylus went down on
    /// (`None`: it is up; `Some(None)`: on neither, or down since before).
    held: Pressed,
    pen: Option<Option<bool>>,
}

/// The game is played with the screen's right side down: its down is the
/// D-pad's right.
const DOWN: Button = Button::Right;
const UP: Button = Button::Left;

impl Asking {
    pub(super) fn new() -> Self {
        if let Some((regs, mem)) = question_mbx() {
            // (handed out once: nothing is there before it)
            let _ = CHIP.put((regs, Chip(mem)));
        }
        Self {
            up: None,
            held: Pressed::NONE,
            pen: None,
        }
    }

    /// Shown (`Some`: whether the last save is known to be whole) or taken
    /// away; whether it is on the screen.
    pub(super) fn show(&mut self, name: &str, safe: Option<bool>) -> bool {
        CHIP.with(|(regs, mem)| match safe {
            Some(safe) => self.up = Question::ask(regs, mem, name, safe),
            None => {
                if let Some(q) = self.up.take() {
                    q.put_away(regs);
                }
            }
        });
        // (what is held as it comes up answers nothing)
        self.held = pen::held_now();
        self.pen = pen::line_down().then_some(None);
        self.up.is_some()
    }

    /// A look at the keys and the stylus: wait (true), close (false).
    pub(super) fn answer(&mut self, cal: &Calibration) -> Option<bool> {
        let q = self.up.as_mut()?;
        let now = pen::held_now();
        let was = core::mem::replace(&mut self.held, now);
        let pressed = |b| now.contains(b) && !was.contains(b);
        if pressed(Button::Enter) {
            return Some(q.waits());
        }
        let mut light = match (pressed(UP), pressed(DOWN)) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        };
        // The stylus: down on a key lights it, up again answers with it.
        if pen::line_down() {
            if self.pen.is_none()
                && let Some((raw, _)) = pen::sample()
            {
                let (x, y) = cal.to_screen(raw.x, raw.y, (W as u16, H as u16));
                self.pen = Some(key_at(x, y));
                light = key_at(x, y).or(light);
            }
        } else if let Some(Some(key)) = self.pen.take() {
            return Some(key);
        }
        if let Some(wait) = light {
            CHIP.with(|(_, mem)| q.light(mem, wait));
        }
        None
    }
}
