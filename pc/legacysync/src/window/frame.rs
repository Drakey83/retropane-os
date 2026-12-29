//! LegacySync's window and its ball by the clock (R786, ADR-0028).
//!
//! The textbook's borderless window loses Windows' shadow, its snapping and
//! its sizing. Ours stays a whole Windows window (all three kept) whose
//! title bar is given back to the page, which draws its own in our glass.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use super::shell;
use super::webview::{self, Rect, View};
use crate::capture::mp4::wide;

type Ptr = *mut c_void;
type Proc = unsafe extern "system" fn(Ptr, u32, usize, isize) -> isize;

#[repr(C)]
struct Class {
    size: u32,
    style: u32,
    proc: Proc,
    extra: [i32; 2],
    instance: Ptr,
    icon: Ptr,
    cursor: Ptr,
    background: Ptr,
    menu: *const u16,
    name: *const u16,
    small: Ptr,
}

#[repr(C)]
#[derive(Default)]
struct Msg {
    words: [usize; 6],
}

#[repr(C)]
struct MinMax {
    reserved: [i32; 2],
    max_size: [i32; 2],
    max_at: [i32; 2],
    min_track: [i32; 2],
    max_track: [i32; 2],
}

/// `NOTIFYICONDATAW`.
#[repr(C)]
struct Tray {
    size: u32,
    window: Ptr,
    id: u32,
    flags: u32,
    message: u32,
    icon: Ptr,
    tip: [u16; 128],
    state: [u32; 2],
    info: [u16; 256],
    version: u32,
    title: [u16; 64],
    info_flags: u32,
    guid: [u32; 4],
    balloon: Ptr,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassExW(c: *const Class) -> u16;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Ptr,
        menu: Ptr,
        instance: Ptr,
        data: Ptr,
    ) -> Ptr;
    fn DefWindowProcW(h: Ptr, m: u32, w: usize, l: isize) -> isize;
    fn GetMessageW(m: *mut Msg, h: Ptr, from: u32, to: u32) -> i32;
    fn TranslateMessage(m: *const Msg) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn ShowWindow(h: Ptr, how: i32) -> i32;
    fn SetForegroundWindow(h: Ptr) -> i32;
    fn GetClientRect(h: Ptr, r: *mut Rect) -> i32;
    fn SetWindowPos(h: Ptr, after: Ptr, x: i32, y: i32, w: i32, hh: i32, flags: u32) -> i32;
    fn SetTimer(h: Ptr, id: usize, ms: u32, f: Ptr) -> usize;
    fn PostMessageW(h: Ptr, m: u32, w: usize, l: isize) -> i32;
    fn SendMessageW(h: Ptr, m: u32, w: usize, l: isize) -> isize;
    fn ReleaseCapture() -> i32;
    fn FindWindowW(class: *const u16, title: *const u16) -> Ptr;
    fn LoadCursorW(i: Ptr, name: *const u16) -> Ptr;
    fn CreateIcon(
        i: Ptr,
        w: i32,
        h: i32,
        planes: u8,
        bits: u8,
        and: *const u8,
        xor: *const u8,
    ) -> Ptr;
    fn DestroyIcon(i: Ptr) -> i32;
    fn IsZoomed(h: Ptr) -> i32;
    fn IsWindowVisible(h: Ptr) -> i32;
    fn IsIconic(h: Ptr) -> i32;
    fn GetDpiForWindow(h: Ptr) -> u32;
    fn GetDpiForSystem() -> u32;
    fn GetSystemMetricsForDpi(k: i32, dpi: u32) -> i32;
    fn SetProcessDpiAwarenessContext(c: isize) -> i32;
    fn CreatePopupMenu() -> Ptr;
    fn AppendMenuW(m: Ptr, flags: u32, id: usize, text: *const u16) -> i32;
    fn TrackPopupMenu(m: Ptr, flags: u32, x: i32, y: i32, r: i32, h: Ptr, rect: Ptr) -> i32;
    fn DestroyMenu(m: Ptr) -> i32;
    fn GetCursorPos(p: *mut [i32; 2]) -> i32;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(what: u32, t: *mut Tray) -> i32;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(r: Ptr, how: u32) -> i32;
}

