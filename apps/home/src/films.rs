//! The ring's Videos card (R1111, ADR-0042 decision 18; the pick, C2,
//! 2026-12-25): the film seen last large with its words, its place and Play
//! on it, the next three a row each, all of them a tap on, on the OS's
//! glass with a breath of the large film's color.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's player had a bare list
//! of file names; a TV's home screen draws a film's picture, its shade, its
//! bar and its button as layers, every frame. Ours lays them into one
//! 16-bit picture when the film is learned, so a frame draws one picture;
//! the OS sends the four films shown and no list; and the color is the
//! film's own, worked out once and kept with it.

use rp_app::{Pic, Pics};

#[allow(clippy::wildcard_imports)]
use super::*;

/// Films shown: one large, three rows.
pub const SHOWN: usize = 4;

/// The card and what is on it (content rows; the window starts at the
/// band). It ends where the page's more-below key begins, so the key names
/// what comes next (PLAYS TO) and never stands on the card's own last line.
pub const CARD: Rect = Rect::new(MARGIN, 0, WIDE, 512 - rp_app::scroll::CUE_H);
/// The large picture.
pub const LARGE: Rect = Rect::new(28, 12, 424, 238);
const ROWS_AT: u16 = 260;
const ROW: Rect = Rect::new(28, 0, 424, 62);
const PITCH: u16 = 66;
/// A small picture as the player keeps it.
const SMALL: (u16, u16) = (96, 54);
const SMALL_BYTES: usize = SMALL.0 as usize * SMALL.1 as usize * 2;

/// The one kept large comes in strips of this many rows, each as wide as
/// [`LARGE`] (`rp_player::largepic`, held to it by a test in xtask).
pub const STRIP: u16 = 12;

/// The words on a picture, in both looks: it is dark under them.
const PALE: Argb = kit::keep(0xFFF0_F2F4);
/// A picture's window with none in it.
const DARK: Argb = kit::keep(0xFF0A_0C10);
/// How long the glass takes to go from one film's color to the next's, and
/// in how many bands down the card, one a frame: all of it was 39 ms a frame
/// alone, 65 with the picture moving too (priced; 33 is the most). A band's
/// step is under one shade of the panel's, so none is seen to go first.
const GLOW_MS: u32 = 640;
const BANDS: u32 = 4;
const BAND_MS: u32 = 16;
/// How long the large picture takes to come out of the dark.
const RISE_MS: u32 = 250;
/// How often a list still changing is asked for again.
const AGAIN_MS: u32 = 700;

/// The baked pieces ([`PIECES`]), from the mock-up's own painters
/// (`the_ring_card_is_the_mock_up_s_glass`, xtask).
static ART: &[u8] = include_bytes!("../data/films.bin");
/// The seek bar's groove, unplayed and played, its bead, the Play orbs.
pub const PIECES: [(u16, u16); 5] = [
    (1, 18),
    (1, 18),
    (18, 18),
    (ORB, ORB),
    (SMALL_ORB, SMALL_ORB),
];
/// Of [`PIECES`], those before the orbs.
pub const FLAT: usize = 3;
const ORB: u16 = 66;
const SMALL_ORB: u16 = 36;
/// Where the seek bar and the orb lie on the large picture.
const SEEK: Rect = Rect::new(144, 210, 192, 18);
const PLAY: (u16, u16) = (348, 160);

/// The large picture's corners, and the parts it is drawn in: what lies
/// between its side columns (a map's slot), those between the corners (two
/// of the slots Albums' row of sleeves has, which the ring never uses: no
/// slot of their own, 0 bytes), and the corners, which alone need an alpha.
const ROUND: u16 = 7;
const SIDE: u16 = 8;
const TALL: u16 = 220;
const END: u16 = (LARGE.h - TALL) / 2;
const PARTS: [Rect; 7] = [
    Rect::new(SIDE, 0, LARGE.w - 2 * SIDE, LARGE.h),
    Rect::new(0, END, SIDE, TALL),
    Rect::new(LARGE.w - SIDE, END, SIDE, TALL),
    Rect::new(0, 0, SIDE, END),
    Rect::new(LARGE.w - SIDE, 0, SIDE, END),
    Rect::new(0, LARGE.h - END, SIDE, END),
    Rect::new(LARGE.w - SIDE, LARGE.h - END, SIDE, END),
];
/// The large picture's corners as [`Pages::rounded`] lays a tint in them.
const ROUNDS: [(u16, u16); 5] = [(0, 5), (1, 3), (2, 2), (3, 1), (5, 0)];
/// A small picture's corners, and as a tint is laid in them.
const SMALL_ROUND: u16 = 4;
const SMALL_ROUNDS: [(u16, u16); 3] = [(0, 2), (1, 1), (2, 0)];
/// The first of [`PARTS`] with an alpha (32 bits a pixel).
const CORNERS: usize = 3;
const _: () = assert!(
    END >= ROUND && (LARGE.w - 2 * SIDE) / 2 <= kit::MAP_PIC.0 / 2 && LARGE.h <= kit::MAP_PIC.1
);

/// Which picture of a film there is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shot {
    No,
    Small,
    /// The large one, on its way to the card.
    Coming,
    /// ... and there, by its number.
    Large(u8),
}

/// The large picture as it is made.
struct Big {
    name: FileName,
    /// How far seen it was painted, and from which picture.
    part: u16,
    from: Shot,
    pics: [Option<Pic>; PARTS.len()],
    /// Rows painted, and since when it is whole.
    rows: u16,
    whole: Option<u32>,
    /// Out of the dark, its last step drawn too.
    risen: bool,
    /// Another is to stand there: since when it goes into the dark.
    sinks: Option<u32>,
}

/// A film as the player says it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Film {
    /// Its row ([`Place::Film`]) and its number (`CARDFILMPIC`).
    row: u8,
    n: u8,
    shot: Shot,
    /// `p` it plays, `n` it can't, `?` not looked at.
    state: u8,
    tint: u16,
    /// Seconds.
    place: u32,
    length: u32,
    name: FileName,
}

impl Film {
    const NONE: Self = Self {
        row: 0,
        n: 0,
        shot: Shot::No,
        state: b'?',
        tint: 0,
        place: 0,
        length: 0,
        name: FileName::EMPTY,
    };

