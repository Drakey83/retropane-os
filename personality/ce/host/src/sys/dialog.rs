//! Dialogs, and the buttons, texts and edit boxes in them: what Windows
//! Mobile draws for a program, as the program's designer laid it out
//! (ADR-0043: an old program looks as it was made).
//!
//! Rule 0. On Windows Mobile a dialog of ten controls is eleven windows of
//! another process: each made, asked, told and painted by calls into the
//! kernel. Here a control is a window in the program's own memory whose
//! function is one of ours ([`ours`]), so a dialog is made and painted with
//! no process in between, and it costs nothing while none is up. A program
//! may still put a function of its own over a control's
//! (`SetWindowLong`), and call ours from it.
//!
//! Lists and combo boxes are [`super::lists`]'. Not here yet: scroll bars
//! alone, which stand empty with an edge round them; and a keyboard on the
//! screen to type into an edit box.

use alloc::vec::Vec;

use rp_ce_api::Dll;

use super::desk::{Class, desk};
use super::draw::Font;
use super::{Cx, gdi, library, user};
use crate::queue::{Message, WM_MOUSEMOVE, WM_PAINT, WM_QUIT};
use crate::windows::{Rect, WS_CHILD, WS_DISABLED, WS_VISIBLE};

const WM_DESTROY: u32 = 0x0002;
const WM_ACTIVATE: u32 = 0x0006;
const WM_SETFOCUS: u32 = 0x0007;
const WM_KILLFOCUS: u32 = 0x0008;
const WM_ENABLE: u32 = 0x000A;
const WM_SETTEXT: u32 = 0x000C;
const WM_GETTEXT: u32 = 0x000D;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_DRAWITEM: u32 = 0x002B;
const WM_SETFONT: u32 = 0x0030;
const WM_GETFONT: u32 = 0x0031;
const WM_GETDLGCODE: u32 = 0x0087;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_CHAR: u32 = 0x0102;
const WM_INITDIALOG: u32 = 0x0110;
const WM_COMMAND: u32 = 0x0111;
/// `WM_CTLCOLOREDIT`, `...BTN`, `...DLG`, `...STATIC`.
const OF_EDIT: u32 = 0x0133;
const OF_BUTTON: u32 = 0x0135;
const OF_DIALOG: u32 = 0x0136;
const OF_STATIC: u32 = 0x0138;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const DM_GETDEFID: u32 = 0x0400;
const DM_SETDEFID: u32 = 0x0401;

const WS_CAPTION: u32 = 0x00C0_0000;
const WS_BORDER: u32 = 0x0080_0000;
const WS_GROUP: u32 = 0x0002_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const DS_ABSOLUTE: u32 = 0x01;
const DS_SETFONT: u32 = 0x40;
const DS_CENTER: u32 = 0x0800;

const RETURN: u32 = 0x0D;
const ACTION: u32 = 0x86;
const TAB: u32 = 0x09;
const ESCAPE: u32 = 0x1B;
const SPACE: u32 = 0x20;
const LEFT: u32 = 0x25;
const DOWN: u32 = 0x28;

const OK: u32 = 1;
const CANCEL: u32 = 2;

/// Our own functions' addresses: no program's code lies there.
const OURS: u32 = 0xCE01_0000;
const DIALOG: u32 = OURS;
const BUTTON: u32 = OURS + 1;
const EDIT: u32 = OURS + 2;
const STATIC: u32 = OURS + 3;
/// One we can't do yet: an empty box.
const EMPTY: u32 = OURS + 4;
/// A menu's bar, and an open list of one ([`super::menu`]).
const MENU_BAR: u32 = OURS + 5;
const MENU_LIST: u32 = OURS + 6;
/// A list box and a combo box ([`super::lists`]).
const LIST_BOX: u32 = OURS + 7;
const COMBO: u32 = OURS + 8;

/// A window's own bytes. A dialog's first three are Windows' own places
/// (`DWL_MSGRESULT`, `DWL_DLGPROC`, `DWL_USER`), which programs reach by
/// `GetWindowLong`.
const RESULT: usize = 0;
const PROC: usize = 4;
const FONT: usize = 12;
const ENDED: usize = 16;
const CODE: usize = 20;
const DEFAULT: usize = 24;
/// What had the keys when another window came in front.
const HAD: usize = 28;
/// A control's: whether it is ticked, and held down; how much may be typed.
const TICKED: usize = 0;
const HELD: usize = 4;
const MOST: usize = 16;
/// A `STATIC`'s bitmap, and whether it is ours to end.
const PICTURE: usize = 20;
const OURS_TO_END: usize = 24;
/// There is an "ok" in its bar (`SHInitDialog`).
const DONE: usize = 32;
const OWN: u32 = 36;

const WHITE: u32 = 0xFF_FFFF;
const GREY: u32 = 0x80_8080;
const FACE: u32 = 0xE0_E0E0;
/// The bar with a dialog's name, and how dark a button's edge is.
const BAR: u32 = 0x80_0000;

/// The system's own classes, by the numbers a dialog's template has them.
const CLASSES: [(&str, u32, u32); 9] = [
    ("button", 0x80, BUTTON),
    ("edit", 0x81, EDIT),
    ("static", 0x82, STATIC),
    ("listbox", 0x83, LIST_BOX),
    ("scrollbar", 0x84, EMPTY),
    ("combobox", 0x85, COMBO),
    ("dialog", 0x8002, DIALOG),
    ("menu_worker", 0x8003, MENU_BAR),
    ("menu", 0x8004, MENU_LIST),
];

/// The class a program names that is the system's: by its number, or its
/// name in small letters.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn class(number: u32, name: &[u16]) -> Option<Class> {
    let (own, _, function) = CLASSES.into_iter().find(|(own, n, _)| {
        *n == number || (!name.is_empty() && own.encode_utf16().eq(name.iter().copied()))
    })?;
    const TWICE: u32 = 8;
    Some(Class {
        style: TWICE,
        function,
        extra: OWN,
        module: 0,
        back: 0,
        name: own.encode_utf16().collect(),
    })
}

/// Whether `function` is one of ours, for [`answer`].
pub const fn ours(function: u32) -> bool {
    function >> 16 == OURS >> 16
}

