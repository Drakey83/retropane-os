//! R778: the volume in the title bar, on every screen (the owner
//! 2026-12-13, kit os-0030: "I couldnt find a permanent (which is how it
//! should be) dropdown that has a sound slider to turn the volume up and
//! down. see windows mobile"); his pick of four layouts, C (2026-12-13,
//! "I like this one", `r778-volume-c-output`).
//!
//! **Rule 0.** Windows Mobile 5's speaker icon in the navigation bar,
//! tapped from any program, dropped a small box under it: a Volume slider
//! and On / Vibrate / Off (Off mutes every system sound). Small targets, a
//! stylus' box, and nothing about where the sound goes. Android's volume
//! keys drop a slider at the screen's edge with an output and a mute key;
//! iOS keeps it in Control Center behind a swipe. Ours: the speaker stays
//! where WM had it, in the title bar on every screen, showing the level
//! (bars) or muted, one tap away and never behind a gesture; the sheet is
//! the OS's glass sized for a thumb and the D-pad; the one level the
//! player and the headset share (set in the codec, no CPU a sample, or on
//! the headset itself by AVRCP absolute volume, its wheel moving the
//! slider); PLAYING ON says where the sound goes and moves it (the speaker
//! even with the headset connected; HEADSET with none opens Bluetooth);
//! MUTE silences the music and the chimes, the level kept for the unmute
//! (the X51v has no vibrator, so WM's three become a level and MUTE).
//!
//! The image owns the level (`m.volume`): it tells the shell what is so
//! ([`Shell::set_volume_state`]) and takes what the sheet asks
//! ([`Shell::take_volume`]), as the chimes go.

use core::cell::Cell;
use core::num::NonZeroU32;

use rp_draw::{Cmd, Frame, Rect};

use super::{Action, DIM, FOCUS, Input, Key, ON_TEXT, Shell, TEXT, W};

/// What the sheet asks of the image.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VolAct {
    /// The level, 0-100 (0 while muted).
    Level(u8),
    /// The level kept from before the OS was last left, at start: set with
    /// no tick, nobody having turned it.
    Kept(u8),
    /// The sound kept on the speaker (`true`) even with a headset
    /// connected, or back to the headset (`false`).
    Speaker(bool),
}

/// A part of the sheet (or the bar's key).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Key,
    Minus,
    Plus,
    Track,
    Speaker,
    Headset,
    Mute,
    Settings,
    Card,
    Outside,
}

/// The D-pad's stops in the sheet, in reading order.
const STOPS: [Part; 5] = [
    Part::Track,
    Part::Speaker,
    Part::Headset,
    Part::Mute,
    Part::Settings,
];

/// The volume's state as the shell knows it, and its sheet.
#[derive(Clone, Debug)]
pub struct Volume {
    /// 0-100, as the image last said (the level kept while muted).
    level: u8,
    /// Muted: the image's level is 0, [`Self::level`] the one to go back to.
    muted: bool,
    /// A headset is connected.
    headset: bool,
    /// The sound goes to the headset.
    on_headset: bool,
    /// The sheet is down.
    open: bool,
    /// The pen's part since it went down.
    down: Option<Part>,
    /// The D-pad's stop in the open sheet ([`STOPS`]).
    focus: u8,
    /// The D-pad in use in the sheet: its ring shown (opened by the pen,
    /// none till a key, as the shade's settings).
    pub(crate) keyed: bool,
    /// The bar's speaker key where it was last drawn (its place follows
    /// the clock's width).
    key: Cell<Rect>,
    /// What the image is to do next.
    want: Option<VolAct>,
    /// The level the store holds, once it was read (R807).
    kept: Option<u8>,
    /// The level moved since, last at this ms: kept once it stays put.
    moved: Option<NonZeroU32>,
    /// This build leaves the owner's kept level alone (a test's).
    test: bool,
}

impl Default for Volume {
    fn default() -> Self {
        Self::new()
    }
}

impl Volume {
    /// The level at 60 until the image says (a function, not a constant:
    /// the key's place is a `Cell`, and a constant would copy it at each
    /// use).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            level: 60,
            muted: false,
            headset: false,
            on_headset: false,
            open: false,
            down: None,
            focus: 0,
            keyed: false,
            key: Cell::new(Rect::new(0, 0, 0, 0)),
            want: None,
            kept: None,
            moved: None,
            test: false,
        }
    }
}