    #[inline(never)]
    #[optimize(size)]
    fn read(line: &[u8]) -> Option<Self> {
        let mut w = line.splitn(8, |&c| c == b'|');
        let mut next = || w.next();
        let int = |b: &[u8]| core::str::from_utf8(b).ok()?.parse::<u32>().ok();
        Some(Self {
            row: int(next()?)?.try_into().ok()?,
            n: int(next()?)?.try_into().ok()?,
            shot: match next()? {
                b"+" => Shot::Small,
                b"~" => Shot::Coming,
                [b'*', k @ ..] => Shot::Large(int(k)? as u8),
                _ => Shot::No,
            },
            state: *next()?.first()?,
            tint: int(next()?)? as u16,
            place: int(next()?)?,
            length: int(next()?)?,
            name: FileName::of(next()?),
        })
    }

    /// How far it was seen, in thousandths.
    fn part(&self) -> u16 {
        let of = u64::from(self.length.max(1));
        (u64::from(self.place) * 1000 / of).min(1000) as u16
    }

    /// Its words: what is left of one begun, else its length.
    #[inline(never)]
    #[optimize(size)]
    fn words(&self) -> Text<24> {
        let mut t = Text::EMPTY;
        match self.state {
            b'p' => {}
            b'n' => return Text::of(b"Not played yet"),
            _ => return Text::of(b"New"),
        }
        let secs = self.length.saturating_sub(self.place);
        let (h, m) = (secs / 3600, secs / 60 % 60);
        let mut d = [0u8; 4];
        if h > 0 {
            t.push(num(h as usize, &mut d));
            t.push(b" h ");
        }
        if h > 0 || m > 0 {
            t.push(num(m as usize, &mut d));
            t.push(b" min");
        } else {
            t.push(num((secs % 60) as usize, &mut d));
            t.push(b" s");
        }
        if self.place > 0 {
            t.push(b" left");
        }
        t
    }
}

/// The question on its way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Out {
    List,
    /// The small picture of the film in this place on the card.
    Picture(u8),
    /// The large film's next strip.
    Strip,
    /// A word to the player, or how its film stands.
    Say,
}

/// A list of films as it came: how many there are, those shown.
type Listed = (u16, [Film; SHOWN], u8);

/// See the module.
pub struct Reel {
    got: Got,
    /// How many films there are.
    all: u16,
    top: [Film; SHOWN],
    shown: u8,
    /// More may come: asked again after a while.
    busy: bool,
    /// The list is out of date (the page is come back to).
    stale: bool,
    asked_at: u32,
    out: Option<Out>,
    /// The large film's picture; the rows'.
    large: Option<Big>,
    /// The kept large one failed: from the small one.
    poor: bool,
    small: [Option<(FileName, Pic)>; SHOWN - 1],
    /// Asked for and none came, or no room: not again this time.
    bare: [bool; SHOWN],
    orb: Option<Pic>,
    healed_at: u32,
    /// The glass's color as it goes from one film's to another's: 16 bits
    /// each (0 none), and since when; at rest the same twice.
    glow: (u16, u16, Option<u32>),
    /// The list to show once the large film shown has gone into the dark,
    /// its words and its bar with it.
    later: Option<Listed>,
    /// The large film's words come out of the dark with its picture.
    veiled: bool,
    /// The film up in the player: its number and how it stands (`o` on its
    /// way, `p` seen here, `h` held up and being put away).
    live: Option<(u8, u8)>,
    /// What the player is to be told: a film to play (its number), or the
    /// one up held.
    want: Option<Option<u8>>,
    /// How it stands is to be asked at once; when it last was.
    look: bool,
    looked: u32,
    /// The film that couldn't be played, by its row: the app says why.
    pub failed: Option<u8>,
    /// Where the page has stood, and since when.
    stood: (i32, u32),
}

/// How often the film up is asked after: on its way or going, and playing.
const LOOK_MS: (u32, u32) = (120, 500);
/// How long the page stands still before its film lies on it again.
const STILL_MS: u32 = 100;

/// Whether a picture of ours is still there (a program's own store answers
/// `is_live` with yes, always).
#[inline(never)]
#[optimize(size)]
pub(super) fn there(pics: &Pics, pic: Pic) -> bool {
    pics.read(pic, |_| ()).is_some()
}

/// A 16-bit color as an ARGB one, opaque.
pub(super) const fn wide(c: u16) -> Argb {
    let (r, g, b) = (c as u32 >> 11, c as u32 >> 5 & 63, c as u32 & 31);
    0xFF00_0000 | (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2)
}

impl Reel {
    /// Nothing known.
    pub const NEW: Self = Self {
        got: Got::No,
        all: 0,
        top: [Film::NONE; SHOWN],
        shown: 0,
        busy: false,
        stale: true,
        asked_at: 0,
        out: None,
        large: None,
        poor: false,
        small: [None; SHOWN - 1],
        bare: [false; SHOWN],
        orb: None,
        healed_at: 0,
        glow: (0, 0, None),
        later: None,
        veiled: false,
        live: None,
        want: None,
        look: true,
        looked: 0,
        failed: None,
        stood: (0, 0),
    };

    /// The page is come to: the films may have been watched since.
    pub fn come(&mut self) {
        (self.stale, self.look) = (true, true);
        self.bare = [false; SHOWN];
        self.poor = false;
        // (nobody saw the glass on its way)
        if self.got == Got::Yes {
            self.glow = (self.color(), self.color(), None);
        }
    }

    /// The color the glass is to have.
    const fn color(&self) -> u16 {
        if self.shown > 0 { self.top[0].tint } else { 0 }
    }

    /// Whether an answer coming in is this card's.
    pub const fn waits(&self) -> bool {
        self.out.is_some()
    }

    /// Whether the card moves by the clock now: the large film into the
    /// dark or out of it, the glass's color. Not the rows' pictures as they
    /// come.
    pub fn moves(&self) -> bool {
        let up = |b: &Big| b.whole.is_some() && (b.sinks.is_some() || !b.risen);
        self.later.is_some() || self.glow.2.is_some() || self.large.as_ref().is_some_and(up)
    }

