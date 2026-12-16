//! Classic's "now playing" line (R708; the owner, 2026-12-11: "build a
//! music player app/widget for classic and make it look cool with
//! animations"): one glass line under the weather widget, there whether or
//! not a song is in the player, put on or taken off in Edit Today (R810:
//! shown only with a song, it was "gone" on the owner's second visit, after
//! a game had stopped the music, with no way to put it back). The turning
//! record, the song's title and
//! artist, the decoder's eight meters and the black-glass Music page's
//! own orb keys (Back, Play or Pause, Next); a tap on the line opens the
//! Music page.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's Today plug-in for
//! Media Player showed the title and three flat keys, still, and polled
//! the player's window; Android's media notification is a cover and keys.
//! Ours reads the one player the Music page reads (`CARDPLAY`, so the two
//! never disagree), moves only while the song does (nothing drawn at rest:
//! Classic's no-CPU-at-rest rule), turns its 64-pixel record on the CPU
//! from the page's own sine table, and holds only the Play key's picture
//! while nothing plays, none at all when it is taken off.

use rp_app::kit::{self, DIM, KeyState, TEXT};
use rp_app::turn;
use rp_app::{Cmd, Frame, Rect};
use rp_app::{Ctx, NetAsk, Pic, Text};

/// The line's height.
pub const LINE_H: u16 = 76;

/// The orb pictures it reads: Back, Next, Play, Pause (the Music page's,
/// `MUSO?`), each `(stem, side)`.
const ORBS: [(&[u8; 5], u16); 4] = [
    (b"MUSOB", 40),
    (b"MUSON", 40),
    (b"MUSOP", 64),
    (b"MUSOH", 64),
];

/// The record's label color when it has no cover to show (the page's
/// sleeve color).
const SLEEVE: u32 = 0xFF3A_2E5C;

/// What the player said: the song's number, held or playing, its seconds
/// and its meters.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Play {
    /// The song's number in the card's list.
    pub n: u8,
    /// Paused.
    pub held: bool,
    /// Seconds played.
    pub secs: u32,
    /// The decoder's eight meters, 0..=15.
    pub meters: [u8; 8],
}

/// The player's answer read (`P n secs part mmmmmmmm`, `H ...` or `S`).
#[must_use]
pub fn play_of(body: &[u8]) -> Option<Play> {
    let mut w = body.split(|c| c.is_ascii_whitespace());
    let held = match w.next()? {
        b"P" => false,
        b"H" => true,
        _ => return None,
    };
    let n = core::str::from_utf8(w.next()?).ok()?.parse().ok()?;
    let secs = w
        .next()
        .and_then(|s| core::str::from_utf8(s).ok()?.parse().ok())
        .unwrap_or(0);
    let _part = w.next();
    let mut meters = [0u8; 8];
    if let Some(m) = w.next().filter(|m| m.len() == 8) {
        for (o, c) in meters.iter_mut().zip(m) {
            *o = (*c as char).to_digit(16).unwrap_or(0) as u8;
        }
    }
    Some(Play {
        n,
        held,
        secs,
        meters,
    })
}

/// A word for the player from a key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Want {
    Pause,
    Song(u8),
}

/// The question out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ask {
    State,
    Word,
    Song(u8),
    Orb(u8),
}

/// The line's state.
pub struct Now {
    /// On the desktop (Edit Today's "Music player").
    on: bool,
    /// The player has answered since the line came up.
    known: bool,
    play: Option<Play>,
    /// The song whose words were read, and the words.
    song: Option<u8>,
    title: Text<48>,
    by: Text<48>,
    orbs: [Option<Pic>; 4],
    /// Orbs the card hasn't got (asked once; keys drawn plainly).
    orbs_missing: u8,
    label: Option<(Pic, u8)>,
    bars: [u8; 8],
    asking: Option<Ask>,
    want: Option<Want>,
    /// The player's state is to be asked again.
    due: bool,
}

impl Default for Now {
    fn default() -> Self {
        Self::new()
    }
}

