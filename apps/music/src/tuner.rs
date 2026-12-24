//! Internet radio's tuner (R1014, the owner's pick F3; docs/design/radio.md):
//! one dial with every station on it, a tick a station, turned by the pen
//! or the D-pad; the station under the needle plays once the dial rests
//! ([`SETTLE_MS`]), as a radio's does. The keys above it pick what the dial
//! holds: the stations saved, the most listened to, by genre, by place, or
//! what a search found.
//!
//! Rule 0. A phone's radio app is a list to scroll and a row to tap, and
//! plays beside its list over its own connection. The X51v has one
//! connection (`rp_player::hub::Source`): so the tuner is a machine of
//! steps on it, each done before the next: the station that plays let go
//! ([`Step::Stop`]), the dial's page and the station's sleeve read from
//! LegacySync ([`Step::Page`], [`Step::Sleeve`]), then the station played
//! ([`Step::Play`]); a dial turned again in the middle starts over, so
//! only the station it rests on is ever paid for.

use crate::cloud::List;
use rp_app::Text;

/// How long the dial rests before the station under the needle plays (ms):
/// past a pen lifted or a key let go, short of a pause to listen.
pub const SETTLE_MS: u32 = 700;
/// How far an empty dial turns (R1033): a scale to move, nothing to tune.
pub const EMPTY_SPAN: u32 = 200;

/// A station's width on the dial (px).
pub const TICK: u16 = 6;

/// Stations saved.
pub const SAVED: usize = 16;

/// A station as it is saved: `url`, then its name, its line, its stream
/// and its cover's address, a tab between each (an address alone, as Open
/// URL kept them before R1014, still reads).
pub type Rec = Text<320>;

/// What the dial holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Band {
    /// The stations saved.
    Saved,
    /// The most listened to.
    Popular,
    /// By genre.
    Genres,
    /// By country.
    Places,
    /// What a search found.
    Found,
}

/// The bands' keys, in their order.
pub const BANDS: [(Band, &[u8]); 4] = [
    (Band::Saved, b"Saved"),
    (Band::Popular, b"Popular"),
    (Band::Genres, b"Genres"),
    (Band::Places, b"Places"),
];

impl Band {
    /// LegacySync's list it is (none: the saved, kept here).
    #[must_use]
    pub const fn list(self) -> Option<List> {
        match self {
            Self::Saved => None,
            Self::Popular => Some(List::Popular),
            Self::Genres => Some(List::Genres),
            Self::Places => Some(List::Places),
            Self::Found => Some(List::Stations),
        }
    }
}

/// Where the tuning stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Nothing to do.
    Idle,
    /// The station playing let go (the connection is wanted).
    Stop,
    /// The dial's page read, or the connection opened.
    Page,
    /// The station's sleeve read.
    Sleeve,
    /// The station played.
    Play,
}

/// A station's fields, where they lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Station<'a> {
    /// Its stream's address.
    pub url: &'a [u8],
    /// Its name.
    pub name: &'a [u8],
    /// "Vaporwave, Japan".
    pub by: &'a [u8],
    /// "128K MP3".
    pub how: &'a [u8],
    /// `radio:<id>` ("": none).
    pub cover: &'a [u8],
}

impl<'a> Station<'a> {
    /// A saved station read.
    #[must_use]
    pub fn read(rec: &'a [u8]) -> Self {
        let mut f = rec.split(|&c| c == b'\t');
        let url = f.next().unwrap_or(&[]);
        let mut name = f.next().unwrap_or(&[]);
        if name.is_empty() {
            // (an address alone: its host is its name)
            let rest = url.splitn(2, |&c| c == b':').nth(1).unwrap_or(url);
            let rest = rest.strip_prefix(b"//").unwrap_or(rest);
            name = rest.split(|&c| c == b'/').next().unwrap_or(rest);
        }
        Self {
            url,
            name,
            by: f.next().unwrap_or(&[]),
            how: f.next().unwrap_or(&[]),
            cover: f.next().unwrap_or(&[]),
        }
    }

    /// Kept as a saved station.
    #[must_use]
    pub fn record(&self) -> Rec {
        let mut b = [0u8; 320];
        let mut n = 0;
        for (k, part) in [self.url, self.name, self.by, self.how, self.cover]
            .into_iter()
            .enumerate()
        {
            if k > 0 && n < b.len() {
                b[n] = b'\t';
                n += 1;
            }
            // (no tab inside a field; cut to the room left)
            for &c in part.iter().filter(|&&c| c != b'\t' && c != b'\n') {
                if n == b.len() {
                    break;
                }
                b[n] = c;
                n += 1;
            }
        }
        Text::of(&b[..n])
    }