    /// The film in place `at` tapped: played on the card, or held up if it
    /// plays. `false`: it can't be, and the app says why.
    #[optimize(size)]
    pub fn press(&mut self, at: u8) -> bool {
        let k = usize::from(at);
        if at >= self.shown || self.top[k].state == b'n' {
            return false;
        }
        let n = self.top[k].n;
        if matches!(self.live, Some((up, b'o' | b'p')) if up == n) {
            self.want = Some(None);
            return true;
        }
        (self.want, self.live) = (Some(Some(n)), Some((n, b'o')));
        if k > 0 {
            // It is the large one from here on, as the player's own order
            // will say once it has been seen.
            let mut top = self.top;
            top[..=k].rotate_right(1);
            let new = (self.all, top, self.shown);
            if self.large.as_ref().is_some_and(|b| b.whole.is_some()) {
                self.later = Some(new);
            } else {
                self.show(new);
            }
        }
        true
    }

    /// Whether the large film plays, seen on the card.
    pub fn plays(&self) -> bool {
        self.later.is_none() && self.shown > 0 && self.live == Some((self.top[0].n, b'p'))
    }

    /// When the list was last asked for.
    #[cfg(test)]
    pub const fn asked_at(&self) -> u32 {
        self.asked_at
    }

    /// The page stands at `offset`.
    pub fn stands(&mut self, offset: i32, ms: u32) {
        if self.stood.0 != offset {
            self.stood = (offset, ms);
        }
    }

    /// Whether it stands still there.
    pub fn still(&self, ms: u32) -> bool {
        ms.wrapping_sub(self.stood.1) >= STILL_MS
    }

    /// The player's answer: `phase n ...`. Whether the card changes.
    #[inline(never)]
    #[optimize(size)]
    fn said(&mut self, body: &[u8]) -> bool {
        let mut w = body.split(|&c| c == b' ' || c == b'\n');
        let phase = w.next().and_then(|p| p.first()).copied().unwrap_or(b'-');
        let n = w
            .next()
            .and_then(|n| core::str::from_utf8(n).ok()?.parse().ok());
        let was = self.live;
        if self.want.is_some() {
            // (tapped meanwhile: that is what holds)
            return false;
        }
        self.live = match (phase, n) {
            (b'o' | b'p', Some(n)) => Some((n, phase)),
            (b'h' | b'e', Some(n)) => Some((n, b'h')),
            _ => None,
        };
        if phase == b'x' && was.is_some() {
            let at = self.top.iter().find(|f| Some(f.n) == n);
            self.failed = at.map(|f| f.row);
        }
        // Over: its place and its picture are new.
        self.stale |= was.is_some() && self.live.is_none();
        was != self.live
    }

    /// The row of the film in place `at`.
    pub fn row(&self, at: u8) -> Option<u8> {
        (at < self.shown).then(|| self.top[usize::from(at)].row)
    }

    /// A tick of the page at `ms`: whether the glass's color moves, and
    /// whether something is still to be asked after.
    #[inline(never)]
    #[optimize(size)]
    pub fn tick(&mut self, ms: u32, moves: bool) -> (bool, bool) {
        if !moves {
            // (Motion None: at its end already)
            let ago = |t: u32| ms.wrapping_sub(GLOW_MS + BANDS * BAND_MS).min(t);
            self.glow.2 = self.glow.2.map(ago);
        }
        if self.busy && self.live.is_none() && ms.wrapping_sub(self.asked_at) >= AGAIN_MS {
            self.stale = true;
        }
        let moves = match self.glow.2 {
            Some(at) if ms.wrapping_sub(at) < GLOW_MS + BANDS * BAND_MS => true,
            // (the last step drawn too)
            Some(_) => {
                self.glow = (self.glow.1, self.glow.1, None);
                true
            }
            None => false,
        };
        // One thing moves at a time: the rows' pictures are in before the
        // large one goes into the dark, and the glass follows the new one.
        let rows = matches!(self.out, Some(Out::Picture(1..)))
            || matches!(self.next(), Some((Out::Picture(1..), ..)));
        let mut rises = false;
        let stays = self.large.as_ref().is_some_and(|b| self.is_it(b));
        let held = self.later.is_some();
        if let Some(b) = &mut self.large
            && b.whole.is_some()
            && (held || !stays && !rows)
            && self.got == Got::Yes
        {
            // Into the dark before the next is painted over it.
            let at = *b.sinks.get_or_insert(ms);
            if ms.wrapping_sub(at) < RISE_MS {
                return (true, true);
            }
            (b.whole, b.rows) = (None, 0);
            self.veiled = true;
            if held {
                // (the rows a frame later: both at once were 35 ms)
                return (true, true);
            }
        }
        if let Some(l) = self.later.take() {
            self.show(l);
            return (true, true);
        }
        if let Some(b) = &mut self.large
            && let Some(at) = b.whole
            && !b.risen
        {
            b.risen = ms.wrapping_sub(at) >= RISE_MS;
            self.veiled &= !b.risen;
            rises = true;
        }
        let more = self.next().is_some();
        let owed = self.got == Got::Yes && self.glow.1 != self.color();
        let rests = self
            .large
            .as_ref()
            .is_none_or(|b| b.whole.is_none() || b.risen);
        if owed && rests && !(moves || rises || more || rows) && self.out.is_none() {
            self.glow = (self.glow.1, self.color(), Some(ms));
            return (true, true);
        }
        let up = self.live.is_some() || self.look || self.want.is_some();
        (moves || rises, self.busy || more || owed || up)
    }

    /// The color in band `band` of the glass at `ms`, a fifth strong. On the light look's
    /// glass it is a paler one, so the black words on it stay readable (a red
    /// film's took them to 3.8:1).
    fn tint(&self, ms: u32, light: bool, band: u32) -> Option<Argb> {
        let (from, to, since) = self.glow;
        let t = since.map_or(255, |at| {
            // (each band steps on its own turn, one a frame)
            let turn = ms.wrapping_sub(at) / BAND_MS;
            let own = turn.saturating_sub((turn + BANDS - band) % BANDS);
            ((own * BAND_MS).min(GLOW_MS) * 255 / GLOW_MS) as u8
        });
        // From or to no color its strength alone goes.
        let (c, a) = match (from, to) {
            (0, 0) => return None,
            (0, c) => (wide(c), t),
            (c, 0) => (wide(c), 255 - t),
            (a, b) => (kit::mix(wide(a), wide(b), t), 255),
        };
        let c = if light {
            kit::mix(c, 0xFFFF_FFFF, 110)
        } else {
            c
        };
        Some(kit::keep(kit::alpha(c, (0x33 * u32::from(a) / 255) as u8)))
    }

