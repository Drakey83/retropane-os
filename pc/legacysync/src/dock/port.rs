//! The X51v's serial port as Windows lists it: found by its interface (no
//! `COM` number, no WMI), opened by that name, and its coming and going
//! told by Windows as it happens.
//!
//! Rule 0, measured 2026-12-25 on the busy PC, X51v docked: the relay's
//! question for the port (WMI's list of every device) took 684 ms and it
//! asked twice a second while the X51v was away; this list takes 0.04 ms,
//! and nothing is asked while it is away: Windows says when it is back.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use super::talk;
use crate::capture::mp4::{Guid, wide};

type Ptr = *mut c_void;

/// `GUID_DEVINTERFACE_COMPORT`.
static COMPORT: Guid = Guid(
    0x86e0_d1e0,
    0x8089,
    0x11d0,
    [0x9c, 0xe4, 0x08, 0x00, 0x3e, 0x30, 0x1f, 0x73],
);

/// `CM_NOTIFY_FILTER`, for an interface's class.
#[repr(C)]
struct Filter {
    size: u32,
    flags: u32,
    kind: u32,
    reserved: u32,
    of: Of,
}
#[repr(C)]
union Of {
    class: Guid,
    handle: Ptr,
    instance: [u16; 200],
}
/// `DCB`.
#[repr(C)]
#[derive(Default)]
struct Dcb {
    size: u32,
    baud: u32,
    bits: u32,
    reserved: u16,
    xon: u16,
    xoff: u16,
    data: u8,
    parity: u8,
    stop: u8,
    chars: [u8; 5],
    reserved1: u16,
}

type Told = unsafe extern "system" fn(Ptr, Ptr, u32, Ptr, u32) -> u32;

#[link(name = "cfgmgr32")]
unsafe extern "system" {
    fn CM_Get_Device_Interface_List_SizeW(
        n: *mut u32,
        class: *const Guid,
        device: *const u16,
        flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_ListW(
        class: *const Guid,
        device: *const u16,
        out: *mut u16,
        n: u32,
        flags: u32,
    ) -> u32;
    fn CM_Register_Notification(f: *const c_void, ctx: Ptr, told: Told, out: *mut Ptr) -> u32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: Ptr,
        how: u32,
        flags: u32,
        like: Ptr,
    ) -> Ptr;
    fn SetCommState(h: Ptr, d: *const Dcb) -> i32;
    fn SetCommTimeouts(h: Ptr, t: *const [u32; 5]) -> i32;
    fn SetupComm(h: Ptr, incoming: u32, outgoing: u32) -> i32;
    fn PurgeComm(h: Ptr, what: u32) -> i32;
    fn ReadFile(h: Ptr, b: *mut u8, n: u32, got: *mut u32, o: Ptr) -> i32;
    fn WriteFile(h: Ptr, b: *const u8, n: u32, put: *mut u32, o: Ptr) -> i32;
    fn CloseHandle(h: Ptr) -> i32;
}

/// Whether `interface` is the X51v's OS's port. The loader's device has
/// several interfaces (`MI_`) and is never this program's.
#[must_use]
pub fn is_os(interface: &str) -> bool {
    let i = interface.to_ascii_uppercase();
    i.contains("USB#VID_1209&PID_0001#")
}

/// The OS's port, if it is here now.
#[must_use]
pub fn find() -> Option<String> {
    // (one may come between the two calls: asked again)
    for _ in 0..3 {
        let mut n = 0u32;
        // SAFETY: the list is written into a buffer of the length given.
        let list = unsafe {
            if CM_Get_Device_Interface_List_SizeW(
                &raw mut n,
                &raw const COMPORT,
                std::ptr::null(),
                0,
            ) != 0
            {
                return None;
            }
            let mut b = vec![0u16; n as usize + 1];
            if CM_Get_Device_Interface_ListW(
                &raw const COMPORT,
                std::ptr::null(),
                b.as_mut_ptr(),
                n,
                0,
            ) != 0
            {
                continue;
            }
            b
        };
        return list
            .split(|&c| c == 0)
            .map(String::from_utf16_lossy)
            .find(|s| is_os(s));
    }
    None
}

/// Told by Windows when a serial port comes or goes.
#[derive(Clone)]
pub struct Changes(Arc<(Mutex<bool>, Condvar)>);

