//! Albums as a row of sleeves on a black glass floor (R813, the owner's
//! pick B): the one facing you open below with its songs, the rest turned
//! away on either side. A drag moves the row under the finger, a flick
//! carries it, a tap on a sleeve or the D-pad's left and right bring it.
//!
//! Iterate, don't imitate (rule 0): Cover Flow (iTunes 7, the iPod) had the
//! graphics chip draw every sleeve and its reflection again in perspective
//! each frame. Its sleeves past the middle all stand at one angle, so here
//! each of those is worked out once, for its cover and its side, into one
//! opaque picture with its reflection in it, and a moving frame only places
//! them; the one or two sleeves turning between the middle and a side are
//! the only ones worked out again, at the true angle of that frame. One
//! copy a sleeve on the 2D engine, no blending, no 3D scene.

use super::music_app::{Host, Library, Tab, Target, View, plural};
use super::{clock_of, join, num};
use crate::{Argb, Cmd, Ctx, FILES, Frame, KeyState, Pic, Rect, TEXT, W, kit};
use rp_app::kit::DIM;

/// The stage, and the facing album's songs under it (the moving list).
pub const STAGE: Rect = Rect::new(8, super::library::BAND_FOOT, W - 16, 240);
pub const SONGS_VIEW: Rect = Rect::new(
    0,
    STAGE.y + STAGE.h + 6,
    W,
    super::library::DOCK_OVER_TABS.y - 4 - (STAGE.y + STAGE.h + 6),
);
/// The black glass floor: one color, so a sleeve's picture is opaque, its
/// corners and its reflection already laid on it.
const FLOOR: Argb = 0xFF0A_0C10;
/// A facing sleeve's side, the width of one turned away, its far edge's
/// height, the floor's reflection, and the row the sleeves stand at.
const SIDE: u16 = 176;
const TURNED: u16 = 74;
const FAR: u32 = 195; // of 256: 0.76
const MIRROR: u16 = 44;
const TALL: u16 = SIDE + MIRROR;
const TOP: u16 = STAGE.y + 12;
/// The first turned sleeve's middle from the facing one's, the next ones'
/// steps, and how many stand each side (more lie under the last).
const ASIDE: i32 = 105;
const STEP: i32 = 40;
const EACH: i32 = 3;
/// One album of the row's place, and how far a finger drags one.
const ONE: i32 = 256;
const DRAG: i32 = 96;
/// A song's row.
const SLIM: u16 = 44;
/// The sleeves' pictures kept: three each side, one coming on each side,
/// and the ones turning.
pub const KEPT: usize = 11;

/// A sleeve worked out: whose, how turned (0 facing, 64 a side's), which
/// side, and the cover it was made from (none: its made colors).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Pose {
    al: u8,
    turn: u8,
    left: bool,
    from: Option<Pic>,
}

/// The row's place and motion.
pub struct Flow {
    /// The place, where it is going, both in 1/256 of an album.
    at: i32,
    to: i32,
    /// The finger: where it went down, the place then, its last place and
    /// time, and its speed (places a second).
    held: Option<(u16, i32, u16, u32, i32)>,
    moved: bool,
    /// Its album chosen: the playing song's as it opened, or turned to by
    /// hand.
    seen: bool,
    /// The last step's time (`None`: at rest).
    last: Option<u32>,
    kept: [Option<(Pose, Pic)>; KEPT],
}

impl Flow {
    pub const NEW: Self = Self {
        at: 0,
        to: 0,
        held: None,
        moved: false,
        seen: false,
        last: None,
        kept: [None; KEPT],
    };

    /// The album nearest the middle (its place in the order).
    pub fn facing(&self) -> usize {
        ((self.at + ONE / 2).max(0) / ONE) as usize
    }

    /// Whether a sleeve made from cover `c` is kept (tests).
    #[cfg(test)]
    pub fn shows(&self, c: Pic) -> bool {
        self.kept.iter().flatten().any(|(p, _)| p.from == Some(c))
    }

    /// Whether it moves by itself.
    pub fn moving(&self) -> bool {
        self.last.is_some()
    }

