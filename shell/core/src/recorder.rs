//! The screen recorder's controls (R554, docs/design/screen-capture.md
//! "Controls"): the shade's RECORD SCREEN key, the status bar's mark while
//! it records (A: the red dot and the time so far, the owner's pick
//! 2026-12-06), STOP RECORDING in the key's place, and the banner after a
//! stop. Shown only by an image that records ([`Shell::use_recorder`]);
//! the image does the recording (`rp_capture`) and tells the shell how it
//! goes ([`Shell::set_recording`], [`Shell::rec_saved`]).
//!
//! The flow: the shade's RECORD SCREEN key starts it as the shade closes
//! (the shade is left out of the video, so no 3-2-1 count is needed); a
//! red dot in the status bar says it runs; a tap on the bar opens the
//! shade with STOP RECORDING in the key's place; a banner says it was
//! saved, with DELETE beside OK. The D-pad: the bar is a stop after Start,
//! Enter opens the shade, Down from the switch reaches the key, Enter
//! presses it; on the banner Left and Right pick DELETE or OK, Enter
//! presses.
//!
//! **Rule 0:** iOS counts 3-2-1 and films its own Control Center closing
//! and its red pill; Android counts too and asks for sound and touches
//! before it starts. Ours records the draw lists (screen-capture.md), so
//! the shade and the recorder's own marks are simply not recorded: the
//! video starts on the first frame after the shade, and the touches and
//! the sound are chosen when LegacySync makes the video, not before. The
//! bar's mark is left out by its commands' place in the frame
//! ([`Shell::rec_hidden`]), not by drawing the screen twice.

use rp_draw::{Cmd, Frame, Rect};
use rp_weather::Line;

use super::{Action, DIM, FOCUS, Input, Key, ON_TEXT, Shell, TEXT, W};

/// The recorder's red: one strong colour for its mark in both looks (the
/// mark is never the only sign: the words say it too).
pub const RED: rp_draw::Argb = 0xFFE0_3C3C;

/// The shade's extra height for the record row.
pub const ROW_H: u16 = 72;

/// The record key's place in the shade (under the switch and Auto's line).
pub const KEY: Rect = Rect::new(20, super::shade::SHEET.y + 224, W - 40, 52);

/// How long the banner takes no press after it is first up: the touches
/// made while the recording was written (6-7 s on the card, kit os-0043)
/// wait in the pen's queue and arrive in the first milliseconds; two of
/// them deleted both of that kit's recordings a second after they were
/// saved (R852). A press read off the banner takes a person well over this.
pub const BANNER_GRACE_MS: u32 = 500;

/// The banner's card.
pub const CARD: Rect = Rect::new(8, 40, W - 16, 124);

/// The banner's key `i` (0 DELETE, 1 OK).
#[must_use]
pub const fn banner_key(i: u8) -> Rect {
    let kw = (W - 48) / 2;
    Rect::new(16 + i as u16 * (kw + 16), CARD.y + CARD.h - 8 - 34, kw, 34)
}

/// A recording's length and size.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Run {
    /// Its length, ms.
    pub ms: u32,
    /// Its size on the card, bytes.
    pub bytes: u32,
}

/// What the recorder's controls ask of the image.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecAct {
    /// Start recording (the shade has closed: the next frame is the
    /// recording's first).
    Start,
    /// Stop and save.
    Stop,
    /// The recording just saved deleted (the banner's DELETE).
    Delete,
}

/// The recorder's state in the shell.
#[derive(Clone, Debug)]
pub(crate) struct Rec {
    /// The image records ([`Shell::use_recorder`]).
    avail: bool,
    /// Running: how long and how big so far.
    on: Option<Run>,
    /// The banner up: what was saved.
    saved: Option<Run>,
    /// The shade's key has the D-pad's focus.
    key_focus: bool,
    /// The banner's key the D-pad is on (0 DELETE, 1 OK; 2 none yet:
    /// Enter presses OK).
    banner_focus: u8,
    /// A touch went down on the banner's key (`Some(k)`) or card.
    press: Option<Option<u8>>,
    /// The shell's time at the first tick after the banner went up
    /// (`None` until then): touches and keys before it and for
    /// [`BANNER_GRACE_MS`] after are the ones queued while the recording
    /// was written, never a press of DELETE (kit os-0043, R852).
    since: Option<u32>,
    /// The last frame's bar mark: its commands' range.
    hide: core::cell::Cell<(u16, u16)>,
}

impl Rec {
    pub(crate) const fn off() -> Self {
        Self {
            avail: false,
            on: None,
            saved: None,
            key_focus: false,
            banner_focus: 2,
            press: None,
            since: None,
            hide: core::cell::Cell::new((0, 0)),
        }
    }
}