impl Changes {
    /// From now for the program's life.
    #[must_use]
    pub fn watched() -> Self {
        unsafe extern "system" fn told(_: Ptr, ctx: Ptr, _: u32, _: Ptr, _: u32) -> u32 {
            // SAFETY: the pair `watched` leaked for the program's life.
            let c = unsafe { &*ctx.cast::<(Mutex<bool>, Condvar)>() };
            *c.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
            c.1.notify_all();
            0
        }
        let c = Arc::new((Mutex::new(false), Condvar::new()));
        let f = Filter {
            size: size_of::<Filter>() as u32,
            flags: 0,
            kind: 0,
            reserved: 0,
            of: Of { class: COMPORT },
        };
        let mut h: Ptr = std::ptr::null_mut();
        // SAFETY: the filter is read during the call; the context is a
        // count of the pair never given back, so it outlives every call.
        unsafe {
            let ctx = Arc::into_raw(c.clone()).cast_mut().cast();
            CM_Register_Notification((&raw const f).cast(), ctx, told, &raw mut h);
        }
        Self(c)
    }

    /// Waits for a change, `most` at most.
    pub fn wait(&self, most: Duration) {
        let m = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut m, _) = self
            .0
            .1
            .wait_timeout_while(m, most, |c| !*c)
            .unwrap_or_else(PoisonError::into_inner);
        *m = false;
    }
}

/// The port, open; closed when dropped.
pub struct Cable {
    h: Ptr,
    ms: u32,
}

impl Drop for Cable {
    fn drop(&mut self) {
        // SAFETY: our own handle, closed once.
        unsafe { CloseHandle(self.h) };
    }
}

impl Cable {
    /// Opens `interface`.
    ///
    /// # Errors
    /// Another program has it, or it just went.
    pub fn open(interface: &str) -> io::Result<Self> {
        const READ_WRITE: u32 = 0xC000_0000;
        const OPEN_EXISTING: u32 = 3;
        // SAFETY: the name is NUL-ended; the handle is checked and owned.
        unsafe {
            let h = CreateFileW(
                wide(interface).as_ptr(),
                READ_WRITE,
                0,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            );
            if h.is_null() || h as isize == -1 {
                return Err(io::Error::last_os_error());
            }
            let mut c = Self { h, ms: 0 };
            SetupComm(h, 64 << 10, 64 << 10);
            let d = Dcb {
                size: size_of::<Dcb>() as u32,
                baud: 115_200,
                // binary; DTR and RTS held on (the X51v answers only a
                // port somebody opened)
                bits: 1 | 1 << 4 | 1 << 12,
                data: 8,
                ..Dcb::default()
            };
            if SetCommState(h, &raw const d) == 0 {
                return Err(io::Error::last_os_error());
            }
            c.wait(250)?;
            // what an earlier program left unread is no question of now
            PurgeComm(h, 0x0F);
            Ok(c)
        }
    }

    /// A read gives what is there at once, or waits up to `ms` for the
    /// first of it; a write gives up after 5 s.
    fn wait(&mut self, ms: u32) -> io::Result<()> {
        if self.ms == ms {
            return Ok(());
        }
        let t = [u32::MAX, u32::MAX, ms.max(1), 0, 5_000];
        // SAFETY: our handle; `COMMTIMEOUTS` is five numbers.
        if unsafe { SetCommTimeouts(self.h, &raw const t) } == 0 {
            return Err(io::Error::last_os_error());
        }
        self.ms = ms;
        Ok(())
    }
}

impl talk::Port for Cable {
    fn read(&mut self, buf: &mut [u8], ms: u32) -> io::Result<usize> {
        self.wait(ms)?;
        let mut n = 0;
        // SAFETY: our handle; the buffer is given with its own length.
        let ok = unsafe {
            ReadFile(
                self.h,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &raw mut n,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(n as usize)
    }

    fn write_all(&mut self, mut b: &[u8]) -> io::Result<()> {
        while !b.is_empty() {
            let mut n = 0;
            // SAFETY: as above.
            let ok = unsafe {
                WriteFile(
                    self.h,
                    b.as_ptr(),
                    b.len().min(32 << 10) as u32,
                    &raw mut n,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            if n == 0 {
                return Err(io::ErrorKind::TimedOut.into());
            }
            b = &b[n as usize..];
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    /// The loader's port (measured on the PC) is never taken; the OS's
    /// is.
    #[test]
    fn the_loaders_port_is_not_the_oss() {
        let end = "#{86e0d1e0-8089-11d0-9ce4-08003e301f73}";
        assert!(!super::is_os(&format!(
            r"\\?\USB#VID_1209&PID_0001&MI_00#6&3469063B&0&0000{end}"
        )));
        assert!(!super::is_os(&format!(r"\\?\ACPI#PNP0501#0{end}")));
        assert!(super::is_os(&format!(
            r"\\?\USB#VID_1209&PID_0001#5&1A2B3C&0&4{end}"
        )));
    }

    #[test]
    fn the_structures_are_windows_own_lengths() {
        assert_eq!(size_of::<super::Dcb>(), 28);
        assert_eq!(size_of::<super::Filter>(), 416);
    }
}
