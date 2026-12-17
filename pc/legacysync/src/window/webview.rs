//! Windows' own web view (the Edge engine every Windows 11 PC has), held by
//! hand-written COM: nothing installed, downloaded or linked.
//!
//! The usual way ships Microsoft's loader DLL beside the program. Ours
//! opens the engine the loader would have found: the folder is in the
//! registry, and the engine's own entry makes the environment.

#![allow(unsafe_code)]

use std::cell::Cell;
use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use crate::capture::mp4::{Com, Guid, Hresult, wide};

type Ptr = *mut c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> Ptr;
    fn GetProcAddress(m: Ptr, name: *const c_char) -> Ptr;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(p: Ptr);
}

/// A rectangle, as Windows lays it out.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Rect {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) right: i32,
    pub(super) bottom: i32,
}

const IID_IUNKNOWN: Guid = Guid(0, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
/// `ICoreWebView2_3`: folders given a name of their own.
static IID_WEBVIEW_3: Guid = Guid(
    0xa0d6_df20,
    0x3b92,
    0x416d,
    [0xaa, 0x0c, 0x43, 0x7a, 0x9c, 0x72, 0x78, 0x57],
);

/// What a call back from the engine does with its two words.
type Done = Box<dyn Fn(Ptr, Ptr) -> Hresult>;

/// One of the engine's callback interfaces: each has `Invoke` alone after
/// `IUnknown`, with two words; which one it is the engine knows by where it
/// was handed over.
#[repr(C)]
struct Back {
    table: *const BackTable,
    refs: Cell<u32>,
    done: Done,
}

#[repr(C)]
struct BackTable {
    query: unsafe extern "system" fn(*mut Back, *const Guid, *mut Ptr) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut Back) -> u32,
    release: unsafe extern "system" fn(*mut Back) -> u32,
    invoke: unsafe extern "system" fn(*mut Back, Ptr, Ptr) -> Hresult,
}

static BACK: BackTable = BackTable {
    query: back_query,
    add_ref: back_add,
    release: back_release,
    invoke: back_invoke,
};

unsafe extern "system" fn back_query(b: *mut Back, _: *const Guid, out: *mut Ptr) -> Hresult {
    // SAFETY: COM's contract: `b` is ours and alive, `out` is writable. The
    // only interfaces asked of it are IUnknown and the one it was made for.
    unsafe {
        back_add(b);
        *out = b.cast();
    }
    0
}
unsafe extern "system" fn back_add(b: *mut Back) -> u32 {
    // SAFETY: `b` is ours and alive; one thread (the window's) uses it.
    let r = unsafe { &(*b).refs };
    r.set(r.get() + 1);
    r.get()
}
unsafe extern "system" fn back_release(b: *mut Back) -> u32 {
    // SAFETY: as above; the last release frees what `back` boxed.
    unsafe {
        let r = &(*b).refs;
        r.set(r.get() - 1);
        let left = r.get();
        if left == 0 {
            drop(Box::from_raw(b));
        }
        left
    }
}
unsafe extern "system" fn back_invoke(b: *mut Back, x: Ptr, y: Ptr) -> Hresult {
    // SAFETY: `b` is ours, and held through the call by the engine.
    unsafe { ((*b).done)(x, y) }
}

/// A callback object, one reference held by the caller.
fn back(done: impl Fn(Ptr, Ptr) -> Hresult + 'static) -> Ptr {
    Box::into_raw(Box::new(Back {
        table: &raw const BACK,
        refs: Cell::new(1),
        done: Box::new(done),
    }))
    .cast()
}

/// The engine's DLL: the newest version's under the runtime's folder.
fn engine() -> Result<PathBuf, String> {
    let roots = ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"];
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for r in roots.iter().filter_map(std::env::var_os) {
        let dir = PathBuf::from(r).join(r"Microsoft\EdgeWebView\Application");
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Some(v) = version(&e.file_name().to_string_lossy()) else {
                continue;
            };
            let dll = e.path().join(r"EBWebView\x64\EmbeddedBrowserWebView.dll");
            if dll.is_file() && best.as_ref().is_none_or(|b| v > b.0) {
                best = Some((v, dll));
            }
        }
    }
    best.map(|b| b.1)
        .ok_or_else(|| "this PC has no Edge WebView2 (Windows Update brings it)".into())
}

