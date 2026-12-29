//! Your station's gauges on Weather's Now page (R157; 2026-10-31). N1's
//! cards showed the station's readings as words over a bar; these are
//! the instruments.
//!
//! **Rule 0.** Tempest's app shows its gauges on its own scrolling page
//! only; phones show a "local station" tile of words at most; Windows
//! Mobile had nothing. Ours puts the instruments on the forecast's own
//! page, all in view without scrolling, on the dials the Station screen
//! already paints at start: no new picture, no RAM, and a reading that
//! moves redraws a marker, not a dial. Each one opens its own chart.
//!
//! The pick, 2026-12-25 (A of three, `r157-gauges.png`; B first, then A):
//! wind, pressure and UV, each dial its own card, over rain, lightning,
//! humidity and the sun's next turn, in the 206 rows under the big panel.

use rp_draw::{Argb, Font, Frame, Rect};
use rp_weather::Line;
use rp_weather::tempest::StationNow;

use super::chart::Reading;
use super::station::{self, Dial};
use super::weather_app::{CARD_Y, PANEL_Y};
use super::{DIM, H, Shell, TEXT};

/// A field on Now: where it is, and the reading its chart shows.
pub(crate) type Slot = (Rect, Reading);
/// The big panel, three dials, four readings.
pub(crate) const SLOTS: usize = 8;

/// The rows under the big panel.
const TOP: u16 = CARD_Y;
/// What they end at: the page's last 8 rows stay clear.
pub(crate) const END: u16 = TOP + 206;

/// The first dial's card, and the first reading's under it: none that a
/// dial already shows.
const DIAL: Rect = Rect::new(16, TOP, 144, 126);
const SMALL: Rect = Rect::new(16, TOP + 134, 106, 72);

impl Shell {
    /// Now's fields with a station live, in tapping order, unscrolled.
    pub(crate) const fn now_slots() -> [Slot; SLOTS] {
        const fn dial(k: u16) -> Rect {
            Rect::new(DIAL.x + k * 152, DIAL.y, DIAL.w, DIAL.h)
        }
        const fn small(k: u16) -> Rect {
            Rect::new(SMALL.x + k * 114, SMALL.y, SMALL.w, SMALL.h)
        }
        [
            (Rect::new(16, PANEL_Y, 448, 206), Reading::Temp),
            (dial(0), Reading::Wind),
            (dial(1), Reading::Pressure),
            (dial(2), Reading::Uv),
            (small(0), Reading::Rain),
            (small(1), Reading::Lightning),
            (small(2), Reading::Humidity),
            (small(3), Reading::Sun),
        ]
    }

    /// The gauges and the readings under them, from the station's `n`.
    pub(crate) fn now_gauges(&self, f: &mut Frame, n: &StationNow) {
        for (k, &(r, what)) in Self::now_slots().iter().enumerate().skip(1) {
            let (x, y) = (r.x + self.slide(1 + k as u32), self.sy(r.y));
            // (scrolled off either end: nothing of it to draw)
            if y + i32::from(r.h) <= 0 || y >= i32::from(H) {
                continue;
            }
            self.glass_at(f, x, y, r.w, r.h);
            match what {
                Reading::Wind => self.wind_dial(f, x, y, r.w, n),
                Reading::Pressure => self.pressure_dial(f, x, y, r.w, n),
                Reading::Uv => self.uv_dial(f, x, y, r.w, n),
                _ => self.small_reading(f, x, y, r.w, what, n),
            }
        }
    }

    /// `t` centered in `w` from `x`, its baseline at a scrolled `y`.
    #[allow(clippy::too_many_arguments)]
    fn mid(f: &mut Frame, x: u16, y: i32, w: u16, font: &'static Font, c: Argb, t: &[u8]) {
        let left = x + w.saturating_sub(font.width(t)) / 2;
        Self::text_at(f, left, y, font, c, t);
    }

    /// The wind: the compass, the speed and unit in its middle, the
    /// marker where it comes from; the direction in the name, the gusts
    /// under the speed.
    fn wind_dial(&self, f: &mut Frame, x: u16, y: i32, w: u16, n: &StationNow) {
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let rg = &self.region;
        let unit: &[u8] = match rg.wind {
            rp_weather::Wind::Mph => b"mph",
            rp_weather::Wind::Kmh => b"km/h",
            rp_weather::Wind::Ms => b"m/s",
        };
        let speed = n.wind.map_or(Line::new().push(b"--"), |v| {
            Line::new().num(rg.wind_speed(v))
        });
        let from = n.wind_from.map_or(&b""[..], rp_weather::compass);
        let ring = station::RING;
        let head = Line::new().push(b"WIND ").push(from);
        Self::mid(f, x, y + 20, w, label, DIM, head.as_bytes());
        let (rx, ry) = (x + (w - ring) / 2, y + 27);
        self.dial(f, Dial::Ring, i32::from(rx), ry);
        let c = i32::from(ring) / 2;
        // (with its unit where the ring has the room: "100 km/h" hasn't)
        let whole = speed.push(b" ").push(unit);
        let v = if ui.width(whole.as_bytes()) + 24 <= ring {
            whole
        } else {
            speed
        };
        Self::mid(f, rx, ry + c + 3, ring, ui, TEXT, v.as_bytes());
        let under = n.gust.map_or(Line::new().push(unit), |g| {
            Line::new().push(b"to ").num(rg.wind_speed(g))
        });
        Self::mid(f, rx, ry + c + 21, ring, label, DIM, under.as_bytes());
        if let Some(d) = n.wind_from {
            let (dx, dy) = station::on_ring(d, station::RING_R);
            self.marker(f, Dial::Dot, i32::from(rx) + c + dx, ry + c + dy);
        }
    }

