//! The Axim opens in Tiles (R66; decided 2026-12-26: Tiles is the default). Explorer calls the X51v a Pictures folder (its own note,
//! `SniffedFolderType=Pictures`; what makes it do so isn't known: a pretend Axim full of pictures opened in Tiles) and those open in
//! large icons. The view of one folder has a documented door, `SHGetViewStatePropertyBag`: Tiles is written there once for each
//! Axim, with a mark of ours beside it, so a view the pick is later is never taken from the user. No other folder is touched.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::mpsc;
use std::time::Duration;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

/// Portable devices, as Windows lists them.
const PORTABLE: Guid = Guid(
    0x6AC2_7878,
    0xA6FA,
    0x4155,
    [0xBA, 0x85, 0xF9, 0x8F, 0x49, 0x1D, 0x4F, 0x33],
);
const PROPERTY_BAG: Guid = Guid(
    0x5527_2A00,
    0x42CB,
    0x11CE,
    [0x81, 0x35, 0x00, 0xAA, 0x00, 0x4B, 0xB8, 0x51],
);
/// This PC, before a device's path.
const THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}\\";
/// What Explorer may call the Axim: general,
/// pictures, music, videos, documents. Each keeps a view of its own.
const KINDS: [&str; 5] = [
    "Shell\\{5C4F28B5-F869-4E84-8E60-F11DB97C5CC7}",
    "Shell\\{B3690E58-E961-423B-B687-386EBFD83239}",
    "Shell\\{94D6DDCC-4A68-4175-A374-BD584A510B78}",
    "Shell\\{5FA96407-7E77-483C-AC93-691D05850DE8}",
    "Shell\\{7D49D726-3C21-4F05-99AA-FDC2C9474656}",
];
/// Tiles, as Explorer itself writes it (read from this PC, 2026-12-26).
const TILES: [(&str, i32); 3] = [("Mode", 6), ("LogicalViewMode", 2), ("IconSize", 48)];
const TILES_VID: &str = "{65F125E5-7BE1-4810-BA9D-D271C8432CE3}";
const MARK: &str = "LegacySyncTiles";
/// Per user, this folder only, nothing inherited.
const FLAGS: u32 = 0x8000_0005;

const VT_I4: u16 = 3;
const VT_BSTR: u16 = 8;
/// What a number comes back as (the registry's own kind).
const VT_UI4: u16 = 19;

/// `VARIANT`: 24 bytes on 64-bit Windows.
#[repr(C)]
struct Variant {
    vt: u16,
    reserved: [u16; 3],
    value: u64,
    more: u64,
}

type Pidl = *mut c_void;
type Method = unsafe extern "system" fn();
type OnDevice = unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut c_void, u32) -> u32;

/// `CM_NOTIFY_FILTER` for an interface class: its union is 400 bytes.
#[repr(C)]
struct Filter {
    size: u32,
    flags: u32,
    kind: u32,
    reserved: u32,
    class: Guid,
    rest: [u8; 384],
}

