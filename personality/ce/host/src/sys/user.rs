//! Windows and messages, as a program calls them.
//!
//! Rule 0. On Windows Mobile a window is another program's: making one, asking
//! for a message, saying it was painted are each a call into the kernel and a
//! change of process, and a game asks for messages every frame. Here they are
//! the program's own memory (`crate::queue`, `crate::windows`), and a stylus
//! or a key goes from the chip to the program's function with no process in
//! between. What is on the screen is sent only where it changed, and once,
//! as the program comes to rest.
//!
//! A window's function may call anything here again, so it is only ever
//! called with nothing of ours held ([`desk`]).

use alloc::vec::Vec;

use rp_ce_api::Dll;

use super::desk::{Class, Desk, Hot, Input, Sent, desk};
use super::{Cx, Sys, ask, dialog, gdi, library};
use crate::queue::{Message, WM_MOUSEMOVE, WM_PAINT, WM_QUIT, WM_TIMER};
use crate::windows::{Rect, WS_CHILD, WS_DISABLED, WS_VISIBLE, Window};

const WM_CREATE: u32 = 0x0001;
const WM_DESTROY: u32 = 0x0002;
const WM_MOVE: u32 = 0x0003;
const WM_SIZE: u32 = 0x0005;
const WM_ACTIVATE: u32 = 0x0006;
const WM_SETFOCUS: u32 = 0x0007;
const WM_KILLFOCUS: u32 = 0x0008;
const WM_ENABLE: u32 = 0x000A;
const WM_SETTEXT: u32 = 0x000C;
const WM_GETTEXT: u32 = 0x000D;
const WM_GETTEXTLENGTH: u32 = 0x000E;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_CHAR: u32 = 0x0102;
const WM_HOTKEY: u32 = 0x0312;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;

const WS_BORDER: u32 = 0x0080_0000;
const CS_DBLCLKS: u32 = 8;

const BAD_WINDOW: u32 = 1400;
const NO_CLASS: u32 = 1407;
const CLASS_THERE: u32 = 1410;
const NO_ROOM: u32 = 8;

/// The longest a program at rest goes without a look at the stylus and the
/// keys, ms.
pub const LOOK: u32 = 10;
/// The action button's two keys (`VK_RETURN`, `VK_ACTION`).
const RETURN: u8 = 0x0D;
const ACTION: u8 = 0x86;
/// A key held comes again after this, then every so often, ms.
const HELD: u32 = 500;
const REPEAT: u32 = 60;
/// Two taps this near each other, in time (ms) and place, are a double one.
const DOUBLE: u32 = 500;
const NEAR: i32 = 12;

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn int(v: i32) -> u64 {
    u64::from(v.cast_unsigned())
}

/// A place as a message has it: two halves of a word.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn pair(x: i32, y: i32) -> u32 {
    x.cast_unsigned() & 0xFFFF | y.cast_unsigned() << 16
}

/// The clock, in milliseconds.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn now(cx: &Cx<'_>) -> u32 {
    cx.m.system(Sys::Clock, [0; 4])
}

/// A rectangle from the program.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn rect(cx: &Cx<'_>, at: u32) -> Option<Rect> {
    let [l, t, r, b] = cx.words::<4>(if at == 0 { return None } else { at });
    let s = u32::cast_signed;
    Some(Rect::new(s(l), s(t), s(r), s(b)))
}

/// A rectangle for the program.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn put_rect(cx: &Cx<'_>, at: u32, r: Rect) {
    cx.put(at, &[r.l, r.t, r.r, r.b].map(i32::cast_unsigned));
}

/// Window `h`'s function given a message, on its own thread; another
/// thread's window: its answer waited for.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn send(cx: &Cx<'_>, h: u32, message: u32, w: u32, l: u32) -> u32 {
    let me = cx.m.thread();
    let Some((function, thread)) = desk(cx, |d| {
        let w = d.windows.get(h)?;
        Some((w.function, usize::from(w.thread)))
    }) else {
        cx.m.error(BAD_WINDOW);
        return 0;
    };
    let what = [h, message, w, l];
    if thread == me {
        return run(cx, function, what);
    }
    let ask = Sent {
        from: me,
        to: thread,
        what,
        state: 0,
        answer: 0,
    };
    desk(cx, |d| d.sent.push(ask));
    cx.m.wake(thread);
    loop {
        // (its thread may be waiting for one of ours meanwhile)
        serve(cx, me);
        let got = desk(cx, |d| {
            let mine = |s: &Sent| s.from == me && s.what == what;
            let Some(at) = d.sent.iter().position(mine) else {
                return Some(0);
            };
            (d.sent[at].state == 2).then(|| d.sent.remove(at).answer)
        });
        if let Some(answer) = got {
            return answer;
        }
        cx.m.nap(LOOK);
    }
}

/// A window function: the program's, or one of ours.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn run(cx: &Cx<'_>, function: u32, what: [u32; 4]) -> u32 {
    if function == 0 {
        default(cx, what)
    } else if dialog::ours(function) {
        dialog::answer(cx, function, what)
    } else {
        cx.m.call(function, what)
    }
}

/// Answers what other threads sent to the windows of the one at `me`.
fn serve(cx: &Cx<'_>, me: usize) {
    loop {
        let next = desk(cx, |d| {
            let s = d.sent.iter_mut().find(|s| s.to == me && s.state == 0)?;
            s.state = 1;
            Some(*s)
        });
        let Some(s) = next else { return };
        let function = desk(cx, |d| d.windows.get(s.what[0]).map(|w| w.function));
        let answer = function.map_or(0, |f| run(cx, f, s.what));
        desk(cx, |d| {
            let same = |o: &&mut Sent| o.from == s.from && o.what == s.what && o.state == 1;
            if let Some(o) = d.sent.iter_mut().find(same) {
                (o.answer, o.state) = (answer, 2);
            }
        });
        cx.m.wake(s.from);
    }
}

/// `m` for window `h`'s thread to find. Whether there was room.
/// `PostMessageW`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn post(cx: &Cx<'_>, h: u32, message: u32, w: u32, l: u32) -> bool {
    let time = now(cx);
    let me = cx.m.thread();
    let put = desk(cx, |d| {
        let to = match h {
            0 => me,
            _ => usize::from(d.windows.get(h)?.thread),
        };
        let at = d.pen.0;
        let m = Message {
            window: h,
            message,
            w,
            l,
            time,
            at,
        };
        d.queue(to).post(m).then_some(to)
    });
    match put {
        Some(to) if to != me => cx.m.wake(to),
        Some(_) => {}
        None => cx.m.error(BAD_WINDOW),
    }
    put.is_some()
}

/// `PostThreadMessageW`: a thread's number, then a message for no window.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn post_thread(cx: &Cx<'_>) -> u64 {
    post_to(cx, cx.n(0), [cx.n(1), cx.n(2), cx.n(3)]).into()
}

/// A message (it, its two words) for the thread of that number, for no window.
/// Whether there is one with room for it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn post_to(cx: &Cx<'_>, thread: u32, [message, w, l]: [u32; 3]) -> bool {
    /// `ERROR_INVALID_THREAD_ID`.
    const NO_THREAD: u32 = 1444;
    let me = cx.m.thread();
    let Some(to) = cx.m.numbered(thread) else {
        cx.m.error(NO_THREAD);
        return false;
    };
    let time = now(cx);
    let done = desk(cx, |d| {
        let at = d.pen.0;
        d.queue(to).post(Message {
            window: 0,
            message,
            w,
            l,
            time,
            at,
        })
    });
    if to != me {
        cx.m.wake(to);
    }
    done
}

/// What the stylus and the keys did since the last look, made into
/// messages.
pub fn look(cx: &Cx<'_>) {
    while let Some(i) = cx.m.input() {
        if i == Input::Close {
            close(cx);
            continue;
        }
        if ask::takes(cx, i) {
            continue;
        }
        let time = now(cx);
        match i {
            // (the action button, the D-pad's middle, is two keys in Windows
            // Mobile, the outer one ACTION: a game may ask for either)
            Input::Key(RETURN, true) => {
                key(cx, ACTION, true, time);
                key(cx, RETURN, true, time);
            }
            Input::Key(RETURN, false) => {
                key(cx, RETURN, false, time);
                key(cx, ACTION, false, time);
            }
            Input::Key(k, down) => key(cx, k, down, time),
            Input::Pen(x, y) => pen(cx, (x, y), true, time),
            Input::Up => {
                let at = desk(cx, |d| d.pen.0);
                pen(cx, at, false, time);
            }
            Input::Close => {}
        }
    }
    let time = now(cx);
    let again = desk(cx, |d| {
        let (k, due) = d.again?;
        (time.wrapping_sub(due) < 1 << 31).then(|| {
            d.again = Some((k, time.wrapping_add(REPEAT)));
            k
        })
    });
    if let Some(k) = again {
        give_key(cx, k, true, true, time);
    }
}

