//! Internet radio's tuner (R1014, the pick F3; docs/design/radio.md): one
//! dial with every station on it, a tick a station, turned by the pen or the
//! D-pad; the station under the needle plays once the dial rests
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

/// R1047 (2026-12-24: a flick): the slowest release that spins on (px a
/// second), the fastest spin, the friction's time constant (ms: the speed
/// falls to 37% in it) and the speed it stops at.
///
/// Iterate: iOS decays a flick by a fixed 0.998 a millisecond, Android by a
/// fitted spline, both stepped per frame; ours is the same exponential
/// worked from each frame's own elapsed time (so 30 or 60 fps spin alike),
/// and it always ends on a station (the needle moves a whole one at a time),
/// a finger on the dial catching it.
pub const FLING_MIN: i32 = 250;
/// See [`FLING_MIN`].
pub const FLING_MAX: i32 = 4_000;
/// See [`FLING_MIN`].
pub const FRICTION_MS: i32 = 450;
/// See [`FLING_MIN`].
pub const SPIN_STOP: i32 = 40;
/// See [`FLING_MIN`]: a pen still this long before it lifts flicks nothing.
pub const FLING_STILL_MS: u32 = 80;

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
    #[optimize(size)]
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

/// R1090 (pick B): silent stations in a row before the dial stops going on
/// by itself. 33 of the 1,431 secure ones asked gave no answer: three in a
/// row by chance is one time in 80,000, so three say the internet is down.
pub const TRIES: usize = 3;

/// The stations that gave no answer today, by their addresses' hashes:
/// passed over by the dial until tomorrow.
///
/// Iterate: a radio directory asks each station from its own server once a
/// day, and called all 33 good; ours is what this X51v heard, a mark made
/// only once another station plays (so the internet was there), 4 bytes a
/// station and no PC.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Silent {
    day: i32,
    /// 0: none.
    urls: [u32; 24],
}

impl Silent {
    /// None.
    pub const NEW: Self = Self {
        day: 0,
        urls: [0; 24],
    };
    /// As it is kept.
    pub const LEN: usize = 100;

    /// Address `url`'s mark (FNV-1a, never 0).
    #[must_use]
    pub fn mark(url: &[u8]) -> u32 {
        url.iter()
            .fold(0x811C_9DC5_u32, |h, &c| {
                (h ^ u32::from(c)).wrapping_mul(0x0100_0193)
            })
            .max(1)
    }

    /// Read back as it was kept.
    #[must_use]
    #[optimize(size)]
    pub fn read(b: &[u8; Self::LEN]) -> Self {
        let mut w = b.as_chunks::<4>().0.iter().copied();
        Self {
            day: w.next().map_or(0, i32::from_le_bytes),
            urls: core::array::from_fn(|_| w.next().map_or(0, u32::from_le_bytes)),
        }
    }

    /// To be kept.
    #[must_use]
    #[optimize(size)]
    pub fn bytes(&self) -> [u8; Self::LEN] {
        let mut b = [0; Self::LEN];
        b[..4].copy_from_slice(&self.day.to_le_bytes());
        for (to, u) in b[4..].as_chunks_mut::<4>().0.iter_mut().zip(self.urls) {
            *to = u.to_le_bytes();
        }
        b
    }

    /// It is `day`: another day's are asked again.
    pub fn today(&mut self, day: i32) {
        if self.day != day {
            *self = Self { day, ..Self::NEW };
        }
    }

    /// Whether `url` gave no answer today.
    #[must_use]
    pub fn has(&self, url: &[u8]) -> bool {
        self.urls.contains(&Self::mark(url))
    }

    /// Marked (the oldest goes where there is no room).
    pub fn add(&mut self, mark: u32) {
        if !self.urls.contains(&mark) {
            self.urls.rotate_right(1);
            self.urls[0] = mark;
        }
    }

