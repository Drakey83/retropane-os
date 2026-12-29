//! The names on a street map (R477): which to show, where, and their
//! letters drawn along the street.
//!
//! Iterate, don't imitate (rule 0):
//! - **Their way.** A phone lays out every name on the GPU each frame, from
//!   font files with every script on Earth, tens of megabytes of them.
//! - **Ours.** Names are placed once, when the map is drawn, the biggest
//!   streets first, each on the straightest long piece of its street, and
//!   turned from the shell's own letters into the map's own layers.
//! - **Why it wins.** Nothing to lay out again on a pan, a look change or a
//!   redraw, no second font, and a name the font can't write is shown in
//!   the Latin letters the map carries (Tokyo), never with letters missing.

use crate::maplayers::{H, LAYERS, Layer, PLANE, W};
use crate::streetmap::At;
use crate::streets::{self, Error, Feature, Shape, Step, Work};

/// A letter's picture: its cover, `w * h` bytes, and where it sits.
#[derive(Clone, Copy, Debug)]
pub struct Letter<'a> {
    /// Its cover, a byte a pixel.
    pub cover: &'a [u8],
    /// The cover's width.
    pub w: i32,
    /// The cover's height.
    pub h: i32,
    /// The cover's left from the pen.
    pub left: i32,
    /// The cover's top above the baseline.
    pub top: i32,
    /// How far the pen moves on.
    pub advance: i32,
}

/// The letters a name is drawn with (the shell's font).
pub trait Letters {
    /// The letter for an ASCII character, if the font has it.
    fn letter(&self, c: u8) -> Option<Letter<'_>>;
    /// The height of a capital, pixels.
    fn capital(&self) -> i32;
}

/// The most letters of a name shown (longer ones are left out).
const LONGEST: usize = 40;
/// The names kept on a view.
const NAMES: usize = 48;
/// The spots kept clear, a few along each name.
const SPOTS: usize = 480;
/// The same name again only this far off, pixels.
const AGAIN: i32 = 260;
/// Parts of a pixel.
const SUB: i32 = 256;

/// U+00C0 to U+00FF without their marks ('.': not a letter), made with
/// Unicode's own tables, as the two below.
const LATIN_1: &[u8; 64] = b"AAAAAAACEEEEIIIIDNOOOOO.OUUUUYTsaaaaaaaceeeeiiiidnooooo.ouuuuyty";
/// U+0100 to U+017F.
const LATIN_A: &[u8; 128] = b"AaAaAaCcCcCcCcDdDdEeEeEeEeEeGgGgGgGgHhHhIiIiIiIiIiIiJjKkkLlLlLlL\
    lLlNnNnNnnNnOoOoOoOoRrRrRrSsSsSsSsTtTtTtUuUuUuUuUuUuWwYyYZzZzZzs";
/// U+1E00 to U+1EFF (Vietnamese among them).
const LATIN_MORE: &[u8; 256] = b"AaBbBbBbCcDdDdDdDdDdEeEeEeEeEeFfGgHhHhHhHhHhIiIiKkKkKkLlLlLlLlMm\
    MmMmNnNnNnNnOoOoOoOoPpPpRrRrRrRrSsSsSsSsSsTtTtTtTtUuUuUuUuUuVvVv\
    WwWwWwWwWwXxXxYyZzZzZzhtwyas..S.AaAaAaAaAaAaAaAaAaAaAaAaEeEeEeEe\
    EeEeEeEeIiIiOoOoOoOoOoOoOoOoOoOoOoOoUuUuUuUuUuUuUuYyYyYyYy......";

