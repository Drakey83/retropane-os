//! List boxes and combo boxes: lines to choose from, all in sight or
//! dropped down from one.
//!
//! Rule 0. Windows has two kinds of control here with two sets of messages
//! that say the same, and a dropped list that is a third window told by a
//! copy of each. Here there is one list: a combo box's messages and a list
//! box's are read as the same few askings ([`alike`]), and what drops down
//! is a list box that shows the combo box's own lines, so nothing is copied
//! and nothing can differ. No loop of ours runs while it is down: a game's
//! own loop goes on drawing.
//!
//! Left and Right change a closed combo box, Up and Down go on to the next
//! control, so the pad never sticks in one.

use alloc::vec::Vec;

use super::desk::{Desk, desk};
use super::dialog::{self, about, again, common, get, set, shrunk, tell};
use super::{Cx, gdi, user};
use crate::queue::{WM_MOUSEMOVE, WM_PAINT};
use crate::windows::Rect;

/// One list's lines, kept while its window is.
pub struct List {
    of: u32,
    lines: Vec<Line>,
    /// The one chosen.
    at: Option<usize>,
    /// The first in sight.
    top: usize,
    /// How high a line is, if the program said; 0: as its letters are.
    tall: i32,
}

impl List {
    /// Whether these are window `h`'s.
    pub const fn is_of(&self, h: u32) -> bool {
        self.of == h
    }
}

#[derive(Clone, Default)]
struct Line {
    text: Vec<u16>,
    data: u32,
    /// Chosen, where many may be.
    on: bool,
}

const INK: u32 = 0;
const WHITE: u32 = 0xFF_FFFF;
const GREY: u32 = 0x80_8080;
const FACE: u32 = 0xE0_E0E0;
const CHOSEN: u32 = 0x80_0000;
const ERR: u32 = u32::MAX;

/// A window's own words: a dropped list's combo box, or a combo box's
/// dropped list (0: it is up); how the stylus holds a list, or how far a
/// combo box may drop.
const OTHER: usize = 0;
const HOW: usize = 4;
const FONT: usize = 12;
const MOST: usize = 16;

const WM_CREATE: u32 = 0x01;
const WM_DESTROY: u32 = 0x02;
const WM_SIZE: u32 = 0x05;
const WM_SETFOCUS: u32 = 0x07;
const WM_KILLFOCUS: u32 = 0x08;
const WM_SETFONT: u32 = 0x30;
const WM_MEASUREITEM: u32 = 0x2C;
const WM_GETDLGCODE: u32 = 0x87;
const WM_KEYDOWN: u32 = 0x100;
const WM_CHAR: u32 = 0x102;
const WM_LBUTTONDOWN: u32 = 0x201;
const WM_LBUTTONUP: u32 = 0x202;
const WM_LBUTTONDBLCLK: u32 = 0x203;

/// What both are asked, by the combo box's numbers.
const ADD: u32 = 0x143;
const DELETE: u32 = 0x144;
const COUNT: u32 = 0x146;
const AT: u32 = 0x147;
const TEXT: u32 = 0x148;
const LENGTH: u32 = 0x149;
const INSERT: u32 = 0x14A;
const EMPTY: u32 = 0x14B;
const FIND: u32 = 0x14C;
const SELECT: u32 = 0x14D;
const CHOOSE: u32 = 0x14E;
const DATA: u32 = 0x150;
const SET_DATA: u32 = 0x151;
const SET_TALL: u32 = 0x153;
const TALL: u32 = 0x154;
const EXACT: u32 = 0x158;
const TOP: u32 = 0x15B;
const SET_TOP: u32 = 0x15C;

