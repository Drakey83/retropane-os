//! R1062: a song's synced lyrics, read from the `.lrc` file beside it on
//! the card (a community ask the user brought, 2026-12-24, MP3s and `.lrc`
//! files side by side as LCG Jukebox reads them on the Axim today).
//!
//! The LRC form: each line one or more `[mm:ss.xx]` time tags then its
//! words (`[mm:ss]`, `[mm:ss:xx]` and three-digit fractions taken too), the
//! file's `[offset:+/-ms]` applied, other `[tag:...]` lines (artist, album,
//! who made it) passed by. Kept small and fixed: the words once, each
//! line's time and place in them, sorted by time; the line sung found by a
//! binary search on the song's clock.
//!
//! How the page moves ([`Lyrics::place`], [`Roll`]; 2026-12-25, of a community
//! member's: the words move the whole time, the line sung lit near the
//! middle). Iterate: LCG Jukebox and the PC's players slide a line at each new
//! time (a jump, as ours was), or roll at one speed fitted to the whole song,
//! so the words drift off the song. Here the speed is the song's own: each
//! line crosses the middle while it is sung, and that path is averaged over
//! the 3 s round now, so the speed itself changes gently from a slow verse to
//! a quick one, with a handful of sums a frame and nothing kept. A frame is
//! asked for only when the words have moved a pixel.

/// The words kept at most (a song's `.lrc` is 1 to 3 KB with its tags).
pub const TEXT: usize = 4096;
/// The timed lines kept at most.
pub const LINES: usize = 128;

/// Asked for again after this long: looked for online, and with no network.
const LOOK_MS: u32 = 1_000;
const AWAY_MS: u32 = 20_000;
/// No network again and again: each wait twice the last, up to this many
/// times over (5 min 20 s). A song left playing in the dark asked once a
/// second all through it (2026-12-30).
const AWAY_MOST: u8 = 4;

/// A song's timed lines.
pub struct Lyrics {
    /// The card song these are for (`None`: none read).
    pub of: Option<u8>,
    /// They are being looked for online (finding 47).
    pub looking: bool,
    /// Asked for again at (the app's ms), and that it is time.
    again: Option<u32>,
    /// The song with no network at the last asks, and how many of them.
    away: (u8, u8),
    /// It is time to ask for them again.
    pub due: bool,
    n: u16,
    at: [u32; LINES],
    start: [u16; LINES],
    len: [u8; LINES],
    used: u16,
    text: [u8; TEXT],
    /// The line last shown (its slide into place starts when it changes).
    pub shown: Option<usize>,
    /// When the line shown came, in the app's ms.
    pub moved: u32,
    /// The line shown before it, going dim as the new one lights.
    pub was: Option<usize>,
    /// Where the page has rolled to.
    pub roll: Roll,
    /// What each frame was of it.
    pub judge: Judge,
}

/// A line's height on the page.
pub const ROW: u16 = 40;
/// [`ROW`] in the sixteenths of a pixel the roll is counted in.
const ROW16: i32 = ROW as i32 * 16;
/// The path is averaged over this long either side of now.
const EVEN_MS: i32 = 1500;
/// The song's clock further off than this was sought, not late.
const SOUGHT_MS: i32 = 700;
/// How long a seek takes to roll to its line, and from how far at most.
const SEEK_MS: u32 = 450;
const SEEK_ROWS: i32 = 5;
/// A line's lighting, and the last one's dimming.
pub const LIGHT_MS: u32 = 300;

/// The page's roll: a clock of its own, steered to the song's (whose place
/// comes as an answer each second, a little early or late: followed as it
/// is, the words would twitch), and what is left of a seek's way.
#[derive(Clone, Copy)]
pub struct Roll {
    /// Begun (the page drawn since it was opened).
    pub on: bool,
    /// The app's ms and the song's at the last step.
    ms: u32,
    at: i32,
    /// How far from its place the page was as a seek began, and when.
    err: i32,
    since: u32,
    /// The pixel last drawn at.
    pub drawn: i32,
    /// The words were set earlier or later (R1078): the next step glides to
    /// their new place as a seek does, however near, paused too.
    pub nudged: bool,
}