const CLASS: &str = "RetroPane LegacySync";
const WM_TRAY: u32 = 0x8001;
const WM_SHOW: u32 = 0x8002;
const WM_LIVE: u32 = 0x8003;
const TICK: usize = 1;
/// The window's size at 96 dpi: the page's own drawing.
const SIZE: [i32; 2] = [800, 690];
const LEAST: [i32; 2] = [720, 560];

/// What runs the window: told when the page asks something, and asked what
/// the page should show.
pub(super) trait Desk {
    /// The page said `line`.
    fn heard(&mut self, line: &str, to: &Window);
    /// Every quarter second: what to tell the page, if it changed.
    fn tick(&mut self, to: &Window);
    /// The X51v's screen changed ([`hail`]).
    fn live(&mut self, to: &Window);
    /// Folders the page reads from, each under its name.
    fn folders(&self) -> Vec<(&'static str, PathBuf)>;
}

/// The window, as the desk uses it.
#[derive(Clone, Copy)]
pub(super) struct Window {
    h: Ptr,
    view: Option<View>,
}

struct Held {
    win: Window,
    desk: Box<dyn Desk>,
    icon: [Ptr; 2],
    lit: bool,
    in_tray: bool,
    tray_back: u32,
    wrong: Option<String>,
}

thread_local! {
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

/// `f` with what the window holds (nothing while it is already held: a
/// message inside a message is Windows' own business).
fn held<T>(f: impl FnOnce(&mut Held) -> T) -> Option<T> {
    HELD.with(|h| h.try_borrow_mut().ok()?.as_mut().map(f))
}

impl Window {
    /// `json` handed to the page.
    pub(super) fn tell(&self, json: &str) {
        if let Some(v) = self.view {
            v.tell(json);
        }
    }

    /// Whether anyone can see it.
    pub(super) fn seen(&self) -> bool {
        // SAFETY: our window.
        self.view.is_some() && unsafe { IsWindowVisible(self.h) != 0 }
    }

    /// Whether it is open on the desktop, not down in the taskbar.
    pub(super) fn open(&self) -> bool {
        // SAFETY: our window.
        self.seen() && unsafe { IsIconic(self.h) == 0 }
    }

    /// Brought to the front.
    pub(super) fn show(&self) {
        // SAFETY: our window; messages to ourselves.
        unsafe { PostMessageW(self.h, WM_SHOW, 0, 0) };
    }

    /// One of the title bar's jobs.
    pub(super) fn bar(&self, what: &str) {
        const SC_MINIMIZE: usize = 0xF020;
        const SC_MAXIMIZE: usize = 0xF030;
        const SC_RESTORE: usize = 0xF120;
        const WM_SYSCOMMAND: u32 = 0x112;
        const WM_NCLBUTTONDOWN: u32 = 0xA1;
        // SAFETY: our window; each is posted, so this call is over before
        // Windows' own moving or sizing starts.
        unsafe {
            let post = |m, w| PostMessageW(self.h, m, w, 0);
            match what {
                "min" => post(WM_SYSCOMMAND, SC_MINIMIZE),
                "max" if IsZoomed(self.h) != 0 => post(WM_SYSCOMMAND, SC_RESTORE),
                "max" => post(WM_SYSCOMMAND, SC_MAXIMIZE),
                "close" => post(0x10, 0),
                "drag" => {
                    ReleaseCapture();
                    post(WM_NCLBUTTONDOWN, 2)
                }
                "top" => {
                    ReleaseCapture();
                    post(WM_NCLBUTTONDOWN, 12)
                }
                _ => 0,
            };
        }
    }

    /// The window, for Windows' own over it.
    pub(super) fn handle(&self) -> Ptr {
        self.h
    }

    /// Windows' notice from the ball: `title` and `text` (R894).
    pub(super) fn notice(&self, title: &str, text: &str) {
        NOTICE.with(|b| *b.borrow_mut() = Some((title.to_string(), text.to_string())));
    }

    /// The ball by the clock: green when the X51v is here, with `tip`.
    pub(super) fn ball(&self, lit: bool, tip: &str) {
        // (held already by the caller: the words are put for the next tick)
        BALL.with(|b| *b.borrow_mut() = Some((lit, tip.to_string())));
    }
}

thread_local! {
    static BALL: RefCell<Option<(bool, String)>> = const { RefCell::new(None) };
    static NOTICE: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

/// The window of this number ([`Window::handle`]) told, from any thread,
/// that the X51v's screen changed.
pub(super) fn hail(h: usize) {
    // SAFETY: a message to a window; one gone refuses it.
    unsafe { PostMessageW(h as Ptr, WM_LIVE, 0, 0) };
}

/// Windows' own notice from the ball by the clock (R894: a recording here
/// and its video made, said where the user is, the window hidden or not):
/// `title`, and `text` under it. A press on it opens the window.
fn notice(h: Ptr, icon: Ptr, title: &str, text: &str) -> bool {
    let mut t = Tray {
        size: u32::try_from(size_of::<Tray>()).unwrap_or(0),
        window: h,
        id: 1,
        // NIF_INFO alone: the icon and the tip stay as they are
        flags: 0x10,
        message: WM_TRAY,
        icon,
        tip: [0; 128],
        state: [0; 2],
        info: [0; 256],
        version: 0,
        title: [0; 64],
        // NIIF_INFO
        info_flags: 1,
        guid: [0; 4],
        balloon: null_mut(),
    };
    for (d, s) in t.info[..255].iter_mut().zip(text.encode_utf16()) {
        *d = s;
    }
    for (d, s) in t.title[..63].iter_mut().zip(title.encode_utf16()) {
        *d = s;
    }
    // SAFETY: a whole NOTIFYICONDATAW, its size said; NIM_MODIFY.
    unsafe { Shell_NotifyIconW(1, &raw mut t) != 0 }
}

fn tray(h: Ptr, what: u32, icon: Ptr, tip: &str) -> bool {
    let mut t = Tray {
        size: u32::try_from(size_of::<Tray>()).unwrap_or(0),
        window: h,
        id: 1,
        flags: 1 | 2 | 4,
        message: WM_TRAY,
        icon,
        tip: [0; 128],
        state: [0; 2],
        info: [0; 256],
        version: 0,
        title: [0; 64],
        info_flags: 0,
        guid: [0; 4],
        balloon: null_mut(),
    };
    for (d, s) in t.tip[..127].iter_mut().zip(tip.encode_utf16()) {
        *d = s;
    }
    // SAFETY: a whole NOTIFYICONDATAW, its size said.
    unsafe { Shell_NotifyIconW(what, &raw mut t) != 0 }
}

/// The glass ball as an icon of `n` pixels: green, or gray.
fn icon(n: i32, lit: bool) -> Ptr {
    let px = super::ball::bgra(n as usize, lit);
    let and = vec![0u8; (n * n / 8 + n) as usize];
    // SAFETY: `n` by `n` pixels of 32 bits, and the mask's bits, both read
    // in the call.
    unsafe { CreateIcon(null_mut(), n, n, 1, 32, and.as_ptr(), px.as_ptr()) }
}

/// Runs the window until it is told to end; `hidden`: only its ball by the
/// clock at first. A LegacySync already running is brought to the front
/// instead (but for a try-out, `tried`, which is a window of its own).
pub(super) fn run(
    page: String,
    data: &Path,
    desk: Box<dyn Desk>,
    hidden: bool,
    tried: bool,
) -> Result<(), String> {
    let name = if tried {
        "RetroPane LegacySync try-out"
    } else {
        CLASS
    };
    let class = wide(name);
    // SAFETY: the Windows calls as their headers say; every text ends by 0
    // and outlives its call; the window's own state is this thread's.
    unsafe {
        let other = FindWindowW(class.as_ptr(), null());
        if !other.is_null() {
            PostMessageW(other, WM_SHOW, 0, 0);
            return Ok(());
        }
        SetProcessDpiAwarenessContext(-4);
        if CoInitializeEx(null_mut(), 2) < 0 {
            return Err("COM didn't start".into());
        }
        let dpi = GetDpiForSystem();
        let big = icon(GetSystemMetricsForDpi(11, dpi).max(32), true);
        let small = GetSystemMetricsForDpi(49, dpi).max(16);
        let icons = [icon(small, false), icon(small, true)];
        let c = Class {
            size: u32::try_from(size_of::<Class>()).unwrap_or(0),
            style: 0,
            proc,
            extra: [0; 2],
            instance: null_mut(),
            icon: big,
            cursor: LoadCursorW(null_mut(), 32512 as *const u16),
            background: null_mut(),
            menu: null(),
            name: class.as_ptr(),
            small: icons[1],
        };
        if RegisterClassExW(&raw const c) == 0 {
            return Err("the window's class was refused".into());
        }
        let s = |v: i32| v * dpi as i32 * shell::text_size() / 9600;
        let title = wide("LegacySync");
        // an ordinary window: caption, sizing frame, its three buttons'
        // jobs (WS_OVERLAPPEDWINDOW), clipped round the page
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            0x00CF_0000 | 0x0200_0000,
            i32::MIN,
            i32::MIN,
            s(SIZE[0]),
            s(SIZE[1]),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        );
        if h.is_null() {
            return Err("the window wasn't made".into());
        }
        let back = wide("TaskbarCreated");
        let in_tray = tray(h, 0, icons[0], "LegacySync");
        HELD.with(|x| {
            *x.borrow_mut() = Some(Held {
                win: Window { h, view: None },
                desk,
                icon: icons,
                lit: false,
                in_tray,
                tray_back: RegisterWindowMessageW(back.as_ptr()),
                wrong: None,
            });
        });
        // (the frame worked out again without its title bar)
        SetWindowPos(h, null_mut(), 0, 0, 0, 0, 0x20 | 1 | 2 | 4);
        webview::make(
            h,
            data,
            page,
            move |v| {
                held(|x| match v {
                    Ok(v) => {
                        x.win.view = Some(v);
                        for (name, dir) in x.desk.folders() {
                            v.folder(name, &dir);
                        }
                        fit(h, v);
                        x.desk.tick(&x.win);
                    }
                    Err(e) => x.wrong = Some(e),
                });
                if held(|x| x.wrong.is_some()) == Some(true) {
                    PostQuitMessage(1);
                }
            },
            move |line| {
                held(|x| {
                    let w = x.win;
                    x.desk.heard(&line, &w);
                    x.desk.tick(&w);
                });
            },
        )?;
        SetTimer(h, TICK, 250, null_mut());
        if !hidden {
            ShowWindow(h, 5);
        }
        let mut m = Msg::default();
        while GetMessageW(&raw mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&raw const m);
            DispatchMessageW(&raw const m);
        }
        tray(h, 2, null_mut(), "");
        let x = HELD.with(|x| x.borrow_mut().take());
        for i in icons.into_iter().chain([big]) {
            DestroyIcon(i);
        }
        match x.and_then(|x| x.wrong) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// The view over the whole client area, but a thin edge at the top where
/// the window is sized.
fn fit(h: Ptr, v: View) {
    let mut r = Rect::default();
    // SAFETY: our window.
    unsafe { GetClientRect(h, &raw mut r) };
    v.bounds(r);
}

unsafe extern "system" fn proc(h: Ptr, m: u32, w: usize, l: isize) -> isize {
    const DESTROY: u32 = 0x2;
    const MOVE: u32 = 0x3;
    const SIZE_: u32 = 0x5;
    const CLOSE: u32 = 0x10;
    const ERASE: u32 = 0x14;
    const MINMAX: u32 = 0x24;
    const CALCSIZE: u32 = 0x83;
    const TIMER: u32 = 0x113;
    const DPI: u32 = 0x2E0;
    // SAFETY: called by Windows for our window, each message's words as its
    // page says.
    unsafe {
        match m {
            // The title bar's height given to the page; the sides and the
            // bottom keep Windows' own (unseen) sizing edges.
            CALCSIZE if w != 0 => {
                let r = &mut *(l as *mut Rect);
                let top = r.top;
                let back = DefWindowProcW(h, m, w, l);
                let dpi = GetDpiForWindow(h);
                // (a whole-screen window hangs over its edges by the frame)
                r.top = if IsZoomed(h) != 0 {
                    top + GetSystemMetricsForDpi(33, dpi) + GetSystemMetricsForDpi(92, dpi)
                } else {
                    top
                };
                return back;
            }
            MINMAX => {
                let mm = &mut *(l as *mut MinMax);
                let dpi = GetDpiForWindow(h) as i32;
                mm.min_track = LEAST.map(|v| v * dpi * shell::text_size() / 9600);
                return 0;
            }
            SIZE_ => {
                held(|x| {
                    if let Some(v) = x.win.view {
                        v.visible(w != 1);
                        fit(h, v);
                    }
                });
                return 0;
            }
            MOVE => {
                held(|x| {
                    if let Some(v) = x.win.view {
                        v.moved();
                    }
                });
            }
            ERASE => return 1,
            DPI => {
                let r = &*(l as *const Rect);
                SetWindowPos(
                    h,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    4,
                );
                return 0;
            }
            // closed, it goes on by the clock (ActiveSync's way: the X51v
            // is served whether or not anyone looks)
            CLOSE => {
                ShowWindow(h, 0);
                return 0;
            }
            DESTROY => {
                PostQuitMessage(0);
                return 0;
            }
            TIMER => {
                held(|x| {
                    let win = x.win;
                    x.desk.tick(&win);
                    if let Some((lit, tip)) = BALL.with(|b| b.borrow_mut().take()) {
                        x.lit = lit;
                        let how = u32::from(x.in_tray);
                        x.in_tray |= tray(h, how, x.icon[usize::from(lit)], &tip);
                    }
                    if x.in_tray
                        && let Some((title, text)) = NOTICE.with(|b| b.borrow_mut().take())
                    {
                        notice(h, x.icon[usize::from(x.lit)], &title, &text);
                    }
                });
                return 0;
            }
            WM_LIVE => {
                held(|x| {
                    let win = x.win;
                    x.desk.live(&win);
                });
                return 0;
            }
            WM_SHOW => {
                ShowWindow(h, 9);
                ShowWindow(h, 5);
                SetForegroundWindow(h);
                return 0;
            }
            WM_TRAY => {
                match l as u32 & 0xFFFF {
                    // a press, or two; or on the notice (NIN_BALLOONUSERCLICK)
                    0x202 | 0x203 | 0x405 => {
                        SendMessageW(h, WM_SHOW, 0, 0);
                    }
                    0x205 => menu(h),
                    _ => {}
                }
                return 0;
            }
            _ => {
                // Explorer started again: its tray is new
                let again = held(|x| {
                    (m == x.tray_back && m != 0).then(|| {
                        x.in_tray = tray(h, 0, x.icon[usize::from(x.lit)], "LegacySync");
                    })
                });
                if again.flatten().is_some() {
                    return 0;
                }
            }
        }
        DefWindowProcW(h, m, w, l)
    }
}

/// The ball's menu.
fn menu(h: Ptr) {
    // SAFETY: a menu made, shown and freed here, over our window.
    unsafe {
        let m = CreatePopupMenu();
        let items = ["Open LegacySync", "Sync now", "Exit"].map(wide);
        for (i, t) in items.iter().enumerate() {
            if i == 2 {
                AppendMenuW(m, 0x800, 0, null());
            }
            AppendMenuW(m, 0, i + 1, t.as_ptr());
        }
        let mut p = [0; 2];
        GetCursorPos(&raw mut p);
        // (so a press elsewhere closes it)
        SetForegroundWindow(h);
        let picked = TrackPopupMenu(m, 0x100 | 0x2, p[0], p[1], 0, h, null_mut());
        DestroyMenu(m);
        match picked {
            1 => {
                SendMessageW(h, WM_SHOW, 0, 0);
            }
            2 => {
                held(|x| {
                    let w = x.win;
                    x.desk.heard("sync", &w);
                });
            }
            3 => PostQuitMessage(0),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows' structures at the lengths its headers give them.
    #[test]
    fn the_structures_are_windows_own_lengths() {
        assert_eq!(size_of::<Tray>(), 976);
        assert_eq!(size_of::<Class>(), 80);
        assert_eq!(size_of::<Msg>(), 48);
        assert_eq!(size_of::<MinMax>(), 40);
    }
}
