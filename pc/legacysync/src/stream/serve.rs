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
//! The same port takes Music's own connection ([`link`], K12c) under the
//! same key: the sound, Spotify's library and the player's commands in one.
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::aac::AacStream;
use super::link::{self, Hub};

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
        let from = out.len();
        let n = super::loopback::Loopback::read(self, out, wait_ms)?;
        if let Some(line) = METER.with(|m| m.borrow_mut().add(&out[from..])) {
            crate::spotify::service::log(&line);
        }
        Ok(n)
    }
}

thread_local! {
    static METER: std::cell::RefCell<Meter> = const { std::cell::RefCell::new(Meter::new()) };
}

/// R939 (2026-12-21): Spotify's sound as it leaves this PC, measured: its
/// loud part's level (RMS, dBFS) and its peak, each 10 s of sound (silence
/// left out), in the Spotify log, to set beside the card songs' own
/// (measured from the card) before either is moved: a guess at a gain
/// would be wrong one way or the other.
pub struct Meter {
    sum: f64,
    n: u64,
    peak: i32,
}

/// Samples in a measure: 10 s of 44.1 kHz stereo.
const MEASURE: u64 = 882_000;

impl Meter {
    /// A measure begun, nothing counted.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sum: 0.0,
            n: 0,
            peak: 0,
        }
    }

    /// `s` counted (a silent sample isn't: the pauses between songs would
    /// read as a quieter song); a line once a measure is full.
    pub fn add(&mut self, s: &[i16]) -> Option<String> {
        for &x in s.iter().filter(|&&x| x.unsigned_abs() > 32) {
            self.sum += f64::from(x) * f64::from(x);
            self.n += 1;
            self.peak = self.peak.max(i32::from(x.unsigned_abs()));
        }
        if self.n < MEASURE {
            return None;
        }
        let rms = (self.sum / self.n as f64).sqrt() / 32768.0;
        let line = format!(
            "sound: Spotify's level {:.1} dBFS RMS, peak {:.1} dBFS (10 s; R939)",
            20.0 * rms.log10(),
            20.0 * (f64::from(self.peak) / 32768.0).log10()
        );
        *self = Self::new();
        Some(line)
    }
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}

/// The path a listener asks for: `/spotify?k=<key>`.
pub const PATH: &str = "/spotify";

/// Connections that haven't shown the key yet, at once: from this PC
/// (Tailscale's end of its tunnel, so the whole internet's while Funnel is
/// on) and from the home network, counted apart, so strangers on one never
/// shut the X51v out of the other; more are dropped unread. One that has
/// shown the key is counted no longer.
const WAITING: [usize; 2] = [64, 16];

/// How long a connection has in all to show the key: one that sends a byte
/// now and then doesn't hold its place.
const PROVE: Duration = if cfg!(test) {
    Duration::from_secs(1)
} else {
    Duration::from_secs(10)
};

/// What `conn` sends next, by `until` at the latest.
pub(super) fn read_by(conn: &mut TcpStream, b: &mut [u8], until: Instant) -> Result<usize, String> {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err("no key in time".into());
    }
    conn.set_read_timeout(Some(left))
        .and_then(|()| conn.read(b))
        .map_err(|e| e.to_string())
}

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
    asked(head, key, PATH)
}

/// [`allowed`] for any `path`.
fn asked(head: &[u8], key: &str, path: &str) -> Result<bool, &'static str> {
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
    Ok(body)
}

/// Constant-time equality (the key never leaked by how long a refusal
/// took).
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The address of a PC with no Tailscale: the X51v finds it on the home
/// network by its key, and never asks for the name.
pub const HOME: &str = "http://legacysync";

/// The file beside LegacySync's others the dock's relay reads the X51v's
/// address from (`HUB`, xtask's usb.rs).
pub const FOR_X51V: &str = "x51v-link.txt";

/// The address the X51v opens its one connection at: `base` (`https://`,
/// Tailscale's name for this PC; or [`HOME`], the home network alone) with
/// the connection's path and `key`. Checked as the relay checks it.
///
/// # Errors
/// `base` isn't a scheme, a name and perhaps a port.
pub fn for_x51v(base: &str, key: &str) -> Result<String, String> {
    let base = base.trim().trim_end_matches('/');
    let name = base
        .strip_prefix("https://")
        .or_else(|| base.strip_prefix("http://"))
        .unwrap_or("");
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-.:".contains(&b);
    if name.is_empty() || name.len() > 100 || !name.bytes().all(plain) {
        return Err(format!("{base}: not an address (https://<name>)"));
    }
    Ok(format!("{base}{}?k={key}", link::PATH))
}

/// A fresh key: [`crate::random::new_key`].
pub use crate::random::new_key;

