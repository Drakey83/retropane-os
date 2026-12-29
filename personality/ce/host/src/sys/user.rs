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

use super::desk::{Class, Hot, Input, Sent, desk};
use super::{Cx, Sys, ask, gdi, library};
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
const LOOK: u32 = 10;
/// The action button's two keys (`VK_RETURN`, `VK_ACTION`).
const RETURN: u8 = 0x0D;
const ACTION: u8 = 0x86;
/// A key held comes again after this, then every so often, ms.
const HELD: u32 = 500;
const REPEAT: u32 = 60;
/// Two taps this near each other, in time (ms) and place, are a double one.
const DOUBLE: u32 = 500;
const NEAR: i32 = 12;

fn int(v: i32) -> u64 {
    u64::from(v.cast_unsigned())
}

/// A place as a message has it: two halves of a word.
fn pair(x: i32, y: i32) -> u32 {
    x.cast_unsigned() & 0xFFFF | y.cast_unsigned() << 16
}

fn now(cx: &Cx<'_>) -> u32 {
    cx.m.system(Sys::Clock, [0; 4])
}

/// A rectangle from the program.
pub fn rect(cx: &Cx<'_>, at: u32) -> Option<Rect> {
    let [l, t, r, b] = cx.words::<4>(if at == 0 { return None } else { at });
    let s = u32::cast_signed;
    Some(Rect::new(s(l), s(t), s(r), s(b)))
}

/// A rectangle for the program.
pub fn put_rect(cx: &Cx<'_>, at: u32, r: Rect) {
    cx.put(at, &[r.l, r.t, r.r, r.b].map(i32::cast_unsigned));
}

