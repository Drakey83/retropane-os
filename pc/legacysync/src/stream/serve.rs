//! The hub's stream server (step H3, K12a; docs/design/spotify.md): one
//! program's sound (Soloist's, [`super::loopback`]) through the AAC
//! encoder ([`super::aac`]) as an endless ADTS response, which the X51v's
//! Music app plays as a station (`rp_player::stream::Station`: an HTTP
//! stream whose first bytes say ADTS).
//!
//! Rule 0. Internet radio servers (Icecast, SHOUTcast) serve many
//! listeners from one encoder and announce themselves with ICY headers a
//! player must parse; a phone's cast protocol needs the player's own
//! stack. Ours is one listener's plain HTTP/1.0 response (the station
//! path the X51v already plays, nothing new on the device), encoded only
//! while someone listens (no CPU on the PC while the X51v is away), and
//! keyed: the path carries a key the PC made, so no other machine on the
//! network or the tunnel can listen (security first: an unkeyed request
//! is refused before any sound is captured).
//!
//! The same port answers Music's library pages ([`LIBRARY`], K12c) under
//! the same key, each connection on a thread of its own: a list is read
//! while the sound goes on.
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::aac::AacStream;

/// Where the PCM comes from: Soloist's capture, or a test's tone.
pub trait Source {
    /// Interleaved samples appended to `out`, waiting up to `wait_ms` for
    /// some; how many frames were added (0: none came in the wait).
    ///
    /// # Errors
    /// The source ended or failed.
    fn read(&mut self, out: &mut Vec<i16>, wait_ms: u32) -> Result<usize, String>;
}

impl Source for super::loopback::Loopback {
    fn read(&mut self, out: &mut Vec<i16>, wait_ms: u32) -> Result<usize, String> {
        super::loopback::Loopback::read(self, out, wait_ms)
    }
}

/// The path a listener asks for: `/spotify?k=<key>`.
pub const PATH: &str = "/spotify";

/// A library page: `/library?k=<key>&l=songs&from=50`
/// ([`crate::spotify::library::List::asked`]).
pub const LIBRARY: &str = "/library";

/// Connections answered at once: the sound, a list, and room for a list
/// left behind; more are dropped unread.
const AT_ONCE: usize = 8;

/// A library page's lines by its query.
pub type Pages<'a> = &'a (dyn Fn(&str) -> Result<String, String> + Sync);

/// The longest request head read (a station's GET is a few hundred bytes).
const HEAD_MAX: usize = 4096;

/// Whether a request head asks for the stream with the right key: `Ok`,
/// or the status line to answer with. Only `GET` (or `HEAD`, answered
/// without a body by the caller) of [`PATH`] with `k=` equal to `key`;
/// the key compared in constant time.
///
/// # Errors
/// The status to refuse with.
pub fn allowed(head: &[u8], key: &str) -> Result<bool, &'static str> {
    asked(head, key, PATH).map(|(body, _)| body)
}

/// [`allowed`] for any `path`, with its query.
fn asked<'h>(head: &'h [u8], key: &str, path: &str) -> Result<(bool, &'h str), &'static str> {
    let line = head.split(|&b| b == b'\n').next().unwrap_or(&[]);
    let line = std::str::from_utf8(line).map_err(|_| "400 Bad Request")?;
    let mut parts = line.trim_end_matches('\r').split(' ');
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let body = match method {
        "GET" => true,
        "HEAD" => false,
        _ => return Err("405 Method Not Allowed"),
    };
    let (at, query) = target.split_once('?').unwrap_or((target, ""));
    if at != path {
        return Err("404 Not Found");
    }
    let given = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("k="))
        .unwrap_or("");
    if key.is_empty() || !same(given.as_bytes(), key.as_bytes()) {
        return Err("403 Forbidden");
    }
    Ok((body, query))
}

