//! What an old Windows Mobile program sees of the system (ADR-0043,
//! docs/design/legacy-layer.md): the one place the loader, the system
//! libraries (`hal/ce`) and the PC's tools read it from.
//!
//! - [`numbers`]: every function's published number, library by library.
//! - [`Entry`], [`entry`], [`sorted`], [`Library`]: what we provide, bound
//!   by number or by name.
//! - [`traps`]: calls made by jumping to a reserved address, which every
//!   program built with Microsoft's tools ends with.
//! - [`handles`]: the handles a program holds.
//!
//! Rule 0. Windows Mobile and Wine keep every exported name in the library
//! they load (28 KB of text for `coredll`'s 1,847), and find a misspelled or
//! misnumbered export when a program breaks. Here a function is named once,
//! checked against the published list **while the image is built**, and what
//! the device carries for each function we provide is 12 bytes: its number,
//! a 32-bit hash of its name, its address. Names stay on the PC.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod handles;
pub mod numbers;
pub mod traps;

/// A system library of ours, by the name programs import it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dll {
    /// `coredll.dll`: the system calls, windows, drawing, the C library.
    Coredll,
    /// `aygshell.dll`: Pocket PC shell functions.
    Aygshell,
    /// `commctrl.dll`: the common controls.
    Commctrl,
    /// `ceshell.dll`: Explorer's functions.
    Ceshell,
    /// `gx.dll`: GAPI, a game's screen and buttons.
    Gx,
    /// `mmtimer.dll`: multimedia timers.
    Mmtimer,
    /// `libgles_cl.dll`: OpenGL ES 1.0 Common-Lite and EGL.
    Gles,
    /// `ws2.dll`: sockets.
    Ws2,
    /// `winsock.dll`: the older sockets.
    Winsock,
    /// `ole32.dll`: the component library.
    Ole32,
    /// `note_prj.dll`: a file to open or save under, asked for.
    NotePrj,
    /// `imgdecmp.dll`: pictures out of files.
    Imgdecmp,
    /// `sms.dll`: text messages.
    Sms,
    /// `wininet.dll`: the web, and the browser's store.
    Wininet,
    /// `cellcore.dll`: the phone's data link.
    Cellcore,
    /// `urlmon.dll`: files off the web.
    Urlmon,
    /// `iphlpapi.dll`: the network's addresses.
    Iphlpapi,
    /// `toolhelp.dll`: the programs that run.
    Toolhelp,
    /// `oleaut32.dll`: components' strings and values.
    Oleaut32,
}

/// `imgdecmp.dll`'s, by name.
const IMGDECMP: &[(&str, u16)] = &[("DecompressImageIndirect", 1)];

/// `sms.dll`'s that programs looked at import.
const SMS: &[(&str, u16)] = &[("SmsClose", 0), ("SmsOpen", 0), ("SmsSendMessage", 0)];

/// `wininet.dll`'s, the same.
const WININET: &[(&str, u16)] = &[
    ("FindCloseUrlCache", 0),
    ("FindFirstUrlCacheEntryExW", 0),
    ("FindFirstUrlCacheEntryW", 0),
    ("FindNextUrlCacheEntryExW", 0),
    ("FindNextUrlCacheEntryW", 0),
    ("HttpAddRequestHeadersW", 0),
    ("HttpEndRequestW", 0),
    ("HttpOpenRequestW", 0),
    ("HttpQueryInfoA", 0),
    ("HttpQueryInfoW", 0),
    ("HttpSendRequestExA", 0),
    ("HttpSendRequestExW", 0),
    ("HttpSendRequestW", 0),
    ("InternetCanonicalizeUrlW", 0),
    ("InternetCloseHandle", 0),
    ("InternetConnectW", 0),
    ("InternetCrackUrlW", 0),
    ("InternetErrorDlg", 0),
    ("InternetGetCookieW", 0),
    ("InternetGetLastResponseInfoW", 0),
    ("InternetOpenA", 0),
    ("InternetOpenUrlW", 0),
    ("InternetOpenW", 0),
    ("InternetQueryDataAvailable", 0),
    ("InternetQueryOptionW", 0),
    ("InternetReadFile", 0),
    ("InternetSetCookieA", 0),
    ("InternetSetCookieW", 0),
    ("InternetSetFilePointer", 0),
    ("InternetSetOptionW", 0),
    ("InternetSetStatusCallback", 0),
    ("InternetSetStatusCallbackW", 0),
    ("InternetTimeToSystemTimeW", 0),
    ("InternetWriteFile", 0),
];