#[link(name = "cfgmgr32")]
unsafe extern "system" {
    fn CM_Get_Device_Interface_List_SizeW(
        len: *mut u32,
        class: *const Guid,
        id: *const u16,
        flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_ListW(
        class: *const Guid,
        id: *const u16,
        list: *mut u16,
        len: u32,
        flags: u32,
    ) -> u32;
    fn CM_Register_Notification(
        filter: *const c_void,
        context: *mut c_void,
        call: OnDevice,
        out: *mut *mut c_void,
    ) -> u32;
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn SHParseDisplayName(
        name: *const u16,
        bind: *mut c_void,
        out: *mut Pidl,
        ask: u32,
        got: *mut u32,
    ) -> i32;
}
#[link(name = "shlwapi")]
unsafe extern "system" {
    fn SHGetViewStatePropertyBag(
        folder: Pidl,
        bag: *const u16,
        flags: u32,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> i32;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, how: u32) -> i32;
    fn CoUninitialize();
    fn CoTaskMemFree(p: *mut c_void);
}
#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocString(s: *const u16) -> *mut u16;
    fn VariantClear(v: *mut Variant) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// `IPropertyBag`, let go when dropped.
struct Bag(*mut c_void);

impl Bag {
    fn open(folder: Pidl, kind: &str) -> Result<Self, String> {
        let mut p = null_mut();
        // SAFETY: a live folder id, a name ended by 0, the interface asked for.
        let hr = unsafe {
            SHGetViewStatePropertyBag(folder, wide(kind).as_ptr(), FLAGS, &PROPERTY_BAG, &mut p)
        };
        if hr < 0 || p.is_null() {
            return Err(format!("the Axim's view: {hr:#010x}"));
        }
        Ok(Self(p))
    }

    /// Entry `at` of the object's table.
    ///
    /// # Safety
    /// `at` is one of `IPropertyBag`'s five.
    unsafe fn method(&self, at: usize) -> Method {
        // SAFETY: a live COM object starts with its table's address.
        unsafe { *(*self.0.cast::<*const Method>()).add(at) }
    }

    /// A number kept there.
    fn get(&self, name: &str) -> Option<i32> {
        let mut v = Variant {
            vt: 0,
            reserved: [0; 3],
            value: 0,
            more: 0,
        };
        // SAFETY: IPropertyBag::Read (3); the answer is freed after.
        unsafe {
            let read: unsafe extern "system" fn(
                *mut c_void,
                *const u16,
                *mut Variant,
                *mut c_void,
            ) -> i32 = std::mem::transmute(self.method(3));
            let hr = read(self.0, wide(name).as_ptr(), &mut v, null_mut());
            let n = (hr >= 0 && matches!(v.vt, VT_I4 | VT_UI4))
                .then_some((v.value as u32).cast_signed());
            VariantClear(&mut v);
            n
        }
    }

    fn put(&self, name: &str, mut v: Variant) -> Result<(), String> {
        // SAFETY: IPropertyBag::Write (4) copies the value, freed after.
        let hr = unsafe {
            let write: unsafe extern "system" fn(*mut c_void, *const u16, *const Variant) -> i32 =
                std::mem::transmute(self.method(4));
            let hr = write(self.0, wide(name).as_ptr(), &v);
            VariantClear(&mut v);
            hr
        };
        if hr < 0 {
            return Err(format!("the Axim's view, {name}: {hr:#010x}"));
        }
        Ok(())
    }

    fn number(&self, name: &str, n: i32) -> Result<(), String> {
        self.put(
            name,
            Variant {
                vt: VT_I4,
                reserved: [0; 3],
                value: u64::from(n.cast_unsigned()),
                more: 0,
            },
        )
    }

    fn text(&self, name: &str, s: &str) -> Result<(), String> {
        // SAFETY: a string ended by 0; `put` frees the copy.
        let p = unsafe { SysAllocString(wide(s).as_ptr()) };
        self.put(
            name,
            Variant {
                vt: VT_BSTR,
                reserved: [0; 3],
                value: p as u64,
                more: 0,
            },
        )
    }
}

impl Drop for Bag {
    fn drop(&mut self) {
        // SAFETY: IUnknown::Release (2) of the one reference held.
        unsafe {
            let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(self.method(2));
            release(self.0);
        }
    }
}

/// Ours: the X51v as a portable device (ADR-0012's testing ID).
fn is_axim(path: &str) -> bool {
    path.to_ascii_lowercase()
        .contains("usb#vid_1209&pid_0001&mi_")
}

/// The paths of the Axims Windows shows as portable devices now.
fn axims() -> Vec<String> {
    let mut len = 0;
    // SAFETY: the class and a length to fill in; 0: those present.
    if unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, &PORTABLE, null_mut(), 0) } != 0 {
        return Vec::new();
    }
    let mut list = vec![0u16; len as usize];
    // SAFETY: `list` is `len` long.
    if unsafe { CM_Get_Device_Interface_ListW(&PORTABLE, null_mut(), list.as_mut_ptr(), len, 0) }
        != 0
    {
        return Vec::new();
    }
    list.split(|c| *c == 0)
        .map(String::from_utf16_lossy)
        .filter(|p| is_axim(p))
        .collect()
}

/// Tiles for one folder, unless it was given them before.
fn tile(folder: Pidl) -> Result<bool, String> {
    let mut new = false;
    for kind in KINDS {
        let bag = Bag::open(folder, kind)?;
        if bag.get(MARK) == Some(1) {
            continue;
        }
        for (name, n) in TILES {
            bag.number(name, n)?;
        }
        bag.text("Vid", TILES_VID)?;
        bag.number(MARK, 1)?;
        new = true;
    }
    Ok(new)
}

/// Tiles for the device at `path`, once. `Ok(false)`: done before.
fn set(path: &str) -> Result<bool, String> {
    let mut folder: Pidl = null_mut();
    let name = wide(&format!("{THIS_PC}{path}"));
    // SAFETY: a name ended by 0; the id is freed below.
    let hr = unsafe { SHParseDisplayName(name.as_ptr(), null_mut(), &mut folder, 0, null_mut()) };
    if hr < 0 || folder.is_null() {
        return Err(format!("the Axim isn't in This PC yet: {hr:#010x}"));
    }
    let done = tile(folder);
    // SAFETY: the id Windows allocated above.
    unsafe { CoTaskMemFree(folder) };
    done
}