/// A message for a window whose function is ours.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn answer(cx: &Cx<'_>, function: u32, what: [u32; 4]) -> u32 {
    match function {
        DIALOG => dialog(cx, what),
        BUTTON => button(cx, what),
        EDIT => edit(cx, what),
        STATIC => text(cx, what),
        MENU_BAR => super::menu::answer(cx, false, what),
        MENU_LIST => super::menu::answer(cx, true, what),
        LIST_BOX => super::lists::list(cx, what),
        COMBO => super::lists::combo(cx, what),
        _ => empty(cx, what),
    }
}

/// The word kept at `at` in a dialog or a control.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn get(cx: &Cx<'_>, h: u32, at: usize) -> u32 {
    desk(cx, |d| {
        let own = &d.words.iter().find(|o| o.0 == h)?.2;
        let b = own.get(at..at + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    })
    .unwrap_or(0)
}

/// [`get`]'s word changed.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn set(cx: &Cx<'_>, h: u32, at: usize, v: u32) {
    desk(cx, |d| {
        let own = d.words.iter_mut().find(|o| o.0 == h);
        if let Some(b) = own.and_then(|o| o.2.get_mut(at..at + 4)) {
            b.copy_from_slice(&v.to_le_bytes());
        }
    });
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn there(cx: &Cx<'_>, h: u32) -> bool {
    desk(cx, |d| d.windows.get(h).is_some())
}

/// A window's parent, style and number.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn about(cx: &Cx<'_>, h: u32) -> (u32, u32, u32) {
    let w = desk(cx, |d| d.windows.get(h).copied()).unwrap_or_default();
    (w.parent, w.style, w.id)
}

/// All of `h` to be drawn again.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn again(cx: &Cx<'_>, h: u32) {
    desk(cx, |d| d.windows.invalidate(h, None, true));
}

/// The windows right in `h`, in the order they were made.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn inside(cx: &Cx<'_>, h: u32) -> Vec<u32> {
    let mut all: Vec<u32> = desk(cx, |d| d.windows.inside(h).collect());
    all.reverse();
    all
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn item(cx: &Cx<'_>, h: u32, id: u32) -> u32 {
    let all = inside(cx, h);
    let is = |&c: &u32| about(cx, c).2 == id;
    all.into_iter().find(is).unwrap_or(0)
}

/// The control says to its dialog what was done to it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn tell(cx: &Cx<'_>, h: u32, what: u32) {
    let (parent, _, id) = about(cx, h);
    if parent != 0 {
        user::send(cx, parent, WM_COMMAND, id & 0xFFFF | what << 16, h);
    }
}

// ---- a template ----

/// Reads a template's halves one after another.
struct Reader<'a, 'b> {
    cx: &'a Cx<'b>,
    at: u32,
}

impl Reader<'_, '_> {
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn half(&mut self) -> u16 {
        let v = self.cx.half(self.at);
        self.at += 2;
        v
    }
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn word(&mut self) -> u32 {
        let low = u32::from(self.half());
        low | u32::from(self.half()) << 16
    }
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn place(&mut self) -> [i32; 4] {
        core::array::from_fn(|_| i32::from(self.half().cast_signed()))
    }
    /// A number, or where letters start (0: none).
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn name(&mut self) -> u32 {
        match self.cx.half(self.at) {
            0 => {
                self.at += 2;
                0
            }
            0xFFFF => {
                self.at += 2;
                u32::from(self.half())
            }
            _ => {
                let from = self.at;
                self.at += 2 * (self.cx.wide(from).len() as u32 + 1);
                from
            }
        }
    }
}