/// `ms` as the bar's time so far: `m:ss`, or `h:mm:ss` past an hour.
fn clock(ms: u32) -> Line {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    let two = |l: Line, v: u32| if v < 10 { l.push(b"0") } else { l }.num(v as i32);
    let l = if h > 0 {
        two(Line::new().num(h as i32).push(b":"), m)
    } else {
        Line::new().num(m as i32)
    };
    two(l.push(b":"), s)
}

/// `bytes` as a size after `l`: `640 KB`, `1.2 MB` (binary units, as
/// Windows shows them).
fn size(l: Line, bytes: u32) -> Line {
    let kb = bytes.div_ceil(1024);
    if kb < 1000 {
        return l.num(kb as i32).push(b" KB");
    }
    let tenths = (u64::from(bytes) * 10 + 524_288) / 1_048_576;
    l.num((tenths / 10) as i32)
        .push(b".")
        .num((tenths % 10) as i32)
        .push(b" MB")
}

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
    /// The image records the screen (R554): the shade shows RECORD SCREEN
    /// and the controls answer with [`Action::Recorder`].
    pub fn use_recorder(&mut self, on: bool) {
        self.rec.avail = on;
    }

    /// The year (as last set; 1970 if never) and the time now: a
    /// recording's file name.
    #[must_use]
    pub fn rec_clock(&self) -> (u16, super::Time) {
        (self.apps.year.unwrap_or(1970), self.time)
    }

    /// Whether a recording runs (as the image last said).
    #[must_use]
    pub const fn recording(&self) -> bool {
        self.rec.on.is_some()
    }

    /// The image's word on the recording: running, how long and how big so
    /// far (`None`: not running). The bar's mark is drawn again only when
    /// the second it shows changes; the shade's row with it.
    pub fn set_recording(&mut self, run: Option<Run>) {
        let shown = |r: Option<Run>| r.map(|r| (r.ms / 1000, r.bytes / 102_400));
        if shown(run) != shown(self.rec.on) || run.is_some() != self.rec.on.is_some() {
            self.dirty(super::shade::BAR);
            if self.shade {
                self.dirty(KEY);
            }
        }
        self.rec.on = run;
    }

    /// A recording saved: its banner up (DELETE, OK); `None` takes it down.
    pub fn rec_saved(&mut self, run: Option<Run>) {
        self.rec.saved = run;
        self.rec.banner_focus = 2;
        self.rec.press = None;
        self.rec.since = None;
        self.dirty(CARD);
    }

    /// The last frame's commands that drew the recorder's own mark (the
    /// bar's dot and time): a recording leaves them out.
    #[must_use]
    pub fn rec_hidden(&self) -> core::ops::Range<usize> {
        let (a, b) = self.rec.hide.get();
        a as usize..b as usize
    }

    /// Each tick: the banner's first time on screen, once (its grace
    /// counts from it, [`BANNER_GRACE_MS`]).
    pub(crate) fn rec_tick(&mut self, now_ms: u32) {
        if self.rec.saved.is_some() && self.rec.since.is_none() {
            self.rec.since = Some(now_ms);
        }
    }

    /// Whether the shade shows the recorder's row.
    pub(crate) fn rec_shown(&self) -> bool {
        self.rec.avail
    }

    fn rec_on(&self) -> bool {
        self.rec.on.is_some()
    }

    /// The shade's record key pressed (a tap or Enter): start or stop, the
    /// shade closed.
    pub(crate) fn rec_key(&mut self) -> Action {
        self.rec.key_focus = false;
        self.set_shade(false);
        Action::Recorder(if self.rec_on() {
            RecAct::Stop
        } else {
            RecAct::Start
        })
    }

    /// The D-pad's focus on the shade's key (Down from the switch).
    pub(crate) fn rec_key_focus(&mut self, on: bool) {
        if self.rec.avail && on != self.rec.key_focus {
            self.rec.key_focus = on;
            self.dirty(KEY);
            for i in 0..2 {
                self.dirty(super::shade::segment(i));
            }
        }
    }

    /// The saved recording's banner is up (DELETE, OK).
    pub(crate) const fn rec_banner_up(&self) -> bool {
        self.rec.saved.is_some()
    }

    pub(crate) const fn rec_key_focused(&self) -> bool {
        self.rec.key_focus
    }

    /// The saved banner's touches and keys, before what lies under it.
    /// `None`: not the banner's.
    pub(crate) fn rec_banner_input(&mut self, e: Input) -> Option<Action> {
        self.rec.saved?;
        // what was queued while it saved: taken by the banner, pressing
        // nothing (on the card or not: it was meant for an older screen)
        let fresh = self
            .rec
            .since
            .is_some_and(|t| self.now.wrapping_sub(t) >= BANNER_GRACE_MS);
        if !fresh
            && matches!(
                e,
                Input::PenDown { .. } | Input::PenMove { .. } | Input::PenUp { .. } | Input::Key(_)
            )
        {
            self.rec.press = None;
            return Some(Action::Nothing);
        }
        let key = |x, y| (0..2).find(|&i| banner_key(i).contains_point(x, y));
        let press = |s: &mut Self, k: u8| {
            s.rec.saved = None;
            s.dirty(CARD);
            if k == 0 {
                Action::Recorder(RecAct::Delete)
            } else {
                Action::Redraw
            }
        };
        match e {
            Input::PenDown { x, y } if CARD.contains_point(x, y) => {
                self.rec.press = Some(key(x, y));
                Some(Action::Nothing)
            }
            Input::PenMove { .. } if self.rec.press.is_some() => Some(Action::Nothing),
            Input::PenUp { x, y } if self.rec.press.is_some() => {
                match (self.rec.press.take(), key(x, y)) {
                    (Some(Some(a)), Some(b)) if a == b => Some(press(self, a)),
                    _ => Some(Action::Nothing),
                }
            }
            Input::Key(Key::Left | Key::Right) => {
                self.rec.banner_focus = u8::from(e == Input::Key(Key::Right));
                self.dirty(CARD);
                Some(Action::Redraw)
            }
            Input::Key(Key::Enter) => Some(press(self, self.rec.banner_focus.min(1))),
            _ => None,
        }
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
            left: 0,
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
        }
        // The D-pad's focus, Down from the switch.
        if self.rec.key_focus {
            f.push(Cmd::Outline { r: k, color: FOCUS });
        }
        let name: &[u8] = if on {
            b"STOP RECORDING"
        } else {
            b"RECORD SCREEN"
        };
        f.text(k.x + 50, k.y + 32, label, TEXT, name);
        let note = match self.rec.on {
            Some(r) => size(clock(r.ms).push(b"   "), r.bytes),
            None => Line::new().push(b"VIDEO WHEN DOCKED"),
        };
        let note = note.as_bytes();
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
    /// the dot and the time so far (A, the owner's pick 2026-12-06; B, the
    /// dot alone, was not picked). Returns its left edge.
    pub(crate) fn rec_bar(&self, f: &mut Frame, right: u16) -> u16 {
        let at = f.len() as u16;
        self.rec.hide.set((at, at));
        let Some(run) = self.rec.on.filter(|_| !self.shade_open()) else {
            return right;
        };
        let ui = self.fonts.ui;
        let time = clock(run.ms);
        let time = time.as_bytes();
        let w = ui.width(time);
        let pill = Rect::new(right - w - 30, 6, w + 30, 25);
        f.push(Cmd::Panel {
            r: pill,
            art: self.program_look().key,
            cut: 0,
            left: 0,
        });
        dot(f, pill.x + 12, 18, 6, RED);
        f.text(pill.x + 22, 25, ui, TEXT, time);
        self.rec.hide.set((at, f.len() as u16));
        pill.x
    }

    /// The banner after a stop: what was saved, DELETE and OK (the
    /// reminder banner's card, look A).
    pub(crate) fn rec_banner(&self, f: &mut Frame) {
        let Some(run) = self.rec.saved else {
            return;
        };
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let card = CARD;
        // the theme's title color, translucent under glass: laid over
        // what is drawn, never set in its place (R755)
        f.push(Cmd::Tint {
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
        let secs = run.ms / 1000;
        let mut l = Line::new();
        if secs >= 60 {
            l = l.num((secs / 60) as i32).push(b" min ");
        }
        let l = size(l.num((secs % 60) as i32).push(b" s, "), run.bytes).push(b" on the card");
        f.text(x, card.y + 48, ui, TEXT, l.as_bytes());
        f.text(
            x,
            card.y + 70,
            label,
            DIM,
            b"LEGACYSYNC MAKES IT A VIDEO WHEN DOCKED",
        );
        let look = self.program_look();
        for (i, word) in [&b"DELETE"[..], b"OK"].into_iter().enumerate() {
            let r = banner_key(i as u8);
            f.push(Cmd::Panel {
                r,
                art: if i == 1 { look.on } else { look.key },
                cut: 0,
                left: 0,
            });
            // The D-pad's focus, once it has moved on the banner.
            if usize::from(self.rec.banner_focus) == i {
                f.push(Cmd::Outline { r, color: FOCUS });
            }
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