/// The OS asks the program to end: the window in front is told as Windows
/// Mobile's own way out tells it (`WM_CLOSE`), so that the program saves
/// what it saves when it is closed. With no window its loop is ended.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn close(cx: &Cx<'_>) {
    let front = desk(cx, |d| d.windows.top_of(d.active));
    if front == 0 || !post(cx, front, WM_CLOSE, 0, 0) {
        let me = cx.m.thread();
        desk(cx, |d| d.queue(me).quit(0));
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn key(cx: &Cx<'_>, k: u8, down: bool, time: u32) {
    let (at, bit) = (usize::from(k >> 5), 1 << (k & 31));
    let was = desk(cx, |d| {
        let was = d.is_down(k);
        if down {
            d.down[at] |= bit;
            d.pressed[at] |= bit;
            d.again = Some((k, time.wrapping_add(HELD)));
        } else {
            d.down[at] &= !bit;
            d.again = d.again.filter(|a| a.0 != k);
        }
        was
    });
    if was != down {
        give_key(cx, k, down, was, time);
    }
}

/// A key's message, to the window that has asked for that key, or else the
/// one the keys go to.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn give_key(cx: &Cx<'_>, k: u8, down: bool, was: bool, time: u32) {
    const MOD_KEYUP: u32 = 0x1000;
    // Home is a key like any other to a game, never the order to leave it: a
    // hand on it in play closed Doom and Heretic, as it did on Windows
    // Mobile (the owner, 2026-12-29). Power, held, is the way out of all.
    const HOME: u8 = 0xC4;
    let hot = desk(cx, |d| {
        let mine = |h: &&super::desk::Hot| h.key == k && k != HOME;
        d.hot.iter().rfind(mine).copied()
    });
    if let Some(h) = hot {
        if down != was && (down || h.with & MOD_KEYUP != 0) {
            let up = if down { 0 } else { MOD_KEYUP };
            post(
                cx,
                h.window,
                WM_HOTKEY,
                h.id,
                h.with & !MOD_KEYUP | up | u32::from(k) << 16,
            );
        }
        return;
    }
    let l = 1 | u32::from(was) << 30 | u32::from(!down) << 31;
    let message = if down { WM_KEYDOWN } else { WM_KEYUP };
    let me = cx.m.thread();
    let to = desk(cx, |d| {
        let window = if d.focus == 0 { d.active } else { d.focus };
        let to = usize::from(d.windows.get(window)?.thread);
        let at = d.pen.0;
        d.queue(to).input(Message {
            window,
            message,
            w: u32::from(k),
            l,
            time,
            at,
        });
        Some(to)
    });
    if let Some(to) = to.filter(|&t| t != me) {
        cx.m.wake(to);
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn pen(cx: &Cx<'_>, at: (i32, i32), down: bool, time: u32) {
    let me = cx.m.thread();
    let (to, front) = desk(cx, |d| {
        let was = d.pen.1;
        d.pen = (at, down);
        let hit = if d.capture == 0 {
            d.windows.at(at.0, at.1)
        } else {
            Some(d.capture)
        };
        let Some(window) = hit else { return (None, 0) };
        let Some((_, i)) = d.windows.place(window) else {
            return (None, 0);
        };
        // (one switched off, a dialog's owner say, isn't touched)
        let top = d.windows.top_of(window);
        let off = d
            .windows
            .get(top)
            .is_some_and(|w| w.style & WS_DISABLED != 0);
        if off && d.capture == 0 {
            return (None, 0);
        }
        let near = |a: (i32, i32)| (a.0 - at.0).abs() <= NEAR && (a.1 - at.1).abs() <= NEAR;
        let mut message = match (was, down) {
            (false, true) => WM_LBUTTONDOWN,
            (true, false) => WM_LBUTTONUP,
            (true, true) => WM_MOUSEMOVE,
            (false, false) => return (None, 0),
        };
        if message == WM_LBUTTONDOWN {
            let twice = d.windows.get(window).is_some_and(|w| {
                let class = d.classes.get(usize::from(w.class));
                class.is_some_and(|c| c.style & CS_DBLCLKS != 0)
            });
            let (w, p, t) = d.tap;
            if twice && w == window && near(p) && time.wrapping_sub(t) <= DOUBLE {
                message = WM_LBUTTONDBLCLK;
                d.tap = (0, at, time);
            } else {
                d.tap = (window, at, time);
            }
        }
        let to = usize::from(d.windows.get(window).map_or(0, |w| w.thread));
        d.queue(to).input(Message {
            window,
            message,
            w: u32::from(down),
            l: pair(at.0 - i.l, at.1 - i.t),
            time,
            at,
        });
        // (a tap on a window behind brings it to the front)
        let front = if !was && d.capture == 0 && top != d.active {
            top
        } else {
            0
        };
        (Some(to), front)
    });
    if front != 0 {
        activate(cx, front);
    }
    if let Some(to) = to.filter(|&t| t != me) {
        cx.m.wake(to);
    }
}

/// `GetMessage`'s and `PeekMessage`'s one look.
fn next(cx: &Cx<'_>, take: bool) -> Option<Message> {
    let me = cx.m.thread();
    look(cx);
    serve(cx, me);
    let (window, range) = (cx.n(1), (cx.n(2), cx.n(3)));
    let time = now(cx);
    let m = desk(cx, |d| d.next(me, window, range, time, take));
    owed(cx, m.as_ref());
    m
}

/// A program told to paint that doesn't say it did is told again, for ever:
/// Windows Mobile's too, where the screen shows what is drawn at once and a
/// call for a message is a call into the kernel. So here what is drawn is
/// shown and the processor rests in between; and one that paints without a
/// pause is seen as it goes.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn owed(cx: &Cx<'_>, m: Option<&Message>) {
    let Some(m) = m.filter(|m| m.message == WM_PAINT) else {
        return;
    };
    let again = desk(cx, |d| {
        let now = (m.window, d.windows.painted);
        core::mem::replace(&mut d.owing, now) == now
    });
    if again {
        gdi::show(cx);
        cx.m.nap(LOOK);
    } else {
        gdi::show_if_due(cx);
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn put_message(cx: &Cx<'_>, at: u32, m: &Message) {
    let (x, y) = m.at;
    let all = [m.window, m.message, m.w, m.l, m.time];
    cx.put(at, &all);
    cx.put(at + 20, &[x, y].map(i32::cast_unsigned));
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn get_message(cx: &Cx<'_>) -> u64 {
    let me = cx.m.thread();
    loop {
        if let Some(m) = next(cx, true) {
            put_message(cx, cx.n(0), &m);
            return u64::from(m.message != WM_QUIT);
        }
        // at rest: what was drawn is shown, and it sleeps
        gdi::show(cx);
        let time = now(cx);
        let rest = desk(cx, |d| d.queue(me).rest(time));
        cx.m.nap(rest.unwrap_or(LOOK).min(LOOK));
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn peek_message(cx: &Cx<'_>) -> u64 {
    const REMOVE: u32 = 1;
    super::gx::show_straight(cx);
    let m = next(cx, cx.n(4) & REMOVE != 0);
    if let Some(m) = &m {
        put_message(cx, cx.n(0), m);
    } else {
        gdi::show(cx);
    }
    u64::from(m.is_some())
}

/// The next message for this thread, whatever it is.
pub fn next_any(cx: &Cx<'_>) -> Option<Message> {
    let me = cx.m.thread();
    serve(cx, me);
    let time = now(cx);
    let m = desk(cx, |d| d.next(me, 0, (0, 0), time, true));
    owed(cx, m.as_ref());
    m
}

/// A message handed to whom it is for.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn hand(cx: &Cx<'_>, m: &Message) {
    give(cx, [m.window, m.message, m.w, m.l, m.time]);
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn dispatch(cx: &Cx<'_>) -> u64 {
    give(cx, cx.words::<5>(cx.n(0)))
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn give(cx: &Cx<'_>, [h, message, w, l, time]: [u32; 5]) -> u64 {
    if message == WM_TIMER && l != 0 {
        return u64::from(cx.m.call(l, [h, message, w, time]));
    }
    if h == 0 {
        return 0;
    }
    u64::from(send(cx, h, message, w, l))
}

/// `TranslateMessage`: a key that writes something says what.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn translate(cx: &Cx<'_>) -> u64 {
    u64::from(say_letter(cx, cx.words(cx.n(0))))
}

/// A key's message said as a letter too, if it writes one. Whether it was a
/// key's.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn say_letter(cx: &Cx<'_>, [h, message, w, l]: [u32; 4]) -> bool {
    if message != WM_KEYDOWN {
        return false;
    }
    let c = match w {
        0x08 | 0x09 | 0x0D | 0x1B | 0x20 | 0x30..=0x39 => w,
        // (no Shift on the device: small letters)
        0x41..=0x5A => w + 0x20,
        _ => return true,
    };
    post(cx, h, WM_CHAR, c, l);
    true
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn register(cx: &Cx<'_>) -> u64 {
    let [style, function, _, extra, module, _, _, back, _, name] = cx.words::<10>(cx.n(0));
    let name = class_name(cx, name);
    let c = Class {
        style,
        function,
        extra,
        module,
        back,
        name,
    };
    let atom = desk(cx, |d| {
        if d.classes.iter().any(|o| o.name == c.name) {
            return None;
        }
        d.classes.push(c);
        Some(ATOM + d.classes.len() as u32 - 1)
    });
    atom.map_or_else(
        || {
            cx.m.error(CLASS_THERE);
            0
        },
        u64::from,
    )
}

/// `GetClassInfoW`: a module, a name, where to: as [`register`] has it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn class_info(cx: &Cx<'_>) -> u64 {
    let name = class_name(cx, cx.n(1));
    let found = desk(cx, |d| d.classes.iter().find(|c| c.name == name).cloned());
    let Some(c) = found.or_else(|| dialog::class(u32::MAX, &name)) else {
        cx.m.error(NO_CLASS);
        return 0;
    };
    let about = [c.style, c.function, 0, c.extra, c.module, 0, 0, c.back, 0];
    cx.put(cx.n(2), &about);
    cx.put(cx.n(2) + 36, &[cx.n(1)]);
    1
}

// ---- scrolling ----

/// A window's scroll bar `which` (0 along its foot, 1 up its side), changed
/// by `f` and kept within itself: where it stands. A bar is not drawn yet;
/// what a program keeps in it is kept.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn scroll(cx: &Cx<'_>, which: u32, f: impl FnOnce(&mut [i32; 4])) -> i32 {
    let h = cx.n(0);
    desk(cx, |d| {
        let k = d.scrolls.iter().position(|s| (s.0, s.1) == (h, which));
        let k = k.unwrap_or_else(|| {
            d.scrolls.push((h, which, [0, 100, 0, 0]));
            d.scrolls.len() - 1
        });
        let s = &mut d.scrolls[k].2;
        f(s);
        let [least, most, page, at] = s;
        *page = (*page).clamp(0, most.saturating_sub(*least).saturating_add(1).max(0));
        let end = most.saturating_sub((*page - 1).max(0)).max(*least);
        *at = (*at).clamp(*least, end);
        *at
    })
}

/// `SetScrollInfo` and `GetScrollInfo`: `SCROLLINFO`: its length, what is
/// asked, least, most, a page, where, where it is dragged to.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn scroll_info(cx: &Cx<'_>, set: bool) -> u64 {
    let at = cx.n(2);
    let mask = cx.word(at + 4);
    let given = cx.words::<4>(at + 8).map(u32::cast_signed);
    // (its range is one bit for two)
    let asked = [mask & 1, mask & 1, mask & 2, mask & 4];
    let mut now = [0; 4];
    let stands = scroll(cx, cx.n(1), |s| {
        for k in 0..4 {
            if set && asked[k] != 0 {
                s[k] = given[k];
            }
        }
        now = *s;
    });
    if set {
        return int(stands);
    }
    for (k, v) in (0..).zip(now) {
        if asked[k as usize] != 0 {
            cx.put(at + 8 + 4 * k, &[v.cast_unsigned()]);
        }
    }
    if mask & 0x10 != 0 {
        cx.put(at + 24, &[now[3].cast_unsigned()]);
    }
    1
}

/// `ScrollWindowEx`: the windows in it moved with it if asked, and all of it
/// to be painted again: what it would show, by a longer way.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn scroll_window(cx: &Cx<'_>) -> u64 {
    const CHILDREN: u32 = 1;
    const ERASE: u32 = 4;
    const SIMPLE: u64 = 2;
    let (h, x, y, how) = (cx.n(0), cx.i(1), cx.i(2), cx.n(7));
    desk(cx, |d| {
        if how & CHILDREN != 0 {
            let all: Vec<u32> = d.windows.inside(h).collect();
            for c in all {
                if let Some(f) = d.windows.get(c).map(|w| w.frame) {
                    d.windows.put(c, f.by(x, y));
                }
            }
        }
        d.windows.invalidate(h, None, how & ERASE != 0);
    });
    if let (Some(r), to @ 1..) = (desk(cx, |d| d.windows.client(h)), cx.n(6)) {
        put_rect(cx, to, r);
    }
    SIMPLE
}

/// The first class's number, where a name may stand.
const ATOM: u32 = 0xC001;

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn class_name(cx: &Cx<'_>, at: u32) -> Vec<u16> {
    let mut name = if at >> 16 == 0 {
        Vec::new()
    } else {
        cx.wide(at)
    };
    small(&mut name);
    name
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn small(s: &mut [u16]) {
    for c in s {
        if (0x41..0x5B).contains(c) {
            *c += 0x20;
        }
    }
}

/// `CreateWindowExW`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn create(cx: &Cx<'_>) -> u64 {
    u64::from(make(cx, cx.words(cx.at(0))))
}

/// The same, from its twelve arguments: the window, 0 if there is none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn make(cx: &Cx<'_>, what: [u32; 12]) -> u32 {
    let [
        ex,
        class,
        name,
        style,
        x,
        y,
        w,
        h,
        parent,
        menu,
        module,
        param,
    ] = what;
    let wanted = class_name(cx, class);
    let title = cx.wide(name);
    let me = cx.m.thread();
    gdi::screen(cx);
    let made = desk(cx, |d| {
        let named = |d: &Desk, n: &[u16]| d.classes.iter().position(|c| c.name == n);
        let k = match class.checked_sub(ATOM) {
            Some(k) if class >> 16 == 0 => Some(k as usize),
            _ if wanted.is_empty() => None,
            _ => named(d, &wanted),
        };
        // (the system's own, put with the program's the first time)
        let k = k.or_else(|| {
            let own = dialog::class(class, &wanted)?;
            Some(named(d, &own.name).unwrap_or_else(|| {
                d.classes.push(own);
                d.classes.len() - 1
            }))
        });
        let Some((k, c)) = k.and_then(|k| Some((k, d.classes.get(k)?.clone()))) else {
            return Err(NO_CLASS);
        };
        let inside = if style & WS_CHILD != 0 { parent } else { 0 };
        const ANYWHERE: u32 = 0x8000_0000;
        let all = d.whole();
        // (left to us, a window has the whole screen: it is the program's)
        let (x, y) = if x == ANYWHERE {
            (0, 0)
        } else {
            (x.cast_signed(), y.cast_signed())
        };
        let (w, h) = (
            if w == ANYWHERE {
                all.r - x
            } else {
                w.cast_signed()
            },
            if h == ANYWHERE {
                all.b - y
            } else {
                h.cast_signed()
            },
        );
        let e = i32::from(style & WS_BORDER != 0);
        let mut new = Window::default();
        new.parent = inside;
        new.owner = if inside == 0 {
            d.windows.top_of(parent)
        } else {
            0
        };
        (new.through, new.round) = dialog::open_to(c.function, style);
        new.style = style & !WS_VISIBLE;
        new.ex_style = ex;
        new.function = c.function;
        new.id = menu;
        new.class = k as u16;
        new.thread = me as u8;
        new.frame = Rect::new(x, y, x.saturating_add(w.max(0)), y.saturating_add(h.max(0)));
        new.edge = Rect::new(e, e, e, e);
        let made = d.windows.open(new);
        let made = made.ok_or(NO_ROOM)?;
        let own = alloc::vec![0; c.extra as usize];
        d.words.push((made, title, own));
        Ok((made, [x, y, w, h].map(i32::cast_unsigned)))
    });
    let (made, [x, y, w, h]) = match made {
        Ok(m) => m,
        Err(e) => {
            cx.m.error(e);
            return 0;
        }
    };
    // `CREATESTRUCT`
    let about = [
        param, module, menu, parent, h, w, y, x, style, name, class, ex,
    ];
    let at = cx.alloc(4 * about.len() as u32);
    cx.put(at, &about);
    let said = send(cx, made, WM_CREATE, 0, at);
    cx.free(at);
    if said == u32::MAX {
        destroy(cx, made);
        return 0;
    }
    say_place(cx, made, true, true);
    if style & WS_VISIBLE != 0 {
        show(cx, made, true);
    }
    // (its function may have closed it)
    desk(cx, |d| d.windows.get(made).map_or(0, |_| made))
}

/// The window told where it is and how large.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn say_place(cx: &Cx<'_>, h: u32, moved: bool, sized: bool) {
    let Some((f, i)) = desk(cx, |d| {
        Some((d.windows.get(h)?.frame, d.windows.client(h)?))
    }) else {
        return;
    };
    if moved {
        send(cx, h, WM_MOVE, 0, pair(f.l, f.t));
    }
    if sized {
        send(cx, h, WM_SIZE, 0, pair(i.r, i.b));
    }
}