    /// The genre or place it is under on the dial (its line's first part).
    #[must_use]
    pub fn group(&self) -> &'a [u8] {
        self.by.split(|&c| c == b',').next().unwrap_or(&[])
    }
}

/// The tuner's state.
#[derive(Clone, Copy)]
pub struct Tuner {
    /// What the dial holds, and the station under the needle in it.
    pub band: Band,
    /// See `band`.
    pub needle: u32,
    /// When it was last turned (it tunes [`SETTLE_MS`] after).
    pub turned: Option<u32>,
    /// Where the tuning stands, and since when.
    pub step: Step,
    /// See `step`.
    pub since: u32,
    /// The pen on the dial: where it went down and the needle then.
    pub grab: Option<(u16, u32)>,
    /// The station being tuned, and the one tuned last (playing, or tried).
    pub pick: Rec,
    /// See `pick`.
    pub tuned: Rec,
    /// When that one began to play (its time on the deck).
    pub on_at: u32,
    /// The clock at the last event (the page's keys act without one).
    pub now: u32,
    /// The connection asked to open, this step.
    pub opened: bool,
}

impl Tuner {
    /// Nothing tuned.
    pub const NEW: Self = Self {
        band: Band::Popular,
        needle: 0,
        turned: None,
        step: Step::Idle,
        since: 0,
        grab: None,
        pick: Text::EMPTY,
        tuned: Text::EMPTY,
        on_at: 0,
        now: 0,
        opened: false,
    };

    /// The needle moved `by` stations of `total` at `ms` (it stops at the
    /// dial's ends); `true` if it moved.
    pub fn turn(&mut self, by: i32, total: u32, ms: u32) -> bool {
        // R1033 (the owner: "shoulnt the animation work even without the
        // internet"): an empty dial turns as freely, tuning nothing, while
        // its card says why it has no stations
        let span = if total == 0 { EMPTY_SPAN } else { total };
        let to = (i64::from(self.needle) + i64::from(by)).clamp(0, i64::from(span - 1)) as u32;
        let moved = to != self.needle;
        self.needle = to;
        if moved && total > 0 {
            self.turned = Some(ms);
            // (a dial turned in the middle starts over where it rests)
            self.step = Step::Idle;
        }
        moved
    }

    /// The dial set to `band` with the needle at `at`.
    pub fn set(&mut self, band: Band, at: u32) {
        (self.band, self.needle, self.turned, self.step) = (band, at, None, Step::Idle);
    }

    /// Whether the dial has rested long enough to tune, at `ms`.
    #[must_use]
    pub fn due(&self, ms: u32) -> bool {
        self.turned.is_some_and(|t| ms.wrapping_sub(t) >= SETTLE_MS)
    }

    /// The step `s` begun at `ms`.
    pub fn go(&mut self, s: Step, ms: u32) {
        (self.step, self.since, self.opened) = (s, ms, false);
    }

    /// How long the step has stood at `ms`.
    #[must_use]
    pub const fn waited(&self, ms: u32) -> u32 {
        ms.wrapping_sub(self.since)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_station_keeps_its_name_line_and_sleeve() {
        let s = Station {
            url: b"https://radio.plaza.one/ogg",
            name: b"Nightwave\tPlaza",
            by: b"Vaporwave, Russia",
            how: b"96K OGG",
            cover: b"radio:e35e",
        };
        let r = s.record();
        let back = Station::read(r.get());
        assert_eq!(back.name, b"NightwavePlaza");
        assert_eq!((back.by, back.how, back.cover), (s.by, s.how, s.cover));
        assert_eq!(back.group(), b"Vaporwave");
        // Open URL's address alone, as it was kept before
        let old = Station::read(b"http://ice.example.com:8000/live");
        assert_eq!(
            (old.name, old.cover),
            (&b"ice.example.com:8000"[..], &b""[..])
        );
    }

    #[test]
    fn the_needle_stops_at_the_dial_s_ends_and_tunes_once_it_rests() {
        let mut t = Tuner::NEW;
        assert!(!t.turn(-3, 10, 100));
        assert!(t.turn(25, 10, 100));
        assert_eq!(t.needle, 9);
        assert!(!t.due(100 + SETTLE_MS - 1));
        assert!(t.due(100 + SETTLE_MS));
    }
}