    fn go(&mut self, to: i32, n: u8, ms: u32) {
        self.to = to.clamp(0, (i32::from(n) - 1).max(0)) * ONE;
        if self.to != self.at && self.last.is_none() {
            self.last = Some(ms);
        }
    }

    /// `by` albums on from where it is going.
    pub fn turn(&mut self, by: i32, n: u8, ms: u32) -> bool {
        self.seen = true;
        let was = self.to;
        self.go(self.to / ONE + by, n, ms);
        was != self.to
    }

    /// Brought to `ms`: most of the way left each step (90 ms to a third
    /// of it), so it starts at once and lands softly at any frame rate.
    pub fn step(&mut self, ms: u32) -> bool {
        let Some(last) = self.last else { return false };
        let dt = ms.wrapping_sub(last).min(100) as i32;
        if dt == 0 {
            return true;
        }
        let d = self.to - self.at;
        // 1 - exp(-dt / 90), near enough: dt / (dt + 90) a step
        let by = d * dt / (dt + 90);
        if d.abs() <= 3 {
            self.at = self.to;
            self.last = None;
            return true;
        }
        self.at += if by == 0 { d.signum() } else { by };
        self.last = Some(ms);
        true
    }

    /// The finger down on the stage: it stops under it.
    pub fn down(&mut self, x: u16, ms: u32) {
        self.held = Some((x, self.at, x, ms, 0));
        self.moved = false;
        self.seen = true;
        self.last = None;
    }

    /// The finger at `x`: the row follows, slower past its ends.
    pub fn drag(&mut self, x: u16, n: u8, ms: u32) -> bool {
        let Some((x0, at0, lx, lms, v)) = self.held else {
            return false;
        };
        if !self.moved && x.abs_diff(x0) <= rp_app::scroll::DRAG_PX {
            return false;
        }
        self.moved = true;
        let end = (i32::from(n) - 1).max(0) * ONE;
        let want = at0 + (i32::from(x0) - i32::from(x)) * ONE / DRAG;
        self.at = match want {
            w if w < 0 => w / 3,
            w if w > end => end + (w - end) / 3,
            w => w,
        };
        let dt = ms.wrapping_sub(lms) as i32;
        let v = if dt > 0 {
            let now = (i32::from(lx) - i32::from(x)) * ONE / DRAG * 1000 / dt;
            (v + now) / 2
        } else {
            v
        };
        self.held = Some((x0, at0, x, if dt > 0 { ms } else { lms }, v));
        true
    }

    /// The finger up: the row carried on by its speed to a whole album.
    /// `true` for a tap (it never moved).
    pub fn up(&mut self, n: u8, ms: u32) -> bool {
        let Some((_, _, _, lms, v)) = self.held.take() else {
            return false;
        };
        if !self.moved {
            self.go((self.to + ONE / 2) / ONE, n, ms);
            return true;
        }
        // (a finger that rested before it left carries nothing)
        let v = if ms.wrapping_sub(lms) > 80 { 0 } else { v };
        let on = self.at + v / 5;
        self.go((on + ONE / 2).div_euclid(ONE), n, ms);
        self.last = Some(ms);
        false
    }

    /// Whether the finger has the row.
    pub const fn holds(&self) -> bool {
        self.held.is_some()
    }

    /// The album at place `k` of the order brought to face.
    pub fn show(&mut self, k: usize) {
        (self.at, self.to) = (k as i32 * ONE, k as i32 * ONE);
        self.seen = true;
        self.last = None;
    }
}

/// A sleeve `d` from the middle (1/256 of an album): its left edge, its
/// width and its turn (64: a side's).
fn stand(d: i32) -> (u16, u16, u8) {
    let a = d.abs();
    let turn = a.min(ONE) / 4;
    let w = i32::from(SIDE) - i32::from(SIDE - TURNED) * turn / 64;
    let w = w & !1;
    let off = if a <= ONE {
        ASIDE * a / ONE
    } else {
        ASIDE + STEP * (a.min(EACH * ONE) - ONE) / ONE
    };
    let mid = i32::from(W / 2) + off * d.signum();
    ((mid - w / 2) as u16, w as u16, turn as u8)
}