/// `cellcore.dll`'s, which programs import by number: the phone's data link.
const CELLCORE: &[(&str, u16)] = &[
    ("#120", 120),
    ("#121", 121),
    ("#122", 122),
    ("#123", 123),
    ("#124", 124),
    ("#125", 125),
    ("#128", 128),
    ("#129", 129),
    ("#130", 130),
    ("#131", 131),
    ("#132", 132),
    ("#45", 45),
    ("#47", 47),
];

/// `urlmon.dll`'s that programs looked at import.
const URLMON: &[(&str, u16)] = &[
    ("CreateURLMoniker", 0),
    ("IsValidURL", 0),
    ("ObtainUserAgentString", 0),
    ("URLDownloadToCacheFileW", 0),
    ("URLDownloadToFileW", 0),
];

/// `iphlpapi.dll`'s, the same.
const IPHLPAPI: &[(&str, u16)] = &[
    ("GetAdaptersInfo", 0),
    ("GetInterfaceInfo", 0),
    ("GetIpAddrTable", 0),
    ("GetNetworkParams", 0),
    ("IcmpCloseHandle", 0),
    ("IcmpCreateFile", 0),
    ("IcmpSendEcho", 0),
    ("IpRenewAddress", 0),
];

/// `toolhelp.dll`'s, the same.
const TOOLHELP: &[(&str, u16)] = &[
    ("CloseToolhelp32Snapshot", 0),
    ("CreateToolhelp32Snapshot", 0),
    ("Heap32First", 0),
    ("Heap32ListFirst", 0),
    ("Heap32ListNext", 0),
    ("Heap32Next", 0),
    ("Process32First", 0),
    ("Process32Next", 0),
];

/// `oleaut32.dll`'s strings, and a value's start and end.
const OLEAUT32: &[(&str, u16)] = &[
    ("SysAllocString", 0),
    ("SysAllocStringByteLen", 0),
    ("SysAllocStringLen", 0),
    ("SysFreeString", 0),
    ("SysReAllocStringLen", 0),
    ("SysStringByteLen", 0),
    ("SysStringLen", 0),
    ("VariantClear", 0),
    ("VariantInit", 0),
];

/// `ole32.dll`'s that a program may need with no component of its own.
const OLE32: &[(&str, u16)] = &[
    ("CLSIDFromProgID", 0),
    ("CLSIDFromString", 0),
    ("CoCreateGuid", 0),
    ("CoCreateInstance", 0),
    ("CoFreeUnusedLibraries", 0),
    ("CoInitializeEx", 0),
    ("CoTaskMemAlloc", 0),
    ("CoTaskMemFree", 0),
    ("CoUninitialize", 0),
    ("OleRun", 0),
    ("StringFromCLSID", 0),
    ("StringFromGUID2", 0),
];

/// `note_prj.dll`'s, which programs import by number: each is given one
/// `OPENFILENAME`. No program looked at says which is which by name.
const NOTE_PRJ: &[(&str, u16)] = &[
    ("#7", 7),
    ("#8", 8),
    ("FindFirstFlashCard", 0),
    ("FindNextFlashCard", 0),
];