/// One listener served: its request read and checked, then the source's
/// sound encoded at `rate`/`channels`/`kbps` and written as ADTS frames
/// until the listener goes or the source ends. `open` makes the source
/// only once the request is allowed (nothing captured for a refused one).
///
/// # Errors
/// The request couldn't be read, or the encoder or source failed.
pub fn serve_one<S: Source>(
    conn: TcpStream,
    key: &str,
    hub: &dyn Hub,
    turn: &AtomicU32,
    (rate, channels, kbps): (u32, u16, u32),
    open: impl Fn() -> Result<S, String>,
) -> Result<(), String> {
    served(conn, key, hub, turn, (rate, channels, kbps), open, &|| ())
}

/// [`serve_one`], `proved` told once the listener has shown the key.
fn served<S: Source>(
    mut conn: TcpStream,
    key: &str,
    hub: &dyn Hub,
    turn: &AtomicU32,
    (rate, channels, kbps): (u32, u16, u32),
    open: impl Fn() -> Result<S, String>,
    proved: &dyn Fn(),
) -> Result<(), String> {
    let until = Instant::now() + PROVE;
    let mut head = Vec::new();
    let mut buf = [0u8; 512];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = read_by(&mut conn, &mut buf, until)?;
        if n == 0 {
            return Err("the listener left before its request".into());
        }
        head.extend_from_slice(&buf[..n]);
        if super::near::is_hello(&head) {
            return super::near::run(conn, &head, key, until, proved);
        }
        if head.len() > HEAD_MAX {
            let _ = conn.write_all(b"HTTP/1.0 431 Request Header Fields Too Large\r\n\r\n");
            return Err("a request head past 4 KiB".into());
        }
    }
    // In the clear from this PC alone (Tailscale's end of its tunnel, and
    // the home network's above): never over a network, where the key would be
    // read on its way.
    if !conn.peer_addr().is_ok_and(|a| a.ip().is_loopback()) {
        let _ = conn.write_all(b"HTTP/1.0 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        return Err("a request in the clear over the network".into());
    }
    conn.set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    if let Ok(true) = asked(&head, key, link::PATH) {
        proved();
        let at = head.windows(4).position(|w| w == b"\r\n\r\n");
        let rest = &head[at.map_or(head.len(), |i| i + 4)..];
        if let Some(to) = super::raw::to(&head) {
            return super::raw::run(conn, rest, to, hub);
        }
        return link::run(conn, rest, hub, turn, (rate, channels, kbps), open);
    }
    let body = match allowed(&head, key) {
        Ok(b) => {
            proved();
            b
        }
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
    // (the newest listener has the sound: `link::run`)
    let mine = turn.fetch_add(1, Ordering::SeqCst) + 1;
    let mut enc = AacStream::new(rate, channels, kbps)?;
    // R898: what the X51v hears, kept for its videos
    let mut kept = super::tee::Tee::new();
    let (mut pcm, mut frames) = (Vec::new(), Vec::new());
    while turn.load(Ordering::SeqCst) == mine {
        pcm.clear();
        src.read(&mut pcm, 50)?;
        frames.clear();
        enc.push(&pcm, &mut frames)?;
        if let Some(k) = kept.as_mut() {
            k.put(&frames);
        }
        for f in &frames {
            if conn.write_all(f).is_err() {
                return Ok(()); // the listener went
            }
        }
    }
    Ok(())
}

/// Serves `listener`: the sound to one listener at a time (one X51v; the
/// newest has it), each with a source `open` makes. Never returns unless the listener fails.
///
/// # Errors
/// The listening socket failed.
pub fn serve<S: Source>(
    listener: &TcpListener,
    key: &str,
    format: (u32, u16, u32),
    hub: &dyn Hub,
    open: impl Fn() -> Result<S, String> + Sync,
) -> Result<(), String> {
    let (turn, waiting, open) = (AtomicU32::new(0), [const { AtomicUsize::new(0) }; 2], &open);
    let (turn, waiting) = (&turn, &waiting);
    std::thread::scope(|all| {
        for conn in listener.incoming() {
            let conn = conn.map_err(|e| e.to_string())?;
            let from = usize::from(!conn.peer_addr().is_ok_and(|a| a.ip().is_loopback()));
            let waiting = &waiting[from];
            if waiting.fetch_add(1, Ordering::SeqCst) >= WAITING[from] {
                waiting.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            all.spawn(move || {
                let held = std::cell::Cell::new(true);
                let done = || {
                    if held.replace(false) {
                        waiting.fetch_sub(1, Ordering::SeqCst);
                    }
                };
                let _ = served(conn, key, hub, turn, format, open, &done);
                done();
            });
        }
        Ok(())
    })
}

#[cfg(test)]
pub(crate) mod tests;