/// A list box's message as a combo box's.
const fn alike(message: u32) -> u32 {
    match message {
        0x180 => ADD,
        0x181 => INSERT,
        0x182 => DELETE,
        0x184 => EMPTY,
        0x186 => CHOOSE,
        0x188 => AT,
        0x189 => TEXT,
        0x18A => LENGTH,
        0x18B => COUNT,
        0x18C => SELECT,
        0x18E => TOP,
        0x18F => FIND,
        0x197 => SET_TOP,
        0x199 => DATA,
        0x19A => SET_DATA,
        0x1A0 => SET_TALL,
        0x1A1 => TALL,
        0x1A2 => EXACT,
        _ => 0,
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn find(d: &mut Desk, h: u32) -> Option<&mut List> {
    d.lists.iter_mut().find(|l| l.of == h)
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn with<R>(cx: &Cx<'_>, h: u32, f: impl FnOnce(&mut List) -> R) -> Option<R> {
    desk(cx, |d| find(d, h).map(f))
}

/// How high a line of `h`'s is.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn line(cx: &Cx<'_>, h: u32) -> i32 {
    match with(cx, h, |l| l.tall).unwrap_or(0) {
        0 => gdi::units(cx, get(cx, h, FONT)).1 + 2,
        said => said,
    }
}

/// Whether the program draws the lines, and whether they have words.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn drawn_by_it(cx: &Cx<'_>, h: u32, combo: bool) -> (bool, bool) {
    let style = about(cx, h).1;
    let owner = style & 0x30 != 0;
    let words = style & if combo { 0x200 } else { 0x40 } != 0;
    (owner, !owner || words)
}

/// The list begun: how high a line is asked of who draws them.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn begin(cx: &Cx<'_>, h: u32, combo: bool) {
    let new = List {
        of: h,
        lines: Vec::new(),
        at: None,
        top: 0,
        tall: 0,
    };
    desk(cx, |d| d.lists.push(new));
    let (parent, _, id) = about(cx, h);
    if drawn_by_it(cx, h, combo).0 && parent != 0 {
        let tall = line(cx, h).cast_unsigned();
        let at = cx.alloc(24);
        cx.put(at, &[if combo { 3 } else { 2 }, id, 0, 0, tall, 0]);
        user::send(cx, parent, WM_MEASUREITEM, id, at);
        let said = (cx.word(at + 16) as i32).clamp(1, 400);
        cx.free(at);
        with(cx, h, |l| l.tall = said);
    }
}

const fn small(c: u16) -> u16 {
    if c.wrapping_sub(0x41) < 26 {
        c | 0x20
    } else {
        c
    }
}

/// The line from `after` on, and round, that begins with `s` or is it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn look_for(l: &List, after: u32, s: &[u16], whole: bool) -> Option<usize> {
    let n = l.lines.len();
    let from = after.wrapping_add(1) as usize;
    let from = if from < n { from } else { 0 };
    let same = |k: &usize| {
        let t = &l.lines[*k].text;
        (t.len() == s.len() || !whole && t.len() > s.len())
            && t.iter().zip(s).all(|(a, b)| small(*a) == small(*b))
    };
    (from..n).chain(0..from).find(same)
}

/// Line `k` of `h` chosen (none: none), and a combo box's words made its.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn choose(cx: &Cx<'_>, h: u32, k: Option<usize>, combo: bool) {
    let words = with(cx, h, |l| {
        l.at = k;
        k.and_then(|k| l.lines.get(k)).map(|i| i.text.clone())
    });
    if combo {
        user::set_title(cx, h, words.flatten().unwrap_or_default());
    }
    seen(cx, h, combo);
}

/// The chosen line brought in sight, and all drawn again.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn seen(cx: &Cx<'_>, h: u32, combo: bool) {
    let shown = if combo { get(cx, h, OTHER) } else { h };
    if shown != 0 {
        let rows = rows(cx, shown, h);
        with(cx, h, |l| {
            if let Some(k) = l.at {
                l.top = l.top.clamp((k + 1).saturating_sub(rows), k);
            }
        });
        again(cx, shown);
    }
    if combo {
        again(cx, h);
    }
}

/// How many lines window `h` shows of list `of`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn rows(cx: &Cx<'_>, h: u32, of: u32) -> usize {
    let r = desk(cx, |d| d.windows.client(h)).unwrap_or_default();
    ((r.b - r.t - 2) / line(cx, of)).max(1) as usize
}