/// `v` units of a dialog, `of` to a letter's `side`.
const fn units(v: i32, side: i32, of: i32) -> i32 {
    (v * side + of / 2) / of
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn scaled([x, y, w, h]: [i32; 4], (bx, by): (i32, i32)) -> [i32; 4] {
    [
        units(x, bx, 4),
        units(y, by, 8),
        units(w, bx, 4),
        units(h, by, 8),
    ]
}

/// The dialog template `at` says, made: its window, 0 if there can be none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn make(cx: &Cx<'_>, module: u32, at: u32, owner: u32, function: u32, given: u32) -> u32 {
    let mut r = Reader { cx, at };
    let (style, ex) = (r.word(), r.word());
    // (`DLGTEMPLATEEX`, desktop Windows' own, starts with this)
    if at == 0 || style == 0xFFFF_0001 {
        return 0;
    }
    let count = r.half();
    let place = r.place();
    // (a test build says what a program's own dialog is made of)
    let tell = |what: &str, n: u32| {
        if option_env!("RP_CE_MODEL").is_some() {
            cx.m.note(what, n);
        }
    };
    tell("a dialog, its style", style);
    tell("  its parts", count.into());
    let _menu = r.name();
    let class = r.name();
    // (a number is no name)
    let title = Some(r.name()).filter(|t| t >> 16 != 0).unwrap_or(0);
    let whole = gdi::screen(cx);
    let font = if style & DS_SETFONT != 0 {
        let points = i32::from(r.half());
        r.name();
        // (96 dots an inch on the small screen, 192 on the large)
        let dots = if whole.w > 240 { 192 } else { 96 };
        gdi::keep_font(
            cx,
            Font {
                height: -((points * dots + 36) / 72),
                ..Font::default()
            },
        )
    } else {
        0
    };
    let side = gdi::units(cx, font);
    let [x, y, w, h] = scaled(place, side);
    let named = style & WS_CAPTION == WS_CAPTION && style & WS_CHILD == 0;
    let edge = i32::from(style & WS_BORDER != 0);
    let top = if named { edge + bar(cx) } else { edge };
    let (w, h) = (w + 2 * edge, h + top + edge);
    let (x, y) = if style & WS_CHILD != 0 {
        (x, y)
    } else {
        let (sw, sh) = (whole.w, whole.h);
        let from = desk(cx, |d| d.windows.place(owner).map(|p| p.1));
        let from = from
            .filter(|_| style & DS_ABSOLUTE == 0)
            .unwrap_or_default();
        let (x, y) = if style & DS_CENTER != 0 {
            ((sw - w) / 2, (sh - h) / 2)
        } else {
            (x + from.l, y + from.t)
        };
        // (all of it on the screen, where it fits)
        (x.min(sw - w).max(0), y.min(sh - h).max(0))
    };
    let parent = owner;
    let class = if class == 0 { 0x8002 } else { class };
    let [x, y, w, h] = [x, y, w, h].map(i32::cast_unsigned);
    let made = user::make(
        cx,
        [
            ex,
            class,
            title,
            style & !WS_VISIBLE,
            x,
            y,
            w,
            h,
            parent,
            0,
            module,
            0,
        ],
    );
    if made == 0 {
        gdi::drop_font(cx, font);
        return 0;
    }
    if named {
        desk(cx, |d| {
            if let Some(w) = d.windows.get_mut(made) {
                w.edge = Rect::new(edge, top, edge, edge);
            }
        });
    }
    // (a class of the program's own may keep less for us)
    desk(cx, |d| {
        if let Some(own) = d.words.iter_mut().find(|o| o.0 == made) {
            own.2.resize(own.2.len().max(OWN as usize), 0);
        }
    });
    set(cx, made, FONT, font);
    set(cx, made, PROC, function);
    for _ in 0..count {
        r.at = r.at.next_multiple_of(4);
        let (style, ex) = (r.word(), r.word());
        let place = r.place();
        let id = u32::from(r.half());
        let (class, title) = (r.name(), r.name());
        tell("  a part's class", class);
        tell("  its style", style);
        tell("  its title or picture", title);
        let extra = u32::from(r.half());
        // (data for the control itself: none of ours reads any)
        r.at += extra;
        let [x, y, w, h] = scaled(place, side).map(i32::cast_unsigned);
        // (a picture's number is no name)
        let (number, title) = if title >> 16 == 0 {
            (title, 0)
        } else {
            (0, title)
        };
        let c = user::make(
            cx,
            [
                ex,
                class,
                title,
                style | WS_CHILD,
                x,
                y,
                w,
                h,
                made,
                id,
                module,
                0,
            ],
        );
        if c != 0 {
            user::send(cx, c, WM_SETFONT, font, 0);
            let is_static = desk(cx, |d| {
                d.windows.get(c).is_some_and(|w| w.function == STATIC)
            });
            if number != 0 && is_static && style & 0x1F == OF_BITMAP {
                set(cx, c, PICTURE, super::res::bitmap_of(cx, module, number));
                set(cx, c, OURS_TO_END, 1);
            }
        }
        if style & 15 == 1
            && desk(cx, |d| {
                d.windows.get(c).is_some_and(|w| w.function == BUTTON)
            })
        {
            set(cx, made, DEFAULT, id);
        }
        if !there(cx, made) {
            return 0;
        }
    }
    let first = next(cx, made, 0, false);
    // (0: the program chose for itself which has the keys)
    if user::send(cx, made, WM_INITDIALOG, first, given) != 0 && first != 0 {
        set(cx, made, HAD, first);
    }
    if there(cx, made) { made } else { 0 }
}

/// How high a dialog's name's bar is.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn bar(cx: &Cx<'_>) -> i32 {
    gdi::units(cx, 0).1 + 6
}

/// The next (`back`: the one before) of `h`'s controls after `from` that
/// takes the keys; 0: none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn next(cx: &Cx<'_>, h: u32, from: u32, back: bool) -> u32 {
    let mut all = inside(cx, h);
    if back {
        all.reverse();
    }
    let at = all.iter().position(|&c| c == from).map_or(0, |k| k + 1);
    let takes = |&c: &u32| {
        let style = about(cx, c).1;
        style & (WS_TABSTOP | WS_VISIBLE | WS_DISABLED) == WS_TABSTOP | WS_VISIBLE
    };
    let (before, after) = all.split_at(at);
    after.iter().chain(before).copied().find(takes).unwrap_or(0)
}

// ---- a dialog ----

/// `DialogBoxIndirectParamW`: up until the program ends it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn dialog_box(cx: &Cx<'_>) -> u64 {
    const FAILED: u64 = 0xFFFF_FFFF;
    let [module, at, owner, function] = cx.words::<4>(cx.at(0));
    let h = make(cx, module, at, owner, function, cx.n(4));
    if h == 0 {
        return FAILED;
    }
    let owner = desk(cx, |d| d.windows.top_of(owner));
    // (its owner can't be touched meanwhile)
    let was_on = owner != 0 && about(cx, owner).1 & WS_DISABLED == 0;
    if was_on {
        user::turn(cx, owner, false);
    }
    if get(cx, h, ENDED) == 0 {
        user::show(cx, h, true);
    }
    let me = cx.m.thread();
    while there(cx, h) && get(cx, h, ENDED) == 0 {
        user::look(cx);
        match user::next_any(cx) {
            Some(m) if m.message == WM_QUIT => {
                // (the program's own loop is to see it)
                desk(cx, |d| d.queue(me).quit(m.w));
                break;
            }
            Some(m) => {
                if !takes(cx, h, &m) {
                    user::say_letter(cx, [m.window, m.message, m.w, m.l]);
                    user::hand(cx, &m);
                }
            }
            None => {
                gdi::show(cx);
                cx.m.nap(user::LOOK);
            }
        }
    }
    let code = get(cx, h, CODE);
    if was_on {
        user::turn(cx, owner, true);
    }
    if there(cx, h) {
        user::destroy(cx, h);
    }
    if owner != 0 {
        user::activate(cx, owner);
    }
    u64::from(code)
}

/// `EndDialog`: it goes once its loop sees so.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn end(cx: &Cx<'_>) -> u64 {
    let (h, code) = (cx.n(0), cx.n(1));
    if !there(cx, h) {
        return 0;
    }
    set(cx, h, CODE, code);
    set(cx, h, ENDED, 1);
    user::show(cx, h, false);
    1
}

/// A dialog's own window function.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn dialog(cx: &Cx<'_>, what: [u32; 4]) -> u32 {
    let [h, message, w, l] = what;
    let function = get(cx, h, PROC);
    if function != 0 {
        set(cx, h, RESULT, 0);
        let said = user::run(cx, function, what);
        // (these say their answer itself, the rest whether it was taken)
        if message == WM_INITDIALOG || (0x0132..=OF_STATIC).contains(&message) {
            return said;
        }
        if said != 0 {
            return get(cx, h, RESULT);
        }
    }
    plain_dialog(cx, [h, message, w, l])
}