/// Window `h`'s function given a message, on its own thread; another
/// thread's window: its answer waited for.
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
fn run(cx: &Cx<'_>, function: u32, what: [u32; 4]) -> u32 {
    if function == 0 {
        default(cx, what)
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
fn close(cx: &Cx<'_>) {
    let front = desk(cx, |d| {
        let mut h = d.active;
        while let Some(p) = d.windows.get(h).map(|w| w.parent).filter(|&p| p != 0) {
            h = p;
        }
        h
    });
    if front == 0 || !post(cx, front, WM_CLOSE, 0, 0) {
        let me = cx.m.thread();
        desk(cx, |d| d.queue(me).quit(0));
    }
}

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
fn give_key(cx: &Cx<'_>, k: u8, down: bool, was: bool, time: u32) {
    const MOD_KEYUP: u32 = 0x1000;
    let hot = desk(cx, |d| d.hot.iter().rfind(|h| h.key == k).copied());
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
        let mut front = window;
        while let Some(p) = d.windows.get(front).map(|w| w.parent).filter(|&p| p != 0) {
            front = p;
        }
        let front = if !was && front != d.active { front } else { 0 };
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
    desk(cx, |d| d.next(me, window, range, time, take))
}

fn put_message(cx: &Cx<'_>, at: u32, m: &Message) {
    let (x, y) = m.at;
    let all = [m.window, m.message, m.w, m.l, m.time];
    cx.put(at, &all);
    cx.put(at + 20, &[x, y].map(i32::cast_unsigned));
}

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

fn peek_message(cx: &Cx<'_>) -> u64 {
    const REMOVE: u32 = 1;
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
    desk(cx, |d| d.next(me, 0, (0, 0), time, true))
}

/// A message handed to whom it is for.
pub fn hand(cx: &Cx<'_>, m: &Message) {
    give(cx, [m.window, m.message, m.w, m.l, m.time]);
}

fn dispatch(cx: &Cx<'_>) -> u64 {
    give(cx, cx.words::<5>(cx.n(0)))
}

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
fn translate(cx: &Cx<'_>) -> u64 {
    let [h, message, w, l] = cx.words::<4>(cx.n(0));
    if message != WM_KEYDOWN {
        return 0;
    }
    let c = match w {
        0x08 | 0x09 | 0x0D | 0x1B | 0x20 | 0x30..=0x39 => w,
        // (no Shift on the device: small letters)
        0x41..=0x5A => w + 0x20,
        _ => return 1,
    };
    post(cx, h, WM_CHAR, c, l);
    1
}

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

/// The first class's number, where a name may stand.
const ATOM: u32 = 0xC001;

fn class_name(cx: &Cx<'_>, at: u32) -> Vec<u16> {
    let mut name = if at >> 16 == 0 {
        Vec::new()
    } else {
        cx.wide(at)
    };
    small(&mut name);
    name
}

fn small(s: &mut [u16]) {
    for c in s {
        if (0x41..0x5B).contains(c) {
            *c += 0x20;
        }
    }
}

/// `CreateWindowExW`.
fn create(cx: &Cx<'_>) -> u64 {
    let [ex, class, name, style, x, y, w, h] = cx.words::<8>(cx.at(0));
    let [parent, menu, module, param] = cx.words::<4>(cx.at(8));
    let wanted = class_name(cx, class);
    let title = cx.wide(name);
    let me = cx.m.thread();
    gdi::screen(cx);
    let made = desk(cx, |d| {
        let k = if class >> 16 == 0 {
            class.checked_sub(ATOM).map(|k| k as usize)
        } else {
            d.classes.iter().position(|c| c.name == wanted)
        };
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
    u64::from(desk(cx, |d| d.windows.get(made).map_or(0, |_| made)))
}

/// The window told where it is and how large.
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
fn show(cx: &Cx<'_>, h: u32, on: bool) -> bool {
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
fn after(cx: &Cx<'_>, h: u32) -> u32 {
    desk(cx, |d| {
        let on = |&o: &u32| o != h && d.windows.is_shown(o);
        d.windows.inside(0).find(on).unwrap_or(0)
    })
}

/// `h` the window in front: those it concerns told, the keys its own.
fn activate(cx: &Cx<'_>, h: u32) {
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
fn focus(cx: &Cx<'_>, h: u32) -> u32 {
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
fn destroy(cx: &Cx<'_>, h: u32) -> bool {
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
    desk(cx, |d| {
        let mut gone = Vec::new();
        d.windows.close(h, &mut |o, w| gone.push((o, w.thread)));
        for (o, thread) in gone {
            d.queue(usize::from(thread)).forget(o);
            d.words.retain(|w| w.0 != o);
            d.hot.retain(|k| k.window != o);
            for held in [&mut d.focus, &mut d.active, &mut d.capture] {
                if *held == o {
                    *held = 0;
                }
            }
        }
    });
    true
}

/// `SetWindowPos`: a window, over which, where, how large, what to leave.
fn set_place(cx: &Cx<'_>, h: u32, over: u32, [x, y, w, t]: [i32; 4], flags: u32) -> bool {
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
fn default(cx: &Cx<'_>, [h, message, w, l]: [u32; 4]) -> u32 {
    match message {
        WM_CLOSE => {
            destroy(cx, h);
        }
        WM_PAINT => {
            // (it paints nothing: only wiped)
            let (_, erase) = desk(cx, |d| d.windows.paint(h)).unwrap_or_default();
            if erase {
                erase_now(cx, h);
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
            let text = cx.wide(l);
            desk(cx, |d| {
                if let Some(own) = d.words.iter_mut().find(|o| o.0 == h) {
                    own.1 = text;
                }
            });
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

fn title(cx: &Cx<'_>, h: u32) -> Vec<u16> {
    desk(cx, |d| {
        d.words.iter().find(|o| o.0 == h).map(|o| o.1.clone())
    })
    .unwrap_or_default()
}

/// `h` told to wipe itself. Whether it did.
fn erase_now(cx: &Cx<'_>, h: u32) -> bool {
    let dc = gdi::open_window(cx, h);
    let did = send(cx, h, WM_ERASEBKGND, dc, 0) != 0;
    gdi::close(cx, dc);
    did
}

/// `BeginPaint`: a window, where to tell.
fn begin_paint(cx: &Cx<'_>) -> u64 {
    let (h, to) = (cx.n(0), cx.n(1));
    let Some((part, erase)) = desk(cx, |d| d.windows.paint(h)) else {
        cx.m.error(BAD_WINDOW);
        return 0;
    };
    let erase = erase && !erase_now(cx, h);
    let dc = gdi::open_window(cx, h);
    cx.put(to, &[dc, u32::from(erase)]);
    put_rect(cx, to + 8, part);
    u64::from(dc)
}

fn end_paint(cx: &Cx<'_>) -> u64 {
    gdi::close(cx, cx.word(cx.n(1)));
    1
}

/// `UpdateWindow`: it paints now, if it is to.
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

/// `GetWindowLongW` and `SetWindowLongW`: a window, which word, and what it
/// is to be.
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

/// `RegisterHotKey`: a window, its number, what with, the key.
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

fn no_hot_key(cx: &Cx<'_>) -> u64 {
    let (window, id) = (cx.n(0), cx.n(1));
    desk(cx, |d| {
        let n = d.hot.len();
        d.hot.retain(|o| (o.window, o.id) != (window, id));
        u64::from(d.hot.len() < n)
    })
}

/// `SetTimer`: a window, a number, how often, a function.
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

fn kill_timer(cx: &Cx<'_>) -> u64 {
    let me = cx.m.thread();
    desk(cx, |d| u64::from(d.queue(me).kill_timer(cx.n(0), cx.n(1))))
}

/// `FindWindowW`: a class, a name; either may be null.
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
fn enable(cx: &Cx<'_>) -> u64 {
    let (h, on) = (cx.n(0), cx.n(1) != 0);
    let was = desk(cx, |d| {
        let w = d.windows.get_mut(h)?;
        let off = w.style & WS_DISABLED != 0;
        w.style = w.style & !WS_DISABLED | if on { 0 } else { WS_DISABLED };
        Some(off)
    });
    if was == Some(on) {
        send(cx, h, WM_ENABLE, u32::from(on), 0);
    }
    u64::from(was == Some(true))
}

/// `GetWindow`: a window, which: first, last, next, one before, its owner,
/// its first inside.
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

library!(Dll::Coredll, LIST, FUNS, 0, {
    "RegisterClassW" => register,
    "UnregisterClassW" => |c| {
        let name = class_name(c, c.n(0));
        // (its place stays: other classes are named by theirs)
        desk(c, |d| d.classes.iter_mut().find(|k| k.name == name).map(|k| k.name = alloc::vec![0]))
            .map_or(0, |()| 1)
    },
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
    "SendNotifyMessageW" => |c| u64::from(post(c, c.n(0), c.n(1), c.n(2), c.n(3))),
    "PostQuitMessage" => |c| {
        let me = c.m.thread();
        desk(c, |d| d.queue(me).quit(c.n(0)));
        0
    },
    "BeginPaint" => begin_paint,
    "EndPaint" => end_paint,
    "InvalidateRect" => invalidate,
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
    "GetParent" => |c| u64::from(desk(c, |d| d.windows.get(c.n(0)).map_or(0, |w| w.parent))),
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
    "ShowCursor" => nothing,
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
}