/// What a list box and a combo box answer alike; `None`: not one of those.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn asked(cx: &Cx<'_>, h: u32, combo: bool, [message, w, l]: [u32; 3]) -> Option<u32> {
    let (_, words) = drawn_by_it(cx, h, combo);
    let k = w as usize;
    let of = |f: &dyn Fn(&Line) -> u32| with(cx, h, |t| t.lines.get(k).map(f)).flatten();
    let said = match message {
        ADD | INSERT => {
            let sorted = about(cx, h).1 & if combo { 0x100 } else { 2 } != 0;
            let new = if words {
                Line {
                    text: cx.wide(l),
                    ..Line::default()
                }
            } else {
                Line {
                    data: l,
                    ..Line::default()
                }
            };
            let at = with(cx, h, |t| {
                let n = t.lines.len();
                let at = if message == INSERT && w != ERR {
                    (k <= n).then_some(k)?
                } else if message == ADD && sorted && words {
                    let key = |i: &Line| i.text.iter().map(|&c| small(c)).collect::<Vec<_>>();
                    let new = key(&new);
                    t.lines.partition_point(|i| key(i) <= new)
                } else {
                    n
                };
                t.lines.insert(at, new);
                t.at = t.at.map(|a| a + usize::from(a >= at));
                Some(at as u32)
            });
            at.flatten()
        }
        DELETE => with(cx, h, |t| {
            (k < t.lines.len()).then(|| {
                t.lines.remove(k);
                t.at = t.at.filter(|&a| a != k).map(|a| a - usize::from(a > k));
                t.top = t.top.min(t.lines.len().saturating_sub(1));
                t.lines.len() as u32
            })
        })
        .flatten(),
        EMPTY => {
            with(cx, h, |t| {
                t.lines.clear();
                (t.at, t.top) = (None, 0);
            });
            if combo {
                user::set_title(cx, h, Vec::new());
            }
            Some(0)
        }
        COUNT => return with(cx, h, |t| t.lines.len() as u32),
        AT => return Some(with(cx, h, |t| t.at).flatten().map_or(ERR, |k| k as u32)),
        TEXT if !words => {
            let data = of(&|i| i.data);
            if let Some(d) = data {
                cx.put(l, &[d]);
            }
            return Some(data.map_or(ERR, |_| 4));
        }
        TEXT => {
            let text = with(cx, h, |t| t.lines.get(k).map(|i| i.text.clone())).flatten();
            return Some(text.map_or(ERR, |t| cx.put_wide(l, t.len() + 1, &t) as u32));
        }
        LENGTH => return Some(of(&|i| i.text.len() as u32).unwrap_or(ERR)),
        DATA => return Some(of(&|i| i.data).unwrap_or(ERR)),
        SET_DATA => with(cx, h, |t| t.lines.get_mut(k).map(|i| i.data = l))
            .flatten()
            .map(|()| 0),
        FIND | EXACT | SELECT => {
            let s = cx.wide(l);
            let k = with(cx, h, |t| look_for(t, w, &s, message == EXACT)).flatten();
            if message == SELECT && k.is_some() {
                choose(cx, h, k, combo);
            }
            return Some(k.map_or(ERR, |k| k as u32));
        }
        CHOOSE => {
            let k = Some(k).filter(|&k| with(cx, h, |t| k < t.lines.len()) == Some(true));
            choose(cx, h, k, combo);
            return Some(k.map_or(ERR, |k| k as u32));
        }
        SET_TALL => {
            // (a combo box's -1 is its own words' height, not a line's)
            if !combo || w != ERR {
                with(cx, h, |t| t.tall = (l as i32).clamp(1, 400));
            }
            Some(0)
        }
        TALL => return Some(line(cx, h).cast_unsigned()),
        TOP => return with(cx, h, |t| t.top as u32),
        SET_TOP => with(cx, h, |t| t.top = k.min(t.lines.len().saturating_sub(1))).map(|()| 0),
        _ => return None,
    };
    if said.is_some() {
        let shown = if combo { get(cx, h, OTHER) } else { h };
        if shown != 0 {
            again(cx, shown);
        }
    }
    Some(said.unwrap_or(ERR))
}

