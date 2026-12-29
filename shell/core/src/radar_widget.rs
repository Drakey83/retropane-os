//! The Radar widget's side of the shell (R1146, look C): Radar's own map
//! and rain lent to the desktop, a picture at a time.
//!
//! Iterate, don't imitate (rule 0): a phone's radar widget is a picture a
//! server drew, asked for again each time, or the whole weather app kept
//! running for it. Ours is Radar itself: the map kept on the card, the rain
//! Radar already has, composed once into the one picture the widget keeps.
//! At rest nothing of the radar's 5.6 MB is held; the hour is fetched only
//! on Play (a frame's ~11 KB once), held while its page is up, and given
//! back as the page is left.
//!
//! The desktop asks as it asks for its files ([`ASK`]): "back hour", how
//! many frames before the newest and whether the hour is wanted; off when
//! its page is left. It is answered at once, with a picture or with what is
//! waited for ([`Said`]).

use super::weather_net::Ask;
use super::{Screen, Shell};

/// The desktop's question.
pub const ASK: &[u8] = b"CARDRADAR";
/// An hour's frames, ten minutes apart, its two ends counted.
pub const HOUR: u8 = 7;

/// What the widget has of the radar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Widget {
    /// Nothing: Radar's memory is not held for it.
    #[default]
    Off,
    /// The newest frame, until it is shown.
    Newest,
    /// The last hour, until its page is left.
    Hour,
}

/// What a question is answered with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Said {
    /// Still coming: this many of the frames wanted are in.
    Wait(u8),
    /// The map with the rain over it.
    Rain {
        /// Radar's number of the frame.
        f: u8,
        /// The minute of the day here it is of.
        minute: u16,
        /// How many frames there are to go through.
        n: u8,
    },
    /// The map alone: no rain can be had now.
    Dry,
    /// Neither.
    None,
}

impl Shell {
    /// Whether Radar's page is up.
    pub(crate) fn radar_tab(&self) -> bool {
        self.screen == Screen::Weather && self.tab == super::weather_app::RADAR
    }

    /// Whether anything shows the radar: its page, or the widget.
    #[must_use]
    pub fn radar_up(&self) -> bool {
        self.radar_tab() || self.radar_widget != Widget::Off
    }

    /// Radar's memory is held for the widget alone.
    #[must_use]
    pub fn radar_for_widget(&self) -> bool {
        !self.radar_tab() && self.radar_widget != Widget::Off
    }

    /// The frames wanted now, a bit each: all for Radar's page.
    pub(crate) fn radar_wanted(&self) -> u16 {
        let all = (1u16 << self.radar_n) - 1;
        let last = match self.radar_widget {
            _ if self.radar_tab() => return all,
            Widget::Hour => HOUR,
            _ => 1,
        };
        all & !((1u16 << self.radar_n.saturating_sub(last)) - 1)
    }

    /// The widget's question `words`, and what it is answered with. The
    /// device composes the picture, then says so ([`Self::radar_widget_got`]).
    pub fn radar_widget_asked(&mut self, words: &[u8]) -> Said {
        let mut w = words.split(|&c| c == b' ');
        let back = w
            .next()
            .and_then(|b| core::str::from_utf8(b).ok()?.parse::<u8>().ok());
        let Some(back) = back else {
            self.radar_widget_off();
            return Said::None;
        };
        self.radar_asks = true;
        let hour = w.next() == Some(b"1");
        let was = self.radar_widget;
        if was == Widget::Off && self.radar_for.is_none() {
            self.radar_by_widget = true;
        }
        if hour || was == Widget::Off {
            self.radar_widget = if hour { Widget::Hour } else { Widget::Newest };
        }
        if was != self.radar_widget && self.radar_n > 0 {
            self.next_radar_frame();
        }
        let map = self.radar_map;
        // (asked for by the next tick, if they are not here or too old)
        let p = self.wset.place();
        if self.radar_offline || (self.radar_for.is_some() && self.radar_n == 0 && self.idle()) {
            return if map { Said::Dry } else { Said::None };
        }
        if !map || self.radar_for != Some((p.lat, p.lon)) || self.radar_n == 0 {
            return Said::Wait(0);
        }
        let want = self.radar_wanted();
        let n = want.count_ones() as u8;
        let f = self.radar_n - 1 - back.min(n - 1);
        let done = self.radar_have | self.radar_lost;
        if done & want != want && (hour || done & 1 << f == 0) {
            return Said::Wait((done & want).count_ones() as u8);
        }
        if self.radar_have & 1 << f == 0 {
            return Said::Dry;
        }
        Said::Rain {
            f,
            minute: (i64::from(self.radar_times[usize::from(f)]) / 60 + i64::from(self.utc_offset))
                .rem_euclid(1440) as u16,
            n,
        }
    }

    /// Neither the frames' list nor a frame is asked for.
    fn idle(&self) -> bool {
        !(self.wants(Ask::Frames) || self.asking == Some(Ask::Frames))
    }

    /// The widget has its picture: the newest alone is all it wanted.
    pub fn radar_widget_got(&mut self) {
        if self.radar_widget == Widget::Newest {
            self.radar_widget = Widget::Off;
        }
    }

    /// Its page left, or Today resting: the hour given back.
    pub(crate) fn radar_widget_off(&mut self) {
        self.radar_widget = Widget::Off;
        self.radar_asks = false;
    }

    /// Whether the widget is on the page shown: its questions are answered
    /// with the pen down too (the hour goes with it).
    #[must_use]
    pub fn radar_asks(&self) -> bool {
        self.radar_asks && self.desk_home()
    }
}