/// What a dialog does with a message its program leaves
/// (`DefDlgProcW`, for a class of the program's own).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn plain_dialog(cx: &Cx<'_>, [h, message, w, l]: [u32; 4]) -> u32 {
    match message {
        WM_ERASEBKGND => {
            let back = ground(cx, h, h, w, OF_DIALOG);
            gdi::wipe(cx, w, back);
            frame(cx, h);
            return 1;
        }
        WM_CLOSE => {
            let c = item(cx, h, CANCEL);
            if c == 0 || about(cx, c).1 & WS_DISABLED == 0 {
                user::post(cx, h, WM_COMMAND, CANCEL, c);
            }
            return 0;
        }
        // (the "ok" in the bar, over the inside)
        WM_LBUTTONDOWN if get(cx, h, DONE) != 0 => {
            let (x, y) = (
                i32::from(l as u16 as i16),
                i32::from((l >> 16) as u16 as i16),
            );
            let r = desk(cx, |d| d.windows.client(h)).unwrap_or_default();
            if y < 0 && x >= r.r - 2 * bar(cx) {
                user::post(cx, h, WM_COMMAND, OK, item(cx, h, OK));
            }
            return 0;
        }
        DM_GETDEFID => {
            const HAS: u32 = 0x534B_0000;
            let id = get(cx, h, DEFAULT);
            return if id == 0 { 0 } else { HAS | id };
        }
        DM_SETDEFID => {
            set(cx, h, DEFAULT, w);
            return 1;
        }
        WM_ACTIVATE if w & 0xFFFF != 0 => {
            // (the program may have chosen one before it was shown)
            if desk(cx, |d| d.focus != h && d.windows.is_in(d.focus, h)) {
                return 0;
            }
            let had = get(cx, h, HAD);
            let to = if there(cx, had) {
                had
            } else {
                next(cx, h, 0, false)
            };
            user::focus(cx, if to == 0 { h } else { to });
            return 0;
        }
        WM_ACTIVATE => {
            let has = desk(cx, |d| d.focus);
            if desk(cx, |d| d.windows.is_in(has, h)) {
                set(cx, h, HAD, has);
            }
            return 0;
        }
        WM_DESTROY => {
            let font = get(cx, h, FONT);
            set(cx, h, FONT, 0);
            gdi::drop_font(cx, font);
        }
        _ => {}
    }
    user::default(cx, [h, message, w, l])
}

/// The edge round a dialog and the bar with its name.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn frame(cx: &Cx<'_>, h: u32) {
    let Some((f, i)) = desk(cx, |d| d.windows.place(h)) else {
        return;
    };
    if f == i || about(cx, h).0 != 0 {
        return;
    }
    let dc = gdi::open_frame(cx, h);
    let e = i.l - f.l;
    if e > 0 {
        gdi::put_edge(cx, dc, Rect::new(0, 0, f.r - f.l, f.b - f.t), 0);
    }
    if i.t - f.t > 1 {
        let r = Rect::new(e, e, f.r - f.l - e, i.t - f.t);
        gdi::put_box(cx, dc, r, BAR);
        let bold = gdi::keep_font(
            cx,
            Font {
                weight: 700,
                ..Font::default()
            },
        );
        gdi::ready(cx, dc, bold, WHITE);
        let name = user::title(cx, h);
        gdi::put_text(
            cx,
            dc,
            &name,
            Rect::new(r.l + 4, r.t, r.r, r.b),
            MIDDLE | PLAIN,
        );
        if get(cx, h, DONE) != 0 {
            let ok = [0x6F, 0x6B];
            let at = Rect::new(r.r - 2 * bar(cx), r.t, r.r, r.b);
            gdi::put_box(cx, dc, at, BAR);
            gdi::put_edge(cx, dc, shrunk(at, 2), WHITE);
            gdi::put_text(cx, dc, &ok, at, MIDDLE | ACROSS);
        }
        gdi::drop_font(cx, bold);
    }
    gdi::close(cx, dc);
}

/// The thin edge round a control that asks for one.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn border(cx: &Cx<'_>, h: u32) {
    if about(cx, h).1 & WS_BORDER == 0 {
        return;
    }
    let Some((f, _)) = desk(cx, |d| d.windows.place(h)) else {
        return;
    };
    let dc = gdi::open_frame(cx, h);
    gdi::put_edge(cx, dc, Rect::new(0, 0, f.r - f.l, f.b - f.t), GREY);
    gdi::close(cx, dc);
}

/// `DrawText`'s words: in the middle across, in the middle down on one line,
/// broken into lines, and `&` as it is.
const ACROSS: u32 = 1;
const TO_RIGHT: u32 = 2;
/// `DT_SINGLELINE | DT_VCENTER`.
pub const MIDDLE: u32 = 0x24;
const BROKEN: u32 = 0x10;
/// `DT_NOPREFIX`: an `&` is an `&`.
pub const PLAIN: u32 = 0x800;

/// The brush behind control `h`, asked of `parent` as Windows asks; white, a
/// dialog's color on Windows Mobile, if it doesn't care.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn ground(cx: &Cx<'_>, parent: u32, h: u32, dc: u32, which: u32) -> u32 {
    const NO: u32 = 0xCD80_0000;
    let said = if parent == h {
        let function = get(cx, h, PROC);
        if function == 0 {
            0
        } else {
            user::run(cx, function, [h, which, dc, h])
        }
    } else {
        user::send(cx, parent, which, dc, h)
    };
    // (a program that only says "yes" names no brush)
    if said > 0xFF { said } else { NO }
}