/// One line drawn, by us or by the program.
#[allow(clippy::too_many_arguments)]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn draw(
    cx: &Cx<'_>,
    h: u32,
    combo: bool,
    dc: u32,
    k: Option<usize>,
    r: Rect,
    on: bool,
    field: bool,
) {
    let (owner, _) = drawn_by_it(cx, h, combo);
    let i = k.and_then(|k| with(cx, h, |l| l.lines.get(k).cloned()).flatten());
    if on {
        gdi::put_box(cx, dc, r, CHOSEN);
    }
    gdi::ready(cx, dc, get(cx, h, FONT), if on { WHITE } else { INK });
    if owner {
        const FIELD: u32 = 0x1000;
        let state = u32::from(on) | if field { FIELD } else { 0 };
        let kind = if combo { 3 } else { 2 };
        let line = k.map_or(ERR, |k| k as u32);
        dialog::have_drawn(cx, h, [kind, line, state, dc], r, i.map_or(0, |i| i.data));
        return;
    }
    let words = if field {
        user::title(cx, h)
    } else {
        i.unwrap_or_default().text
    };
    gdi::cut_to(cx, dc, r);
    let at = Rect::new(r.l + 3, r.t, r.r, r.b);
    gdi::put_text(cx, dc, &words, at, dialog::MIDDLE | dialog::PLAIN);
}

/// How wide the bar beside `h`'s lines is; 0: all are in sight.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn beside(cx: &Cx<'_>, h: u32, of: u32) -> i32 {
    let n = with(cx, of, |l| l.lines.len()).unwrap_or(0);
    if n > rows(cx, h, of) {
        line(cx, of) * 3 / 4
    } else {
        0
    }
}

