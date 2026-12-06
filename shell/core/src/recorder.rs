//! The screen recorder's controls, drawn for the owner's pick before any
//! of it is built (R554, docs/design/screen-capture.md "Controls"). Only
//! the previews draw them (`Shell::preview_look`'s `LOOK_REC*` options);
//! a device image has no recorder yet, so every branch here is dropped
//! there (`look_options` is 0).
//!
//! The flow: the shade's RECORD SCREEN key starts it as the shade closes
//! (the shade is left out of the video, so no 3-2-1 count is needed); a
//! red dot in the status bar says it runs; a tap on the bar opens the
//! shade with STOP RECORDING in the key's place; a banner says it was
//! saved, with DELETE beside OK. The D-pad: the bar is a stop after Start,
//! Enter opens the shade, Down from the switch reaches the key.
//!
//! **Rule 0:** iOS counts 3-2-1 and films its own Control Center closing
//! and its red pill; Android counts too and asks for sound and touches
//! before it starts. Ours records the draw lists (screen-capture.md), so
//! the shade and the recorder's own marks are simply not recorded: the
//! video starts on the first frame after the shade, and the touches and
//! the sound are chosen when LegacySync makes the video, not before.

use rp_draw::{Cmd, Frame, Rect};

use super::{DIM, FOCUS, ON_TEXT, Shell, TEXT, W};

/// The recorder's red: one strong colour for its mark in both looks (the
/// mark is never the only sign: the words say it too).
pub const RED: rp_draw::Argb = 0xFFE0_3C3C;

/// The shade's extra height for the record row.
pub const ROW_H: u16 = 72;

/// The record key's place in the shade (under the switch and Auto's line).
pub const KEY: Rect = Rect::new(20, super::shade::SHEET.y + 224, W - 40, 52);

/// The previews' recording: 42 seconds, 1.2 MB so far.
const ELAPSED: &[u8] = b"0:42";

/// A round dot of radius `r` centred at (`cx`, `cy`), as rows of fills
/// (the 2D engine has no circle; ten rows draw it on the X51v too).
pub(crate) fn dot(f: &mut Frame, cx: u16, cy: u16, r: u16, color: rp_draw::Argb) {
    let r2 = u32::from(r) * u32::from(r);
    for dy in 0..2 * r {
        // The row's middle, half a pixel in.
        let y2 = (2 * u32::from(dy) + 1).abs_diff(2 * u32::from(r));
        let y2 = y2 * y2 / 4;
        let half = r2.saturating_sub(y2).isqrt() as u16;
        if half > 0 {
            f.push(Cmd::Fill {
                r: Rect::new(cx - half, cy - r + dy, 2 * half, 1),
                color,
            });
        }
    }
}

impl Shell {
    /// Whether a preview shows the recorder at all.
    pub(crate) fn rec_shown(&self) -> bool {
        self.look_options() & (super::LOOK_REC | super::LOOK_REC_ON | super::LOOK_REC_SAVED) != 0
    }

    /// Whether a preview shows a recording running.
    fn rec_on(&self) -> bool {
        self.look_options() & super::LOOK_REC_ON != 0
    }

    /// The shade's record row: RECORD SCREEN, or STOP RECORDING with the
    /// time and size so far while it runs.
    pub(crate) fn rec_row(&self, f: &mut Frame) {
        let label = self.fonts.label;
        let look = self.program_look();
        let k = KEY;
        f.push(Cmd::Panel {
            r: k,
            art: look.key,
            cut: 0,
        });
        let on = self.rec_on();
        if on {
            // Stop: a red square.
            f.push(Cmd::Fill {
                r: Rect::new(k.x + 20, k.y + 19, 14, 14),
                color: RED,
            });
        } else {
            dot(f, k.x + 27, k.y + 26, 8, RED);
            // The D-pad's focus, Down from the switch.
            f.push(Cmd::Outline { r: k, color: FOCUS });
        }
        let name: &[u8] = if on {
            b"STOP RECORDING"
        } else {
            b"RECORD SCREEN"
        };
        f.text(k.x + 50, k.y + 32, label, TEXT, name);
        let note: &[u8] = if on {
            b"0:42   1.2 MB"
        } else {
            b"VIDEO WHEN DOCKED"
        };
        let w = label.width(note);
        f.text(
            k.x + k.w - 18 - w,
            k.y + 32,
            label,
            if on { ON_TEXT } else { DIM },
            note,
        );
    }

    /// The status bar's mark while it records, its right edge at `right`:
    /// the dot and the time so far (A), or the dot alone (B, with
    /// `LOOK_REC` beside `LOOK_REC_ON` and the shade shut). Returns its
    /// left edge.
    pub(crate) fn rec_bar(&self, f: &mut Frame, right: u16) -> u16 {
        if !self.rec_on() || self.shade_open() {
            return right;
        }
        let ui = self.fonts.ui;
        if self.look_options() & super::LOOK_REC != 0 {
            dot(f, right - 8, 18, 6, RED);
            return right - 16;
        }
        let w = ui.width(ELAPSED);
        let pill = Rect::new(right - w - 30, 6, w + 30, 25);
        f.push(Cmd::Panel {
            r: pill,
            art: self.program_look().key,
            cut: 0,
        });
        dot(f, pill.x + 12, 18, 6, RED);
        f.text(pill.x + 22, 25, ui, TEXT, ELAPSED);
        pill.x
    }

    /// The banner after a stop: what was saved, DELETE and OK (the
    /// reminder banner's card, look A).
    pub(crate) fn rec_banner(&self, f: &mut Frame) {
        if self.look_options() & super::LOOK_REC_SAVED == 0 {
            return;
        }
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let card = Rect::new(8, 40, W - 16, 124);
        f.push(Cmd::Fill {
            r: card,
            color: super::APP_TITLE_LEFT,
        });
        super::panel::draw(f, card, self.glass, self.light());
        f.push(Cmd::Fill {
            r: Rect::new(card.x + 12, card.y + 10, 5, 66),
            color: RED,
        });
        let x = card.x + 28;
        f.text(x, card.y + 22, label, FOCUS, b"SCREEN RECORDING SAVED");
        f.text(x, card.y + 48, ui, TEXT, b"1 min 24 s, 2.1 MB on the card");
        f.text(
            x,
            card.y + 70,
            label,
            DIM,
            b"LEGACYSYNC MAKES IT A VIDEO WHEN DOCKED",
        );
        let look = self.program_look();
        let kw = (W - 48) / 2;
        let ky = card.y + card.h - 8 - 34;
        for (i, word) in [&b"DELETE"[..], b"OK"].into_iter().enumerate() {
            let r = Rect::new(16 + i as u16 * (kw + 16), ky, kw, 34);
            f.push(Cmd::Panel {
                r,
                art: if i == 1 { look.on } else { look.key },
                cut: 0,
            });
            let w = label.width(word);
            f.text(
                r.x + (r.w - w) / 2,
                r.y + r.h / 2 + 5,
                label,
                if i == 1 {
                    super::keyboard::DONE_TEXT
                } else {
                    TEXT
                },
                word,
            );
        }
    }
}