/// Whether message `m` was the dialog's to take: the keys that go from
/// control to control, and those that press (`IsDialogMessage`).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn takes(cx: &Cx<'_>, h: u32, m: &Message) -> bool {
    const ALL_KEYS: u32 = 4;
    if m.window != h && !desk(cx, |d| d.windows.is_in(m.window, h)) {
        return false;
    }
    if m.message != WM_KEYDOWN {
        return m.message == WM_KEYUP && matches!(m.w, RETURN | ACTION | ESCAPE);
    }
    let at = desk(cx, |d| d.focus);
    let wants = if at == 0 || at == h {
        0
    } else {
        user::send(cx, at, WM_GETDLGCODE, m.w, 0)
    };
    if wants & ALL_KEYS != 0 {
        return false;
    }
    match m.w {
        TAB | LEFT..=DOWN => {
            // (Left and Right move in the text of an edit box)
            const ARROWS: u32 = 1;
            if wants & ARROWS != 0 && matches!(m.w, 0x25 | 0x27) {
                return false;
            }
            let to = next(cx, h, at, matches!(m.w, 0x25 | 0x26));
            if to != 0 {
                user::focus(cx, to);
            }
            true
        }
        RETURN => {
            if wants & 0x2000 != 0 {
                click(cx, at);
                return true;
            }
            let id = user::send(cx, h, DM_GETDEFID, 0, 0) & 0xFFFF;
            let id = if id == 0 { OK } else { id };
            let c = item(cx, h, id);
            if c == 0 || about(cx, c).1 & WS_DISABLED == 0 {
                user::send(cx, h, WM_COMMAND, id, c);
            }
            true
        }
        // (the action button's other key)
        ACTION => true,
        ESCAPE => {
            let c = item(cx, h, CANCEL);
            if c == 0 || about(cx, c).1 & WS_DISABLED == 0 {
                user::send(cx, h, WM_COMMAND, CANCEL, c);
            }
            true
        }
        _ => false,
    }
}

/// `IsDialogMessageW`: a dialog, a message.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn is_message(cx: &Cx<'_>) -> u64 {
    let h = cx.n(0);
    let [window, message, w, l, time] = cx.words::<5>(cx.n(1));
    if !there(cx, h) || (window != h && !desk(cx, |d| d.windows.is_in(window, h))) {
        return 0;
    }
    let m = Message {
        window,
        message,
        w,
        l,
        time,
        at: (0, 0),
    };
    if !takes(cx, h, &m) {
        user::say_letter(cx, [window, message, w, l]);
        user::hand(cx, &m);
    }
    1
}

// ---- the controls ----

/// What every control does alike; `None`: it is the control's own to answer.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn common(cx: &Cx<'_>, [h, message, w, _]: [u32; 4]) -> Option<u32> {
    match message {
        WM_SETFONT => {
            set(cx, h, FONT, w);
            again(cx, h);
        }
        WM_GETFONT => return Some(get(cx, h, FONT)),
        WM_ENABLE => again(cx, h),
        WM_ERASEBKGND => return Some(1),
        _ => return None,
    }
    Some(0)
}

/// The control painted by `f`: a context with its font and the color of its
/// letters, all of its inside, and the brush behind it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn paint(cx: &Cx<'_>, h: u32, which: u32, f: impl FnOnce(u32, Rect, u32)) {
    paint_as(cx, h, h, which, f);
}

/// The same of a window that shows control `of`'s: its font, its dialog.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn paint_as(cx: &Cx<'_>, h: u32, of: u32, which: u32, f: impl FnOnce(u32, Rect, u32)) {
    let _ = desk(cx, |d| d.windows.paint(h));
    let Some(r) = desk(cx, |d| d.windows.client(h)) else {
        return;
    };
    let (parent, style, _) = about(cx, of);
    let dc = gdi::open_window(cx, h);
    let ink = if style & WS_DISABLED == 0 { 0 } else { GREY };
    gdi::ready(cx, dc, get(cx, of, FONT), ink);
    let back = ground(cx, parent, of, dc, which);
    f(dc, r, back);
    gdi::close(cx, dc);
}

/// A static that shows a bitmap (`SS_BITMAP`).
const OF_BITMAP: u32 = 0x0E;

/// `STATIC`: words, or a bitmap.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn text(cx: &Cx<'_>, what: [u32; 4]) -> u32 {
    const CLEAR: u32 = 0x100;
    const SET_PICTURE: u32 = 0x172;
    const GET_PICTURE: u32 = 0x173;
    // (`SS_CENTERIMAGE`)
    const MIDDLE: u32 = 0x200;
    const AS_IT_IS: u8 = 0xCC;
    let [h, message, _, l] = what;
    match message {
        WM_PAINT => {
            let kind = about(cx, h).1 & 0x1F;
            let words = user::title(cx, h);
            paint(cx, h, OF_STATIC, |dc, r, back| {
                gdi::fill_box(cx, dc, r, back);
                border(cx, h);
                let p = get(cx, h, PICTURE);
                if kind == OF_BITMAP
                    && let Some((w, high)) = gdi::size(cx, p)
                {
                    let (mut x, mut y) = (r.l, r.t);
                    if about(cx, h).1 & MIDDLE != 0 {
                        x += (r.r - r.l - w) / 2;
                        y += (r.b - r.t - high) / 2;
                    }
                    let to = Rect::new(x, y, x + w, y + high);
                    gdi::put_picture(cx, dc, to, (p, Rect::new(0, 0, w, high)), AS_IT_IS, None);
                }
                let how = match kind {
                    0 => BROKEN,
                    1 => BROKEN | ACROSS,
                    2 => BROKEN | TO_RIGHT,
                    0x0B => 0,
                    0x0C => ACROSS,
                    _ => return,
                };
                gdi::put_text(cx, dc, &words, r, how);
            });
            0
        }
        WM_SETTEXT => {
            let said = user::default(cx, what);
            again(cx, h);
            said
        }
        GET_PICTURE => get(cx, h, PICTURE),
        SET_PICTURE | WM_DESTROY => {
            let was = get(cx, h, PICTURE);
            let ours = get(cx, h, OURS_TO_END) != 0;
            set(cx, h, PICTURE, if message == SET_PICTURE { l } else { 0 });
            set(cx, h, OURS_TO_END, 0);
            if ours {
                gdi::drop_picture(cx, was);
            }
            again(cx, h);
            if ours { 0 } else { was }
        }
        WM_GETDLGCODE => CLEAR,
        _ => common(cx, what).unwrap_or_else(|| user::default(cx, what)),
    }
}

/// One that isn't here yet: a box.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn empty(cx: &Cx<'_>, what: [u32; 4]) -> u32 {
    let [h, message, ..] = what;
    if message == WM_PAINT {
        paint(cx, h, OF_EDIT, |dc, r, back| {
            gdi::fill_box(cx, dc, r, back);
            gdi::put_edge(cx, dc, r, GREY);
        });
        return 0;
    }
    common(cx, what).unwrap_or_else(|| user::default(cx, what))
}