/// A list box, or what a combo box drops (`of`: whose lines).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn list(cx: &Cx<'_>, what: [u32; 4]) -> u32 {
    let [h, message, w, l] = what;
    let combo = get(cx, h, OTHER);
    let of = if combo == 0 { h } else { combo };
    let dropped = combo != 0;
    let style = if dropped { 0 } else { about(cx, h).1 };
    const TELLS: u32 = 1;
    const MANY: u32 = 0x808;
    let said = |what: u32| {
        if style & TELLS != 0 {
            tell(cx, h, what);
        }
    };
    match message {
        WM_CREATE => {
            // (a dropped one has none of its own: what it is given says so)
            let given = cx.word(l);
            set(cx, h, OTHER, given);
            if given == 0 {
                begin(cx, h, false);
            }
        }
        WM_PAINT => {
            let (line, bar) = (line(cx, of), beside(cx, h, of));
            let back_of = if dropped { of } else { h };
            dialog::paint_as(cx, h, back_of, 0x134, |dc, r, back| {
                gdi::fill_box(cx, dc, r, back);
                let (top, n, at) =
                    with(cx, of, |l| (l.top, l.lines.len(), l.at)).unwrap_or_default();
                let rows = rows(cx, h, of);
                for k in top..n.min(top + rows) {
                    let y = r.t + 1 + (k - top) as i32 * line;
                    let on = if style & MANY == 0 {
                        at == Some(k)
                    } else {
                        with(cx, of, |l| l.lines.get(k).is_some_and(|i| i.on)) == Some(true)
                    };
                    let at = Rect::new(r.l + 1, y, r.r - 1 - bar, y + line);
                    // (each cut to its own place)
                    let own = gdi::open_window(cx, h);
                    draw(cx, of, dropped, own, Some(k), at, on, false);
                    gdi::close(cx, own);
                }
                if bar != 0 {
                    let all = r.b - r.t - 2;
                    let part = |k: usize| r.t + 1 + (all as usize * k / n) as i32;
                    let rail = Rect::new(r.r - 1 - bar, r.t, r.r, r.b);
                    gdi::put_box(cx, dc, rail, FACE);
                    let thumb = Rect::new(rail.l + 1, part(top), rail.r - 1, part(top + rows));
                    gdi::put_box(cx, dc, thumb, GREY);
                }
                gdi::put_edge(cx, dc, r, if dropped { INK } else { GREY });
            });
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEMOVE | WM_LBUTTONUP => {
            const LINES: u32 = 1;
            const BAR: u32 = 2;
            let r = desk(cx, |d| d.windows.client(h)).unwrap_or_default();
            let (x, y) = (
                i32::from(l as u16 as i16),
                i32::from((l >> 16) as u16 as i16),
            );
            let down = matches!(message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK);
            let bar = beside(cx, h, of);
            if down {
                if dropped && !r.has(x, y) {
                    drop_down(cx, of, false);
                    tell(cx, of, 10);
                    return 0;
                }
                if !dropped {
                    user::focus(cx, h);
                    desk(cx, |d| d.capture = h);
                }
                set(
                    cx,
                    h,
                    HOW,
                    if x >= r.r - 1 - bar && bar != 0 {
                        BAR
                    } else {
                        LINES
                    },
                );
            }
            let how = get(cx, h, HOW);
            if message == WM_LBUTTONUP {
                set(cx, h, HOW, 0);
                if !dropped {
                    desk(cx, |d| {
                        d.capture = if d.capture == h { 0 } else { d.capture }
                    });
                }
            }
            let (n, top) = with(cx, of, |l| (l.lines.len(), l.top)).unwrap_or_default();
            if how == 0 || n == 0 {
                return 0;
            }
            let rows = rows(cx, h, of);
            if how == BAR {
                let k = (y.max(0) as usize * n / (r.b - r.t).max(1) as usize)
                    .saturating_sub(rows / 2)
                    .min(n - rows.min(n));
                with(cx, of, |l| l.top = k);
                again(cx, h);
                return 0;
            }
            let k = top as i32 + (y - 1).div_euclid(line(cx, of));
            let k = k.clamp(0, n as i32 - 1) as usize;
            if style & MANY != 0 {
                if down {
                    with(cx, of, |l| {
                        l.lines[k].on ^= true;
                        l.at = Some(k);
                    });
                    again(cx, h);
                }
            } else if with(cx, of, |l| l.at) != Some(Some(k)) {
                // (a combo box's own words change when the stylus lifts)
                with(cx, of, |l| l.at = Some(k));
                seen(cx, of, dropped);
            }
            if message == WM_LBUTTONUP {
                if dropped {
                    picked(cx, of);
                } else {
                    said(1);
                }
            } else if message == WM_LBUTTONDBLCLK {
                said(2);
            }
        }
        WM_KEYDOWN => step(cx, h, w, false),
        // (Up and Down are its own until its end)
        WM_GETDLGCODE => {
            let (at, n) = with(cx, h, |l| (l.at, l.lines.len())).unwrap_or_default();
            let mine = match w {
                0x26 => at.is_some_and(|k| k > 0),
                0x28 => at.map_or(n > 0, |k| k + 1 < n),
                _ => false,
            };
            return if mine { 0x85 } else { 0x81 };
        }
        WM_SETFOCUS => said(4),
        WM_KILLFOCUS => said(5),
        // (many of them: one put on or off, all if -1; asked; how many are;
        // which are)
        0x185 => {
            with(cx, h, |t| {
                for (k, i) in t.lines.iter_mut().enumerate() {
                    if l == ERR || l as usize == k {
                        i.on = w != 0;
                    }
                }
            });
            again(cx, h);
        }
        0x187 => {
            let is = |t: &mut List| {
                let i = t.lines.get(w as usize)?;
                Some(u32::from(
                    i.on || style & MANY == 0 && t.at == Some(w as usize),
                ))
            };
            return with(cx, h, is).flatten().unwrap_or(ERR);
        }
        0x190 | 0x191 => {
            let on = with(cx, h, |t| {
                let on = t.lines.iter().enumerate().filter(|i| i.1.on);
                on.map(|i| i.0 as u32).collect::<Vec<_>>()
            })
            .unwrap_or_default();
            if message == 0x190 {
                return on.len() as u32;
            }
            let n = on.len().min(w as usize);
            cx.put(l, &on[..n]);
            return n as u32;
        }
        // (where a line is)
        0x198 => {
            let r = desk(cx, |d| d.windows.client(h)).unwrap_or_default();
            let top = with(cx, h, |t| t.top).unwrap_or(0) as i32;
            let line = line(cx, h);
            let y = 1 + (w as i32 - top) * line;
            cx.put(l, &[1, y, r.r - 1, y + line].map(i32::cast_unsigned));
        }
        _ => {
            return asked(cx, h, false, [alike(message), w, l])
                .or_else(|| common(cx, what))
                .unwrap_or_else(|| user::default(cx, what));
        }
    }
    0
}