    /// The next question for the card.
    #[inline(never)]
    #[optimize(size)]
    pub fn ask(&mut self, cx_ms: u32) -> Option<NetAsk> {
        if self.out.is_some() {
            return None;
        }
        // (while one plays the order is the card's own, and a tap goes first)
        let list = self.want.is_none() && (self.live.is_none() || self.got != Got::Yes);
        if list && core::mem::take(&mut self.stale) {
            self.asked_at = cx_ms;
            self.healed_at = cx_ms.wrapping_sub(1000);
            self.out = Some(Out::List);
            return Some(NetAsk {
                what: b"CARDFILES",
                arg: Text::of(b"vid"),
            });
        }
        let each = match self.live {
            Some((_, b'p')) => LOOK_MS.1,
            _ => LOOK_MS.0,
        };
        let due = self.live.is_some() && cx_ms.wrapping_sub(self.looked) >= each;
        if self.want.is_some() || self.look || due {
            (self.look, self.looked, self.out) = (false, cx_ms, Some(Out::Say));
            let mut d = [0u8; 4];
            let arg = match self.want.take() {
                Some(Some(n)) => {
                    let mut t = Text::of(b"open ");
                    t.push(num(usize::from(n), &mut d));
                    t
                }
                Some(None) => Text::of(b"go 0"),
                None => Text::of(b"card"),
            };
            return Some(NetAsk {
                what: b"CARDFILM",
                arg,
            });
        }
        if self.glow.2.is_some() || self.later.is_some() {
            return None;
        }
        let (out, n, strip) = self.next()?;
        self.out = Some(out);
        let mut d = [0u8; 4];
        let mut arg = Text::of(num(usize::from(n), &mut d));
        if let Some(strip) = strip {
            arg.push(b" ");
            arg.push(num(usize::from(strip), &mut d));
        }
        Some(NetAsk {
            what: b"CARDFILMPIC",
            arg,
        })
    }

    /// The picture the large film is to be painted from.
    fn best(&self) -> Shot {
        match self.top[0].shot {
            Shot::Large(_) if self.poor => Shot::Small,
            shot => shot,
        }
    }

    /// Whether `b` is the large film's picture as it is to be.
    #[inline(never)]
    #[optimize(size)]
    fn is_it(&self, b: &Big) -> bool {
        let film = &self.top[0];
        self.shown > 0 && (b.name, b.part, b.from) == (film.name, film.part(), self.best())
    }

    /// The picture to ask for next, its film's number, its strip: the rows'
    /// first (three asks), then the large one.
    #[inline(never)]
    #[optimize(size)]
    fn next(&self) -> Option<(Out, u8, Option<u16>)> {
        let row = (1..usize::from(self.shown)).find(|&k| {
            let (film, got) = (&self.top[k], &self.small[k - 1]);
            film.shot != Shot::No && !self.bare[k] && got.is_none_or(|s| s.0 != film.name)
        });
        if let Some(k) = row {
            return Some((Out::Picture(k as u8), self.top[k].n, None));
        }
        let (film, from) = (&self.top[0], self.best());
        if self.shown == 0 || self.bare[0] || matches!(from, Shot::No | Shot::Coming) {
            return None;
        }
        let rows = match &self.large {
            Some(b) if self.is_it(b) => b.rows,
            // (still going into the dark: [`Self::tick`])
            Some(b) if b.whole.is_some() => return None,
            _ => 0,
        };
        match from {
            _ if rows >= LARGE.h => None,
            Shot::Large(_) => Some((Out::Strip, film.n, Some(rows / STRIP))),
            _ => Some((Out::Picture(0), film.n, None)),
        }
    }

    /// The answer to it. Whether the page changes.
    #[inline(never)]
    #[optimize(size)]
    pub fn answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> bool {
        match self.out.take() {
            Some(Out::Say) => self.said(if ok { body } else { b"-" }),
            Some(Out::List) if ok => {
                self.heal(cx);
                self.list(body, cx.ms)
            }
            Some(Out::List) => {
                let was = core::mem::replace(&mut self.got, Got::Failed);
                (self.shown, self.busy, self.later) = (0, false, None);
                was != Got::Failed
            }
            Some(Out::Picture(at)) => {
                let k = usize::from(at);
                let made = ok
                    && body.len() == SMALL_BYTES
                    && if k == 0 {
                        self.whole_large(body, cx)
                    } else {
                        self.picture(k, body, cx)
                    };
                self.bare[k] = !made;
                made
            }
            Some(Out::Strip) => {
                if !ok || !self.strip(body, cx) {
                    self.poor = true;
                }
                self.large.as_ref().is_some_and(|b| b.whole.is_some())
            }
            None => false,
        }
    }

    #[inline(never)]
    #[optimize(size)]
    fn list(&mut self, body: &[u8], ms: u32) -> bool {
        let mut lines = body.split(|&c| c == b'\n');
        let mut head = lines
            .next()
            .unwrap_or(b"")
            .split(|&c| c == b' ')
            .map_while(|w| core::str::from_utf8(w).ok()?.parse::<u32>().ok());
        let (all, busy) = (head.next().unwrap_or(0) as u16, head.next() == Some(1));
        let mut top = [Film::NONE; SHOWN];
        let mut n = 0;
        for f in lines.filter_map(Film::read).take(SHOWN) {
            top[n] = f;
            n += 1;
        }
        // Nothing found yet: still reading, never "no films".
        let got = if n == 0 && busy {
            Got::Asking
        } else {
            Got::Yes
        };
        self.busy = busy;
        self.later = None;
        let was = core::mem::replace(&mut self.got, got);
        let new = (all, top, n as u8);
        // Another film, or this one watched on: what is shown of it goes
        // into the dark as it is, then the list changes there.
        let up = self.large.as_ref().is_some_and(|b| b.whole.is_some());
        if up && n > 0 && self.shown > 0 {
            let (a, b) = (&self.top[0], &top[0]);
            let same = |a: &Film, b: &Film| (a.name, a.part()) == (b.name, b.part());
            if !same(a, b) || a.shot != b.shot && matches!(b.shot, Shot::Large(_)) {
                self.later = Some(new);
                return true;
            }
        }
        let changed = self.show(new);
        if was != Got::Yes {
            // The first film's is there with the card; a later one fades in
            // ([`Self::tick`]).
            self.glow = (self.color(), self.color(), None);
        }
        let mut halfway = false;
        if let Some(b) = &mut self.large {
            // On its way into the dark, and it stays after all: back from
            // where it is.
            if let (Some(at), Some(_)) = (b.sinks.take(), b.whole) {
                let gone = ms.wrapping_sub(at).min(RISE_MS);
                (b.whole, b.risen) = (Some(ms.wrapping_sub(RISE_MS - gone)), false);
            }
            // (a movement the page was left in the middle of goes on)
            halfway = b.whole.is_some() && !b.risen;
        }
        halfway || changed || was != got
    }