impl Now {
    /// No song yet: the player asked at the first chance.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            on: true,
            known: false,
            play: None,
            song: None,
            title: Text::EMPTY,
            by: Text::EMPTY,
            orbs: [None; 4],
            orbs_missing: 0,
            label: None,
            bars: [0; 8],
            asking: None,
            want: None,
            due: true,
        }
    }

    /// Whether the line is on the desktop.
    #[must_use]
    pub const fn shown(&self) -> bool {
        self.on
    }

    /// The line put on the desktop or taken off (its pictures given back
    /// at the next draw, [`Self::tidy`]).
    pub fn set_on(&mut self, on: bool) {
        (self.on, self.due) = (on, true);
        if !on {
            (self.play, self.known, self.want) = (None, false, None);
        }
    }

    /// Off: the pictures it held given back.
    pub fn tidy(&mut self, cx: &Ctx) {
        if !self.on && (self.label.is_some() || self.orbs.iter().any(Option::is_some)) {
            self.forget(cx);
        }
    }

    /// The player asked again on the next chance (the desktop drawn again,
    /// a program closed): a song started elsewhere shows up.
    pub fn refresh(&mut self) {
        self.due = true;
    }

    /// Whether the line has motion to make (the record turning, a meter
    /// falling).
    #[must_use]
    pub fn moving(&self) -> bool {
        self.play.is_some_and(|p| !p.held) || self.bars.iter().any(|&b| b > 0)
    }

    /// A tick: the meters stepped (up at once, down a step in three
    /// ticks), the player asked again; whether it still moves.
    pub fn tick(&mut self) -> bool {
        let want = self
            .play
            .filter(|p| !p.held)
            .map_or([0; 8], |p| p.meters.map(|m| m * 16));
        for (b, w) in self.bars.iter_mut().zip(want) {
            *b = if w >= *b {
                w
            } else {
                b.saturating_sub(6).max(w)
            };
        }
        if self.play.is_some() {
            self.due = true;
        }
        self.moving()
    }

    /// Key `k` (0 Back, 1 Play or Pause, 2 Next) pressed.
    pub fn press(&mut self, k: u8) {
        let Some(p) = self.play else {
            // nothing in the player: Play starts the card's first song
            if k == 1 {
                self.want = Some(Want::Song(0));
            }
            return;
        };
        self.want = match k {
            0 if p.n > 0 => Some(Want::Song(p.n - 1)),
            1 => Some(Want::Pause),
            2 => Some(Want::Song(p.n.saturating_add(1))),
            _ => None,
        };
    }

    /// The line's next question for the card, if any.
    pub fn ask(&mut self) -> Option<NetAsk> {
        if self.asking.is_some() || !self.on {
            return None;
        }
        let mut d = [0u8; 4];
        let (ask, what, arg): (Ask, &'static [u8], Text<64>) = if let Some(w) = self.want.take() {
            let arg = match w {
                Want::Pause => Text::of(b"pause"),
                Want::Song(n) => Text::of(num(n, &mut d)),
            };
            (Ask::Word, b"CARDPLAY", arg)
        } else if let Some(p) = self.play.filter(|p| self.song != Some(p.n)) {
            (Ask::Song(p.n), b"CARDSONG", Text::of(num(p.n, &mut d)))
        } else if let Some(k) = (0..ORBS.len() as u8).find(|&k| {
            // nothing playing shows Play alone
            (self.play.is_some() || (self.known && k == 2))
                && self.orbs[usize::from(k)].is_none()
                && self.orbs_missing & 1 << k == 0
        }) {
            (Ask::Orb(k), b"CARDPACK", Text::of(ORBS[usize::from(k)].0))
        } else if core::mem::take(&mut self.due) {
            (Ask::State, b"CARDPLAY", Text::of(b"state"))
        } else {
            return None;
        };
        self.asking = Some(ask);
        Some(NetAsk { what, arg })
    }

    /// Whether the last question was the line's.
    #[must_use]
    pub const fn asked(&self) -> bool {
        self.asking.is_some()
    }

    /// The card's answer to the line's question; whether the desktop draws
    /// again, and whether it moves.
    pub fn answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> (bool, bool) {
        let Some(ask) = self.asking.take() else {
            return (false, false);
        };
        let was = self.play;
        match ask {
            Ask::State | Ask::Word => {
                let known = core::mem::replace(&mut self.known, true);
                self.play = if ok && self.on { play_of(body) } else { None };
                // (once, as the song goes: the Play key's picture is kept)
                if self.play.is_none() && was.is_some() {
                    self.forget(cx);
                }
                if !known {
                    return (true, self.moving());
                }
            }
            Ask::Song(n) => {
                self.song = Some(n);
                let mut lines = body.split(|&c| c == b'\n');
                let title = lines.next().filter(|_| ok).unwrap_or(&[]);
                let artist = lines.next().filter(|_| ok).unwrap_or(&[]);
                self.title = Text::of(title);
                self.by = Text::of(artist);
            }
            Ask::Orb(k) => {
                let side = ORBS[usize::from(k)].1;
                let n = usize::from(side) * usize::from(side);
                let pic = cx
                    .pics
                    .filter(|_| ok && body.len() >= n * 4)
                    .and_then(|pics| {
                        let p = pics.alloc(side, side)?;
                        pics.write(p, |px| {
                            for (o, b) in px.iter_mut().zip(body.as_chunks::<4>().0) {
                                *o = u32::from_le_bytes(*b);
                            }
                        });
                        Some(p)
                    });
                if pic.is_none() {
                    self.orbs_missing |= 1 << k;
                }
                self.orbs[usize::from(k)] = pic;
            }
        }
        let redraw = self.play != was || !matches!(ask, Ask::State);
        (redraw, self.moving())
    }

    /// The line's pictures given back (no song: a desktop with no music
    /// holds no music pictures).
    fn forget(&mut self, cx: &Ctx) {
        if let Some(pics) = cx.pics {
            for p in self.orbs.iter_mut().filter_map(Option::take) {
                pics.free(p);
            }
            if let Some((p, _)) = self.label.take() {
                pics.free(p);
            }
        }
        self.orbs_missing = 0;
        self.song = None;
        self.bars = [0; 8];
    }

    /// The line drawn at content `r` (its top `y` on the screen): its tap
    /// targets, `(rect, k)` with 0 Back, 1 Play or Pause, 2 Next and 3 the
    /// line itself.
    pub fn draw(&mut self, f: &mut Frame, cx: &Ctx, r: Rect, y: i32) -> [(Rect, u8); 4] {
        let mut hits = [(Rect::new(0, 0, 0, 0), 3u8); 4];
        let idle = self.play.is_none();
        let p = self.play.unwrap_or(Play {
            n: 0,
            held: true,
            secs: 0,
            meters: [0; 8],
        });
        let Some(line) = kit::panel_at(f, cx, r.x, y, r.w, r.h) else {
            return hits;
        };
        hits[3] = (line, 3);
        let at = |d: u16| u16::try_from(y + i32::from(d)).ok();
        // the record, turning at 33 1/3 while it plays
        let side = turn::SIDE as u16;
        if let (Some(pics), Some(ly)) = (cx.pics, at(6)) {
            let a = if p.held {
                self.label.map_or(0, |(_, t)| t)
            } else {
                ((u64::from(cx.ms) * 256 / 1800) & 255) as u8
            };
            if self.label.is_none_or(|(_, t)| t != a) {
                if let Some((old, _)) = self.label.take() {
                    pics.free(old);
                }
                self.label = pics.alloc_exact(side, side).map(|pic| {
                    pics.write(pic, |out| turn::label(a, turn::SIDE, record, out));
                    (pic, a)
                });
            }
            if let Some((pic, _)) = self.label {
                f.push(Cmd::Pic {
                    x: r.x + 6,
                    y: ly as i16,
                    pic,
                });
            }
        }
        // the song's words
        let tx = r.x + 80;
        let title: &[u8] = if idle {
            if self.known {
                b"Nothing playing"
            } else {
                b"Music"
            }
        } else if self.title.is_empty() {
            b"Playing"
        } else {
            self.title.get()
        };
        if let Some(ty) = at(32) {
            kit::text(f, tx, ty, cx.fonts.ui, TEXT, cut(title, 15));
        }
        let mut line2 = [0u8; 40];
        let mut clock = [0u8; 8];
        let n = join(
            &mut line2,
            &[
                if p.held { &b"PAUSED  "[..] } else { b"" },
                cut(self.by.get(), 12),
                if self.by.is_empty() { b"" } else { b"  " },
                time(p.secs, &mut clock),
            ],
        );
        if let Some(ty) = at(56).filter(|_| !idle) {
            kit::text(f, tx, ty, cx.fonts.label, DIM, &line2[..n]);
        }
        // the meters, small beside the name
        let mx = tx + 132;
        for (k, &b) in self.bars.iter().enumerate().filter(|_| !idle) {
            let h = (u32::from(b) * 22 / 240).max(2) as u16;
            let t = u32::from(h) * 255 / 22;
            let color = 0xFF00_0000 | (13 + 140 * t / 255) << 16 | (60 + 160 * t / 255) << 8 | 0xF0;
            if let Some(by) = at(36 - h) {
                f.push(Cmd::Fill {
                    r: Rect::new(mx + k as u16 * 6, by, 4, h),
                    color,
                });
            }
        }
        // the orb keys: Back and Next at 40, Play or Pause at 64
        let right = r.right() - 10;
        let play = if p.held { 2 } else { 3 };
        for (k, orb, side, x) in [
            (0u8, 0usize, 40u16, right - 40 - 8 - 64 - 8 - 40),
            (1, play, 64, right - 40 - 8 - 64),
            (2, 1, 40, right - 40),
        ] {
            if idle && k != 1 {
                continue;
            }
            let Some(oy) = at((LINE_H - side) / 2) else {
                continue;
            };
            let key = Rect::new(x, oy, side, side);
            hits[usize::from(k)] = (key, k);
            match self.orbs[orb] {
                Some(pic) => f.push(Cmd::Pic {
                    x,
                    y: oy as i16,
                    pic,
                }),
                None => {
                    // drawn plainly while its picture isn't in (never
                    // nothing: the owner's rule)
                    kit::key(f, cx, key, KeyState::Rest);
                    let sign: &[u8] = match k {
                        0 => b"|<",
                        1 if p.held => b">",
                        1 => b"||",
                        _ => b">|",
                    };
                    kit::centred(f, key, oy + side / 2 + 6, cx.fonts.label, TEXT, sign);
                }
            }
        }
        hits
    }
}

