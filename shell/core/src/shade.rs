//! Look sheet item 10's mock-ups (host builds only, nothing in a device
//! image): the notification shade with the one-tap Light/Dark toggle the
//! owner said yes to on 2026-12-01 (item 8's first question, R442 L4).
//!
//! The shade (W9, interaction.md §5; Classic's C10: opened by a tap on the
//! status bar) was never drawn, so how it looks is the owner's: two ways,
//! drawn by the shell's own code in its glass, holding only what is built
//! (the date and time, the look, the reminders waiting). The toggle itself
//! behaves the same in both: a tap gives the other look at once, as a
//! fixed Light or Dark (Auto off), with the 250 ms cross-fade; Auto comes
//! back from Weather settings, or from the toggle's own line in B.
//!
//! - **A, a two-way switch:** Light | Dark, the look on lit; a line under
//!   it says what Auto is doing. Both choices always in view, as Settings'
//!   Appearance switch (one look learned twice).
//! - **B, one key:** a square gel key, lit blue while dark is on (Android's
//!   and iOS's quick tiles), its words beside it: the look now and Auto's
//!   next change. Smaller, room for more keys in the row later.

use rp_draw::{Cmd, Frame, Rect};
use rp_weather::Line;

use super::{DIM, FOCUS, LOOK_SHADE_A, LOOK_SHADE_B, ON_TEXT, Shell, TEXT, W, panel};

/// The shade's sheet: from under the title bar down, the screen's width.
const SHEET: Rect = Rect::new(0, 36, W, 348);

impl Shell {
    /// The shade drawn over the screen (preview options
    /// [`LOOK_SHADE_A`] or [`LOOK_SHADE_B`]).
    pub(crate) fn shade_preview(&self, f: &mut Frame) {
        let opts = self.look_options();
        if opts & (LOOK_SHADE_A | LOOK_SHADE_B) == 0 {
            return;
        }
        let (ui, label, big) = (self.fonts.ui, self.fonts.label, self.fonts.big);
        let light = self.light();
        let s = SHEET;
        // Solid under the glass (it reads over any screen), as the banner.
        f.push(Cmd::Fill {
            r: s,
            color: super::APP_TITLE_LEFT,
        });
        panel::draw(f, s, light);
        // The time large, the date under it.
        let t = self.time;
        let now = self.region.time(t.hour, t.minute, true);
        f.text(s.x + 20, s.y + 74, big, TEXT, now.as_bytes());
        let mut buf = [0u8; 32];
        let date = super::date_line(&mut buf, t, true);
        f.text(s.x + 22, s.y + 102, label, DIM, date);
        // Auto's next change, in words: what the toggle's line says.
        let at = |m: u16| self.region.time((m / 60) as u8, (m % 60) as u8, true);
        let (rise, set) = (at(self.wx.sun.0), at(self.wx.sun.1));
        let next = if self.wset.appearance != rp_weather::settings::Appearance::Auto {
            Line::new().push(b"AUTO IS OFF (WEATHER SETTINGS)")
        } else if self.night() {
            Line::new().push(b"AUTO: LIGHT AT ").push(rise.as_bytes())
        } else {
            Line::new().push(b"AUTO: DARK AT ").push(set.as_bytes())
        };
        let row = s.y + 124;
        if opts & LOOK_SHADE_A != 0 {
            // A: Light | Dark, the look on lit.
            let seg_w = (s.w - 40) / 2;
            for (i, name) in [&b"LIGHT"[..], b"DARK"].into_iter().enumerate() {
                let r = Rect::new(s.x + 20 + i as u16 * seg_w, row, seg_w, 52);
                let lit = (i == 0) == light;
                self.segment(f, r, lit);
                let w = label.width(name);
                f.text(
                    r.x + (r.w - w) / 2,
                    r.y + 31,
                    label,
                    if lit { ON_TEXT } else { DIM },
                    name,
                );
            }
            f.text(s.x + 22, row + 76, label, DIM, next.as_bytes());
        } else {
            // B: one square key, lit while dark is on; its words beside.
            let key = Rect::new(s.x + 20, row, 72, 72);
            self.segment(f, key, !light);
            let w = label.width(b"DARK");
            f.text(
                key.x + (key.w - w) / 2,
                key.y + 42,
                label,
                if light { DIM } else { ON_TEXT },
                b"DARK",
            );
            let x = key.x + key.w + 16;
            f.text(
                x,
                row + 30,
                ui,
                TEXT,
                if light { b"Light look" } else { b"Dark look" },
            );
            f.text(x, row + 56, label, DIM, next.as_bytes());
        }
        // The reminders waiting (the banner's, listed), or none.
        let y = s.y + 232;
        f.push(Cmd::Fill {
            r: Rect::new(s.x + 20, y, s.w - 40, 1),
            color: DIM,
        });
        f.text(s.x + 22, y + 26, label, FOCUS, b"NOTIFICATIONS");
        f.text(s.x + 22, y + 56, ui, TEXT, b"Lunch with Sam");
        f.text(
            s.x + 22,
            y + 80,
            label,
            DIM,
            b"CALENDAR  12:30 PM   CAFE ROMA",
        );
        // The grip: a tap on it (or on the status bar again) closes.
        f.push(Cmd::Fill {
            r: Rect::new(s.x + (s.w - 56) / 2, s.y + s.h - 12, 56, 4),
            color: DIM,
        });
    }
}