    /// The list `l` is the one shown. Whether that changes anything.
    #[inline(never)]
    #[optimize(size)]
    fn show(&mut self, l: Listed) -> bool {
        let was = (self.all, self.top, self.shown);
        for k in 0..SHOWN {
            if self.top[k] != l.1[k] {
                self.bare[k] = false;
                self.poor &= k > 0;
            }
        }
        (self.all, self.top, self.shown) = l;
        was != l
    }

    /// The small picture `body` of the film in row `k` made what the card
    /// draws. False: no room.
    #[inline(never)]
    #[optimize(size)]
    fn picture(&mut self, k: usize, body: &[u8], cx: &Ctx) -> bool {
        let Some(pics) = cx.pics else { return false };
        let film = self.top[k];
        let px = body.as_chunks::<2>().0;
        let row = k - 1;
        let old = self.small[row].take().map(|s| s.1);
        let pic = old
            // (a picture once shown is final: a new one in its place)
            .and_then(|p| pics.renew(p))
            // (32 bits a pixel for its corners' alpha, in slots only other
            // programs' pages use: no memory of its own)
            .or_else(|| pics.alloc(SMALL.0, SMALL.1));
        let Some(pic) = pic else { return false };
        let at = |x: u16, y: u16| {
            let i = usize::from(y) * usize::from(SMALL.0) + usize::from(x);
            wide(px.get(i).map_or(0, |b| u16::from_le_bytes(*b)))
        };
        let made = pics.write(pic, |out| {
            for (i, o) in out.iter_mut().enumerate() {
                let (x, y) = (i as u16 % SMALL.0, i as u16 / SMALL.0);
                *o = cornered(
                    glazed(at(x, y), (x, y), SMALL, 0),
                    (x, y),
                    SMALL,
                    SMALL_ROUND,
                );
            }
        });
        self.small[row] = Some((film.name, pic));
        made
    }

    /// The large picture begun anew from `from`, in the slots it had.
    #[inline(never)]
    #[optimize(size)]
    fn begin(&mut self, from: Shot, pics: &Pics) -> bool {
        let film = &self.top[0];
        let old = self.large.take().map_or([None; PARTS.len()], |b| b.pics);
        self.large = slots(pics, old).map(|pics| Big {
            name: film.name,
            part: film.part(),
            from,
            pics,
            rows: 0,
            whole: None,
            risen: false,
            sinks: None,
        });
        self.large.is_some()
    }

    /// All of it from the small picture `body`.
    fn whole_large(&mut self, body: &[u8], cx: &Ctx) -> bool {
        let Some(pics) = cx.pics else { return false };
        if !self.begin(self.best(), pics) {
            return false;
        }
        let px = body.as_chunks::<2>().0;
        let Some(b) = &mut self.large else {
            return false;
        };
        let made = paint(pics, &mut b.pics, 0..LARGE.h, b.part, &|x, y| {
            spread(px, x, y)
        });
        (b.rows, b.whole) = (LARGE.h, Some(cx.ms));
        made
    }

    /// Its next strip, `body`.
    fn strip(&mut self, body: &[u8], cx: &Ctx) -> bool {
        let Some(pics) = cx.pics else { return false };
        if body.len() != usize::from(LARGE.w) * usize::from(STRIP) * 2 {
            return false;
        }
        let from = self.best();
        let goes_on = self
            .large
            .as_ref()
            .is_some_and(|b| self.is_it(b) && b.rows < LARGE.h);
        if !goes_on && !self.begin(from, pics) {
            return false;
        }
        let px = body.as_chunks::<2>().0;
        let Some(b) = &mut self.large else {
            return false;
        };
        let rows = b.rows..(b.rows + STRIP).min(LARGE.h);
        let first = rows.start;
        let made = paint(pics, &mut b.pics, rows.clone(), b.part, &|x, y| {
            let i = usize::from(y - first) * usize::from(LARGE.w) + usize::from(x);
            wide(u16::from_le_bytes(px[i]))
        });
        b.rows = rows.end;
        if b.rows == LARGE.h {
            b.whole = Some(cx.ms);
        }
        made
    }

    /// Pictures taken back while the page was away: made again.
    #[inline(never)]
    #[optimize(size)]
    pub fn heal(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        if cx.ms.wrapping_sub(self.healed_at) < 1000 {
            return;
        }
        self.healed_at = cx.ms;
        let gone = |p: &Pic| !there(pics, *p);
        if self
            .large
            .as_ref()
            .is_some_and(|l| l.pics.iter().flatten().any(gone))
        {
            for p in self.large.take().iter().flat_map(|l| l.pics).flatten() {
                if there(pics, p) {
                    pics.free(p);
                }
            }
        }
        for s in &mut self.small {
            if s.as_ref().is_some_and(|s| gone(&s.1)) {
                *s = None;
            }
        }
        if self.orb.as_ref().is_some_and(gone) {
            self.orb = None;
        }
    }
}

