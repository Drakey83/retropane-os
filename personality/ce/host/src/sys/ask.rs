//! `MessageBoxW`: the program's question over the whole screen, its picture
//! blurred and darkened behind (the look picked 2026-12-28), as "has stopped
//! answering" is (`rp_graphics::question`); the colors, sizes and places are
//! the picked picture's own, measured from it.
//!
//! Rule 0. Windows Mobile makes a box of windows: a frame, a text, a button
//! each, every one made, painted and taken down through the window server,
//! and the program must paint again what they covered. Here it is one
//! picture beside the program's own, in memory of the 2700G nothing else
//! uses, worked out a row at a time with no second screen in memory, and the
//! display is pointed at it. The program's picture is never touched, so when
//! it is answered the display is pointed back and nothing is painted again.
//! It has the glass's own pixels, under a 240 by 320 program too.
//!
//! The program's other windows still get their messages meanwhile, as they
//! do on Windows Mobile. Its window isn't told that another is in front.

use alloc::vec::Vec;

use super::desk::{Input, desk};
use super::letters::{self, Letter};
use super::{Cx, gdi, user};
use crate::queue::WM_QUIT;

/// The glass.
pub const W: usize = 480;
/// Its height.
pub const H: usize = 640;
const CELL: usize = 8;
const CW: usize = W / CELL;
const CH: usize = H / CELL;

/// A color, each part 0 to 1023.
type Color = [u32; 3];

const fn ink(c: [u32; 3]) -> Color {
    [c[0] * 1023 / 255, c[1] * 1023 / 255, c[2] * 1023 / 255]
}
const NAME: Color = ink([255, 255, 255]);
const TEXT: Color = ink([220, 226, 232]);
/// The glass of a key, top to bottom: down to its middle, then from it; and
/// its rim, a pixel wide.
const LIT: [Color; 5] = [
    ink([118, 168, 224]),
    ink([86, 136, 203]),
    ink([20, 70, 150]),
    ink([47, 97, 186]),
    ink([170, 205, 240]),
];
const UNLIT: [Color; 5] = [
    ink([69, 69, 69]),
    ink([50, 50, 50]),
    ink([12, 12, 12]),
    ink([26, 26, 26]),
    ink([150, 155, 160]),
];

/// The keys: their size, the room between two, their corners.
const KEY: (i32, i32) = (300, 50);
const APART: i32 = 62;
const RADIUS: i32 = 8;
/// The letters' sizes: the name, the text (smaller while it doesn't fit),
/// the keys.
const NAME_SIZES: [i32; 3] = [32, 26, 20];
const TEXT_SIZES: [i32; 4] = [21, 18, 16, 14];
const KEY_SIZE: i32 = 22;
/// The widest a line is, and the least room above and below it all.
const WIDE: i32 = 420;
const EDGE: i32 = 28;
/// Between the name and the text, and the text and the keys.
const GAPS: (i32, i32) = (9, 49);
/// It all is this much under the middle, where there is room.
const UNDER: i32 = 19;

const ENTER: u8 = 0x0D;
const UP: u8 = 0x26;
const DOWN: u8 = 0x28;
const LEFT: u8 = 0x25;
const RIGHT: u8 = 0x27;
/// The longest it rests between two looks at the stylus and the keys, ms.
const LOOK: u32 = 10;

/// The keys a box has, by the low bits of its style: what each says and what
/// the program is told.
const fn keys(style: u32) -> &'static [(&'static str, u32)] {
    match style & 15 {
        1 => &[("OK", 1), ("Cancel", 2)],
        2 => &[("Abort", 3), ("Retry", 4), ("Ignore", 5)],
        3 => &[("Yes", 6), ("No", 7), ("Cancel", 2)],
        4 => &[("Yes", 6), ("No", 7)],
        5 => &[("Retry", 4), ("Cancel", 2)],
        _ => &[("OK", 1)],
    }
}

/// The box that is up, for whichever thread looks at the stylus and keys.
#[derive(Clone, Copy, Debug)]
pub struct Up {
    /// The thread that asked.
    thread: usize,
    /// How many keys, the first one's top, which is lit.
    count: usize,
    top: i32,
    lit: usize,
    /// The stylus went down on this one.
    held: Option<usize>,
    /// The one chosen.
    chosen: Option<usize>,
}

