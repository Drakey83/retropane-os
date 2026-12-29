//! The slide show (the pick 4A, R1146): the card's own pictures under
//! glass, one after another.
//!
//! Iterate, don't imitate (rule 0): Vista's read every picture whole, every
//! 15 seconds, and kept it at its full size. A camera's picture is some
//! 20 s of this CPU (4 MB at the 5 us a byte measured in run today-0115),
//! so ours is read straight to the widget's own pixels, a piece at a time
//! while nothing moves, only on the page shown, and changes by the hour on
//! the battery and by five minutes in the dock, and only while someone is
//! there: with the screen off, under an app or once Today rests it stops
//! where it is, half a picture read too, and goes on from there. Kept at 16 bits but for
//! its two rounded sides, in slots lent by programs that aren't up, so it
//! has no memory of its own.

use rp_app::dials::Step;
use rp_app::kit::{self, DIM, TEXT, mix};
use rp_app::{Argb, Cmd, Ctx, Frame, NetAsk, Pic, Pics, Rect, Text};
use rp_pim::jpeg::{Decoder, Progress};

/// A side with its round corners, across: what alone needs an alpha.
const SIDE: u16 = 12;
/// The widest one: a wide widget's glass, a pixel in.
const MOST: usize = 466;
/// Rows made a step.
const ROWS: u16 = 8;
/// Half of a change, ms: the old one goes under, or the new one comes up.
const HALF: u32 = 160;
/// Minutes a picture stands: on the battery, and on the dock's power.
const STAYS: (u32, u32) = (60, 5);
/// Pictures that can't be read passed over in one change.
const TRIES: u8 = 8;

/// The one slot big enough for the decoder's sums: a program's map's.
const ROOM: (u16, u16) = (kit::MAP_PIC.0 / 2, kit::MAP_PIC.1);

/// The size a `w` x `h` picture is read at: its own, or as near as
/// [`ROOM`] takes in the same shape (the wide one's 466 x 176 is 9% too
/// many: 444 x 168, stretched by 5% as it is laid; a slot of its own was
/// 56 KB of RAM with its frozen copy).
const fn read_at((w, h): (u16, u16)) -> (u16, u16) {
    let mut k = h;
    loop {
        let across = (w as u32 * k as u32 / h as u32) as u16 & !1;
        if across as u32 * k as u32 <= ROOM.0 as u32 * ROOM.1 as u32 || k == 1 {
            return (across, k);
        }
        k -= 1;
    }
}
const _: () = assert!(matches!(read_at((466, 176)), (444, 168)));
const _: () = assert!(matches!(read_at((226, 176)), (226, 176)));

/// A picture made: its middle in two halves, two pixels a word, then its
/// two sides.
#[derive(Clone, Copy)]
pub(super) struct Photo {
    pics: [Pic; 4],
    size: (u16, u16),
}

impl Photo {
    pub(super) fn new(pics: &Pics<'_>, (w, h): (u16, u16)) -> Option<Self> {
        let words = (w - 2 * SIDE) / 2;
        let half = words.div_ceil(2);
        let mut got = [None; 4];
        for (g, n) in got.iter_mut().zip([half, words - half, SIDE, SIDE]) {
            *g = pics.alloc_lent(n, h, true);
        }
        if let [Some(a), Some(b), Some(c), Some(d)] = got {
            return Some(Self {
                pics: [a, b, c, d],
                size: (w, h),
            });
        }
        for p in got.into_iter().flatten() {
            pics.free(p);
        }
        None
    }

    pub(super) fn whole(&self, pics: &Pics<'_>) -> bool {
        self.pics.iter().all(|p| pics.lent(*p))
    }