/// Pixel (`x`, `y`) of baked piece `k`: 32 bits for the bar's, 16 for the
/// orbs, whose round edge is worked out (half the bytes).
fn piece(k: usize, x: u16, y: u16) -> Argb {
    let n = |s: &(u16, u16)| usize::from(s.0) * usize::from(s.1);
    let from: usize = PIECES[..k].iter().map(n).sum();
    let at = from + usize::from(y) * usize::from(PIECES[k].0) + usize::from(x);
    let Some(j) = k.checked_sub(FLAT) else {
        return ART
            .as_chunks::<4>()
            .0
            .get(at)
            .map_or(0, |b| Argb::from_le_bytes(*b));
    };
    let bar: usize = PIECES[..FLAT].iter().map(n).sum();
    let c = ART[4 * bar..].as_chunks::<2>().0.get(at - bar);
    let c = wide(c.map_or(0, |b| u16::from_le_bytes(*b)));
    // Half pixels from the middle, and the edge a pixel wide.
    let size = i32::from(PIECES[FLAT + j].0);
    let (dx, dy) = (2 * i32::from(x) + 1 - size, 2 * i32::from(y) + 1 - size);
    let d = 16 * size - (256 * (dx * dx + dy * dy)).isqrt();
    let cover = (d + 16).clamp(0, 32).cast_unsigned();
    c & 0x00FF_FFFF | (cover * 255 / 32) << 24
}

/// `top` over the opaque `under`.
fn over(under: Argb, top: Argb) -> Argb {
    match (top >> 24) as u8 {
        0 => under,
        a => kit::mix(under, top | 0xFF00_0000, a) | 0xFF00_0000,
    }
}

/// A film's pixel under the card's glass: dark over the last `foot` rows
/// for words, the shine across the top, a thin rim.
pub(super) fn glazed(c: Argb, (x, y): (u16, u16), (w, h): (u16, u16), foot: u16) -> Argb {
    let (x, y, w, h) = (i32::from(x), i32::from(y), i32::from(w), i32::from(h));
    let mut c = c;
    if foot > 0 {
        // smooth, over the foot's height and half again
        let foot = i32::from(foot);
        let t = ((y - h + foot * 3 / 2) * 256 / foot).clamp(0, 256);
        let s = t * t / 256 * (768 - 2 * t) / 256;
        c = over(
            c,
            0x0003_0408 | (s * 204 / 256).clamp(0, 255).cast_unsigned() << 24,
        );
    }
    // a slanted line, higher at the right: 0.42 to 0.18 of the height
    let line = h * (430 - 246 * x / w) / 1024;
    if y < line {
        c = over(c, 0x00FF_FFFF | (51 - 38 * y / line).cast_unsigned() << 24);
    }
    if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
        c = over(c, 0x00E6_F2FF | (153 - 76 * y / h).cast_unsigned() << 24);
    }
    c
}

/// `c` at a pixel of a picture with corners `round` round: the rim along
/// the curve, nothing outside it, its edge a pixel wide.
#[inline(never)]
pub(super) fn cornered(c: Argb, (x, y): (u16, u16), (w, h): (u16, u16), round: u16) -> Argb {
    // How far into the corner, in sixteenths.
    let from = |v: u16, of: u16| {
        let v = v.min(of - 1 - v);
        (i32::from(round - v.min(round)) * 16 - 8).max(0)
    };
    let (dx, dy) = (from(x, w), from(y, h));
    if dx == 0 || dy == 0 {
        return c | 0xFF00_0000;
    }
    let d = i32::from(round) * 16 - (dx * dx + dy * dy).isqrt();
    let c = if (0..20).contains(&d) {
        over(c, 0x90E6_F2FF)
    } else {
        c
    };
    let cover = (d + 8).clamp(0, 16).cast_unsigned();
    c & 0x00FF_FFFF | (cover * 255 / 16) << 24
}

/// The rows `rows` of the part `r` of what `at` paints into `pic`, two
/// pixels a word.
pub(super) fn lay16(
    pics: &Pics,
    pic: Pic,
    r: Rect,
    rows: core::ops::Range<u16>,
    at: &mut dyn FnMut(u16, u16) -> Argb,
) -> bool {
    pics.write(pic, |out| {
        let half = usize::from(r.w / 2);
        for (row, y) in out.chunks_exact_mut(half).zip(r.y..r.bottom()) {
            if !rows.contains(&y) {
                continue;
            }
            for (w, x) in row.iter_mut().zip((r.x..r.right()).step_by(2)) {
                let mut px = |x: u16| {
                    let c = at(x, y);
                    let (r, g, b) = ((c >> 16) as u8, (c >> 8) as u8, c as u8);
                    u32::from(to565(r, g, b, usize::from(x), usize::from(y)))
                };
                *w = px(x) | px(x + 1) << 16;
            }
        }
    })
}

/// The slots of the large picture's parts, `old`'s where they are still
/// there. `None`: no room.
#[inline(never)]
#[optimize(size)]
fn slots(pics: &Pics, old: [Option<Pic>; PARTS.len()]) -> Option<[Option<Pic>; PARTS.len()]> {
    let mut made = [None; PARTS.len()];
    for (k, r) in PARTS.iter().enumerate() {
        made[k] = old[k].filter(|&p| there(pics, p)).or_else(|| {
            // (two pixels a word but in the corners)
            let w = if k < CORNERS { r.w / 2 } else { r.w };
            pics.alloc(w, r.h)
        });
        if made[k].is_none() {
            made.iter().chain(&old[k..]).flatten().for_each(|&p| {
                if there(pics, p) {
                    pics.free(p);
                }
            });
            return None;
        }
    }
    Some(made)
}

/// Pixel (`x`, `y`) of the large picture from the small one `px`: the four
/// of its pixels round it, mixed.
fn spread(px: &[[u8; 2]], x: u16, y: u16) -> Argb {
    let at = |v: u16, of: u16, from: u16| {
        let f = (2 * u32::from(v) + 1) * u32::from(from) * 128 / u32::from(of);
        f.saturating_sub(128).min(u32::from(from - 1) * 256)
    };
    let (fx, fy) = (at(x, LARGE.w, SMALL.0), at(y, LARGE.h, SMALL.1));
    let one = |dx: u32, dy: u32| {
        let x = (fx / 256 + dx).min(u32::from(SMALL.0) - 1);
        let y = (fy / 256 + dy).min(u32::from(SMALL.1) - 1);
        let i = (y * u32::from(SMALL.0) + x) as usize;
        wide(px.get(i).map_or(0, |b| u16::from_le_bytes(*b)))
    };
    let (tx, ty) = (fx as u8, fy as u8);
    kit::mix(
        kit::mix(one(0, 0), one(1, 0), tx),
        kit::mix(one(0, 1), one(1, 1), tx),
        ty,
    )
}

