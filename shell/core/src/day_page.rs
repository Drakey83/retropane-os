//! A day's own page in Weather (R476, the pick A, 2026-12-25: a strip of
//! days with a graph): opened from a day tile on Today or a row of 10 Day.
//! The look is `r476-day-page-sheet.png`'s, made with the same kit parts at
//! the same places.
//!
//! Iterate, don't imitate (rule 0):
//! - **Their way.** iOS opens a sheet that builds a chart each time, asks
//!   for more as it goes, and closes to the list behind.
//! - **Ours.** The ten days' hours are held already
//!   ([`rp_weather::dayhours`], 1.1 KB), so a day, or the next, is one
//!   frame drawn from memory: tinted and filled rectangles on the kit's
//!   glass, no chart picture. It is a state of the Weather screen, not a
//!   new one: its opening, minimizing and Back are Weather's own.
//! - **Why it wins.** Nothing waits on a network, and nothing is loaded to
//!   show a day.

use rp_app::kit;
use rp_weather::dayhours::{self, DayHours};
use rp_weather::{Icon, Line, Temp, Wind, compass};

use super::weather_app::{HEAD, PAGE};
use super::{Cmd, DIM, Frame, Rect, Screen, Shell, TEXT, Target};

/// Chips on the strip.
pub(crate) const CHIPS: u8 = 5;
/// The last day.
const LAST: u8 = dayhours::DAYS as u8 - 1;
/// The page's parts, from the mock-up: the strip, the day, its hours, its
/// wind.
const STRIP: Rect = Rect::new(rp_app::MARGIN, kit::CONTENT.y, rp_app::WIDE, 40);
const DAY: Rect = Rect::new(rp_app::MARGIN, STRIP.y + 48, rp_app::WIDE, 160);
const HOURS: Rect = Rect::new(rp_app::MARGIN, DAY.y + DAY.h + 8, rp_app::WIDE, 142);
const WIND: Rect = Rect::new(
    rp_app::MARGIN,
    HOURS.y + HOURS.h + 8,
    rp_app::WIDE,
    kit::CONTENT.y + kit::CONTENT.h - (HOURS.y + HOURS.h + 8),
);
/// How long the hours are good for: the days ahead change slowly.
const GOOD_MS: u32 = 3 * 3600 * 1000;
/// After hours that didn't come, the next try.
const AGAIN_MS: u32 = 5 * 60 * 1000;

