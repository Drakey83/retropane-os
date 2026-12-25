//! R1124: the on-screen keyboard designed again (the owner, 2026-12-25, on
//! the accents' sheet: A, the pop-up over the held key, and "i dont like
//! this wasted space. design the keyboard better": the three suggestion
//! slots, empty whenever there is nothing to suggest). Mock-ups for his
//! pick: the real Contacts page under them, drawn by the kit's own keys.
//!
//! Found (2026-12-25): Windows Mobile's panel had no strip and 15 px keys;
//! Android's keyboard gives the row two jobs, words while there are some
//! and tools when there are none; iOS keeps it empty between words, and
//! both hide the digits behind a hold. Sears and Zha (30 people, a stylus
//! QWERTY) found smaller keys no slower and no less exact.
//!
//! Iterate, don't imitate (rule 0): a row that has a job at every moment
//! (B), or no row (A, C); glass keys as every other key of the OS, where
//! K1's were flat; the digits kept one tap away where they can be.

use rp_app::kit::{self, KeyState, TEXT};
use rp_app::{Argb, Cmd, Ctx, Event, Font, Frame, Program, Rect, Reply};
use rp_app_contacts::Contacts;

/// What the keyboard is shown doing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// Nothing typed that suggests a word.
    Idle,
    /// E held, its accents up, the stylus on ë.
    Held,
    /// Words to suggest.
    Words,
}

/// Contacts with one of the layouts under it.
pub struct Page {
    /// The app, a name being typed.
    pub app: Contacts,
    /// The layout: `A`, `B` or `C`.
    pub way: u8,
    /// Its moment.
    pub show: Show,
}

const PANEL: Rect = Rect::new(0, 392, 480, 208);
const WORDS: [&[u8]; 3] = [b"Zoe", b"Zora", b"Zoran"];
const ACCENTS: [&str; 8] = ["é", "è", "ê", "ë", "ę", "ě", "ė", "ē"];

/// `text` in the middle of `r`.
fn word(f: &mut Frame, r: Rect, font: &'static Font, color: Argb, text: &[u8]) {
    let cap = u16::from(font.ascent) * 7 / 10;
    let x = r.x + r.w.saturating_sub(font.width(text)) / 2;
    f.text(x, r.y + (r.h + cap) / 2, font, color, text);
}

/// [`word`] on a lit key: over its shadow, as the kit's `gel` sets it.
fn lit(f: &mut Frame, r: Rect, font: &'static Font, text: &[u8]) {
    let under = Rect::new(r.x + 1, r.y + 1, r.w, r.h);
    word(
        f,
        under,
        font,
        kit::keep(kit::alpha(0xFF00_1030, 0xB0)),
        text,
    );
    // (light in both looks, as R1147 has every lit key's words)
    word(f, r, font, kit::keep(TEXT), text);
}

/// Keys `w` wide each from `x`, `g` apart, on row `y`.
fn row(
    f: &mut Frame,
    cx: &Ctx,
    (mut x, y, h, g): (u16, u16, u16, u16),
    keys: &[(&[u8], u16, KeyState)],
) {
    for &(t, w, st) in keys {
        let r = Rect::new(x, y, w, h);
        kit::key(f, cx, r, st);
        let font = if t.len() > 1 {
            cx.fonts.label
        } else {
            cx.fonts.ui
        };
        if st == KeyState::On {
            lit(f, r, font, t);
        } else {
            word(f, r, font, TEXT, t);
        }
        x += w + g;
    }
}

impl Page {
    fn letters(&self, f: &mut Frame, cx: &Ctx, y0: u16, h: u16, g: u16, digits: bool) -> u16 {
        const ROWS: [&[u8]; 4] = [b"1234567890", b"QWERTYUIOP", b"ASDFGHJKL", b"ZXCVBNM"];
        let mut y = y0;
        for (k, keys) in ROWS.iter().enumerate().skip(usize::from(!digits)) {
            let n = keys.len() as u16;
            let (x0, w) = [(6, 468), (6, 468), (28, 424), (70, 340)][k];
            if k == 3 {
                row(f, cx, (6, y, h, g), &[(b"SHIFT", 60, KeyState::Rest)]);
                row(f, cx, (414, y, h, g), &[(b"DEL", 60, KeyState::Rest)]);
            }
            for (j, c) in keys.iter().enumerate() {
                let j = j as u16;
                let l = x0 + j * (w + g) / n;
                let r = Rect::new(l, y, x0 + (j + 1) * (w + g) / n - g - l, h);
                let held = *c == b'E' && self.show == Show::Held;
                kit::key(f, cx, r, if held { KeyState::Down } else { KeyState::Rest });
                if digits || k != 1 {
                    word(f, r, cx.fonts.ui, TEXT, &[*c]);
                } else {
                    // the digit a hold gives, in the corner
                    word(
                        f,
                        Rect::new(r.x, r.y + 5, r.w, r.h - 5),
                        cx.fonts.ui,
                        TEXT,
                        &[*c],
                    );
                    let d = [ROWS[0][usize::from(j)]];
                    f.text(
                        r.x + r.w - 11,
                        r.y + 14,
                        cx.fonts.label,
                        kit::alpha(TEXT, 0xA0),
                        &d,
                    );
                }
            }
            y += h + g;
        }
        y
    }