    /// A picture ready at 16 bits, the low byte first, put in it whole:
    /// false if it is too short.
    #[cfg_attr(target_os = "none", optimize(speed))]
    pub(super) fn lay(&self, pics: &Pics<'_>, px: &[u8]) -> bool {
        let (n, side) = (usize::from(self.size.0), usize::from(SIDE));
        let px = px.as_chunks::<2>().0;
        if px.len() < n * usize::from(self.size.1) {
            return false;
        }
        let two = |c: &[[u8; 2]; 2]| u32::from_le_bytes([c[0][0], c[0][1], c[1][0], c[1][1]]);
        let mut x0 = side;
        for (k, pic) in self.pics.into_iter().enumerate() {
            let wide = usize::from(pic.w);
            pics.write(pic, |out| {
                for (y, (out, row)) in out.chunks_mut(wide).zip(px.chunks(n)).enumerate() {
                    if k < 2 {
                        let row = row[x0..].as_chunks::<2>().0;
                        for (o, c) in out.iter_mut().zip(row) {
                            *o = two(c);
                        }
                        continue;
                    }
                    let x1 = if k == 2 { 0 } else { n - side };
                    for (i, o) in out.iter_mut().enumerate() {
                        let c = u32::from(u16::from_le_bytes(row[x1 + i]));
                        let up = |v: u32, top: u32| v * 255 / top;
                        let (r, g, b) = (up(c >> 11, 31), up(c >> 5 & 63, 63), up(c & 31, 31));
                        let c = r << 16 | g << 8 | b;
                        let a = cover(((x1 + i) as u16, y as u16), self.size);
                        *o = kit::alpha(c, a as u8);
                    }
                }
            });
            x0 += 2 * wide;
        }
        true
    }

    pub(super) fn free(self, pics: &Pics<'_>) {
        for p in self.pics {
            pics.free(p);
        }
    }

    pub(super) fn draw(&self, f: &mut Frame, x: u16, y: u16) {
        let [a, b, left, right] = self.pics;
        let y = y as i16;
        for (x, pic) in [(x, left), (x + self.size.0 - SIDE, right)] {
            f.push(Cmd::Pic { x, y, pic });
        }
        for (x, pic) in [(x + SIDE, a), (x + SIDE + 2 * a.w, b)] {
            f.push(Cmd::Pic16 { x, y, pic });
        }
    }
}

/// What was asked of the card.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    List,
    Piece,
}

/// How far the next picture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// None wanted.
    Rest,
    /// The card's list wanted.
    List,
    /// The card's picture `n`, from its byte `at`.
    Read { n: u16, at: u64 },
    /// Read; its rows made down to `y`.
    Make { y: u16 },
    /// Made: the one shown goes under, then it comes up.
    Turn,
}

pub struct Slides {
    pub(super) stage: Stage,
    asked: Option<Asked>,
    dec: Decoder,
    /// The decoder's sums, while one is read.
    sums: Option<Pic>,
    up: Option<Photo>,
    next: Option<Photo>,
    /// The plate's two sides, while one takes another's place.
    veil: Option<[Pic; 2]>,
    /// How much of what is shown the plate leaves, of 255.
    lit: u8,
    /// The size the shown page has it at.
    size: Option<(u16, u16)>,
    /// When the last change was begun, in minutes, and at what size.
    since: Option<(u32, (u16, u16))>,
    /// Which picture is next, and how many of this change's were passed
    /// over.
    turn: u32,
    tries: u8,
    /// The card has none (or there is no card).
    none: bool,
    /// No one is there to see it ([`rp_app::desktop::Home::looked_at`]).
    alone: bool,
    ms: u32,
}

/// The light over pixel (`x`, `y`) of a `w` x `h` picture: the shine across
/// its top, slanted, and its bright rim.
fn shade(c: Argb, (x, y): (u16, u16), (w, h): (u16, u16)) -> Argb {
    let (x, y, w, h) = (u32::from(x), u32::from(y), u32::from(w), u32::from(h));
    let line = h * (410 - 164 * x / w) / 1024;
    let mut c = c;
    if y < line {
        c = mix(c, 0xFF_FFFF, (10 + 33 * (line - y) / line) as u8);
    }
    if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
        c = mix(c, 0xEB_F5FF, (158 - 76 * y / h) as u8);
    }
    c
}