/// Constant-time equality (the key never leaked by how long a refusal
/// took).
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// A fresh key: 128 bits from the OS's generator, as 32 hex digits.
///
/// # Errors
/// The generator failed.
pub fn new_key() -> Result<String, String> {
    let mut b = [0u8; 16];
    super::random::fill(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// One listener served: its request read and checked, then the source's
/// sound encoded at `rate`/`channels`/`kbps` and written as ADTS frames
/// until the listener goes or the source ends. `open` makes the source
/// only once the request is allowed (nothing captured for a refused one).
///
/// # Errors
/// The request couldn't be read, or the encoder or source failed.
pub fn serve_one<S: Source>(
    mut conn: TcpStream,
    key: &str,
    pages: Pages<'_>,
    (rate, channels, kbps): (u32, u16, u32),
    open: impl FnOnce() -> Result<S, String>,
) -> Result<(), String> {
    conn.set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    let mut head = Vec::new();
    let mut buf = [0u8; 512];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = conn.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("the listener left before its request".into());
        }
        head.extend_from_slice(&buf[..n]);
        if head.len() > HEAD_MAX {
            let _ = conn.write_all(b"HTTP/1.0 431 Request Header Fields Too Large\r\n\r\n");
            return Err("a request head past 4 KiB".into());
        }
    }
    if let Ok((body, query)) = asked(&head, key, LIBRARY) {
        let (status, text) = match pages(query) {
            Ok(t) => ("200 OK", t),
            // (said on Music's page: the reason, one line)
            Err(why) => (
                "502 Bad Gateway",
                format!("E\t{}\n", why.replace(['\n', '\t'], " ")),
            ),
        };
        let head = format!(
            "HTTP/1.0 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            text.len()
        );
        let text = if body { text.as_str() } else { "" };
        return conn
            .write_all(head.as_bytes())
            .and_then(|()| conn.write_all(text.as_bytes()))
            .map_err(|e| e.to_string());
    }
    let body = match allowed(&head, key) {
        Ok(b) => b,
        Err(status) => {
            let _ = conn
                .write_all(format!("HTTP/1.0 {status}\r\nContent-Length: 0\r\n\r\n").as_bytes());
            return Err(format!("refused: {status}"));
        }
    };
    conn.write_all(
        b"HTTP/1.0 200 OK\r\nContent-Type: audio/aac\r\nCache-Control: no-cache, no-store\r\nConnection: close\r\n\r\n",
    )
    .map_err(|e| e.to_string())?;
    if !body {
        return Ok(());
    }
    let mut src = open()?;
    let mut enc = AacStream::new(rate, channels, kbps)?;
    let (mut pcm, mut frames) = (Vec::new(), Vec::new());
    loop {
        pcm.clear();
        src.read(&mut pcm, 50)?;
        frames.clear();
        enc.push(&pcm, &mut frames)?;
        for f in &frames {
            if conn.write_all(f).is_err() {
                return Ok(()); // the listener went
            }
        }
    }
}

/// Serves `listener`: the sound to one listener at a time (one X51v; the
/// next waits its turn), each with a source `open` makes, and library
/// pages beside it. Never returns unless the listener fails.
///
/// # Errors
/// The listening socket failed.
pub fn serve<S: Source>(
    listener: &TcpListener,
    key: &str,
    format: (u32, u16, u32),
    pages: Pages<'_>,
    open: impl Fn() -> Result<S, String> + Sync,
) -> Result<(), String> {
    let (turn, busy, open) = (Mutex::new(()), AtomicUsize::new(0), &open);
    let (turn, busy) = (&turn, &busy);
    std::thread::scope(|all| {
        for conn in listener.incoming() {
            let conn = conn.map_err(|e| e.to_string())?;
            if busy.fetch_add(1, Ordering::SeqCst) >= AT_ONCE {
                busy.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            all.spawn(move || {
                // (held from the capture's start to its thread's end)
                let mut held = None;
                let _ = serve_one(conn, key, pages, format, || {
                    held = Some(turn.lock().unwrap_or_else(PoisonError::into_inner));
                    open()
                });
                drop(held);
                busy.fetch_sub(1, Ordering::SeqCst);
            });
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests;