/// `raw` (UTF-8) in the letters the font has, into `out`: accents off,
/// anything else no name at all; its length.
fn plain(raw: &[u8], out: &mut [u8; LONGEST]) -> Option<usize> {
    let mut n = 0;
    for c in core::str::from_utf8(raw).ok()?.chars() {
        let k = c as usize;
        let b = match k {
            0x20..=0x7E => k as u8,
            0xA0 => b' ',
            0xC0..=0xFF => LATIN_1[k - 0xC0],
            0x100..=0x17F => LATIN_A[k - 0x100],
            0x1E00..=0x1EFF => LATIN_MORE[k - 0x1E00],
            // Vietnamese's horned letters, Romanian's comma below, the
            // typesetter's apostrophe and dashes.
            0x1A0 => b'O',
            0x1A1 => b'o',
            0x1AF => b'U',
            0x1B0 => b'u',
            0x218 => b'S',
            0x219 => b's',
            0x21A => b'T',
            0x21B => b't',
            0x2018 | 0x2019 | 0x2BB | 0x2BC => b'\'',
            0x2010..=0x2014 => b'-',
            _ => return None,
        };
        if b == b'.' && k != 0x2E {
            return None;
        }
        *out.get_mut(n)? = b;
        n += 1;
    }
    (n > 0).then_some(n)
}

/// The name of `f` as it can be shown: its own if the font can write it
/// all, else the map's Latin one, else none.
fn shown(f: &Feature<'_>, out: &mut [u8; LONGEST]) -> Option<usize> {
    plain(f.name, out).or_else(|| plain(f.latin, out))
}

/// The names already on a view.
pub struct Names {
    spots: [(i16, i16); SPOTS],
    spots_n: usize,
    kept: [(u32, i16, i16); NAMES],
    kept_n: usize,
    /// The part of the view names may use: left, top, right, bottom.
    room: (i32, i32, i32, i32),
}

/// The kinds of names, the most wanted first.
pub const TURNS: usize = 5;

/// The turn a feature's name is placed in; `None`: not shown at `zoom`.
fn turn(f: &Feature<'_>, zoom: u8) -> Option<usize> {
    match (f.layer, f.class) {
        (b"place", b"city" | b"town" | b"village") => Some(0),
        (b"transportation_name", b"motorway" | b"trunk" | b"primary") => Some(1),
        (b"place", b"suburb" | b"quarter" | b"neighbourhood" | b"hamlet") if zoom <= 14 => Some(2),
        (b"transportation_name", b"secondary" | b"tertiary") => Some(3),
        (b"transportation_name", b"minor") if zoom >= 14 => Some(4),
        (b"transportation_name", b"service") if zoom >= 16 => Some(4),
        _ => None,
    }
}

impl Names {
    /// No names, and no room for any before [`Self::start`].
    pub const EMPTY: Self = Self {
        spots: [(0, 0); SPOTS],
        spots_n: 0,
        kept: [(0, 0, 0); NAMES],
        kept_n: 0,
        room: (0, 0, 0, 0),
    };

    /// A view with no names yet, `room` (left, top, right, bottom) theirs.
    #[must_use]
    pub const fn new(room: (i32, i32, i32, i32)) -> Self {
        Self {
            room,
            ..Self::EMPTY
        }
    }

    /// [`Self::new`] where it lies (2.3 KB: never made on the stack).
    pub const fn start(&mut self, room: (i32, i32, i32, i32)) {
        (self.spots_n, self.kept_n, self.room) = (0, 0, room);
    }

    /// Keeps names off a disc about (`x`, `y`): the pin, the keys.
    pub fn keep_clear(&mut self, x: i32, y: i32) {
        if let Some(s) = self.spots.get_mut(self.spots_n) {
            *s = (x as i16, y as i16);
            self.spots_n += 1;
        }
    }

