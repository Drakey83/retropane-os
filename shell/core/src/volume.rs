//! R778: the volume in the title bar, on every screen (the owner
//! 2026-12-13, kit os-0030: "I couldnt find a permanent (which is how it
//! should be) dropdown that has a sound slider to turn the volume up and
//! down. see windows mobile").
//!
//! **Rule 0.** Windows Mobile 5's speaker icon in the navigation bar,
//! tapped from any program, dropped a small box under it: a Volume slider
//! and On / Vibrate / Off (Off mutes every system sound). Small targets, a
//! stylus' box. Android's volume keys drop a slider at the screen's edge
//! with an output and a mute key; iOS keeps it in Control Center behind a
//! swipe. Ours: the speaker stays where WM had it, in the title bar on
//! every screen, showing the level (bars) or muted, one tap away and never
//! behind a gesture; the sheet is the OS's glass sized for a thumb and the
//! D-pad (Left and Right step the level, Enter mutes); one level for the
//! player and the chimes, set in the codec (no CPU a sample) or on the
//! headset itself (AVRCP absolute volume). The X51v has no vibrator, so
//! WM's three become SOUND ON and MUTE.
//!
//! Four layouts for the owner's pick, each drawn here by the shell (the
//! previews choose one: [`Shell::set_volume_look`]); until he picks, the
//! device draws none of them.

#[cfg(not(target_os = "none"))]
use rp_draw::{Cmd, Frame, Rect};

#[cfg(not(target_os = "none"))]
use super::{DIM, FOCUS, ON_TEXT, Shell, TEXT, W};

/// Which layout the previews show (0: none, the device's today).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    /// No speaker drawn (the device until the owner picks).
    Off,
    /// A: Windows Mobile's sheet made modern, full width under the bar.
    Sheet,
    /// B: a narrow drop from the speaker, a tall slider, MUTE at its foot.
    Drop,
    /// C: A with where the sound plays (the speaker or the headset).
    Output,
    /// D: no sheet of its own: a VOLUME row in the shade (a tap on the
    /// status bar), the speaker in the bar showing the level.
    Shade,
}

/// The volume's state as the shell knows it.
#[derive(Clone, Copy, Debug)]
pub struct Volume {
    /// 0-100.
    pub level: u8,
    /// Muted (the level kept for the unmute).
    pub muted: bool,
    /// The layout shown.
    pub look: Look,
}

impl Volume {
    /// None shown, the level at 60.
    pub const OFF: Self = Self {
        level: 60,
        muted: false,
        look: Look::Off,
    };
}

/// The speaker's width in the bar.
pub const ICON_W: u16 = 26;
/// The shade's extra height for the volume row (look D).
pub const ROW_H: u16 = super::shade::VOLUME_ROW_H;

#[cfg(not(target_os = "none"))]
/// The speaker icon at `x` in the bar: a body, a cone in three steps, up
/// to three bars for the level, a cross when muted.
fn icon(f: &mut Frame, x: u16, level: u8, muted: bool, color: rp_draw::Argb) {
    let y = 10;
    f.push(Cmd::Fill {
        r: Rect::new(x, y + 5, 5, 7),
        color,
    });
    for (k, h) in [(0u16, 9u16), (1, 13), (2, 17)] {
        f.push(Cmd::Fill {
            r: Rect::new(x + 5 + k * 2, y + 8 - h / 2, 2, h),
            color,
        });
    }
    if muted {
        for k in 0..6u16 {
            f.push(Cmd::Fill {
                r: Rect::new(x + 15 + k, y + 5 + k, 2, 2),
                color,
            });
            f.push(Cmd::Fill {
                r: Rect::new(x + 20 - k, y + 5 + k, 2, 2),
                color,
            });
        }
        return;
    }
    let bars = match level {
        0 => 0,
        1..=33 => 1,
        34..=66 => 2,
        _ => 3,
    };
    for k in 0..bars {
        let h = 5 + k * 5;
        f.push(Cmd::Fill {
            r: Rect::new(x + 15 + k * 4, y + 8 - h / 2, 2, h),
            color,
        });
    }
}

#[cfg(not(target_os = "none"))]
impl Shell {
    /// The previews' choice of layout (R778's look sheet).
    pub fn set_volume_look(&mut self, look: Look) {
        self.volume.look = look;
        if look == Look::Shade {
            self.set_shade(true);
        }
        self.dirty(Rect::new(0, 0, W, super::H));
    }

    /// Whether the shade shows the volume row (look D).
    pub(crate) fn volume_row(&self) -> bool {
        self.volume.look == Look::Shade
    }

    /// The speaker in the bar ending at `right`; the x left of it (where
    /// the bar's next mark goes). A sheet up: the speaker on its key.
    pub(crate) fn volume_icon(&self, f: &mut Frame, right: u16) -> u16 {
        if self.volume.look == Look::Off {
            return right;
        }
        let x = right - ICON_W;
        if matches!(self.volume.look, Look::Sheet | Look::Drop | Look::Output) {
            let k = Rect::new(x - 5, 3, ICON_W + 8, 30);
            self.segment(f, k, true);
        }
        let v = self.volume;
        icon(f, x, v.level, v.muted, TEXT);
        x - 12
    }

    /// The sheet's glass on the banner's color tinted over the screen (it
    /// reads over any screen; the shade's way, R755).
    fn volume_glass(&self, f: &mut Frame, r: Rect) {
        f.push(Cmd::Tint {
            r,
            color: super::APP_TITLE_LEFT,
        });
        super::panel::draw(f, r, self.glass, self.light());
    }

