//! Menus: the program's lists of commands, the bar they hang from, and the
//! list that opens (ADR-0043: an old program looks as it was made).
//!
//! Rule 0. On Windows Mobile the bar is a window of the shell's process, a
//! toolbar in another, and each list a third; a menu is made, asked and
//! changed by calls into the kernel. Here a menu is a list in the program's
//! own process and the bar one window whose function is ours, so a program
//! that builds a menu it never shows (most games) pays for a few words.
//!
//! Not here yet: pictures in the bar's buttons, and menus a program draws
//! for itself.

use alloc::vec::Vec;

use rp_ce_api::Dll;

use super::desk::desk;
use super::{Cx, dialog, gdi, library, res, user};
use crate::queue::{WM_MOUSEMOVE, WM_PAINT, WM_QUIT};
use crate::windows::Rect;

const WM_SETTINGS: u32 = 0x0400;
const WM_KEYDOWN: u32 = 0x0100;
const WM_COMMAND: u32 = 0x0111;
const WM_INITMENUPOPUP: u32 = 0x0117;
const WM_ENTERMENULOOP: u32 = 0x0211;
const WM_EXITMENULOOP: u32 = 0x0212;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;

const MF_GRAYED: u32 = 1;
const MF_DISABLED: u32 = 2;
const MF_CHECKED: u32 = 8;
const MF_POPUP: u32 = 0x10;
const MF_END: u32 = 0x80;
const MF_BY_POSITION: u32 = 0x400;
const MF_SEPARATOR: u32 = 0x800;
const MF_RADIO: u32 = 0x200;
/// `MF_BITMAP`, `MF_OWNERDRAW`: the words are none.
const MF_WORDLESS: u32 = 0x104;

/// The first menu's number less one: no address of anything.
const FIRST: u32 = 0xCE02_0000;
/// Nothing, as Windows says it of a menu.
const NONE: u64 = 0xFFFF_FFFF;
/// `ERROR_INVALID_MENU_HANDLE`.
const BAD_MENU: u32 = 1401;

/// The bar's class and a list's, by the numbers [`dialog::class`] has them.
const BAR_CLASS: u32 = 0x8003;
const LIST_CLASS: u32 = 0x8004;

const INK: u32 = 0;
const WHITE: u32 = 0xFF_FFFF;
const GREY: u32 = 0x80_8080;
const FACE: u32 = 0xE0_E0E0;
const CHOSEN: u32 = 0x80_0000;

/// One line of a menu.
#[derive(Clone, Debug, Default)]
pub struct Item {
    /// Grey, ticked, a line across, a round tick (`MF_...`).
    pub how: u32,
    /// What it says when chosen.
    pub id: u32,
    /// The menu it opens; 0: none.
    pub sub: u32,
    /// The program's own word.
    pub data: u32,
    /// Its words.
    pub text: Vec<u16>,
}

/// A button of a bar.
#[derive(Clone, Debug, Default)]
pub struct Button {
    /// What it says, or opens.
    pub item: Item,
    /// Where it is along the bar.
    pub from: i32,
    /// Its end.
    pub to: i32,
}

/// All the menus and bars.
#[derive(Debug, Default)]
pub struct Menus {
    /// Each menu's number and lines.
    pub all: Vec<(u32, Vec<Item>)>,
    /// Each bar's window, its program's, its menu and buttons.
    pub bars: Vec<(u32, u32, u32, Vec<Button>)>,
    /// How many menus were ever made.
    pub made: u32,
}