    /// Places and draws `tile`'s names of `turn` (0 to [`TURNS`] - 1; every
    /// tile's turn 0 first, then every tile's turn 1...), from feature
    /// `from` on, until all are (`true`) or `work` is done.
    ///
    /// # Errors
    ///
    /// As [`streets::read`]; [`Error::Bad`] if `layers` is too small.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        tile: &[u8],
        at: At,
        turn_now: usize,
        from: &mut u32,
        work: &mut Work,
        font: &impl Letters,
        layers: &mut [u8],
    ) -> Result<bool, Error> {
        let mut n = 0u32;
        let text = layers
            .get_mut(Layer::Text as usize * PLANE..LAYERS * PLANE)
            .ok_or(Error::Bad)?;
        streets::read(
            tile,
            |l| l == b"place" || l == b"transportation_name",
            |f| {
                n += 1;
                if n <= *from || work.over() {
                    return;
                }
                *from = n;
                if turn(f, at.zoom) != Some(turn_now) {
                    return;
                }
                let mut name = [0u8; LONGEST];
                let Some(n) = shown(f, &mut name) else { return };
                let name = &name[..n];
                let long: i32 = name
                    .iter()
                    .filter_map(|&c| font.letter(c))
                    .map(|l| l.advance)
                    .sum();
                let line = match f.shape {
                    Shape::Line => straightest(f, at, self.inside(font.capital()), work),
                    Shape::Point => f.steps().next().and_then(|s| match s {
                        Step::Move(x, y) => at.point(x, y, f.extent).map(|p| (p, (p.0 + SUB, p.1))),
                        _ => None,
                    }),
                    Shape::Area => None,
                };
                let Some((a, b)) = line else { return };
                let (dx, dy) = (i64::from(b.0 - a.0), i64::from(b.1 - a.1));
                let run = ((dx * dx + dy * dy) as u64).isqrt() as i64;
                if run == 0 || (f.shape == Shape::Line && run < i64::from((long + 8) * SUB)) {
                    return;
                }
                // Read left to right, or upward on a street straight up.
                let flip = dx < 0 || (dx == 0 && dy > 0);
                let way = |d: i64| (d * i64::from(SUB) / run) as i32 * if flip { -1 } else { 1 };
                // The middle of what shows of it first, then either way
                // along it as far as the name still has street under it.
                let spare = if f.shape == Shape::Point {
                    0
                } else {
                    (run - i64::from(long * SUB)) / 2
                };
                let tries = if spare < i64::from(8 * SUB) { 1 } else { 5 };
                for k in &[0i64, 1, -1, 2, -2][..tries] {
                    let off = k * spare / 2;
                    let on = |a: i32, b: i32, d: i64| {
                        let mid = if f.shape == Shape::Point {
                            a
                        } else {
                            i32::midpoint(a, b)
                        };
                        mid + (d * off / run) as i32
                    };
                    let set = Set {
                        x: on(a.0, b.0, dx),
                        y: on(a.1, b.1, dy),
                        c: way(dx),
                        s: way(dy),
                        long,
                        up: font.capital(),
                    };
                    if self.claim(&set, name, work) {
                        set.draw(name, font, text, work);
                        break;
                    }
                }
            },
        )?;
        Ok(!work.over())
    }

    /// Where a name's middle line may run: the room, less half its height.
    fn inside(&self, capital: i32) -> (i32, i32, i32, i32) {
        let half = capital / 2 + 4;
        let (l, t, r, b) = self.room;
        (
            (l + half) * SUB,
            (t + half) * SUB,
            (r - half) * SUB,
            (b - half) * SUB,
        )
    }

    /// Whether a name fits there; if so its place is taken.
    fn claim(&mut self, set: &Set, name: &[u8], work: &mut Work) -> bool {
        // Spots a name's height apart along it, each kept that far from
        // every other name's.
        let gap = set.up + 4;
        let n = (set.long / gap + 1).max(2);
        let key = number_of(name);
        if self.kept_n == NAMES || self.spots_n + n as usize > SPOTS {
            return false;
        }
        let (mx, my) = (set.x / SUB, set.y / SUB);
        let near = |x: i16, y: i16, d: i32| {
            let (dx, dy) = (i32::from(x) - mx, i32::from(y) - my);
            dx * dx + dy * dy < d * d
        };
        if self.kept[..self.kept_n]
            .iter()
            .any(|&(k, x, y)| k == key && near(x, y, AGAIN))
        {
            return false;
        }
        let spot = |k: i32| {
            let along = k * set.long / (n - 1) - set.long / 2;
            (mx + along * set.c / SUB, my + along * set.s / SUB)
        };
        let half = set.up / 2 + 3;
        for k in 0..n {
            let (x, y) = spot(k);
            if x - half < self.room.0
                || y - half < self.room.1
                || x + half > self.room.2
                || y + half > self.room.3
            {
                return false;
            }
            work.add(self.spots_n as u32);
            let d = 2 * half;
            if self.spots[..self.spots_n].iter().any(|&(sx, sy)| {
                let (dx, dy) = (i32::from(sx) - x, i32::from(sy) - y);
                dx * dx + dy * dy < d * d
            }) {
                return false;
            }
        }
        for k in 0..n {
            let (x, y) = spot(k);
            self.spots[self.spots_n] = (x as i16, y as i16);
            self.spots_n += 1;
        }
        self.kept[self.kept_n] = (key, mx as i16, my as i16);
        self.kept_n += 1;
        true
    }

    /// The names on the view.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.kept_n
    }

    /// Whether there are none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.kept_n == 0
    }
}