/// The kinds of button (`BS_...`).
const CHECK: u32 = 2;
const AUTO_CHECK: u32 = 3;
const RADIO: u32 = 4;
const THREE: u32 = 5;
const AUTO_THREE: u32 = 6;
const GROUP: u32 = 7;
const AUTO_RADIO: u32 = 9;
const OWNER: u32 = 11;

/// Whether the stylus goes through a control (words, and a group's box), and
/// whether it covers nothing: a group's box is round the others.
pub const fn open_to(function: u32, style: u32) -> (bool, bool) {
    const TOLD: u32 = 0x100;
    let round = function == BUTTON && style & 15 == GROUP;
    let words = function == STATIC && style & TOLD == 0;
    (round || words, round)
}

/// `BUTTON`: one to press, to tick, one of several, or a box round others.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn button(cx: &Cx<'_>, what: [u32; 4]) -> u32 {
    const GET: u32 = 0xF0;
    const SET: u32 = 0xF1;
    const STATE: u32 = 0xF2;
    const PRESS: u32 = 0xF3;
    const STYLE: u32 = 0xF4;
    const CLICK: u32 = 0xF5;
    let [h, message, w, l] = what;
    let style = about(cx, h).1;
    let kind = style & 15;
    let held = |on: bool| {
        if (get(cx, h, HELD) != 0) != on {
            set(cx, h, HELD, u32::from(on));
            again(cx, h);
        }
    };
    let within = || {
        let (x, y) = (l as u16 as i16, (l >> 16) as u16 as i16);
        let r = desk(cx, |d| d.windows.client(h)).unwrap_or_default();
        r.has(i32::from(x), i32::from(y))
    };
    let mine = || desk(cx, |d| d.capture == h);
    match message {
        WM_PAINT => draw_button(cx, h, style),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if kind != GROUP => {
            desk(cx, |d| d.capture = h);
            user::focus(cx, h);
            held(true);
        }
        WM_MOUSEMOVE if mine() => held(within()),
        WM_LBUTTONUP if mine() => {
            desk(cx, |d| d.capture = 0);
            held(false);
            if within() {
                click(cx, h);
            }
        }
        WM_KEYDOWN if matches!(w, RETURN | SPACE) => held(true),
        WM_KEYUP if matches!(w, RETURN | SPACE) => {
            if get(cx, h, HELD) != 0 {
                held(false);
                click(cx, h);
            }
        }
        WM_SETFOCUS => again(cx, h),
        WM_KILLFOCUS => {
            held(false);
            again(cx, h);
        }
        WM_SETTEXT => {
            let said = user::default(cx, what);
            again(cx, h);
            return said;
        }
        WM_GETDLGCODE => {
            const STATIC_ONE: u32 = 0x100;
            return match kind {
                0 | OWNER => 0x2020,
                1 => 0x2010,
                GROUP => STATIC_ONE,
                RADIO | AUTO_RADIO => 0x2040,
                _ => 0x2000,
            };
        }
        GET => return get(cx, h, TICKED),
        SET => {
            if get(cx, h, TICKED) != w {
                set(cx, h, TICKED, w);
                again(cx, h);
            }
        }
        STATE => {
            let has = desk(cx, |d| d.focus == h);
            return get(cx, h, TICKED) | get(cx, h, HELD) << 2 | u32::from(has) << 3;
        }
        PRESS => held(w != 0),
        STYLE => {
            desk(cx, |d| {
                if let Some(b) = d.windows.get_mut(h) {
                    b.style = b.style & !0xFFFF | w & 0xFFFF;
                }
            });
            again(cx, h);
        }
        CLICK => click(cx, h),
        _ => return common(cx, what).unwrap_or_else(|| user::default(cx, what)),
    }
    0
}

/// A button was pressed: the kinds that mind their own tick do, and the
/// dialog is told.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn click(cx: &Cx<'_>, h: u32) {
    let (parent, style, _) = about(cx, h);
    match style & 15 {
        AUTO_CHECK => set(cx, h, TICKED, u32::from(get(cx, h, TICKED) == 0)),
        AUTO_THREE => set(cx, h, TICKED, (get(cx, h, TICKED) + 1) % 3),
        AUTO_RADIO => {
            for o in group(cx, parent, h) {
                if about(cx, o).1 & 15 == AUTO_RADIO {
                    set(cx, o, TICKED, u32::from(o == h));
                    again(cx, o);
                }
            }
        }
        _ => {}
    }
    again(cx, h);
    tell(cx, h, 0);
}

/// `h` and those of its group: from the one that starts it to the next that
/// does.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn group(cx: &Cx<'_>, parent: u32, h: u32) -> Vec<u32> {
    let all = inside(cx, parent);
    let starts = |c: &u32| about(cx, *c).1 & WS_GROUP != 0;
    let at = all.iter().position(|&c| c == h).unwrap_or(0);
    let from = all
        .get(..=at)
        .and_then(|b| b.iter().rposition(starts))
        .unwrap_or(0);
    let to = all
        .iter()
        .skip(at + 1)
        .position(starts)
        .map_or(all.len(), |k| at + 1 + k);
    all.get(from..to).map(<[u32]>::to_vec).unwrap_or_default()
}