impl Menus {
    /// None.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            all: Vec::new(),
            bars: Vec::new(),
            made: 0,
        }
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn open(&mut self, items: Vec<Item>) -> u32 {
        self.made += 1;
        let h = FIRST + self.made;
        self.all.push((h, items));
        h
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn get(&mut self, h: u32) -> Option<&mut Vec<Item>> {
        self.all.iter_mut().find(|m| m.0 == h).map(|m| &mut m.1)
    }

    /// Line `which` of `h`, by its place or by what it says, in the menus it
    /// opens too: the menu it is in, and where.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn find(&mut self, h: u32, which: u32, how: u32) -> Option<(u32, usize)> {
        if how & MF_BY_POSITION != 0 {
            let n = self.get(h)?.len();
            return Some((h, which as usize)).filter(|w| w.1 < n);
        }
        // (a menu may be put in itself: each is looked in once)
        let (mut seen, mut k) = (alloc::vec![h], 0);
        while let Some(&m) = seen.get(k) {
            k += 1;
            let Some(items) = self.get(m) else { continue };
            let is = |i: &Item| i.id == which && i.sub == 0 && i.how & MF_SEPARATOR == 0;
            if let Some(at) = items.iter().position(is) {
                return Some((m, at));
            }
            let subs: Vec<u32> = items.iter().map(|i| i.sub).filter(|&s| s != 0).collect();
            for s in subs {
                if !seen.contains(&s) {
                    seen.push(s);
                }
            }
        }
        None
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn close(&mut self, h: u32) -> bool {
        let Some(at) = self.all.iter().position(|m| m.0 == h) else {
            return false;
        };
        for i in self.all.swap_remove(at).1 {
            if i.sub != 0 {
                self.close(i.sub);
            }
        }
        true
    }
}

// ---- made, and changed ----

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn create(cx: &Cx<'_>) -> u64 {
    u64::from(desk(cx, |d| d.menus.open(Vec::new())))
}

/// `AppendMenuW` and `InsertMenuW`: how, what it says or opens, its words;
/// before line `before` or at the end.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn insert(cx: &Cx<'_>, before: Option<(u32, u32)>, [how, id, words]: [u32; 3]) -> u64 {
    let opens = how & MF_POPUP != 0;
    let text = if how & (MF_WORDLESS | MF_SEPARATOR) == 0 {
        cx.wide(words)
    } else {
        Vec::new()
    };
    let item = Item {
        how: how & (MF_GRAYED | MF_DISABLED | MF_CHECKED | MF_SEPARATOR | MF_RADIO),
        id: if opens { 0 } else { id },
        sub: if opens { id } else { 0 },
        data: if how & MF_WORDLESS == 0 { 0 } else { words },
        text,
    };
    let done = desk(cx, |d| {
        let h = cx.n(0);
        let end = d.menus.get(h)?.len();
        let (m, at) = match before {
            Some((which, how)) => d.menus.find(h, which, how).unwrap_or((h, end)),
            None => (h, end),
        };
        d.menus.get(m)?.insert(at, item);
        Some(())
    });
    said(cx, done)
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn said(cx: &Cx<'_>, done: Option<()>) -> u64 {
    if done.is_none() {
        cx.m.error(BAD_MENU);
    }
    u64::from(done.is_some())
}

/// `RemoveMenu`, and `DeleteMenu`, which ends the menu it opened too.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn remove(cx: &Cx<'_>, whole: bool) -> u64 {
    let done = desk(cx, |d| {
        let (m, at) = d.menus.find(cx.n(0), cx.n(1), cx.n(2))?;
        let i = d.menus.get(m)?.remove(at);
        if whole && i.sub != 0 {
            d.menus.close(i.sub);
        }
        Some(())
    });
    said(cx, done)
}

/// `EnableMenuItem` and `CheckMenuItem`: the bits `of` them set as told; how
/// they were.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn mark(cx: &Cx<'_>, of: u32) -> u64 {
    let (h, which, how) = (cx.n(0), cx.n(1), cx.n(2));
    let was = desk(cx, |d| {
        let (m, at) = d.menus.find(h, which, how)?;
        let i = d.menus.get(m)?.get_mut(at)?;
        let was = i.how & of;
        i.how = i.how & !of | how & of;
        Some(was)
    });
    was.map_or(NONE, u64::from)
}