/// A name's number (FNV-1a), to know it again.
fn number_of(name: &[u8]) -> u32 {
    name.iter().fold(0x811C_9DC5, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// The part of a line inside a box (left, top, right, bottom), if any.
fn clipped((a, b): Run, (l, t, r, m): (i32, i32, i32, i32)) -> Option<Run> {
    const ONE: i64 = 1 << 16;
    let (dx, dy) = (i64::from(b.0 - a.0), i64::from(b.1 - a.1));
    // How far along it goes in and comes out, 65,536ths.
    let (mut from, mut to) = (0, ONE);
    for (d, off) in [
        (-dx, i64::from(a.0 - l)),
        (dx, i64::from(r - a.0)),
        (-dy, i64::from(a.1 - t)),
        (dy, i64::from(m - a.1)),
    ] {
        if d == 0 {
            if off < 0 {
                return None;
            }
        } else if d < 0 {
            from = from.max(off * ONE / d);
        } else {
            to = to.min(off * ONE / d);
        }
    }
    let on = |k: i64| (a.0 + (dx * k / ONE) as i32, a.1 + (dy * k / ONE) as i32);
    (from < to).then(|| (on(from), on(to)))
}

/// The longest piece of a street that is nearly straight, of what shows in
/// `room` (up close a street's middle is off the view as a rule): its two
/// ends.
type Run = ((i32, i32), (i32, i32));

/// The most of a street's points looked at for its name's place (Seattle's
/// most: 70).
const BENDS: usize = 4096;

fn straightest(
    f: &Feature<'_>,
    at: At,
    room: (i32, i32, i32, i32),
    work: &mut Work,
) -> Option<Run> {
    let mut best: Option<(i64, Run)> = None;
    let mut run: Option<Run> = None;
    let mut keep = |r: Option<Run>| {
        if let Some((a, b)) = r.and_then(|r| clipped(r, room)) {
            let (dx, dy) = (i64::from(b.0 - a.0), i64::from(b.1 - a.1));
            let long = dx * dx + dy * dy;
            if best.is_none_or(|(l, _)| long > l) {
                best = Some((long, (a, b)));
            }
        }
    };
    let mut last = None;
    for s in f.steps().take(BENDS) {
        // (a square root and the divisions round it: a few points' worth)
        work.add(4);
        match s {
            Step::Move(x, y) => {
                keep(run.take());
                last = at.point(x, y, f.extent);
            }
            Step::Line(x, y) => {
                let to = at.point(x, y, f.extent);
                if let (Some(p), Some(q)) = (last, to) {
                    run = match run {
                        Some((a, b)) if bends_little(a, b, q) => Some((a, q)),
                        old => {
                            keep(old);
                            Some((p, q))
                        }
                    };
                } else {
                    keep(run.take());
                }
                last = to;
            }
            Step::Close => {}
        }
    }
    keep(run);
    best.map(|(_, r)| r)
}

/// Whether going on from `b` to `q` stays within two pixels of the line
/// from `a` to `q`, and onward.
fn bends_little(a: (i32, i32), b: (i32, i32), q: (i32, i32)) -> bool {
    let (dx, dy) = (i64::from(q.0 - a.0), i64::from(q.1 - a.1));
    let (ex, ey) = (i64::from(b.0 - a.0), i64::from(b.1 - a.1));
    let len = ((dx * dx + dy * dy) as u64).isqrt() as i64;
    let on = dx * ex + dy * ey;
    len > 0 && on > 0 && on <= len * len && (dx * ey - dy * ex).abs() / len <= i64::from(2 * SUB)
}

/// A name's place: its middle, its direction (`c`, `s` in 256ths), its
/// length and its capitals' height.
struct Set {
    x: i32,
    y: i32,
    c: i32,
    s: i32,
    long: i32,
    up: i32,
}

impl Set {
    /// Its letters, turned, into the text layer (`text` starts there).
    fn draw(&self, name: &[u8], font: &impl Letters, text: &mut [u8], work: &mut Work) {
        let mut pen = -self.long / 2;
        // The baseline half a capital under the street's middle.
        let base = self.up / 2;
        for l in name.iter().filter_map(|&c| font.letter(c)) {
            if l.w > 0 && l.h > 0 && l.cover.len() >= (l.w * l.h) as usize {
                work.add(((l.w + 4) * (l.h + 4)) as u32);
                self.letter(&l, pen + l.left, base - l.top, text);
            }
            pen += l.advance;
        }
    }

    /// One letter whose cover's corner is (`left`, `top`) along the name.
    fn letter(&self, l: &Letter<'_>, left: i32, top: i32, text: &mut [u8]) {
        let (c, s) = (self.c, self.s);
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for (u, v) in [
            (left, top),
            (left + l.w, top),
            (left, top + l.h),
            (left + l.w, top + l.h),
        ] {
            let (x, y) = (self.x + u * c - v * s, self.y + u * s + v * c);
            (x0, y0) = (x0.min(x), y0.min(y));
            (x1, y1) = (x1.max(x), y1.max(y));
        }
        let on = |v: i32, most: usize| (v.div_euclid(SUB)).clamp(0, most as i32);
        for y in on(y0 - SUB, H)..on(y1 + 2 * SUB, H) {
            for x in on(x0 - SUB, W)..on(x1 + 2 * SUB, W) {
                // The pixel's middle back in the letter, 256ths.
                let (dx, dy) = (x * SUB + SUB / 2 - self.x, y * SUB + SUB / 2 - self.y);
                let u = (dx * c + dy * s) / SUB - left * SUB - SUB / 2;
                let v = (dy * c - dx * s) / SUB - top * SUB - SUB / 2;
                let cover = mixed(l, u, v);
                if cover > 0 {
                    let p = &mut text[y as usize * W + x as usize];
                    *p = (*p).max(cover);
                }
            }
        }
    }
}

/// The cover at (`u`, `v`) 256ths of a pixel into a letter, its four
/// neighbors mixed.
fn mixed(l: &Letter<'_>, u: i32, v: i32) -> u8 {
    let (x, y) = (u.div_euclid(SUB), v.div_euclid(SUB));
    if x < -1 || y < -1 || x >= l.w || y >= l.h {
        return 0;
    }
    let (fx, fy) = (u.rem_euclid(SUB), v.rem_euclid(SUB));
    let at = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= l.w || y >= l.h {
            0
        } else {
            i32::from(l.cover[(y * l.w + x) as usize])
        }
    };
    let top = at(x, y) * (SUB - fx) + at(x + 1, y) * fx;
    let foot = at(x, y + 1) * (SUB - fx) + at(x + 1, y + 1) * fx;
    ((top * (SUB - fy) + foot * fy) / (SUB * SUB)) as u8
}

/// The dark edge behind every name, two pixels round it, so it reads over
/// streets: once, after every name is drawn, for the names' pixels in
/// `rows` (the edge of a map's first rows starts it empty).
pub fn halo(layers: &mut [u8], rows: core::ops::Range<usize>) {
    let Some(two) = layers.get_mut(Layer::Halo as usize * PLANE..LAYERS * PLANE) else {
        return;
    };
    let (halo, text) = two.split_at_mut(PLANE);
    if rows.start == 0 {
        halo.fill(0);
    }
    for y in rows.start..rows.end.min(H) {
        for x in 0..W {
            let t = text[y * W + x];
            if t == 0 {
                continue;
            }
            for j in y.saturating_sub(2)..(y + 3).min(H) {
                // (a disc: the corners two away each way left out)
                let r = if j.abs_diff(y) == 2 { 1 } else { 2 };
                for p in &mut halo[j * W + x.saturating_sub(r)..j * W + (x + r + 1).min(W)] {
                    *p = (*p).max(t);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streets::made_up;
    use std::vec;
    use std::vec::Vec;

    /// A font of solid boxes, 6 wide and 10 high, 8 apart.
    struct Boxes;

    impl Letters for Boxes {
        fn letter(&self, c: u8) -> Option<Letter<'_>> {
            (c >= b' ').then_some(Letter {
                cover: &[255; 60],
                w: if c == b' ' { 0 } else { 6 },
                h: 10,
                left: 1,
                top: 10,
                advance: 8,
            })
        }
        fn capital(&self) -> i32 {
            10
        }
    }

    const HERE: At = At {
        zoom: 14,
        x: 100,
        y: 100,
    };
    const ROOM: (i32, i32, i32, i32) = (0, 0, W as i32, H as i32);

    /// A turn of a tile's names, `share` points a step: the most points
    /// one step looked at.
    fn whole(
        names: &mut Names,
        t: &[u8],
        at: At,
        turn: usize,
        share: u32,
        layers: &mut [u8],
    ) -> Result<u32, Error> {
        let (mut from, mut most) = (0, 0);
        loop {
            let mut work = Work::new(share);
            let done = names.draw(t, at, turn, &mut from, &mut work, &Boxes, layers)?;
            most = most.max(work.done());
            if done {
                return Ok(most);
            }
        }
    }

    /// Hostile: more names than a map has, each longer than any shown; the
    /// longest that is; and streets of as many bends as a tile holds.
    #[test]
    fn names_without_end_never_hold_a_step_up() {
        let mut layers = vec![0u8; PLANE * LAYERS];
        let mut names = Names::new(ROOM);
        let line = |y: i32| made_up::line(&[(0, y), (4000, y)]);
        let class = "primary";
        let tile = |d, name: &str| made_up::named("transportation_name", d, class, name, "");
        let long = "x".repeat(300_000);
        assert!(
            whole(
                &mut names,
                &tile(line(9), &long),
                HERE,
                1,
                16_384,
                &mut layers
            )
            .unwrap()
                < 99
        );
        assert!(names.is_empty(), "too long: left out, not cut");
        // Forty letters stand on a street with room for them.
        let near = At {
            zoom: 16,
            x: -300,
            y: -300,
        };
        let forty = "y".repeat(LONGEST);
        let t = tile(line(2048), &forty);
        let most = whole(&mut names, &t, near, 1, 16_384, &mut layers).unwrap();
        assert_eq!(names.len(), 1);
        assert!(most < 16_384, "{most}");
        // Ten thousand names: the view's own number at most.
        let many: Vec<u8> = (0..10_000)
            .flat_map(|k| tile(line(k * 97 % 4000), &std::format!("Street {k}")))
            .collect();
        let most = whole(&mut names, &many, near, 1, 16_384, &mut layers).unwrap();
        assert!(names.len() <= NAMES);
        assert!(most < 3 * 16_384, "{most}");
        // As many bends as fit a tile.
        let bends: Vec<_> = (0..100_000).map(|k| (k % 2 * 60, k % 2 * 50)).collect();
        let t = tile(made_up::line(&bends), "Bent St");
        let most = whole(&mut names, &t, near, 1, 16_384, &mut layers).unwrap();
        assert!(most < 2 * 16_384, "{most}");
    }

    /// A street: its line, its name, its class.
    type Street<'a> = (&'a [(i32, i32)], &'a str, &'a str);

    fn named(streets: &[Street<'_>]) -> (Vec<u8>, usize) {
        let mut layers = vec![0u8; PLANE * LAYERS];
        let mut names = Names::new(ROOM);
        for turn in 0..TURNS {
            for (line, name, class) in streets {
                let t = made_up::named("transportation_name", made_up::line(line), class, name, "");
                whole(&mut names, &t, HERE, turn, u32::MAX, &mut layers).unwrap();
            }
        }
        halo(&mut layers, 0..200);
        halo(&mut layers, 200..H);
        (layers, names.len())
    }

    fn ink(layers: &[u8], l: Layer) -> (usize, usize, usize, usize) {
        let p = &layers[l as usize * PLANE..][..PLANE];
        let on: Vec<_> = (0..PLANE)
            .filter(|&i| p[i] > 127)
            .map(|i| (i % W, i / W))
            .collect();
        let xs = on.iter().map(|p| p.0);
        let ys = on.iter().map(|p| p.1);
        (
            xs.clone().min().unwrap(),
            ys.clone().min().unwrap(),
            xs.max().unwrap(),
            ys.max().unwrap(),
        )
    }

    #[test]
    fn a_name_sits_on_the_middle_of_its_street_and_its_edge_round_it() {
        // Along y = 228, from x = 100 to 350: 7 letters, 56 px.
        let (a, n) = named(&[(&[(0, 2048), (4000, 2048)], "Oak Ave", "minor")]);
        assert_eq!(n, 1);
        let (x0, y0, x1, y1) = ink(&a, Layer::Text);
        assert_eq!((x0, y0, x1, y1), (198, 223, 251, 232));
        assert_eq!(ink(&a, Layer::Halo), (x0 - 2, y0 - 2, x1 + 2, y1 + 2));
    }

    /// Any way a street was drawn, its name is never upside down.
    #[test]
    fn a_name_reads_left_to_right_whichever_way_the_street_runs() {
        let there: &[(i32, i32)] = &[(0, 1000), (4000, 2600)];
        let back: &[(i32, i32)] = &[(4000, 2600), (0, 1000)];
        assert_eq!(
            named(&[(there, "Pine St", "minor")]).0,
            named(&[(back, "Pine St", "minor")]).0
        );
        let (a, _) = named(&[(&[(2048, 0), (2048, 4000)], "Pine St", "minor")]);
        let (x0, y0, x1, y1) = ink(&a, Layer::Text);
        assert!(y1 - y0 > 45 && x1 - x0 < 12, "straight up its street");
    }

    #[test]
    fn names_never_cross_and_the_big_street_wins() {
        let small: &[(i32, i32)] = &[(0, 2048), (4000, 2048)];
        let big: Street<'_> = (&[(2048, 0), (2048, 4000)], "Big Ave", "primary");
        let text = |l: &[u8]| l[Layer::Text as usize * PLANE..][..PLANE].to_vec();
        let (alone, _) = named(&[big]);
        // Both middles are the same spot: the small street's name moves
        // along it, and nothing of the big one's is touched.
        let (both, n) = named(&[(small, "Small St", "minor"), big]);
        assert_eq!(n, 2);
        let (alone, both) = (text(&alone), text(&both));
        let ink = |t: &[u8]| t.iter().filter(|&&v| v > 127).count();
        assert!(alone.iter().zip(&both).all(|(a, b)| *a <= *b));
        // (seven letters of 6 by 10, moved half a pixel: 5 of each row's 6
        // more than half inked)
        assert_eq!(ink(&both), ink(&alone) + 7 * 50, "no letter over another");
        // No street left to move along: the big one's alone.
        let short: &[(i32, i32)] = &[(1400, 2048), (2700, 2048)];
        assert_eq!(named(&[(short, "Small St", "minor"), big]).1, 1);
        let (_, n) = named(&[
            (&[(0, 500), (4000, 500)], "Oak Ave", "minor"),
            (&[(0, 900), (4000, 900)], "Oak Ave", "minor"),
            (&[(0, 1500), (4000, 1500)], "Elm Ave", "minor"),
        ]);
        assert_eq!(n, 2, "one name once");
        let (_, n) = named(&[(&[(0, 500), (600, 500)], "Longer than its street", "minor")]);
        assert_eq!(n, 0);
    }

    /// Up close most of a street is off the view: its name is where it
    /// shows, whole.
    #[test]
    fn a_street_is_named_where_it_shows() {
        // Drawn from far left to just into the view: its own middle is off.
        let (a, n) = named(&[(&[(-9000, 1000), (2500, 1000)], "Oak Ave", "minor")]);
        assert_eq!(n, 1);
        let (x0, _, x1, _) = ink(&a, Layer::Text);
        assert!(x0 > 60 && x1 < 200, "{x0} {x1}");
        // Along the very edge, or wholly off: none, never half a name.
        for y in [-1600, -2500] {
            let line: &[(i32, i32)] = &[(-9000, y), (9000, y)];
            assert_eq!(named(&[(line, "Oak Ave", "minor")]).1, 0, "{y}");
        }
    }

    #[test]
    fn every_country_s_names_are_whole_or_in_latin_letters() {
        let show = |name: &str, latin: &str| {
            let t = made_up::named(
                "place",
                made_up::line(&[(0, 0), (9, 9)]),
                "city",
                name,
                latin,
            );
            let mut got = None;
            streets::read(
                &t,
                |_| true,
                |f| {
                    let mut out = [0; LONGEST];
                    got = shown(f, &mut out)
                        .map(|n| std::string::String::from_utf8(out[..n].to_vec()).unwrap());
                },
            )
            .unwrap();
            got
        };
        let s = |t: &str| Some(std::string::String::from(t));
        assert_eq!(show("Königstraße", ""), s("Konigstrase"));
        assert_eq!(show("Łódź", ""), s("Lodz"));
        assert_eq!(show("Đường Nguyễn Huệ", ""), s("Duong Nguyen Hue"));
        assert_eq!(show("東京", "Tōkyō"), s("Tokyo"));
        assert_eq!(show("東京", ""), None, "never half a name");
        assert_eq!(
            show("Невский проспект", "Nevskij prospekt"),
            s("Nevskij prospekt")
        );
    }

    #[test]
    fn damage_and_far_places_never_panic() {
        let t = made_up::named(
            "transportation_name",
            made_up::line(&[(i32::MIN / 4, 0), (4000, 9), (i32::MAX / 4, 8)]),
            "primary",
            "Far Rd",
            "",
        );
        let mut layers = vec![0u8; PLANE * LAYERS];
        for n in 0..t.len() {
            let mut d = t.clone();
            d[n] ^= 0x15;
            let mut names = Names::new(ROOM);
            for turn in 0..TURNS {
                for x in [-9000, -100, 400, 9000] {
                    let at = At { zoom: 16, x, y: x };
                    let _ = whole(&mut names, &d, at, turn, 50, &mut layers);
                }
            }
        }
    }
}