/// A version's folder name, `159.0.4402.55`, as its numbers.
fn version(name: &str) -> Option<Vec<u32>> {
    let v: Option<Vec<u32>> = name.split('.').map(|n| n.parse().ok()).collect();
    v.filter(|v| v.len() == 4)
}

/// The web view in a window, once it is made.
#[derive(Clone, Copy)]
pub(super) struct View {
    controller: Com,
    web: Com,
}

type Call0 = unsafe extern "system" fn(Ptr) -> Hresult;

impl View {
    /// Filling `r` of its window.
    pub(super) fn bounds(self, r: Rect) {
        // SAFETY: ICoreWebView2Controller::put_Bounds (6).
        unsafe {
            self.controller
                .method::<unsafe extern "system" fn(Ptr, Rect) -> Hresult>(6)(
                self.controller.0, r
            );
        }
    }

    /// Shown, or not (a hidden one draws nothing).
    pub(super) fn visible(self, on: bool) {
        // SAFETY: ICoreWebView2Controller::put_IsVisible (4).
        unsafe {
            self.controller
                .method::<unsafe extern "system" fn(Ptr, i32) -> Hresult>(4)(
                self.controller.0,
                on.into(),
            );
        }
    }

    /// `json` handed to the page.
    pub(super) fn tell(self, json: &str) {
        let w = wide(json);
        // SAFETY: ICoreWebView2::PostWebMessageAsJson (32), `w` ended by 0.
        unsafe {
            self.web
                .method::<unsafe extern "system" fn(Ptr, *const u16) -> Hresult>(32)(
                self.web.0,
                w.as_ptr(),
            );
        }
    }

    /// The window moved (menus and the pen's keyboard follow).
    pub(super) fn moved(self) {
        // SAFETY: ICoreWebView2Controller::NotifyParentWindowPositionChanged
        // (23).
        unsafe { self.controller.method::<Call0>(23)(self.controller.0) };
    }

    /// `folder`'s files under `https://<name>/`, for the page alone.
    pub(super) fn folder(self, name: &str, folder: &Path) -> bool {
        let mut v3 = null_mut();
        let (n, f) = (wide(name), wide(&folder.display().to_string()));
        // SAFETY: IUnknown::QueryInterface (0), then
        // ICoreWebView2_3::SetVirtualHostNameToFolderMapping (71) with
        // COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW.
        unsafe {
            let q = self
                .web
                .method::<unsafe extern "system" fn(Ptr, *const Guid, *mut Ptr) -> Hresult>(0);
            if q(self.web.0, &raw const IID_WEBVIEW_3, &raw mut v3) < 0 || v3.is_null() {
                return false;
            }
            let v3 = Com(v3);
            let hr = v3
                .method::<unsafe extern "system" fn(Ptr, *const u16, *const u16, i32) -> Hresult>(
                    71,
                )(v3.0, n.as_ptr(), f.as_ptr(), 1);
            v3.release();
            hr >= 0
        }
    }
}