    /// A half-circle gauge in a card `w` wide: its name, the marker at
    /// `at` (0-1024), the value inside the arc, a word under it.
    #[allow(clippy::too_many_arguments)]
    fn arc_dial(
        &self,
        f: &mut Frame,
        (x, y, w): (u16, i32, u16),
        d: Dial,
        name: &[u8],
        at: Option<u32>,
        value: &[u8],
        word: &[u8],
    ) {
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        Self::mid(f, x, y + 20, w, label, DIM, name);
        let gx = x + (w - station::GAUGE_W) / 2;
        let gy = y + 34;
        self.dial(f, d, i32::from(gx), gy);
        if let Some(t) = at {
            let (dx, dy) = station::on_arc(t, station::GAUGE_R);
            self.marker(
                f,
                Dial::Dot,
                i32::from(gx + station::GAUGE_W / 2) + dx,
                gy + i32::from(station::GAUGE_H) + dy,
            );
        }
        Self::mid(f, x, gy + 58, w, ui, TEXT, value);
        Self::mid(f, x, gy + 82, w, label, DIM, word);
    }

    fn pressure_dial(&self, f: &mut Frame, x: u16, y: i32, w: u16, n: &StationNow) {
        let us = self.region.temp == rp_weather::Temp::F;
        // 950 to 1050 mb, as the Station screen's.
        let at = n
            .pressure
            .map(|p| (u32::from(p).clamp(9500, 10_500) - 9500) * 1024 / 1000);
        // The number alone fits inside the arc; its unit goes under it.
        let full = n
            .pressure
            .map_or(Line::new().push(b"--"), |p| station::pressure_line(p, us));
        let b = full.as_bytes();
        let cut = b.iter().position(|&c| c == b' ').unwrap_or(b.len());
        let trend = station::trend_word(n.trend);
        let word = Line::new()
            .push(if us { b"in" } else { b"mb" })
            .push(if trend.is_empty() { b"" } else { b", " })
            .push(trend);
        self.arc_dial(
            f,
            (x, y, w),
            Dial::Gauge,
            b"PRESSURE",
            at,
            &b[..cut],
            word.as_bytes(),
        );
    }

    fn uv_dial(&self, f: &mut Frame, x: u16, y: i32, w: u16, n: &StationNow) {
        let at = n.uv.map(|u| u32::from(u.min(11)) * 1024 / 11);
        let v =
            n.uv.map_or(Line::new().push(b"--"), |u| Line::new().num(i32::from(u)));
        self.arc_dial(
            f,
            (x, y, w),
            Dial::Uv,
            b"UV",
            at,
            v.as_bytes(),
            station::uv_word(n.uv),
        );
    }

    /// A reading in words: its name, its value and a word under it.
    fn small_reading(&self, f: &mut Frame, x: u16, y: i32, w: u16, what: Reading, n: &StationNow) {
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let us = self.region.temp == rp_weather::Temp::F;
        let dash = Line::new().push(b"--");
        let struck = n.strikes_3h.is_some_and(|c| c > 0);
        let (name, value, word, color): (&[u8], Line, Line, Argb) = match what {
            Reading::Rain => (
                b"RAIN",
                n.rain_today.map_or(dash, |r| station::rain_line(r, us)),
                Line::new().push(b"today"),
                DIM,
            ),
            Reading::Lightning => (
                b"LIGHTNING",
                n.strikes_3h.map_or(dash, |c| Line::new().num(i32::from(c))),
                match n.strike_km.filter(|_| struck) {
                    Some(km) => Line::new()
                        .push(b"last ")
                        .push(station::km_line(km, us).as_bytes()),
                    None => Line::new().push(b"none in 3 h"),
                },
                match struck {
                    // (the picked amber on the approved glass)
                    true if self.light() || self.glass.approved(false) => station::BOLT,
                    true => station::BOLT_CLEAR,
                    false => DIM,
                },
            ),
            Reading::Humidity => (
                b"HUMIDITY",
                n.humidity
                    .map_or(dash, |h| Line::new().num(i32::from(h)).push(b"%")),
                n.dew.map_or(Line::new(), |d| {
                    Line::new()
                        .push(b"dew ")
                        .push(self.region.temp(d).as_bytes())
                }),
                DIM,
            ),
            _ => {
                // The sun's next turn: its setting, or its rising after it.
                let now = u16::from(self.time.hour) * 60 + u16::from(self.time.minute);
                let (rise, set) = self.wx.sun;
                let (name, m): (&[u8], u16) = if (rise..set).contains(&now) {
                    (b"SUNSET", set)
                } else {
                    (b"SUNRISE", rise)
                };
                let at = self.region.time((m / 60) as u8, (m % 60) as u8, true);
                (name, at, Line::new(), DIM)
            }
        };
        Self::mid(f, x, y + 20, w, label, color, name);
        Self::mid(f, x, y + 44, w, ui, TEXT, value.as_bytes());
        Self::mid(f, x, y + 63, w, label, DIM, word.as_bytes());
    }
}