/// How far (`x`, `y`) is inside its corner's curve, in sixteenths of a
/// pixel; `None` clear of the corners.
fn curve((x, y): (u16, u16), (w, h): (u16, u16)) -> Option<i32> {
    let from = |v: u16, of: u16| {
        let v = v.min(of - 1 - v);
        (i32::from(SIDE.saturating_sub(v)) * 16 - 8).max(0)
    };
    let (dx, dy) = (from(x, w), from(y, h));
    (dx > 0 && dy > 0).then(|| i32::from(SIDE) * 16 - (dx * dx + dy * dy).isqrt())
}

/// Where pixel `v` of `to` lies among the `of` read: the one before it,
/// and how far it is on to the next, of 255.
const fn between(v: u16, to: u16, of: u16) -> (u16, u8) {
    let at = v as u32 * (of as u32 - 1) * 255 / (to as u32 - 1);
    ((at / 255) as u16, (at % 255) as u8)
}

/// How much of it is inside, of 255.
fn cover(at: (u16, u16), size: (u16, u16)) -> u32 {
    curve(at, size).map_or(255, |d| (d + 8).clamp(0, 16).cast_unsigned() * 255 / 16)
}

/// A pixel at 16 bits, the 2 x 2 ordered dither hiding the steps.
const fn to565(c: Argb, x: usize, y: usize) -> u32 {
    let d = [[0u32, 2], [3, 1]][y & 1][x & 1];
    const fn at(v: u32, top: u32) -> u32 {
        if v > top { top } else { v }
    }
    let r = at((c >> 16 & 255) + d * 2, 255) >> 3;
    let g = at((c >> 8 & 255) + d, 255) >> 2;
    let b = at((c & 255) + d * 2, 255) >> 3;
    r << 11 | g << 5 | b
}

/// What a picture goes under as another takes its place.
const fn plate(light: bool) -> Argb {
    if light { 0xE6_E9ED } else { 0x1C_2026 }
}

impl Slides {
    pub const NEW: Self = Self {
        stage: Stage::Rest,
        asked: None,
        dec: Decoder::new(),
        sums: None,
        up: None,
        next: None,
        veil: None,
        lit: 255,
        size: None,
        since: None,
        turn: 0,
        tries: 0,
        none: false,
        alone: false,
        ms: 0,
    };

    /// Whether someone is there to see it. If not, nothing is read, made or
    /// changed, and what is half done is kept.
    pub const fn looked_at(&mut self, yes: bool) {
        self.alone = !yes;
    }

    /// Whether it waits for someone: a change on its way is finished, so
    /// none is left half under.
    const fn waits(&self) -> bool {
        self.alone && !(matches!(self.stage, Stage::Turn) && self.veil.is_some())
    }

    pub const fn asked(&self) -> bool {
        self.asked.is_some()
    }

    /// Where the shown page has it (its glass, and whether it changes by
    /// the day), if it does: whether the next picture is due.
    pub fn check(&mut self, cx: &Ctx, here: Option<(Rect, bool)>, docked: bool) {
        let Some(pics) = cx.pics else { return };
        let gone = |p: &Photo| !p.whole(pics);
        if self.up.as_ref().is_some_and(gone) {
            self.up.take().into_iter().for_each(|p| p.free(pics));
            self.since = None;
        }
        if self.next.as_ref().is_some_and(gone) || self.sums.is_some_and(|p| !pics.lent(p)) {
            self.stop(pics);
            self.since = None;
        }
        let came = here.is_some() && self.size.is_none();
        self.size = here.map(|(r, _)| (r.w - 2, r.h - 2));
        let Some((size, (_, daily))) = self.size.zip(here) else {
            // (off its page: what is being read waits for no one)
            if self.stage != Stage::Rest {
                self.stop(pics);
                self.since = None;
            }
            return;
        };
        let now = super::widget::minutes(cx.now);
        let day = |m: u32| m / rp_pim::date::DAY_MIN;
        let stays = if docked { STAYS.1 } else { STAYS.0 };
        let due = match self.since {
            None => true,
            Some((_, s)) if s != size => true,
            // (none on the card when last looked: looked again as its page
            // is come back to)
            Some(_) if came && self.up.is_none() => true,
            Some((at, _)) if daily => day(at) != day(now),
            Some((at, _)) => now.abs_diff(at) >= stays,
        };
        if due {
            if self.since.is_none() && self.turn == 0 {
                self.turn = now / STAYS.0;
            }
            self.stop(pics);
            self.since = Some((now, size));
            (self.stage, self.tries) = (Stage::List, 0);
        }
    }