/// `gx.dll`'s functions: programs import them by name, so they have no
/// number here (the names as programs' own import tables hold them).
const GX: &[(&str, u16)] = &[
    ("?GXBeginDraw@@YAPAXXZ", 0),
    ("?GXCloseDisplay@@YAHXZ", 0),
    ("?GXCloseInput@@YAHXZ", 0),
    ("?GXEndDraw@@YAHXZ", 0),
    ("?GXGetDefaultKeys@@YA?AUGXKeyList@@H@Z", 0),
    ("?GXGetDisplayProperties@@YA?AUGXDisplayProperties@@XZ", 0),
    ("?GXIsDisplayDRAMBuffer@@YAHXZ", 0),
    ("?GXOpenDisplay@@YAHPAUHWND__@@K@Z", 0),
    ("?GXOpenInput@@YAHXZ", 0),
    ("?GXResume@@YAHXZ", 0),
    ("?GXSetViewport@@YAHKKKK@Z", 0),
    ("?GXSuspend@@YAHXZ", 0),
];

/// `mmtimer.dll`'s, by name as well.
const MMTIMER: &[(&str, u16)] = &[
    ("timeBeginPeriod", 0),
    ("timeEndPeriod", 0),
    ("timeGetDevCaps", 0),
    ("timeGetTime", 0),
    ("timeKillEvent", 0),
    ("timeSetEvent", 0),
];

/// The sockets' of `ws2.dll` and `winsock.dll`, by name: those the old
/// programs looked at import.
const SOCKETS: &[(&str, u16)] = &[
    ("WSACleanup", 0),
    ("WSAGetLastError", 0),
    ("WSAIoctl", 0),
    ("WSARecvFrom", 0),
    ("WSASendTo", 0),
    ("WSAStartup", 0),
    ("__WSAFDIsSet", 0),
    ("accept", 0),
    ("bind", 0),
    ("closesocket", 0),
    ("connect", 0),
    ("getaddrinfo", 0),
    ("gethostbyaddr", 0),
    ("gethostbyname", 0),
    ("gethostname", 0),
    ("getsockname", 0),
    ("getsockopt", 0),
    ("htonl", 0),
    ("htons", 0),
    ("inet_addr", 0),
    ("inet_ntoa", 0),
    ("ioctlsocket", 0),
    ("listen", 0),
    ("ntohl", 0),
    ("ntohs", 0),
    ("recv", 0),
    ("recvfrom", 0),
    ("select", 0),
    ("send", 0),
    ("sendto", 0),
    ("setsockopt", 0),
    ("shutdown", 0),
    ("socket", 0),
];

impl Dll {
    /// Every library here.
    pub const ALL: [Self; 19] = [
        Self::Coredll,
        Self::Aygshell,
        Self::Commctrl,
        Self::Ceshell,
        Self::Gx,
        Self::Mmtimer,
        Self::Gles,
        Self::Ws2,
        Self::Winsock,
        Self::Ole32,
        Self::NotePrj,
        Self::Imgdecmp,
        Self::Sms,
        Self::Wininet,
        Self::Cellcore,
        Self::Urlmon,
        Self::Iphlpapi,
        Self::Toolhelp,
        Self::Oleaut32,
    ];

