//! The Radio widget (R1146, look A): the station's picture, LIVE, its name
//! and its kind of music, and Back, Stop and Next among the stations saved.
//!
//! Iterate, don't imitate (rule 0): a phone's radio widget is its app's
//! last notification, dead once the app is. Ours reads the one player every
//! page reads and the stations as Radio keeps them, so a press plays with
//! no app opened; the player is asked every two seconds as a station comes
//! in and every five as it plays, and not at all with it stopped or no one
//! there. A long name fades at the glass's edge: nothing moves at rest.

use rp_app::kit::{self, DIM, KeyState, TEXT};
use rp_app::{Argb, Cmd, Ctx, Frame, NetAsk, Rect, Text};

use crate::home::ink;

/// The stations saved, in the store's two records (Radio's own).
const RECORDS: [&[u8]; 2] = [b"Music radio", b"Music radio 2"];
/// The station played last, by Radio or from here, and Music's word that it
/// was a station and no song: Music's own two records, so that each shows
/// what the other played.
const LAST: &[u8] = b"Music station";
const RESUME: &[u8] = b"Music resume";
/// The place of a station played last that is not among those saved.
const LOOSE: u8 = 16;
/// The longest line of a station.
const LINE: usize = 321;
const EACH: usize = 8;
/// The player's number for a station.
const STATION: &[u8] = b"255";
/// The player asked again: as a station comes in, and as it plays, ms.
const AGAIN: (u32, u32) = (2000, 5000);

/// Where the player stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// No station.
    Off,
    Coming,
    Live,
    /// It couldn't be had (the player's number for why).
    Failed(u8),
}

/// What a key wants of the player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Want {
    Play,
    Stop,
}

pub struct Radio {
    /// How many there are, which is shown, and its words.
    n: u8,
    at: u8,
    name: Text<48>,
    by: Text<24>,
    phase: Phase,
    want: Option<Want>,
    asked: bool,
    /// When the player is asked next.
    due: Option<u32>,
    here: bool,
    /// The stations are to be read again (Radio may have changed them
    /// while it was open).
    stale: bool,
    alone: bool,
    /// The station shown is to be kept as the last played.
    keep: bool,
    /// The station's picture, in a slot lent it, and what it is of: its
    /// colors, or [`LOGO`].
    pic: Option<(rp_app::Pic, u32)>,
    /// The station shown (its address's hash), whether the directory knows
    /// it, and how far its logo was looked for.
    id: u32,
    listed: bool,
    logo: Logo,
    /// Whose logo the picture is, if it is one.
    logo_of: u32,
    /// The question asked is for its logo, and the station it was of.
    of: Option<u32>,
    ms: u32,
}

/// How far a station's own logo was looked for (R1050).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Logo {
    /// Not yet: a moment off, so nothing is painted in its place.
    No,
    /// Not among those the card keeps: found once the station plays.
    Kept,
    /// Being found: asked again then (ms).
    Coming(u32),
    /// Shown, or there is none.
    Done,
}

/// [`Radio::pic`]'s picture is the station's logo, no kind of music's.
const LOGO: u32 = u32::MAX;
/// A logo being found is asked for again, ms.
const LOGO_AGAIN: u32 = 500;

/// The fields of a station's line: its name (its address's host where it
/// has none), and its kind of music.
/// (and whether the directory knows it).
fn read(line: &[u8]) -> (&[u8], &[u8], &[u8], bool) {
    let mut f = line.split(|&c| c == b'\t');
    let url = f.next().unwrap_or(&[]);
    let mut name = f.next().unwrap_or(&[]);
    if name.is_empty() {
        let rest = url.splitn(2, |&c| c == b':').nth(1).unwrap_or(url);
        let rest = rest.strip_prefix(b"//").unwrap_or(rest);
        name = rest.split(|&c| c == b'/').next().unwrap_or(rest);
    }
    let by = f.next().unwrap_or(&[]);
    let by = by.split(|&c| c == b',').next().unwrap_or(&[]);
    let listed = f.nth(1).is_some_and(|c| c.starts_with(b"radio:"));
    (url, name, by, listed)
}