    /// The card's next question, the desktop at rest.
    pub fn ask(&mut self) -> Option<NetAsk> {
        let (what, arg, asked): (&'static [u8], _, _) = match self.stage {
            _ if self.asked.is_some() || self.waits() => return None,
            Stage::List => (b"CARDFILES", Text::of(b"pic"), Asked::List),
            Stage::Read { n, at } => {
                let mut b = [0u8; 32];
                let k = {
                    let mut o = rp_app::Bytes::new(&mut b);
                    let _ = core::fmt::Write::write_fmt(&mut o, format_args!("{n} pic {at}"));
                    o.len()
                };
                (b"CARDFILE", Text::of(&b[..k]), Asked::Piece)
            }
            _ => return None,
        };
        self.asked = Some(asked);
        Some(NetAsk { what, arg })
    }

    /// The card's answer: whether the widget looks another way for it.
    pub fn answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> bool {
        let (Some(asked), Some(pics)) = (self.asked.take(), cx.pics) else {
            return false;
        };
        match (asked, self.stage) {
            (Asked::List, Stage::List) => {
                let lines = || body.split(|&c| c == b'\n').filter(|l| !l.is_empty());
                let count = if ok { lines().count() } else { 0 };
                let was = core::mem::replace(&mut self.none, count == 0);
                let n = (count > 0)
                    .then(|| lines().nth(self.turn as usize % count))
                    .flatten()
                    .and_then(|l| core::str::from_utf8(l.split(|&c| c == b'|').next()?).ok())
                    .and_then(|n| n.parse().ok());
                self.turn = self.turn.wrapping_add(1);
                self.stage = match n {
                    Some(n) if usize::from(self.tries) < count => Stage::Read { n, at: 0 },
                    _ => Stage::Rest,
                };
                was != self.none
            }
            (Asked::Piece, Stage::Read { n, at }) => {
                self.piece(pics, ok, body, n, at);
                false
            }
            // (its page left, or its size changed, since it was asked)
            _ => false,
        }
    }

    fn piece(&mut self, pics: &Pics<'_>, ok: bool, body: &[u8], n: u16, at: u64) {
        let (Some(size), Some((len, data))) =
            (self.size.filter(|_| ok), body.split_first_chunk::<4>())
        else {
            return self.pass(pics);
        };
        if at == 0 {
            let (w, h) = read_at(size);
            if let Some(old) = self.sums.take() {
                pics.free(old);
            }
            self.sums = pics.alloc_lent(ROOM.0, ROOM.1, true);
            self.dec = Decoder::sized(w, h);
            self.dec.pace();
            if let Some(p) = self.sums {
                pics.write(p, |px| px.fill(0));
            }
        }
        let Some(sums) = self.sums else {
            // (no room for one now: the one shown stands until its next)
            return self.stop(pics);
        };
        let last = at + data.len() as u64 >= u64::from(u32::from_le_bytes(*len));
        let mut got = None;
        let dec = &mut self.dec;
        pics.write(sums, |px| got = dec.feed(data, last, px).ok());
        match got {
            Some(Progress::Done) => self.stage = Stage::Make { y: 0 },
            // (a last piece may take more than one feed)
            Some(Progress::More(k)) if k > 0 && (!last || k < data.len()) => {
                self.stage = Stage::Read {
                    n,
                    at: at + k as u64,
                };
            }
            _ => self.pass(pics),
        }
    }