/// Rows `rows` of the large picture painted into its slots: `film`'s
/// pixels, the glass over them, the seek bar at `part` thousandths, Play.
/// Each slot as a new picture first: one once read (shown, or looked for,
/// [`there`]) is final, and what is written into it is lost. False: a slot
/// is gone.
#[inline(never)]
fn paint(
    pics: &Pics,
    made: &mut [Option<Pic>; PARTS.len()],
    rows: core::ops::Range<u16>,
    part: u16,
    film: &dyn Fn(u16, u16) -> Argb,
) -> bool {
    let bead = 9 + (u32::from(SEEK.w - 18) * u32::from(part) / 1000) as u16;
    let mut at = |x: u16, y: u16| {
        let mut c = glazed(film(x, y), (x, y), (LARGE.w, LARGE.h), 74);
        if (SEEK.y..SEEK.bottom()).contains(&y) && (SEEK.x..SEEK.right()).contains(&x) {
            let (sx, sy) = (x - SEEK.x, y - SEEK.y);
            if (6..SEEK.w - 6).contains(&sx) {
                c = over(c, piece(usize::from(sx < bead), 0, sy));
            }
            if (bead - 9..bead + 9).contains(&sx) {
                c = over(c, piece(2, sx + 9 - bead, sy));
            }
        }
        if let (Some(ox), Some(oy)) = (x.checked_sub(PLAY.0), y.checked_sub(PLAY.1))
            && ox < ORB
            && oy < ORB
        {
            c = over(c, piece(3, ox, oy));
        }
        c
    };
    let mut all = true;
    for (k, (r, slot)) in PARTS.iter().zip(made).enumerate() {
        if r.y >= rows.end || r.bottom() <= rows.start {
            continue;
        }
        *slot = slot.and_then(|p| pics.renew(p));
        let Some(pic) = *slot else {
            all = false;
            continue;
        };
        if k < CORNERS {
            all &= lay16(pics, pic, *r, rows.clone(), &mut at);
            continue;
        }
        all &= pics.write(pic, |out| {
            for (i, o) in out.iter_mut().enumerate().take(usize::from(r.w * r.h)) {
                let (x, y) = (r.x + i as u16 % r.w, r.y + i as u16 / r.w);
                if !rows.contains(&y) {
                    continue;
                }
                *o = cornered(at(x, y), (x, y), (LARGE.w, LARGE.h), ROUND);
            }
        });
    }
    all
}

impl Pages {
    /// The panel's row the large film begins on while it plays there: the
    /// page still and the picture whole on it.
    #[optimize(size)]
    pub(super) fn film_lies(&self, ms: u32) -> Option<u16> {
        if self.page() != VIDEOS || !self.reel.plays() || !self.reel.still(ms) {
            return None;
        }
        let s = self.s.screen(LARGE)?;
        let whole = s.h == LARGE.h && s.y >= self.s.view.y && s.bottom() <= self.s.view.bottom();
        whole.then_some(s.y)
    }

