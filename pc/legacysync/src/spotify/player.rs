//! Soloist, driven over its local WebSocket: what plays, kept from its
//! events, and the commands it takes (its reference, read 2026-12-15).
//!
//! It has no sign-in of its own for a client, so it stays on 127.0.0.1 and
//! only this program talks to it; the X51v's asks come keyed
//! (`stream::link`) and are checked before they become a command.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rp_hublink::{Do, State};

use super::json::Json;

/// What plays, as Soloist last said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    there: bool,
    playing: bool,
    /// Ms into the song at `when` (the PC's clock, ms since 1970).
    at: f64,
    when: f64,
    speed: f64,
    long: u32,
    shuffle: bool,
    repeat: u8,
    uri: String,
    name: String,
    by: String,
    album: String,
    cover: String,
    /// The song whose missing details were asked of the Web API (once a
    /// song).
    looked: String,
}

/// Field `path` of `j`, object by object.
fn deep<'a>(j: &'a Json, path: &[&str]) -> Option<&'a Json> {
    path.iter().try_fold(j, |j, k| j.get(k))
}

fn num(j: &Json, key: &str) -> f64 {
    if let Some(Json::Num(n)) = j.get(key) {
        *n
    } else {
        0.0
    }
}

/// An entity's name.
fn name(e: &Json) -> String {
    deep(e, &["decorations", "identity"])
        .map_or("", |i| i.text("name"))
        .to_string()
}

/// `s` for the state's line: no control byte, at most 120 bytes.
fn clean(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = if c.is_control() { ' ' } else { c };
        if out.len() + c.len_utf8() > 120 {
            break;
        }
        out.push(c);
    }
    out
}

/// Now, ms since 1970.
#[must_use]
pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

impl Playing {
    /// An event of Soloist's taken in: whether anything the X51v shows
    /// changed.
    pub fn take(&mut self, e: &Json) -> bool {
        let was = self.clone();
        match e.text("type") {
            "auth_state" => {
                self.there = e.get("logged_in") == Some(&Json::Bool(true));
                if !self.there {
                    *self = Self::default();
                }
            }
            "playback_state" => {
                self.there = true;
                self.status(e.text("status"));
                e.get("item").into_iter().for_each(|i| self.item(i));
                e.get("position").into_iter().for_each(|p| self.position(p));
                e.get("options").into_iter().for_each(|o| self.options(o));
            }
            "track_changed" => e.get("item").into_iter().for_each(|i| self.item(i)),
            "playback_changed" => self.status(e.text("status")),
            "options_changed" => e.get("options").into_iter().for_each(|o| self.options(o)),
            "position_sync" => e.get("position").into_iter().for_each(|p| self.position(p)),
            _ => {}
        }
        *self != was
    }

    fn status(&mut self, s: &str) {
        // (buffering: it will play; the sound says when)
        self.playing = matches!(s, "playing" | "buffering");
    }

    fn position(&mut self, p: &Json) {
        self.at = num(p, "position_ms");
        self.when = num(p, "timestamp_ms");
        self.speed = num(p, "speed");
    }

    fn options(&mut self, o: &Json) {
        self.shuffle = o.get("shuffle") == Some(&Json::Bool(true));
        self.repeat = match o.text("repeat") {
            "context" => 1,
            "track" => 2,
            _ => 0,
        };
    }

    fn item(&mut self, i: &Json) {
        let d = |k: &str| deep(i, &["decorations", k]);
        let uri = clean(i.text("uri"));
        // the same song said again with less (Soloist's details are "when
        // known"): what was known stays (kit os-0041: no cover, no length)
        let same = uri == self.uri;
        let keep = |new: String, old: &str| {
            if new.is_empty() && same {
                old.to_string()
            } else {
                new
            }
        };
        self.uri = uri;
        self.name = keep(clean(&name(i)), &self.name);
        let long = d("playback").map_or(0, |p| p.count("duration_ms"));
        self.long = if long == 0 && same { self.long } else { long };
        self.album = keep(
            clean(&deep(i, &["decorations", "parent", "entity"]).map_or(String::new(), name)),
            &self.album,
        );
        let by: Vec<String> = i
            .get("decorations")
            .map_or(&[][..], |d| d.list("creators"))
            .iter()
            .filter_map(|c| c.get("entity"))
            .map(name)
            .collect();
        self.by = keep(clean(&by.join(", ")), &self.by);
        // (sizes: small, default, large, xlarge; "large" is 300 px)
        let covers = d("visual_identity").map_or(&[][..], |v| v.list("cover"));
        let cover = ["large", "default", "xlarge", "small"]
            .iter()
            .find_map(|s| covers.iter().find(|c| c.text("size") == *s))
            .map_or("", |c| c.text("url"))
            .to_string();
        self.cover = keep(cover, &self.cover);
    }