    /// One that can't be read passed over: the next one's turn.
    fn pass(&mut self, pics: &Pics<'_>) {
        let tries = self.tries + 1;
        self.stop(pics);
        if tries < TRIES {
            (self.stage, self.tries) = (Stage::List, tries);
        }
    }

    /// What is on its way dropped; the one shown stays, whole.
    fn stop(&mut self, pics: &Pics<'_>) {
        self.stage = Stage::Rest;
        self.lit = 255;
        self.next.take().into_iter().for_each(|p| p.free(pics));
        let veil = self.veil.take().into_iter().flatten();
        for p in veil.chain(self.sums.take()) {
            pics.free(p);
        }
    }

    /// Everything given back: it is on no page.
    pub fn put_away(&mut self, cx: &Ctx) {
        if let Some(pics) = cx.pics {
            self.stop(pics);
            self.up.take().into_iter().for_each(|p| p.free(pics));
        }
        (self.since, self.size) = (None, None);
    }

    /// Whether a step has something to do.
    pub const fn due(&self) -> bool {
        matches!(self.stage, Stage::Make { .. } | Stage::Turn) && !self.waits()
    }

    /// One step, the desktop at rest: some rows made, or the change a
    /// little further on.
    pub fn step(&mut self, cx: &Ctx, still: bool) -> Step {
        let gone = cx.ms.wrapping_sub(self.ms).clamp(8, 40);
        self.ms = cx.ms;
        let Some(pics) = cx.pics else {
            return Step::Rest;
        };
        if self.waits() {
            return Step::Rest;
        }
        match self.stage {
            Stage::Make { y } => {
                self.make(pics, y);
                Step::Painted
            }
            Stage::Turn => {
                let more = (gone * 255 / HALF) as u8;
                if self.next.is_some() {
                    self.lit = self.lit.saturating_sub(more);
                    if still || self.lit == 0 {
                        // (under the plate whole: they change places)
                        let old = core::mem::replace(&mut self.up, self.next.take());
                        old.into_iter().for_each(|p| p.free(pics));
                        self.lit = if still { 255 } else { 0 };
                    }
                } else {
                    self.lit = self.lit.saturating_add(more);
                }
                if self.next.is_none() && self.lit == 255 {
                    self.stop(pics);
                } else {
                    self.cloak(pics, cx.look.light);
                }
                Step::Changed
            }
            _ => Step::Rest,
        }
    }

    /// Rows `y` on of the picture read, made as it will be shown.
    // (a pixel at a time, unlike the rest of the program, which is built small)
    #[cfg_attr(target_os = "none", optimize(speed))]
    fn make(&mut self, pics: &Pics<'_>, y: u16) {
        let Some((size, sums)) = self.size.zip(self.sums) else {
            return self.stop(pics);
        };
        if self.next.is_none() {
            self.next = Photo::new(pics, size);
        }
        let Some(photo) = self.next else {
            return self.stop(pics);
        };
        let (w, h) = size;
        let (n, side) = (usize::from(w), usize::from(SIDE));
        let from = self.dec.pixels();
        let read = read_at(size);
        let to = (y + ROWS).min(h);
        for y in y..to {
            // (by way of the stack: one picture open at a time)
            let mut row = [0 as Argb; MOST];
            let row = &mut row[..n];
            let _ = pics.read(sums, |px| {
                let one = |x: u16, y: u16| {
                    let (r, g, b) = from.rgb(px, x.into(), y.into());
                    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
                };
                // (each pixel between the four read round it; as read,
                // where it was read at its own size)
                let (sy, fy) = between(y, h, read.1);
                let down = |x: u16| match fy {
                    0 => one(x, sy),
                    _ => mix(one(x, sy), one(x, sy + 1), fy),
                };
                let mut had = (0, down(0), down(1));
                for (x, c) in (0u16..).zip(row.iter_mut()) {
                    let (sx, fx) = between(x, w, read.0);
                    if had.0 != sx {
                        let on = if sx + 1 < read.0 { down(sx + 1) } else { had.2 };
                        had = (sx, had.2, on);
                    }
                    *c = shade(mix(had.1, had.2, fx), (x, y), size);
                }
            });
            let at = usize::from(y);
            let mut x0 = side;
            for (k, pic) in photo.pics.into_iter().enumerate() {
                let wide = usize::from(pic.w);
                pics.write(pic, |px| {
                    let out = &mut px[at * wide..][..wide];
                    if k < 2 {
                        for (i, o) in out.iter_mut().enumerate() {
                            let x = x0 + 2 * i;
                            *o = to565(row[x], x, at) | to565(row[x + 1], x + 1, at) << 16;
                        }
                    } else {
                        let x1 = if k == 2 { 0 } else { n - side };
                        for (i, o) in out.iter_mut().enumerate() {
                            let p = ((x1 + i) as u16, y);
                            let c = match curve(p, size) {
                                Some(d) if d < 20 => mix(row[x1 + i], 0xEB_F5FF, 144),
                                _ => row[x1 + i],
                            };
                            *o = kit::alpha(c, cover(p, size) as u8);
                        }
                    }
                });
                x0 += 2 * wide;
            }
        }
        self.stage = Stage::Make { y: to };
        if to == h {
            pics.free(sums);
            self.sums = None;
            self.stage = Stage::Turn;
        }
    }