    /// A key with its word centered, lit or not.
    fn volume_key(&self, f: &mut Frame, r: Rect, word: &[u8], lit: bool) {
        self.segment(f, r, lit);
        let label = self.fonts.label;
        let w = label.width(word);
        f.text(
            r.x + r.w.saturating_sub(w) / 2,
            r.y + r.h / 2 + 6,
            label,
            if lit { ON_TEXT } else { TEXT },
            word,
        );
    }

    /// A thumb key with a drawn sign: minus, or plus.
    fn volume_sign(&self, f: &mut Frame, r: Rect, plus: bool) {
        self.segment(f, r, false);
        let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
        f.push(Cmd::Fill {
            r: Rect::new(cx - 9, cy - 1, 18, 3),
            color: TEXT,
        });
        if plus {
            f.push(Cmd::Fill {
                r: Rect::new(cx - 1, cy - 9, 3, 18),
                color: TEXT,
            });
        }
    }

    /// The level as numerals ending at `right`.
    fn volume_number(&self, f: &mut Frame, right: u16, y: u16) {
        let v = self.volume.level.min(100);
        let mut s = [0u8; 3];
        let n = if v == 100 {
            s = *b"100";
            3
        } else if v >= 10 {
            s[0] = b'0' + v / 10;
            s[1] = b'0' + v % 10;
            2
        } else {
            s[0] = b'0' + v;
            1
        };
        let ui = self.fonts.ui;
        let w = ui.width(&s[..n]);
        f.text(right - w, y, ui, TEXT, &s[..n]);
    }

    /// The level's row: - key, the slider, + key, across `r` (44 high).
    fn volume_slider_row(&self, f: &mut Frame, r: Rect) {
        let minus = Rect::new(r.x, r.y, 54, 44);
        let plus = Rect::new(r.x + r.w - 54, r.y, 54, 44);
        self.volume_sign(f, minus, false);
        self.volume_sign(f, plus, true);
        let track = Rect::new(minus.x + 54 + 22, r.y + 19, r.w - 108 - 44, 6);
        f.push(Cmd::Tint {
            r: track,
            color: rp_app::kit::alpha(TEXT, 0x50),
        });
        let at =
            track.x + (u32::from(track.w) * u32::from(self.volume.level.min(100)) / 100) as u16;
        f.push(Cmd::Fill {
            r: Rect::new(track.x, track.y, at - track.x, track.h),
            color: FOCUS,
        });
        self.segment(f, Rect::new(at - 11, track.y - 11, 22, 28), true);
    }

    /// The sheet of looks A, B and C over the screen.
    pub(crate) fn volume_scene(&self, f: &mut Frame) {
        let label = self.fonts.label;
        match self.volume.look {
            Look::Off | Look::Shade => {}
            Look::Sheet | Look::Output => {
                let output = self.volume.look == Look::Output;
                let card = Rect::new(8, 40, W - 16, if output { 226 } else { 170 });
                self.volume_glass(f, card);
                f.text(card.x + 16, card.y + 30, label, DIM, b"VOLUME");
                self.volume_number(f, card.x + card.w - 16, card.y + 32);
                self.volume_slider_row(f, Rect::new(card.x + 12, card.y + 48, card.w - 24, 44));
                let y = card.y + 104;
                if output {
                    f.text(card.x + 16, y + 14, label, DIM, b"PLAYING ON");
                    let w = (card.w - 24) / 2;
                    self.volume_key(f, Rect::new(card.x + 8, y + 22, w, 40), b"SPEAKER", true);
                    self.volume_key(
                        f,
                        Rect::new(card.x + 16 + w, y + 22, w, 40),
                        b"HEADSET",
                        false,
                    );
                    let y = y + 70;
                    self.volume_key(f, Rect::new(card.x + 8, y, w, 40), b"MUTE", false);
                    self.volume_key(f, Rect::new(card.x + 16 + w, y, w, 40), b"SETTINGS", false);
                } else {
                    let w = (card.w - 32) / 3;
                    self.volume_key(f, Rect::new(card.x + 8, y, w, 40), b"SOUND ON", true);
                    self.volume_key(f, Rect::new(card.x + 16 + w, y, w, 40), b"MUTE", false);
                    self.volume_key(
                        f,
                        Rect::new(card.x + 24 + 2 * w, y, w, 40),
                        b"SETTINGS",
                        false,
                    );
                }
            }
            Look::Drop => {
                let card = Rect::new(W - 196, 40, 120, 380);
                self.volume_glass(f, card);
                self.volume_number(f, card.x + card.w / 2 + 12, card.y + 40);
                let track = Rect::new(card.x + card.w / 2 - 4, card.y + 62, 8, 240);
                f.push(Cmd::Tint {
                    r: track,
                    color: rp_app::kit::alpha(TEXT, 0x50),
                });
                let lit = (u32::from(track.h) * u32::from(self.volume.level.min(100)) / 100) as u16;
                f.push(Cmd::Fill {
                    r: Rect::new(track.x, track.y + track.h - lit, track.w, lit),
                    color: FOCUS,
                });
                self.segment(
                    f,
                    Rect::new(track.x - 15, track.y + track.h - lit - 11, 38, 22),
                    true,
                );
                self.volume_key(
                    f,
                    Rect::new(card.x + 10, card.y + card.h - 54, card.w - 20, 44),
                    b"MUTE",
                    false,
                );
            }
        }
    }

    /// Look D's row in the shade at `y`: VOLUME and the level, the slider
    /// row under them.
    pub(crate) fn volume_shade_row(&self, f: &mut Frame, y: u16) {
        let label = self.fonts.label;
        f.text(22, y + 14, label, DIM, b"VOLUME");
        self.volume_number(f, W - 22, y + 16);
        self.volume_slider_row(f, Rect::new(20, y + 24, W - 40, 44));
    }
}