/// The widget's record (`turn::SIDE` a side): the label in the sleeve's
/// color with a pale band across it, so its turning shows; the rim and the
/// spindle hole are `turn::label`'s.
fn record(x: usize, y: usize) -> u32 {
    let half = turn::SIDE as i32 / 2;
    let (dx, dy) = (x as i32 - half, y as i32 - half);
    let r2 = dx * dx + dy * dy;
    if r2 < (half * 2 / 5) * (half * 2 / 5) {
        // the label: its printed band across the middle
        if dy.abs() < half / 9 {
            0xFFD8_D0EE
        } else {
            SLEEVE
        }
    } else {
        // the vinyl: grooves as rings, light and dark (alike at any turn)
        let ring = (isqrt(r2 as u32) / 2) & 1;
        if ring == 0 { 0xFF16_161C } else { 0xFF22_222A }
    }
}

fn isqrt(v: u32) -> u32 {
    let mut r = 0u32;
    while (r + 1) * (r + 1) <= v {
        r += 1;
    }
    r
}

/// `s` cut to `n` characters (an ellipsis-free cut at a char boundary).
fn cut(s: &[u8], n: usize) -> &[u8] {
    let mut end = s.len().min(n);
    while end > 0 && end < s.len() && s[end] & 0xC0 == 0x80 {
        end -= 1;
    }
    &s[..end]
}