const NAMES: [&[u8]; 7] = [
    b"Monday",
    b"Tuesday",
    b"Wednesday",
    b"Thursday",
    b"Friday",
    b"Saturday",
    b"Sunday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The day page's state.
pub(crate) struct Days {
    /// The day open (0 today), if the page is.
    pub open: Option<u8>,
    /// The strip's first day.
    first: u8,
    /// The hours held.
    hours: DayHours,
    /// When they came or were last asked for in vain, and which.
    at: Option<(u32, bool)>,
    /// There is a way to the internet, as their reader last found it.
    online: bool,
}

impl Days {
    pub(crate) const NEW: Self = Self {
        open: None,
        first: 0,
        hours: DayHours::EMPTY,
        at: None,
        online: false,
    };
}

/// A sentence made in place (longer than a [`Line`]).
struct Words {
    b: [u8; 64],
    n: usize,
}

impl Words {
    fn put(&mut self, s: &[u8]) -> &mut Self {
        let k = s.len().min(self.b.len() - self.n);
        self.b[self.n..self.n + k].copy_from_slice(&s[..k]);
        self.n += k;
        self
    }

    fn of(s: &[u8]) -> Self {
        let mut w = Self { b: [0; 64], n: 0 };
        w.put(s);
        w
    }

    fn get(&self) -> &[u8] {
        &self.b[..self.n]
    }
}

impl Shell {
    /// The day open on Weather's day page (0 today).
    #[must_use]
    pub fn day_open(&self) -> Option<u8> {
        self.days.open.filter(|_| self.screen == Screen::Weather)
    }

    /// Weather up on one of its tabs (no day open over them).
    pub(crate) fn on_tabs(&self) -> bool {
        self.screen == Screen::Weather && self.days.open.is_none()
    }

    /// Opens day `k`'s page (10 Day under it: Back goes there).
    pub(crate) fn open_day(&mut self, k: u8) {
        let k = k.min(LAST);
        if self.tab != 2 {
            self.set_tab(2);
        }
        self.days.open = Some(k);
        // (opened on hours that didn't come: asked for again at once)
        self.days.at = self.days.at.filter(|a| a.1);
        // The day second on the strip, as the picture has Thursday.
        self.days.first = k.saturating_sub(1).min(LAST + 1 - CHIPS);
        self.scroll = super::motion::Scroll::new(0);
        self.place_menu = false;
        self.weather_menu = false;
        if !self.expanding {
            self.anim = (self.motion != super::weather_app::Motion::None && self.motion_allowed())
                .then_some(self.now);
        }
        if self.focus.is_some() {
            self.focus = Some(Target::Chip(k - self.days.first));
        }
        self.dirty(HEAD);
        self.dirty(PAGE);
    }

    /// Day `k` on the page already open: the strip moves only when the day
    /// would be at its edge with more beyond.
    pub(crate) fn turn_day(&mut self, k: u8) {
        let k = k.min(LAST);
        if self.days.open == Some(k) {
            return;
        }
        self.days.open = Some(k);
        if core::mem::take(&mut self.weather_menu) {
            self.dirty(Rect::new(0, 0, super::W, super::H));
            if self.focus.is_some() {
                self.focus = Some(Target::Chip(0));
            }
        }
        let first = self.days.first;
        self.days.first = if k <= first {
            k.saturating_sub(1)
        } else if k + 1 >= first + CHIPS {
            k + 2 - CHIPS
        } else {
            first
        }
        .min(LAST + 1 - CHIPS);
        if matches!(self.focus, Some(Target::Chip(_))) {
            self.focus = Some(Target::Chip(k - self.days.first));
        }
        self.dirty(HEAD);
        self.dirty(PAGE);
    }

    /// The day chip `i` stands for.
    pub(crate) fn chip_day(&self, i: u8) -> u8 {
        (self.days.first + i).min(LAST)
    }

    /// Chip `i`'s place.
    pub(crate) fn chip_rect(i: u8) -> Rect {
        kit::chip(STRIP, usize::from(CHIPS), usize::from(i))
    }

    /// The page closed, 10 Day under it again.
    pub(crate) fn close_day(&mut self) {
        let Some(k) = self.days.open.take() else {
            return;
        };
        self.scroll = super::motion::Scroll::new(super::weather_app::max_scroll(self.tab));
        self.anim = None;
        if self.focus.is_some() {
            self.focus = Some(Target::DayRow(k));
        }
        self.dirty(HEAD);
        self.dirty(PAGE);
    }

    /// Weather opened on day `k` (the previews').
    pub fn show_day(&mut self, k: u8) {
        self.open_weather_days();
        self.open_day(k);
    }

    /// The place shown, thousandths of a degree (the previews').
    #[must_use]
    pub fn place_at(&self) -> (i32, i32) {
        let p = self.wset.place();
        (p.lat, p.lon)
    }

    // ---- The hours ----

    /// The place whose hours the device should read now, thousandths of a
    /// degree: once a real forecast has come, and again when they are three
    /// hours old, another place's, or end before the forecast does (the
    /// place's midnight has passed since: its last day had none).
    #[must_use]
    pub fn day_hours_wanted(&self) -> Option<(i32, i32)> {
        // (no forecast yet: nothing to open)
        self.came_at?;
        let p = self.wset.place();
        let held = self.days.hours.holds(p.lat, p.lon);
        let whole = held && self.hours_of(LAST).is_some();
        match self.days.at {
            Some((at, came)) => {
                let good = if came && whole { GOOD_MS } else { AGAIN_MS };
                // (another place's: at once)
                let other = came && !held;
                other || self.now.wrapping_sub(at) >= good
            }
            None => true,
        }
        .then_some((p.lat, p.lon))
    }

    /// Whether there is a way to the internet for the hours: what the page
    /// says while it has none.
    pub fn day_hours_online(&mut self, on: bool) {
        if core::mem::replace(&mut self.days.online, on) != on && self.day_open().is_some() {
            self.dirty(PAGE);
        }
    }

    /// What the graph's place says without hours: never the internet's
    /// fault while there is one (finding 44).
    fn hours_wait(&self) -> &'static [u8] {
        match (self.days.online, self.days.at) {
            (false, _) => b"The hours come with the internet",
            (true, Some((_, false))) => b"The hours didn't come. Asking again soon",
            (true, _) => b"Getting the hours...",
        }
    }

    /// The hours read (or not to be had).
    pub fn day_hours(&mut self, h: Option<&DayHours>) {
        self.days.at = Some((self.now, h.is_some()));
        if let Some(h) = h {
            self.days.hours = *h;
        }
        if self.day_open().is_some() {
            self.dirty(HEAD);
            self.dirty(PAGE);
        }
    }

    /// The hours the card kept, shown until newer ones come: `false` if
    /// they aren't the place's.
    pub fn day_hours_kept(&mut self, h: &DayHours) -> bool {
        let p = self.wset.place();
        let ours = h.holds(p.lat, p.lon);
        if ours {
            self.days.hours = *h;
        }
        ours
    }

    /// Day `k`'s hours and its date.
    fn hours_of(&self, k: u8) -> Option<(&dayhours::Day, i32)> {
        let p = self.wset.place();
        let d = self.wx.days.get(usize::from(k))?;
        self.days
            .hours
            .day(usize::from(k), d.weekday)
            .filter(|_| self.days.hours.holds(p.lat, p.lon))
    }

    // ---- The page ----

    /// An hour by name: "noon", "midnight", "5 PM", "17:00".
    fn hour_name(&self, h: u8) -> Line {
        match h % 24 {
            12 if self.region.clock12 => Line::new().push(b"noon"),
            0 if self.region.clock12 => Line::new().push(b"midnight"),
            h => self.region.time(h, 0, false),
        }
    }

    /// The day in words, else its sky.
    fn day_words(&self, k: u8) -> Words {
        let sky = self.wx.days[usize::from(k)].sky;
        let Some((a, b, i)) = self.hours_of(k).and_then(|(d, _)| d.wet()) else {
            return Words::of(Icon::of(sky).words().as_bytes());
        };
        let mut w = Words::of(dayhours::falls(i));
        match (a, b) {
            (0, 24) => {
                w.put(b" all day");
            }
            (0, b) => {
                w.put(b" until ").put(self.hour_name(b).as_bytes());
            }
            (a, 24) => {
                w.put(b" from ").put(self.hour_name(a).as_bytes());
            }
            (a, b) => {
                w.put(b" from ").put(self.hour_name(a).as_bytes());
                w.put(b" to ").put(self.hour_name(b).as_bytes());
            }
        }
        w
    }

    /// The band: the day's name, the place and the day in words.
    pub(crate) fn day_band(&self, f: &mut Frame, cx: &rp_app::Ctx, k: u8, y: i32) {
        let d = &self.wx.days[usize::from(k)];
        let words = self.day_words(k);
        let mut live = Words::of(self.wx.place.as_bytes());
        live.put(super::weather_app::SEP);
        let at = live.n;
        live.put(words.get());
        // (a sentence's first letter is small after the dot)
        if let Some(c) = live.b.get_mut(at) {
            c.make_ascii_lowercase();
        }
        kit::large_title_at(
            f,
            cx,
            y,
            NAMES[usize::from(d.weekday.min(6))],
            live.get(),
            kit::tint::WEATHER,
        );
    }

    /// The page under the band.
    pub(crate) fn day_page(&self, f: &mut Frame, cx: &rp_app::Ctx, k: u8) {
        let (ui, label, title) = (cx.fonts.ui, cx.fonts.label, cx.fonts.title);
        let c = kit::tint::WEATHER;
        let up = self.view_off();
        let to = |v: u16| (i32::from(v) - up).max(0) as u16;
        let at = |r: Rect| Rect::new(r.x, to(r.y), r.w, r.h);
        let rg = &self.region;
        let day = &self.wx.days[usize::from(k)];
        let held = self.hours_of(k);
        let icon = Icon::of(day.sky);

        // The strip of days.
        let mut names: [&[u8]; CHIPS as usize] = [b""; CHIPS as usize];
        for (i, n) in names.iter_mut().enumerate() {
            let d = &self.wx.days[usize::from(self.chip_day(i as u8))];
            *n = &NAMES[usize::from(d.weekday.min(6))][..3];
        }
        let chosen = usize::from(k.saturating_sub(self.days.first));
        kit::chips(f, cx, at(STRIP), &names, chosen, c);

        // The day.
        let r = at(DAY);
        let mut head = Words::of(NAMES[usize::from(day.weekday.min(6))]);
        if let Some((_, date)) = held {
            let (_, m, d) = dayhours::date(date);
            let month = MONTHS[usize::from(m.clamp(1, 12) - 1)].as_bytes();
            let d = Line::new().num(i32::from(d));
            head.put(b", ");
            if rg.month_first {
                head.put(month).put(b" ").put(d.as_bytes());
            } else {
                head.put(d.as_bytes()).put(b" ").put(month);
            }
        }
        head.b.make_ascii_uppercase();
        kit::card(f, cx, r, head.get(), c);
        let i = usize::from(icon.id() - 1);
        if let Some(pic) = self.icons.mid[i].or(self.icons.card[i]) {
            f.push(Cmd::Pic {
                x: r.right() - 92 - pic.w / 2,
                y: (r.y + 80).cast_signed() - (pic.h / 2).cast_signed(),
                pic,
            });
        }
        let hl = Line::new()
            .push(b"High ")
            .push(rg.temp(day.high).as_bytes())
            .push(b"  Low ")
            .push(rg.temp(day.low).as_bytes());
        kit::text(f, r.x + 16, r.y + 66, title, TEXT, hl.as_bytes());
        kit::text(f, r.x + 16, r.y + 94, ui, TEXT, self.day_words(k).get());
        if let Some((up, down)) = held.and_then(|(d, _)| d.sun) {
            let t = |m: u16| rg.time((m / 60) as u8, (m % 60) as u8, true);
            let mut w = Words::of(b"Sunrise ");
            w.put(t(up).as_bytes());
            kit::text(f, r.x + 16, r.y + 121, ui, DIM, w.get());
            let mut w = Words::of(b"Sunset ");
            w.put(t(down).as_bytes());
            kit::text(f, r.x + 16, r.y + 146, ui, DIM, w.get());
        }

        // Its hours.
        let g = at(HOURS);
        kit::card(f, cx, g, b"HOURS", c);
        let snow = dayhours::snows(icon);
        let mut l = Words::of(if snow { b"SNOW " } else { b"RAIN " });
        l.put(Line::new().num(i32::from(day.precip)).as_bytes())
            .put(b"%");
        if let Some((d, _)) = held
            && !snow
            && d.rain > 0
        {
            l.put(b"  ").put(self.rain_amount(d.rain).as_bytes());
        }
        kit::right(f, g.x + g.w - 16, g.y + 22, label, DIM, l.get());
        let Some((d, _)) = held else {
            kit::text(f, g.x + 16, g.y + 96, ui, DIM, self.hours_wait());
            return;
        };
        self.day_graph(f, cx, g, d);
        let w = at(WIND);
        kit::panel(f, cx, w);
        kit::text(f, w.x + 16, w.y + 32, ui, TEXT, b"Wind");
        let unit: &[u8] = match rg.wind {
            Wind::Mph => b" mph",
            Wind::Kmh => b" km/h",
            Wind::Ms => b" m/s",
        };
        let mut l = Words::of(compass(d.from));
        l.put(b" ")
            .put(Line::new().num(rg.wind_speed(d.wind)).as_bytes())
            .put(unit)
            .put(b", gusts ")
            .put(Line::new().num(rg.wind_speed(d.gust)).as_bytes());
        kit::right(f, w.x + w.w - 16, w.y + 32, ui, DIM, l.get());
    }

    /// A day's rain: "0.4 IN", "0.04 IN", "10 MM".
    fn rain_amount(&self, mm10: u16) -> Line {
        if self.region.temp == Temp::C {
            return if mm10 < 10 {
                Line::new().push(b"0.").num(i32::from(mm10))
            } else {
                Line::new().num((i32::from(mm10) + 5) / 10)
            }
            .push(b" MM");
        }
        // Hundredths of an inch; tenths from a tenth up.
        let h = (i32::from(mm10) * 100 + 127) / 254;
        let l = Line::new();
        if h < 10 {
            l.push(b"0.0").num(h.max(1))
        } else {
            let t = (h + 5) / 10;
            l.num(t / 10).push(b".").num(t % 10)
        }
        .push(b" IN")
    }

    /// The hours as the picture has them: the temperature as a line over
    /// the chance of rain as bars, midnight to midnight, an icon and a time
    /// every six hours.
    #[inline(never)]
    fn day_graph(&self, f: &mut Frame, cx: &rp_app::Ctx, g: Rect, d: &dayhours::Day) {
        const H: i32 = 42;
        let (x0, step) = (g.x + 16, (g.w - 32) / 23);
        let top = i32::from(g.y) + 70;
        let (lo, hi) = d.range();
        // (the picture's two degrees of room over and under, in tenths of C)
        let (lo, hi) = (i32::from(lo) - 11, i32::from(hi) + 11);
        let y = |t: i16| top + H - (i32::from(t) - lo) * H / (hi - lo);
        for h in 0..24usize {
            let x = x0 + h as u16 * step;
            let bar = u16::from(d.chance[h]) * 26 / 100;
            if bar > 0 {
                f.push(Cmd::Tint {
                    r: Rect::new(x, g.y + g.h - 30 - bar, step - 3, bar),
                    color: kit::alpha(kit::FOCUS, 0x90),
                });
            }
            if let Some(&n) = d.temp.get(h + 1) {
                let (a, b) = (y(d.temp[h]), y(n));
                for i in 0..3 {
                    f.push(Cmd::Fill {
                        r: Rect::new(
                            x + i as u16 * step / 3,
                            (a + (b - a) * (2 * i + 1) / 6) as u16,
                            step / 3 + 1,
                            3,
                        ),
                        color: kit::AMBER,
                    });
                }
            }
        }
        for h in [0u8, 6, 12, 18] {
            let x = x0 + u16::from(h) * step;
            let id = usize::from(d.icon[usize::from(h)].max(1) - 1);
            if let Some(pic) = self.icons.row.get(id).copied().flatten() {
                f.push(Cmd::Pic {
                    x,
                    y: (g.y + 26).cast_signed(),
                    pic,
                });
            }
            let t = if h == 12 && self.region.clock12 {
                Line::new().push(b"Noon")
            } else {
                self.region.time(h, 0, false)
            };
            kit::text(f, x, g.y + g.h - 10, cx.fonts.label, DIM, t.as_bytes());
        }
    }
}