impl Roll {
    /// Not begun: the page's first frame stands at the song's place.
    pub const EMPTY: Self = Self {
        on: false,
        ms: 0,
        at: 0,
        err: 0,
        since: 0,
        drawn: 0,
        nudged: false,
    };

    /// The roll at the app's `now`, the song at `sung` (`held`: paused).
    #[must_use]
    pub fn step(mut self, l: &Lyrics, now: u32, sung: u32, held: bool) -> Self {
        let sung = sung.min(i32::MAX as u32 / 4) as i32;
        if !self.on {
            (self.on, self.ms, self.at, self.err) = (true, now, sung, 0);
            self.nudged = false;
            return self;
        }
        let gone = now.wrapping_sub(self.ms).min(10_000) as i32;
        let run = if held { 0 } else { gone };
        let off = sung - (self.at + run);
        if off.abs() >= SOUGHT_MS || core::mem::take(&mut self.nudged) {
            let far = self.offset(l, now) - l.place(sung);
            self.err = far.clamp(-SEEK_ROWS * ROW16, SEEK_ROWS * ROW16);
            (self.at, self.since) = (sung, now);
        } else {
            // a little quicker or slower, never back: at half a second
            // ahead it stands and waits for the song
            self.at += (run * (500 + off) / 500).clamp(0, 2 * run);
        }
        self.ms = now;
        self
    }

    /// Whether a seek still carries it to its line.
    pub const fn seeks(&self) -> bool {
        self.err != 0 && self.ms.wrapping_sub(self.since) < SEEK_MS
    }

    /// Sixteenths of a pixel from the first line's middle to the page's.
    fn offset(&self, l: &Lyrics, now: u32) -> i32 {
        let left = SEEK_MS - now.wrapping_sub(self.since).min(SEEK_MS);
        let part = i64::from(left).pow(3) * i64::from(self.err) / i64::from(SEEK_MS).pow(3);
        l.place(self.at) + part as i32
    }

    /// [`Self::offset`] in whole pixels, as drawn.
    #[must_use]
    pub fn px(&self, l: &Lyrics, now: u32) -> i32 {
        (self.offset(l, now) + 8) >> 4
    }
}

/// What each frame was of the page's roll, for the image to grade
/// ([`rp_app::paced`], R1064). Iterate: every grader we had counts frames a
/// second, and this motion is right at ten; what the eye catches is a pixel
/// that comes late or two that come at once, so each step is held to the
/// moment its own pixel was due on the song's path.
pub struct Judge {
    /// What asked for the frame to come: the roll ([`Self::ROLL`]), or
    /// anything else.
    asked: u8,
    step: Option<rp_app::Step>,
    /// The frame last drawn.
    pub paced: rp_app::Paced,
    /// The stylus is on the page; it was at the last frame.
    pub pen: bool,
    was_pen: bool,
}

impl Judge {
    const EMPTY: Self = Self {
        asked: 0,
        step: None,
        paced: rp_app::Paced::NONE,
        pen: false,
        was_pen: false,
    };
    /// [`Self::asked`]: a tick on which only the roll moved.
    pub const ROLL: u8 = 1;
    /// Anything else.
    pub const OTHER: u8 = 2;

    /// A frame asked for by `what`.
    pub fn ask(&mut self, what: u8) {
        self.asked |= what;
    }

    /// The app drew a frame, `rolls` its lyrics rolling (no seek), or
    /// `glides` carried to a seek's line.
    pub fn drew(&mut self, rolls: bool, glides: bool) {
        self.paced = rp_app::Paced {
            alone: rolls && self.asked == Self::ROLL,
            glides,
            step: self.step.take(),
        };
        (self.asked, self.was_pen) = (0, self.pen);
    }
}