impl Up {
    /// The key at a place of the glass.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn at(&self, x: i32, y: i32) -> Option<usize> {
        let left = (W as i32 - KEY.0) / 2;
        (0..self.count).find(|&k| {
            let t = self.top + k as i32 * APART;
            (left..left + KEY.0).contains(&x) && (t..t + KEY.1).contains(&y)
        })
    }

    /// What the stylus or a key did, `x` and `y` on the glass.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn take(&mut self, i: Input) {
        match i {
            Input::Key(UP | LEFT, true) => self.lit = self.lit.saturating_sub(1),
            Input::Key(DOWN | RIGHT, true) => self.lit = (self.lit + 1).min(self.count - 1),
            Input::Key(ENTER, true) => self.chosen = Some(self.lit),
            Input::Key(..) => {}
            Input::Pen(x, y) => {
                let on = self.at(x, y);
                if let Some(k) = on {
                    self.lit = k;
                }
                self.held = on;
            }
            // (slid off a key, it chooses nothing)
            Input::Up => self.chosen = self.held.take(),
            Input::Close => {}
        }
    }
}

/// Whether a box is up, which then takes `i`: the program hears of nothing
/// pressed on it, and of a key it held already only that it was let go.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn takes(cx: &Cx<'_>, i: Input) -> bool {
    let wide = cx.m.screen().0.max(1);
    let (taken, wake) = desk(cx, |d| {
        let Some(up) = &mut d.asked else {
            return (false, None);
        };
        match i {
            Input::Key(k, false) if d.down[usize::from(k >> 5)] & 1 << (k & 31) != 0 => {
                return (false, None);
            }
            // (the tap that asked for it, let go)
            Input::Up if d.pen.1 => {
                d.pen.1 = false;
                return (true, None);
            }
            Input::Pen(..) if d.pen.1 => return (true, None),
            Input::Pen(x, y) => {
                let times = W as i32 / wide;
                up.take(Input::Pen(x * times, y * times));
            }
            _ => up.take(i),
        }
        (true, Some(up.thread))
    });
    if let Some(t) = wake.filter(|&t| t != cx.m.thread()) {
        cx.m.wake(t);
    }
    taken
}

/// A letter put down: where its pen was, its line's top, how it is drawn.
struct Put {
    x: i32,
    y: i32,
    letter: Letter,
    color: Color,
}

/// The box as it is drawn: what is behind it, its letters, its keys.
struct Page {
    cells: Vec<Color>,
    letters: Vec<Put>,
    top: i32,
    count: usize,
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn wide(cx: &Cx<'_>, s: &[u16], size: i32) -> i32 {
    desk(cx, |d| {
        let one = |&c| d.letters.get(c, size, false).advance;
        s.iter().map(one).sum()
    })
}

/// `s` as long as it fits, dots after it where it doesn't.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn cut(cx: &Cx<'_>, s: &mut Vec<u16>, size: i32) {
    if wide(cx, s, size) > WIDE {
        while !s.is_empty() && wide(cx, s, size) + wide(cx, &DOTS, size) > WIDE {
            s.pop();
        }
        s.extend(DOTS);
    }
}
const DOTS: [u16; 3] = [0x2E; 3];

/// The text in lines that fit, a word longer than one broken where it must.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn broken(cx: &Cx<'_>, text: &[u16], size: i32) -> Vec<Vec<u16>> {
    let mut all = Vec::new();
    for line in gdi::lines(text, Some(WIDE), &|s| wide(cx, s, size)) {
        let (mut from, mut so_far) = (0, 0);
        for k in 0..line.len() {
            let w = wide(cx, &line[k..=k], size);
            if so_far + w > WIDE && k > from {
                all.push(line[from..k].to_vec());
                (from, so_far) = (k, 0);
            }
            so_far += w;
        }
        all.push(line[from..].to_vec());
    }
    all
}

/// `s` in the middle, its line's top at `y`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn put(cx: &Cx<'_>, to: &mut Vec<Put>, s: &[u16], size: i32, y: i32, color: Color) {
    let mut x = (W as i32 - wide(cx, s, size)) / 2;
    for &c in s {
        let letter = desk(cx, |d| d.letters.get(c, size, false));
        let on = letter.advance;
        if !letter.cover.is_empty() {
            let (x, y) = (x + letter.left, y + letter.top);
            to.push(Put {
                x,
                y,
                letter,
                color,
            });
        }
        x += on;
    }
}

/// The glass averaged into cells, a quarter of its pixels read (its memory
/// is slow to read), softened by 1 2 1 twice each way.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn behind(cx: &Cx<'_>) -> Vec<Color> {
    let mut cells = alloc::vec![[0; 3]; CW * CH];
    let mut row = alloc::vec![0u16; W];
    for y in (0..H).step_by(2) {
        cx.m.glass(y, &mut row);
        for (c, px) in cells[y / CELL * CW..].iter_mut().zip(row.chunks(CELL)) {
            for v in px.iter().step_by(2).map(|&v| u32::from(v)) {
                *c = [c[0] + (v >> 11), c[1] + (v >> 5 & 63), c[2] + (v & 31)];
            }
        }
    }
    // (sums of 16)
    for c in &mut cells {
        *c = [
            c[0] * 1023 / (16 * 31),
            c[1] * 1023 / (16 * 63),
            c[2] * 1023 / (16 * 31),
        ];
    }
    let mut pass = |n: usize, from: usize, step: usize| {
        for _ in 0..2 {
            let mut left = cells[from];
            for k in 0..n {
                let here = cells[from + k * step];
                let right = cells[from + (k + 1).min(n - 1) * step];
                cells[from + k * step] =
                    core::array::from_fn(|p| (left[p] + 2 * here[p] + right[p] + 2) >> 2);
                left = here;
            }
        }
    };
    (0..CH).for_each(|y| pass(CW, y * CW, 1));
    (0..CW).for_each(|x| pass(CH, x, CW));
    cells
}

