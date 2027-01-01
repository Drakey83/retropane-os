//! The standby screen (R136; 2026-11-01).
//!
//! **What Windows Mobile does:** its backlight timeout dims the light after
//! a minute or so on battery, then a second timeout suspends the device;
//! nothing is shown in between. **Android and iOS:** the screen off, or on
//! phones with OLED an always-on clock lit pixel by pixel. **Ours:** the
//! X51v's panel is transflective (readable by room light with little
//! backlight), so after the idle time the backlight drops to
//! [`STANDBY_LIGHT`]% and the screen becomes a clock face, black but for
//! the time, the date and the battery, redrawn once a minute: an always-on
//! clock at a backlight's twentieth, the processor and the graphics engine
//! idle between minutes. Any key or touch wakes it, and the touch that
//! wakes is not also a tap on what lies under. **Why it wins:** WM's dim
//! screen shows the last app at a fraction of its light, useless and still
//! drawn; a dark face tells the time at a glance without a press, for
//! less power than WM's dim screen.

use super::{Action, Battery, Cmd, Frame, H, Rect, Shell, W};

/// The backlight while on standby, % (of the brightness scale).
pub const STANDBY_LIGHT: u8 = 5;
/// Idle this long on battery before standby (ms), a new device's
/// (Settings > Brightness & power sets it, R783).
pub const IDLE_BATTERY_MS: u32 = 60_000;
/// Idle this long on the dock's power before standby (ms), a new
/// device's: the dock is where it sits being looked at.
pub const IDLE_DOCKED_MS: u32 = 5 * 60_000;

/// The battery empty: its words lit this long (ms), then dark (the pick,
/// 2026-12-26, relayed; docs/design/empty-battery.md).
pub const EMPTY_LIT_MS: u32 = 10_000;
/// And this long again at a touch or a button in the dark.
pub const EMPTY_AGAIN_MS: u32 = 5_000;
/// The words themselves.
pub(crate) const EMPTY_WORDS: &str = "Battery empty: dock to charge";

/// The face's black, the same in both looks (a kept colour: alpha's low
/// nibble D, `rp_app::kit::kept`): standby is about less light, and the
/// light look's glass would light the whole panel.
const BACK: u32 = rp_app::kit::keep(0xFF00_0000);
/// The time's white, kept.
const TIME: u32 = rp_app::kit::keep(0xFFF0_F2F4);
/// The date's and battery's dim white, kept.
const DIM: u32 = rp_app::kit::keep(0xFF8C_96A0);
/// Every word's white where the panel shows its 8 colors: it takes a color's
/// top bit alone, so a gray is black there or white.
const LIT: u32 = rp_app::kit::keep(0xFFFF_FFFF);
/// The time's line on the face (its baseline).
const TIME_Y: u16 = 380;

/// How far the face moves from the middle at most, px each way (R1495, the
/// owner's pick 2026-12-30, A of `mockups/standby/clock-moves.png`).
///
/// The panel's data sheet (LCP-04006A, 13-5 (7)) wants no still picture for
/// over 5 minutes. **The usual saver** shifts by a dot or two, less than a
/// stroke, so a stroke's middle never goes dark. **Ours** takes 25 spots 8 px
/// apart in an order that leaves a stroke at once, with the minute's own
/// frame: no wake, no frame more.
pub(crate) const MOVES: u16 = 16;

/// The face's place in minute `m` of the day: px right and down of its
/// leftmost, topmost spot, 0 to twice [`MOVES`].
pub(crate) const fn spot(m: u16) -> (u16, u16) {
    let i = (m % 1440) * 7 % 25;
    (i % 5 * 8, i / 5 * 8)
}

/// The line of what plays: its baseline, the sides kept clear and the fade
/// a longer name ends in, px.
const NAME_Y: u16 = 500;
const NAME_SIDE: u16 = 32;
const NAME_FADE: u16 = 64;
/// The most bytes of a name kept.
pub(crate) const NAME: usize = 64;

/// An app under the face has its clock's tick this often at most (ms),
/// drawing nothing: what it does on it besides moving (Music asks once a
/// second whether its song has ended) goes on.
pub const HELD_TICK_MS: u32 = 1_000;

/// The standby state: its face is up, whatever lies under it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Standby {
    /// When the app under it last had its tick.
    pub ticked: u32,
    /// The minute last drawn (hour * 60 + minute).
    pub drawn: Option<u16>,
    /// The battery empty: its words lit until then (`None`: dark).
    pub lit: Option<u32>,
    /// Off by the power button: no light, and a touch doesn't wake it.
    pub off: bool,
}