impl Lyrics {
    /// The page's step at the app's `now`, the song at `sung`: how long
    /// after its pixel was due, unless it is a seek's or the stylus was on
    /// the page. The pixel to draw at.
    pub fn roll_to(&mut self, now: u32, sung: u32, held: bool) -> i32 {
        let was = self.roll;
        self.roll = was.step(self, now, sung, held);
        let y = self.roll.px(self, now);
        self.roll.drawn = y;
        let alone = was.on && !was.seeks() && !self.roll.seeks();
        if alone && y != was.drawn && !self.judge.pen && !self.judge.was_pen {
            // when the first of its pixels was due: the path never goes
            // back, so halved down to its millisecond
            let (mut lo, mut hi) = (was.ms, now);
            while hi.wrapping_sub(lo) > 1 {
                let mid = lo.wrapping_add(hi.wrapping_sub(lo) / 2);
                let then = if held {
                    sung
                } else {
                    sung.saturating_sub(now.wrapping_sub(mid))
                };
                if was.step(self, mid, then, held).px(self, mid) == was.drawn {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            self.judge.step = Some(rp_app::Step {
                late: now.wrapping_sub(hi),
                jump: (y - was.drawn).abs() > 1,
                held,
            });
        }
        y
    }

    /// None read, made in its place (5 KB: never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Lyrics {
            of: None,
            looking: false,
            again: None,
            away: (0, 0),
            due: false,
            n: 0,
            at: @each 0,
            start: @each 0,
            len: @each 0,
            used: 0,
            text: @each 0,
            shown: None,
            moved: 0,
            was: None,
            roll: Roll::EMPTY,
            judge: Judge::EMPTY,
        })
    }

    /// Song `of`'s `.lrc` (empty: it has none) read into lines.
    pub fn take(&mut self, of: u8, body: &[u8]) {
        (self.of, self.n, self.used, self.shown) = (Some(of), 0, 0, None);
        (self.was, self.roll) = (None, Roll::EMPTY);
        (self.looking, self.again, self.due) = (false, None, false);
        let mut offset = 0i32;
        for line in body.split(|&c| c == b'\n') {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            // (a byte-order mark before the first tag)
            let line = line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line);
            let mut rest = line.trim_ascii_start();
            let mut times = [0u32; 8];
            let mut k = 0;
            while let Some(after) = rest.strip_prefix(b"[") {
                let Some(close) = after.iter().position(|&c| c == b']') else {
                    break;
                };
                let tag = &after[..close];
                if let Some(t) = time_of(tag) {
                    if k < times.len() {
                        times[k] = t;
                        k += 1;
                    }
                } else if let Some(v) = tag.strip_prefix(b"offset:") {
                    offset = signed(v.trim_ascii()).unwrap_or(0);
                }
                rest = &after[close + 1..];
            }
            if k == 0 {
                continue;
            }
            let words = rest.trim_ascii();
            let words = &words[..words.len().min(u8::MAX as usize)];
            let at = usize::from(self.used);
            if at + words.len() > TEXT {
                break;
            }
            self.text[at..at + words.len()].copy_from_slice(words);
            self.used += words.len() as u16;
            for &t in &times[..k] {
                let i = usize::from(self.n);
                if i == LINES {
                    break;
                }
                (self.at[i], self.start[i], self.len[i]) = (t, at as u16, words.len() as u8);
                self.n += 1;
            }
        }
        // later lines first in some files (a chorus's times on one line):
        // sorted by time, an insertion sort over at most 128
        let n = usize::from(self.n);
        for i in 1..n {
            let mut j = i;
            while j > 0 && self.at[j - 1] > self.at[j] {
                self.at.swap(j - 1, j);
                self.start.swap(j - 1, j);
                self.len.swap(j - 1, j);
                j -= 1;
            }
        }
        // `[offset:+500]`: the words half a second sooner
        for t in &mut self.at[..n] {
            *t = t.saturating_add_signed(-offset);
        }
    }

    /// Song `of` has none yet, at `now`: on their way (`why` is `looking`),
    /// or no network to ask over; asked for again then.
    pub fn wait(&mut self, of: u8, why: &[u8], now: u32) {
        self.take(of, b"");
        self.looking = why == b"looking";
        if self.away.0 != of {
            self.away = (of, 0);
        }
        let ms = if self.looking {
            LOOK_MS
        } else {
            let n = self.away.1;
            self.away.1 = (n + 1).min(AWAY_MOST);
            AWAY_MS << n
        };
        self.again = Some(now.wrapping_add(ms));
    }

    /// The app's clock: whether they are to be asked for again.
    pub fn clock(&mut self, now: u32) {
        if self.again.is_some_and(|t| now.wrapping_sub(t) < 1 << 31) {
            (self.again, self.due) = (None, true);
        }
    }

    /// Nothing read: the next song's asked.
    pub fn clear(&mut self) {
        (self.of, self.n, self.used) = (None, 0, 0);
    }

    /// How many timed lines.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.n as usize
    }

    /// Line `i`'s words (empty: a break in the singing).
    #[must_use]
    pub fn line(&self, i: usize) -> &[u8] {
        if i >= self.count() {
            return &[];
        }
        let s = usize::from(self.start[i]);
        &self.text[s..s + usize::from(self.len[i])]
    }

    /// Line `i`'s time, in ms from the song's start.
    #[must_use]
    pub fn time(&self, i: usize) -> u32 {
        self.at[..self.count()].get(i).copied().unwrap_or(u32::MAX)
    }

    /// The line sung at `ms`: the last whose time has come (`None` before
    /// the first).
    #[must_use]
    pub fn at(&self, ms: u32) -> Option<usize> {
        let n = self.at[..self.count()].partition_point(|&t| t <= ms);
        n.checked_sub(1)
    }

    /// The line to light at `ms`: [`Self::at`]'s, but never back to the one
    /// before for an answer that came a little behind the clock.
    #[must_use]
    pub fn lit(&self, ms: u32) -> Option<usize> {
        let now = self.at(ms);
        match self.shown {
            Some(s)
                if !self.roll.nudged && now < Some(s) && ms + SOUGHT_MS as u32 > self.time(s) =>
            {
                Some(s)
            }
            _ => now,
        }
    }

    /// Whether any of it moves at `now`: the roll a pixel on, a line to
    /// light or lighting.
    #[must_use]
    pub fn moves(&self, now: u32, sung: u32, held: bool) -> bool {
        now.wrapping_sub(self.moved) < LIGHT_MS + 50
            || self.lit(sung) != self.shown
            || self.roll.step(self, now, sung, held).px(self, now) != self.roll.drawn
    }

    /// Knot `k` of the path: the song's start, each line's time (it comes
    /// up half a row under the middle and leaves half a row over it), then
    /// the last line at rest in the middle.
    fn knot(&self, k: usize) -> (i32, i32) {
        let n = self.count();
        let t = |i: usize| self.at[i].min(i32::MAX as u32 / 4) as i32;
        // a line's usual time: how the words before the first and after the
        // last one move
        let usual = |n: usize| match n {
            0 | 1 => 4000,
            n => ((t(n - 1) - t(0)) / (n as i32 - 1)).clamp(1000, 8000),
        };
        let y = |i: usize| i as i32 * ROW16 - ROW16 / 2;
        match k {
            0 => {
                let rows = t(0).min(3 * usual(n)) * (ROW16 / 16) / usual(n) * 16;
                (0, y(0) - rows)
            }
            k if k <= n => (t(k - 1), y(k - 1)),
            _ => (t(n - 1) + usual(n) / 2, y(n - 1) + ROW16 / 2),
        }
    }

    /// The first knot later than `t`.
    fn after(&self, t: i32) -> usize {
        let last = self.count() + 1;
        if t < 0 {
            return 0;
        }
        let lines = self.at[..self.count()].partition_point(|&a| a as i32 <= t);
        if lines == self.count() && self.knot(last).0 <= t {
            last + 1
        } else {
            lines + 1
        }
    }

    /// The path at `t`, straight between its knots.
    fn path(&self, t: i32) -> i32 {
        match self.after(t) {
            0 => self.knot(0).1,
            k if k > self.count() + 1 => self.knot(k - 1).1,
            k => {
                let ((ta, ya), (tb, yb)) = (self.knot(k - 1), self.knot(k));
                let way = i64::from(yb - ya) * i64::from(t - ta);
                ya + (way / i64::from((tb - ta).max(1))) as i32
            }
        }
    }

    /// Where the page stands with the song at `ms`: the path averaged over
    /// the [`EVEN_MS`] either side, summed exactly from knot to knot.
    /// Sixteenths of a pixel; never goes back as `ms` goes on.
    #[must_use]
    pub fn place(&self, ms: i32) -> i32 {
        if self.count() == 0 {
            return 0;
        }
        let (mut t, end) = (ms - EVEN_MS, ms + EVEN_MS);
        let mut k = self.after(t);
        let (mut y, mut sum) = (self.path(t), 0i64);
        while k <= self.count() + 1 {
            let (tk, yk) = self.knot(k);
            if tk >= end {
                break;
            }
            sum += i64::from(y + yk) * i64::from(tk - t);
            (t, y, k) = (tk, yk, k + 1);
        }
        sum += i64::from(y + self.path(end)) * i64::from(end - t);
        sum.div_euclid(i64::from(4 * EVEN_MS)) as i32
    }
}