/// `CheckMenuRadioItem`: from, to, which of them, by place or not.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn mark_one(cx: &Cx<'_>) -> u64 {
    let [h, first, last, one, how] = cx.words::<5>(cx.at(0));
    let done = desk(cx, |d| {
        let mut any = None;
        for which in (first..=last).take(256) {
            let Some((m, at)) = d.menus.find(h, which, how) else {
                continue;
            };
            let i = d.menus.get(m)?.get_mut(at)?;
            i.how &= !(MF_CHECKED | MF_RADIO);
            if which == one {
                i.how |= MF_CHECKED | MF_RADIO;
                any = Some(());
            }
        }
        any
    });
    u64::from(done.is_some())
}

/// `GetSubMenu`: a menu and a place.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn sub(cx: &Cx<'_>) -> u64 {
    let at = cx.n(1) as usize;
    u64::from(desk(cx, |d| {
        d.menus
            .get(cx.n(0))
            .and_then(|m| m.get(at))
            .map_or(0, |i| i.sub)
    }))
}

/// `GetMenuItemInfoW` and `SetMenuItemInfoW`: a menu, which line, by its
/// place or not, and `MENUITEMINFO`: its length, what is asked, kind, state,
/// number, menu, two pictures, the program's word, words, their length.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn info(cx: &Cx<'_>, set: bool) -> u64 {
    const STATE: u32 = 1;
    const ID: u32 = 2;
    const SUB: u32 = 4;
    const KIND: u32 = 0x10;
    const DATA: u32 = 0x20;
    let at = cx.n(3);
    let how = if cx.n(2) != 0 { MF_BY_POSITION } else { 0 };
    let mask = cx.word(at + 4);
    let states = MF_GRAYED | MF_DISABLED | MF_CHECKED;
    let kinds = MF_SEPARATOR | MF_RADIO;
    let words = if set && mask & KIND != 0 && cx.word(at + 8) & (MF_SEPARATOR | MF_WORDLESS) == 0 {
        Some(cx.wide(cx.word(at + 36)))
    } else {
        None
    };
    let got = desk(cx, |d| {
        let (m, k) = d.menus.find(cx.n(0), cx.n(1), how)?;
        let i = d.menus.get(m)?.get_mut(k)?;
        if set {
            if mask & STATE != 0 {
                i.how = i.how & !states | cx.word(at + 12) & states;
            }
            if mask & KIND != 0 {
                i.how = i.how & !kinds | cx.word(at + 8) & kinds;
            }
            if mask & ID != 0 {
                i.id = cx.word(at + 16);
            }
            if mask & SUB != 0 {
                i.sub = cx.word(at + 20);
            }
            if mask & DATA != 0 {
                i.data = cx.word(at + 32);
            }
            if let Some(words) = words {
                i.text = words;
            }
        }
        Some(i.clone())
    });
    let Some(i) = got else {
        return said(cx, None);
    };
    if !set {
        if mask & STATE != 0 {
            cx.put(at + 12, &[i.how & states]);
        }
        if mask & ID != 0 {
            cx.put(at + 16, &[i.id]);
        }
        if mask & SUB != 0 {
            cx.put(at + 20, &[i.sub]);
        }
        if mask & DATA != 0 {
            cx.put(at + 32, &[i.data]);
        }
        if mask & KIND != 0 {
            cx.put(at + 8, &[i.how & kinds]);
            let (to, room) = (cx.word(at + 36), cx.word(at + 40));
            cx.put_wide(to, room as usize, &i.text);
            cx.put(at + 40, &[i.text.len() as u32]);
        }
    }
    1
}

// ---- in the program's file ----

/// `LoadMenuW`: a module, a name.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn load(cx: &Cx<'_>) -> u64 {
    u64::from(load_from(cx, cx.n(0), cx.n(1)))
}

/// The menu `name` of `module`; 0: there is none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn load_from(cx: &Cx<'_>, module: u32, name: u32) -> u32 {
    const MENUS: u32 = 4;
    let Some((at, len)) = res::place(cx, module, MENUS, name) else {
        cx.m.error(BAD_MENU);
        return 0;
    };
    let mut r = Lines {
        cx,
        from: at,
        at: at + 4 + u32::from(cx.half(at + 2)),
        end: at + len,
        longer: cx.half(at) == 1,
        left: 512,
    };
    r.menu(0)
}