/// The program draws a part of control `h` (`DRAWITEMSTRUCT`): the kind of
/// control, which line, how it stands, and on what.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn have_drawn(cx: &Cx<'_>, h: u32, [kind, line, state, dc]: [u32; 4], r: Rect, data: u32) {
    let (parent, _, id) = about(cx, h);
    let b = [r.l, r.t, r.r, r.b].map(i32::cast_unsigned);
    let all = [
        kind, id, line, 1, state, h, dc, b[0], b[1], b[2], b[3], data,
    ];
    let at = cx.alloc(4 * all.len() as u32);
    if at != 0 {
        cx.put(at, &all);
        user::send(cx, parent, WM_DRAWITEM, id, at);
        cx.free(at);
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn draw_button(cx: &Cx<'_>, h: u32, style: u32) {
    let kind = style & 15;
    let words = user::title(cx, h);
    let (held, ticked) = (get(cx, h, HELD) != 0, get(cx, h, TICKED));
    let has = desk(cx, |d| d.focus == h);
    let off = style & WS_DISABLED != 0;
    let font = get(cx, h, FONT);
    paint(cx, h, OF_BUTTON, |dc, r, back| match kind {
        OWNER => {
            // `DRAWITEMSTRUCT`: the program draws it, all of it
            let state = u32::from(held) | u32::from(off) << 2 | u32::from(has) << 4;
            have_drawn(cx, h, [4, 0, state, dc], r, 0);
        }
        GROUP => {
            let (_, line) = gdi::units(cx, font);
            let top = line / 2;
            gdi::put_edge(cx, dc, Rect::new(r.l, r.t + top, r.r, r.b), GREY);
            let at = Rect::new(r.l + 8, r.t, r.r, r.t + line);
            let w = gdi::text_wide(cx, dc, &words, 0);
            if w > 0 {
                gdi::fill_box(cx, dc, Rect::new(at.l - 2, at.t, at.l + w + 2, at.b), back);
                gdi::put_text(cx, dc, &words, at, 0);
            }
        }
        CHECK | AUTO_CHECK | THREE | AUTO_THREE | RADIO | AUTO_RADIO => {
            gdi::fill_box(cx, dc, r, back);
            let (_, line) = gdi::units(cx, font);
            let s = (line - 2).min(r.b - r.t).max(7);
            let t = (r.t + r.b - s) / 2;
            let mark = Rect::new(r.l, t, r.l + s, t + s);
            let edge = if off { GREY } else { 0 };
            if matches!(kind, RADIO | AUTO_RADIO) {
                gdi::put_round(cx, dc, mark, edge);
                gdi::put_round(cx, dc, shrunk(mark, 1), if held { FACE } else { WHITE });
                if ticked != 0 {
                    gdi::put_round(cx, dc, shrunk(mark, s / 4), edge);
                }
            } else {
                gdi::put_box(cx, dc, mark, if held { FACE } else { WHITE });
                gdi::put_edge(cx, dc, mark, edge);
                if ticked != 0 {
                    let c = if ticked == 2 { GREY } else { edge };
                    tick(cx, dc, shrunk(mark, 2 + s / 12), c);
                }
            }
            let at = Rect::new(mark.r + 4, r.t, r.r, r.b);
            gdi::put_text(cx, dc, &words, at, MIDDLE);
            if has {
                let w = gdi::text_wide(cx, dc, &words, 0);
                let y = (r.b + r.t + line) / 2;
                gdi::put_box(cx, dc, Rect::new(at.l, y, at.l + w, y + 1), GREY);
            }
        }
        _ => {
            // one to press: white letters on black while it is down
            gdi::put_box(cx, dc, r, if held { 0 } else { FACE });
            gdi::put_edge(cx, dc, r, if off { GREY } else { 0 });
            if (has || kind == 1) && !off {
                gdi::put_edge(cx, dc, shrunk(r, 1), 0);
            }
            if held {
                gdi::ready(cx, dc, font, WHITE);
            }
            gdi::put_text(cx, dc, &words, r, MIDDLE | ACROSS);
        }
    });
}

/// `r`, smaller by `by` on each side.
pub const fn shrunk(r: Rect, by: i32) -> Rect {
    Rect::new(r.l + by, r.t + by, r.r - by, r.b - by)
}

/// A tick in `r`: down to a third across, then up.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn tick(cx: &Cx<'_>, dc: u32, r: Rect, c: u32) {
    let (w, h) = (r.r - r.l, r.b - r.t);
    let turn = w / 3;
    let thick = (h / 3).max(2);
    for x in 0..w {
        let up = (x - turn).abs();
        let y = r.b - up;
        let t = (y - thick).max(r.t);
        gdi::put_box(cx, dc, Rect::new(r.l + x, t, r.l + x + 1, y), c);
    }
}

/// `EDIT`: words that are typed.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn edit(cx: &Cx<'_>, what: [u32; 4]) -> u32 {
    const SELECT: u32 = 0xB1;
    const GET_SELECTED: u32 = 0xB0;
    const LIMIT: u32 = 0xC5;
    const CHANGED: u32 = 0x300;
    const GOT: u32 = 0x100;
    const LOST: u32 = 0x200;
    const LINES: u32 = 4;
    const SECRET: u32 = 0x20;
    const STILL: u32 = 0x800;
    const NUMBERS: u32 = 0x2000;
    /// All of it is chosen: the next letter takes its place.
    const ALL: usize = HELD;
    let [h, message, w, l] = what;
    let style = about(cx, h).1;
    match message {
        WM_PAINT => {
            let mut words = user::title(cx, h);
            if style & SECRET != 0 {
                words.fill(0x2A);
            }
            let has = desk(cx, |d| d.focus == h);
            let which = if style & (STILL | WS_DISABLED) == 0 {
                OF_EDIT
            } else {
                OF_STATIC
            };
            paint(cx, h, which, |dc, r, back| {
                gdi::fill_box(cx, dc, r, back);
                border(cx, h);
                let r = shrunk(r, 2);
                if style & LINES != 0 {
                    gdi::put_text(cx, dc, &words, r, BROKEN | PLAIN);
                    return;
                }
                // (its end is what is seen, where it is too long)
                let wide = gdi::text_wide(cx, dc, &words, PLAIN);
                let l = r.l.min(r.r - 2 - wide);
                gdi::cut_to(cx, dc, r);
                gdi::put_text(
                    cx,
                    dc,
                    &words,
                    Rect::new(l, r.t, l + wide + 1, r.b),
                    MIDDLE | PLAIN,
                );
                if has {
                    let x = l + wide;
                    gdi::put_box(cx, dc, Rect::new(x, r.t + 1, x + 1, r.b - 1), 0);
                }
            });
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            set(cx, h, ALL, 0);
            user::focus(cx, h);
        }
        WM_SETFOCUS => {
            again(cx, h);
            tell(cx, h, GOT);
        }
        WM_KILLFOCUS => {
            again(cx, h);
            tell(cx, h, LOST);
        }
        WM_CHAR if style & STILL == 0 => {
            let mut words = user::title(cx, h);
            let c = w as u16;
            let was = words.len();
            let most = get(cx, h, MOST);
            if get(cx, h, ALL) != 0 && (c >= 0x20 || c == 8) {
                words.clear();
                set(cx, h, ALL, 0);
            } else if c == 8 {
                words.pop();
            }
            let number = (0x30..0x3A).contains(&c);
            let room = most == 0 || (words.len() as u32) < most;
            if c == RETURN as u16 && style & LINES != 0 && room {
                words.extend([13, 10]);
            } else if c >= 0x20 && room && (number || style & NUMBERS == 0) {
                words.push(c);
            } else if words.len() == was {
                return 0;
            }
            user::set_title(cx, h, words);
            again(cx, h);
            tell(cx, h, CHANGED);
        }
        WM_SETTEXT => {
            let said = user::default(cx, what);
            again(cx, h);
            tell(cx, h, CHANGED);
            return said;
        }
        WM_GETDLGCODE => {
            const KEYS: u32 = 0x89;
            return if style & LINES == 0 { KEYS } else { KEYS | 4 };
        }
        SELECT => set(cx, h, ALL, u32::from(w == 0 && l == u32::MAX)),
        GET_SELECTED => {
            let n = user::title(cx, h).len() as u32;
            return n | n << 16;
        }
        LIMIT => set(cx, h, MOST, w),
        _ => return common(cx, what).unwrap_or_else(|| user::default(cx, what)),
    }
    0
}