/// Two RGB565 pixels mixed, `k` of 32 of the second.
#[inline]
fn mix(a: u32, b: u32, k: u32) -> u32 {
    pack((wide(a) * (32 - k) + wide(b) * k) >> 5 & WIDE)
}

/// A pixel with five clear bits over each channel (green in the upper
/// half), so one multiply scales all three.
const WIDE: u32 = 0x07E0_F81F;
#[inline]
const fn wide(c: u32) -> u32 {
    (c | c << 16) & WIDE
}
#[inline]
const fn pack(c: u32) -> u32 {
    (c | c >> 16) & 0xFFFF
}

const fn to16(c: Argb) -> u32 {
    (c >> 8 & 0xF800) | (c >> 5 & 0x07E0) | (c >> 3 & 0x1F)
}

/// A sleeve worked out into `out`, `w` wide and [`TALL`] (two pixels a
/// word): the cover `read` gives (texel column and row of `n` a side)
/// turned by `turn` of 64 about its upright middle, its near edge away from
/// the row's middle, darker as it turns, its reflection fading into the
/// floor under it.
///
/// Rule 0: the textbook reads four texels and mixes three times for every
/// pixel, then shades it; that was 15 ms a sleeve on the X51v (today-0142),
/// two of them every frame of a turning row, 10 frames a second. A column's
/// shade, its angle and its place between two texel columns are the same
/// all the way down, so here each texel row is mixed across once and kept
/// for the next, glass, shade and floor are one multiply, all three
/// channels go in one word, and the reflection is the column above it.
fn paint(out: &mut [u32], w: u16, turn: u8, left: bool, n: u32, read: impl Fn(u32, u32) -> u32) {
    let floor = to16(FLOOR);
    let deep = wide(floor);
    let (w, t) = (u32::from(w), u32::from(turn));
    let (side, tall) = (u32::from(SIDE), usize::from(TALL));
    let words = (w / 2) as usize;
    // the far edge's height, of 256
    let far = 256 - (256 - FAR) * t / 64;
    // a pair's columns, the first in each word's lower half
    let mut pair = [floor | floor << 16; TALL as usize];
    for x in 0..w {
        // how far along from the near edge, of 256
        let along = if left { x } else { w - 1 - x } * 256 / w;
        // (u in perspective: texels crowd toward the far edge)
        let s = 256 - along * (256 - far) / 256;
        let u = along * far / s;
        let u = if left { u } else { 255 - u };
        let u = u * (n - 1) * 32 / 255;
        let (u0, fu) = (u >> 5, u & 31);
        let u1 = (u0 + 1).min(n - 1);
        // rows: its top and foot about its middle
        let high = side * s / 256;
        let top = ((side - high) / 2) as usize;
        let foot = top + high as usize;
        let step = ((n - 1) << 16) / high.max(1);
        // shade: 32 full, less as it turns and toward the far edge
        let dark = (7 * t + 10 * t * along / 256) / 64;
        // glass over it, lit above a slant, as the deck's sleeve: a share
        // of the picture's light and what is added to it, for each
        let own = (29 * (32 - dark) + 16) / 32;
        let lit = (own, wide(0xFFFF) * (32 - dark - own) + deep * dark);
        let plain = (32 - dark, deep * dark);
        let slant = n.saturating_sub(u0);
        let half = 16 * (x & 1);
        let keep = !(0xFFFF << half);
        let across = |v: u32| {
            let (a, b) = (read(u0, v), read(u1, v));
            (wide(a) * (32 - fu) + wide(b) * fu) >> 5 & WIDE
        };
        for c in &mut pair[..top] {
            *c = *c & keep | floor << half;
        }
        let (mut v, mut at) = (0u32, 0);
        let (mut a, mut b) = (across(0), across(1.min(n - 1)));
        for c in &mut pair[top..foot] {
            let (v0, fv) = (v >> 16, v >> 11 & 31);
            if v0 != at {
                a = if v0 == at + 1 { b } else { across(v0) };
                b = across((v0 + 1).min(n - 1));
                at = v0;
            }
            let p = (a * (32 - fv) + b * fv) >> 5 & WIDE;
            let (k, add) = if v0 * 5 / 4 < slant { lit } else { plain };
            *c = *c & keep | pack((p * k + add) >> 5 & WIDE) << half;
            v = (v + step).min((n - 1) << 16);
        }
        // the floor's reflection: the column above, its foot first; under
        // the foot 45%, gone by the floor's end
        for y in foot..tall {
            let d = y - foot;
            let k = 14u32.saturating_sub(d as u32 * 15 / u32::from(MIRROR));
            let c = if k == 0 {
                floor
            } else {
                mix(floor, pair[foot - 1 - d] >> half & 0xFFFF, k)
            };
            pair[y] = pair[y] & keep | c << half;
        }
        // glass's rim along its top edge
        let c = mix(pair[top] >> half & 0xFFFF, 0xFFFF, 13);
        pair[top] = pair[top] & keep | c << half;
        if half != 0 {
            let at = (x / 2) as usize;
            for (o, c) in out[at..].iter_mut().step_by(words).zip(&pair) {
                *o = *c;
            }
        }
    }
}