    /// The Videos page: the card, then where the sound goes. Its height.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn films(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let rows = u16::from(self.reel.shown.max(1)) - 1;
        let card = if self.reel.shown == 0 {
            Rect::new(CARD.x, CARD.y, CARD.w, 76)
        } else {
            Rect::new(CARD.x, CARD.y, CARD.w, CARD.h - PITCH * (3 - rows))
        };
        self.s.panel(f, cx, card);
        if self.reel.shown == 0 {
            let (a, b): (&[u8], &[u8]) = match self.reel.got {
                Got::Yes => (
                    b"No videos on the card",
                    b"Put them in its root or RetroPane folder",
                ),
                Got::Failed => (b"The card can't be read", b"Is a card in?"),
                _ => (b"Reading the card...", b""),
            };
            text(f, top, card.x + 16, 32, cx.fonts.ui, TEXT, a);
            text(f, top, card.x + 16, 58, cx.fonts.label, DIM, b);
        } else {
            self.glow(f, cx, card);
            self.large(f, cx, top);
            for k in 1..self.reel.shown {
                self.film_row(f, cx, top, k);
            }
            let y = ROWS_AT + rows * PITCH;
            let foot = Rect::new(ROW.x, y, ROW.w, card.bottom() - y);
            self.s.spot_at(foot, Hit::Films);
            let mut d = [0u8; 4];
            let mut words = Text::<24>::of(b"ALL ");
            words.push(num(usize::from(self.reel.all), &mut d));
            words.push(if self.reel.all == 1 {
                b" FILM  >"
            } else {
                b" FILMS  >"
            });
            if let Some(s) = self.s.screen(Rect::new(foot.x, y, foot.w, foot.h)) {
                if self.s.down == Some(Hit::Films) {
                    kit::key(f, cx, s, KeyState::Down);
                }
                let x = foot.x + (foot.w - cx.fonts.label.width(words.get())) / 2;
                text(f, top, x, y + 13, cx.fonts.label, TEXT, words.get());
            }
        }
        self.plays_to(f, cx, top, card.bottom()) + 8
    }

    /// The large film's color in the card's glass, inside its rim.
    #[inline(never)]
    #[optimize(size)]
    fn glow(&self, f: &mut Frame, cx: &Ctx, card: Rect) {
        let (ms, light) = (cx.ms, cx.look.light);
        if self.reel.tint(ms, light, 0).is_none() {
            return;
        }
        // Not under the large picture, where nobody sees it (93,000 pixels
        // a frame): round it, and under its round corners.
        let steps = [(1, 7), (2, 5), (3, 4), (4, 3), (6, 2), (9, 1)];
        let hole = Rect::new(LARGE.x, LARGE.y + END, LARGE.w, TALL);
        // The first band down to the picture's foot, the others the rest.
        let from = hole.bottom() - card.y;
        let below = u32::from(card.h - from);
        let color = |y: u16| {
            let band = y
                .checked_sub(from)
                .map_or(0, |y| 1 + u32::from(y) * (BANDS - 1) / below);
            self.reel.tint(ms, light, band).unwrap_or(0)
        };
        self.rounded(f, card, &color, &steps, Some(hole));
    }

    /// `color` (by the row in `r`) over `r` but in `hole`, its corners
    /// round: each of `steps` a row from the top (and from the foot) and how
    /// far in from the sides it starts there.
    #[inline(never)]
    #[optimize(size)]
    fn rounded(
        &self,
        f: &mut Frame,
        r: Rect,
        color: &dyn Fn(u16) -> Argb,
        steps: &[(u16, u16)],
        hole: Option<Rect>,
    ) {
        let mut lay = |x: u16, y: u16, w: u16, h: u16| {
            if let Some(r) = self.s.screen(Rect::new(r.x + x, r.y + y, w, h)) {
                let color = color(y);
                f.push(Cmd::Tint { r, color });
            }
        };
        for (k, &(from, side)) in steps.iter().enumerate() {
            let w = r.w - 2 * side;
            if let Some(&(to, _)) = steps.get(k + 1) {
                lay(side, from, w, to - from);
                lay(side, r.h - to, w, to - from);
            } else if let Some(o) = hole {
                let (x, y) = (o.x - r.x, o.y - r.y);
                lay(side, from, w, y - from);
                lay(side, y, x - side, o.h);
                lay(x + o.w, y, r.w - x - o.w - side, o.h);
                // (cut where a band ends)
                let (below, n) = (r.h - y - o.h, BANDS as u16 - 1);
                let cut = |k: u16| y + o.h + (below * k).div_ceil(n);
                for k in 0..n {
                    lay(side, cut(k), w, cut(k + 1).min(r.h - from) - cut(k));
                }
            } else {
                lay(side, from, w, r.h - 2 * from);
            }
        }
    }

    #[inline(never)]
    #[optimize(size)]
    fn large(&mut self, f: &mut Frame, cx: &Ctx, top: i32) {
        let film = self.reel.top[0];
        let hit = Hit::File(0);
        self.s.spot_at(LARGE, hit);
        if self.s.screen(LARGE).is_none() {
            return;
        }
        if self.film_lies(cx.ms).is_some() {
            // The film itself lies here, on the display's own plane.
            self.rounded(f, LARGE, &|_| DARK, &ROUNDS, None);
            return;
        }
        // Out of the dark once it is whole, never strip by strip.
        let up = self.reel.large.as_ref().and_then(|b| Some((b, b.whole?)));
        let mut dark = 255;
        if let Some((b, at)) = up {
            let since = |at: u32| cx.ms.wrapping_sub(at).min(RISE_MS) * 255 / RISE_MS;
            dark = b.sinks.map_or(255 - since(at), since);
            for (k, (r, pic)) in PARTS.iter().zip(b.pics.iter().flatten()).enumerate() {
                let Ok(y) = i16::try_from(top + i32::from(LARGE.y + r.y)) else {
                    continue;
                };
                let (x, pic) = (LARGE.x + r.x, *pic);
                f.push(if k < CORNERS {
                    Cmd::Pic16 { x, y, pic }
                } else {
                    Cmd::Pic { x, y, pic }
                });
            }
        }
        // The words go into the dark with their picture, and the next come
        // out of it with theirs; with no picture (yet) they stand on it.
        let reel = &self.reel;
        let sinks = up.is_some_and(|(b, _)| b.sinks.is_some());
        let under =
            sinks || reel.later.is_some() || reel.veiled && (up.is_some() || reel.next().is_some());
        let words = |f: &mut Frame| {
            let (title, name) = (cx.fonts.title, film.name.get());
            fitted(f, top, 42, 210, title, PALE, name, PLAY.0 + 28 - 54);
            let coming = reel.live == Some((film.n, b'o'));
            let left = film.words();
            let left = if coming { b"Opening..." } else { left.get() };
            text(f, top, 42, 236, cx.fonts.label, PALE, left);
        };
        if under && up.is_some() {
            words(f);
        }
        if dark > 0 {
            let color = kit::keep(kit::alpha(DARK, dark as u8));
            self.rounded(f, LARGE, &|_| color, &ROUNDS, None);
        }
        if self.s.down == Some(hit) {
            self.rounded(f, LARGE, &|_| kit::keep(0x4000_0000), &ROUNDS, None);
        }
        if !under {
            words(f);
        }
    }

    #[inline(never)]
    #[optimize(size)]
    fn film_row(&mut self, f: &mut Frame, cx: &Ctx, top: i32, k: u8) {
        let film = self.reel.top[usize::from(k)];
        let r = Rect::new(ROW.x, ROWS_AT + u16::from(k - 1) * PITCH, ROW.w, ROW.h);
        let hit = Hit::File(k);
        self.s.spot_at(r, hit);
        let Some(s) = self.s.screen(r) else { return };
        kit::key(f, cx, s, self.s.state(hit));
        let p = Rect::new(r.x + 4, r.y + 4, SMALL.0, SMALL.1);
        let pic = self.reel.small[usize::from(k) - 1].filter(|s| s.0 == film.name);
        if let (Some((_, pic)), Ok(y)) = (pic, i16::try_from(top + i32::from(p.y))) {
            f.push(Cmd::Pic { x: p.x, y, pic });
        } else {
            self.rounded(f, p, &|_| DARK, &SMALL_ROUNDS, None);
        }
        if film.place > 0 {
            let w = p.w - 12;
            let seen = (u32::from(w) * u32::from(film.part()) / 1000) as u16;
            for (w, color) in [(w, 0xB000_0000), (seen, 0xFF4F_B8F4)] {
                if let Some(r) = self.s.screen(Rect::new(p.x + 6, p.bottom() - 9, w, 4)) {
                    f.push(Cmd::Tint {
                        r,
                        color: kit::keep(color),
                    });
                }
            }
        }
        let plays = film.state != b'n';
        let ink = if plays { TEXT } else { DIM };
        let x = r.x + 118;
        let room = 404 - x - 8;
        fitted(f, top, x, r.y + 27, cx.fonts.ui, ink, film.name.get(), room);
        text(f, top, x, r.y + 50, cx.fonts.label, DIM, film.words().get());
        if self.reel.orb.is_none()
            && let Some(pics) = cx.pics
        {
            self.reel.orb = pics.alloc(SMALL_ORB, SMALL_ORB).inspect(|&p| {
                pics.write(p, |out| {
                    for (i, o) in out.iter_mut().enumerate() {
                        *o = piece(4, i as u16 % SMALL_ORB, i as u16 / SMALL_ORB);
                    }
                });
            });
        }
        if let (true, Some(pic), Ok(y)) = (
            plays,
            self.reel.orb,
            i16::try_from(top + i32::from(r.y + 13)),
        ) {
            f.push(Cmd::Pic { x: 404, y, pic });
        }
    }
}