impl Shell {
    /// Idle long enough for standby at `now_ms`: the time since the last
    /// input against the battery's idle time (the dock's when docked).
    pub(crate) fn standby_due(&self, now_ms: u32) -> bool {
        // (an alarm's card stays up, lit, until it is answered: R1182)
        if self.alarm_up() {
            return false;
        }
        // only with the battery read: the X51v itself (the emulator and
        // the PC's previews have no meter, and their screens are compared)
        let Some(b) = self.battery else {
            return false;
        };
        // the time Settings > Brightness & power sets (R783; never: no
        // standby at all); a minute at most with the battery empty
        let wait = self.system.power.idle_ms(b.docked);
        let wait = if self.battery_empty() {
            Some(wait.map_or(IDLE_BATTERY_MS, |w| w.min(IDLE_BATTERY_MS)))
        } else {
            wait
        };
        let Some(wait) = wait else {
            return false;
        };
        self.standby.is_none() && self.standby_ok && now_ms.wrapping_sub(self.last_input) >= wait
    }

    /// How long no touch and no button came (ms).
    #[must_use]
    pub fn untouched_ms(&self, now_ms: u32) -> u32 {
        now_ms.wrapping_sub(self.last_input)
    }

    /// Into standby now, where it is allowed and not up (a measuring run's
    /// call).
    pub fn stand_by(&mut self) {
        if self.standby.is_none() && self.standby_ok && !self.alarm_up() {
            self.enter_standby();
        }
    }

    /// Into standby: the face over everything, an open app too (kit 21,
    /// 2026-12-26; until then an app was only dimmed). The app is held
    /// ([`Self::held_tick`]), as it was at the first touch.
    pub(crate) fn enter_standby(&mut self) {
        // (no step is taken under the face: a page still arriving is in its
        // place when it goes, never shown part of the way)
        self.settle();
        self.menu_open = false;
        self.pressed = None;
        self.standby = Some(Standby {
            ticked: self.now,
            drawn: None,
            lit: None,
            off: false,
        });
        self.dirty(Rect::new(0, 0, W, H));
        if self.battery_empty() {
            self.empty_lit(EMPTY_LIT_MS);
        }
    }

    /// The tick of the open app's own clock under the face, when due: it is
    /// not drawn, so nothing it answers asks for a frame, only what it wants
    /// done is the caller's.
    pub(crate) fn held_tick(&mut self, now_ms: u32) -> Action {
        let due = self
            .prog_anim
            .is_some_and(|d| now_ms.wrapping_sub(d) < 1 << 31);
        let Some(s) = self.standby.as_mut() else {
            return Action::Nothing;
        };
        if !due
            || self.screen != super::Screen::Program
            || now_ms.wrapping_sub(s.ticked) < HELD_TICK_MS
        {
            return Action::Nothing;
        }
        s.ticked = now_ms;
        self.prog_anim = None;
        let was = (self.damaged, self.restated);
        let a = self.program_event(rp_app::Event::Tick);
        (self.damaged, self.restated) = was;
        if a == Action::Redraw {
            Action::Nothing
        } else {
            a
        }
    }