/// `ShowWindow`: whether it was shown.
pub fn show(cx: &Cx<'_>, h: u32, on: bool) -> bool {
    let (was, top) = desk(cx, |d| {
        let top = d.windows.get(h).is_some_and(|w| w.parent == 0);
        (d.windows.show(h, on), top)
    });
    if on && !was && top {
        activate(cx, h);
    } else if !on && was && desk(cx, |d| d.active == h) {
        let next = after(cx, h);
        activate(cx, next);
    }
    was
}

/// The topmost window shown that isn't `h`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn after(cx: &Cx<'_>, h: u32) -> u32 {
    desk(cx, |d| {
        let on = |&o: &u32| o != h && d.windows.is_shown(o);
        d.windows.inside(0).find(on).unwrap_or(0)
    })
}

/// `h` the window in front: those it concerns told, the keys its own.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn activate(cx: &Cx<'_>, h: u32) {
    let was = desk(cx, |d| {
        let was = core::mem::replace(&mut d.active, h);
        if was != h && h != 0 {
            d.windows.restack(h, 0);
        }
        was
    });
    if was == h {
        return;
    }
    if was != 0 {
        send(cx, was, WM_ACTIVATE, 0, h);
    }
    if h != 0 {
        send(cx, h, WM_ACTIVATE, 1, was);
    }
    if desk(cx, |d| {
        let within = d.focus != 0 && d.windows.is_in(d.focus, h);
        d.active == h && !within
    }) {
        focus(cx, h);
    }
}