/// The store's record of the level: the one the Music app kept before the
/// OS did (R807), so an update loses nothing.
const KEPT_NAME: &[u8] = b"Music volume";
/// How long the level stays put before it is kept (ms): a drag is one
/// write, not one a frame.
const KEEP_AFTER_MS: u32 = 1_000;

/// The speaker's width in the bar, and its key's.
pub const ICON_W: u16 = 26;
const KEY_W: u16 = ICON_W + 10;
/// A step of the - and + keys and the D-pad (WM's slider had ten steps;
/// the codec's 1 dB steps make finer ones heard).
const STEP: u8 = 5;

/// The sheet's card, under the title bar.
pub const CARD: Rect = Rect::new(8, 40, W - 16, 226);
/// What a change of the sheet redraws: its card with the glass's shadow
/// round it, the screen's width.
const AREA: Rect = Rect::new(0, 36, W, CARD.y + CARD.h + 16 - 36);
const MINUS: Rect = Rect::new(CARD.x + 12, CARD.y + 48, 54, 44);
const PLUS: Rect = Rect::new(CARD.x + CARD.w - 66, CARD.y + 48, 54, 44);
/// The slider's track, and the band a pen takes it in (the row's height).
/// Public for the unattended runs' drags (R777's motion replay).
pub const TRACK: Rect = Rect::new(
    MINUS.x + 54 + 22,
    CARD.y + 48 + 19,
    PLUS.x - MINUS.x - 54 - 44,
    6,
);
/// What a change of level alone redraws (K9, kit os-0032: each step of
/// a drag redrew the whole sheet, 118,000 px converted a frame, the drag
/// at 20-30 fps): the numerals at the card's top and the slider's row with
/// its knob and focus ring, the card's width.
pub(crate) const LEVEL_AREA: Rect =
    Rect::new(CARD.x, CARD.y + 8, CARD.w, TRACK.y + 21 - (CARD.y + 8));
