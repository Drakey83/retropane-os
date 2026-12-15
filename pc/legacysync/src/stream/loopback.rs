//! One program's sound, captured as it plays (docs/design/legacysync-hub.md,
//! step H3): Soloist's, never the PC's other sound.
//!
//! Rule 0: capture tools record the whole output device (WASAPI's plain
//! loopback, "Stereo Mix"), so every notification and video on the PC goes
//! to the X51v too, at the device's mix rate and format. Ours asks Windows
//! for one process tree's sound alone (the process-loopback virtual device,
//! Windows 10 build 20348 and later): the target is Soloist's process,
//! which LegacySync starts and so knows; Windows converts it to the rate
//! and format we name (16-bit stereo at the stream's rate), so nothing on
//! our side resamples. The capture wakes on Windows' event for each period
//! instead of polling, and a period Windows marks silent is written as
//! zeros without reading it. The same hand-written COM as `capture::mp4`:
//! nothing installed or linked.

#![allow(unsafe_code)]

use crate::capture::mp4::{Com, Guid, Hresult, wide};
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(test)]
mod tests;

// The SDK's own values (audioclient.h, audioclientactivationparams.h,
// mmdeviceapi.h of Windows Kits 10.0.26100).
const IID_IUNKNOWN: Guid = Guid(0, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IAGILE_OBJECT: Guid = Guid(
    0x94ea_2b94,
    0xe9cc,
    0x49e0,
    [0xc0, 0xff, 0xee, 0x64, 0xca, 0x8f, 0x5b, 0x90],
);
const IID_COMPLETION_HANDLER: Guid = Guid(
    0x41d9_49ab,
    0x9862,
    0x444a,
    [0x80, 0xf6, 0xc2, 0x61, 0x33, 0x4d, 0xa5, 0xeb],
);
const IID_IAUDIO_CLIENT: Guid = Guid(
    0x1cb9_ad4c,
    0xdbfa,
    0x4c32,
    [0xb1, 0x78, 0xc2, 0xf5, 0x68, 0xa7, 0x03, 0xb2],
);
const IID_IAUDIO_CAPTURE_CLIENT: Guid = Guid(
    0xc8ad_bd64,
    0xe71e,
    0x48a0,
    [0xa4, 0xde, 0x18, 0x5c, 0x39, 0x5c, 0xd3, 0x17],
);
/// `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`.
const PROCESS_LOOPBACK: &str = "VAD\\Process_Loopback";
const ACTIVATION_TYPE_PROCESS_LOOPBACK: u32 = 1;
const INCLUDE_TARGET_PROCESS_TREE: u32 = 0;
const VT_BLOB: u16 = 65;
const SHAREMODE_SHARED: u32 = 0;
const STREAMFLAGS_LOOPBACK: u32 = 0x0002_0000;
const STREAMFLAGS_EVENTCALLBACK: u32 = 0x0004_0000;
const STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;
const BUFFERFLAGS_SILENT: u32 = 0x2;
const E_NOINTERFACE: Hresult = 0x8000_4002_u32 as i32;
const WAIT_OBJECT_0: u32 = 0;
/// The capture's buffer: 200 ms (100 ns units), room for a late wake.
const BUFFER_HNS: i64 = 2_000_000;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn CreateEventW(attrs: *mut c_void, manual: i32, initial: i32, name: *const u16)
    -> *mut c_void;
    fn SetEvent(event: *mut c_void) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

/// `AUDIOCLIENT_ACTIVATION_PARAMS` with its process-loopback member.
#[repr(C)]
struct ActivationParams {
    kind: u32,
    pid: u32,
    mode: u32,
}

/// `PROPVARIANT` holding a `BLOB`.
#[repr(C)]
struct PropBlob {
    vt: u16,
    reserved: [u16; 3],
    size: u32,
    data: *const u8,
}

/// `WAVEFORMATEX` (packed to 1, as mmreg.h declares it).
#[repr(C, packed)]
struct WaveFormat {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_per_s: u32,
    align: u16,
    bits: u16,
    extra: u16,
}

/// Our `IActivateAudioInterfaceCompletionHandler`: it only sets an event,
/// and says it is agile (Windows requires that of it, calling it on a
/// thread of its own).
#[repr(C)]
struct Handler {
    table: *const HandlerTable,
    refs: AtomicU32,
    done: *mut c_void,
}

#[repr(C)]
struct HandlerTable {
    query: unsafe extern "system" fn(*mut Handler, *const Guid, *mut *mut c_void) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut Handler) -> u32,
    release: unsafe extern "system" fn(*mut Handler) -> u32,
    completed: unsafe extern "system" fn(*mut Handler, *mut c_void) -> Hresult,
}