/// The engine's text, taken and freed.
///
/// # Safety
/// `p` is null, or a text ended by 0 from the COM allocator.
unsafe fn taken(p: *mut u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: by the caller.
    unsafe {
        let n = (0..).take_while(|&i| *p.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        CoTaskMemFree(p.cast());
        s
    }
}

/// Makes the web view in window `hwnd` with its own files in `data`, shows
/// `page`, then calls `ready` with it. Each message of the page goes to
/// `heard`. Everything runs on this thread, from its messages.
pub(super) fn make(
    hwnd: Ptr,
    data: &Path,
    page: String,
    ready: impl Fn(Result<View, String>) + 'static,
    heard: impl Fn(String) + 'static,
) -> Result<(), String> {
    let dll = engine()?;
    let name = wide(&dll.display().to_string());
    // SAFETY: the engine's own DLL, kept loaded; its entry's signature as
    // Microsoft's loader calls it.
    let create: unsafe extern "system" fn(bool, i32, *const u16, Ptr, Ptr) -> Hresult = unsafe {
        let m = LoadLibraryW(name.as_ptr());
        if m.is_null() {
            return Err(format!("{} wouldn't load", dll.display()));
        }
        let f = GetProcAddress(m, c"CreateWebViewEnvironmentWithOptionsInternal".as_ptr());
        if f.is_null() {
            return Err("this Edge WebView2 has no way in we know".into());
        }
        std::mem::transmute(f)
    };
    let ready = std::rc::Rc::new(ready);
    let heard = std::rc::Rc::new(heard);
    let page = std::rc::Rc::new(page);
    let env_done = back(move |hr, env| {
        if (hr as usize as Hresult) < 0 || env.is_null() {
            ready(Err(format!(
                "Edge WebView2 didn't start ({:#x})",
                hr as usize
            )));
            return 0;
        }
        let (ready, heard, page) = (ready.clone(), heard.clone(), page.clone());
        let made = back(move |hr, c| {
            if (hr as usize as Hresult) < 0 || c.is_null() {
                ready(Err(format!("the page has no view ({:#x})", hr as usize)));
                return 0;
            }
            ready(view(Com(c), &page, heard.clone()));
            0
        });
        let env = Com(env);
        // SAFETY: ICoreWebView2Environment::CreateCoreWebView2Controller (3);
        // the engine takes its own reference to the callback.
        unsafe {
            env.method::<unsafe extern "system" fn(Ptr, Ptr, Ptr) -> Hresult>(3)(env.0, hwnd, made);
            back_release(made.cast());
        }
        0
    });
    let data = wide(&data.display().to_string());
    // SAFETY: the texts and the callback outlive the call; the engine takes
    // its own reference.
    let hr = unsafe {
        let hr = create(true, 0, data.as_ptr(), null_mut(), env_done);
        back_release(env_done.cast());
        hr
    };
    if hr < 0 {
        return Err(format!("Edge WebView2 didn't start ({hr:#x})"));
    }
    Ok(())
}

/// The made controller's view, its page shown and listened to.
fn view(
    controller: Com,
    page: &str,
    heard: std::rc::Rc<impl Fn(String) + 'static>,
) -> Result<View, String> {
    type Add = unsafe extern "system" fn(Ptr, Ptr, *mut i64) -> Hresult;
    let mut web = null_mut();
    let text = wide(page);
    // SAFETY: the controller is alive in this call and kept by AddRef (1);
    // get_CoreWebView2 (25); the settings' switches by ICoreWebView2Settings'
    // order; add_WebMessageReceived (34); NavigateToString (6).
    unsafe {
        controller.method::<unsafe extern "system" fn(Ptr) -> u32>(1)(controller.0);
        let hr = controller.method::<unsafe extern "system" fn(Ptr, *mut Ptr) -> Hresult>(25)(
            controller.0,
            &raw mut web,
        );
        if hr < 0 || web.is_null() {
            return Err(format!("the view has no page ({hr:#x})"));
        }
        let web = Com(web);
        let mut set = null_mut();
        web.method::<unsafe extern "system" fn(Ptr, *mut Ptr) -> Hresult>(3)(web.0, &raw mut set);
        if !set.is_null() && std::env::var_os("LEGACYSYNC_DEV").is_none() {
            let set = Com(set);
            // the status bar (10), the developer's tools (12), the browser's
            // own menu (14), zoom (18): none of them a program's
            for k in [10, 12, 14, 18] {
                set.method::<unsafe extern "system" fn(Ptr, i32) -> Hresult>(k)(set.0, 0);
            }
            set.release();
        }
        let on = back(move |_, args| {
            let (args, mut p) = (Com(args), null_mut());
            // ICoreWebView2WebMessageReceivedEventArgs::
            // TryGetWebMessageAsString (5)
            args.method::<unsafe extern "system" fn(Ptr, *mut *mut u16) -> Hresult>(5)(
                args.0, &raw mut p,
            );
            let s = taken(p);
            if !s.is_empty() {
                heard(s);
            }
            0
        });
        let mut token = 0;
        web.method::<Add>(34)(web.0, on, &raw mut token);
        back_release(on.cast());
        web.method::<unsafe extern "system" fn(Ptr, *const u16) -> Hresult>(6)(
            web.0,
            text.as_ptr(),
        );
        Ok(View { controller, web })
    }
}

// (named so a reader can find them: every COM object answers to it)
const _: &Guid = &IID_IUNKNOWN;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_engine_is_by_number_not_by_text() {
        assert!(version("159.0.4402.55") > version("99.0.1.1"));
        assert_eq!(version("SetupMetrics"), None);
        assert_eq!(version("1.2.3"), None);
        assert_eq!(version("1.2.3.x"), None);
    }
}