/// Runs `f` on this thread with COM ready, as the shell's calls need.
fn with_com<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: paired below when it took; 2: an apartment of its own.
    let hr = unsafe { CoInitializeEx(null_mut(), 2) };
    let r = f();
    if hr >= 0 {
        // SAFETY: pairs the call that took.
        unsafe { CoUninitialize() };
    }
    r
}

/// Tiles for the device at `path` (the test Windows' pretend Axim).
///
/// # Errors
/// What Windows said.
pub fn set_for(path: &str) -> Result<bool, String> {
    with_com(|| set(path))
}

/// Tiles for every Axim connected now; it may still be on its way into
/// This PC, so a refusal is tried again for a few seconds.
pub fn set_now() {
    with_com(|| {
        for path in axims() {
            let mut last = Ok(false);
            for _ in 0..10 {
                last = set(&path);
                if last.is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            match last {
                Ok(true) => eprintln!("legacysync: the Axim opens in Tiles in Explorer"),
                Ok(false) => {}
                Err(e) => eprintln!("legacysync: {e}"),
            }
        }
    });
}

unsafe extern "system" fn on_device(
    _: *mut c_void,
    context: *mut c_void,
    action: u32,
    _: *mut c_void,
    _: u32,
) -> u32 {
    // 0: a device came. The work is another thread's: this one is Windows'.
    if action == 0 {
        // SAFETY: the sender `watch` leaked for the program's life.
        let _ = unsafe { &*context.cast::<mpsc::Sender<()>>() }.send(());
    }
    0
}

/// Now, and each time a portable device is plugged in, for as long as the
/// program runs. Windows calls: nothing is polled.
pub fn watch() {
    let (tell, told) = mpsc::channel::<()>();
    let _ = tell.send(());
    std::thread::spawn(move || {
        while told.recv().is_ok() {
            set_now();
        }
    });
    let filter = Filter {
        size: 416,
        flags: 0,
        kind: 0,
        reserved: 0,
        class: PORTABLE,
        rest: [0; 384],
    };
    let tell: *mut mpsc::Sender<()> = Box::into_raw(Box::new(tell));
    let mut handle = null_mut();
    // SAFETY: the filter is read during the call; `tell` is never freed.
    let r = unsafe {
        CM_Register_Notification(
            (&raw const filter).cast(),
            tell.cast(),
            on_device,
            &mut handle,
        )
    };
    if r != 0 {
        eprintln!("legacysync: Windows won't say when the Axim is plugged in ({r})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_axim_is_ours_and_the_layouts_are_windows_own() {
        assert!(is_axim(
            r"\\?\usb#vid_1209&pid_0001&mi_02#6&3469063b&0&0002#{6ac27878-a6fa-4155-ba85-f98f491d4f33}"
        ));
        assert!(is_axim(r"\\?\USB#VID_1209&PID_0001&MI_03#6&1"));
        assert!(!is_axim(r"\\?\usb#vid_18d1&pid_4ee1#1"));
        assert_eq!(size_of::<Variant>(), 24);
        assert_eq!(size_of::<Filter>(), 416);
    }

    /// Windows' own door, on a folder made for the test: Tiles is written
    /// once, and a view picked after it stays.
    #[test]
    fn tiles_once_then_the_owners_choice_stays() {
        let dir = std::env::temp_dir().join("legacysync-tiles-test");
        std::fs::create_dir_all(&dir).unwrap();
        with_com(|| {
            let mut folder: Pidl = null_mut();
            let name = wide(&dir.display().to_string());
            // SAFETY: a name ended by 0; freed below.
            let hr = unsafe {
                SHParseDisplayName(name.as_ptr(), null_mut(), &mut folder, 0, null_mut())
            };
            assert!(hr >= 0);
            // (the folder's name is the same each run: as if never seen)
            for kind in KINDS {
                Bag::open(folder, kind).unwrap().number(MARK, 0).unwrap();
            }
            assert_eq!(tile(folder), Ok(true));
            let bag = Bag::open(folder, KINDS[1]).unwrap();
            assert_eq!(bag.get("Mode"), Some(6));
            assert_eq!(bag.get("IconSize"), Some(48));
            // the user picks Details; the Axim is plugged in again
            bag.number("Mode", 4).unwrap();
            assert_eq!(tile(folder), Ok(false));
            let bag = Bag::open(folder, KINDS[1]).unwrap();
            assert_eq!(bag.get("Mode"), Some(4));
            // SAFETY: Windows' own allocation.
            unsafe { CoTaskMemFree(folder) };
        });
        let _ = std::fs::remove_dir(&dir);
    }
}
