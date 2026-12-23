//! HTTPS to Spotify by Windows' own client (WinHTTP: its TLS, its trusted
//! roots, its proxy), so LegacySync links no TLS of its own.
#![allow(unsafe_code)]

/// An answer: its status and body.
pub type Answer = Result<(u32, String), String>;

/// [`ask`], its answer as text.
///
/// # Errors
/// As [`ask`]'s, and an answer not UTF-8.
pub fn text(method: &str, host: &str, path: &str, headers: &str, body: &str) -> Answer {
    let (status, b) = ask(method, host, path, headers, body)?;
    String::from_utf8(b)
        .map(|b| (status, b))
        .map_err(|_| format!("{host}: an answer not UTF-8"))
}

/// The longest body read.
#[cfg(windows)]
const MAX: usize = 4 << 20;

/// `method` on `https://host/path` with `headers` (each ended by `\r\n`)
/// and `body`.
///
/// # Errors
/// No connection, a certificate Windows doesn't trust, or a body past
/// 4 MiB.
#[cfg(windows)]
pub fn ask(
    method: &str,
    host: &str,
    path: &str,
    headers: &str,
    body: &str,
) -> Result<(u32, Vec<u8>), String> {
    ask_on(method, (host, 443, true), path, headers, body)
}

/// [`ask`] on `host` at `port`, over TLS or not (`secure`): a station's
/// logo is often on plain HTTP and its own port (R1014).
///
/// # Errors
/// As [`ask`]'s.
#[cfg(windows)]
pub fn ask_on(
    method: &str,
    (host, port, secure): (&str, u16, bool),
    path: &str,
    headers: &str,
    body: &str,
) -> Result<(u32, Vec<u8>), String> {
    use crate::capture::mp4::wide;
    use std::ffi::c_void;
    type H = *mut c_void;
    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(agent: *const u16, access: u32, p: *const u16, b: *const u16, f: u32) -> H;
        fn WinHttpSetTimeouts(h: H, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
        fn WinHttpConnect(s: H, host: *const u16, port: u16, r: u32) -> H;
        fn WinHttpOpenRequest(
            c: H,
            verb: *const u16,
            path: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept: *const *const u16,
            flags: u32,
        ) -> H;
        fn WinHttpSendRequest(
            r: H,
            headers: *const u16,
            hlen: u32,
            body: *const c_void,
            blen: u32,
            total: u32,
            ctx: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(r: H, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            r: H,
            level: u32,
            name: *const u16,
            buf: *mut c_void,
            len: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpReadData(r: H, buf: *mut c_void, len: u32, read: *mut u32) -> i32;
        fn WinHttpCloseHandle(h: H) -> i32;
    }
    const AUTOMATIC_PROXY: u32 = 4;
    const SECURE: u32 = 0x0080_0000;
    const STATUS_AS_NUMBER: u32 = 19 | 0x2000_0000;
    struct Handle(H);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: a handle WinHTTP gave, closed once.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
    let open = |h: H, what: &str| {
        if h.is_null() {
            Err(format!(
                "{host}: {what}: {}",
                std::io::Error::last_os_error()
            ))
        } else {
            Ok(Handle(h))
        }
    };
    let done = |ok: i32, what: &str| {
        if ok == 0 {
            Err(format!(
                "{host}: {what}: {}",
                std::io::Error::last_os_error()
            ))
        } else {
            Ok(())
        }
    };
    let no = std::ptr::null::<u16>();
    let (agent, whost, verb, wpath) = (wide("LegacySync"), wide(host), wide(method), wide(path));
    let whead = wide(headers);
    let blen = u32::try_from(body.len()).map_err(|e| e.to_string())?;
    // SAFETY: every string is NUL-ended and outlives the call; each handle
    // is checked before its use and closed after its children (dropped in
    // the opposite order); buffers are given with their own lengths.
    unsafe {
        let s = open(
            WinHttpOpen(agent.as_ptr(), AUTOMATIC_PROXY, no, no, 0),
            "WinHTTP",
        )?;
        done(
            WinHttpSetTimeouts(s.0, 10_000, 10_000, 10_000, 20_000),
            "its time limits",
        )?;
        let c = open(WinHttpConnect(s.0, whost.as_ptr(), port, 0), "its name")?;
        let r = open(
            WinHttpOpenRequest(
                c.0,
                verb.as_ptr(),
                wpath.as_ptr(),
                no,
                no,
                std::ptr::null(),
                if secure { SECURE } else { 0 },
            ),
            "the request",
        )?;
        done(
            WinHttpSendRequest(
                r.0,
                whead.as_ptr(),
                u32::MAX,
                body.as_ptr().cast(),
                blen,
                blen,
                0,
            ),
            "sending",
        )?;
        done(
            WinHttpReceiveResponse(r.0, std::ptr::null_mut()),
            "no answer",
        )?;
        let (mut status, mut len) = (0u32, 4u32);
        done(
            WinHttpQueryHeaders(
                r.0,
                STATUS_AS_NUMBER,
                no,
                (&raw mut status).cast(),
                &raw mut len,
                std::ptr::null_mut(),
            ),
            "its status",
        )?;
        let (mut all, mut buf) = (Vec::new(), vec![0u8; 16 << 10]);
        loop {
            let mut n = 0u32;
            done(
                WinHttpReadData(r.0, buf.as_mut_ptr().cast(), buf.len() as u32, &raw mut n),
                "its body",
            )?;
            if n == 0 {
                break;
            }
            all.extend_from_slice(&buf[..n as usize]);
            if all.len() > MAX {
                return Err(format!("{host}: an answer past 4 MiB"));
            }
        }
        Ok((status, all))
    }
}

/// See the Windows `ask`.
///
/// # Errors
/// Always: the hub runs on Windows.
#[cfg(not(windows))]
pub fn ask(_: &str, _: &str, _: &str, _: &str, _: &str) -> Result<(u32, Vec<u8>), String> {
    Err("the hub runs on Windows".into())
}

/// See the Windows `ask_on`.
///
/// # Errors
/// Always: the hub runs on Windows.
#[cfg(not(windows))]
pub fn ask_on(
    _: &str,
    _: (&str, u16, bool),
    _: &str,
    _: &str,
    _: &str,
) -> Result<(u32, Vec<u8>), String> {
    Err("the hub runs on Windows".into())
}