    /// The empty battery's words lit for `ms` from now.
    fn empty_lit(&mut self, ms: u32) {
        let until = self.now.wrapping_add(ms);
        let Some(s) = self.standby.as_mut() else {
            return;
        };
        s.lit = Some(until);
        // (nothing was drawn in the dark: the minute may be old)
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// A touch or a button on standby: whether it only lit the empty
    /// battery's words. In their light the next one wakes the OS as ever, so
    /// a gauge that says empty too early never locks anyone out.
    pub(crate) fn lights_words(&mut self) -> bool {
        let dark = self.words_dark();
        if dark {
            // (a button on a device put off: its words, as on any other)
            if let Some(s) = self.standby.as_mut() {
                s.off = false;
            }
            self.empty_lit(EMPTY_AGAIN_MS);
        }
        dark
    }

    /// The words' time over: dark.
    pub(crate) fn words_tick(&mut self, now_ms: u32) {
        if let Some(s) = self.standby.as_mut()
            && s.lit
                .is_some_and(|until| now_ms.wrapping_sub(until) < 1 << 31)
        {
            s.lit = None;
        }
    }

    /// Out of standby, everything as it was (the face's glyph keeps its own
    /// slot: [`crate::Shell::give_pics`]).
    pub(crate) fn leave_standby(&mut self) {
        self.light_off = false;
        if self.standby.take().is_some() {
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// An alarm, timer or reminder come up: out of standby (its card was
    /// under the face, its sound's next rings never came: R1182), and the
    /// idle time begins again, after which standby comes back as ever.
    pub(crate) fn wake_for_alert(&mut self) {
        self.leave_standby();
        self.last_input = self.now;
        // (the ring of pages takes every touch, and would hide the card)
        self.close_carousel();
    }

    /// The power button let go: the screen out at once.
    pub fn power_off(&mut self) {
        if self.standby.is_none() {
            self.enter_standby();
        }
        if let Some(s) = self.standby.as_mut() {
            s.off = true;
        }
    }

    /// Whether the panel can show the face in its 8 colors, about 2.6 mA less
    /// (the X51v, 2026-12-30; the owner's pick, B of
    /// `mockups/standby/clock-8-colors.png`): its words are then drawn for it.
    pub fn set_eight(&mut self, on: bool) {
        if core::mem::replace(&mut self.eight, on) == on {
            return;
        }
        // (the glyph's white differs: drawn again)
        if let Some((p, _)) = self.standby_sky.get() {
            self.standby_sky.set(Some((p, 0)));
        }
        if self.standby.is_some() {
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// The device on again from [`Shell::power_off`] (the power button, or
    /// an alarm ringing); the idle time starts afresh.
    pub fn power_on(&mut self) {
        self.last_input = self.now;
        self.leave_standby();
    }

    /// Back from a game: its player was there all the while, though no touch
    /// of it came this way. The idle time begins at the next tick, with the
    /// time that has gone by (the X51v's own log, 2026-12-30: the clock face
    /// up within 40 ms of the end of every game longer than a minute, and
    /// the lock was as due).
    pub fn back_from_game(&mut self) {
        self.played = true;
    }

    /// Whether the power button put the device off.
    #[must_use]
    pub fn is_off(&self) -> bool {
        self.standby.is_some_and(|s| s.off)
    }

    /// The power button held: the light out with everything still working
    /// (the panel reads by the room's light), or on again.
    pub fn toggle_light(&mut self) {
        self.last_input = self.now;
        self.light_off = !self.light_off;
    }

    /// Whether `e` wakes the device: off, only the program buttons (as
    /// Windows Mobile's do), never the D-pad or a touch in a pocket.
    pub(crate) fn wakes(&self, e: super::Input) -> bool {
        use super::{Input, Key};
        match e {
            Input::PenDown { .. } | Input::Raw { .. } | Input::PenUp { .. } => !self.is_off(),
            Input::Key(Key::Up | Key::Down | Key::Left | Key::Right | Key::Enter) => !self.is_off(),
            Input::Key(_) => true,
            _ => false,
        }
    }

    /// The shell's clock (ms), as the last tick or input set it.
    #[must_use]
    pub const fn now(&self) -> u32 {
        self.now
    }

    /// Whether the standby screen is up.
    #[must_use]
    pub const fn on_standby(&self) -> bool {
        self.standby.is_some()
    }

    /// The battery empty off the dock's power (its level 0).
    #[must_use]
    pub fn battery_empty(&self) -> bool {
        self.battery.is_some_and(|b| !b.docked && b.level == 0)
    }

    /// Running from the battery, off the dock's power (its reading known).
    #[must_use]
    pub fn on_battery(&self) -> bool {
        self.battery.is_some_and(|b| !b.docked)
    }

    /// The backlight level to set (%): off with the device off or the light
    /// put out by hand, off on standby with the battery empty once its words
    /// were lit, the standby level on standby, else the brightness chosen.
    #[must_use]
    pub fn backlight_level(&self) -> u8 {
        if self.light_off || self.light_off() {
            0
        } else if self.standby.is_some() {
            STANDBY_LIGHT.min(self.system().light_level)
        } else {
            self.system().light_level
        }
    }

    /// Whether nobody sees the screen: off by the power button, or standby
    /// on an empty battery, its words' time over. (Out by power held it still
    /// reads in daylight.)
    pub(crate) fn light_off(&self) -> bool {
        self.is_off() || self.words_dark()
    }

    /// Standby on an empty battery, its words' time over.
    fn words_dark(&self) -> bool {
        self.standby.is_some_and(|s| s.lit.is_none()) && self.battery_empty()
    }

    /// Standby allowed (the OS sets it off while something wants the screen
    /// lit: a call, a pairing, a test).
    pub fn allow_standby(&mut self, ok: bool) {
        self.standby_ok = ok;
        if !ok {
            self.leave_standby();
        }
    }

    /// The face's minute changed: its time redrawn (true).
    pub(crate) fn standby_tick(&mut self) -> bool {
        let t = self.time;
        let m = u16::from(t.hour) * 60 + u16::from(t.minute);
        if let Some(s) = self.standby.as_mut()
            && s.drawn != Some(m)
        {
            s.drawn = Some(m);
            self.dirty(Rect::new(0, 0, W, H));
            return true;
        }
        false
    }

    /// What plays, by name (empty: nothing does), for the face's line under
    /// the date (the pick, 2026-12-26). Whether it changed: only then is
    /// the line drawn again.
    pub fn set_playing(&mut self, name: &[u8]) -> bool {
        let n = rp_app::words::cut(name, NAME);
        let name = &name[..n];
        if self.playing.get(..usize::from(self.playing_n)) == Some(name) {
            return false;
        }
        self.playing[..n].copy_from_slice(name);
        self.playing_n = n as u8;
        if self.standby.is_some() {
            // (its own rows, wherever this minute has them)
            let y = NAME_Y - 30 - MOVES + self.face_at().1;
            self.dirty(Rect::new(0, y, W, 44));
        }
        true
    }

    /// The face's [`spot`], of the minute it was drawn for: a line drawn again
    /// alone (what plays) lands where the rest of it stands.
    fn face_at(&self) -> (u16, u16) {
        let t = self.time;
        let now = u16::from(t.hour) * 60 + u16::from(t.minute);
        spot(self.standby.and_then(|s| s.drawn).unwrap_or(now))
    }

    /// Words of the face, centred. For the panel's 8 colors white, and twice:
    /// a dot half covered is then three quarters lit, so the edge falls where
    /// a thin stroke keeps its whole width, not only its middle.
    fn face_words(
        &self,
        f: &mut Frame,
        r: Rect,
        y: u16,
        font: &'static super::Font,
        color: u32,
        text: &[u8],
    ) {
        let (color, times) = if self.eight { (LIT, 2) } else { (color, 1) };
        for _ in 0..times {
            self.centred(f, r, y, font, color, text);
        }
    }

    /// The line of what plays: centred, a name longer than its room fading
    /// out at the right.
    fn standby_name(&self, f: &mut Frame, all: Rect, down: u16) {
        let name = &self.playing[..usize::from(self.playing_n)];
        // (the empty battery's words are alone there)
        if name.is_empty() || self.battery_empty() {
            return;
        }
        let (ui, room) = (self.fonts.ui, W - 2 * NAME_SIDE);
        let (left, y) = (NAME_SIDE - MOVES + all.x, NAME_Y - MOVES + down);
        if ui.width(name) <= room {
            self.face_words(f, all, y, ui, DIM, name);
            return;
        }
        let n = rp_app::words::fit(ui, name, room);
        if self.eight {
            // (no gray to fade through: it ends with a whole letter)
            self.face_words(f, all, y, ui, DIM, name[..n].trim_ascii_end());
            return;
        }
        f.text(left, y, ui, DIM, &name[..n]);
        f.push(Cmd::HGradient {
            r: Rect::new(left + room - NAME_FADE, y - 30, NAME_FADE, 44),
            left: rp_app::kit::keep(0),
            right: BACK,
        });
    }

    /// The face: the weather (its outline glyph and the temperature) over
    /// the time, the time large in the middle, the date under it, the
    /// battery's level at the foot; black elsewhere. The look's own fonts
    /// (Modern's and Classic's). All of it moves a little each minute
    /// ([`spot`]).
    pub(crate) fn standby_scene(&self, f: &mut Frame) {
        let all = Rect::new(0, 0, W, H);
        // twice: a kept colour's alpha is 0xFD, a 1% veil over what lies
        // under; two leave 0.01%, black
        for _ in 0..2 {
            f.push(Cmd::Fill {
                r: all,
                color: BACK,
            });
        }
        let t = self.time;
        let (right, down) = self.face_at();
        let all = Rect::new(right, 0, W - 2 * MOVES, H);
        let at = |y: u16| y - MOVES + down;
        let now = self.region.time(t.hour, t.minute, true);
        self.face_words(f, all, at(TIME_Y), self.fonts.big, TIME, now.as_bytes());
        let mut buf = [0u8; 32];
        let date = super::date_line(&mut buf, t, true);
        self.face_words(f, all, at(TIME_Y + 40), self.fonts.label, DIM, date);
        self.standby_weather(f, all, down);
        self.standby_name(f, all, down);
        if self.battery_empty() {
            self.face_words(
                f,
                all,
                at(H - 40),
                self.fonts.ui,
                TIME,
                EMPTY_WORDS.as_bytes(),
            );
        } else if let Some(b) = self.battery {
            let mut line = [0u8; 24];
            let words = battery_words(&mut line, b);
            self.face_words(f, all, at(H - 40), self.fonts.ui, DIM, words);
        }
    }
}

impl Shell {
    /// The sky now and the temperature over the time, centred as a pair:
    /// the glyph at the left, the degrees at its right (only once a
    /// forecast or the station has given them).
    fn standby_weather(&self, f: &mut Frame, all: Rect, down: u16) {
        let live = self.smart_station();
        // a forecast come (or kept from the card), or the station: never
        // the built-in sample's weather passed off as the sky outside
        let known = self.came_at.is_some()
            || live.and_then(|n| n.temp).is_some()
            || self.wx.place != rp_weather::sample().place;
        if !known {
            return;
        }
        let icon = rp_weather::Icon::of(self.sky_now());
        // the face's own slot, taken as the store came (or again if the
        // store was cleared), its pixels redrawn when the sky changes
        let pic = self.app_pics.and_then(|pics| {
            let (p, id) = match self.standby_sky.get() {
                Some((p, id)) if pics.is_live(p) => (p, id),
                _ => (
                    pics.alloc(crate::standby_sky::SIDE, crate::standby_sky::SIDE)?,
                    0,
                ),
            };
            if id == icon.id() {
                return Some(p);
            }
            let p = pics.renew(p)?;
            let white = if self.eight { LIT } else { TIME };
            let drawn = crate::standby_sky::draw(pics, p, icon, white);
            self.standby_sky
                .set(Some((p, if drawn { icon.id() } else { 0 })));
            drawn.then_some(p)
        });
        let temp = live.and_then(|n| n.temp).unwrap_or(self.wx.now.temp);
        let digits = rp_weather::Line::new().num(self.region.degrees(temp));
        let (num, ui) = (self.fonts.num, self.fonts.ui);
        let side = crate::standby_sky::SIDE;
        // the glyph large, the degrees centred under it, the pair over the
        // time (2026-12-11)
        let top = 72 - MOVES + down;
        // 2026-12-24: the place's name centred over the glyph, cut to
        // the face's width
        let place = self.wx.place.as_bytes();
        let mut k = place.len();
        while k > 0 && ui.width(&place[..k]) > all.w - 32 {
            k -= 1;
        }
        self.face_words(f, all, top - 14, ui, DIM, place[..k].trim_ascii_end());
        if let Some(p) = pic {
            f.push(Cmd::Pic {
                x: all.x + (all.w - side) / 2,
                y: top as i16,
                pic: p,
            });
        }
        let tw = num.width(digits.as_bytes()) + ui.width(&[rp_weather::DEG]);
        let tx = all.x + all.w.saturating_sub(tw) / 2;
        let base = top + side + 46;
        let (color, times) = if self.eight { (LIT, 2) } else { (TIME, 1) };
        let dx = tx + num.width(digits.as_bytes());
        for _ in 0..times {
            f.text(tx, base, num, color, digits.as_bytes());
            f.text(dx, base - 22, ui, color, &[rp_weather::DEG]);
        }
    }
}

/// `83%` or `83%, charging` into `buf`.
fn battery_words(buf: &mut [u8; 24], b: Battery) -> &[u8] {
    let lv = b.level.min(100);
    let mut n = 0;
    if lv >= 100 {
        buf[..3].copy_from_slice(b"100");
        n = 3;
    } else {
        if lv >= 10 {
            buf[n] = b'0' + lv / 10;
            n += 1;
        }
        buf[n] = b'0' + lv % 10;
        n += 1;
    }
    buf[n] = b'%';
    n += 1;
    if b.docked {
        let s = b", charging";
        buf[n..n + s.len()].copy_from_slice(s);
        n += s.len();
    }
    &buf[..n]
}
