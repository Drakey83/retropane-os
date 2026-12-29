//! The Radar widget (R1146, look C): the map with the rain on it, and the
//! last hour on a bar to drag.
//!
//! Iterate, don't imitate (rule 0): a phone's radar widget shows one
//! server-made picture and opens its app for the rest. Ours has the hour in
//! the glass itself: Weather's own map and rain, one picture kept (152 KB,
//! in slots other programs lend, so none of its own), a frame made as it is
//! asked for. The bar's touch reaches past what is drawn and never turns
//! the page; nothing moves until Play, and with no one there nothing is
//! asked.

use rp_app::desktop::WeatherNow;
use rp_app::kit::{self, DIM, KeyState, RADAR_HEAD, RADAR_PIC, TEXT};
use rp_app::system::Name;
use rp_app::{Ctx, Frame, NetAsk, Rect, Text};

use crate::home::ink;
use crate::slides::Photo;

/// Frames in the hour, ten minutes apart, until the device says how many.
const HOUR: u8 = 7;
/// A frame stands this long as the hour plays, ms.
const STAND: u32 = 600;
/// What is still coming is asked after again: at first, then, ms.
const AGAIN: (u32, u32) = (300, 5000);
/// Waited for this long at most, ms.
const LONGEST: u32 = 60_000;
/// Minutes the newest stands before it is asked for again.
const FRESH: u32 = 10;
/// The bar's touch area up from the glass's bottom.
const TOUCH: u16 = 64;

/// What there is to show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sky {
    /// Not asked, or still coming.
    Unknown,
    Rain,
    /// The map, its rain not to be had.
    Dry,
    /// Not even the map.
    None,
}

/// What the pen holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Held {
    Play,
    Thumb,
}

pub struct Radar {
    up: Option<Photo>,
    sky: Sky,
    /// The minute of the day it is of, and how many frames before the
    /// newest.
    minute: u16,
    shown: u8,
    /// How many there are to go through: one until the hour is wanted.
    n: u8,
    /// Of the hour, those in, while it comes.
    coming: Option<u8>,
    want: Option<u8>,
    hour: bool,
    /// What was asked: a frame, or (`None`) that the hour be let go.
    asked: Option<Option<u8>>,
    /// When it may be asked again, and since when it is waited for.
    again: u32,
    since: Option<u32>,
    /// When the hour goes on, while it plays.
    play: Option<u32>,
    held: Option<Held>,
    here: bool,
    left: bool,
    alone: bool,
    /// For which look and place, and when, it was asked for.
    is: Option<(bool, Name, u32)>,
    ms: u32,
}

/// The bar in the glass `r`, and the line its thumb goes along.
const fn bar(r: Rect) -> (Rect, Rect) {
    let b = Rect::new(r.x + 14, r.y + r.h - 50, r.w - 28, 36);
    (b, Rect::new(b.x + 140, b.y + 17, b.w - 160, 3))
}

impl Radar {
    pub const NEW: Self = Self {
        up: None,
        sky: Sky::Unknown,
        minute: 0,
        shown: 0,
        n: 1,
        coming: None,
        want: None,
        hour: false,
        asked: None,
        again: 0,
        since: None,
        play: None,
        held: None,
        here: false,
        left: false,
        alone: false,
        is: None,
        ms: 0,
    };

    pub const fn asked(&self) -> bool {
        self.asked.is_some()
    }

    pub const fn held(&self) -> bool {
        self.held.is_some()
    }

    /// Whether someone is there to see it. If not, the hour is let go (the
    /// device does so too) and nothing is asked.
    pub fn looked_at(&mut self, yes: bool) {
        self.alone = !yes;
        if !yes {
            self.let_go();
        }
    }

    /// Back to the newest alone.
    fn let_go(&mut self) {
        (self.hour, self.n, self.coming) = (false, 1, None);
        (self.play, self.held, self.since) = (None, None, None);
        let owed = self.shown != 0 || self.up.is_none() || self.want.is_some();
        self.want = owed.then_some(0);
    }

    /// Whether the shown page has it, in `wx`'s place: the newest asked for
    /// if there is none, or it is another look's, another place's or old.
    pub fn check(&mut self, cx: &Ctx, here: bool, wx: &WeatherNow) {
        self.ms = cx.ms;
        let was = core::mem::replace(&mut self.here, here);
        if !here {
            if was {
                self.left = true;
                self.let_go();
            }
            return;
        }
        let Some(pics) = cx.pics else { return };
        if self.up.as_ref().is_some_and(|p| !p.whole(pics)) {
            self.up.take().into_iter().for_each(|p| p.free(pics));
            self.is = None;
        }
        let now = super::widget::minutes(cx.now);
        let old = |t: u32| now.abs_diff(t) >= FRESH && self.play.is_none() && self.held.is_none();
        let light = cx.look.light;
        if self
            .is
            .is_none_or(|(l, p, t)| l != light || p != wx.place || old(t))
        {
            self.is = Some((light, wx.place, now));
            self.want = Some(0);
            (self.again, self.since) = (cx.ms, None);
        }
    }