/// FNV-1a, to know an address again.
fn known(url: &[u8]) -> u32 {
    url.iter().fold(0x811C_9DC5, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// The station played last.
#[inline(never)]
fn last(cx: &Ctx, take: &mut dyn FnMut(&[u8])) {
    let mut b = [0u8; LINE];
    if rp_app::menu::load(cx, LAST, &mut b) && b[0] != 0 {
        take(b.split(|&c| c == b'\n' || c == 0).next().unwrap_or(&[]));
    }
}

/// Every station's line, in order. (A record at a time: both at once passed
/// the stack's 4 KB; and never inlined, or its callers have the buffer once
/// for each time they call it.)
#[inline(never)]
fn each(cx: &Ctx, take: &mut dyn FnMut(u8, &[u8])) {
    let mut n = 0;
    let mut b = [0u8; EACH * LINE];
    for name in RECORDS {
        b.fill(0);
        if !rp_app::menu::load(cx, name, &mut b) {
            continue;
        }
        let lines = b.split(|&c| c == b'\n' || c == 0);
        for l in lines.filter(|l| !l.is_empty()).take(EACH) {
            take(n, l);
            n += 1;
        }
    }
}

impl Radio {
    pub const NEW: Self = Self {
        n: 0,
        at: 0,
        name: Text::EMPTY,
        by: Text::EMPTY,
        phase: Phase::Off,
        want: None,
        asked: false,
        due: None,
        here: false,
        stale: true,
        alone: false,
        keep: false,
        pic: None,
        id: 0,
        listed: false,
        logo: Logo::Done,
        logo_of: 0,
        of: None,
        ms: 0,
    };

    pub const fn asked(&self) -> bool {
        self.asked
    }

    pub const fn on(&self) -> bool {
        matches!(self.phase, Phase::Coming | Phase::Live)
    }

    /// Whether someone is there to see it. If not the player isn't asked.
    pub fn looked_at(&mut self, yes: bool) {
        self.alone = !yes;
        if yes {
            self.stale = true;
            self.due = Some(self.ms);
        }
    }

    /// Whether the shown page has it: come to, the stations are read and
    /// the player asked.
    pub fn check(&mut self, cx: &Ctx, here: bool) {
        self.ms = cx.ms;
        if core::mem::take(&mut self.keep) {
            self.show(cx, self.at);
            let at = self.at;
            each(cx, &mut |k, l| {
                if k == at {
                    let _ = rp_app::menu::save(cx, LAST, l);
                }
            });
            let _ = rp_app::menu::save(cx, RESUME, &[2, 0, 0, 0, 0, 0, 0]);
        }
        self.stations(cx, here);
        self.picture(cx);
    }

    /// The picture made as the station's kind of music is another, or its
    /// slot was taken; given back off the page.
    fn picture(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        let there = self.pic.is_some_and(|(p, _)| pics.lent(p));
        if !there && self.pic.is_some_and(|(_, was)| was == LOGO) {
            self.look();
        }
        // (its logo looked for: what is up stays the moment it takes)
        if self.here && self.logo == Logo::No && self.any() {
            return;
        }
        let k = rp_app::stations::tile_of(self.by.get());
        let its = |was| was == k || (was == LOGO && self.logo_of == self.id);
        if there && self.here && self.pic.is_some_and(|(_, was)| its(was)) {
            return;
        }
        if let Some((p, _)) = self.pic.take().filter(|_| there) {
            pics.free(p);
        }
        if !self.here || !self.any() {
            return;
        }
        if let Some(p) = pics.alloc_lent(SIDE, SIDE, true) {
            pics.write(p, |px| paint(rp_app::turn::PAIRS[k as usize], px));
            self.pic = Some((p, k));
        }
    }

    /// The station's logo to be looked for, if it may have one.
    const fn look(&mut self) {
        self.logo = if self.listed { Logo::No } else { Logo::Done };
    }

    /// The question for its logo, if one is due: the card's as it is come
    /// to; found and made only while it plays, the network up for it.
    fn ask_logo(&mut self) -> Option<NetAsk> {
        let past = |t: u32| self.ms.wrapping_sub(t) < u32::MAX / 2;
        let how = match self.logo {
            _ if !self.here || self.alone || !self.any() => return None,
            Logo::No => b'0',
            Logo::Kept if self.phase == Phase::Live => b'1',
            Logo::Coming(at) if past(at) => b'2',
            _ => return None,
        };
        self.of = Some(self.id);
        Some(NetAsk {
            what: b"CARDLOGO",
            arg: Text::of(&[b'a' + self.at, how]),
        })
    }

    /// Its answer: the logo [`SIDE`] a side, `-` while it is being found,
    /// or none.
    fn logo_in(&mut self, of: u32, ok: bool, body: &[u8], cx: &Ctx) -> bool {
        if of != self.id {
            // (another station since: its own is asked for)
            return false;
        }
        let first = self.logo == Logo::No;
        self.logo = match (ok, body.len()) {
            (true, 1) => Logo::Coming(cx.ms.wrapping_add(LOGO_AGAIN)),
            (false, _) if first => Logo::Kept,
            _ => Logo::Done,
        };
        let side = usize::from(SIDE);
        let px = body.as_chunks::<4>().0;
        let Some(pics) = cx.pics.filter(|_| ok && px.len() == side * side) else {
            // (a kind of music's picture in its place, painted as drawn)
            return first;
        };
        if let Some((p, _)) = self.pic.take().filter(|(p, _)| pics.lent(*p)) {
            pics.free(p);
        }
        if let Some(p) = pics.alloc_lent(SIDE, SIDE, true) {
            pics.write(p, |to| {
                glass(to, |u, v, _| {
                    let at = px[(v / 4) as usize * side + (u / 4) as usize];
                    let [b, g, r, _] = at.map(u32::from);
                    [r, g, b]
                });
            });
            (self.pic, self.logo_of) = (Some((p, LOGO)), of);
        }
        true
    }

    /// The stations read as the page is come to.
    fn stations(&mut self, cx: &Ctx, here: bool) {
        let was = core::mem::replace(&mut self.here, here);
        if !here || (was && !self.stale) {
            return;
        }
        self.stale = false;
        let mut id = None;
        last(cx, &mut |l| id = Some(known(read(l).0)));
        let (n, at) = (&mut self.n, &mut self.at);
        (*n, *at) = (0, if id.is_some() { LOOSE } else { 0 });
        each(cx, &mut |k, l| {
            if *at == LOOSE && id == Some(known(read(l).0)) {
                *at = k;
            }
            *n = k + 1;
        });
        self.show(cx, self.at);
        self.due = Some(cx.ms);
    }

    /// Station `at` shown.
    fn show(&mut self, cx: &Ctx, at: u8) {
        self.at = at;
        let (name, by) = (&mut self.name, &mut self.by);
        (*name, *by) = (Text::EMPTY, Text::EMPTY);
        let (mut id, mut listed) = (0, false);
        let mut take = |l: &[u8]| {
            let (url, n, b, on) = read(l);
            (*name, *by) = (Text::of(n), Text::of(b));
            (id, listed) = (known(url), on);
        };
        if at == LOOSE {
            last(cx, &mut take);
        } else {
            each(cx, &mut |k, l| {
                if k == at {
                    take(l);
                }
            });
        }
        if (id, listed) != (self.id, self.listed) {
            (self.id, self.listed) = (id, listed);
            self.look();
        }
    }

    /// Key `k` (0 Back, 1 Stop or Play, 2 Next): the station beside it
    /// plays, round the ends.
    pub fn press(&mut self, k: u8, ms: u32) {
        self.ms = ms;
        if !self.any() || (k != 1 && self.n == 0) {
            return;
        }
        if k == 1 && self.on() {
            self.want = Some(Want::Stop);
            self.phase = Phase::Off;
            return;
        }
        match k {
            0 => self.at = self.at.min(self.n).checked_sub(1).unwrap_or(self.n - 1),
            2 => self.at = if self.at + 1 < self.n { self.at + 1 } else { 0 },
            _ => {}
        }
        self.want = Some(Want::Play);
        self.phase = Phase::Coming;
        self.keep = true;
    }

    /// Whether there is a station to play.
    const fn any(&self) -> bool {
        self.n > 0 || self.at == LOOSE
    }

    /// The station shown: its name and its kind of music.
    #[cfg(test)]
    pub fn shown(&self) -> (&[u8], &[u8]) {
        (self.name.get(), self.by.get())
    }

    /// The next question for the player, if one is due.
    pub fn ask(&mut self) -> Option<NetAsk> {
        if self.asked {
            return None;
        }
        let past = |t: u32| self.ms.wrapping_sub(t) < u32::MAX / 2;
        let ask = match self.want.take() {
            Some(Want::Play) => NetAsk {
                what: b"CARDSTATION",
                arg: Text::of(&[b'a' + self.at]),
            },
            Some(Want::Stop) => NetAsk {
                what: b"CARDPLAY",
                arg: Text::of(b"stop"),
            },
            None if self.here && !self.alone && self.due.is_some_and(past) => NetAsk {
                what: b"CARDPLAY",
                arg: Text::of(b"state"),
            },
            None => {
                let ask = self.ask_logo();
                self.asked = ask.is_some();
                return ask;
            }
        };
        (self.asked, self.due) = (true, None);
        Some(ask)
    }

    /// Its answer, the player's state: whether the widget looks another way.
    pub fn answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> bool {
        self.ms = cx.ms;
        self.asked = false;
        if let Some(of) = self.of.take() {
            return self.logo_in(of, ok, body, cx);
        }
        if self.want.is_some() {
            // (a key since: what was asked before it says nothing of it)
            return false;
        }
        let was = self.phase;
        self.phase = if ok { phase(body) } else { Phase::Off };
        let on = match self.phase {
            Phase::Coming => AGAIN.0,
            Phase::Live => AGAIN.1,
            _ => {
                self.due = None;
                return self.phase != was;
            }
        };
        self.due = Some(cx.ms.wrapping_add(on));
        self.phase != was
    }

    /// When the player is asked next.
    pub fn next(&self) -> Option<u32> {
        if !self.here || self.alone || self.asked {
            return None;
        }
        let soon = match self.logo {
            Logo::Coming(at) => Some(at),
            _ => None,
        };
        let at = match (self.due, soon) {
            (Some(a), Some(b)) if a.wrapping_sub(b) < u32::MAX / 2 => b,
            (a, b) => a.or(b)?,
        };
        let past = self.ms.wrapping_sub(at) < u32::MAX / 2;
        Some(if past { self.ms.wrapping_add(30) } else { at })
    }

    pub fn draw(&self, f: &mut Frame, cx: &Ctx, r: Rect, key: &mut dyn FnMut(Rect, u8)) {
        let art = Rect::new(r.x + 14, r.y + 16, SIDE, SIDE);
        match self.pic {
            Some((pic, _)) if cx.pics.is_some_and(|p| p.lent(pic)) => f.push(Cmd::Pic {
                x: art.x,
                y: art.y as i16,
                pic,
            }),
            // (its logo is a moment off)
            _ if self.logo == Logo::No && self.any() => bare(f, art),
            _ => plain(f, art, self.by.get()),
        }
        let x = art.right() + 12;
        let (c, says): (Argb, &[u8]) = match self.phase {
            Phase::Live => (RED, b"LIVE"),
            Phase::Coming => (RED, b"TUNING"),
            Phase::Failed(_) => (GRAY, b"NO SOUND"),
            Phase::Off => (GRAY, b"RADIO"),
        };
        f.tint(Rect::new(x, r.y + 25, 8, 8), kit::keep(c));
        kit::text(f, x + 14, r.y + 34, cx.fonts.label, DIM, says);
        let (name, by): (&[u8], &[u8]) = if self.any() {
            (self.name.get(), self.by.get())
        } else {
            (b"No stations", b"Add one")
        };
        faded(f, cx, (x, r.y + 60, r.right() - 8), TEXT, name);
        faded(f, cx, (x, r.y + 84, r.right() - 8), DIM, by);
        let w = (r.w - 24 - 16) / 3;
        for k in 0..3u16 {
            let b = Rect::new(r.x + 12 + k * (w + 8), r.bottom() - 56, w, 44);
            let lit = k == 1 && self.on();
            let st = if lit { KeyState::On } else { KeyState::Rest };
            kit::key(f, cx, b, st);
            sign(f, cx, b, k, lit);
            if self.any() {
                key(b, k as u8);
            }
        }
    }
}

/// The square of LIVE, and with nothing playing.
const RED: Argb = 0xFFE5_3935;
const GRAY: Argb = 0xFF8A_9099;

/// The player's state: its first line's song a station, and how it stands
/// ("R c", "R p name<TAB>title", "R f why status").
fn phase(body: &[u8]) -> Phase {
    let mut lines = body.split(|&c| c == b'\n');
    let mut w = lines.next().unwrap_or(&[]).split(|&c| c == b' ');
    let playing = matches!(w.next(), Some(b"P" | b"H")) && w.next() == Some(STATION);
    let r = lines.find_map(|l| l.strip_prefix(b"R "));
    match r.and_then(|r| r.first()) {
        Some(b'f') => {
            let why = r.and_then(|r| r.get(2)).map_or(4, |c| c.wrapping_sub(b'0'));
            Phase::Failed(why)
        }
        Some(b'p') if playing => Phase::Live,
        Some(_) if playing => Phase::Coming,
        _ => Phase::Off,
    }
}

/// `s` from `x`, baseline `y`, thinning away before `to` where it is longer.
fn faded(f: &mut Frame, cx: &Ctx, (x, y, to): (u16, u16, u16), c: Argb, s: &[u8]) {
    let font = cx.fonts.ui;
    let room = to - x;
    if font.width(s) <= room {
        return kit::text(f, x, y, font, c, s);
    }
    let mut at = x;
    for k in 0..s.len() {
        let w = font.width(&s[k..=k]);
        let left = to.saturating_sub(at + w);
        if at + w > to {
            break;
        }
        // (whole until 40 px from the edge)
        let a = u32::from(left.min(40)) * 255 / 40;
        let a = (c >> 24) * a.max(24) / 255;
        kit::text(f, at, y, font, kit::alpha(c, a as u8), &s[k..=k]);
        at += w;
    }
}

/// Key `k`'s mark: Back, Stop (`lit`) or Play, Next.
fn sign(f: &mut Frame, cx: &Ctx, b: Rect, k: u16, lit: bool) {
    let (x, y) = (b.x + b.w / 2, b.y + b.h / 2);
    if lit {
        return ink(f, cx, true, Rect::new(x - 6, y - 6, 12, 12));
    }
    for i in 0..7u16 {
        let col = match k {
            0 => x + 5 - 2 * i,
            _ => x - 7 + 2 * i,
        };
        ink(f, cx, false, Rect::new(col, y - 7 + i, 2, 14 - 2 * i));
    }
    match k {
        0 => ink(f, cx, false, Rect::new(x - 10, y - 7, 2, 14)),
        2 => ink(f, cx, false, Rect::new(x + 8, y - 7, 2, 14)),
        _ => {}
    }
}

/// The station's picture's side.
const SIDE: u16 = 80;

/// The station's picture while it has no slot: the tile Radio draws.
fn plain(f: &mut Frame, r: Rect, by: &[u8]) {
    bare(f, r);
    let side = r.w * 56 / 100;
    let t = Rect::new(r.x + (r.w - side) / 2, r.y + (r.h - side) / 2, side, side);
    rp_app::stations::tile(f, t, by, &Some);
}

/// The black glass it stands on.
fn bare(f: &mut Frame, r: Rect) {
    for k in 0..4u16 {
        let c = 0x1A - 5 * u32::from(k);
        f.push(Cmd::Fill {
            r: Rect::new(r.x, r.y + k * r.h / 4, r.w, r.h / 4),
            color: kit::keep(0xFF00_0000 | c << 16 | c << 8 | (c + 4)),
        });
    }
}

/// The station's picture of the picked look: a sun cut by bars over a sea,
/// in the two colors of its kind of music, a rounded tile on black glass
/// with the gloss across it. [`SIDE`] a side, straight alpha, four samples
/// a pixel; whole numbers only (the PXA270 has no FPU).
fn paint((top, foot): (Argb, Argb), px: &mut [Argb]) {
    let rgb = |c: Argb| [c >> 16 & 255, c >> 8 & 255, c & 255];
    let (top, foot) = (rgb(top), rgb(foot));
    glass(px, |u, v, edge| {
        // the tile, 1024 a side, its corner 22 % in and 14 % down
        let (x, y) = ((u * 10 - 704) * 4 / 7, (v * 10 - 448) * 4 / 7);
        let (cx, cy) = ((x - 512).abs() - 348, (y - 512).abs() - 348);
        let on = cx.max(cy) < 164 && (cx.min(cy) <= 0 || cx * cx + cy * cy <= 164 * 164);
        let c = if on {
            let tile = mix(top, foot, y as u32 / 4);
            let sun = (x - 512).pow(2) + (y - 532).pow(2) < 266 * 266;
            let cut = y > 512 && ((y - 512) * 14) & 1023 < 389;
            if y > 758 {
                mix([20, 15, 56], tile, 77)
            } else if sun && !cut {
                mix(
                    [255, 235, 128],
                    [255, 107, 102],
                    (y - 266).max(0) as u32 * 256 / 492,
                )
            } else {
                mix(tile, [0; 3], 64)
            }
        } else {
            mix([26, 28, 33], [5, 5, 8], v as u32 * 256 / 320)
        };
        // the gloss (a logo's sleeve has its own)
        if !edge && v < 176 - u * 3 / 10 {
            mix(c, WHITE, 31)
        } else {
            c
        }
    });
}

const WHITE: [u32; 3] = [255; 3];

/// `a` toward `b` by `t` of 256.
fn mix(a: [u32; 3], b: [u32; 3], t: u32) -> [u32; 3] {
    [0, 1, 2].map(|i| (a[i] * (256 - t) + b[i] * t) >> 8)
}

/// A picture `of` (u, v), in quarters of a pixel, 0 to 320, and whether that
/// is its rim, as a rounded tile with a bright rim.
fn glass(px: &mut [Argb], of: impl Fn(i32, i32, bool) -> [u32; 3]) {
    let at = |u: i32, v: i32| -> Option<[u32; 3]> {
        let (qx, qy) = ((u - 160).abs() - 148, (v - 160).abs() - 148);
        let edge = if qx > 0 && qy > 0 {
            let far = qx * qx + qy * qy;
            if far > 144 {
                return None;
            }
            far > 64
        } else {
            qx.max(qy) > 8
        };
        let c = of(u, v, edge);
        Some(if edge { mix(c, WHITE, 90) } else { c })
    };
    let side = usize::from(SIDE);
    for (k, p) in px.iter_mut().enumerate().take(side * side) {
        let (u, v) = ((k % side * 4) as i32, (k / side * 4) as i32);
        let (mut n, mut sum) = (0, [0u32; 3]);
        for (du, dv) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
            if let Some(c) = at(u + du, v + dv) {
                n += 1;
                sum = [0, 1, 2].map(|i| sum[i] + c[i]);
            }
        }
        let [r, g, b] = sum.map(|s| s / n.max(1));
        *p = (n * 255 / 4) << 24 | r << 16 | g << 8 | b;
    }
}