/// Where pixel `p` lies between the centers of `n` cells: the first one and
/// sixteenths of the next.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn between(p: usize, n: usize) -> (usize, usize, u32) {
    let t = (2 * p + 1).saturating_sub(CELL);
    let c = (t / (2 * CELL)).min(n - 1);
    (c, (c + 1).min(n - 1), (t % (2 * CELL)) as u32)
}

/// `to` with `color` over it, `a` of 256.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn over(to: &mut Color, color: Color, a: u32) {
    for (t, c) in to.iter_mut().zip(color) {
        *t = (*t * (256 - a) + c * a) >> 8;
    }
}

/// How far the far side of pixel (`x`, `y`) lies inside a key, sixteenths of
/// a pixel (16: the whole pixel is in).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn inside(x: i32, y: i32) -> i32 {
    let (dx, dy) = (x.min(KEY.0 - 1 - x), y.min(KEY.1 - 1 - y));
    if dx >= RADIUS || dy >= RADIUS {
        return 16 * (dx.min(dy) + 1);
    }
    let away = |d: i32| (16 * (RADIUS - d) - 8).cast_unsigned();
    let (ax, ay) = (away(dx), away(dy));
    (16 * RADIUS + 8 - (ax * ax + ay * ay).isqrt().cast_signed()).max(0)
}

/// A 4 x 4 ordered dither: dark and smooth, the ground bands without it.
const DITHER: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

impl Page {
    /// Rows `from` to `to` drawn, key `lit` lit.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn draw(&self, cx: &Cx<'_>, from: i32, to: i32, lit: usize) {
        let mut row = alloc::vec![[0; 3]; W];
        let mut out = alloc::vec![0u16; W];
        for y in from.max(0)..to.min(H as i32) {
            self.ground(y as usize, &mut row);
            self.keys(y, lit, &mut row);
            for p in &self.letters {
                let (g, line) = (&p.letter, y - p.y);
                if !(0..g.h).contains(&line) {
                    continue;
                }
                let cover = &g.cover[(line * g.w) as usize..][..g.w as usize];
                for (x, &a) in (p.x..).zip(cover) {
                    if let Some(to) = usize::try_from(x).ok().and_then(|x| row.get_mut(x)) {
                        over(to, p.color, u32::from(a) + u32::from(a >> 7));
                    }
                }
            }
            let dither = DITHER[y as usize % 4];
            for (x, (o, c)) in out.iter_mut().zip(&row).enumerate() {
                let d = 2 * dither[x % 4] + 1;
                let one = |v: u32, top: u32| (v * top * 32 + d * 1023) / (1023 * 32);
                *o = (one(c[0], 31) << 11 | one(c[1], 63) << 5 | one(c[2], 31)) as u16;
            }
            cx.m.over(y as usize, &out);
        }
    }

    /// The cells large, at half their light.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn ground(&self, y: usize, row: &mut [Color]) {
        let (a, b, f) = between(y, CH);
        let mut line = [[0; 3]; CW];
        let two = self.cells[a * CW..].iter().zip(&self.cells[b * CW..]);
        for (l, (p, q)) in line.iter_mut().zip(two) {
            *l = core::array::from_fn(|k| p[k] * (16 - f) + q[k] * f);
        }
        for (x, to) in row.iter_mut().enumerate() {
            let (a, b, f) = between(x, CW);
            *to = core::array::from_fn(|k| (line[a][k] * (16 - f) + line[b][k] * f) >> 9);
        }
    }

    /// The key `y` goes through, if any: its glass, and its rim around
    /// that.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn keys(&self, y: i32, lit: usize, row: &mut [Color]) {
        let (k, y) = (
            (y - self.top).div_euclid(APART),
            (y - self.top).rem_euclid(APART),
        );
        if y >= KEY.1 || !(0..self.count as i32).contains(&k) {
            return;
        }
        let tops = if k as usize == lit { LIT } else { UNLIT };
        let half = KEY.1 / 2;
        let (from, to, d) = if y < half {
            (tops[0], tops[1], y)
        } else {
            (tops[2], tops[3], y - half)
        };
        let body = core::array::from_fn(|c| {
            let (a, b) = (from[c].cast_signed(), to[c].cast_signed());
            (a + (b - a) * d / (half - 1)).cast_unsigned()
        });
        let left = (W - KEY.0 as usize) / 2;
        for (x, to) in (0..KEY.0).zip(&mut row[left..]) {
            let deep = inside(x, y);
            over(to, tops[4], (deep.min(16) * 16).cast_unsigned());
            over(to, body, ((deep - 16).clamp(0, 16) * 16).cast_unsigned());
        }
    }
}

