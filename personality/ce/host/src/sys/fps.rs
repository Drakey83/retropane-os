//! The frame counter over an old game's 3D (R1443): a small tag of black
//! glass at the top right of the picture as the game is held, or its top left,
//! or not there: the Games page's menu says.
//!
//! Iterate: the counters of a PC's overlays are a program beside the game.
//! This is a dozen corners in the game's own frame, its tag and its ten
//! digits put in the chip's memory once. A 2D game has no such frame: the
//! same tag goes on the glass after the program's own pixels, worked out
//! from those each time, so it never lies on itself ([`Flat`]).

use rp_ce_gles::{Gl, over::Piece};

use super::Cx;
use super::desk::{Screen, desk};
use super::gles::Through;
use super::letters::ascent;
use crate::windows::Rect;

/// The tag, across and down, and how round its corners are.
const TAG: [i32; 2] = [92, 36];
const ROUND: i32 = 12;
/// How far from the picture's corner.
const IN: i32 = 12;
/// A digit's room on the sheet and on the tag; where the tag's two begin,
/// and where its "FPS" does.
const DIGIT: i32 = 16;
const DIGITS_AT: i32 = 11;
const WORD_AT: i32 = 48;
/// The letters' sizes, and what they stand on.
const SIZES: [i32; 2] = [28, 17];
const FOOT: i32 = 27;
/// The word's gray; the digits are white.
const GRAY: u32 = 0x00CD_D6E2;
/// The sheet.
const SHEET: (u32, u32) = (256, 64);
/// How long the frames are counted for each number shown, ms.
const EACH: u32 = 500;

/// The count.
#[derive(Default)]
pub struct Counter {
    ready: Option<bool>,
    from: u32,
    frames: u32,
    /// What it shows; nothing in the first half second.
    fps: Option<u32>,
}

impl Counter {
    /// A frame about to be given, at `now` ms: counted, and the tag put over
    /// it.
    pub fn frame(&mut self, now: u32, gl: &mut Gl, cx: &Cx<'_>) {
        let ready = *self.ready.get_or_insert_with(|| {
            self.from = now;
            let art = sheet(cx);
            let at = |x: u32, y: u32| art[(y * SHEET.0 + x) as usize];
            gl.sheet(SHEET, &mut Through(cx), &at)
        });
        self.count(now, cx);
        if let (true, Some(fps)) = (ready, self.fps) {
            let (pieces, n) = pieces(fps, gl.held().size()[0], cx.m.fps_left());
            gl.over(&pieces[..n]);
        }
    }

    fn count(&mut self, now: u32, cx: &Cx<'_>) {
        let gone = now.wrapping_sub(self.from);
        if gone >= EACH {
            let fps = (self.frames * 1_000 + gone / 2) / gone;
            self.fps = Some(fps);
            cx.m.counted(fps);
            (self.from, self.frames) = (now, 0);
        }
        self.frames += 1;
    }
}

/// The glass, in its own pixels.
const GLASS: [i32; 2] = [480, 640];

/// The counter over a 2D game's pictures.
pub struct Flat {
    count: Counter,
    art: alloc::vec::Vec<u32>,
    /// The number on the glass.
    up: Option<u32>,
}

/// `part` of the program's screen `s` has gone to the glass: counted, if it
/// is a picture and no more than a corner of one, and the tag over it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn flat(cx: &Cx<'_>, s: Screen, part: Rect) {
    let (known, three, own) = desk(cx, |d| {
        let known = core::mem::replace(&mut d.counts, true);
        (known, d.drawing.is_some(), d.counter.take())
    });
    let own = match own {
        None if !known && cx.m.shows_fps() => Some(alloc::boxed::Box::new(Flat {
            count: Counter {
                from: cx.m.system(super::Sys::Clock, [0; 4]),
                ..Counter::default()
            },
            art: sheet(cx),
            up: None,
        })),
        own => own,
    };
    // (none wanted; or another thread's at it: the next frame has it)
    let Some(mut f) = own else { return };
    if !three && s.w > 0 {
        // (a game that draws in pieces shows most of its screen in one)
        if (part.r - part.l) * (part.b - part.t) >= s.w * s.h / 4 {
            f.count.count(cx.m.system(super::Sys::Clock, [0; 4]), cx);
        }
        f.put(cx, s, part);
    }
    desk(cx, |d| d.counter = Some(f));
}