    /// It played after all; whether it was marked.
    pub fn lose(&mut self, mark: u32) -> bool {
        let at = self.urls.iter_mut().find(|u| **u == mark);
        at.map(|u| *u = 0).is_some()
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
    /// R1047: the pen's last place and time on the dial, and its speed
    /// (px a second, the needle's way: drawn left is positive).
    pub pen: (u16, u32),
    /// See `pen`.
    pub vel: i32,
    /// R1047: the dial spinning on after a flick: its speed (px a second),
    /// the last frame's time, and the part of a tick turned (px x 1000).
    pub spin: Option<(i32, u32, i32)>,
    /// R1090: the way it was turned last (1 or -1), the way it goes on.
    pub dir: i8,
    /// The station played is waited on: it plays, or gives no answer.
    pub watch: bool,
    /// Silent ones in a row, their marks, and where the first one is.
    pub tries: u8,
    /// See `tries`.
    pub pend: [u32; TRIES],
    /// See `tries`.
    pub first: u32,
    /// The last silent one's name, on the card until the dial is turned.
    pub missed: Text<48>,
    /// [`TRIES`] in a row were silent: the dial is back at the first.
    pub gave_up: bool,
    /// Today's, once read from the store.
    pub silent: Option<Silent>,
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
        pen: (0, 0),
        vel: 0,
        spin: None,
        dir: 1,
        watch: false,
        tries: 0,
        pend: [0; TRIES],
        first: 0,
        missed: Text::EMPTY,
        gave_up: false,
        silent: None,
    };

    /// R1090: turned by hand, or another dial: what was silent before is
    /// said no more, and marks nothing.
    fn afresh(&mut self) {
        (self.watch, self.tries, self.gave_up) = (false, 0, false);
        self.missed = Text::EMPTY;
    }

    /// The needle put at `to` by itself, the station there tuned at once.
    pub fn go_on(&mut self, to: u32, ms: u32) {
        (self.needle, self.step) = (to, Step::Idle);
        self.turned = Some(ms.wrapping_sub(SETTLE_MS));
    }

    /// The needle moved `by` stations of `total` at `ms` (it stops at the
    /// dial's ends); `true` if it moved.
    pub fn turn(&mut self, by: i32, total: u32, ms: u32) -> bool {
        // R1033: an empty dial turns as freely, tuning nothing, while its
        // card says why it has no stations
        let span = if total == 0 { EMPTY_SPAN } else { total };
        let to = (i64::from(self.needle) + i64::from(by)).clamp(0, i64::from(span - 1)) as u32;
        let moved = to != self.needle;
        self.needle = to;
        if moved && total > 0 {
            self.turned = Some(ms);
            self.dir = if by < 0 { -1 } else { 1 };
            self.afresh();
            // (a dial turned in the middle starts over where it rests)
            self.step = Step::Idle;
        }
        moved
    }

    /// R1047: the pen moved to `x` at `ms` on the dial: its speed kept
    /// (the latest moves weigh most).
    pub fn pen_moved(&mut self, x: u16, ms: u32) {
        let (px, pms) = self.pen;
        let dt = ms.wrapping_sub(pms);
        if dt > 0 && dt < 200 {
            let now = (i32::from(px) - i32::from(x)) * 1000 / dt as i32;
            self.vel = (self.vel + 3 * now) / 4;
        } else {
            self.vel = 0;
        }
        self.pen = (x, ms);
    }

    /// R1047: the pen lifted at `ms`: whether the dial spins on.
    pub fn release(&mut self, ms: u32) -> bool {
        let fresh = ms.wrapping_sub(self.pen.1) <= FLING_STILL_MS;
        let v = core::mem::take(&mut self.vel);
        self.spin =
            (fresh && v.abs() >= FLING_MIN).then(|| (v.clamp(-FLING_MAX, FLING_MAX), ms, 0));
        self.spin.is_some()
    }