/// The page laid out in the middle of the glass, all of it on it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn page(cx: &Cx<'_>, name: Vec<u16>, text: &[u16], keys: &[(&str, u32)]) -> Page {
    let mut name = name;
    let fits = |&s: &i32| wide(cx, &name, s) <= WIDE;
    let name_size = NAME_SIZES.into_iter().find(fits).unwrap_or(NAME_SIZES[2]);
    cut(cx, &mut name, name_size);
    let keys_high = keys.len() as i32 * APART - (APART - KEY.1);
    let rest = letters::line(name_size) + GAPS.0 + GAPS.1 + keys_high;
    let room = H as i32 - 2 * EDGE - rest;
    // (a line and a third of the letters' size from one to the next)
    let step = |size: i32| size * 4 / 3;
    let mut last = 0;
    let mut lines = Vec::new();
    for size in TEXT_SIZES {
        (last, lines) = (size, broken(cx, text, size));
        if lines.len() as i32 * step(size) <= room {
            break;
        }
    }
    let most = (room / step(last)) as usize;
    if lines.len() > most {
        lines.truncate(most);
        if let Some(l) = lines.last_mut() {
            l.extend(DOTS);
            while wide(cx, l, last) > WIDE && l.len() > DOTS.len() {
                l.remove(l.len() - DOTS.len() - 1);
            }
        }
    }
    let high = rest + lines.len() as i32 * step(last);
    let mut put_down = Vec::new();
    let spare = (H as i32 - high) / 2;
    let mut y = spare + UNDER.min(spare - EDGE).max(0);
    put(cx, &mut put_down, &name, name_size, y, NAME);
    y += letters::line(name_size) + GAPS.0;
    for l in &lines {
        put(cx, &mut put_down, l, last, y, TEXT);
        y += step(last);
    }
    let top = y + GAPS.1;
    for (k, (says, _)) in (0..).zip(keys) {
        let says: Vec<u16> = says.encode_utf16().collect();
        let y = top + k * APART + (KEY.1 - letters::line(KEY_SIZE)) / 2;
        put(cx, &mut put_down, &says, KEY_SIZE, y, NAME);
    }
    Page {
        cells: behind(cx),
        letters: put_down,
        top,
        count: keys.len(),
    }
}

/// `MessageBoxW`: a window, the text, the name, the style.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn message_box(cx: &Cx<'_>) -> u64 {
    let (text, name, style) = (cx.wide(cx.n(1)), cx.n(2), cx.n(3));
    let name = if name == 0 {
        "Error".encode_utf16().collect()
    } else {
        cx.wide(name)
    };
    let keys = keys(style);
    let me = cx.m.thread();
    // (another thread's is answered first; one of our own, asked by a
    // message handled while it is up, goes over it)
    while desk(cx, |d| d.asked.is_some_and(|u| u.thread != me)) {
        user::look(cx);
        cx.m.nap(LOOK);
    }
    // what the program drew last is what is seen behind it
    gdi::show(cx);
    let page = page(cx, name, &text, keys);
    let lit = (style as usize >> 8 & 15).min(keys.len() - 1);
    page.draw(cx, 0, H as i32, lit);
    let up = Up {
        thread: me,
        count: keys.len(),
        top: page.top,
        lit,
        held: None,
        chosen: None,
    };
    let under = desk(cx, |d| {
        d.again = None;
        d.asked.replace(up)
    });
    cx.m.front(true);
    let mut shown = lit;
    let chosen = loop {
        user::look(cx);
        let (lit, chosen) = desk(cx, |d| d.asked.map_or((0, Some(0)), |u| (u.lit, u.chosen)));
        if let Some(k) = chosen {
            break k;
        }
        if lit != shown {
            for k in [shown, lit] {
                let t = page.top + k as i32 * APART;
                page.draw(cx, t, t + KEY.1, lit);
            }
            shown = lit;
        }
        match user::next_any(cx) {
            Some(m) if m.message == WM_QUIT => {
                // (the program's own loop is to see it)
                desk(cx, |d| d.queue(me).quit(m.w));
                break keys.len() - 1;
            }
            Some(m) => user::hand(cx, &m),
            None => cx.m.nap(LOOK),
        }
    };
    desk(cx, |d| d.asked = under);
    if under.is_none() {
        cx.m.front(false);
    }
    u64::from(keys[chosen].1)
}

#[cfg(test)]
mod tests;