    /// Whether Soloist said it is signed in (its `auth_state`, or any
    /// playback state, which it sends only signed in).
    #[must_use]
    pub const fn signed_in(&self) -> bool {
        self.there
    }

    /// The song playing's address.
    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }

    /// The Web API's path for the song playing, when Soloist left its
    /// length, cover or album out and it wasn't asked yet; marked asked.
    pub fn to_look_up(&mut self) -> Option<String> {
        let id = self.uri.strip_prefix("spotify:track:")?;
        let short = self.long == 0 || self.cover.is_empty() || self.album.is_empty();
        if !short || self.looked == self.uri || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        self.looked.clone_from(&self.uri);
        Some(format!("/v1/tracks/{id}"))
    }

    /// The Web API's track `j` (for song `uri`) fills what Soloist left
    /// out; whether anything changed.
    pub fn looked_up(&mut self, uri: &str, j: &Json) -> bool {
        if uri != self.uri {
            return false;
        }
        let was = self.clone();
        if self.long == 0 {
            self.long = j.count("duration_ms");
        }
        let album = j.get("album");
        if self.album.is_empty() {
            self.album = clean(album.map_or("", |a| a.text("name")));
        }
        if self.cover.is_empty() {
            // the one nearest 300 px (as Soloist's "large"), over TLS only
            self.cover = album
                .map_or(&[][..], |a| a.list("images"))
                .iter()
                .filter(|i| i.text("url").starts_with("https://"))
                .min_by_key(|i| i.count("width").abs_diff(300))
                .map_or(String::new(), |i| i.text("url").to_string());
        }
        if self.by.is_empty() {
            let by: Vec<&str> = j.list("artists").iter().map(|a| a.text("name")).collect();
            self.by = clean(&by.join(", "));
        }
        *self != was
    }

    /// The X51v's line at `now` (ms since 1970).
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn line(&self, now: f64) -> String {
        let on = if self.playing && self.when > 0.0 {
            // (a clock set back never moves it back)
            (now - self.when).max(0.0) * self.speed
        } else {
            0.0
        };
        let s = State {
            there: self.there,
            playing: self.playing,
            // (a float to an integer saturates)
            at: ((self.at + on) as u32).min(if self.long == 0 { u32::MAX } else { self.long }),
            long: self.long,
            shuffle: self.shuffle,
            repeat: self.repeat,
            uri: &self.uri,
            name: &self.name,
            by: &self.by,
            album: &self.album,
            cover: &self.cover,
        };
        let mut b = [0u8; 1024];
        let n = s.line(&mut b).unwrap_or(0);
        String::from_utf8_lossy(&b[..n]).into_owned()
    }
}

/// Whether `uri` is one Spotify writes: nothing in it can end a JSON
/// string or a path.
#[must_use]
pub fn safe_uri(uri: &str) -> bool {
    uri.starts_with("spotify:")
        && uri.len() <= 120
        && uri.bytes().all(|b| b.is_ascii_alphanumeric() || b == b':')
}

/// Soloist's own volume, kept full (R872, the owner on the X51v
/// 2026-12-18: Spotify "incredibly soft no matter what the volume is set
/// to"): Windows' capture takes its sound after its volume, and it starts
/// at 40 (its `--initial-volume` default), so the X51v heard 40% of every
/// song before its own volume counted. The X51v's volume is the one that
/// sets the loudness: Soloist is set full when it comes up, and again
/// whenever Spotify (a phone's Connect slider) turns it down.
pub const FULL_VOLUME: &str = r#"{"type":"command","command":"set_volume","volume":100}"#;

