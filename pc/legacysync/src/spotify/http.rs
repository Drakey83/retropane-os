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
    at: (&str, u16, bool),
    path: &str,
    headers: &str,
    body: &str,
) -> Result<(u32, Vec<u8>), String> {
    let host = at.0;
    let mut all = Vec::new();
    let status = request(method, at, path, headers, body, 20_000, &mut |r| {
        let mut buf = vec![0u8; 16 << 10];
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                return Ok(());
            }
            all.extend_from_slice(&buf[..n]);
            if all.len() > MAX {
                return Err(format!("{host}: an answer past 4 MiB"));
            }
        }
    })?;
    Ok((status, all))
}

/// R1022: a GET of `path` on `host` at `port` read as it comes, for a
/// station's endless body: `each` is given the answer's status and its
/// `icy-metaint` (0: none), then each piece, until it says enough.
///
/// # Errors
/// As [`ask`]'s, or the body broken off (the station's end).
#[cfg(windows)]
pub fn stream_on(
    at: (&str, u16, bool),
    path: &str,
    headers: &str,
    each: &mut dyn FnMut(Piece<'_>) -> bool,
) -> Result<(), String> {
    request("GET", at, path, headers, "", 15_000, &mut |r| {
        if !each(Piece::Head(r.status, r.metaint)) {
            return Ok(());
        }
        let mut buf = vec![0u8; 8 << 10];
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                return Err(format!("{}: the stream ended", at.0));
            }
            if !each(Piece::Body(&buf[..n])) {
                return Ok(());
            }
        }
    })
    .map(|_| ())
}

/// What [`stream_on`] hands on.
pub enum Piece<'a> {
    /// The answer's status and its `icy-metaint` (0: none).
    Head(u32, u32),
    /// The body's next bytes.
    Body(&'a [u8]),
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    pub type H = *mut c_void;
    #[link(name = "winhttp")]
    unsafe extern "system" {
        pub fn WinHttpOpen(
            agent: *const u16,
            access: u32,
            p: *const u16,
            b: *const u16,
            f: u32,
        ) -> H;
        pub fn WinHttpSetTimeouts(h: H, resolve: i32, connect: i32, send: i32, receive: i32)
        -> i32;
        pub fn WinHttpConnect(s: H, host: *const u16, port: u16, r: u32) -> H;
        pub fn WinHttpOpenRequest(
            c: H,
            verb: *const u16,
            path: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept: *const *const u16,
            flags: u32,
        ) -> H;
        pub fn WinHttpSendRequest(
            r: H,
            headers: *const u16,
            hlen: u32,
            body: *const c_void,
            blen: u32,
            total: u32,
            ctx: usize,
        ) -> i32;
        pub fn WinHttpReceiveResponse(r: H, reserved: *mut c_void) -> i32;
        pub fn WinHttpQueryHeaders(
            r: H,
            level: u32,
            name: *const u16,
            buf: *mut c_void,
            len: *mut u32,
            index: *mut u32,
        ) -> i32;
        pub fn WinHttpReadData(r: H, buf: *mut c_void, len: u32, read: *mut u32) -> i32;
        pub fn WinHttpCloseHandle(h: H) -> i32;
    }
    pub struct Handle(pub H);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: a handle WinHTTP gave, closed once.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// An answer being read: its status, its `icy-metaint`, its body.
#[cfg(windows)]
pub struct Reading<'h> {
    r: &'h win::Handle,
    host: &'h str,
    /// The answer's status.
    pub status: u32,
    /// Its `icy-metaint` header (0: none).
    pub metaint: u32,
}

#[cfg(windows)]
impl Reading<'_> {
    /// The body's next bytes into `buf`: how many (0: its end).
    ///
    /// # Errors
    /// The connection failed.
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize, String> {
        let mut n = 0u32;
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        // SAFETY: the request handle is open for the reading's life; the
        // buffer is given with its own length.
        let ok =
            unsafe { win::WinHttpReadData(self.r.0, buf.as_mut_ptr().cast(), len, &raw mut n) };
        if ok == 0 {
            return Err(format!(
                "{}: its body: {}",
                self.host,
                std::io::Error::last_os_error()
            ));
        }
        Ok(n as usize)
    }
}

/// `method` on `path` at `host`:`port` (TLS if `secure`), its answer handed
/// to `read` while the request is open (`receive_ms`: the longest wait for
/// each piece): its status.
#[cfg(windows)]
fn request(
    method: &str,
    (host, port, secure): (&str, u16, bool),
    path: &str,
    headers: &str,
    body: &str,
    receive_ms: i32,
    read: &mut dyn FnMut(&mut Reading<'_>) -> Result<(), String>,
) -> Result<u32, String> {
    use crate::capture::mp4::wide;
    use win::{H, Handle};
    const AUTOMATIC_PROXY: u32 = 4;
    const SECURE: u32 = 0x0080_0000;
    const STATUS_AS_NUMBER: u32 = 19 | 0x2000_0000;
    const CUSTOM_AS_NUMBER: u32 = 65 | 0x2000_0000;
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
    let metaint_name = wide("icy-metaint");
    // SAFETY: every string is NUL-ended and outlives the call; each handle
    // is checked before its use and closed after its children (dropped in
    // the opposite order); buffers are given with their own lengths.
    unsafe {
        let s = open(
            win::WinHttpOpen(agent.as_ptr(), AUTOMATIC_PROXY, no, no, 0),
            "WinHTTP",
        )?;
        done(
            win::WinHttpSetTimeouts(s.0, 10_000, 10_000, 10_000, receive_ms),
            "its time limits",
        )?;
        let c = open(
            win::WinHttpConnect(s.0, whost.as_ptr(), port, 0),
            "its name",
        )?;
        let r = open(
            win::WinHttpOpenRequest(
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
            win::WinHttpSendRequest(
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
            win::WinHttpReceiveResponse(r.0, std::ptr::null_mut()),
            "no answer",
        )?;
        let (mut status, mut len) = (0u32, 4u32);
        done(
            win::WinHttpQueryHeaders(
                r.0,
                STATUS_AS_NUMBER,
                no,
                (&raw mut status).cast(),
                &raw mut len,
                std::ptr::null_mut(),
            ),
            "its status",
        )?;
        let (mut metaint, mut len) = (0u32, 4u32);
        if win::WinHttpQueryHeaders(
            r.0,
            CUSTOM_AS_NUMBER,
            metaint_name.as_ptr(),
            (&raw mut metaint).cast(),
            &raw mut len,
            std::ptr::null_mut(),
        ) == 0
        {
            metaint = 0;
        }
        let mut reading = Reading {
            r: &r,
            host,
            status,
            metaint,
        };
        read(&mut reading)?;
        Ok(status)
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

/// See the Windows `stream_on`.
///
/// # Errors
/// Always: the hub runs on Windows.
#[cfg(not(windows))]
pub fn stream_on(
    _: (&str, u16, bool),
    _: &str,
    _: &str,
    _: &mut dyn FnMut(Piece<'_>) -> bool,
) -> Result<(), String> {
    Err("the hub runs on Windows".into())
}