/// A menu's lines in the program's file, one after another.
struct Lines<'a, 'b> {
    cx: &'a Cx<'b>,
    from: u32,
    at: u32,
    end: u32,
    /// The newer kind (`MENUEX`).
    longer: bool,
    /// No more than these in all, whatever the file says.
    left: u32,
}

impl Lines<'_, '_> {
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn half(&mut self) -> u32 {
        let v = self.cx.half(self.at);
        self.at += 2;
        v.into()
    }
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn word(&mut self) -> u32 {
        self.half() | self.half() << 16
    }
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn even(&mut self) {
        self.at = self.from + (self.at - self.from).next_multiple_of(4);
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn menu(&mut self, deep: u32) -> u32 {
        const LAST: u32 = MF_END;
        let mut items = Vec::new();
        while self.at + 4 <= self.end && self.left != 0 && deep < 16 {
            self.left -= 1;
            let (how, id, opens, last);
            if self.longer {
                self.even();
                let (kind, state) = (self.word(), self.word());
                id = self.word();
                let more = self.half();
                (opens, last) = (more & 1 != 0, more & LAST != 0);
                how = kind & (MF_SEPARATOR | MF_RADIO)
                    | state & (MF_GRAYED | MF_DISABLED | MF_CHECKED);
            } else {
                let f = self.half();
                (opens, last) = (f & MF_POPUP != 0, f & LAST != 0);
                id = if opens { 0 } else { self.half() };
                how = f & (MF_GRAYED | MF_DISABLED | MF_CHECKED);
            }
            let text = self.cx.wide(self.at);
            self.at += 2 * (text.len() as u32 + 1);
            // (a line across is one with no words, that says nothing)
            let across = !opens && id == 0 && text.is_empty();
            if self.longer && opens {
                self.even();
                self.at += 4;
            }
            let sub = if opens { self.menu(deep + 1) } else { 0 };
            items.push(Item {
                how: how | if across { MF_SEPARATOR } else { 0 },
                id,
                sub,
                data: 0,
                text,
            });
            if last {
                break;
            }
        }
        desk(self.cx, |d| d.menus.open(items))
    }
}

// ---- the bar ----

/// How high the bar is, and a line of a list.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn high(cx: &Cx<'_>) -> (i32, i32) {
    let line = gdi::units(cx, 0).1;
    (line + line / 2 + 6, line + line / 4 + 2)
}

/// `SHCreateMenuBar`: `SHMENUBARINFO`: its length, the program's window,
/// how, which menu or buttons, whose, two of pictures, then the bar for the
/// answer.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn bar(cx: &Cx<'_>) -> u64 {
    const EMPTY: u32 = 1;
    const HIDDEN: u32 = 2;
    const A_MENU: u32 = 0x10;
    const NO_MENU: u32 = 0xFFFF;
    const BUTTONS: u32 = 10;
    const ENABLED: u32 = 4;
    let at = cx.n(0);
    let [_, owner, how, id, module, ..] = cx.words::<8>(at);
    let mut buttons = Vec::new();
    let mut menu = 0;
    if how & EMPTY == 0 {
        let list = if how & A_MENU == 0 {
            res::place(cx, module, BUTTONS, id)
        } else {
            None
        };
        if let Some((at, len)) = list {
            // (which menu, how many; each a picture, what it says, its
            // state, its kind, its words' number, a word, which list)
            menu = load_from(cx, module, u32::from(cx.half(at)));
            let n = u32::from(cx.half(at + 2)).min(len.saturating_sub(4) / 14);
            for k in 0..n {
                let h = |i: u32| u32::from(cx.half(at + 4 + 14 * k + 2 * i));
                let which = h(6);
                let sub = desk(cx, |d| {
                    let m = d.menus.get(menu)?;
                    (which != NO_MENU).then(|| m.get(which as usize).map(|i| i.sub))?
                });
                buttons.push(Item {
                    how: if h(2) & ENABLED == 0 { MF_GRAYED } else { 0 },
                    id: h(1),
                    sub: sub.unwrap_or(0),
                    data: 0,
                    text: res::words(cx, module, h(4)),
                });
            }
        } else {
            menu = load_from(cx, module, id);
            if menu == 0 {
                return 0;
            }
            buttons = desk(cx, |d| d.menus.get(menu).cloned()).unwrap_or_default();
        }
    }
    let s = gdi::screen(cx);
    let h = high(cx).0;
    let place = [0, s.h - h, s.w, h].map(i32::cast_unsigned);
    let [x, y, w, t] = place;
    let made = user::make(cx, [0, BAR_CLASS, 0, 0, x, y, w, t, owner, 0, module, 0]);
    if made == 0 {
        return 0;
    }
    let buttons = laid(cx, buttons);
    desk(cx, |d| d.menus.bars.push((made, owner, menu, buttons)));
    if how & HIDDEN == 0 {
        // (over its program's window; the keys stay where they are)
        desk(cx, |d| {
            d.windows.restack(made, 0);
            d.windows.show(made, true);
        });
    }
    cx.put(at + 28, &[made]);
    1
}