    /// Its file name, lower case.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Coredll => "coredll.dll",
            Self::Aygshell => "aygshell.dll",
            Self::Commctrl => "commctrl.dll",
            Self::Ceshell => "ceshell.dll",
            Self::Gx => "gx.dll",
            Self::Mmtimer => "mmtimer.dll",
            Self::Gles => "libgles_cl.dll",
            Self::Ws2 => "ws2.dll",
            Self::Winsock => "winsock.dll",
            Self::Ole32 => "ole32.dll",
            Self::NotePrj => "note_prj.dll",
            Self::Imgdecmp => "imgdecmp.dll",
            Self::Sms => "sms.dll",
            Self::Wininet => "wininet.dll",
            Self::Cellcore => "cellcore.dll",
            Self::Urlmon => "urlmon.dll",
            Self::Iphlpapi => "iphlpapi.dll",
            Self::Toolhelp => "toolhelp.dll",
            Self::Oleaut32 => "oleaut32.dll",
        }
    }

    /// The library a program means by `name`: any case, with or without
    /// `.dll`, as `LoadLibrary` takes it. A path is the caller's to strip.
    #[must_use]
    pub fn named(name: &[u8]) -> Option<Self> {
        let stem = match name.len().checked_sub(4) {
            Some(at) if name[at..].eq_ignore_ascii_case(b".dll") => &name[..at],
            _ => name,
        };
        Self::ALL.into_iter().find(|d| {
            let own = d.name().as_bytes();
            stem.eq_ignore_ascii_case(&own[..own.len() - 4])
        })
    }

    /// Its functions, sorted by name, each with its number (0: by name
    /// only).
    #[must_use]
    pub const fn functions(self) -> &'static [(&'static str, u16)] {
        match self {
            Self::Coredll => numbers::COREDLL,
            Self::Aygshell => numbers::AYGSHELL,
            Self::Commctrl => numbers::COMMCTRL,
            Self::Ceshell => numbers::CESHELL,
            Self::Gx => GX,
            Self::Mmtimer => MMTIMER,
            Self::Gles => numbers::LIBGLES_CL,
            Self::Ws2 | Self::Winsock => SOCKETS,
            Self::Ole32 => OLE32,
            Self::NotePrj => NOTE_PRJ,
            Self::Imgdecmp => IMGDECMP,
            Self::Sms => SMS,
            Self::Wininet => WININET,
            Self::Cellcore => CELLCORE,
            Self::Urlmon => URLMON,
            Self::Iphlpapi => IPHLPAPI,
            Self::Toolhelp => TOOLHELP,
            Self::Oleaut32 => OLEAUT32,
        }
    }

    /// The name of function `number`, for the PC's tools and logs (it
    /// brings every name into the image that calls it).
    #[must_use]
    pub fn name_of(self, number: u16) -> Option<&'static str> {
        self.functions()
            .iter()
            .find(|f| f.1 == number && number != 0)
            .map(|f| f.0)
    }
}

/// -1, 0 or 1: `a` against `b` in byte order, while building.
const fn order(a: &[u8], b: &[u8]) -> i8 {
    let mut i = 0;
    loop {
        if i == a.len() || i == b.len() {
            return if a.len() == b.len() {
                0
            } else if a.len() < b.len() {
                -1
            } else {
                1
            };
        }
        if a[i] != b[i] {
            return if a[i] < b[i] { -1 } else { 1 };
        }
        i += 1;
    }
}

/// The number of `name` in `dll` (0: that library is imported by name
/// only); `None`: it has no such function.
#[must_use]
pub const fn number_of(dll: Dll, name: &str) -> Option<u16> {
    let list = dll.functions();
    let (mut lo, mut hi) = (0, list.len());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match order(name.as_bytes(), list[mid].0.as_bytes()) {
            0 => return Some(list[mid].1),
            -1 => hi = mid,
            _ => lo = mid + 1,
        }
    }
    None
}

/// A name's hash (32-bit FNV-1a), what the device keeps of it. No two
/// functions of a library share one (checked by this crate's tests). A
/// name we have never heard of could in principle match one of ours, one
/// chance in seven million at 600 functions; the harm is the program's own.
#[must_use]
pub const fn hash(name: &[u8]) -> u32 {
    let mut h = 0x811C_9DC5u32;
    let mut i = 0;
    while i < name.len() {
        h = (h ^ name[i] as u32).wrapping_mul(0x0100_0193);
        i += 1;
    }
    h
}

/// One function we provide. `T` is where it is: an address wrapped by the
/// crate that may hold one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<T> {
    hash: u32,
    number: u16,
    at: T,
}