impl<H: Host> View<'_, H> {
    /// The album facing (its number), if the library has any.
    pub fn facing(&self) -> Option<u8> {
        let n = usize::from(self.m.lib.na);
        let k = self.m.flow.facing().min(n.checked_sub(1)?);
        Some(self.m.lib.album_order[k])
    }

    /// Whether the row of sleeves is up.
    pub fn flowing(&self) -> bool {
        self.m.app() == Some(Tab::Albums) && self.m.detail.is_none() && self.m.lib.na > 0
    }

    /// The stage: the sleeves, the facing one's names under it.
    pub fn stage(&mut self, f: &mut Frame, cx: &Ctx) {
        let r = STAGE;
        kit::panel(f, cx, r);
        f.push(Cmd::Fill {
            r: Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4),
            color: kit::keep(FLOOR),
        });
        f.push(Cmd::Tint {
            r: Rect::new(r.x + 2, r.y + 2, r.w - 4, 8),
            color: kit::keep(0x14FF_FFFF),
        });
        // it opens on the playing song's album, once both are known (the
        // library and the player answer after the tab shows), unless it
        // was turned by hand first
        if !self.m.flow.seen {
            let lib = &self.m.lib;
            let now = self.m.playing.filter(|p| p.n < lib.n);
            let al = now.map(|p| lib.songs[usize::from(p.n)].album);
            let order = &lib.album_order[..usize::from(lib.na)];
            if let Some(k) = al.and_then(|al| order.iter().position(|&x| x == al)) {
                self.m.flow.show(k);
            }
        }
        let Some(al) = self.facing() else { return };
        let n = i32::from(self.m.lib.na);
        let mid = self.m.flow.facing() as i32;
        // the covers read from the facing one outward
        for far in 0..=EACH + 1 {
            for k in [mid + far, mid - far] {
                if (0..n).contains(&k) && (far > 0 || k == mid) {
                    let of = self.m.lib.album_order[k as usize];
                    self.sleeve_seen(of);
                }
            }
        }
        // those far out first, the facing one last
        let (mut drawn, mut nd) = ([u8::MAX; 12], 0);
        let mut used = [false; KEPT];
        for far in (0..=EACH + 1).rev() {
            for k in [mid - far, mid + far] {
                if !(0..n).contains(&k) || (far == 0 && nd > 0 && drawn[nd - 1] == al) {
                    continue;
                }
                let of = self.m.lib.album_order[k as usize];
                if nd < drawn.len() {
                    drawn[nd] = of;
                    nd += 1;
                }
                self.one(f, cx, of, k * ONE - self.m.flow.at, &mut used);
            }
        }
        // the pictures of those gone by given back
        for (k, used) in used.iter().enumerate() {
            if !used
                && let Some((_, pic)) = self.m.flow.kept[k].take()
                && let Some(pics) = cx.pics
            {
                pics.free(pic);
            }
        }
        self.sleeves_end(cx, &drawn[..nd]);
        let h = H::of(Target::Album(al));
        let (x, w, _) = stand(0);
        self.s.dots.add(Rect::new(x, TOP, w, SIDE), h);
        let a = self.m.lib.albums[usize::from(al)];
        let ink = kit::keep(TEXT);
        let (mut b, mut d) = ([0u8; 72], [0u8; 4]);
        let words = [
            self.by(al),
            b", ",
            num(usize::from(a.songs), &mut d),
            plural(a.songs, b" song", b" songs"),
        ];
        let k = join(&mut b, &words);
        let most = r.w - 40;
        for (font, word, y, ink) in [
            (cx.fonts.ui, a.name.get(), 210, ink),
            (cx.fonts.label, &b[..k], 232, kit::keep(DIM)),
        ] {
            let w = font.width(word).min(most);
            kit::fitted(f, W / 2 - w / 2, TOP + y, font, ink, word, most);
        }
    }

    /// One sleeve, `d` from the middle: its picture found, or worked out.
    fn one(&mut self, f: &mut Frame, cx: &Ctx, al: u8, d: i32, used: &mut [bool; KEPT]) {
        let (x, w, turn) = stand(d);
        let from = self.sleeve_pic(al);
        let pose = Pose {
            al,
            turn,
            left: d < 0,
            from,
        };
        let same =
            |p: &Pose| *p == pose || (turn == 0 && p.turn == 0 && p.al == al && p.from == from);
        let made = self.made(al);
        let kept = &mut self.m.flow.kept;
        let found = kept.iter().position(|k| k.is_some_and(|(p, _)| same(&p)));
        let k = match (found, cx.pics) {
            (Some(k), _) => Some(k),
            (None, Some(pics)) => {
                // this album's own last picture makes way first
                let slot = (0..KEPT)
                    .find(|&k| !used[k] && kept[k].is_some_and(|(p, _)| p.al == al))
                    .or_else(|| kept.iter().position(Option::is_none))
                    .or_else(|| (0..KEPT).find(|&k| !used[k]));
                slot.and_then(|k| {
                    if let Some((_, old)) = kept[k].take() {
                        pics.free(old);
                    }
                    let pic = pics.alloc(w / 2, TALL)?;
                    let from = from.and_then(|c| {
                        pics.read(c, |px: &[u32]| {
                            let n = u32::from(c.h);
                            let half = (n / 2) as usize;
                            let read = |u: u32, v: u32| {
                                px[v as usize * half + (u / 2) as usize] >> (16 * (u & 1)) & 0xFFFF
                            };
                            pics.write(pic, |out| paint(out, w, turn, d < 0, n, read));
                        })
                    });
                    if from.is_none() {
                        let (a, b) = (to16(made.0), to16(made.1));
                        // (its colors across, glass's sheen on its top half)
                        let read = |u: u32, v: u32| {
                            let c = mix(a, b, u / 4);
                            if v < 64 { mix(c, 0xFFFF, 3) } else { c }
                        };
                        pics.write(pic, |out| paint(out, w, turn, d < 0, 128, read));
                    }
                    kept[k] = Some((pose, pic));
                    Some(k)
                })
            }
            _ => None,
        };
        let Some((_, pic)) = k.and_then(|k| {
            used[k] = true;
            self.m.flow.kept[k]
        }) else {
            return;
        };
        let y = TOP as i16;
        f.push(Cmd::Pic16 { x, y, pic });
        if from.is_none() && turn < 12 {
            let name = self.m.lib.albums[usize::from(al)].name;
            let c = Library::letter(name.get());
            let r = Rect::new(x, TOP, w, SIDE);
            let font = cx.fonts.title;
            kit::centred(
                f,
                r,
                TOP + SIDE / 2 + 14,
                font,
                kit::keep(0xE6FF_FFFF),
                &[c],
            );
        }
    }

    /// The facing album's songs by track, the moving list under the stage.
    pub fn flow_songs(&mut self, f: &mut Frame, cx: &Ctx) -> u16 {
        let Some(al) = self.facing() else { return 0 };
        let mut songs = [0u8; FILES];
        let n = self.m.lib.album_songs(al, &mut songs);
        let g = Rect::new(8, 0, W - 16, n as u16 * SLIM + 6);
        self.s.panel(f, cx, g);
        for (j, &s) in songs[..n].iter().enumerate() {
            let row = Rect::new(g.x, 3 + j as u16 * SLIM, g.w, SLIM);
            if !self.near(row) {
                continue;
            }
            let h = H::of(Target::Song(s));
            self.s.spot_at(row, h);
            let Some(r) = self.s.screen(row) else {
                continue;
            };
            let st = match self.s.state(h) {
                KeyState::Rest if self.m.playing.is_some_and(|p| p.n == s) => KeyState::On,
                st => st,
            };
            if st != KeyState::Rest {
                kit::key(f, cx, r, st);
            }
            if r.h != row.h {
                continue;
            }
            let x = &self.m.lib.songs[usize::from(s)];
            let (mut a, mut b) = ([0u8; 4], [0u8; 12]);
            let y = r.y + 28;
            if x.track > 0 {
                let t = num(usize::from(x.track), &mut a);
                kit::text(f, r.x + 16, y, cx.fonts.label, DIM, t);
            }
            let tn = match x.secs {
                0 => 0,
                secs => clock_of(u32::from(secs), &mut b),
            };
            let title = match x.title.get() {
                b"" => self.files[0].name(usize::from(s)),
                t => t,
            };
            kit::fitted(f, r.x + 46, y, cx.fonts.ui, TEXT, title, r.w - 120);
            kit::right(f, r.right() - 14, y, cx.fonts.label, DIM, &b[..tn]);
        }
        g.bottom()
    }

    /// A tap on the stage at `x`: the facing sleeve opens its page, another
    /// comes to face. The album's page to open, if any.
    pub fn stage_tap(&mut self, x: u16, y: u16, ms: u32) -> Option<u8> {
        if !(TOP..TOP + SIDE).contains(&y) {
            return None;
        }
        let mid = self.m.flow.facing() as i32;
        let n = self.m.lib.na;
        for far in 0..=EACH {
            for k in [mid - far, mid + far] {
                let (sx, w, _) = stand((k - mid) * ONE);
                if (0..i32::from(n)).contains(&k) && (sx..sx + w).contains(&x) {
                    if far == 0 {
                        return self.facing();
                    }
                    self.m.flow.go(k, n, ms);
                    return None;
                }
            }
        }
        None
    }
}