/// Whether event `e` turned Soloist's volume below full ([`FULL_VOLUME`]
/// to send again).
#[must_use]
pub fn turned_down(e: &Json) -> bool {
    e.text("type") == "volume_changed" && num(e, "volume") < 100.0
}

/// The commands Soloist takes for `ask` (none: not its to do).
#[must_use]
pub fn commands(ask: &Do<'_>) -> Vec<String> {
    let c = |name: &str, more: String| format!(r#"{{"type":"command","command":"{name}"{more}}}"#);
    let none = String::new;
    let on = |v: bool| format!(r#","enabled":{v}"#);
    match *ask {
        // R903 (the owner 2026-12-19: Garth Brooks picked, Tenacious D
        // played, then Brooks and Dunn): the song in its album or
        // playlist, never alone (alone, Spotify's autoplay chose what
        // followed it)
        Do::Play { uri, of } if safe_uri(uri) && safe_uri(of) => vec![
            c("activate", none()),
            c("play", format!(r#","uri":"{of}","skip_to_uri":"{uri}""#)),
        ],
        Do::Play { uri, .. } if safe_uri(uri) => vec![
            c("activate", none()),
            c("play", format!(r#","uri":"{uri}""#)),
        ],
        Do::Resume => vec![c("activate", none()), c("play", none())],
        Do::Pause => vec![c("pause", none())],
        Do::Next => vec![c("skip_next", none())],
        Do::Prev => vec![c("skip_prev", none())],
        Do::Seek(ms) => vec![c("seek", format!(r#","position_ms":{ms}"#))],
        Do::Shuffle(v) => vec![c("set_shuffle", on(v))],
        // (its reference's order: the one turned off goes first)
        Do::Repeat(2) => vec![
            c("set_repeat_context", on(false)),
            c("set_repeat_track", on(true)),
        ],
        Do::Repeat(how) => vec![
            c("set_repeat_track", on(false)),
            c("set_repeat_context", on(how == 1)),
        ],
        Do::Queue(uri) if safe_uri(uri) && uri.starts_with("spotify:track:") => {
            vec![c("add_to_queue", format!(r#","uri":"{uri}""#))]
        }
        _ => vec![],
    }
}

/// A WebSocket to a program on this PC (RFC 6455: text messages, no
/// extensions).
pub struct Socket {
    s: TcpStream,
    got: Vec<u8>,
    /// A message's pieces so far.
    part: Vec<u8>,
}

/// The longest message taken (a queue of 80 songs is ~100 KB).
const MESSAGE: usize = 1 << 20;

impl Socket {
    /// Soloist's, at the port it wrote in `dir` (its data folder).
    ///
    /// # Errors
    /// It isn't running, or runs without `--ws`.
    pub fn soloist(dir: &std::path::Path) -> Result<Self, String> {
        let port = std::fs::read_to_string(dir.join("ws.port"))
            .ok()
            .and_then(|p| p.trim().parse::<u16>().ok())
            .ok_or("Soloist isn't running on the PC (or without --ws)")?;
        Self::open(port)
    }

    /// Port `port` of this PC.
    ///
    /// # Errors
    /// Nothing there, or not a WebSocket.
    pub fn open(port: u16) -> Result<Self, String> {
        let e = |e: std::io::Error| format!("Soloist: {e}");
        let mut s =
            TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2))
                .map_err(e)?;
        s.set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(e)?;
        let k = crate::stream::serve::new_key()?;
        let mut key = [0u8; 16];
        for (i, b) in key.iter_mut().enumerate() {
            *b = u8::from_str_radix(&k[2 * i..2 * i + 2], 16).unwrap_or(0);
        }
        let key = super::auth::base64url(&key)
            .replace('-', "+")
            .replace('_', "/")
            + "==";
        write!(
            s,
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .map_err(e)?;
        let (mut got, mut b) = (Vec::new(), [0u8; 1024]);
        let end = loop {
            if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            let n = s.read(&mut b).map_err(e)?;
            if n == 0 || got.len() > 8192 {
                return Err("Soloist: no WebSocket there".into());
            }
            got.extend_from_slice(&b[..n]);
        };
        if !got.starts_with(b"HTTP/1.1 101") {
            return Err("Soloist: no WebSocket there".into());
        }
        got.drain(..end);
        Ok(Self {
            s,
            got,
            part: Vec::new(),
        })
    }

    fn frame(&mut self, op: u8, d: &[u8]) -> Result<(), String> {
        let mut f = vec![0x80 | op];
        match d.len() {
            n @ 0..=125 => f.push(0x80 | n as u8),
            n @ 126..=0xFFFF => {
                f.push(0x80 | 126);
                f.extend((n as u16).to_be_bytes());
            }
            _ => return Err("a message past 64 KiB".into()),
        }
        // (a client's frames are masked; the mask hides nothing between
        // two programs on one PC)
        let mask = (now_ms() as u64 as u32).to_le_bytes();
        f.extend(mask);
        f.extend(d.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
        self.s.write_all(&f).map_err(|e| format!("Soloist: {e}"))
    }

    /// `text` sent.
    ///
    /// # Errors
    /// The connection is over.
    pub fn send(&mut self, text: &str) -> Result<(), String> {
        self.frame(1, text.as_bytes())
    }

    /// The next message, if one comes within `wait`.
    ///
    /// # Errors
    /// The connection is over.
    pub fn next(&mut self, wait: Duration) -> Result<Option<String>, String> {
        self.s
            .set_read_timeout(Some(wait.max(Duration::from_millis(1))))
            .map_err(|e| e.to_string())?;
        loop {
            while let Some((op, end, d)) = self.one()? {
                match op {
                    0..=2 => {
                        self.part.extend(d);
                        if self.part.len() > MESSAGE {
                            return Err("Soloist: a message past 1 MiB".into());
                        }
                        if end {
                            let m = std::mem::take(&mut self.part);
                            return String::from_utf8(m)
                                .map(Some)
                                .map_err(|_| "Soloist: a message not UTF-8".into());
                        }
                    }
                    8 => return Err("Soloist closed the connection".into()),
                    9 => self.frame(10, &d)?,
                    _ => {}
                }
            }
            let mut b = [0u8; 4096];
            match self.s.read(&mut b) {
                Ok(0) => return Err("Soloist has gone".into()),
                Ok(n) => self.got.extend_from_slice(&b[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(format!("Soloist: {e}")),
            }
        }
    }

    /// A whole frame out of what came: its kind, whether it ends its
    /// message, its bytes.
    fn one(&mut self) -> Result<Option<(u8, bool, Vec<u8>)>, String> {
        let g = &self.got;
        let (Some(&a), Some(&b)) = (g.first(), g.get(1)) else {
            return Ok(None);
        };
        let (n, at) = match b & 0x7F {
            126 => match g.get(2..4) {
                Some(l) => (usize::from(l[0]) << 8 | usize::from(l[1]), 4),
                None => return Ok(None),
            },
            127 => match g.get(2..10) {
                Some(l) => {
                    let n = l.iter().fold(0u64, |v, &b| v << 8 | u64::from(b));
                    (usize::try_from(n).unwrap_or(usize::MAX), 10)
                }
                None => return Ok(None),
            },
            n => (usize::from(n), 2),
        };
        // (a server's frame is never masked: RFC 6455, 5.1)
        if n > MESSAGE || b & 0x80 != 0 || a & 0x70 != 0 {
            return Err("Soloist: not a WebSocket's frame".into());
        }
        if g.len() < at + n {
            return Ok(None);
        }
        let d = g[at..at + n].to_vec();
        self.got.drain(..at + n);
        Ok(Some((a & 0xF, a & 0x80 != 0, d)))
    }
}

/// Where Soloist keeps its files by default.
#[must_use]
pub fn soloist_folder() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("soloist")
            .join("data"),
    )
}