/// A key moves what is chosen in `h` by one, or to an end; and it is said.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn step(cx: &Cx<'_>, h: u32, key: u32, combo: bool) {
    let (at, n) = with(cx, h, |l| (l.at, l.lines.len())).unwrap_or_default();
    let k = match key {
        0x25 | 0x26 => at.map_or(0, |k| k.saturating_sub(1)),
        0x27 | 0x28 => at.map_or(0, |k| k + 1),
        0x24 => 0,
        0x23 => usize::MAX,
        _ => return,
    };
    let to = n.checked_sub(1).map(|last| k.min(last));
    if to.is_some() && to != at {
        choose(cx, h, to, combo);
        if combo || about(cx, h).1 & 1 != 0 {
            tell(cx, h, 1);
        }
    }
}

/// What is chosen in combo box `h`'s dropped list taken, and it goes up.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn picked(cx: &Cx<'_>, h: u32) {
    let k = with(cx, h, |l| l.at).flatten();
    choose(cx, h, k, true);
    tell(cx, h, 9);
    drop_down(cx, h, false);
    tell(cx, h, 1);
}

/// Combo box `h`'s list down, or up again.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn drop_down(cx: &Cx<'_>, h: u32, down: bool) {
    let was = get(cx, h, OTHER);
    if (was != 0) == down {
        return;
    }
    if !down {
        set(cx, h, OTHER, 0);
        user::destroy(cx, was);
        again(cx, h);
        tell(cx, h, 8);
        return;
    }
    tell(cx, h, 7);
    let Some((f, _)) = desk(cx, |d| d.windows.place(h)) else {
        return;
    };
    let (s, line) = (gdi::screen(cx), line(cx, h));
    let n = with(cx, h, |l| l.lines.len()).unwrap_or(0) as i32;
    // (as many as the program left room for, eight at least; under it, or
    // over it where there is more room)
    let asked = (get(cx, h, HOW).cast_signed() - (f.b - f.t)) / line;
    let above = f.t > s.h - f.b && (n.min(asked.max(8)) * line) > s.h - f.b - 2;
    let room = if above { f.t } else { s.h - f.b } - 2;
    let tall = n.clamp(1, asked.max(8)).min((room / line).max(1)) * line + 2;
    let y = if above { f.t - tall } else { f.b };
    let place = [f.l, y, f.r - f.l, tall].map(i32::cast_unsigned);
    let [x, y, w, t] = place;
    let own = user::make(cx, [0, 0x83, 0, 0, x, y, w, t, h, 0, 0, h]);
    if own == 0 {
        return;
    }
    set(cx, h, OTHER, own);
    desk(cx, |d| {
        d.windows.restack(own, 0);
        d.windows.show(own, true);
        d.capture = own;
    });
    seen(cx, h, true);
}

/// A combo box is as high as one line; what more it was given is how far it
/// drops.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn fit(cx: &Cx<'_>, h: u32) {
    let Some(f) = desk(cx, |d| d.windows.get(h).map(|w| w.frame)) else {
        return;
    };
    let (t, want) = (f.b - f.t, line(cx, h) + 4);
    if t != want {
        if t > want {
            set(cx, h, HOW, t.cast_unsigned());
        }
        const SIZE_ONLY: u32 = 2 | 4;
        user::set_place(cx, h, 0, [0, 0, f.r - f.l, want], SIZE_ONLY);
    }
}