    /// The words on their own glass over the panel, only while there are any.
    fn band(&self, f: &mut Frame, cx: &Ctx) {
        if self.show == Show::Words {
            for (k, w) in WORDS.iter().enumerate() {
                let r = Rect::new(6 + k as u16 * 157, 360, 154, 30);
                kit::key(f, cx, r, KeyState::Rest);
                word(f, r, cx.fonts.ui, TEXT, w);
            }
        }
    }

    fn popup(&self, f: &mut Frame, cx: &Ctx, over: u16, digit: bool) {
        if self.show != Show::Held {
            return;
        }
        let first: &[&str] = if digit { &["3"] } else { &[] };
        let n = (first.len() + ACCENTS.len()) as u16;
        let (kw, kh) = (40, 40);
        let r = Rect::new(20, over - kh - 16, n * (kw + 3) + 9, kh + 12);
        f.push(Cmd::Tint {
            r,
            color: rp_draw::look::theme(0xE01A_2026),
        });
        kit::panel(f, cx, r);
        for (k, a) in first.iter().chain(&ACCENTS).enumerate() {
            let q = Rect::new(r.x + 6 + k as u16 * (kw + 3), r.y + 6, kw, kh);
            kit::key(
                f,
                cx,
                q,
                if *a == "ë" {
                    KeyState::On
                } else {
                    KeyState::Rest
                },
            );
            if *a == "ë" {
                lit(f, q, cx.fonts.ui, a.as_bytes());
            } else {
                word(f, q, cx.fonts.ui, TEXT, a.as_bytes());
            }
        }
    }
}

impl Program for Page {
    fn title(&self) -> &'static str {
        "Contacts"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "Save")
    }
    fn accent(&self) -> Option<Argb> {
        self.app.accent()
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.app.draw(f, cx);
        f.push(Cmd::HGradient {
            r: PANEL,
            left: rp_draw::look::theme(0xF40C_1014),
            right: rp_draw::look::theme(0xF020_262C),
        });
        f.push(Cmd::Tint {
            r: Rect::new(0, PANEL.y, 480, 1),
            color: rp_draw::look::theme(0x50FF_FFFF),
        });
        let (rest, on) = (KeyState::Rest, KeyState::On);
        let foot: [(&[u8], u16, KeyState); 6] = [
            (b"?123", 62, rest),
            (b"PASTE", 70, rest),
            (b"@", 38, rest),
            (b"space", 148, rest),
            (b".", 38, rest),
            (b"DONE", 92, on),
        ];
        match self.way {
            b'A' => {
                let y = self.letters(f, cx, 398, 35, 4, true);
                row(f, cx, (6, y, 35, 4), &foot);
                self.band(f, cx);
                self.popup(f, cx, 398 + 39, false);
            }
            b'B' => {
                row(f, cx, (6, 395, 30, 3), &[(b"PASTE", 66, rest)]);
                row(f, cx, (398, 395, 30, 3), &[(b"FROM PC", 76, rest)]);
                if self.show == Show::Words {
                    for (k, w) in WORDS.iter().enumerate() {
                        let r = Rect::new(75 + k as u16 * 107, 395, 104, 30);
                        kit::key(f, cx, r, rest);
                        word(f, r, cx.fonts.ui, TEXT, w);
                    }
                } else {
                    let signs = [b",", b"'", b"-", b"/", b":", b"?", b"!"];
                    let keys = signs.map(|s| (&s[..], 43, rest));
                    row(f, cx, (75, 395, 30, 3), &keys);
                }
                let y = self.letters(f, cx, 428, 30, 3, true);
                row(
                    f,
                    cx,
                    (6, y, 30, 3),
                    &[
                        (b"?123", 62, rest),
                        (b"@", 40, rest),
                        (b"space", 217, rest),
                        (b".", 40, rest),
                        (b"DONE", 97, on),
                    ],
                );
                self.popup(f, cx, 428 + 33, false);
            }
            _ => {
                let y = self.letters(f, cx, 398, 45, 4, false);
                row(f, cx, (6, y, 45, 4), &foot);
                self.band(f, cx);
                self.popup(f, cx, 398, true);
            }
        }
    }
    fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
        Reply::Nothing
    }
}