const TRACK_HIT: Rect = Rect::new(MINUS.x + 54 + 4, CARD.y + 44, TRACK.w + 36, 52);
const HALF: u16 = (CARD.w - 24) / 2;
const SPEAKER: Rect = Rect::new(CARD.x + 8, CARD.y + 126, HALF, 40);
const HEADSET: Rect = Rect::new(CARD.x + 16 + HALF, CARD.y + 126, HALF, 40);
const MUTE: Rect = Rect::new(CARD.x + 8, CARD.y + 174, HALF, 40);
const SETTINGS: Rect = Rect::new(CARD.x + 16 + HALF, CARD.y + 174, HALF, 40);
/// The speaker icon at `x` in the bar: a body, a cone in three steps, up
/// to three bars for the level, a cross when muted (tints, as the bar's
/// battery: a fill would show the wallpaper through it in the light look).
fn icon(f: &mut Frame, x: u16, level: u8, muted: bool, color: rp_draw::Argb) {
    let y = 10;
    f.push(Cmd::Tint {
        r: Rect::new(x, y + 5, 5, 7),
        color,
    });
    for (k, h) in [(0u16, 9u16), (1, 13), (2, 17)] {
        f.push(Cmd::Tint {
            r: Rect::new(x + 5 + k * 2, y + 8 - h / 2, 2, h),
            color,
        });
    }
    if muted {
        for k in 0..6u16 {
            f.push(Cmd::Tint {
                r: Rect::new(x + 15 + k, y + 5 + k, 2, 2),
                color,
            });
            f.push(Cmd::Tint {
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
        f.push(Cmd::Tint {
            r: Rect::new(x + 15 + k * 4, y + 8 - h / 2, 2, h),
            color,
        });
    }
}

/// The level at the pen's `x` on the track, 0-100.
fn level_at(x: u16) -> u8 {
    let x = x.clamp(TRACK.x, TRACK.x + TRACK.w);
    ((u32::from(x - TRACK.x) * 100 + u32::from(TRACK.w) / 2) / u32::from(TRACK.w)) as u8
}

/// The bar's speaker key widened to a thumb's target (the bar's height).
fn key_hit(key: Rect) -> Rect {
    Rect::new(key.x.saturating_sub(4), 0, key.w + 8, 36)
}

impl Shell {
    /// What the image's music is now (each pass; drawn only on a change):
    /// its level (0-100), whether a headset is connected, and whether the
    /// sound goes to it.
    pub fn set_volume_state(&mut self, level: u8, headset: bool, on_headset: bool) {
        let v = &mut self.volume;
        let level = level.min(100);
        // a level set elsewhere (the Music app's slider, the headset's
        // wheel) while muted unmutes
        let (shown, muted) = if v.muted && level == 0 {
            (v.level, true)
        } else {
            (level, false)
        };
        if (shown, muted, headset, on_headset) == (v.level, v.muted, v.headset, v.on_headset) {
            return;
        }
        let told = (shown, muted) != (v.level, v.muted);
        // the level alone changed: its band, not the whole sheet
        let level_only = (muted, headset, on_headset) == (v.muted, v.headset, v.on_headset);
        (v.level, v.muted, v.headset, v.on_headset) = (shown, muted, headset, on_headset);
        if told {
            v.moved = NonZeroU32::new(self.now.max(1));
        }
        let open = v.open;
        let key = v.key.get();
        self.dirty(key);
        if open {
            self.dirty(if level_only { LEVEL_AREA } else { AREA });
        }
        // Settings' Sounds page shows the level as it is (R781)
        if told {
            self.tell_program_system();
        }
    }

    /// The level kept is read, the store being loaded, and asked of the
    /// image (R807: the OS keeps it, no app does. Each copy of the Music
    /// app had kept its own and set it again as it opened, over whatever
    /// the title bar or the headset had set since).
    pub(crate) fn volume_loaded(&mut self) {
        if self.volume.test || self.volume.kept.is_some() {
            return;
        }
        let mut b = [u8::MAX];
        let read = self
            .apps
            .store
            .try_borrow()
            .ok()
            .as_ref()
            .and_then(|s| s.as_ref())
            .is_some_and(|s| rp_app::menu::load_from(s, KEPT_NAME, &mut b));
        let v = &mut self.volume;
        v.moved = None;
        if read && b[0] <= 100 {
            v.kept = Some(b[0]);
            v.want.get_or_insert(VolAct::Kept(b[0]));
        } else {
            v.kept = Some(v.level);
        }
    }

    /// The level put in the store once it has stayed put (each tick).
    pub(crate) fn volume_keep(&mut self) {
        let v = &self.volume;
        let (Some(kept), Some(at)) = (v.kept, v.moved) else {
            return;
        };
        if self.now.wrapping_sub(at.get()) < KEEP_AFTER_MS {
            return;
        }
        let level = v.level;
        let done = kept == level || {
            let (fonts, look) = (self.program_fonts(), self.program_look());
            let cx = self.program_ctx(&fonts, &look);
            rp_app::menu::save(&cx, KEPT_NAME, &[level])
        };
        // (a store busy now is asked again in a second)
        let v = &mut self.volume;
        (v.kept, v.moved) = if done {
            (Some(level), None)
        } else {
            (Some(kept), NonZeroU32::new(self.now.max(1)))
        };
    }

    /// A test's build: the level kept is neither used nor changed.
    pub fn volume_is_a_test_s(&mut self) {
        self.volume.test = true;
    }

    /// What the sheet asked of the image, taken.
    pub fn take_volume(&mut self) -> Option<VolAct> {
        self.volume.want.take()
    }

    /// The sound's level as the bar shows it, 0-100 (kept while muted).
    #[must_use]
    pub const fn volume_level_now(&self) -> u8 {
        self.volume.level
    }

    /// Whether chimes are silenced (MUTE: WM's Off).
    #[must_use]
    pub const fn volume_muted(&self) -> bool {
        self.volume.muted
    }

    /// Whether the sheet is down.
    #[must_use]
    pub const fn volume_open(&self) -> bool {
        self.volume.open
    }

    /// The bar's speaker key, where it was last drawn.
    pub(crate) fn volume_key(&self) -> Rect {
        self.volume.key.get()
    }

    /// The sheet down or up (the shade and the Start menu closed under it).
    pub fn set_volume_open(&mut self, open: bool) {
        if open == self.volume.open {
            return;
        }
        if open {
            // over everything, as the shade: what was open under it shut
            self.set_shade(false);
            self.set_menu(false);
            self.place_menu = false;
            self.weather_menu = false;
            self.look_sheet = false;
            self.time_pick = None;
            self.set_focus(None);
        }
        let v = &mut self.volume;
        (v.open, v.down, v.focus, v.keyed) = (open, None, 0, false);
        self.dirty(Rect::new(0, 0, W, super::H));
    }

    /// The previews' muted sheet (`r778-volume-muted`).
    #[cfg(not(target_os = "none"))]
    pub fn volume_preview_mute(&mut self) {
        if !self.volume.muted {
            self.volume_mute();
            self.volume.want = None;
        }
    }

    /// The level asked (unmuted).
    pub(crate) fn volume_level(&mut self, level: u8) {
        let level = level.min(100);
        let v = &mut self.volume;
        if level == v.level && !v.muted {
            return;
        }
        // a mute lifted changes the MUTE key too: the whole sheet
        let was_muted = v.muted;
        (v.level, v.muted) = (level, false);
        v.want = Some(VolAct::Level(level));
        let key = v.key.get();
        self.dirty(if was_muted { AREA } else { LEVEL_AREA });
        self.dirty(key);
    }

    pub(crate) fn volume_mute(&mut self) {
        let v = &mut self.volume;
        v.muted = !v.muted;
        v.want = Some(VolAct::Level(if v.muted { 0 } else { v.level }));
        let key = v.key.get();
        self.dirty(AREA);
        self.dirty(key);
    }

    fn volume_press(&mut self, p: Part) -> Action {
        match p {
            Part::Minus => self.volume_level(self.volume.level.saturating_sub(STEP)),
            Part::Plus => self.volume_level(self.volume.level.saturating_add(STEP)),
            Part::Speaker => {
                if self.volume.on_headset {
                    self.volume.want = Some(VolAct::Speaker(true));
                }
            }
            Part::Headset if self.volume.headset => {
                if !self.volume.on_headset {
                    self.volume.want = Some(VolAct::Speaker(false));
                }
            }
            // No headset: Bluetooth, where one is paired and connected.
            Part::Headset => {
                self.set_volume_open(false);
                return self.open_place(rp_app::system::Place::Bluetooth);
            }
            Part::Mute => self.volume_mute(),
            Part::Settings => {
                self.set_volume_open(false);
                // Settings' Sounds & notifications (R781; Music's own
                // sound settings, the equalizer, are a row there)
                return self.open_place(rp_app::system::Place::Sounds);
            }
            Part::Key | Part::Outside => self.set_volume_open(false),
            Part::Track | Part::Card => {}
        }
        Action::Redraw
    }

    fn volume_part(&self, x: u16, y: u16) -> Part {
        if key_hit(self.volume.key.get()).contains_point(x, y) {
            return Part::Key;
        }
        if !CARD.contains_point(x, y) {
            return Part::Outside;
        }
        [
            (MINUS, Part::Minus),
            (PLUS, Part::Plus),
            (TRACK_HIT, Part::Track),
            (SPEAKER, Part::Speaker),
            (HEADSET, Part::Headset),
            (MUTE, Part::Mute),
            (SETTINGS, Part::Settings),
        ]
        .into_iter()
        .find(|(r, _)| r.contains_point(x, y))
        .map_or(Part::Card, |(_, p)| p)
    }

    /// A touch or key for the volume: a tap on the bar's speaker while the
    /// sheet is up, all of them while it is down (a tap outside closes it
    /// and does nothing else). `None`: not the volume's.
    pub(crate) fn volume_input(&mut self, e: Input) -> Option<Action> {
        if !self.volume.open {
            let key = self.volume.key.get();
            let hit = key_hit(key);
            return match e {
                Input::PenDown { x, y } if key.w > 0 && hit.contains_point(x, y) => {
                    self.volume.down = Some(Part::Key);
                    Some(Action::Nothing)
                }
                Input::PenMove { .. } if self.volume.down.is_some() => Some(Action::Nothing),
                Input::PenUp { x, y } if self.volume.down.take().is_some() => {
                    if hit.contains_point(x, y) {
                        self.set_volume_open(true);
                    }
                    Some(Action::Redraw)
                }
                _ => None,
            };
        }
        match e {
            Input::PenDown { x, y } => {
                let p = self.volume_part(x, y);
                self.volume.down = Some(p);
                if p == Part::Track {
                    self.volume_level(level_at(x));
                }
            }
            Input::PenMove { x, .. } => {
                if self.volume.down == Some(Part::Track) {
                    self.volume_level(level_at(x));
                }
            }
            Input::PenUp { x, y } => {
                let down = self.volume.down.take();
                if let Some(p) = down
                    && p != Part::Track
                    && self.volume_part(x, y) == p
                {
                    return Some(self.volume_press(p));
                }
            }
            Input::Key(k) => {
                self.volume.keyed = true;
                self.dirty(AREA);
                let at = STOPS[usize::from(self.volume.focus) % STOPS.len()];
                match (k, at) {
                    (Key::Left, Part::Track) => return Some(self.volume_press(Part::Minus)),
                    (Key::Right, Part::Track) => return Some(self.volume_press(Part::Plus)),
                    (Key::Enter, Part::Track) => self.volume_mute(),
                    (Key::Enter, p) => return Some(self.volume_press(p)),
                    // Up from the slider closes; Up and Down walk the rows,
                    // Left and Right the pair on a row.
                    (Key::Up, Part::Track) => self.set_volume_open(false),
                    (Key::Up, _) => {
                        self.volume.focus = match at {
                            Part::Mute => 1,
                            Part::Settings => 2,
                            _ => 0,
                        };
                    }
                    (Key::Down, _) => {
                        self.volume.focus = match at {
                            Part::Track => 1,
                            Part::Speaker => 3,
                            Part::Headset => 4,
                            _ => self.volume.focus,
                        };
                    }
                    (Key::Left | Key::Right, Part::Speaker) => self.volume.focus = 2,
                    (Key::Left | Key::Right, Part::Headset) => self.volume.focus = 1,
                    (Key::Left | Key::Right, Part::Mute) => self.volume.focus = 4,
                    (Key::Left | Key::Right, Part::Settings) => self.volume.focus = 3,
                    // Home and the program buttons close it and go on.
                    (Key::Home | Key::Calendar | Key::Contacts | Key::Record, _) => {
                        self.set_volume_open(false);
                        return None;
                    }
                    _ => {}
                }
                self.dirty(AREA);
            }
            _ => {}
        }
        Some(Action::Redraw)
    }

    /// The speaker in the bar ending at `right`; the x left of it (where
    /// the bar's next mark goes). The sheet down: its key lit.
    pub(crate) fn volume_icon(&self, f: &mut Frame, right: u16) -> u16 {
        let x = right - ICON_W;
        let key = Rect::new(x - 5, 3, KEY_W, 30);
        self.volume.key.set(key);
        if self.volume.open {
            self.segment(f, key, true);
        }
        let v = &self.volume;
        icon(f, x, v.level, v.muted, TEXT);
        x - 12
    }

    /// A key with its word centered, lit or not, the D-pad's ring on it.
    fn volume_key_drawn(&self, f: &mut Frame, r: Rect, word: &[u8], lit: bool, part: Part) {
        self.segment(f, r, lit);
        let label = self.fonts.label;
        let w = label.width(word);
        let color = if lit { ON_TEXT } else { TEXT };
        f.text(
            r.x + r.w.saturating_sub(w) / 2,
            r.y + r.h / 2 + 6,
            label,
            color,
            word,
        );
        self.volume_focus_ring(f, r, part);
    }

    fn volume_focus_ring(&self, f: &mut Frame, r: Rect, part: Part) {
        if self.volume.keyed && STOPS[usize::from(self.volume.focus) % STOPS.len()] == part {
            f.push(Cmd::Outline { r, color: FOCUS });
        }
    }

    /// A thumb key with a drawn sign: minus, or plus (laid over as ink, a
    /// tint, as the bar's speaker is: a fill of TEXT becomes light glass
    /// in the light look, R755).
    fn volume_sign(&self, f: &mut Frame, r: Rect, plus: bool) {
        self.segment(f, r, false);
        let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
        f.push(Cmd::Tint {
            r: Rect::new(cx - 9, cy - 1, 18, 3),
            color: TEXT,
        });
        if plus {
            f.push(Cmd::Tint {
                r: Rect::new(cx - 1, cy - 9, 3, 18),
                color: TEXT,
            });
        }
    }

    /// The sheet over the screen.
    pub(crate) fn volume_scene(&self, f: &mut Frame) {
        let v = &self.volume;
        if !v.open {
            return;
        }
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        // The banner's color tinted under the glass (it reads over any
        // screen; the shade's way, R755).
        f.push(Cmd::Tint {
            r: CARD,
            color: super::APP_TITLE_LEFT,
        });
        super::panel::draw(f, CARD, self.glass, self.light());
        f.text(CARD.x + 16, CARD.y + 30, label, DIM, b"VOLUME");
        // the level in numerals, or MUTED
        let mut s = [0u8; 3];
        let words: &[u8] = if v.muted {
            b"MUTED"
        } else {
            let l = v.level.min(100);
            let n = if l == 100 {
                s = *b"100";
                3
            } else if l >= 10 {
                (s[0], s[1]) = (b'0' + l / 10, b'0' + l % 10);
                2
            } else {
                s[0] = b'0' + l;
                1
            };
            &s[..n]
        };
        let font = if v.muted { label } else { ui };
        let w = font.width(words);
        f.text(CARD.x + CARD.w - 16 - w, CARD.y + 32, font, TEXT, words);
        // - slider +
        self.volume_sign(f, MINUS, false);
        self.volume_sign(f, PLUS, true);
        f.push(Cmd::Tint {
            r: TRACK,
            color: rp_app::kit::alpha(TEXT, 0x50),
        });
        let at = TRACK.x + (u32::from(TRACK.w) * u32::from(v.level.min(100)) / 100) as u16;
        // (a tint, as the signs: the light look makes these colors glass)
        f.push(Cmd::Tint {
            r: Rect::new(TRACK.x, TRACK.y, at - TRACK.x, TRACK.h),
            color: if v.muted { DIM } else { FOCUS },
        });
        self.segment(f, Rect::new(at - 11, TRACK.y - 11, 22, 28), !v.muted);
        self.volume_focus_ring(
            f,
            Rect::new(TRACK.x - 14, TRACK.y - 15, TRACK.w + 28, 36),
            Part::Track,
        );
        // where the sound goes
        f.text(CARD.x + 16, CARD.y + 118, label, DIM, b"PLAYING ON");
        self.volume_key_drawn(f, SPEAKER, b"SPEAKER", !v.on_headset, Part::Speaker);
        let hs: &[u8] = if v.headset {
            b"HEADSET"
        } else {
            b"PAIR A HEADSET"
        };
        self.volume_key_drawn(f, HEADSET, hs, v.on_headset, Part::Headset);
        self.volume_key_drawn(f, MUTE, b"MUTE", v.muted, Part::Mute);
        self.volume_key_drawn(f, SETTINGS, b"SETTINGS", false, Part::Settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_track_maps_the_pen_to_the_level_edge_to_edge() {
        assert_eq!(level_at(0), 0);
        assert_eq!(level_at(TRACK.x), 0);
        assert_eq!(level_at(TRACK.x + TRACK.w), 100);
        assert_eq!(level_at(W), 100);
        assert_eq!(level_at(TRACK.x + TRACK.w / 2), 50);
    }

    #[test]
    fn the_sheet_s_keys_lie_inside_its_card_and_apart() {
        let keys = [MINUS, PLUS, TRACK_HIT, SPEAKER, HEADSET, MUTE, SETTINGS];
        for (i, a) in keys.iter().enumerate() {
            assert!(
                a.x >= CARD.x && a.x + a.w <= CARD.x + CARD.w && a.y + a.h <= CARD.y + CARD.h,
                "key {i} inside the card"
            );
            for b in &keys[i + 1..] {
                let apart =
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                assert!(apart, "{a:?} and {b:?} apart");
            }
        }
    }
}