/// `SetFocus`: the one that had it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn focus(cx: &Cx<'_>, h: u32) -> u32 {
    let was = desk(cx, |d| core::mem::replace(&mut d.focus, h));
    if was != h {
        if was != 0 {
            send(cx, was, WM_KILLFOCUS, h, 0);
        }
        if h != 0 && desk(cx, |d| d.focus == h) {
            send(cx, h, WM_SETFOCUS, was, 0);
        }
    }
    was
}

/// `DestroyWindow`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn destroy(cx: &Cx<'_>, h: u32) -> bool {
    if desk(cx, |d| d.windows.get(h).is_none()) {
        cx.m.error(BAD_WINDOW);
        return false;
    }
    show(cx, h, false);
    // it is told, then each inside it
    let mut at = Some(h);
    while let Some(o) = at {
        send(cx, o, WM_DESTROY, 0, 0);
        at = desk(cx, |d| d.windows.after(o, h));
    }
    let mut waiting = Vec::new();
    desk(cx, |d| {
        let mut gone = Vec::new();
        d.windows.close(h, &mut |o, w| gone.push((o, w.thread)));
        for (o, thread) in gone {
            d.queue(usize::from(thread)).forget(o);
            d.words.retain(|w| w.0 != o);
            d.scrolls.retain(|s| s.0 != o);
            d.menus.bars.retain(|b| b.0 != o);
            d.lists.retain(|l| !l.is_of(o));
            d.hot.retain(|k| k.window != o);
            for held in [&mut d.focus, &mut d.active, &mut d.capture] {
                if *held == o {
                    *held = 0;
                }
            }
            // (who waits for its answer would wait for ever)
            for s in d.sent.iter_mut().filter(|s| s.what[0] == o && s.state < 2) {
                s.state = 2;
                waiting.push(s.from);
            }
        }
    });
    for thread in waiting {
        cx.m.wake(thread);
    }
    true
}

/// `SetWindowPos`: a window, over which, where, how large, what to leave.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn set_place(cx: &Cx<'_>, h: u32, over: u32, [x, y, w, t]: [i32; 4], flags: u32) -> bool {
    const NO_SIZE: u32 = 1;
    const NO_MOVE: u32 = 2;
    const NO_ORDER: u32 = 4;
    const SHOW: u32 = 0x40;
    const HIDE: u32 = 0x80;
    let Some((was, new)) = desk(cx, |d| {
        let was = d.windows.get(h)?.frame;
        let (x, y) = if flags & NO_MOVE == 0 {
            (x, y)
        } else {
            (was.l, was.t)
        };
        let (w, t) = if flags & NO_SIZE == 0 {
            (w.max(0), t.max(0))
        } else {
            (was.r - was.l, was.b - was.t)
        };
        let new = Rect::new(x, y, x.saturating_add(w), y.saturating_add(t));
        if flags & NO_ORDER == 0 {
            const TOPMOST: u32 = u32::MAX;
            const NOT_TOPMOST: u32 = u32::MAX - 1;
            let over = if over == TOPMOST || over == NOT_TOPMOST {
                0
            } else {
                over
            };
            d.windows.restack(h, over);
        }
        d.windows.put(h, new);
        Some((was, new))
    }) else {
        cx.m.error(BAD_WINDOW);
        return false;
    };
    let size = |r: Rect| (r.r - r.l, r.b - r.t);
    say_place(
        cx,
        h,
        (was.l, was.t) != (new.l, new.t),
        size(was) != size(new),
    );
    if flags & (SHOW | HIDE) != 0 {
        show(cx, h, flags & SHOW != 0);
    }
    true
}

/// What Windows does with a message a window leaves to it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn default(cx: &Cx<'_>, [h, message, w, l]: [u32; 4]) -> u32 {
    match message {
        WM_CLOSE => {
            destroy(cx, h);
        }
        WM_PAINT => {
            // (it paints nothing: only wiped)
            let (part, erase) = desk(cx, |d| d.windows.paint(h)).unwrap_or_default();
            if erase {
                erase_now(cx, h, part);
            }
        }
        WM_ERASEBKGND => {
            let back = desk(cx, |d| {
                let class = d.windows.get(h)?.class;
                Some(d.classes.get(usize::from(class))?.back)
            });
            let Some(back) = back.filter(|&b| b != 0) else {
                return 0;
            };
            gdi::wipe(cx, w, back);
            return 1;
        }
        WM_SETTEXT => {
            set_title(cx, h, cx.wide(l));
            return 1;
        }
        WM_GETTEXT => {
            let text = title(cx, h);
            return cx.put_wide(l, w as usize, &text) as u32;
        }
        WM_GETTEXTLENGTH => return title(cx, h).len() as u32,
        WM_ACTIVATE if w & 0xFFFF != 0 => {
            focus(cx, h);
        }
        _ => {}
    }
    0
}

/// Window `h`'s name.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn title(cx: &Cx<'_>, h: u32) -> Vec<u16> {
    desk(cx, |d| {
        d.words.iter().find(|o| o.0 == h).map(|o| o.1.clone())
    })
    .unwrap_or_default()
}

/// Window `h`'s name made `words`, none told.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn set_title(cx: &Cx<'_>, h: u32, words: Vec<u16>) {
    desk(cx, |d| {
        if let Some(own) = d.words.iter_mut().find(|o| o.0 == h) {
            own.1 = words;
        }
    });
}

/// `h` told to wipe `part` of itself. Whether it did.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn erase_now(cx: &Cx<'_>, h: u32, part: Rect) -> bool {
    let dc = gdi::open_within(cx, h, part);
    let did = send(cx, h, WM_ERASEBKGND, dc, 0) != 0;
    gdi::close(cx, dc);
    did
}

/// `BeginPaint`: a window, where to tell.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn begin_paint(cx: &Cx<'_>) -> u64 {
    let (h, to) = (cx.n(0), cx.n(1));
    let Some((part, erase)) = desk(cx, |d| d.windows.paint(h)) else {
        cx.m.error(BAD_WINDOW);
        return 0;
    };
    let erase = erase && !erase_now(cx, h, part);
    let dc = gdi::open_within(cx, h, part);
    cx.put(to, &[dc, u32::from(erase)]);
    put_rect(cx, to + 8, part);
    u64::from(dc)
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn end_paint(cx: &Cx<'_>) -> u64 {
    gdi::close(cx, cx.word(cx.n(1)));
    1
}

/// `UpdateWindow`: it paints now, if it is to.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn update(cx: &Cx<'_>) -> u64 {
    let h = cx.n(0);
    if desk(cx, |d| {
        !d.windows.owed(h).is_empty() && d.windows.is_shown(h)
    }) {
        send(cx, h, WM_PAINT, 0, 0);
    }
    1
}

/// `InvalidateRect`: a window (0: all), a part, whether to wipe it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn invalidate(cx: &Cx<'_>) -> u64 {
    let (h, part, erase) = (cx.n(0), rect(cx, cx.n(1)), cx.n(2) != 0);
    desk(cx, |d| {
        if h == 0 {
            let all: Vec<u32> = d.windows.inside(0).collect();
            all.into_iter()
                .for_each(|h| d.windows.invalidate(h, None, true));
        } else {
            d.windows.invalidate(h, part, erase);
        }
    });
    1
}

/// `RedrawWindow`: a window, a part, a region (all of it is taken), how.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn redraw(cx: &Cx<'_>) -> u64 {
    const INVALIDATE: u32 = 1;
    const ERASE: u32 = 4;
    const VALIDATE: u32 = 8;
    const NOW: u32 = 0x100;
    let (h, part, how) = (cx.n(0), rect(cx, cx.n(1)), cx.n(3));
    desk(cx, |d| {
        if how & INVALIDATE != 0 {
            let part = part.filter(|_| cx.n(2) == 0);
            d.windows.invalidate(h, part, how & ERASE != 0);
        } else if how & VALIDATE != 0 && part.is_none() {
            d.windows.validate(h, None);
        }
    });
    if how & NOW != 0 { update(cx) } else { 1 }
}

/// `DeferWindowPos`: a list, then `SetWindowPos`'s own words: done at once,
/// since what is drawn is shown once all of it is.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn place_one(cx: &Cx<'_>) -> u64 {
    let to = cx.words(cx.at(3)).map(u32::cast_signed);
    set_place(cx, cx.n(1), cx.n(2), to, cx.n(7));
    cx.n(0).into()
}

