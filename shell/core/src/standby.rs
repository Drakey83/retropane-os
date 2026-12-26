//! The standby screen (R136; the owner 2026-11-01: "dim the screen and
//! make a clock show up whenever the pda has been on for a while").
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

use super::{Battery, Cmd, Frame, H, Rect, Shell, W};

/// The backlight while on standby, % (of the brightness scale).
pub const STANDBY_LIGHT: u8 = 5;
/// Idle this long on battery before standby (ms), a new device's
/// (Settings > Brightness & power sets it, R783).
pub const IDLE_BATTERY_MS: u32 = 60_000;
/// Idle this long on the dock's power before standby (ms), a new
/// device's: the dock is where it sits being looked at.
pub const IDLE_DOCKED_MS: u32 = 5 * 60_000;

/// The face's black, the same in both looks (a kept colour: alpha's low
/// nibble D, `rp_app::kit::kept`): standby is about less light, and the
/// light look's glass would light the whole panel.
const BACK: u32 = rp_app::kit::keep(0xFF00_0000);
/// The time's white, kept.
const TIME: u32 = rp_app::kit::keep(0xFFF0_F2F4);
/// The date's and battery's dim white, kept.
const DIM: u32 = rp_app::kit::keep(0xFF8C_96A0);
/// The time's line on the face (its baseline).
const TIME_Y: u16 = 380;

/// The standby state.
#[derive(Clone, Copy, Debug, Default)]
pub struct Standby {
    /// The face up (else only dimmed: an app open).
    pub face: bool,
    /// The minute last drawn (hour * 60 + minute).
    pub drawn: Option<u16>,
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
        // standby at all)
        let Some(wait) = self.system.power.idle_ms(b.docked) else {
            return false;
        };
        self.standby.is_none() && self.standby_ok && now_ms.wrapping_sub(self.last_input) >= wait
    }

    /// Into standby: the face over everything when no app is open; with
    /// one, only the light dimmed (its window stays its own).
    pub(crate) fn enter_standby(&mut self) {
        let face = self.screen != super::Screen::Program;
        self.menu_open = false;
        self.pressed = None;
        self.standby = Some(Standby { face, drawn: None });
        if face {
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// Out of standby, everything as it was (the face's glyph keeps its own
    /// slot: [`crate::Shell::give_pics`]).
    pub(crate) fn leave_standby(&mut self) {
        if let Some(s) = self.standby.take()
            && s.face
        {
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// An alarm, timer or reminder come up: out of standby, face or dimmed
    /// (its card was under the face, its sound's next rings never came:
    /// R1182), and the idle time begins again, after which standby comes
    /// back as ever.
    pub(crate) fn wake_for_alert(&mut self) {
        self.leave_standby();
        self.last_input = self.now;
        // (the ring of pages takes every touch, and would hide the card)
        self.close_carousel();
    }

    /// The shell's clock (ms), as the last tick or input set it.
    #[must_use]
    pub const fn now(&self) -> u32 {
        self.now
    }

    /// Whether the standby screen is up (the face, or the light dimmed).
    #[must_use]
    pub const fn on_standby(&self) -> bool {
        self.standby.is_some()
    }

    /// The battery empty off the dock's power (its level 0).
    #[must_use]
    pub fn battery_empty(&self) -> bool {
        self.battery.is_some_and(|b| !b.docked && b.level == 0)
    }

    /// The backlight level to set (%): off on standby with the battery
    /// empty, the standby level on standby, else the brightness chosen.
    #[must_use]
    pub fn backlight_level(&self) -> u8 {
        if self.light_off() {
            0
        } else if self.standby.is_some() {
            STANDBY_LIGHT.min(self.system().light_level)
        } else {
            self.system().light_level
        }
    }

    /// Whether the light is off: standby on an empty battery.
    pub(crate) fn light_off(&self) -> bool {
        self.standby.is_some() && self.battery_empty()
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
            && s.face
            && s.drawn != Some(m)
        {
            s.drawn = Some(m);
            self.dirty(Rect::new(0, 0, W, H));
            return true;
        }
        false
    }

    /// The face: the weather (its outline glyph and the temperature) over
    /// the time, the time large in the middle, the date under it, the
    /// battery's level at the foot; black elsewhere. The look's own fonts
    /// (Modern's and Classic's).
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
        let now = self.region.time(t.hour, t.minute, true);
        self.centred(f, all, TIME_Y, self.fonts.big, TIME, now.as_bytes());
        let mut buf = [0u8; 32];
        let date = super::date_line(&mut buf, t, true);
        self.centred(f, all, TIME_Y + 40, self.fonts.label, DIM, date);
        self.standby_weather(f);
        if self.battery_empty() {
            self.centred(
                f,
                all,
                H - 40,
                self.fonts.ui,
                TIME,
                b"Battery empty: dock to charge",
            );
        } else if let Some(b) = self.battery {
            let mut line = [0u8; 24];
            let words = battery_words(&mut line, b);
            self.centred(f, all, H - 40, self.fonts.ui, DIM, words);
        }
    }
}

impl Shell {
    /// The sky now and the temperature over the time, centred as a pair:
    /// the glyph at the left, the degrees at its right (only once a
    /// forecast or the station has given them).
    fn standby_weather(&self, f: &mut Frame) {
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
            let drawn = crate::standby_sky::draw(pics, p, icon, TIME);
            self.standby_sky
                .set(Some((p, if drawn { icon.id() } else { 0 })));
            drawn.then_some(p)
        });
        let temp = live.and_then(|n| n.temp).unwrap_or(self.wx.now.temp);
        let digits = rp_weather::Line::new().num(self.region.degrees(temp));
        let (num, ui) = (self.fonts.num, self.fonts.ui);
        let side = crate::standby_sky::SIDE;
        // the glyph large, the degrees centred under it, the pair over the
        // time (the owner, 2026-12-11: "the temperaure undeneath the icon")
        let top = 72;
        // the owner, 2026-12-24: "the low power mode to say the weather
        // location above there it shows the weather icon": the place's
        // name centred over the glyph, cut to the face's width
        let place = self.wx.place.as_bytes();
        let mut k = place.len();
        while k > 0 && ui.width(&place[..k]) > W - 32 {
            k -= 1;
        }
        let all = Rect::new(0, 0, W, H);
        self.centred(
            f,
            all,
            top as u16 - 14,
            ui,
            DIM,
            place[..k].trim_ascii_end(),
        );
        if let Some(p) = pic {
            f.push(Cmd::Pic {
                x: (W - side) / 2,
                y: top,
                pic: p,
            });
        }
        let tw = num.width(digits.as_bytes()) + ui.width(&[rp_weather::DEG]);
        let tx = W.saturating_sub(tw) / 2;
        let base = top as u16 + side + 46;
        f.text(tx, base, num, TIME, digits.as_bytes());
        let dx = tx + num.width(digits.as_bytes());
        f.text(dx, base - 22, ui, TIME, &[rp_weather::DEG]);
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