/// `dll`'s function `name`, provided at `at`.
///
/// # Panics
/// While building: `dll` has no function of that name.
#[must_use]
pub const fn entry<T: Copy>(dll: Dll, name: &str, at: T) -> Entry<T> {
    match number_of(dll, name) {
        Some(number) => Entry {
            hash: hash(name.as_bytes()),
            number,
            at,
        },
        None => panic!("no function of that name in the library's published list"),
    }
}

/// `list` in the order [`Library`] searches.
///
/// # Panics
/// While building: a function is there twice.
#[must_use]
pub const fn sorted<T: Copy, const N: usize>(mut list: [Entry<T>; N]) -> [Entry<T>; N] {
    let mut i = 1;
    while i < N {
        let e = list[i];
        let mut j = i;
        while j > 0 && after(&list[j - 1], &e) {
            list[j] = list[j - 1];
            j -= 1;
        }
        assert!(
            j == 0 || list[j - 1].hash != e.hash,
            "a function is provided twice"
        );
        list[j] = e;
        i += 1;
    }
    list
}

const fn after<T: Copy>(a: &Entry<T>, b: &Entry<T>) -> bool {
    a.number > b.number || (a.number == b.number && a.hash > b.hash)
}

/// How a program asks for a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key<'a> {
    /// By number, as most do.
    Number(u16),
    /// By name, as it is spelled in the program.
    Name(&'a [u8]),
}

/// A library as we provide it: the functions there are, and nothing for
/// the rest. What a miss means is the caller's, and it differs:
/// an import of the program's own gets a guard that reports it if it is
/// ever called; `GetProcAddress` answers null, since programs ask to find
/// out what a device has.
#[derive(Clone, Copy, Debug)]
pub struct Library<'a, T> {
    dll: Dll,
    entries: &'a [Entry<T>],
}

impl<'a, T: Copy> Library<'a, T> {
    /// `dll` with `entries`, [`sorted`].
    #[must_use]
    pub const fn new(dll: Dll, entries: &'a [Entry<T>]) -> Self {
        Self { dll, entries }
    }

    /// Which library it is.
    #[must_use]
    pub const fn dll(&self) -> Dll {
        self.dll
    }