/// `MsgWaitForMultipleObjectsEx`: how many handles, they, how long, which
/// messages, how: the handle's place, or how many there are for a message.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn wait_or_message(cx: &Cx<'_>) -> u64 {
    const LATE: u32 = 258;
    const FOR_EVER: u32 = u32::MAX;
    let (n, handles, most) = (cx.n(0), cx.n(1), cx.n(2));
    let (me, from) = (cx.m.thread(), now(cx));
    loop {
        if n != 0 {
            let got = cx.m.system(Sys::WaitMany, [n, handles, 0, 0]);
            if got != LATE {
                return got.into();
            }
        }
        look(cx);
        serve(cx, me);
        let time = now(cx);
        if desk(cx, |d| d.next(me, 0, (0, 0), time, false)).is_some() {
            return n.into();
        }
        let gone = time.wrapping_sub(from);
        if most != FOR_EVER && gone >= most {
            return LATE.into();
        }
        gdi::show(cx);
        let rest = desk(cx, |d| d.queue(me).rest(time)).unwrap_or(LOOK);
        cx.m.nap(rest.min(LOOK).min(most - gone.min(most)).max(1));
    }
}

/// `GetWindowLongW` and `SetWindowLongW`: a window, which word, and what it
/// is to be.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn long(cx: &Cx<'_>, set: Option<u32>) -> u64 {
    let (h, which) = (cx.n(0), cx.i(1));
    let was = desk(cx, |d| {
        if which >= 0 {
            let own = &mut d.words.iter_mut().find(|o| o.0 == h)?.2;
            let b = own.get_mut(which as usize..which as usize + 4)?;
            let was = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            if let Some(v) = set {
                b.copy_from_slice(&v.to_le_bytes());
            }
            return Some(was);
        }
        let w = d.windows.get_mut(h)?;
        let at = match which {
            -4 => &mut w.function,
            -12 => &mut w.id,
            -16 => &mut w.style,
            -20 => &mut w.ex_style,
            -21 => &mut w.user,
            _ => return None,
        };
        let was = *at;
        if let Some(v) = set {
            *at = v;
        }
        Some(was)
    });
    u64::from(was.unwrap_or_else(|| {
        cx.m.error(BAD_WINDOW);
        0
    }))
}

/// `GetSystemMetrics`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn metric(cx: &Cx<'_>) -> u64 {
    gdi::screen(cx);
    let (w, h) = desk(cx, |d| (d.screen.w, d.screen.h));
    let big = w > 240;
    int(match cx.n(0) {
        // the screen, a window over all of it
        0 | 16 | 61 | 78 => w,
        1 | 17 | 62 | 79 => h,
        // scroll bars, a title, a thin edge, a thick one, icons
        2 | 3 | 20 | 21 => {
            if big {
                26
            } else {
                13
            }
        }
        4 => {
            if big {
                46
            } else {
                23
            }
        }
        5 | 6 => 1,
        45 | 46 => 2,
        11 | 12 => {
            if big {
                64
            } else {
                32
            }
        }
        49 | 50 => {
            if big {
                32
            } else {
                16
            }
        }
        // a pointing device, one screen
        19 | 80 => 1,
        _ => 0,
    })
}

/// `GetKeyState`, and `GetAsyncKeyState`: down now, and since last asked.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn key_state(cx: &Cx<'_>, since: bool) -> u64 {
    look(cx);
    let Ok(k) = u8::try_from(cx.n(0)) else {
        return 0;
    };
    desk(cx, |d| {
        // (1: the stylus is a mouse's left button)
        let down = if k == 1 { d.pen.1 } else { d.is_down(k) };
        let (at, bit) = (usize::from(k >> 5), 1 << (k & 31));
        let was = since && d.pressed[at] & bit != 0;
        if since {
            d.pressed[at] &= !bit;
        }
        if down {
            0xFFFF_8000 | u64::from(was)
        } else {
            u64::from(was)
        }
    })
}

/// `keybd_event`: a key the program presses itself (its number, the
/// board's, up or down): as from the board, but it doesn't come again
/// while held, since nothing holds it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn press(cx: &Cx<'_>) -> u64 {
    const UP: u32 = 2;
    let (k, down) = (cx.n(0) as u8, cx.n(2) & UP == 0);
    key(cx, k, down, now(cx));
    desk(cx, |d| d.again = d.again.filter(|a| a.0 != k));
    0
}

/// `mouse_event`: the stylus put down, moved or lifted by the program:
/// what, and by how much, or where in 65,536ths of the screen.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn point(cx: &Cx<'_>) -> u64 {
    const MOVE: u32 = 1;
    const DOWN: u32 = 2;
    const UP: u32 = 4;
    const WHERE: u32 = 0x8000;
    let what = cx.n(0);
    gdi::screen(cx);
    let (at, was) = desk(cx, |d| {
        let ((x, y), was) = d.pen;
        let (w, h) = (d.screen.w, d.screen.h);
        let of = |n: i32, all: i32| ((i64::from(n) * i64::from(all)) >> 16) as i32;
        let (x, y) = match (what & MOVE != 0, what & WHERE != 0) {
            (true, true) => (of(cx.i(1), w), of(cx.i(2), h)),
            (true, false) => (x.saturating_add(cx.i(1)), y.saturating_add(cx.i(2))),
            _ => (x, y),
        };
        let at = (x.clamp(0, w - 1), y.clamp(0, h - 1));
        d.pen.0 = at;
        (at, was)
    });
    let time = now(cx);
    if what & MOVE != 0 && was {
        pen(cx, at, true, time);
    }
    if what & DOWN != 0 && !was {
        pen(cx, at, true, time);
    }
    if what & UP != 0 && (was || what & DOWN != 0) {
        pen(cx, at, false, time);
    }
    0
}

/// `MapWindowPoints`: from one window's places to another's (0: the
/// screen's), how many points. How far they moved, down and across.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn map_points(cx: &Cx<'_>) -> u64 {
    let zero = |h: u32| match h {
        0 => Some((0, 0)),
        _ => desk(cx, |d| d.windows.place(h)).map(|(_, i)| (i.l, i.t)),
    };
    let (Some(a), Some(b)) = (zero(cx.n(0)), zero(cx.n(1))) else {
        cx.m.error(BAD_WINDOW);
        return 0;
    };
    let (dx, dy) = (a.0 - b.0, a.1 - b.1);
    for k in 0..cx.n(3) {
        let at = cx.n(2) + 8 * k;
        let [x, y] = cx.words::<2>(at).map(u32::cast_signed);
        cx.put(at, &[x + dx, y + dy].map(i32::cast_unsigned));
    }
    u64::from(pair(dx, dy))
}

/// `GetClassNameW`: a window, where to, how much room.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn name_of_class(cx: &Cx<'_>) -> u64 {
    let name = desk(cx, |d| {
        let w = d.windows.get(cx.n(0))?;
        d.classes.get(usize::from(w.class)).map(|c| c.name.clone())
    });
    let Some(name) = name else {
        cx.m.error(BAD_WINDOW);
        return 0;
    };
    cx.put_wide(cx.n(1), cx.n(2) as usize, &name) as u64
}

/// `RegisterWindowMessageW`: a number for a name, the same for the same
/// one whatever its letters' size, from 0xC000 on.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn message_named(cx: &Cx<'_>) -> u64 {
    let name = class_name(cx, cx.n(0));
    if name.is_empty() {
        return 0;
    }
    desk(cx, |d| {
        let at = d.named.iter().position(|n| *n == name);
        let at = at.unwrap_or_else(|| {
            d.named.push(name);
            d.named.len() - 1
        });
        0xC000 + (at as u64 & 0x3FFF)
    })
}

/// `RegisterHotKey`: a window, its number, what with, the key.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn hot_key(cx: &Cx<'_>) -> u64 {
    let h = Hot {
        window: cx.n(0),
        id: cx.n(1),
        with: cx.n(2),
        key: cx.n(3) as u8,
    };
    desk(cx, |d| {
        d.hot.retain(|o| (o.window, o.id) != (h.window, h.id));
        d.hot.push(h);
    });
    1
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn no_hot_key(cx: &Cx<'_>) -> u64 {
    let (window, id) = (cx.n(0), cx.n(1));
    desk(cx, |d| {
        let n = d.hot.len();
        d.hot.retain(|o| (o.window, o.id) != (window, id));
        u64::from(d.hot.len() < n)
    })
}

/// `SetTimer`: a window, a number, how often, a function.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn set_timer(cx: &Cx<'_>) -> u64 {
    let [window, id, every, call] = cx.words::<4>(cx.at(0));
    let (time, me) = (now(cx), cx.m.thread());
    desk(cx, |d| {
        let q = d.queue(me);
        let id = if window == 0 { q.free_id() } else { id };
        let set = q.set_timer(window, id, every, call, time);
        u64::from(if set { id.max(1) } else { 0 })
    })
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn kill_timer(cx: &Cx<'_>) -> u64 {
    let me = cx.m.thread();
    desk(cx, |d| u64::from(d.queue(me).kill_timer(cx.n(0), cx.n(1))))
}