fn same(a: &Guid, b: &Guid) -> bool {
    a.0 == b.0 && a.1 == b.1 && a.2 == b.2 && a.3 == b.3
}

unsafe extern "system" fn h_query(
    h: *mut Handler,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> Hresult {
    // SAFETY: Windows passes our object, a GUID and a slot.
    unsafe {
        let iid = &*iid;
        if same(iid, &IID_IUNKNOWN)
            || same(iid, &IID_IAGILE_OBJECT)
            || same(iid, &IID_COMPLETION_HANDLER)
        {
            h_add_ref(h);
            *out = h.cast();
            0
        } else {
            *out = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn h_add_ref(h: *mut Handler) -> u32 {
    // SAFETY: our live object.
    unsafe { (*h).refs.fetch_add(1, Ordering::AcqRel) + 1 }
}

unsafe extern "system" fn h_release(h: *mut Handler) -> u32 {
    // SAFETY: our live object, made by `Box::into_raw`; freed at the last
    // reference.
    unsafe {
        let left = (*h).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(h));
        }
        left
    }
}

unsafe extern "system" fn h_completed(h: *mut Handler, _op: *mut c_void) -> Hresult {
    // SAFETY: our live object; its event outlives the wait for it.
    unsafe { SetEvent((*h).done) };
    0
}

static HANDLER_TABLE: HandlerTable = HandlerTable {
    query: h_query,
    add_ref: h_add_ref,
    release: h_release,
    completed: h_completed,
};

fn ok(what: &str, hr: Hresult) -> Result<(), String> {
    if hr < 0 {
        Err(format!(
            "the sound capture: {what} failed (0x{:08X})",
            hr as u32
        ))
    } else {
        Ok(())
    }
}

/// A Windows event, closed when dropped.
struct Event(*mut c_void);

impl Event {
    fn new() -> Result<Self, String> {
        // SAFETY: an unnamed auto-reset event.
        let e = unsafe { CreateEventW(std::ptr::null_mut(), 0, 0, std::ptr::null()) };
        if e.is_null() {
            Err("the sound capture: no event".into())
        } else {
            Ok(Self(e))
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: our handle.
        unsafe { CloseHandle(self.0) };
    }
}

/// A function of a system DLL by name, as the type `F`.
fn export<F: Copy>(dll: &str, name: &[u8]) -> Result<F, String> {
    // SAFETY: a system DLL by name; a NUL-ended export name; `F` a function
    // pointer the size of the address (the caller's type, the SDK's
    // signature).
    unsafe {
        let h = LoadLibraryW(wide(dll).as_ptr());
        if h.is_null() {
            return Err(format!("the sound capture: {dll} isn't on this PC"));
        }
        let p = GetProcAddress(h, name.as_ptr().cast());
        if p.is_null() {
            return Err(format!(
                "the sound capture: this Windows has no {} (process capture needs Windows 10 build 20348 or later)",
                String::from_utf8_lossy(&name[..name.len() - 1])
            ));
        }
        Ok(std::mem::transmute_copy::<*mut c_void, F>(&p))
    }
}

/// One process tree's sound, 16-bit interleaved at the rate asked.
pub struct Loopback {
    client: Com,
    capture: Com,
    wake: Event,
    channels: u16,
}

// SAFETY: the audio client is free-threaded (Windows' audio objects are
// agile); one thread uses it at a time through `&mut self`.
unsafe impl Send for Loopback {}

impl Loopback {
    /// Starts capturing process `pid` and its children at `rate` Hz,
    /// `channels` channels, 16-bit.
    ///
    /// # Errors
    /// Windows too old for process capture, or the audio service refused.
    pub fn start(pid: u32, rate: u32, channels: u16) -> Result<Self, String> {
        type CoInit = unsafe extern "system" fn(*mut c_void, u32) -> Hresult;
        type Activate = unsafe extern "system" fn(
            *const u16,
            *const Guid,
            *const PropBlob,
            *mut c_void,
            *mut *mut c_void,
        ) -> Hresult;
        let co_init: CoInit = export("ole32.dll", b"CoInitializeEx\0")?;
        let activate: Activate = export("mmdevapi.dll", b"ActivateAudioInterfaceAsync\0")?;
        // SAFETY: the multithreaded apartment, joined (or already joined:
        // S_FALSE, or another model's RPC_E_CHANGED_MODE, both fine here:
        // the handler is agile).
        unsafe { co_init(std::ptr::null_mut(), 0) };

        let done = Event::new()?;
        let handler = Box::into_raw(Box::new(Handler {
            table: &HANDLER_TABLE,
            refs: AtomicU32::new(1),
            done: done.0,
        }));
        let params = ActivationParams {
            kind: ACTIVATION_TYPE_PROCESS_LOOPBACK,
            pid,
            mode: INCLUDE_TARGET_PROCESS_TREE,
        };
        let blob = PropBlob {
            vt: VT_BLOB,
            reserved: [0; 3],
            size: std::mem::size_of::<ActivationParams>() as u32,
            data: (&raw const params).cast(),
        };
        let mut op = std::ptr::null_mut();
        let path = wide(PROCESS_LOOPBACK);
        // SAFETY: the SDK's signature; every pointer live until the call
        // completes (we wait for it below).
        let hr = unsafe {
            activate(
                path.as_ptr(),
                &IID_IAUDIO_CLIENT,
                &blob,
                handler.cast(),
                &mut op,
            )
        };
        let r = ok("ActivateAudioInterfaceAsync", hr).and_then(|()| {
            // SAFETY: our event.
            if unsafe { WaitForSingleObject(done.0, 5_000) } != WAIT_OBJECT_0 {
                return Err("the sound capture: Windows didn't answer in 5 s".into());
            }
            let op = Com(op);
            let (mut hr2, mut unk) = (0, std::ptr::null_mut());
            // SAFETY: IActivateAudioInterfaceAsyncOperation::GetActivateResult (3).
            let hr = unsafe {
                op.method::<unsafe extern "system" fn(
                        *mut c_void,
                        *mut Hresult,
                        *mut *mut c_void,
                    ) -> Hresult>(3)(op.0, &mut hr2, &mut unk)
            };
            op.release();
            ok("GetActivateResult", hr)?;
            ok("activating the process capture", hr2)?;
            Ok(Com(unk))
        });
        // SAFETY: our reference, given back; Windows holds its own while it
        // needs one.
        unsafe { h_release(handler) };
        let client = r?;
        let started = Self::begin(client, rate, channels);
        if started.is_err() {
            client.release();
        }
        started
    }

    fn begin(client: Com, rate: u32, channels: u16) -> Result<Self, String> {
        if !(1..=2).contains(&channels) {
            return Err(format!("the sound capture: {channels} channels (1 or 2)"));
        }
        let align = channels * 2;
        let fmt = WaveFormat {
            tag: 1,
            channels,
            rate,
            bytes_per_s: rate * u32::from(align),
            align,
            bits: 16,
            extra: 0,
        };
        // SAFETY: IAudioClient::Initialize (3); the format read during the
        // call.
        ok("Initialize", unsafe {
            client.method::<unsafe extern "system" fn(
                *mut c_void,
                u32,
                u32,
                i64,
                i64,
                *const WaveFormat,
                *const Guid,
            ) -> Hresult>(3)(
                client.0,
                SHAREMODE_SHARED,
                STREAMFLAGS_LOOPBACK | STREAMFLAGS_EVENTCALLBACK | STREAMFLAGS_AUTOCONVERTPCM,
                BUFFER_HNS,
                0,
                &fmt,
                std::ptr::null(),
            )
        })?;
        let wake = Event::new()?;
        // SAFETY: IAudioClient::SetEventHandle (13); the event lives as
        // long as the client (both ours, dropped together).
        ok("SetEventHandle", unsafe {
            client.method::<unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult>(13)(
                client.0, wake.0,
            )
        })?;
        let mut cap = std::ptr::null_mut();
        // SAFETY: IAudioClient::GetService (14).
        ok("GetService", unsafe {
            client.method::<unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult>(14)(
                client.0,
                &IID_IAUDIO_CAPTURE_CLIENT,
                &mut cap,
            )
        })?;
        let capture = Com(cap);
        // SAFETY: IAudioClient::Start (10).
        if let Err(e) = ok("Start", unsafe {
            client.method::<unsafe extern "system" fn(*mut c_void) -> Hresult>(10)(client.0)
        }) {
            capture.release();
            return Err(e);
        }
        Ok(Self {
            client,
            capture,
            wake,
            channels,
        })
    }

    /// Waits up to `wait_ms` for sound, then appends every frame Windows
    /// has (interleaved samples) to `out`; the frames appended.
    ///
    /// # Errors
    /// The audio service stopped the capture.
    pub fn read(&mut self, out: &mut Vec<i16>, wait_ms: u32) -> Result<usize, String> {
        // SAFETY: our event. A timeout is no error: the program is quiet.
        unsafe { WaitForSingleObject(self.wake.0, wait_ms) };
        let ch = usize::from(self.channels);
        let mut total = 0;
        loop {
            let mut next = 0u32;
            // SAFETY: IAudioCaptureClient::GetNextPacketSize (5).
            ok("GetNextPacketSize", unsafe {
                self.capture
                    .method::<unsafe extern "system" fn(*mut c_void, *mut u32) -> Hresult>(5)(
                    self.capture.0,
                    &mut next,
                )
            })?;
            if next == 0 {
                return Ok(total);
            }
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
            // SAFETY: IAudioCaptureClient::GetBuffer (3); positions not asked.
            ok("GetBuffer", unsafe {
                self.capture.method::<unsafe extern "system" fn(
                    *mut c_void,
                    *mut *mut u8,
                    *mut u32,
                    *mut u32,
                    *mut u64,
                    *mut u64,
                ) -> Hresult>(3)(
                    self.capture.0,
                    &mut data,
                    &mut frames,
                    &mut flags,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            })?;
            let n = frames as usize * ch;
            if flags & BUFFERFLAGS_SILENT != 0 || data.is_null() {
                out.resize(out.len() + n, 0);
            } else {
                // SAFETY: Windows' buffer of `frames` frames of the format
                // we set, valid until ReleaseBuffer; 16-bit samples, its
                // alignment Windows' (read unaligned to be safe).
                let s = unsafe { std::slice::from_raw_parts(data.cast::<[u8; 2]>(), n) };
                out.extend(s.iter().map(|b| i16::from_le_bytes(*b)));
            }
            // SAFETY: IAudioCaptureClient::ReleaseBuffer (4), the frames read.
            ok("ReleaseBuffer", unsafe {
                self.capture
                    .method::<unsafe extern "system" fn(*mut c_void, u32) -> Hresult>(4)(
                    self.capture.0,
                    frames,
                )
            })?;
            total += frames as usize;
        }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        // SAFETY: IAudioClient::Stop (11), then both released.
        unsafe {
            self.client
                .method::<unsafe extern "system" fn(*mut c_void) -> Hresult>(11)(
                self.client.0
            )
        };
        self.capture.release();
        self.client.release();
    }
}