    /// R1047: the spin's step at `ms`: the whole stations it turned this
    /// frame (the friction applied), and whether it still spins.
    pub fn spin_step(&mut self, ms: u32) -> (i32, bool) {
        let Some((v, at, frac)) = self.spin else {
            return (0, false);
        };
        // (a frame's time, held to 100 ms: a stall never throws it far)
        let dt = ms.wrapping_sub(at).min(100) as i32;
        // the speed after dt: v e^(-dt/T), to second order (dt <= T/4)
        let x = dt * 1000 / FRICTION_MS;
        let k = 1000 - x + x * x / 2000;
        let after = v * k / 1000;
        // the distance: the mean speed over the frame (px x 1000)
        let mut frac = frac + (v + after) / 2 * dt;
        let tick = i32::from(TICK) * 1000;
        let mut by = 0;
        while frac >= tick {
            frac -= tick;
            by += 1;
        }
        while frac <= -tick {
            frac += tick;
            by -= 1;
        }
        let on = after.abs() >= SPIN_STOP;
        self.spin = on.then_some((after, ms, frac));
        (by, on)
    }

    /// The dial set to `band` with the needle at `at`.
    pub fn set(&mut self, band: Band, at: u32) {
        self.dir = 1;
        self.afresh();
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
    fn silent_stations_are_kept_a_day_and_the_oldest_gives_way() {
        let mut s = Silent::NEW;
        s.today(9);
        for k in 0..25u8 {
            s.add(Silent::mark(&[k]));
            s.add(Silent::mark(&[k]));
        }
        assert!(!s.has(&[0]) && (1..25).all(|k| s.has(&[k])));
        assert!(s.lose(Silent::mark(&[7])) && !s.has(&[7]));
        assert!(!s.lose(Silent::mark(&[7])));
        assert_eq!(Silent::read(&s.bytes()), s);
        s.today(9);
        assert!(s.has(&[8]));
        s.today(10);
        assert!(!s.has(&[8]));
    }

    #[test]
    fn a_flick_spins_the_dial_on_and_friction_brings_it_to_rest() {
        let mut t = Tuner::NEW;
        // drawn left 60 px in 30 ms: 2,000 px a second the needle's way
        t.pen = (200, 0);
        for (i, x) in [180u16, 160, 140].into_iter().enumerate() {
            t.pen_moved(x, (i as u32 + 1) * 10);
        }
        assert!(t.vel > 1_500, "{}", t.vel);
        assert!(t.release(35), "a flick spins on");
        // frames at 30 fps: fast first, slower, then it stops
        let (mut ms, mut turned, mut firsts) = (35, 0, [0i32; 2]);
        let mut frames = 0;
        loop {
            ms += 33;
            let (by, on) = t.spin_step(ms);
            if frames < 2 {
                firsts[frames] = by;
            }
            turned += by;
            frames += 1;
            if !on {
                break;
            }
            assert!(frames < 200, "it stops");
        }
        assert!(firsts[0] >= 8, "fast at first: {firsts:?}");
        assert!(t.spin.is_none());
        // v T / tick: 2,000 x 0.45 / 6 ~ 150 stations
        assert!((100..200).contains(&turned), "{turned}");
        // the same flick at 60 fps travels the same
        let mut u = Tuner::NEW;
        u.spin = Some((2_000, 0, 0));
        let (mut ms, mut turned60) = (0, 0);
        loop {
            ms += 16;
            let (by, on) = u.spin_step(ms);
            turned60 += by;
            if !on {
                break;
            }
        }
        let mut w = Tuner::NEW;
        w.spin = Some((2_000, 0, 0));
        let (mut ms, mut turned30) = (0, 0);
        loop {
            ms += 33;
            let (by, on) = w.spin_step(ms);
            turned30 += by;
            if !on {
                break;
            }
        }
        assert!((turned60 - turned30).abs() <= 4, "{turned60} {turned30}");
        // a pen held still before it lifts: no spin
        t.pen = (100, 0);
        t.pen_moved(90, 10);
        assert!(!t.release(200));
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