/// Each button's place along the bar: as wide as its words.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn laid(cx: &Cx<'_>, items: Vec<Item>) -> Vec<Button> {
    let dc = gdi::open_window(cx, 0);
    gdi::ready(cx, dc, 0, INK);
    let mut x = 2;
    let all = items
        .into_iter()
        .map(|item| {
            let from = x;
            x += gdi::text_wide(cx, dc, &item.text, 0) + 12;
            Button { item, from, to: x }
        })
        .collect();
    gdi::close(cx, dc);
    all
}

/// The bar over window `h`: `SHFindMenuBar`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn bar_of(cx: &Cx<'_>, h: u32) -> u32 {
    desk(cx, |d| {
        let live = |b: &&(u32, u32, u32, Vec<Button>)| b.1 == h && d.windows.get(b.0).is_some();
        d.menus.bars.iter().rev().find(live).map_or(0, |b| b.0)
    })
}

/// Our windows' function: a bar's, and an open list's.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn answer(cx: &Cx<'_>, list: bool, what: [u32; 4]) -> u32 {
    let [h, message, w, l] = what;
    if list {
        // (the loop that has it open paints it: `track`)
        return if message == WM_PAINT {
            let _ = desk(cx, |d| d.windows.paint(h));
            0
        } else {
            user::default(cx, what)
        };
    }
    let found = desk(cx, |d| d.menus.bars.iter().find(|b| b.0 == h).cloned());
    let Some((_, owner, menu, buttons)) = found else {
        return user::default(cx, what);
    };
    match message {
        WM_PAINT => {
            let _ = desk(cx, |d| d.windows.paint(h));
            draw_bar(cx, h, &buttons, None);
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let x = i32::from(l as u16 as i16);
            let at = buttons.iter().position(|b| (b.from..b.to).contains(&x));
            if let Some(k) = at.filter(|&k| buttons[k].item.how & MF_GRAYED == 0) {
                press(cx, h, owner, &buttons, k);
            }
            0
        }
        // (`TB_ENABLEBUTTON`; `SHCMBM_GETSUBMENU`, `_GETMENU`; the keys a
        // program asks to have are its own here)
        0x0401 => {
            desk(cx, |d| {
                let b = d.menus.bars.iter_mut().find(|b| b.0 == h)?;
                let i = &mut b.3.iter_mut().find(|b| b.item.id == w)?.item;
                i.how = if l & 0xFFFF == 0 { MF_GRAYED } else { 0 };
                d.windows.invalidate(h, None, true);
                Some(())
            });
            1
        }
        0x0591 => {
            let is = |b: &&Button| b.item.id == l;
            buttons.iter().find(is).map_or(0, |b| b.item.sub)
        }
        0x0592 => menu,
        WM_SETTINGS.. => 0,
        _ => user::default(cx, what),
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn draw_bar(cx: &Cx<'_>, h: u32, buttons: &[Button], held: Option<usize>) {
    let Some(r) = desk(cx, |d| d.windows.client(h)) else {
        return;
    };
    let dc = gdi::open_window(cx, h);
    gdi::put_box(cx, dc, r, FACE);
    gdi::put_box(cx, dc, Rect::new(r.l, r.t, r.r, r.t + 1), INK);
    for (k, b) in buttons.iter().enumerate() {
        let at = Rect::new(b.from, r.t + 1, b.to, r.b);
        let on = held == Some(k);
        if on {
            gdi::put_box(cx, dc, at, CHOSEN);
        }
        let grey = b.item.how & MF_GRAYED != 0;
        gdi::ready(
            cx,
            dc,
            0,
            if on {
                WHITE
            } else if grey {
                GREY
            } else {
                INK
            },
        );
        gdi::put_text(cx, dc, &b.item.text, at, IN_THE_MIDDLE | ACROSS);
    }
    gdi::close(cx, dc);
}

/// `DrawText`'s: in the middle down on one line; across; at the right.
const IN_THE_MIDDLE: u32 = 0x24;
const ACROSS: u32 = 1;

/// Button `k` of bar `h` was tapped: said to the program, or its list opened
/// above it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn press(cx: &Cx<'_>, h: u32, owner: u32, buttons: &[Button], k: usize) {
    let b = &buttons[k];
    if b.item.sub == 0 {
        user::post(cx, owner, WM_COMMAND, b.item.id & 0xFFFF, h);
        return;
    }
    draw_bar(cx, h, buttons, Some(k));
    let top = desk(cx, |d| d.windows.place(h)).map_or(0, |p| p.0.t);
    let id = open(cx, b.item.sub, owner, (b.from, top), true);
    desk(cx, |d| d.windows.invalidate(h, None, true));
    if id != 0 {
        user::post(cx, owner, WM_COMMAND, id & 0xFFFF, 0);
    }
}