    /// Its picture given back: it is on no page.
    pub fn put_away(&mut self, cx: &Ctx) {
        if let Some(pics) = cx.pics {
            self.up.take().into_iter().for_each(|p| p.free(pics));
        }
        (self.is, self.sky, self.shown) = (None, Sky::Unknown, 0);
    }

    /// The next question, if one is due.
    pub fn ask(&mut self) -> Option<NetAsk> {
        if self.asked() {
            return None;
        }
        let mut arg = Text::of(b"off");
        if core::mem::take(&mut self.left) {
            self.asked = Some(None);
        } else {
            let back = self.want.filter(|_| self.here && !self.alone)?;
            if self.ms.wrapping_sub(self.again) > u32::MAX / 2 {
                return None;
            }
            self.since.get_or_insert(self.ms);
            self.asked = Some(Some(back));
            arg = Text::of(&[b'0' + back, b' ', b'0' + u8::from(self.hour)]);
        }
        Some(NetAsk {
            what: b"CARDRADAR",
            arg,
        })
    }

    /// Its answer: whether the widget looks another way.
    pub fn answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> bool {
        self.ms = cx.ms;
        let Some(Some(back)) = self.asked.take() else {
            return false;
        };
        let head = body.split_at_checked(RADAR_HEAD).filter(|_| ok);
        let (kind, n) = head.map_or((b'W', 0), |(h, _)| (h[0], h[1]));
        if kind == b'W' {
            let waited = self.since.map_or(0, |s| cx.ms.wrapping_sub(s));
            if waited > LONGEST {
                // (what is up stays; asked for again when it is old)
                self.let_go();
                self.want = None;
                if self.up.is_none() {
                    self.sky = Sky::None;
                }
                return true;
            }
            let on = if waited < 50 * AGAIN.0 {
                AGAIN.0
            } else {
                AGAIN.1
            };
            self.again = cx.ms.wrapping_add(on);
            let n = self.hour.then_some(n);
            return core::mem::replace(&mut self.coming, n) != n;
        }
        (self.since, self.coming) = (None, None);
        // (the pen may have gone on since)
        if self.want == Some(back) {
            self.want = None;
        }
        let Some((h, px)) = head.filter(|_| kind != b'N') else {
            self.let_go();
            self.want = None;
            if self.up.is_none() {
                self.sky = Sky::None;
            }
            return true;
        };
        let Some(pics) = cx.pics else { return false };
        // (into another picture: the one up may still be on its way to the
        // screen; where there is no room for two, into it)
        let next = Photo::new(pics, RADAR_PIC).or(self.up.take());
        let Some(next) = next.filter(|p| p.lay(pics, px)) else {
            return true;
        };
        let old = self.up.replace(next);
        old.into_iter().for_each(|p| p.free(pics));
        self.n = if self.hour { n.max(1) } else { 1 };
        self.shown = back.min(self.n - 1);
        if kind == b'R' {
            self.sky = Sky::Rain;
            self.minute = u16::from_le_bytes([h[2], h[3]]);
        } else {
            self.sky = Sky::Dry;
        }
        if self.play.is_some() {
            self.play = Some(cx.ms.wrapping_add(STAND));
        }
        true
    }

    /// When it next has something to do by itself.
    pub fn next(&self) -> Option<u32> {
        if !self.here || self.alone || self.asked() {
            return None;
        }
        let at = match self.want {
            Some(_) => self.again,
            None => self.play?,
        };
        // (past: the device was busy; soon, never at once for ever)
        let past = self.ms.wrapping_sub(at) < u32::MAX / 2;
        Some(if past { self.ms.wrapping_add(30) } else { at })
    }

    /// The hour gone on, if it plays and its frame has stood: whether the
    /// widget looks another way.
    pub fn tick(&mut self, ms: u32) -> bool {
        self.ms = ms;
        let due = |t: u32| ms.wrapping_sub(t) < u32::MAX / 2;
        if self.want.is_some() || !self.play.is_some_and(due) {
            return false;
        }
        match self.shown {
            0 if self.held == Some(Held::Play) => self.go(self.n - 1),
            0 => self.play = None,
            n => self.go(n - 1),
        }
        self.play.is_none()
    }

    fn go(&mut self, back: u8) {
        self.want = Some(back);
        self.again = self.ms;
    }

    /// Frames along the bar: the hour's, before it is in too.
    const fn along(&self) -> u8 {
        if self.n > 1 { self.n } else { HOUR }
    }