/// `n` as decimal digits in `buf`.
fn num(n: u8, buf: &mut [u8; 4]) -> &[u8] {
    let mut v = n;
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + v % 10;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    &buf[i..]
}

/// Seconds as `m:ss`.
fn time(secs: u32, buf: &mut [u8; 8]) -> &[u8] {
    let (m, s) = ((secs / 60).min(999), secs % 60);
    let mut i = 0;
    if m >= 100 {
        buf[i] = b'0' + (m / 100) as u8;
        i += 1;
    }
    if m >= 10 {
        buf[i] = b'0' + (m / 10 % 10) as u8;
        i += 1;
    }
    buf[i] = b'0' + (m % 10) as u8;
    buf[i + 1] = b':';
    buf[i + 2] = b'0' + (s / 10) as u8;
    buf[i + 3] = b'0' + (s % 10) as u8;
    &buf[..i + 4]
}

/// The pieces joined into `out`; their length.
fn join(out: &mut [u8], parts: &[&[u8]]) -> usize {
    let mut n = 0;
    for p in parts {
        let take = p.len().min(out.len() - n);
        out[n..n + take].copy_from_slice(&p[..take]);
        n += take;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_players_answer_is_read_with_its_meters() {
        let p = play_of(b"P 3 102 230 f0804c21\n").unwrap();
        assert_eq!((p.n, p.held, p.secs), (3, false, 102));
        assert_eq!(p.meters, [15, 0, 8, 0, 4, 12, 2, 1]);
        assert!(play_of(b"H 0 5 1\n").unwrap().held);
        assert_eq!(play_of(b"S\n"), None);
        assert_eq!(play_of(b"P x\n"), None);
    }

    #[test]
    fn times_and_numbers_read_plainly() {
        let mut b = [0u8; 8];
        assert_eq!(time(102, &mut b), b"1:42");
        assert_eq!(time(3725, &mut b), b"62:05");
        let mut d = [0u8; 4];
        assert_eq!(num(0, &mut d), b"0");
        assert_eq!(num(201, &mut d), b"201");
        assert_eq!(cut("héllo".as_bytes(), 2), b"h");
    }

    #[test]
    fn the_record_turns_visibly() {
        // the band across the label: a turned record differs, a full turn
        // is the same
        let mut a = [0u32; turn::SIDE * turn::SIDE];
        let mut b = a;
        let mut c = a;
        turn::label(0, turn::SIDE, record, &mut a);
        turn::label(64, turn::SIDE, record, &mut b);
        turn::label(0, turn::SIDE, record, &mut c);
        assert_ne!(a, b);
        assert_eq!(a, c);
    }
}