/// `FindWindowW`: a class, a name; either may be null.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn find(cx: &Cx<'_>) -> u64 {
    let (class, name) = (cx.n(0), cx.n(1));
    let (c, n) = (class_name(cx, class), cx.wide(name));
    desk(cx, |d| {
        let is = |&h: &u32| {
            let Some(w) = d.windows.get(h) else {
                return false;
            };
            let of = d.classes.get(usize::from(w.class));
            (class == 0 || of.is_some_and(|k| k.name == c))
                && (name == 0 || d.words.iter().any(|o| o.0 == h && o.1 == n))
        };
        u64::from(d.windows.inside(0).find(is).unwrap_or(0))
    })
}

/// `ClientToScreen` and `ScreenToClient`: a window, a point.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn to_screen(cx: &Cx<'_>, back: bool) -> u64 {
    let Some((_, i)) = desk(cx, |d| d.windows.place(cx.n(0))) else {
        return 0;
    };
    let [x, y] = cx.words::<2>(cx.n(1)).map(u32::cast_signed);
    let (dx, dy) = if back { (-i.l, -i.t) } else { (i.l, i.t) };
    cx.put(cx.n(1), &[x + dx, y + dy].map(i32::cast_unsigned));
    1
}

/// `SystemParametersInfoW`: which, a word, where to.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn parameters(cx: &Cx<'_>) -> u64 {
    const WORK_AREA: u32 = 48;
    const PLATFORM: u32 = 257;
    const MAKER: u32 = 258;
    match cx.n(0) {
        WORK_AREA => {
            gdi::screen(cx);
            put_rect(cx, cx.n(2), desk(cx, |d| d.whole()));
            1
        }
        which @ (PLATFORM | MAKER) => {
            let name = if which == PLATFORM {
                "PocketPC"
            } else {
                "Dell Axim X51v"
            };
            let name: Vec<u16> = name.encode_utf16().collect();
            cx.put_wide(cx.n(2), cx.n(1) as usize, &name);
            1
        }
        _ => 0,
    }
}

/// `EnableWindow`: whether it was off.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn enable(cx: &Cx<'_>) -> u64 {
    u64::from(turn(cx, cx.n(0), cx.n(1) != 0))
}

/// Window `h` switched on or off: whether it was off.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn turn(cx: &Cx<'_>, h: u32, on: bool) -> bool {
    let was = desk(cx, |d| {
        let w = d.windows.get_mut(h)?;
        let off = w.style & WS_DISABLED != 0;
        w.style = w.style & !WS_DISABLED | if on { 0 } else { WS_DISABLED };
        Some(off)
    });
    if was == Some(on) {
        send(cx, h, WM_ENABLE, u32::from(on), 0);
    }
    was == Some(true)
}

/// `GetWindow`: a window, which: first, last, next, one before, its owner,
/// its first inside.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn beside(cx: &Cx<'_>) -> u64 {
    let (h, which) = (cx.n(0), cx.n(1));
    desk(cx, |d| {
        let parent = d.windows.get(h)?.parent;
        let all: Vec<u32> = d.windows.inside(parent).collect();
        let at = all.iter().position(|&o| o == h)?;
        match which {
            0 => all.first().copied(),
            1 => all.last().copied(),
            2 => all.get(at + 1).copied(),
            3 => all.get(at.checked_sub(1)?).copied(),
            5 => d.windows.inside(h).next(),
            _ => None,
        }
    })
    .map_or(0, u64::from)
}

const fn yes(_: &Cx<'_>) -> u64 {
    1
}

const fn nothing(_: &Cx<'_>) -> u64 {
    0
}