impl Flat {
    fn put(&mut self, cx: &Cx<'_>, s: Screen, part: Rect) {
        let Some(fps) = self.count.fps else { return };
        let times = GLASS[0] / s.w;
        if times < 1 {
            return;
        }
        let way = held(cx.m.way());
        let left = cx.m.fps_left();
        let (from, size) = place(way, left);
        let to = [from[0] + size[0], from[1] + size[1]];
        let over = part.l * times < to[0]
            && part.r * times > from[0]
            && part.t * times < to[1]
            && part.b * times > from[1];
        if self.up == Some(fps) && !over {
            return;
        }
        self.up = Some(fps);
        let fps = fps.min(99) as i32;
        let mut under = alloc::vec![0u8; 2 * (size[0] / times) as usize];
        let mut row = alloc::vec![0u16; size[0] as usize];
        for y in from[1]..to[1] {
            if y % times == 0 || y == from[1] {
                let at = 2 * (y / times * s.w + from[0] / times);
                cx.m.read(s.at + at.cast_unsigned(), &mut under);
            }
            for (x, o) in (from[0]..).zip(row.iter_mut()) {
                let p = 2 * ((x - from[0]) / times) as usize;
                let was = u16::from_le_bytes([under[p], under[p + 1]]);
                let [tx, ty] = as_held(way, x, y);
                *o = pixel(&self.art, was, fps, tx - along(across(way), left), ty - IN);
            }
            cx.m.tag(from[0], y, &row);
        }
    }
}

/// The way a picture is held; one that only seems held so is numbered four
/// past it.
const fn held(way: u32) -> u32 {
    if way > 4 { way - 4 } else { way }
}

/// The tag's pixel `x`, `y` over `was`.
fn pixel(art: &[u32], was: u16, fps: i32, x: i32, y: i32) -> u16 {
    let art = |x: i32| {
        let i = usize::try_from(y * SHEET.0 as i32 + x).unwrap_or(usize::MAX);
        art.get(i).copied().unwrap_or(0)
    };
    let k = (x - DIGITS_AT).div_euclid(DIGIT);
    let digit = match k {
        0 if fps >= 10 => fps / 10,
        1 => fps % 10,
        _ => return blend(was, art(x)),
    };
    let d = art(TAG[0] + digit * DIGIT + (x - DIGITS_AT) % DIGIT);
    blend(blend(was, art(x)), d)
}

/// The tag for a video: the glass's own pixels, worked out on the PC from the
/// number a recording has.
#[cfg(any(test, not(target_os = "none")))]
pub struct Art(alloc::vec::Vec<u32>);

#[cfg(any(test, not(target_os = "none")))]
impl Art {
    pub(super) fn new(cx: &Cx<'_>) -> Self {
        Self(sheet(cx))
    }

    /// The tag with `fps`, at the left or not, over the glass's picture `rgb`
    /// held `way`.
    pub fn over(&self, rgb: &mut [u8], fps: u32, left: bool, way: u32) {
        let way = held(way);
        let (from, size) = place(way, left);
        for y in from[1]..from[1] + size[1] {
            for x in from[0]..from[0] + size[0] {
                let at = 3 * (y * GLASS[0] + x) as usize;
                let Some(p) = rgb.get_mut(at..at + 3) else {
                    return;
                };
                let was =
                    u16::from(p[0] >> 3) << 11 | u16::from(p[1] >> 2) << 5 | u16::from(p[2] >> 3);
                let [tx, ty] = as_held(way, x, y);
                let tx = tx - along(across(way), left);
                let c = pixel(&self.0, was, fps.min(99) as i32, tx, ty - IN);
                if c != was {
                    let [r, g, b] = [c >> 11, c >> 5 & 63, c & 31];
                    p.copy_from_slice(&[
                        (r << 3 | r >> 2) as u8,
                        (g << 2 | g >> 4) as u8,
                        (b << 3 | b >> 2) as u8,
                    ]);
                }
            }
        }
    }
}