/// `COMBOBOX`: the line chosen, and the others under it when asked for.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn combo(cx: &Cx<'_>, what: [u32; 4]) -> u32 {
    const TYPED: u32 = 2;
    const RETURN: u32 = 0x0D;
    let [h, message, w, l] = what;
    let style = about(cx, h).1;
    let typed = style & 3 == TYPED;
    let down = get(cx, h, OTHER);
    match message {
        WM_CREATE => {
            begin(cx, h, true);
            fit(cx, h);
        }
        WM_SIZE => fit(cx, h),
        WM_SETFONT => {
            set(cx, h, FONT, w);
            fit(cx, h);
            again(cx, h);
        }
        WM_DESTROY => {
            if down != 0 {
                user::destroy(cx, down);
            }
        }
        WM_PAINT => {
            let has = desk(cx, |d| d.focus == h);
            let at = with(cx, h, |l| l.at).flatten();
            dialog::paint_as(cx, h, h, 0x133, |dc, r, back| {
                gdi::fill_box(cx, dc, r, back);
                let side = r.b - r.t;
                let field = shrunk(Rect::new(r.l, r.t, r.r - side + 1, r.b), 2);
                let own = gdi::open_window(cx, h);
                draw(cx, h, true, own, at, field, has && !typed, true);
                gdi::close(cx, own);
                let button = Rect::new(r.r - side, r.t, r.r, r.b);
                gdi::put_box(cx, dc, button, FACE);
                gdi::put_edge(cx, dc, button, GREY);
                gdi::put_edge(cx, dc, r, if has { INK } else { GREY });
                // (an arrow down, a row at a time)
                let (x, q) = (button.l.midpoint(button.r), side / 5);
                let y = button.t.midpoint(button.b) - q / 2;
                for k in 0..q {
                    let row = Rect::new(x - q + k + 1, y + k, x + q - k, y + k + 1);
                    gdi::put_box(cx, dc, row, INK);
                }
            });
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            user::focus(cx, h);
            drop_down(cx, h, down == 0);
        }
        WM_KEYDOWN => match w {
            RETURN if down != 0 => picked(cx, h),
            RETURN => drop_down(cx, h, true),
            0x1B | 0x25 | 0x27 if down != 0 => {
                drop_down(cx, h, false);
                tell(cx, h, 10);
            }
            _ => step(cx, h, w, true),
        },
        WM_CHAR if typed && (w == 8 || w >= 0x20) => {
            let mut words = user::title(cx, h);
            let most = get(cx, h, MOST) as usize;
            if w == 8 {
                words.pop();
            } else if most == 0 || words.len() < most {
                words.push(w as u16);
            }
            user::set_title(cx, h, words);
            with(cx, h, |l| l.at = None);
            again(cx, h);
            tell(cx, h, 5);
        }
        // (every key while its list is down; Return drops it)
        WM_GETDLGCODE => return if down != 0 || w == RETURN { 0x85 } else { 0x81 },
        WM_SETFOCUS => {
            again(cx, h);
            tell(cx, h, 3);
        }
        WM_KILLFOCUS => {
            drop_down(cx, h, false);
            again(cx, h);
            tell(cx, h, 4);
        }
        0x0C if !typed => return ERR,
        // (its longest words; down or up; where it drops; whether it is)
        0x141 => {
            set(cx, h, MOST, w);
            return 1;
        }
        0x14F => {
            drop_down(cx, h, w != 0);
            return 1;
        }
        0x152 => {
            let f = desk(cx, |d| d.windows.place(h)).unwrap_or_default().0;
            let deep = get(cx, h, HOW).cast_signed().max(f.b - f.t);
            cx.put(l, &[f.l, f.t, f.r, f.t + deep].map(i32::cast_unsigned));
            return 1;
        }
        0x157 => return u32::from(down != 0),
        _ => {
            return asked(cx, h, true, [message, w, l])
                .or_else(|| common(cx, what))
                .unwrap_or_else(|| user::default(cx, what));
        }
    }
    0
}

#[cfg(test)]
mod tests;