// ---- the calls ----

/// `GetDlgItemInt`: a dialog, a number, where to say it was one, signed.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn get_int(cx: &Cx<'_>) -> u64 {
    let words = user::title(cx, item(cx, cx.n(0), cx.n(1)));
    let mut s = words.as_slice();
    while let Some((0x20, rest)) = s.split_first() {
        s = rest;
    }
    let less = cx.n(3) != 0 && s.first() == Some(&0x2D);
    let s = if less { &s[1..] } else { s };
    let whole = s.iter().try_fold(0i64, |n, &c| {
        let v = i64::from(c.checked_sub(0x30).filter(|&v| v < 10)?);
        let n = n * 10 + v;
        (n <= i64::from(u32::MAX)).then_some(n)
    });
    let whole = whole
        .filter(|_| !s.is_empty())
        .map(|n| if less { -n } else { n });
    let fits = whole.filter(|&n| cx.n(3) == 0 || i32::try_from(n).is_ok());
    if cx.n(2) != 0 {
        cx.put(cx.n(2), &[u32::from(fits.is_some())]);
    }
    u64::from(fits.unwrap_or(0) as u32)
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn set_int(cx: &Cx<'_>) -> u64 {
    let v = if cx.n(3) != 0 {
        i64::from(cx.i(2))
    } else {
        i64::from(cx.n(2))
    };
    let words: Vec<u16> = alloc::format!("{v}").encode_utf16().collect();
    let at = cx.alloc(2 * words.len() as u32 + 2);
    if at == 0 {
        return 0;
    }
    cx.put_wide(at, words.len() + 1, &words);
    let said = user::send(cx, item(cx, cx.n(0), cx.n(1)), WM_SETTEXT, 0, at);
    cx.free(at);
    u64::from(said)
}

/// `MapDialogRect`: from a dialog's units to the screen's.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn map(cx: &Cx<'_>) -> u64 {
    let side = gdi::units(cx, get(cx, cx.n(0), FONT));
    let r = cx.words::<4>(cx.n(1)).map(u32::cast_signed);
    cx.put(cx.n(1), &scaled(r, side).map(i32::cast_unsigned));
    1
}

/// `SHInitDialog`: a dialog over the whole screen, if it asks to be.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn whole_screen(cx: &Cx<'_>) -> u64 {
    const DO: u32 = 1;
    const OK_IN_BAR: u32 = 1;
    const FULL: u32 = 2 | 4 | 1 << 4;
    let [mask, h, how] = cx.words::<3>(cx.n(0));
    // (Windows Mobile has the name and the "ok" in the bar over every
    // program; a program here has the whole screen, so the dialog has them)
    if mask & DO != 0 && how & OK_IN_BAR != 0 && about(cx, h).0 == 0 {
        set(cx, h, DONE, 1);
        let top = bar(cx);
        desk(cx, |d| {
            if let Some(w) = d.windows.get_mut(h) {
                w.edge.t = w.edge.t.max(top);
            }
        });
        again(cx, h);
    }
    if mask & DO != 0 && how & FULL != 0 {
        let s = gdi::screen(cx);
        user::set_place(cx, h, 0, [0, 0, s.w, s.h], 4);
    }
    1
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "DialogBoxIndirectParamW" => dialog_box,
    "CreateDialogIndirectParamW" => |c| {
        let [module, at, owner, function] = c.words::<4>(c.at(0));
        let h = make(c, module, at, owner, function, c.n(4));
        // (shown at once only if its template says so)
        let shown = h != 0 && c.word(at) & WS_VISIBLE != 0;
        if shown { user::show(c, h, true); }
        u64::from(h)
    },
    "EndDialog" => end,
    "DefDlgProcW" => |c| u64::from(dialog(c, c.words(c.at(0)))),
    "IsDialogMessageW" => is_message,
    "GetDlgItemTextW" => |c| u64::from(user::send(c, item(c, c.n(0), c.n(1)), WM_GETTEXT, c.n(3), c.n(2))),
    "SetDlgItemTextW" => |c| u64::from(user::send(c, item(c, c.n(0), c.n(1)), WM_SETTEXT, 0, c.n(2))),
    "GetDlgItemInt" => get_int,
    "SetDlgItemInt" => set_int,
    "SendDlgItemMessageW" => |c| u64::from(user::send(c, item(c, c.n(0), c.n(1)), c.n(2), c.n(3), c.n(4))),
    "CheckRadioButton" => |c| {
        for o in inside(c, c.n(0)) {
            let id = about(c, o).2;
            if (c.n(1)..=c.n(2)).contains(&id) {
                user::send(c, o, 0xF1, u32::from(id == c.n(3)), 0);
            }
        }
        1
    },
    "MapDialogRect" => map,
    "GetNextDlgTabItem" => |c| u64::from(next(c, c.n(0), c.n(1), c.n(2) != 0)),
});

#[cfg(test)]
mod tests;