    /// Our function for `key`.
    #[must_use]
    pub fn find(&self, key: Key<'_>) -> Option<T> {
        match key {
            Key::Number(0) => None,
            Key::Number(n) => {
                let at = self.entries.binary_search_by_key(&n, |e| e.number).ok()?;
                Some(self.entries[at].at)
            }
            Key::Name(name) => {
                let h = hash(name);
                self.entries.iter().find(|e| e.hash == h).map(|e| e.at)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// As `hal/ce` will: written in any order, checked while building.
    static OURS: [Entry<u32>; 5] = sorted([
        entry(Dll::Coredll, "malloc", 0x7800_0100),
        entry(Dll::Coredll, "LocalAlloc", 0x7800_0200),
        entry(Dll::Coredll, "GetTickCount", 0x7800_0300),
        entry(Dll::Coredll, "memcpy", 0x7800_0400),
        entry(Dll::Coredll, "CloseHandle", 0x7800_0500),
    ]);

    #[test]
    fn the_lists_are_sorted_and_no_number_or_hash_is_shared() {
        for dll in Dll::ALL {
            let list = dll.functions();
            assert!(
                list.windows(2)
                    .all(|w| w[0].0.as_bytes() < w[1].0.as_bytes()),
                "{dll:?}"
            );
            let hashes: HashSet<u32> = list.iter().map(|f| hash(f.0.as_bytes())).collect();
            assert_eq!(hashes.len(), list.len(), "{dll:?}: two names, one hash");
            let numbered: Vec<u16> = list.iter().map(|f| f.1).filter(|&n| n != 0).collect();
            let numbers: HashSet<u16> = numbered.iter().copied().collect();
            assert_eq!(numbers.len(), numbered.len(), "{dll:?}: one number twice");
        }
    }

    #[test]
    fn the_published_numbers_are_whole() {
        let counts = Dll::ALL.map(|d| d.functions().len());
        assert_eq!(
            counts,
            [
                1867, 425, 67, 77, 12, 6, 102, 33, 33, 12, 4, 1, 3, 34, 13, 5, 8, 8, 9
            ]
        );
        // Numbers the project's own scan of the ROM shows too
        // (docs/research/api-backlog.md).
        for (name, number) in [
            ("LocalFree", 36),
            ("CloseHandle", 553),
            ("memset", 1047),
            ("__security_gen_cookie", 1875),
            ("__report_gsfailure", 1876),
        ] {
            assert_eq!(number_of(Dll::Coredll, name), Some(number));
            assert_eq!(Dll::Coredll.name_of(number), Some(name));
        }
        assert_eq!(number_of(Dll::Aygshell, "SHFullScreen"), Some(65));
        assert_eq!(number_of(Dll::Gx, "?GXOpenInput@@YAHXZ"), Some(0));
        assert_eq!(number_of(Dll::Coredll, "malloC"), None);
        assert_eq!(Dll::Coredll.name_of(0), None);
        assert_eq!(Dll::Gx.name_of(0), None, "a library without numbers");
    }

    #[test]
    fn every_name_is_found_by_search() {
        for dll in Dll::ALL {
            for &(name, number) in dll.functions() {
                assert_eq!(number_of(dll, name), Some(number), "{name}");
            }
        }
    }

    #[test]
    fn a_function_is_bound_by_number_and_by_name() {
        let lib = Library::new(Dll::Coredll, &OURS);
        let malloc = number_of(Dll::Coredll, "malloc").unwrap();
        assert_eq!(lib.find(Key::Number(malloc)), Some(0x7800_0100));
        assert_eq!(lib.find(Key::Name(b"malloc")), Some(0x7800_0100));
        for (name, number) in Dll::Coredll.functions() {
            assert_eq!(
                lib.find(Key::Number(*number)),
                lib.find(Key::Name(name.as_bytes())),
                "{name}: the two ways agree"
            );
        }
        assert_eq!(lib.find(Key::Name(b"BitBlt")), None);
        assert_eq!(lib.find(Key::Number(0)), None);
        assert_eq!(lib.find(Key::Number(u16::MAX)), None);
    }

    #[test]
    fn libraries_without_numbers_bind_by_name_only() {
        static GAPI: [Entry<u32>; 2] = sorted([
            entry(Dll::Gx, "?GXOpenInput@@YAHXZ", 1),
            entry(Dll::Gx, "?GXEndDraw@@YAHXZ", 2),
        ]);
        let gx = Library::new(Dll::Gx, &GAPI);
        assert_eq!(gx.find(Key::Name(b"?GXEndDraw@@YAHXZ")), Some(2));
        assert_eq!(gx.find(Key::Number(0)), None);
    }

    #[test]
    #[should_panic(expected = "provided twice")]
    fn a_function_twice_is_refused() {
        let _ = sorted([
            entry(Dll::Coredll, "malloc", 1),
            entry(Dll::Coredll, "free", 2),
            entry(Dll::Coredll, "malloc", 3),
        ]);
    }

    #[test]
    #[should_panic(expected = "published list")]
    fn a_misspelled_function_is_refused() {
        let _ = entry(Dll::Coredll, "mallok", 1);
    }

    #[test]
    fn a_library_is_known_however_it_is_written() {
        for (name, dll) in [
            (&b"COREDLL.dll"[..], Some(Dll::Coredll)),
            (b"coredll", Some(Dll::Coredll)),
            (b"Gx.DLL", Some(Dll::Gx)),
            (b"libGLES_CL.dll", Some(Dll::Gles)),
            (b"libGLES_CM.dll", None),
            (b"ImmVibe.dll", None),
            (b".dll", None),
            (b"", None),
        ] {
            assert_eq!(Dll::named(name), dll);
        }
    }

    #[test]
    fn a_function_costs_the_device_twelve_bytes() {
        assert_eq!(size_of::<Entry<u32>>(), 12);
    }
}