    /// The plate's sides at what [`Self::lit`] leaves: a tint has no round
    /// corners. With no slot for them the change is a plain one.
    fn cloak(&mut self, pics: &Pics<'_>, light: bool) {
        let Some(size) = self.size else { return };
        if self.veil.is_none() {
            let two = [(); 2].map(|()| pics.alloc_lent(SIDE, size.1, true));
            let [Some(a), Some(b)] = two else {
                for p in two.into_iter().flatten() {
                    pics.free(p);
                }
                if let Some(p) = self.next.take() {
                    let old = self.up.replace(p);
                    old.into_iter().for_each(|p| p.free(pics));
                }
                return self.stop(pics);
            };
            self.veil = Some([a, b]);
        }
        let most = u32::from(255 - self.lit);
        for (pic, x0) in self.veil.into_iter().flatten().zip([0, size.0 - SIDE]) {
            pics.write(pic, |px| {
                for (i, o) in (0u16..).zip(px.iter_mut()) {
                    let p = (x0 + i % SIDE, i / SIDE);
                    *o = kit::alpha(plate(light), (cover(p, size) * most / 255) as u8);
                }
            });
        }
    }

    pub fn draw(&self, f: &mut Frame, cx: &Ctx, r: Rect) {
        let (x, y) = (r.x + 1, r.y + 1);
        let size = (r.w - 2, r.h - 2);
        match self.up.filter(|p| p.size == size) {
            Some(p) => p.draw(f, x, y),
            None => {
                kit::panel(f, cx, r);
                kit::text(f, r.x + 14, r.y + 24, cx.fonts.label, DIM, b"SLIDE SHOW");
                let (a, b): (&[u8], &[u8]) = if self.none {
                    (b"No pictures", b"Put some on the SD card")
                } else {
                    (b"Your pictures", b"One after another")
                };
                kit::fitted(f, r.x + 14, r.y + 64, cx.fonts.ui, TEXT, a, r.w - 28);
                let mut y = r.y + 92;
                kit::wrap(cx.fonts.ui, b, r.w - 28, &mut |piece| {
                    kit::text(f, r.x + 14, y, cx.fonts.ui, DIM, piece);
                    y += 22;
                });
            }
        }
        if let Some([left, right]) = self.veil.filter(|_| self.size == Some(size)) {
            for (x, pic) in [(x, left), (x + size.0 - SIDE, right)] {
                f.push(Cmd::Pic {
                    x,
                    y: y as i16,
                    pic,
                });
            }
            f.push(Cmd::Tint {
                r: Rect::new(x + SIDE, y, size.0 - 2 * SIDE, size.1),
                color: kit::keep(kit::alpha(plate(cx.look.light), 255 - self.lit)),
            });
        }
    }
}