/// A cursor or an icon: a handle of nothing, since none is drawn.
const fn pretended(_: &Cx<'_>) -> u64 {
    0xCE00_0030
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "RegisterClassW" => register,
    "UnregisterClassW" => |c| {
        let name = class_name(c, c.n(0));
        // (its place stays: other classes are named by theirs)
        desk(c, |d| d.classes.iter_mut().find(|k| k.name == name).map(|k| k.name = alloc::vec![0]))
            .map_or(0, |()| 1)
    },
    "GetClassInfoW" => class_info,
    "SetScrollInfo" => |c| scroll_info(c, true),
    "GetScrollInfo" => |c| scroll_info(c, false),
    "SetScrollPos" => |c| {
        let mut was = 0;
        scroll(c, c.n(1), |s| was = core::mem::replace(&mut s[3], c.i(2)));
        int(was)
    },
    "SetScrollRange" => |c| {
        scroll(c, c.n(1), |s| (s[0], s[1]) = (c.i(2), c.i(3)));
        1
    },
    "ScrollWindowEx" => scroll_window,
    "CreateWindowExW" => create,
    "DestroyWindow" => |c| u64::from(destroy(c, c.n(0))),
    "ShowWindow" => |c| u64::from(show(c, c.n(0), c.n(1) != 0)),
    "UpdateWindow" => update,
    "SetWindowPos" => |c| u64::from(set_place(c, c.n(0), c.n(1), c.words(c.at(2)).map(u32::cast_signed), c.n(6))),
    "MoveWindow" => |c| u64::from(set_place(c, c.n(0), 0, c.words(c.at(1)).map(u32::cast_signed), 4)),
    "BringWindowToTop" => |c| u64::from(desk(c, |d| d.windows.restack(c.n(0), 0))),
    "GetClientRect" => |c| match desk(c, |d| d.windows.client(c.n(0))) {
        Some(r) => { put_rect(c, c.n(1), r); 1 }
        None => { c.m.error(BAD_WINDOW); 0 }
    },
    "GetWindowRect" => |c| match desk(c, |d| d.windows.place(c.n(0))) {
        Some((f, _)) => { put_rect(c, c.n(1), f); 1 }
        None => { c.m.error(BAD_WINDOW); 0 }
    },
    "ClientToScreen" => |c| to_screen(c, false),
    "ScreenToClient" => |c| to_screen(c, true),
    "DefWindowProcW" => |c| u64::from(default(c, c.words(c.at(0)))),
    "CallWindowProcW" => |c| u64::from(run(c, c.n(0), c.words(c.at(1)))),
    "GetMessageW" => get_message,
    "GetMessageWNoWait" => |c| {
        let m = next(c, true);
        if let Some(m) = &m { put_message(c, c.n(0), m); }
        u64::from(m.is_some())
    },
    "PeekMessageW" => peek_message,
    "TranslateMessage" => translate,
    "DispatchMessageW" => dispatch,
    "SendMessageW" => |c| u64::from(send(c, c.n(0), c.n(1), c.n(2), c.n(3))),
    "PostMessageW" => |c| u64::from(post(c, c.n(0), c.n(1), c.n(2), c.n(3))),
    "PostThreadMessageW" => post_thread,
    "SendNotifyMessageW" => |c| u64::from(post(c, c.n(0), c.n(1), c.n(2), c.n(3))),
    "PostQuitMessage" => |c| {
        let me = c.m.thread();
        desk(c, |d| d.queue(me).quit(c.n(0)));
        0
    },
    "BeginPaint" => begin_paint,
    "EndPaint" => end_paint,
    "InvalidateRect" => invalidate,
    // (a window, a region: all of it is painted again, whether to wipe it)
    "InvalidateRgn" => |c| {
        desk(c, |d| d.windows.invalidate(c.n(0), None, c.n(2) != 0));
        1
    },
    "RedrawWindow" => redraw,
    "BeginDeferWindowPos" => |_| 1,
    "DeferWindowPos" => place_one,
    "EndDeferWindowPos" => |_| 1,
    "MsgWaitForMultipleObjectsEx" => wait_or_message,
    "ValidateRect" => |c| {
        let part = rect(c, c.n(1));
        desk(c, |d| d.windows.validate(c.n(0), part));
        1
    },
    "GetUpdateRect" => |c| {
        let r = desk(c, |d| d.windows.owed(c.n(0)));
        put_rect(c, c.n(1), r);
        u64::from(!r.is_empty())
    },
    "GetWindowLongW" => |c| long(c, None),
    "SetWindowLongW" => |c| long(c, Some(c.n(2))),
    "SetWindowTextW" => |c| u64::from(send(c, c.n(0), WM_SETTEXT, 0, c.n(1))),
    "GetWindowTextW" => |c| u64::from(send(c, c.n(0), WM_GETTEXT, c.n(2), c.n(1))),
    "GetWindowTextLengthW" => |c| u64::from(send(c, c.n(0), WM_GETTEXTLENGTH, 0, 0)),
    "IsWindow" => |c| u64::from(desk(c, |d| d.windows.get(c.n(0)).is_some())),
    "IsWindowVisible" => |c| u64::from(desk(c, |d| d.windows.is_shown(c.n(0)))),
    "IsWindowEnabled" => |c| u64::from(desk(c, |d| d.windows.get(c.n(0)).is_some_and(|w| w.style & WS_DISABLED == 0))),
    "EnableWindow" => enable,
    "GetParent" => |c| u64::from(desk(c, |d| d.windows.get(c.n(0)).map_or(0, |w| if w.parent == 0 { w.owner } else { w.parent }))),
    "GetWindow" => beside,
    "GetDlgItem" => |c| u64::from(desk(c, |d| {
        let is = |&h: &u32| d.windows.get(h).is_some_and(|w| w.id == c.n(1));
        d.windows.inside(c.n(0)).find(is).unwrap_or(0)
    })),
    "GetDlgCtrlID" => |c| u64::from(desk(c, |d| d.windows.get(c.n(0)).map_or(0, |w| w.id))),
    "FindWindowW" => find,
    "GetDesktopWindow" => nothing,
    "WindowFromPoint" => |c| u64::from(desk(c, |d| d.windows.at(c.i(0), c.i(1)).unwrap_or(0))),
    "MessageBoxW" => ask::message_box,
    "SetFocus" => |c| u64::from(focus(c, c.n(0))),
    "GetFocus" => |c| u64::from(desk(c, |d| d.focus)),
    "GetActiveWindow" => |c| u64::from(desk(c, |d| d.active)),
    "SetActiveWindow" => |c| { let was = desk(c, |d| d.active); activate(c, c.n(0)); u64::from(was) },
    // (which thread made it, and at `lpdwProcessId` whose program it is)
    "GetWindowThreadProcessId" => |c| {
        let Some(w) = desk(c, |d| d.windows.get(c.n(0)).copied()) else {
            return 0;
        };
        if c.n(1) != 0 {
            c.put(c.n(1), &[super::clock::PROGRAM]);
        }
        c.m.number_of(w.thread.into()).unwrap_or(0).into()
    },
    "GetForegroundWindow" => |c| u64::from(desk(c, |d| d.active)),
    // (the low bit is Pocket PC's way of saying "bring it up", not its window's)
    "SetForegroundWindow" => |c| { show(c, c.n(0) & !1, true); activate(c, c.n(0) & !1); 1 },
    "SetCapture" => |c| u64::from(desk(c, |d| core::mem::replace(&mut d.capture, c.n(0)))),
    "ReleaseCapture" => |c| { desk(c, |d| d.capture = 0); 1 },
    "GetCapture" => |c| u64::from(desk(c, |d| d.capture)),
    "GetKeyState" => |c| key_state(c, false),
    "GetAsyncKeyState" => |c| key_state(c, true),
    "RegisterHotKey" => hot_key,
    "UnregisterHotKey" => no_hot_key,
    // (the four buttons and the rest are the program's from its start)
    "UnregisterFunc1" => yes,
    "AllKeys" => yes,
    "keybd_event" => press,
    "mouse_event" => point,
    "MapWindowPoints" => map_points,
    "GetClassNameW" => name_of_class,
    "RegisterWindowMessageW" => message_named,
    "IsChild" => |c| u64::from(c.n(0) != c.n(1) && c.n(0) != 0 && desk(c, |d| d.windows.is_in(c.n(1), c.n(0)))),
    "SetTimer" => set_timer,
    "KillTimer" => kill_timer,
    "GetSystemMetrics" => metric,
    "SystemParametersInfoW" => parameters,
    "GetCursorPos" => |c| {
        let (x, y) = desk(c, |d| d.pen.0);
        c.put(c.n(0), &[x, y].map(i32::cast_unsigned));
        1
    },
    "GetMessagePos" => |c| { let (x, y) = desk(c, |d| d.pen.0); u64::from(pair(x, y)) },
    "SetCursorPos" => yes,
    "SetCursor" => nothing,
    // (programs ask until it says the pointer is hidden, or there)
    "ShowCursor" => |c| desk(c, |d| {
        d.pointer += if c.n(0) == 0 { -1 } else { 1 };
        u64::from(d.pointer.cast_unsigned())
    }),
    "ClipCursor" => yes,
    "LoadCursorW" => pretended,
    "LoadIconW" => pretended,
    "DestroyIcon" => yes,
    // (none of the games' shortcut tables name a key the device has)
    "LoadAcceleratorsW" => nothing,
    "TranslateAcceleratorW" => nothing,
    // (0: the display stays as it is, and that is well)
    "ChangeDisplaySettingsEx" => nothing,
});

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::super::pretend::Pretend;
    use super::*;

    type Log = Rc<RefCell<Vec<(u32, u32, u32)>>>;
    const PROC: u32 = 0x5000;

    /// A program with one class, whose function notes what it is told and
    /// paints itself red as a game's does.
    fn program() -> (Pretend, Log) {
        let log = Log::default();
        let l = log.clone();
        let mut p = Pretend::new();
        p.script = Box::new(move |p, f, [h, m, w, x]| {
            assert_eq!(f, PROC);
            l.borrow_mut().push((m, w, x));
            match m {
                WM_PAINT => {
                    let ps = p.room(64);
                    let dc = p.core("BeginPaint", &[h, ps]);
                    let r = p.room(16);
                    p.core("GetClientRect", &[h, r]);
                    let red = p.core("CreateSolidBrush", &[0x0000_00FF]);
                    assert_eq!(p.core("FillRect", &[dc, r, red]), 1);
                    p.core("DeleteObject", &[red]);
                    p.core("EndPaint", &[h, ps]);
                    0
                }
                WM_DESTROY => p.core("PostQuitMessage", &[7]),
                _ => p.core("DefWindowProcW", &[h, m, w, x]),
            }
        });
        let name = p.wide("Pool");
        let wc: Vec<u8> = [0, PROC, 0, 4, 1, 0, 0, 0, 0, name]
            .iter()
            .flat_map(|w: &u32| w.to_le_bytes())
            .collect();
        assert_eq!(p.core("RegisterClassW", &[p.put(&wc)]), ATOM);
        (p, log)
    }

    fn open(p: &Pretend, style: u32, [x, y, w, h]: [u32; 4], parent: u32) -> u32 {
        let class = p.wide("POOL"); // (names are the same in any case)
        let title = p.wide("Eight ball");
        let a = [0, class, title, style, x, y, w, h, parent, 0, 1, 99];
        p.core("CreateWindowExW", &a)
    }

    /// The program's loop until it is told to end: what it ends with.
    fn run_loop(p: &Pretend) -> u32 {
        let m = p.room(28);
        while p.core("GetMessageW", &[m, 0, 0, 0]) != 0 {
            p.core("TranslateMessage", &[m]);
            p.core("DispatchMessageW", &[m]);
        }
        p.word(m + 8)
    }

    /// A thread that asked a window that closes is answered, not left to
    /// wait for ever (a loading screen another thread ends).
    #[test]
    fn a_scroll_bar_stands_within_itself_and_a_class_is_told() {
        let (p, _) = program();
        let h = open(&p, WS_VISIBLE, [0, 0, 50, 50], 0);
        let at = p.room(28);
        p.write_words(at, &[28, 7, 0, 99, 10, 95, 0]);
        assert_eq!(p.core("SetScrollInfo", &[h, 1, at, 1]), 90);
        assert_eq!(p.core("SetScrollPos", &[h, 1, 20, 1]), 90);
        p.write_words(at, &[28, 0x17, 0, 0, 0, 0, 0]);
        assert_eq!(p.core("GetScrollInfo", &[h, 1, at]), 1);
        assert_eq!(Cx::new(&p, 0).words::<5>(at + 8), [0, 99, 10, 20, 20]);
        assert_eq!(p.core("ScrollWindowEx", &[h, 0, 5, 0, 0, 0, 0, 4]), 2);
        let to = p.room(40);
        assert_eq!(p.core("GetClassInfoW", &[1, p.wide("POOL"), to]), 1);
        assert_eq!(p.word(to + 4), PROC);
        assert_eq!(p.core("GetClassInfoW", &[1, p.wide("none"), to]), 0);
    }

    #[test]
    fn a_part_to_be_painted_is_all_that_is_drawn_on() {
        let (p, _) = program();
        let h = open(&p, WS_VISIBLE, [0, 0, 50, 50], 0);
        p.core("UpdateWindow", &[h]);
        let rect = |r: [u32; 4]| {
            let at = p.room(16);
            p.write_words(at, &r);
            at
        };
        let dc = p.core("GetDC", &[h]);
        let blue = p.core("CreateSolidBrush", &[0x00FF_0000]);
        for r in [[2, 2, 8, 8], [30, 30, 40, 40]] {
            p.core("FillRect", &[dc, rect(r), blue]);
        }
        // the program draws all of itself again, asked for one corner
        p.core("InvalidateRect", &[h, rect([0, 0, 10, 10]), 1]);
        p.core("UpdateWindow", &[h]);
        assert_eq!(p.core("GetPixel", &[dc, 5, 5]), 0xFF);
        assert_eq!(p.core("GetPixel", &[dc, 35, 35]), 0x00FF_0000);
    }

    #[test]
    fn a_window_that_closes_answers_who_waits_for_it() {
        let (p, _) = program();
        let h = open(&p, WS_VISIBLE, [0, 0, 50, 50], 0);
        for (window, state) in [(h, 0), (h, 1), (h + 1000, 0)] {
            let ask = Sent {
                from: 1,
                to: 0,
                what: [window, WM_ACTIVATE, 1, 0],
                state,
                answer: 0,
            };
            super::super::Machine::desk(&p).sent.push(ask);
        }
        p.core("DestroyWindow", &[h]);
        let sent = &super::super::Machine::desk(&p).sent;
        let states: Vec<_> = sent.iter().map(|s| s.state).collect();
        assert_eq!(states, [2, 2, 0]);
    }

    #[test]
    fn a_window_is_made_painted_tapped_and_closed() {
        let (p, log) = program();
        let h = open(&p, WS_VISIBLE, [0x8000_0000; 4], 0);
        assert_ne!(h, 0);
        let m = p.room(28);
        p.core("GetMessageW", &[m, 0, 0, 0]);
        p.core("DispatchMessageW", &[m]);
        assert_eq!(p.word(m + 4), WM_PAINT);
        // it is red to the last corner, and shown once, whole
        let dc = p.core("GetDC", &[0]);
        assert_eq!(p.core("GetPixel", &[dc, 239, 319]), 0xFF);
        assert!(
            p.shown.borrow().is_empty(),
            "nothing is shown before it rests"
        );
        p.input
            .borrow_mut()
            .extend([Input::Pen(20, 30), Input::Pen(25, 31), Input::Up]);
        p.core("PeekMessageW", &[m, 0, 0, 0, 1]);
        assert_eq!(
            [p.word(m + 4), p.word(m + 8), p.word(m + 12)],
            [WM_LBUTTONDOWN, 1, 30 << 16 | 20]
        );
        // (what is posted goes before what the stylus did: those first)
        while p.core("PeekMessageW", &[m, 0, 0, 0, 1]) != 0 {
            p.core("DispatchMessageW", &[m]);
        }
        p.core("PostMessageW", &[h, WM_CLOSE, 0, 0]);
        assert_eq!(run_loop(&p), 7);
        let said: Vec<u32> = log.borrow().iter().map(|l| l.0).collect();
        for m in [
            WM_CREATE,
            WM_SIZE,
            WM_ACTIVATE,
            WM_SETFOCUS,
            WM_PAINT,
            WM_LBUTTONUP,
            WM_CLOSE,
            WM_DESTROY,
        ] {
            assert!(said.contains(&m), "{m:#x} {said:x?}");
        }
        assert_eq!(p.core("IsWindow", &[h]), 0);
    }

    #[test]
    fn a_program_the_os_asks_to_end_is_closed_as_windows_closes_it() {
        let (p, log) = program();
        let h = open(&p, WS_VISIBLE, [0x8000_0000; 4], 0);
        p.input.borrow_mut().push_back(Input::Close);
        // (its own window ends its loop, with the code it ends with)
        assert_eq!(run_loop(&p), 7);
        let said: Vec<u32> = log.borrow().iter().map(|l| l.0).collect();
        assert!(said.contains(&WM_CLOSE) && said.contains(&WM_DESTROY));
        assert_eq!(p.core("IsWindow", &[h]), 0);
        // no window at all: the loop still ends
        let (p, _) = program();
        p.input.borrow_mut().push_back(Input::Close);
        assert_eq!(run_loop(&p), 0);
    }

    #[test]
    fn what_is_drawn_is_shown_once_as_the_program_rests() {
        let (p, _) = program();
        let h = open(&p, WS_VISIBLE, [10, 20, 100, 50], 0);
        p.core("UpdateWindow", &[h]);
        let m = p.room(28);
        while p.core("PeekMessageW", &[m, 0, 0, 0, 1]) != 0 {}
        assert_eq!(*p.shown.borrow(), [Rect::new(10, 20, 110, 70)]);
        p.core("PeekMessageW", &[m, 0, 0, 0, 1]);
        assert_eq!(p.shown.borrow().len(), 1);
    }

    #[test]
    fn a_window_over_another_is_not_drawn_through() {
        let (p, _) = program();
        let a = open(&p, WS_VISIBLE, [0, 0, 240, 320], 0);
        let _b = open(&p, WS_VISIBLE, [50, 50, 20, 20], 0);
        let dc = p.core("GetDC", &[a]);
        let green = p.core("CreateSolidBrush", &[0xFF00]);
        p.core(
            "FillRect",
            &[
                dc,
                p.put(&[0, 0, 0, 0, 0, 0, 0, 0, 240, 0, 0, 0, 64, 1, 0, 0]),
                green,
            ],
        );
        let all = p.core("GetDC", &[0]);
        let at = |x, y| p.core("GetPixel", &[all, x, y]);
        assert_eq!(
            [at(49, 50), at(50, 50), at(69, 69), at(70, 69)],
            [0xFF00, 0, 0, 0xFF00]
        );
    }

    #[test]
    fn a_key_goes_to_the_window_or_to_who_asked_for_it() {
        let (p, log) = program();
        let h = open(&p, WS_VISIBLE, [0, 0, 240, 320], 0);
        let m = p.room(28);
        while p.core("PeekMessageW", &[m, 0, 0, 0, 1]) != 0 {
            p.core("DispatchMessageW", &[m]);
        }
        p.input.borrow_mut().push_back(Input::Key(0x26, true));
        assert_eq!(p.core("GetAsyncKeyState", &[0x26]) & 0xFFFF, 0x8001);
        assert_eq!(p.core("GetAsyncKeyState", &[0x26]) & 0xFFFF, 0x8000);
        assert_eq!(p.core("PeekMessageW", &[m, h, WM_KEYDOWN, WM_KEYUP, 1]), 1);
        assert_eq!(
            [p.word(m + 4), p.word(m + 8), p.word(m + 12)],
            [WM_KEYDOWN, 0x26, 1]
        );
        // held, it comes again
        p.clock.set(p.clock.get() + HELD);
        assert_eq!(p.core("PeekMessageW", &[m, h, WM_KEYDOWN, WM_KEYUP, 1]), 1);
        assert_eq!(p.word(m + 12), 1 | 1 << 30);
        p.core("RegisterHotKey", &[h, 5, 0, 0xC1]);
        p.input
            .borrow_mut()
            .extend([Input::Key(0x26, false), Input::Key(0xC1, true)]);
        assert_eq!(p.core("PeekMessageW", &[m, h, WM_HOTKEY, WM_HOTKEY, 1]), 1);
        assert_eq!([p.word(m + 8), p.word(m + 12)], [5, 0xC1 << 16]);
        assert!(!log.borrow().iter().any(|l| l.0 == WM_KEYDOWN));
    }

    #[test]
    fn the_action_button_is_action_around_return() {
        let (p, _) = program();
        let h = open(&p, WS_VISIBLE, [0, 0, 240, 320], 0);
        let m = p.room(28);
        while p.core("PeekMessageW", &[m, 0, 0, 0, 1]) != 0 {
            p.core("DispatchMessageW", &[m]);
        }
        p.input
            .borrow_mut()
            .extend([Input::Key(0x0D, true), Input::Key(0x0D, false)]);
        let mut came = Vec::new();
        while p.core("PeekMessageW", &[m, h, WM_KEYDOWN, WM_KEYUP, 1]) != 0 {
            came.push((p.word(m + 4), p.word(m + 8)));
        }
        assert_eq!(
            came,
            [
                (WM_KEYDOWN, 0x86),
                (WM_KEYDOWN, 0x0D),
                (WM_KEYUP, 0x0D),
                (WM_KEYUP, 0x86)
            ]
        );
        // while held, both are down to a game that asks
        p.input.borrow_mut().push_back(Input::Key(0x0D, true));
        for k in [0x86, 0x0D] {
            assert_ne!(p.core("GetAsyncKeyState", &[k]) & 0x8000, 0);
        }
    }

    #[test]
    fn a_window_keeps_its_name_its_words_and_its_function() {
        let (p, _) = program();
        let h = open(&p, 0, [0, 0, 10, 10], 0);
        let to = p.room(64);
        assert_eq!(p.core("GetWindowTextW", &[h, to, 6]), 5);
        assert_eq!(
            Cx::new(&p, to).wide(to),
            "Eight".encode_utf16().collect::<Vec<_>>()
        );
        assert_eq!(p.core("SetWindowLongW", &[h, 0, 77]), 0);
        assert_eq!(p.core("GetWindowLongW", &[h, 0]), 77);
        assert_eq!(p.core("GetWindowLongW", &[h, 4]), 0); // (it has four bytes)
        assert_eq!(p.error.get(), BAD_WINDOW);
        assert_eq!(
            p.core("GetWindowLongW", &[h, (-4i32).cast_unsigned()]),
            PROC
        );
        assert_eq!(p.core("FindWindowW", &[p.wide("pool"), 0]), h);
        assert_eq!(p.core("IsWindowVisible", &[h]), 0);
    }

    #[test]
    fn one_that_never_says_it_painted_is_still_seen_and_rests() {
        let mut p = program().0;
        p.script = Box::new(|p, _, [h, m, w, l]| {
            if m == WM_PAINT {
                // (drawn on, and never said to be painted)
                let dc = p.core("GetDC", &[h]);
                p.core("SetPixel", &[dc, 3, 3, 0xFF]);
                p.core("ReleaseDC", &[h, dc]);
                return 0;
            }
            p.core("DefWindowProcW", &[h, m, w, l])
        });
        let h = open(&p, WS_VISIBLE, [0, 0, 240, 320], 0);
        let m = p.room(28);
        p.shown.borrow_mut().clear();
        for _ in 0..5 {
            assert_eq!(p.core("GetMessageW", &[m, 0, 0, 0]), 1);
            assert_eq!((p.word(m), p.word(m + 4)), (h, WM_PAINT));
            p.core("DispatchMessageW", &[m]);
        }
        assert!(p.shown.borrow().len() >= 3, "{:?}", p.shown.borrow());
    }
}