impl super::media::Media {
    /// The flow's pictures given back (its page left).
    pub fn flow_end(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        for k in &mut self.m.flow.kept {
            if let Some((_, pic)) = k.take() {
                pics.free(pic);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;

    /// Facing, a cover is itself, its foot mirrored under it and gone by
    /// the floor's end; turned, its near edge stands whole and its far edge
    /// shorter, the floor's color round it.
    #[test]
    fn a_sleeve_faces_whole_and_turns_in_perspective() {
        let white = |_: u32, _: u32| 0xFFFF;
        let px = |out: &[u32], w: u16, x: u16, y: u16| {
            let i = usize::from(y) * usize::from(w / 2) + usize::from(x / 2);
            out[i] >> (16 * (x & 1)) & 0xFFFF
        };
        let floor = to16(FLOOR);
        let mut out = std::vec![0u32; usize::from(SIDE / 2) * usize::from(TALL)];
        paint(&mut out, SIDE, 0, true, 128, white);
        for x in [0, 87, SIDE - 1] {
            for y in [0, 90, SIDE - 1] {
                assert_eq!(px(&out, SIDE, x, y), 0xFFFF, "{x} {y}");
            }
            assert!(px(&out, SIDE, x, SIDE + 1) < 0x9000);
            assert_eq!(px(&out, SIDE, x, TALL - 1), floor);
        }
        for left in [true, false] {
            let mut out = std::vec![0u32; usize::from(TURNED / 2) * usize::from(TALL)];
            paint(&mut out, TURNED, 64, left, 128, white);
            let (near, far) = if left {
                (0, TURNED - 1)
            } else {
                (TURNED - 1, 0)
            };
            assert_ne!(px(&out, TURNED, near, 0), floor, "{left}");
            assert_eq!(px(&out, TURNED, far, 16), floor, "{left}");
            assert_ne!(px(&out, TURNED, far, 24), floor, "{left}");
            let (a, b) = (px(&out, TURNED, near, 90), px(&out, TURNED, far, 90));
            assert!(a & 31 > b & 31, "darker away: {a:04x} {b:04x}");
        }
    }

    /// The textbook's sleeve, as [`paint`] was until 2026-12-16.
    fn textbook(
        out: &mut [u32],
        w: u16,
        turn: u8,
        left: bool,
        n: u32,
        read: impl Fn(u32, u32) -> u32,
    ) {
        let floor = to16(FLOOR);
        let (w, t) = (u32::from(w), u32::from(turn));
        let (side, tall) = (u32::from(SIDE), u32::from(TALL));
        let words = (w / 2) as usize;
        // the far edge's height, of 256
        let far = 256 - (256 - FAR) * t / 64;
        for x in 0..w {
            // how far along from the near edge, of 256
            let along = if left { x } else { w - 1 - x } * 256 / w;
            // (u in perspective: texels crowd toward the far edge)
            let s = 256 - along * (256 - far) / 256;
            let u = along * far / s;
            let u = if left { u } else { 255 - u };
            let u = u * (n - 1) * 32 / 255;
            let (u0, fu) = (u >> 5, u & 31);
            let u1 = (u0 + 1).min(n - 1);
            // rows: its top and foot about its middle
            let high = side * s / 256;
            let top = (side - high) / 2;
            let foot = top + high;
            let step = ((n - 1) << 16) / high.max(1);
            // shade: 32 full, less as it turns and toward the far edge
            let dark = (7 * t + 10 * t * along / 256) / 64;
            let half = 16 * (x & 1);
            let mut at = (x / 2) as usize;
            let mut v = 0u32;
            for y in 0..tall {
                let c = if y < top {
                    floor
                } else {
                    let mirrored = y >= foot;
                    let (v0, fv) = (v >> 16, v >> 11 & 31);
                    let v1 = (v0 + 1).min(n - 1);
                    let a = mix(read(u0, v0), read(u1, v0), fu);
                    let b = mix(read(u0, v1), read(u1, v1), fu);
                    // glass over it: lit above a slant, as the deck's sleeve
                    let lit = 3 * u32::from((u0 + v0 * 5 / 4) < n);
                    let c = mix(mix(a, b, fv), 0xFFFF, lit);
                    let c = mix(c, floor, dark);
                    if mirrored {
                        let d = y - foot;
                        v = v.saturating_sub(step);
                        // under its foot 45%, gone by the floor's end
                        let a = 14u32.saturating_sub(d * 15 / u32::from(MIRROR));
                        mix(floor, c, a)
                    } else {
                        v = (v + step).min((n - 1) << 16);
                        // glass's rim along its top edge
                        if y == top { mix(c, 0xFFFF, 13) } else { c }
                    }
                };
                out[at] = out[at] & !(0xFFFF << half) | c << half;
                at += words;
            }
        }
    }

    /// [`paint`]'s pixels are the textbook's, each channel within rounding.
    #[test]
    fn a_sleeve_painted_the_fast_way_is_the_textbook_s() {
        for n in [64u32, 128, 176] {
            let cover = |u: u32, v: u32| {
                let (r, g, b) = (u * 31 / n, v * 63 / n, (u ^ v) & 31);
                // (a hard edge too)
                if (u / 16 + v / 16).is_multiple_of(5) {
                    0xFFFF
                } else {
                    r << 11 | g << 5 | b
                }
            };
            for turn in [0u8, 1, 17, 40, 63, 64] {
                let w = (u32::from(SIDE) - u32::from(SIDE - TURNED) * u32::from(turn) / 64) & !1;
                for left in [true, false] {
                    let size = w as usize / 2 * usize::from(TALL);
                    let (mut a, mut b) = (std::vec![0u32; size], std::vec![0u32; size]);
                    paint(&mut a, w as u16, turn, left, n, cover);
                    textbook(&mut b, w as u16, turn, left, n, cover);
                    let mut sum = 0u64;
                    for (k, (&a, &b)) in a.iter().zip(&b).enumerate() {
                        for half in [0, 16] {
                            let (p, q) = (a >> half & 0xFFFF, b >> half & 0xFFFF);
                            for (at, bits) in [(11, 31u32), (5, 63), (0, 31)] {
                                let d = (p >> at & bits).abs_diff(q >> at & bits);
                                let most = if bits == 63 { 5 } else { 3 };
                                // (in the reflection a hard edge may lie a
                                // row off: its sum is looked at)
                                let above = k / (w as usize / 2) < 155;
                                assert!(
                                    !above || d <= most,
                                    "{n} {turn} {left} {k}: {p:04x} {q:04x}"
                                );
                                sum += u64::from(d);
                            }
                        }
                    }
                    assert!(sum < size as u64 * 4, "{n} {turn} {left}: {sum} of {size}");
                }
            }
        }
    }

    /// A cover's own columns stay in order, whichever side it stands.
    #[test]
    fn a_turned_sleeve_is_never_mirrored() {
        for left in [true, false] {
            let mut out = std::vec![0u32; usize::from(TURNED / 2) * usize::from(TALL)];
            paint(&mut out, TURNED, 64, left, 128, |u, _| u / 4);
            let row = 90 * usize::from(TURNED / 2);
            let at = |x: usize| out[row + x / 2] >> (16 * (x & 1)) & 31;
            assert!(at(4) + 6 < at(68), "{left}: {} {}", at(4), at(68));
        }
    }

    /// The places run without a jump from the middle to the last, where
    /// the rest lie under it.
    #[test]
    fn the_row_s_places_have_no_jump() {
        let mut last = stand(-5 * ONE);
        for d in -5 * ONE..=5 * ONE {
            let s = stand(d);
            assert!(s.0.abs_diff(last.0) <= 3, "{d}: {last:?} {s:?}");
            assert!(s.1.abs_diff(last.1) <= 2, "{d}");
            assert!(s.0 >= STAGE.x + 2 && s.0 + s.1 <= STAGE.right() - 2, "{d}");
            last = s;
        }
        assert_eq!(stand(0), (152, 176, 0));
        assert_eq!(stand(-3 * ONE).0, stand(-4 * ONE).0);
    }

    /// A flick carries on to a whole album, the ends hold, and it lands
    /// the same at 60 frames a second and at 20.
    #[test]
    fn a_flick_lands_on_an_album() {
        for dt in [16, 50] {
            let mut f = Flow::NEW;
            f.down(400, 0);
            for k in 1..=5u16 {
                assert!(f.drag(400 - k * 30, 40, u32::from(k) * 16));
            }
            assert!(!f.up(40, 90));
            let mut ms = 90;
            while f.moving() {
                ms += dt;
                f.step(ms);
                assert!(ms < 2_000);
            }
            assert_eq!(f.at % ONE, 0);
            assert!((3..=8).contains(&f.facing()), "{}", f.facing());
            // past the first: back to it
            f.down(100, ms);
            f.drag(479, 40, ms + 200);
            f.drag(479, 40, ms + 400);
            f.up(40, ms + 600);
            while f.moving() {
                ms += dt;
                f.step(ms + 600);
            }
            assert!(f.at >= 0);
        }
        let mut f = Flow::NEW;
        assert!(!f.turn(-1, 4, 0) && f.turn(1, 4, 0) && f.turn(1, 4, 0));
        assert_eq!(f.to, 2 * ONE);
    }
}