/// `mm:ss`, `mm:ss.xx`, `mm:ss.xxx` or `mm:ss:xx` in ms.
fn time_of(tag: &[u8]) -> Option<u32> {
    let colon = tag.iter().position(|&c| c == b':')?;
    let mins = digits(&tag[..colon])?;
    let rest = &tag[colon + 1..];
    let cut = rest.iter().position(|&c| c == b'.' || c == b':');
    let (secs, frac) = match cut {
        Some(c) => (digits(&rest[..c])?, Some(&rest[c + 1..])),
        None => (digits(rest)?, None),
    };
    if secs >= 60 {
        return None;
    }
    let ms = match frac {
        None => 0,
        Some(f) if f.is_empty() || f.len() > 3 => return None,
        Some(f) => digits(f)? * [100, 10, 1][f.len() - 1],
    };
    Some(mins.checked_mul(60_000)? + secs * 1000 + ms)
}

/// A whole number of ASCII digits (one to seven).
fn digits(b: &[u8]) -> Option<u32> {
    if b.is_empty() || b.len() > 7 || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(b.iter().fold(0, |v, &c| v * 10 + u32::from(c - b'0')))
}

/// `+500`, `-250` or `500`.
fn signed(b: &[u8]) -> Option<i32> {
    match b.split_first()? {
        (b'-', d) => digits(d).map(|v| -(v as i32)),
        (b'+', d) => digits(d).map(|v| v as i32),
        _ => digits(b).map(|v| v as i32),
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;

    fn read(body: &[u8]) -> &'static mut Lyrics {
        let l = Lyrics::make(Box::leak(Box::new(core::mem::MaybeUninit::uninit())));
        l.take(3, body);
        l
    }

    /// Between two asks of a song with no network, one on its way between.
    #[test]
    fn a_song_with_no_network_asks_less_and_less() {
        let l = read(b"");
        let mut now = 0;
        let mut gap = |l: &mut Lyrics, of, why: &[u8]| {
            l.wait(of, why, now);
            let from = now;
            while !l.due {
                now += 100;
                l.clock(now);
            }
            now - from
        };
        let mut away = |l: &mut Lyrics, of| {
            let s = gap(l, of, b"away");
            assert_eq!(gap(l, of, b"looking"), LOOK_MS);
            s
        };
        let waits: std::vec::Vec<u32> = (0..6).map(|_| away(l, 3)).collect();
        assert_eq!(waits, [20_000, 40_000, 80_000, 160_000, 320_000, 320_000]);
        // another song begins afresh
        assert_eq!(away(l, 4), 20_000);
    }

    #[test]
    fn lines_are_timed_sorted_and_found_by_the_songs_clock() {
        let l = read(
            b"\xEF\xBB\xBF[ar:Bowie]\r\n[ti:Space Oddity]\r\n\
              [00:12.50]Ground control to Major Tom\r\n\
              [00:17.00][01:40.25]Take your protein pills\r\n\
              [00:20]\r\n\
              [00:22:30]and put your helmet on\r\n\
              no time, passed by\r\n",
        );
        assert_eq!(l.of, Some(3));
        assert_eq!(l.count(), 5);
        assert_eq!(l.time(0), 12_500);
        assert_eq!(l.line(0), b"Ground control to Major Tom");
        assert_eq!(
            (l.time(1), l.line(1)),
            (17_000, &b"Take your protein pills"[..])
        );
        assert_eq!((l.time(2), l.line(2)), (20_000, &b""[..]), "a break");
        assert_eq!(l.time(3), 22_300, "[mm:ss:xx]");
        assert_eq!(
            (l.time(4), l.line(4)),
            (100_250, &b"Take your protein pills"[..])
        );
        assert_eq!(l.at(0), None, "before the first line");
        assert_eq!(l.at(12_499), None);
        assert_eq!(l.at(12_500), Some(0));
        assert_eq!(l.at(19_999), Some(1));
        assert_eq!(l.at(30_000), Some(3));
        assert_eq!(l.at(999_999), Some(4));
    }

    #[test]
    fn the_files_offset_moves_every_line() {
        let l = read(b"[offset:+500]\n[00:10.00]a\n[00:20.000]b\n");
        assert_eq!((l.time(0), l.time(1)), (9_500, 19_500));
        let l = read(b"[offset:-250]\n[00:10.00]a\n");
        assert_eq!(l.time(0), 10_250);
    }

    #[test]
    fn a_file_without_times_or_too_long_is_kept_safe() {
        let l = read(b"just words\n[ar:x]\n[99:99.99]bad seconds\n");
        assert_eq!(l.count(), 0);
        assert_eq!(l.at(5_000), None);
        assert_eq!(l.line(0), b"");
        let mut big = std::vec::Vec::new();
        for i in 0..400u32 {
            big.extend_from_slice(
                std::format!("[{:02}:{:02}.00]line {i} of a long song\n", i / 60, i % 60)
                    .as_bytes(),
            );
        }
        let l = read(&big);
        assert!(l.count() > 0 && l.count() <= LINES, "{}", l.count());
        l.clear();
        assert_eq!((l.of, l.count()), (None, 0));
    }

    /// The page rolled through `l` from `from`, a frame each `step` ms, the
    /// song's place told each second `late` ms off (one second early, the
    /// next late): each frame's (song ms, pixel).
    fn rolled(l: &Lyrics, from: u32, to: u32, step: usize, late: i32) -> std::vec::Vec<(u32, i32)> {
        let mut r = Roll::EMPTY;
        (from..to)
            .step_by(step)
            .map(|ms| {
                let off = if ms / 1000 % 2 == 0 { late } else { -late };
                r = r.step(l, ms, ms.saturating_add_signed(off), false);
                (ms, r.px(l, ms))
            })
            .collect()
    }

    /// `l` rolled a frame each 16 ms from 4 s to 12 s: its steps.
    fn steps(l: &mut Lyrics, held: bool) -> std::vec::Vec<rp_app::Step> {
        let mut all = std::vec::Vec::new();
        for ms in (4_000..12_000).step_by(16) {
            l.roll_to(ms, if held { 6_000 } else { ms }, held);
            l.judge.drew(true, false);
            all.extend(l.judge.paced.step);
        }
        all
    }

    fn slow_song() -> &'static mut Lyrics {
        read(b"[00:02.00]a\n[00:05.00]b\n[00:08.00]c\n[00:11.00]d\n[00:14.00]e\n[00:17.00]f\n")
    }

    #[test]
    fn an_even_rolls_steps_come_within_a_frame_of_their_time() {
        let all = steps(slow_song(), false);
        assert!(all.len() > 90, "{} steps", all.len());
        for s in all {
            assert!(s.late <= 16 && !s.jump && !s.held, "{s:?}");
        }
    }

    /// A frame missed for a little over two of the screen's: one step late
    /// by just that. Missed for longer: its pixels come together.
    #[test]
    fn a_step_late_and_a_step_of_two_pixels_are_told() {
        let l = slow_song();
        l.roll_to(7_984, 7_984, false);
        let y = l.roll.drawn;
        let due = (7_984..).find(|&t| l.roll.step(l, t, t, false).px(l, t) != y);
        let due = due.unwrap();
        l.roll_to(due + 40, due + 40, false);
        assert_eq!(l.roll.drawn, y + 1, "one pixel");
        let s = l.judge.step.unwrap();
        assert_eq!((s.late, s.jump), (40, false));
        let l = slow_song();
        l.roll_to(4_000, 4_000, false);
        let y = l.roll.drawn;
        let two = (4_000..).find(|&t| l.roll.step(l, t, t, false).px(l, t) == y + 2);
        let two = two.unwrap();
        assert_eq!(l.roll_to(two, two, false), y + 2);
        assert!(l.judge.step.unwrap().jump, "two pixels at once");
    }

    /// Paused, nothing moves; a page that moved all the same says so.
    #[test]
    fn a_step_while_paused_is_told() {
        let l = slow_song();
        assert_eq!(steps(l, true), []);
        l.roll.drawn -= 1;
        l.roll_to(12_016, 6_000, true);
        assert!(l.judge.step.unwrap().held);
    }

    /// Play after a pause (the 61 ms step of 2026-12-26): the words go by the
    /// clock from the press, the sound starts 150 ms on, and the player's
    /// next answer, a second later, puts that right with no step late. With
    /// the 0.7 s a pause used to throw away it found the song half a second
    /// ahead, and a step was.
    #[test]
    fn playing_on_after_a_pause_makes_no_step_late() {
        // the worst step: the song `off` ms from the clock at the answer
        let worst = |off: i32| {
            // (a line each 4 s, as the check's song has)
            let l = read(b"[00:00.00]a\n[00:04.00]b\n[00:08.00]c\n[00:12.00]d\n[00:16.00]e\n");
            l.roll_to(4_000, 4_000, true);
            let (mut worst, mut due) = (0, None);
            for t in 4_001..9_000u32 {
                let sung = if t < 5_050 {
                    t
                } else {
                    t.wrapping_add_signed(off)
                };
                // (its frame comes 12 ms after the pixel is seen to be due)
                if l.roll.step(l, t, sung, false).px(l, t) != l.roll.drawn {
                    let _ = due.get_or_insert(t + 12);
                }
                if due == Some(t) {
                    l.roll_to(t, sung, false);
                    due = None;
                    worst = worst.max(l.judge.step.take().map_or(0, |s| s.late));
                }
            }
            worst
        };
        assert!(worst(-150) <= 33, "{} ms late", worst(-150));
        assert!(worst(552) > 33, "the fault as it was: {}", worst(552));
    }

    /// A seek's glide and the stylus on the page are movements like any
    /// other, never the roll's.
    #[test]
    fn a_seek_and_a_drag_are_not_the_rolls() {
        let l = slow_song();
        l.roll_to(4_000, 4_000, false);
        for t in (4_016..4_400).step_by(16) {
            l.roll_to(t, t + 9_000, false);
            assert!(l.roll.seeks());
        }
        assert_eq!(l.judge.step, None, "a seek");
        l.judge.ask(Judge::ROLL);
        l.judge.drew(false, true);
        assert!(l.judge.paced.glides && !l.judge.paced.alone);
        let l = slow_song();
        l.judge.pen = true;
        for t in (4_000..6_000).step_by(16) {
            l.roll_to(t, t, false);
            l.judge.ask(Judge::OTHER);
            l.judge.drew(true, false);
            assert_eq!(l.judge.paced, rp_app::Paced::NONE, "the finger's frame");
        }
    }

    /// Close together, far apart, sung at once, and a wait of a minute: the
    /// words never go back, never jump, and the line sung stays near the
    /// middle.
    #[test]
    fn the_words_roll_steadily_whatever_the_song() {
        let songs: [&[u32]; 6] = [
            &[2_000, 5_000, 8_000, 11_000, 14_000, 17_000],
            // half a second apart, then a line every ten
            &[9_000, 9_500, 10_000, 10_500, 11_000, 21_000, 31_000, 41_000],
            // a minute's wait, then quick
            &[1_000, 4_000, 64_000, 64_400, 64_800, 65_200, 65_600],
            // two lines at one time, a line at the very start
            &[0, 0, 3_000, 3_000, 6_000, 6_000, 9_000],
            &[30_000],
            &[45_000, 48_000, 51_000],
        ];
        for times in songs {
            let mut file = std::string::String::new();
            for t in times {
                file += &std::format!(
                    "[{:02}:{:02}.{:03}]la\n",
                    t / 60_000,
                    t / 1000 % 60,
                    t % 1000
                );
            }
            let l = read(file.as_bytes());
            for late in [0, 120] {
                let end = times[times.len() - 1] + 9_000;
                let path = rolled(l, 0, end, 16, late);
                let mut fastest = 0;
                for w in path.windows(2) {
                    let by = w[1].1 - w[0].1;
                    assert!(by >= 0, "{times:?} {late}: back at {:?}", w[1]);
                    fastest = fastest.max(by);
                }
                // 100 px/s and a pixel's rounding, at 60 frames a second
                assert!(fastest <= 4, "{times:?} {late}: {fastest} px in a frame");
                for &(ms, y) in &path {
                    let Some(i) = l.at(ms) else { continue };
                    // (sung at one time, the last of them is the one lit)
                    let off = i as i32 * i32::from(ROW) - y;
                    assert!(
                        off.abs() <= 80,
                        "{times:?} {late}: line {i} {off} px off at {ms}"
                    );
                }
                assert_eq!(
                    path.last().unwrap().1,
                    (times.len() as i32 - 1) * i32::from(ROW),
                    "the last line rests in the middle"
                );
            }
        }
    }

    /// The speed itself changes gently: no lurch as a slow verse turns
    /// quick (the jump the feedback was about).
    #[test]
    fn the_speed_never_lurches() {
        let l = read(
            b"[00:04]a\n[00:08]b\n[00:12]c\n[00:12.5]d\n[00:13]e\n[00:13.5]f\n[00:14]g\n[00:20]h\n",
        );
        let y = |ms: i32| l.place(ms);
        for ms in (0..24_000).step_by(16) {
            let (a, b) = (y(ms + 200) - y(ms), y(ms + 400) - y(ms + 200));
            // px a second, a fifth of a second apart
            let turn = (b - a).abs() * 5 / 16;
            assert!(turn <= 12, "{turn} px/s in 0.2 s at {ms}");
        }
    }

    /// A seek rolls to its line in under half a second from no further than
    /// the page shows, forward and back; paused, nothing moves.
    #[test]
    fn a_seek_eases_and_a_pause_stands() {
        let mut file = std::string::String::new();
        for i in 0..60 {
            file += &std::format!("[{:02}:{:02}]la\n", i * 3 / 60, i * 3 % 60);
        }
        let l = read(file.as_bytes());
        for (from, to) in [(10_000u32, 150_000u32), (150_000, 9_000), (30_000, 33_500)] {
            let mut r = Roll::EMPTY.step(l, 1_000, from, false);
            let mut last = r.px(l, 1_000);
            let aim = (l.place(to as i32) + 8) >> 4;
            for t in (0..=640u32).step_by(16) {
                let now = 1_016 + t;
                r = r.step(l, now, to + t, false);
                let y = r.px(l, now);
                if t == 0 {
                    let far = (y - aim).abs();
                    assert!(
                        far <= SEEK_ROWS * i32::from(ROW) + 1,
                        "{from} to {to}: {far}"
                    );
                } else {
                    assert!(
                        (y - last).abs() <= 24,
                        "{from} to {to}: {last} to {y} at {t}"
                    );
                }
                last = y;
            }
            assert!(
                (last - aim).abs() <= 12,
                "{from} to {to}: {last}, not {aim}"
            );
        }
        l.roll = Roll::EMPTY.step(l, 1_000, 30_000, true);
        l.roll.drawn = l.roll.px(l, 1_000);
        l.shown = l.at(30_000);
        l.moved = 0;
        assert!(!l.moves(9_000, 30_000, true), "paused: no frames");
        assert!(l.moves(9_000, 38_000, false), "playing on");
    }

    /// An answer a little behind the clock never lights the line before.
    #[test]
    fn the_line_lit_never_flickers_back() {
        let l = read(b"[00:01]a\n[00:05]b\n[00:09]c\n");
        l.shown = Some(1);
        assert_eq!(l.lit(4_900), Some(1));
        assert_eq!(l.lit(4_000), Some(0), "sought back");
        assert_eq!(l.lit(9_000), Some(2));
    }
}