/// How wide the picture is, held that way (`rp_hal_user::PICTURE_HELD`).
const fn across(way: u32) -> i32 {
    GLASS[if matches!(way, 0 | 1 | 3) { 0 } else { 1 }]
}

/// Where the tag begins on a picture `across` wide.
const fn along(across: i32, left: bool) -> i32 {
    if left { IN } else { across - IN - TAG[0] }
}

/// Where the glass's pixel is in the picture as it is held.
const fn as_held(way: u32, x: i32, y: i32) -> [i32; 2] {
    match way {
        0 | 1 => [x, y],
        2 => [y, GLASS[0] - 1 - x],
        3 => [GLASS[0] - 1 - x, GLASS[1] - 1 - y],
        _ => [GLASS[1] - 1 - y, x],
    }
}

/// The tag on the glass: its first pixel, and how wide and high it is there.
const fn place(way: u32, left: bool) -> ([i32; 2], [i32; 2]) {
    let [w, h] = TAG;
    let x = along(across(way), left);
    match way {
        0 | 1 => ([x, IN], [w, h]),
        2 => ([GLASS[0] - IN - h, x], [h, w]),
        3 => ([GLASS[0] - x - w, GLASS[1] - IN - h], [w, h]),
        _ => ([IN, GLASS[1] - x - w], [h, w]),
    }
}

/// `0xAARRGGBB` over a pixel of the glass.
fn blend(was: u16, c: u32) -> u16 {
    let a = c >> 24;
    if a == 0 {
        return was;
    }
    let was = u32::from(was);
    let part = |now: u32, most: u32, s: u32| {
        let under = (was >> s & most) * 255 / most;
        ((now & 255) * a + under * (255 - a)) / 255 * most / 255
    };
    (part(c >> 16, 31, 11) << 11 | part(c >> 8, 63, 5) << 5 | part(c, 31, 0)) as u16
}

/// The tag and its digits for `fps` on a picture `across` pixels wide.
fn pieces(fps: u32, across: i32, left: bool) -> ([Piece; 3], usize) {
    let fps = fps.min(99) as i32;
    let at = [along(across, left), IN];
    let digit = |d: i32, place: i32| Piece {
        at: [at[0] + DIGITS_AT + place * DIGIT, at[1]],
        size: [DIGIT, TAG[1]],
        from: [TAG[0] + d * DIGIT, 0],
    };
    let tag = Piece {
        at,
        size: TAG,
        from: [0, 0],
    };
    let n = if fps < 10 { 2 } else { 3 };
    ([tag, digit(fps % 10, 1), digit(fps / 10, 0)], n)
}

/// How much of pixel `x`, `y` a round-cornered box as large as the tag, less
/// `by` sixteenths of a pixel at each side, covers: 0 to 64.
fn inside(x: i32, y: i32, by: i32) -> i32 {
    let mut n = 0;
    for k in 0..64 {
        let p = [16 * x + 2 * (k % 8) + 1, 16 * y + 2 * (k / 8) + 1];
        let past = [0, 1].map(|i| {
            let half = 8 * TAG[i];
            ((p[i] - half).abs() - (half - 16 * ROUND)).max(0)
        });
        let r = 16 * ROUND - by;
        n += i32::from(past[0] * past[0] + past[1] * past[1] <= r * r);
    }
    n
}

/// `0xAARRGGBB`, `light` of 255 of white over it.
fn lit(under: u32, light: u32) -> u32 {
    let a = under >> 24;
    let out = light * 255 + a * (255 - light);
    if out == 0 {
        return 0;
    }
    let part = |s: u32| (light * 255 * 255 + (under >> s & 255) * a * (255 - light)) / out;
    (out / 255) << 24 | part(16) << 16 | part(8) << 8 | part(0)
}