// ---- a list, open ----

/// `TrackPopupMenuEx`: a menu, how, where, whose window.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn track(cx: &Cx<'_>) -> u64 {
    const FROM_ITS_FOOT: u32 = 0x20;
    const ONLY_SAY: u32 = 0x100;
    let [menu, how, x, y, owner] = cx.words::<5>(cx.at(0));
    let at = (x.cast_signed(), y.cast_signed());
    let id = open(cx, menu, owner, at, how & FROM_ITS_FOOT != 0);
    if how & ONLY_SAY != 0 {
        return id.into();
    }
    if id != 0 {
        user::post(cx, owner, WM_COMMAND, id & 0xFFFF, 0);
    }
    1
}

/// The list `menu` up at `at` (its foot there, if `up`) until a line is
/// chosen: what that says; 0: none was.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn open(cx: &Cx<'_>, menu: u32, owner: u32, at: (i32, i32), up: bool) -> u32 {
    user::send(cx, owner, WM_ENTERMENULOOP, 1, 0);
    let had = desk(cx, |d| d.capture);
    let (id, _) = choose(cx, menu, owner, at, up, 0);
    desk(cx, |d| d.capture = had);
    user::send(cx, owner, WM_EXITMENULOOP, 1, 0);
    id
}

/// Where the stylus is on a list, or what a key does there.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn line_at(items: &[Item], line: i32, w: i32, (x, y): (i32, i32)) -> Option<usize> {
    let mut top = 1;
    for (k, i) in items.iter().enumerate() {
        let h = tall(i, line);
        if (0..w).contains(&x) && (top..top + h).contains(&y) {
            return Some(k);
        }
        top += h;
    }
    None
}

const fn tall(i: &Item, line: i32) -> i32 {
    if i.how & MF_SEPARATOR == 0 {
        line
    } else {
        line / 3
    }
}