    /// Play pressed: the hour from its start; as it plays, the newest.
    pub fn play(&mut self) {
        if self.play.take().is_some() {
            return self.go(0);
        }
        self.hour = true;
        self.play = Some(self.ms);
        self.go(self.along() - 1);
    }

    /// The D-pad on the bar: a frame earlier or `later`; false past an end.
    pub fn step(&mut self, later: bool) -> bool {
        let at = self.want.unwrap_or(self.shown);
        let to = if later {
            at.checked_sub(1)
        } else {
            Some(at + 1).filter(|&b| b < self.along())
        };
        let Some(to) = to else { return false };
        (self.hour, self.play) = (true, None);
        self.go(to);
        true
    }

    /// The pen down at `x`, the widget's glass `r`: Play, or the hour
    /// there.
    pub fn down(&mut self, x: u16, r: Rect, ms: u32) {
        self.ms = ms;
        if x + 24 < bar(r).1.x {
            self.held = Some(Held::Play);
            self.play();
        } else {
            self.held = Some(Held::Thumb);
            self.moved(x, r);
        }
    }

    /// The pen on to `x`: whether another frame is wanted.
    pub fn moved(&mut self, x: u16, r: Rect) -> bool {
        if self.held != Some(Held::Thumb) {
            return false;
        }
        let (line, n) = (bar(r).1, u16::from(self.along()) - 1);
        let x = x.clamp(line.x, line.right()) - line.x;
        let back = (n - (x * n + line.w / 2) / line.w) as u8;
        self.play = None;
        if self.want.unwrap_or(self.shown) == back {
            return false;
        }
        self.hour = true;
        self.go(back);
        true
    }

    pub fn up(&mut self) {
        self.held = None;
    }

    pub fn draw(&self, f: &mut Frame, cx: &Ctx, r: Rect, key: &mut dyn FnMut(Rect, u8)) {
        let wide = r.w > RADAR_PIC.0;
        if !wide {
            // (the gallery's picture of it: it goes on a page wide)
            kit::text(f, r.x + 14, r.y + 24, cx.fonts.label, DIM, b"RADAR");
            kit::centred(f, r, r.y + 84, cx.fonts.title, TEXT, b"Rain");
            kit::centred(f, r, r.y + 112, cx.fonts.ui, DIM, b"The last hour to drag");
            return;
        }
        let (b, line) = bar(r);
        if let Some(p) = &self.up {
            p.draw(f, r.x + 6, r.y + 6);
        } else {
            let (a, u): (&[u8], &[u8]) = match self.sky {
                Sky::None => (b"No radar", b"It comes with a network"),
                _ => (b"Radar", b"Loading the map"),
            };
            kit::centred(f, r, r.y + 62, cx.fonts.title, TEXT, a);
            kit::centred(f, r, r.y + 90, cx.fonts.ui, DIM, u);
        }
        kit::key(f, cx, b, KeyState::Rest);
        let (x, y) = (b.x + 17, b.y + b.h / 2);
        if self.play.is_some() {
            for dx in [0, 9] {
                ink(f, cx, false, Rect::new(x + dx, y - 8, 5, 16));
            }
        } else {
            for i in 0..8 {
                ink(f, cx, false, Rect::new(x + 2 * i, y - 8 + i, 2, 16 - 2 * i));
            }
        }
        let t = rp_app::clock::time(self.minute, cx.clock12);
        let time = match self.sky {
            Sky::Rain => t.get(),
            Sky::Dry => b"No rain",
            _ => b"",
        };
        kit::text(f, b.x + 44, y + 6, cx.fonts.ui, TEXT, time);
        // What there is of the hour, where it isn't all there.
        let mut s = *b"0 of 0";
        let says: &[u8] = match self.coming {
            Some(n) => {
                s[0] += n.min(9);
                s[5] += self.along();
                &s
            }
            None if self.n < 2 => b"Newest only",
            None => b"",
        };
        let w = cx.fonts.label.width(says);
        let cut = if w > 0 { w + 14 } else { 0 };
        // (the line shorter by the words; the thumb where the pen has it)
        let long = line.w - cut;
        ink(f, cx, false, Rect::new(line.x, line.y, long, line.h));
        kit::text(f, line.right() - w, y + 5, cx.fonts.label, DIM, says);
        let n = u16::from(self.along()) - 1;
        let at = n - u16::from(self.want.unwrap_or(self.shown)).min(n);
        let tx = line.x + long * at / n;
        f.tint(Rect::new(tx - 4, y - 8, 9, 16), kit::keep(THUMB));
        key(Rect::new(r.x, r.bottom() - TOUCH, r.w, TOUCH), 0);
    }
}

/// The thumb's blue (the picked picture's).
const THUMB: rp_app::Argb = 0xFF3D_9BF5;