/// The tag, empty but for its word, and the digits beside it.
fn sheet(cx: &Cx<'_>) -> alloc::vec::Vec<u32> {
    let mut art = alloc::vec![0; (SHEET.0 * SHEET.1) as usize];
    for y in 0..TAG[1] {
        for x in 0..TAG[0] {
            let (all, less) = (inside(x, y, 0), inside(x, y, 16));
            // (its upper half shines, most at the top)
            let half = TAG[1] / 2;
            let shine = if y < half { 80 - 52 * y / half } else { 0 };
            let glass = lit(0x9908_0A0E, shine.unsigned_abs());
            let c = lit(glass, ((all - less) * 110 / 64).unsigned_abs());
            // (sixteen steps of each: the rest spread over four pixels)
            let near = [2, 10, 14, 6][(y % 2 * 2 + x % 2) as usize];
            let step = |s: u32| ((c >> s & 255) + near).min(255) << s;
            let a = (c >> 24) * all.unsigned_abs() / 64;
            let c = (a + near * u32::from(a > 0)).min(255) << 24 | step(16) | step(8) | step(0);
            art[(y * SHEET.0 as i32 + x) as usize] = if a > 0 { c } else { 0 };
        }
    }
    let mut put = |c: u8, size: i32, at: i32, colour: u32, over: bool| {
        let l = desk(cx, |d| d.letters.get(u16::from(c), size, false));
        let top = FOOT - ascent(size) + l.top;
        for (k, &cover) in l.cover.iter().enumerate() {
            let (x, y) = (at + l.left + k as i32 % l.w, top + k as i32 / l.w);
            let i = usize::try_from(y * SHEET.0 as i32 + x).unwrap_or(usize::MAX);
            let Some(to) = art.get_mut(i).filter(|_| cover > 0) else {
                continue;
            };
            let cover = u32::from(cover);
            *to = if over {
                let part = |s: u32| {
                    (((colour >> s & 255) * cover + (*to >> s & 255) * (255 - cover)) / 255) << s
                };
                let a = (*to >> 24) + (255 - (*to >> 24)) * cover / 255;
                a << 24 | part(16) | part(8) | part(0)
            } else {
                cover << 24 | colour
            };
        }
        l.advance
    };
    let mut at = WORD_AT;
    for c in *b"FPS" {
        at += put(c, SIZES[1], at, GRAY, true);
    }
    for c in b'0'..=b'9' {
        put(
            c,
            SIZES[0],
            TAG[0] + i32::from(c - b'0') * DIGIT,
            0x00FF_FFFF,
            false,
        );
    }
    art
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whichever way the game is held, the tag is at the top right of it, or
    /// the top left.
    #[test]
    fn a_2d_game_s_tag_is_at_its_top_however_it_is_held() {
        for (way, left) in (0..=4).flat_map(|w| [(w, false), (w, true)]) {
            let (from, size) = place(way, left);
            let mut seen = 0;
            for y in from[1]..from[1] + size[1] {
                for x in from[0]..from[0] + size[0] {
                    let [tx, ty] = as_held(way, x, y);
                    let tx = tx - along(across(way), left);
                    assert!((0..TAG[0]).contains(&tx) && (IN..IN + TAG[1]).contains(&ty));
                    seen += 1;
                }
            }
            assert_eq!(seen, TAG[0] * TAG[1]);
            assert_eq!((from[0] % 2, size[0] % 2), (0, 0));
        }
        assert_eq!(blend(0x1234, 0), 0x1234);
        assert_eq!(blend(0x1234, 0xFFFF_FFFF), 0xFFFF);
        assert_eq!(blend(0xFFFF, 0x80_000000) >> 11, 15);
    }

    /// Half-Life's counter is this one: the picture its port draws
    /// (`ports/xash/platform/fps_tag.h`) is this sheet. `RP_WRITE_TAG=1`
    /// writes it again.
    #[test]
    fn half_life_draws_the_same_tag() {
        use core::fmt::Write as _;
        let p = crate::sys::pretend::Pretend::new();
        let art = sheet(&Cx::new(&p, 0));
        // (a run of one pixel, or up to 128 that differ: TGA's kind 10)
        let mut b = std::vec![0u8, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let (w, h) = (SHEET.0 as u16, SHEET.1 as u16);
        b.extend([w.to_le_bytes(), h.to_le_bytes()].concat());
        b.extend([32, 0x28]);
        for row in art.chunks(SHEET.0 as usize) {
            let mut at = 0;
            while at < row.len() {
                let same = |at: usize| row[at..].iter().take_while(|&&c| c == row[at]).count();
                let n = same(at).min(128);
                if n > 1 {
                    b.push(127 + n as u8);
                    b.extend(row[at].to_le_bytes());
                    at += n;
                } else {
                    let n = (at..row.len())
                        .take_while(|&k| same(k) < 2)
                        .count()
                        .clamp(1, 128);
                    b.push(n as u8 - 1);
                    b.extend(row[at..at + n].iter().flat_map(|c| c.to_le_bytes()));
                    at += n;
                }
            }
        }
        let mut c = std::format!(
            "/* Made by personality/ce/host/src/sys/fps.rs (RP_WRITE_TAG=1): do not edit. */\n\
             #define RP_FPS_IN {IN}\n#define RP_FPS_W {}\n#define RP_FPS_H {}\n\
             #define RP_FPS_DIGITS {DIGITS_AT}\n#define RP_FPS_DIGIT {DIGIT}\n\
             #define RP_FPS_SHEET_W {}\n#define RP_FPS_SHEET_H {}\n\
             static const byte rp_fps_tag[] =\n{{\n",
            TAG[0],
            TAG[1],
            SHEET.0,
            SHEET.1
        );
        for line in b.chunks(24) {
            for v in line {
                let _ = write!(c, "{v},");
            }
            c.push('\n');
        }
        c.push_str("};\n");
        let at = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../ports/xash/platform/fps_tag.h"
        );
        if std::env::var_os("RP_WRITE_TAG").is_some() {
            std::fs::write(at, &c).unwrap();
        }
        let there = std::fs::read_to_string(at).unwrap().replace("\r\n", "\n");
        assert!(
            there == c,
            "the tag changed: run this test with RP_WRITE_TAG=1"
        );
    }

    #[test]
    fn it_counts_by_the_half_second_and_shows_two_digits() {
        let m = crate::sys::pretend::Pretend::new();
        let mut c = Counter::default();
        for k in 0..60 {
            c.count(k * 50, &Cx::new(&m, 0));
        }
        assert_eq!(c.fps, Some(20));
        // (the tag in a video: over its own corner, and nothing else)
        let art = crate::sys::tape::play::counter();
        let mut rgb = std::vec![0u8; 3 * 480 * 640];
        art.over(&mut rgb, 20, false, 1);
        let at = |x: usize, y: usize| rgb[3 * (y * 480 + x)];
        assert!((376..468).any(|x| at(x, 30) > 200));
        let mut on = (0..480 * 640).filter(|&i| rgb[3 * i] > 0);
        assert!(on.all(|i| i % 480 >= 376 && (12..48).contains(&(i / 480))));
        let (p, n) = pieces(7, 640, false);
        assert_eq!((n, p[0].at, p[1].from), (2, [536, 12], [92 + 7 * 16, 0]));
        let (p, n) = pieces(250, 480, true);
        assert_eq!(p[0].at, [12, 12]);
        assert_eq!((n, p[2].from), (3, [92 + 9 * 16, 0]));
        assert!(TAG[0] + 10 * DIGIT <= SHEET.0 as i32);
        assert_eq!((inside(0, 0, 0), inside(40, 18, 16)), (0, 64));
        assert_eq!(lit(0, 0), 0);
        assert_eq!(lit(0xFF00_0000, 255), 0xFFFF_FFFF);
    }
}