/// A list and those it opens: what was chosen, and whether to go back to the
/// one before (false: all of them close).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn choose(
    cx: &Cx<'_>,
    menu: u32,
    owner: u32,
    (x, y): (i32, i32),
    up: bool,
    deep: u32,
) -> (u32, bool) {
    user::send(cx, owner, WM_INITMENUPOPUP, menu, 0);
    let items = desk(cx, |d| d.menus.get(menu).cloned()).unwrap_or_default();
    if items.is_empty() || deep > 8 {
        return (0, true);
    }
    let line = high(cx).1;
    let dc = gdi::open_window(cx, 0);
    gdi::ready(cx, dc, 0, INK);
    let wide = items.iter().map(|i| gdi::text_wide(cx, dc, &i.text, 0));
    let w = wide.max().unwrap_or(0) + 3 * line;
    gdi::close(cx, dc);
    let h = items.iter().map(|i| tall(i, line)).sum::<i32>() + 2;
    let s = gdi::screen(cx);
    let left = x.min(s.w - w).max(0);
    let top = if up { y - h } else { y }.min(s.h - h).max(0);
    let place = [left, top, w, h].map(i32::cast_unsigned);
    let [px, py, pw, ph] = place;
    let own = user::make(cx, [0, LIST_CLASS, 0, 0, px, py, pw, ph, owner, 0, 0, 0]);
    if own == 0 {
        return (0, false);
    }
    desk(cx, |d| {
        d.windows.restack(own, 0);
        d.windows.show(own, true);
        d.capture = own;
    });
    let can = |k: usize| items[k].how & (MF_SEPARATOR | MF_GRAYED) == 0;
    let me = cx.m.thread();
    let mut on: Option<usize> = None;
    let mut drawn = false;
    let mut touched = deep != 0;
    let got = loop {
        if !drawn {
            draw_list(cx, own, &items, line, on);
            drawn = true;
        }
        user::look(cx);
        let Some(m) = user::next_any(cx) else {
            gdi::show(cx);
            cx.m.nap(user::LOOK);
            continue;
        };
        // (what opens or is said when line `k` is chosen)
        let mut chosen = None;
        match m.message {
            WM_QUIT => {
                desk(cx, |d| d.queue(me).quit(m.w));
                break (0, false);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEMOVE | WM_LBUTTONUP => {
                let at = (
                    i32::from(m.l as u16 as i16),
                    i32::from((m.l >> 16) as u16 as i16),
                );
                let k = line_at(&items, line, w, at).filter(|&k| can(k));
                let inside = (0..w).contains(&at.0) && (0..h).contains(&at.1);
                let down = matches!(m.message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK);
                if down && !inside {
                    break (0, deep != 0);
                }
                touched |= down || inside;
                if k != on && (k.is_some() || inside) {
                    (on, drawn) = (k, false);
                }
                // (the lift of the tap that opened it chooses nothing)
                if m.message == WM_LBUTTONUP && touched {
                    chosen = k;
                }
            }
            WM_KEYDOWN => match m.w {
                0x26 | 0x28 => {
                    let n = items.len();
                    let by = if m.w == 0x28 { 1 } else { n - 1 };
                    let from = on.unwrap_or(if by == 1 { n - 1 } else { 0 });
                    let mut turns = (1..=n).map(|t| (from + t * by) % n);
                    (on, drawn) = (turns.find(|&k| can(k)), false);
                }
                0x27 => chosen = on.filter(|&k| items[k].sub != 0),
                0x0D => chosen = on,
                0x1B | 0x25 => break (0, true),
                _ => {}
            },
            _ if m.window == own => {
                user::hand(cx, &m);
                drawn = false;
            }
            _ => user::hand(cx, &m),
        }
        if let Some(k) = chosen {
            let i = &items[k];
            if i.sub == 0 {
                break (i.id, false);
            }
            let down: i32 = items[..k].iter().map(|i| tall(i, line)).sum();
            let beside = (left + w - line, top + down);
            let (id, back) = choose(cx, i.sub, owner, beside, false, deep + 1);
            desk(cx, |d| d.capture = own);
            if !back {
                break (id, false);
            }
            drawn = false;
        }
        if desk(cx, |d| d.windows.get(own).is_none()) {
            break (0, false);
        }
    };
    user::destroy(cx, own);
    got
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn draw_list(cx: &Cx<'_>, h: u32, items: &[Item], line: i32, on: Option<usize>) {
    let Some(r) = desk(cx, |d| d.windows.client(h)) else {
        return;
    };
    let dc = gdi::open_window(cx, h);
    gdi::put_box(cx, dc, r, WHITE);
    let mut top = 1;
    for (k, i) in items.iter().enumerate() {
        let end = top + tall(i, line);
        let at = Rect::new(1, top, r.r - 1, end);
        top = end;
        if i.how & MF_SEPARATOR != 0 {
            let y = at.t.midpoint(at.b);
            gdi::put_box(cx, dc, Rect::new(at.l + 2, y, at.r - 2, y + 1), GREY);
            continue;
        }
        let chosen = on == Some(k);
        if chosen {
            gdi::put_box(cx, dc, at, CHOSEN);
        }
        let ink = if i.how & MF_GRAYED != 0 {
            GREY
        } else if chosen {
            WHITE
        } else {
            INK
        };
        gdi::ready(cx, dc, 0, ink);
        let words = Rect::new(at.l + line, at.t, at.r - line, at.b);
        gdi::put_text(cx, dc, &i.text, words, IN_THE_MIDDLE);
        if i.how & MF_CHECKED != 0 {
            let q = line / 4;
            let mark = Rect::new(at.l + q, at.t + q, at.l + line - q, at.b - q);
            if i.how & MF_RADIO != 0 {
                gdi::put_round(cx, dc, dialog::shrunk(mark, q / 2), ink);
            } else {
                dialog::tick(cx, dc, mark, ink);
            }
        }
        if i.sub != 0 {
            // (an arrow, a row at a time)
            let q = line / 4;
            let (x, y) = (at.r - line / 2, at.t.midpoint(at.b));
            for d in 0..q {
                let row = Rect::new(x + d, y - q + d + 1, x + d + 1, y + q - d);
                gdi::put_box(cx, dc, row, ink);
            }
        }
    }
    gdi::put_edge(cx, dc, r, INK);
    gdi::close(cx, dc);
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "CreateMenu" => create,
    "CreatePopupMenu" => create,
    "LoadMenuW" => load,
    "DestroyMenu" => |c| { let done = desk(c, |d| d.menus.close(c.n(0))); said(c, done.then_some(())) },
    "AppendMenuW" => |c| insert(c, None, c.words(c.at(1))),
    "InsertMenuW" => |c| insert(c, Some((c.n(1), c.n(2))), c.words(c.at(2))),
    "DeleteMenu" => |c| remove(c, true),
    "RemoveMenu" => |c| remove(c, false),
    "EnableMenuItem" => |c| mark(c, MF_GRAYED | MF_DISABLED),
    "CheckMenuItem" => |c| mark(c, MF_CHECKED),
    "CheckMenuRadioItem" => mark_one,
    "GetSubMenu" => sub,
    "GetMenuItemInfoW" => |c| info(c, false),
    "SetMenuItemInfoW" => |c| info(c, true),
    "TrackPopupMenuEx" => track,
    "DrawMenuBar" => |_| 1,
});

/// The shell's part: the bar.
pub mod shell {
    use super::super::library;

    library!(small rp_ce_api::Dll::Aygshell, LIST, FUNS, 0, {
        "SHCreateMenuBar" => super::bar,
        "SHFindMenuBar" => |c| u64::from(super::bar_of(c, c.n(0))),
        // (a list held open by a long touch: none is, so a tap is a tap)
        "SHRecognizeGesture" => |_| 0,
    });
}

#[cfg(test)]
mod tests;
