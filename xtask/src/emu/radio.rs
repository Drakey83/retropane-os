//! The emulator plays a station (R1061): rp-today over the emulated cable
//! with a relay on the PC's end that carries the X51v's own connections
//! (`RPNET PIPE` and `PIPE2`, as `xtask relay-start` does, R1046, R1051) to
//! servers kept inside this program: an internet station with its song
//! titles, a cover search and its pictures. The sequences are played on the
//! screen and every step's screen and the sound itself are kept.
//!
//! Iterate: the textbook test streams from a real station (its songs, its
//! speed and its silence another's, never twice the same) or fakes the
//! player inside a unit test (no cable, no screen, no sound chip). Ours
//! answers the very lines the dock's relay answers, from this program's
//! memory: the whole path runs, dial to loudspeaker, the same every run,
//! with no network, and the recording says what was heard and when.
//!
//! Spotify over a station: LegacySync's own server ([`serve`]: its seal, its
//! encoder, its pieces) runs in this program, with only Spotify itself
//! ([`Desk`]) stood in for. A stand-in for the protocol would pass whatever
//! it was written to think the protocol is; this one can't drift from it.

use super::apps::Hands;
use super::game::ram_log;
use super::happy::{at_rest, card, song_long, tap, tap_at};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app::Program as _;
use rp_app_music::{MusicApp, Spot, Tab, Target};
use rp_hublink::{Do, Kind, State, near};
use rp_legacysync::stream::{link, serve};
use std::collections::VecDeque;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// The PC's time the relay gives: the card's day (`apps::NOON`) at noon.
const PC_UTC: i64 = 19_723 * 86_400 + 12 * 3600;
/// The stations' sound: 128 kbit/s, whole frames, so it loops whole.
const TONE: &[u8] = include_bytes!("../../../lib/mp3/data/tone-48k.mp3");
/// The covers the search finds.
const COVERS: [&[u8]; 2] = [
    include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg"),
    include_bytes!("../../../lib/opus/data/cover-front.jpg"),
];
/// Bytes of sound between a station's titles.
const METAINT: usize = 16_000;
/// The stations on the dial, and the song each says it plays.
pub(super) const STATIONS: [(&str, &str, &str); 6] = [
    ("one", "Harbor Lights FM", "Neon Arcade - Lucid Dreams"),
    ("two", "Low Tide Lo-fi", "Northwind - Blue Hour"),
    ("three", "Ferry Lane Jazz", "The Gulls - Quarter Past Rain"),
    ("four", "Study Beats", "Paper Lamps - Desk Weather"),
    ("five", "Night Plaza", "Mirror Pool - Fountain Level"),
    ("six", "Rainy Room", "Slow Glass - Window Seat"),
];

/// Stations after those, never played: a dial long enough to scrub.
const MORE: usize = 240;

/// The key this program's LegacySync and the X51v share (a test's).
pub(super) const KEY: &str = "0123456789abcdef0123456789abcdef";
/// Spotify's songs: name, artist, album, length (ms).
const SONGS: [(&str, &str, &str, u32); 3] = [
    ("Glass Harbor", "The Low Lamps", "Night Ferry", 201_000),
    ("Paper Moons", "The Low Lamps", "Night Ferry", 187_000),
    ("Slow Signal", "Ada Reeve", "Long Wave", 224_000),
];

/// The songs as LegacySync's library page has them.
fn songs() -> String {
    let mut t = format!("T\t{}\t0\n", SONGS.len());
    for (k, (name, by, album, ms)) in SONGS.iter().enumerate() {
        t += &format!(
            "S\tspotify:track:t{k}\t{name}\t{by}\t{album}\t{ms}\thttps://covers.test/{k}\n"
        );
    }
    t
}

/// Spotify, stood in for: three songs, and what the X51v told it.
#[derive(Default)]
pub(super) struct Desk(Mutex<Playing>);

#[derive(Default)]
struct Playing {
    /// The song, whether it plays, where it was and when that was.
    song: Option<usize>,
    on: bool,
    at: u32,
    since: Option<Instant>,
    /// A count that moves with every change.
    turn: u32,
    /// Every key the X51v pressed, in order.
    told: Vec<String>,
}

impl Playing {
    fn place(&self) -> u32 {
        let more = self.since.filter(|_| self.on);
        self.at + more.map_or(0, |s| s.elapsed().as_millis() as u32)
    }

    fn set(&mut self, song: Option<usize>, on: bool, at: u32) {
        (self.song, self.on, self.at) = (song, on, at);
        self.since = Some(Instant::now());
        self.turn += 1;
    }
}

impl Desk {
    fn now(&self) -> std::sync::MutexGuard<'_, Playing> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl link::Hub for Desk {
    fn answer(&self, ask: &Do<'_>) -> Option<(Kind, Vec<u8>)> {
        let mut p = self.now();
        let (song, place) = (p.song, p.place());
        match *ask {
            Do::Page(_) => return Some((Kind::Page, songs().into_bytes())),
            Do::Cover(u) => {
                return Some((Kind::Cover, COVERS[usize::from(!u.ends_with('0'))].to_vec()));
            }
            Do::Play { uri, .. } => {
                let k = uri.strip_prefix("spotify:track:t")?.parse().ok()?;
                p.told.push(format!("play {k}"));
                p.set(Some(k), true, 0);
            }
            Do::Pause => {
                p.told.push("pause".into());
                p.set(song, false, place);
            }
            Do::Resume => {
                p.told.push("resume".into());
                p.set(song, true, place);
            }
            _ => {}
        }
        None
    }

    fn state(&self) -> (String, u32) {
        let p = self.now();
        let uri = p.song.map(|k| format!("spotify:track:t{k}"));
        let cover = p.song.map(|k| format!("https://covers.test/{k}"));
        let s = p.song.and_then(|k| SONGS.get(k));
        let line = State {
            there: true,
            playing: p.on,
            at: p.place(),
            long: s.map_or(0, |s| s.3),
            uri: uri.as_deref().unwrap_or(""),
            name: s.map_or("", |s| s.0),
            by: s.map_or("", |s| s.1),
            album: s.map_or("", |s| s.2),
            cover: cover.as_deref().unwrap_or(""),
            ..State::default()
        };
        let mut b = [0u8; 1024];
        let n = line.line(&mut b).unwrap_or(0);
        (String::from_utf8_lossy(&b[..n]).into_owned(), p.turn)
    }
}

/// LegacySync's bytes the X51v has taken.
static TOOK: AtomicU64 = AtomicU64::new(0);

/// The sound's bytes a ms (160 kbps), and how far ahead of the X51v it may
/// be (ms).
const A_MS: u64 = 20;
const AHEAD_MS: u64 = 3_000;

/// Spotify's sound: a 440 Hz tone (the station's is another): the samples
/// made, and [`TOOK`] when it began. In the X51v's time, not the PC's: the
/// emulated one runs slower, and a sound at the PC's pace filled the
/// connection till the server gave it up (10 s without room, 2026-12-25).
struct Tone(u64, u64);

impl serve::Source for Tone {
    fn read(&mut self, out: &mut Vec<i16>, wait_ms: u32) -> Result<usize, String> {
        let ms = wait_ms.min(20);
        std::thread::sleep(Duration::from_millis(ms.into()));
        let took = (TOOK.load(Ordering::SeqCst) - self.1) / A_MS;
        if self.0 / 48 > took + AHEAD_MS {
            return Ok(0);
        }
        let n = 48 * u64::from(ms);
        for i in self.0..self.0 + n {
            let t = i as f64 / 48_000.0;
            let v = (8_000.0 * (std::f64::consts::TAU * 440.0 * t).sin()) as i16;
            out.extend([v, v]);
        }
        self.0 += n;
        Ok(n as usize)
    }
}

/// LegacySync's server on this PC alone, for as long as the program runs:
/// its port.
pub(super) fn legacysync(desk: &'static Desk) -> Result<u16, String> {
    let l = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    rp_legacysync::stream::keep_nothing();
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    std::thread::spawn(move || {
        if let Err(e) = serve::serve(&l, KEY, (48_000, 2, 160), desk, || {
            Ok(Tone(0, TOOK.load(Ordering::SeqCst)))
        }) {
            eprintln!("    radio: LegacySync's server ended: {e}");
        }
    });
    Ok(port)
}

/// The next forecast is kept back (`--late`) until the walk lets it go, 3 s
/// after the X51v gave it up, both by the X51v's own clock (2026-12-26: 23 s
/// of the PC's were 3.6 s of its, and the answer was in time).
static SLOW: AtomicBool = AtomicBool::new(false);

/// What the X51v made of a forecast answered too late, by the run log: it
/// gave the question up, passed the answer over, and its next question had
/// its own.
fn late_passed(log: &str) -> Result<(), String> {
    let mut lines = log.lines();
    for want in [
        "net: asked \"RPNET OPENMETEO",
        "net: no answer in 20000 ms",
        "net: the PC caught up at",
        "net: asked \"RPNET ",
    ] {
        if !lines.any(|l| l.starts_with(want)) {
            return Err(format!("radio: after a late answer, no {want:?}"));
        }
    }
    // (every LegacySync link asked for is answered whole)
    let key = serve::for_x51v(serve::HOME, KEY)?.len();
    let mut asked = 0;
    let mut l = log.lines().skip_while(|l| !l.starts_with("net: no answer"));
    while l.any(|l| l.starts_with("net: asked \"RPNET HUB\"")) {
        asked += 1;
        let got = l.find(|l| l.starts_with("net: ")).unwrap_or("nothing");
        if !got.starts_with(&format!("net: {key} bytes answered")) {
            return Err(format!(
                "radio: LegacySync's link after a late answer: {got}"
            ));
        }
    }
    if asked == 0 {
        return Err("radio: LegacySync's link never asked for".into());
    }
    Ok(())
}

/// The asks that had no room for an answer's bytes.
static NO_ROOM: AtomicU64 = AtomicU64::new(0);

/// The one real server a check may reach through this relay, lrclib.net, and
/// then the PC's real time too (its certificate is held to it). Everything
/// else is refused as ever.
pub(super) static LYRICS_OUT: AtomicBool = AtomicBool::new(false);

/// The time a ping is told.
fn told_utc() -> i64 {
    if !LYRICS_OUT.load(Ordering::SeqCst) {
        return PC_UTC;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(PC_UTC, |d| d.as_secs() as i64)
}

/// A connection's bytes for one `DATA`, by the PC relay's own rule
/// (`usb.rs`: what has come, `room` at most; over only when the far end
/// `closed` and nothing of it is left): `None`, over.
fn given(out: &mut VecDeque<u8>, room: usize, closed: bool) -> Option<Vec<u8>> {
    let k = out.len().min(room);
    if k == 0 && closed && out.is_empty() {
        return None;
    }
    Some(out.drain(..k).collect())
}

/// One of the X51v's connections as the relay holds it.
struct Lane {
    host: String,
    asked: Vec<u8>,
    out: VecDeque<u8>,
    /// A station playing: which, since when, its bytes sent so far.
    live: Option<(usize, Instant, usize)>,
    /// LegacySync's own connection, its bytes carried as they are.
    pipe: Option<TcpStream>,
    /// Asked with no room, bytes still to come (said once).
    full: bool,
}

impl Lane {
    /// The request whole: what its host answers.
    fn answer(&mut self, seen: &mut Vec<String>) {
        if self.live.is_some() || !self.asked.ends_with(b"\r\n\r\n") {
            return;
        }
        let text = String::from_utf8_lossy(&self.asked).into_owned();
        self.asked.clear();
        let path = text.split(' ').nth(1).unwrap_or("/").to_string();
        seen.push(format!("{}{path}", self.host));
        if self.host == "station.test" {
            let k = STATIONS
                .iter()
                .position(|s| path.trim_start_matches('/') == s.0)
                .unwrap_or(0);
            self.out.extend(
                format!(
                    "ICY 200 OK\r\nicy-name:{}\r\nicy-br:128\r\nicy-metaint:{METAINT}\r\ncontent-type:audio/mpeg\r\n\r\n",
                    STATIONS[k].1
                )
                .bytes(),
            );
            self.live = Some((k, Instant::now(), 0));
        } else if rp_player::radiodir::MIRRORS.contains(&self.host.as_str()) {
            self.out
                .extend(b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n");
            self.out.extend(directory(&path).bytes());
        } else if self.host == "api.deezer.com" {
            let n = usize::from(!path.to_ascii_lowercase().contains("lucid"));
            self.out.extend(
                format!(
                    "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{{\"data\":[{{\"album\":{{\"cover_medium\":\"https:\\/\\/covers.test\\/{n}.jpg\"}}}}]}}"
                )
                .bytes(),
            );
        } else {
            let n = usize::from(path.contains('1'));
            self.out
                .extend(b"HTTP/1.0 200 OK\r\nContent-Type: image/jpeg\r\n\r\n");
            self.out.extend(COVERS[n]);
        }
    }

    /// A station's sound up to now: four seconds at once, then half again
    /// its own speed (an emulator behind the PC's clock never waits on it).
    fn play_on(&mut self) {
        let Some((k, since, sent)) = &mut self.live else {
            return;
        };
        let due = 64_000 + since.elapsed().as_millis() as usize * 24;
        while *sent < due && self.out.len() < 32_000 {
            self.out.push_back(TONE[*sent % TONE.len()]);
            *sent += 1;
            if sent.is_multiple_of(METAINT) {
                let mut t = format!("StreamTitle='{}';", STATIONS[*k].2).into_bytes();
                t.resize(t.len().next_multiple_of(16), 0);
                self.out.push_back((t.len() / 16) as u8);
                self.out.extend(t);
            }
        }
    }
}

/// A LegacySync in this program, for the X51v to call over the dock.
#[derive(Clone, Copy)]
pub(super) struct Pc {
    /// Its key, as the X51v's address has it.
    pub key: &'static str,
    /// Where it listens on this PC.
    pub port: u16,
}

/// The relay: every line of the image's answered until `stop`; what its
/// connections asked for goes to `seen`.
pub(super) fn relay(
    port: u16,
    stop: &AtomicBool,
    seen: &std::sync::Mutex<Vec<String>>,
    pc: Option<Pc>,
) -> Result<(), String> {
    let mut s = usb_connect(port)?;
    s.set_read_timeout(Some(Duration::from_millis(20)))
        .map_err(|e| e.to_string())?;
    let _ = s.set_nodelay(true);
    let mut lanes: [Option<Lane>; 2] = [None, None];
    let (mut line, mut buf) = (Vec::new(), VecDeque::<u8>::new());
    // (the PC's seconds, not the emulator's: LegacySync's own patience is
    // in these, and a busy PC can hold the emulator still past it)
    let mut last = Instant::now();
    let more = |buf: &mut VecDeque<u8>, s: &mut std::net::TcpStream| -> Result<bool, String> {
        let mut b = [0u8; 4096];
        match s.read(&mut b) {
            Ok(0) => Ok(false),
            Ok(n) => {
                buf.extend(&b[..n]);
                Ok(true)
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(!stop.load(Ordering::Relaxed))
            }
            // (the emulator ended)
            Err(_) => Ok(false),
        }
    };
    loop {
        let Some(b) = buf.pop_front() else {
            if stop.load(Ordering::Relaxed) || !more(&mut buf, &mut s)? {
                return Ok(());
            }
            continue;
        };
        if b != b'\n' {
            line.push(b);
            continue;
        }
        let text = String::from_utf8_lossy(&line).trim_end().to_string();
        line.clear();
        let quiet = core::mem::replace(&mut last, Instant::now()).elapsed();
        if quiet > Duration::from_secs(5) {
            eprintln!(
                "    relay: the emulator said nothing for {} ms",
                quiet.as_millis()
            );
        }
        let Some(at) = text.find("RPNET ") else {
            continue;
        };
        let w: Vec<&str> = text[at..].split(' ').collect();
        let num = |k: usize| w.get(k).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        let refuse = |why: u16| format!("RPNET {why} 0\n").into_bytes();
        let ok = |b: &[u8]| [format!("RPNET 200 {}\n", b.len()).as_bytes(), b].concat();
        let answer = match (w[1], w.get(2).copied().unwrap_or("")) {
            ("PING", _) => format!("RPNET 200 0 {} 0\n", told_utc()).into_bytes(),
            // a slow forecast: the relay at it past the 20 s the X51v waits,
            // as the PC's own would be (one question at a time)
            ("OPENMETEO", _) if SLOW.load(Ordering::SeqCst) => {
                while SLOW.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                eprintln!("    radio: the forecast given up on is answered");
                ok(&[b'x'; 300])
            }
            ("HUB", _) => match pc {
                Some(p) => ok(serve::for_x51v(serve::HOME, p.key)?.as_bytes()),
                None => refuse(404),
            },
            ("PIPE" | "PIPE2", verb) => {
                let n = match verb {
                    "CALL" | "DATA" => num(3),
                    "DIAL" => num(4),
                    _ => 0,
                };
                let mut stuck = Stuck::new();
                while buf.len() < n && !stuck.over(|| format!("{text}: {} of its bytes", buf.len()))
                {
                    if !more(&mut buf, &mut s)? {
                        return Ok(());
                    }
                }
                if buf.len() < n {
                    // (as the relay: the question let go, the next line read)
                    buf.clear();
                    continue;
                }
                let body: Vec<u8> = buf.drain(..n).collect();
                let ln = usize::from(w[1] == "PIPE2");
                let lane = &mut lanes[ln];
                match verb {
                    "DIAL" => {
                        let host = String::from_utf8_lossy(&body).into_owned();
                        let ours = ["station.test", "api.deezer.com", "covers.test"];
                        if LYRICS_OUT.load(Ordering::SeqCst)
                            && (host.as_str(), num(3)) == ("lrclib.net", 443)
                        {
                            let c = TcpStream::connect((host.as_str(), 443));
                            let mut v = seen.lock().map_err(|e| e.to_string())?;
                            v.push(format!("{host}, the real one: {}", c.is_ok()));
                            *lane = c.ok().map(|c| Lane {
                                host,
                                asked: Vec::new(),
                                out: VecDeque::new(),
                                live: None,
                                pipe: Some(c),
                                full: false,
                            });
                            if lane.is_some() { ok(b"") } else { refuse(502) }
                        } else if ours.contains(&host.as_str())
                            || rp_player::radiodir::MIRRORS.contains(&host.as_str())
                        {
                            *lane = Some(Lane {
                                host,
                                asked: Vec::new(),
                                out: VecDeque::new(),
                                live: None,
                                pipe: None,
                                full: false,
                            });
                            ok(b"")
                        } else {
                            let mut v = seen.lock().map_err(|e| e.to_string())?;
                            v.push(format!("{host} refused"));
                            refuse(502)
                        }
                    }
                    "OPEN" => {
                        let c = TcpStream::connect(("127.0.0.1", num(3) as u16));
                        if let Ok(c) = &c {
                            let _ = c.set_nodelay(true).and(c.set_nonblocking(true));
                        }
                        let mut v = seen.lock().map_err(|e| e.to_string())?;
                        v.push(format!("LegacySync: {}", c.is_ok()));
                        *lane = c.ok().map(|c| Lane {
                            host: "LegacySync".into(),
                            asked: Vec::new(),
                            out: VecDeque::new(),
                            live: None,
                            pipe: Some(c),
                            full: false,
                        });
                        if lane.is_some() { ok(b"") } else { refuse(502) }
                    }
                    "DATA" if lane.as_ref().is_some_and(|l| l.pipe.is_some()) => {
                        let c = lane.as_mut().and_then(|l| l.pipe.as_mut());
                        match c.map(|c| carried(c, &body, num(4))) {
                            Some(Ok(b)) => {
                                TOOK.fetch_add(b.len() as u64, Ordering::SeqCst);
                                ok(&b)
                            }
                            e => {
                                eprintln!("    relay: LegacySync's connection ended: {e:?}");
                                *lane = None;
                                refuse(410)
                            }
                        }
                    }
                    "DATA" => match lane {
                        Some(l) => {
                            l.asked.extend(&body);
                            l.answer(&mut *seen.lock().map_err(|e| e.to_string())?);
                            l.play_on();
                            if num(4) == 0 {
                                NO_ROOM.fetch_add(1, Ordering::SeqCst);
                                let left = l.out.len();
                                if left > 0 && l.live.is_none() && !l.full {
                                    l.full = true;
                                    eprintln!(
                                        "    radio: {} asked with no room, {left} bytes still to come",
                                        l.host
                                    );
                                }
                            }
                            // answered whole: the far end closes, as
                            // HTTP/1.0's does
                            let closed = l.live.is_none()
                                && l.host != "station.test"
                                && l.asked.is_empty()
                                && body.is_empty();
                            match given(&mut l.out, num(4), closed) {
                                Some(b) => ok(&b),
                                None => {
                                    *lane = None;
                                    refuse(410)
                                }
                            }
                        }
                        None => refuse(410),
                    },
                    "SHUT" => {
                        *lane = None;
                        ok(b"")
                    }
                    "CALL" => {
                        match pc.and_then(|p| near::answer(p.key.as_bytes(), &body, p.port)) {
                            Some(a) => ok(&a),
                            None => refuse(504),
                        }
                    }
                    _ => refuse(502),
                }
            }
            _ => refuse(404),
        };
        if s.write_all(&answer).is_err() {
            return Ok(());
        }
    }
}

/// A wait of the relay's that must not be for good: said after 5 s of the
/// PC's, over after a minute (the PC's relay gives up in 5 s; here a busy
/// PC can hold the emulator still for 20).
struct Stuck {
    from: Instant,
    said: bool,
}

impl Stuck {
    fn new() -> Self {
        Self {
            from: Instant::now(),
            said: false,
        }
    }

    /// Whether it has gone on too long; `what`: what is waited for.
    fn over(&mut self, what: impl Fn() -> String) -> bool {
        let s = self.from.elapsed().as_secs();
        let over = s >= 60;
        if over || (s >= 5 && !core::mem::replace(&mut self.said, true)) {
            eprintln!("    relay: {s} s in one wait: {}", what());
        }
        over
    }
}

/// `body` to LegacySync whole, and what it has sent, `room` bytes at most.
fn carried(c: &mut TcpStream, mut body: &[u8], room: usize) -> std::io::Result<Vec<u8>> {
    let waits = |e: &std::io::Error| e.kind() == std::io::ErrorKind::WouldBlock;
    let mut stuck = Stuck::new();
    while !body.is_empty() {
        if stuck.over(|| format!("LegacySync takes nothing, {} B left", body.len())) {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        match c.write(body) {
            Ok(n) => body = &body[n..],
            Err(e) if waits(&e) => std::thread::sleep(Duration::from_millis(1)),
            Err(e) => return Err(e),
        }
    }
    let mut b = vec![0u8; room];
    let n = match c.read(&mut b) {
        Ok(0) if room > 0 => return Err(std::io::ErrorKind::ConnectionReset.into()),
        Ok(n) => n,
        Err(e) if waits(&e) => 0,
        Err(e) => return Err(e),
    };
    b.truncate(n);
    Ok(b)
}

/// Whether this run's X51v is told no card is in: its radio asks the
/// directory and keeps the lists in RAM (`RP_TODAY_RADIO_NO_CARD=1 cargo
/// xtask emu-radio`, the image built with it too).
fn no_card() -> bool {
    std::env::var_os("RP_TODAY_RADIO_NO_CARD").is_some()
}

/// The station directory's answer to `path`: [`STATIONS`], then [`MORE`]
/// (one country, Finland).
fn directory(path: &str) -> String {
    if path.starts_with("/json/countries") {
        return r#"[{"name":"Finland","iso_3166_1":"FI","stationcount":246}]"#.into();
    }
    let most = path
        .rsplit_once("limit=")
        .and_then(|(_, n)| n.parse().ok())
        .unwrap_or(0);
    let row = |key: &str, name: &str, votes: usize| {
        format!(
            r#"{{"stationuuid":"{key}","name":"{name}","url":"http://station.test/{key}","url_resolved":"","tags":"jazz","country":"Finland","codec":"MP3","bitrate":128,"hls":0,"votes":{votes}}}"#
        )
    };
    let first = STATIONS.iter().enumerate();
    let first = first.map(|(k, (key, name, _))| row(key, name, 900 - k));
    let more = (0..MORE).map(|k| row(&format!("more{k}"), &format!("Far Station {k}"), 800 - k));
    let rows: Vec<String> = first.chain(more).take(most).collect();
    format!("[{}]", rows.join(","))
}

/// The stations in the list `l` once read whole from the directory and put
/// on the card, by the run log (its first page alone is not it).
fn list_kept(log: &str, l: rp_player::radiodir::List) -> Option<usize> {
    log.lines().rev().find_map(|t| {
        let (_, t) = t.split_once(l.path())?;
        let (n, rest) = t
            .strip_prefix(" read from the directory, ")?
            .split_once(' ')?;
        (!rest.contains("first page")).then(|| n.parse().ok())?
    })
}

/// The stations of the list `l` as its file holds them, made here from
/// [`directory`]'s answers to the image's own questions.
fn served(l: rp_player::radiodir::List) -> Result<Vec<u8>, String> {
    use rp_player::radiodir::{GENRES, HEAD, Kind, LINE_MAX, List, Reader, Writer, address, line};
    let mut file = Vec::new();
    let mut put = |sector: u32, b: &[u8]| {
        let at = sector as usize * 512;
        if file.len() < at + b.len() {
            file.resize(at + b.len(), 0);
        }
        file[at..at + b.len()].copy_from_slice(b);
        true
    };
    let mut w = Writer::new(l != List::Popular);
    let parts = match l {
        List::Popular => 0..1,
        List::Genres => 0..GENRES.len(),
        // (the countries first: the one)
        List::Places => 1..2,
    };
    for part in parts {
        let mut url = [0u8; 512];
        let n = address(l, part as u8, 0, b"FI", false, &mut url);
        let url = String::from_utf8_lossy(&url[..n]).into_owned();
        let path = url.trim_start_matches("http://").split_once('/');
        let path = path.ok_or("radio: no question")?.1;
        let (mut kept, mut lost) = (0, false);
        Reader::new().feed(directory(&format!("/{path}")).as_bytes(), &mut |r| {
            let kind = match l {
                List::Popular => Kind::Popular,
                List::Genres => Kind::Genre(GENRES[part].0),
                List::Places => Kind::Place(b"Finland"),
            };
            let mut b = [0u8; LINE_MAX];
            if kept < l.per_part()
                && let Some((n, (g0, g1))) = line(r, kind, &mut b)
            {
                lost |= !w.add(&b[..n], &b[g0..g1], &mut put);
                kept += 1;
            }
        });
        if lost {
            return Err(format!("radio: {}: too long to make here", l.path()));
        }
    }
    let n = w.finish(1, &mut put).ok_or("radio: no list")?;
    file.truncate(n);
    Ok(file.split_off(HEAD))
}

/// R1162: the card after a run that saved its three station lists itself:
/// each whole under its name (as many stations as the image said it read,
/// every line one the directory gave), no writer's own file left, and every
/// file that was there before it as it was.
fn lists_saved(sd: &Path, before: &[(&'static str, Vec<u8>)], log: &str) -> Result<(), String> {
    use rp_player::radiodir::{HEAD, Head, List};
    let img = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let start = img
        .get(454..458)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u32::from_le_bytes);
    let mut v = rp_fat::AnyVolume::mount(Disk(img), start).map_err(|e| e.name().to_string())?;
    let mut read = |path: &str| -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        v.read_range(path, 0, u64::MAX, &mut [0u8; 32 * 1024], &mut |p| {
            out.extend_from_slice(p);
        })
        .map_err(|e| format!("radio: {path} on the card: {}", e.name()))?;
        Ok(out)
    };
    for (path, data) in before {
        if &read(path)? != data {
            return Err(format!("radio: {path} was written over"));
        }
    }
    for l in [List::Popular, List::Genres, List::Places] {
        let file = read(l.path())?;
        let head = file
            .get(..HEAD)
            .and_then(Head::read)
            .ok_or_else(|| format!("radio: {} has no index", l.path()))?;
        let text = &file[HEAD..];
        let lines = text.iter().filter(|&&b| b == b'\n').count();
        let said = list_kept(log, l).unwrap_or(0);
        if said == 0 || lines != said || head.total as usize != said || !text.ends_with(b"\n") {
            return Err(format!(
                "radio: {}: {said} stations read, its index says {}, {lines} are there",
                l.path(),
                head.total
            ));
        }
        let want = served(l)?;
        if text != want {
            let at = text.iter().zip(&want).take_while(|(a, b)| a == b).count();
            return Err(format!(
                "radio: {}: {} bytes on the card, {} served, the first other one at {at}",
                l.path(),
                text.len(),
                want.len()
            ));
        }
        eprintln!(
            "    radio: {} saved whole: {lines} stations, {} bytes, each as served",
            l.path(),
            text.len()
        );
    }
    for left in [
        "RPSYS/RADIO.TMP",
        "RPSYS/PICTURES.TMP",
        "RPSYS/MAP.TMP",
        "RPSYS/SHARE.TMP",
    ] {
        match v.read_range(left, 0, 1, &mut [0u8; 32 * 1024], &mut |_| {}) {
            Err(rp_fat::Error::NotFound) => {}
            Err(e) => return Err(format!("radio: {left} on the card: {}", e.name())),
            Ok(_) => return Err(format!("radio: {left} left on the card")),
        }
    }
    Ok(())
}

/// What the no-card run must show: every list read from the directory, and
/// nothing asked twice.
fn kept_in_ram(seen: &[String], log: &str) -> Result<(), String> {
    let asked: Vec<&String> = seen.iter().filter(|s| s.contains("/json/")).collect();
    for (k, a) in asked.iter().enumerate() {
        if asked[..k].contains(a) {
            return Err(format!("radio: asked twice with no card: {a}"));
        }
    }
    use rp_player::radiodir::List;
    for l in [List::Popular, List::Genres, List::Places] {
        let whole = log.lines().any(|t| {
            t.contains(l.path())
                && t.contains("read from the directory")
                && !t.contains("first page")
        });
        if !whole {
            return Err(format!("radio: {} never read with no card", l.path()));
        }
    }
    eprintln!("    radio: no card: {} asks, none twice", asked.len());
    Ok(())
}

/// The station lists as the X51v keeps them on its card, each naming
/// [`STATIONS`], of a day far ahead (never asked for anew).
fn lists() -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    use rp_player::radiodir::{HEAD, List, Writer};
    [List::Popular, List::Genres, List::Places]
        .into_iter()
        .map(|list| {
            let mut file = vec![0u8; HEAD];
            let mut put = |sector: u32, b: &[u8]| {
                let at = sector as usize * 512;
                if file.len() < at + b.len() {
                    file.resize(at + b.len(), 0);
                }
                file[at..at + b.len()].copy_from_slice(b);
                true
            };
            let mut w = Writer::new(!matches!(list, List::Popular));
            for (k, (key, name, _)) in STATIONS.iter().enumerate() {
                let group = if k < 3 { "Lo-fi" } else { "Jazz" };
                let line = format!(
                    "Z\thttp://station.test/{key}\t{name}\t{group}, Finland\t128K MP3\t{}\tradio:{key}\n",
                    90 - k
                );
                if !w.add(line.as_bytes(), group.as_bytes(), &mut put) {
                    return Err(format!("radio: {name} not on the list"));
                }
            }
            for k in 0..MORE {
                let line = format!(
                    "Z\thttp://station.test/more{k}\tFar Station {k}\tJazz, Finland\t128K MP3\t{}\tradio:more{k}\n",
                    80 - k / 4
                );
                if !w.add(line.as_bytes(), b"Jazz", &mut put) {
                    return Err(format!("radio: station {k} not on the list"));
                }
            }
            let n = w.finish(60_000, &mut put).ok_or("radio: no list")?;
            file.truncate(n);
            Ok((list.path(), file))
        })
        .collect()
}

/// Where the Music app draws `t`, on its Now Playing or its Radio page.
pub(super) fn place(t: Target, radio: bool) -> Result<rp_app::Rect, String> {
    let mut m = MusicApp::new(rp_app::system::System::DEFAULT);
    if matches!(t, Target::Cloud(_) | Target::CloudList(_)) {
        // (Spotify's songs; its lists stand on the Lists page)
        m.show_spotify(rp_app_music::cloud::List::Songs, b"", songs().as_bytes());
        if matches!(t, Target::CloudList(_)) {
            m.show_music_app(Tab::Lists, b"0|Blue Hour 1|Northwind|Blue Hour|1|60\n", b"");
        }
    } else if radio {
        m.show_music_tuner(
            b"T\t6\t0\t6\t\nZ\thttp://a\tA\tLo-fi\t128K\t1\tradio:a\n",
            0,
            &[],
        );
    } else {
        m.show_music_app(
            Tab::Now,
            b"0|Blue Hour 1|Northwind|Blue Hour|1|60\n",
            b"P 0 4 60 0 0 0 153\nQ 0 0\n",
        );
        // (its key is there only for a song that has them)
        if matches!(t, Target::Lyrics) {
            m.show_music_lyrics(
                b"Blue Hour 1\nNorthwind\nBlue Hour\n0 - -\n",
                b"[00:01.00]one\n[00:02.00]two\n",
                false,
            );
        }
    }
    spot_in(m, t).map_err(|e| format!("radio: {e}"))
}

/// Where `m` draws `t`.
pub(super) fn spot_in(mut m: MusicApp, t: Target) -> Result<rp_app::Rect, String> {
    // (the deck's pieces as the card gives them: without them the page
    // waits, its keys not drawn)
    let mut cx = crate::app_mockups::mock_ctx();
    let words = rp_draw::pics::Pics::words(&rp_app::kit::PIC_CLASSES);
    let store: &'static mut [u32] = Box::leak(vec![0; words].into_boxed_slice());
    cx.pics = Some(Box::leak(Box::new(rp_draw::pics::Pics::new(
        store,
        &rp_app::kit::PIC_CLASSES,
    ))));
    let files: &'static [crate::usb::CardFile] =
        Box::leak(crate::music_mockups::card_files().into_boxed_slice());
    m.show_deck_art(&cx, &|stem| {
        let f = files.iter().find(|f| f.1.as_bytes() == stem);
        f.map_or(&[][..], |f| f.0.as_slice())
    });
    m.draw(&mut Box::new(rp_draw::Frame::new()), &cx);
    m.spot(Spot::Music(t))
        .ok_or_else(|| format!("the Music app drew no {t:?}"))
}

/// The taps from Today to the radio's dial, and the dial's place on screen.
pub struct Walk {
    /// Each tap, and how long its screen is given.
    pub to_dial: [((u16, u16), u32); 5],
    /// The dial.
    pub dial: rp_app::Rect,
}

/// [`radio`]'s own way to the dial, for the X51v's unattended run
/// ([`crate::lookcheck::radio_recording`]).
pub fn walk() -> Result<Walk, String> {
    let mid = |r: rp_app::Rect| (r.x + r.w / 2, r.y + r.h / 2);
    let [start, programs, music, record] = super::happy::music_taps()?;
    Ok(Walk {
        to_dial: [
            (start, 2000),
            (programs, 4000),
            (music, 4000),
            (record, 8000),
            (mid(place(Target::Tuner, false)?), 6000),
        ],
        dial: place(Target::Dial, true)?,
    })
}

/// The station the test's lists change genre at ([`lists`]): Jazz after
/// three of Lo-fi, a tall tick of its own.
const JAZZ: usize = 3;

/// The first tall tick out of place, `tall` the columns lit on their rows:
/// one every tenth station, and one at [`JAZZ`], where a name begins (kit
/// 17's first run called that one wrong on 155 screens), with no station
/// but the first's to its left. Any other is the block R1096 took out.
fn tall_wrong(tall: &[usize]) -> Option<usize> {
    let tick = usize::from(rp_app_music::tuner::TICK);
    let mut edges = tall
        .iter()
        .copied()
        .filter(|x| x.checked_sub(1).is_none_or(|b| !tall.contains(&b)));
    // (counted from the right, where only tenths are)
    let last = edges.clone().next_back()?;
    let mut before = 0;
    edges.find(|x| {
        let off = (last - x) % (10 * tick);
        let jazz = off == (10 - JAZZ) * tick && before <= 1;
        before += 1;
        off != 0 && !jazz
    })
}

/// What is wrong with the dial's scale on a screen (R1096), the dial at `g`:
/// its ticks two pixels wide and [`rp_app_music::tuner::TICK`] apart, the
/// same on every row of theirs, the tall ones in their places
/// ([`tall_wrong`]), none under them.
fn scale_wrong(rgb: &[u8], g: rp_app::Rect) -> Option<String> {
    let amber = |x: usize, y: usize| {
        let p = &rgb[(y * rp_today::W + x) * 3..][..3];
        p[0] > 190 && (130..=215).contains(&p[1]) && p[2] < 140
    };
    let (left, right) = (usize::from(g.x) + 4, usize::from(g.right()) - 4);
    let mid = usize::from(g.x + g.w / 2);
    // (the needle's own columns aside)
    let row = |y: u16| -> Vec<usize> {
        (left..right)
            .filter(|x| !(mid - 3..mid + 4).contains(x) && amber(*x, usize::from(g.y + y)))
            .collect()
    };
    let short = row(90);
    if short.len() < 20 {
        return Some(format!("only {} px of ticks", short.len()));
    }
    let phase = mid % 6;
    if let Some(x) = short.iter().find(|x| (**x + 6 - phase) % 6 > 1) {
        return Some(format!("a tick out of step at x {x}"));
    }
    for y in 79..104 {
        let other = row(y);
        if other != short {
            let x = other
                .iter()
                .chain(&short)
                .filter(|x| other.contains(x) != short.contains(x))
                .min();
            return Some(format!("row {y} unlike row 90 from x {x:?}"));
        }
    }
    let tall = row(70);
    if let Some(x) = tall_wrong(&tall) {
        return Some(format!("a tall tick out of step at x {x}"));
    }
    (107..115)
        .find(|y| row(*y) != tall)
        .map(|y| format!("row {y} unlike the tall ticks' top"))
        .or_else(|| {
            (119..128)
                .find(|y| !row(*y).is_empty())
                .map(|y| format!("ticks under the scale, row {y}"))
        })
}

/// The dial scrubbed as the user did (R1096, 2026-12-24): out along the
/// scale, then back to the right, each move's screens looked at as they
/// come, mid-frame too. Every wrong one is kept.
///
/// Iterate: a look check compares a rested screen with a picture kept by
/// hand; a flicker is never in a rested screen. The scale's own rule (a
/// tick every six pixels, every row alike) judges any moment, so each frame
/// of a scrub is checked with nothing kept.
fn scrubbed(hands: &Hands, qmp: &mut crate::screen::Qmp, g: rp_app::Rect) -> Result<(), String> {
    let y = g.y + 90;
    let (mut looked, mut wrong) = (0, Vec::new());
    for sweep in 0..8 {
        let right = sweep >= 3;
        for i in 0..=14u16 {
            let x = if right { 60 + i * 23 } else { 400 - i * 23 };
            touch(qmp, &Action::TouchDown(x, y))?;
            for k in 0..4 {
                hands.hold(9)?;
                let rgb = hands.dump_now("radio-scrub")?;
                looked += 1;
                if let Some(w) = scale_wrong(&rgb, g) {
                    let name = format!("scrub-wrong-{}", wrong.len());
                    if wrong.len() < 12 {
                        hands.dump(&format!("radio-{name}"))?;
                        let at = scratch(hands.root, &format!("apps-radio-{name}.png"))?;
                        let png = crate::ui_preview::png_rgb(480, 640, &rgb);
                        std::fs::write(&at, png).map_err(|e| e.to_string())?;
                    }
                    let way = if right { "right" } else { "left" };
                    wrong.push(format!("{way}, sweep {sweep} move {i} look {k}: {w}"));
                }
            }
        }
        touch(qmp, &Action::TouchUp)?;
        hands.hold(300)?;
    }
    eprintln!(
        "    radio: the dial scrubbed, {looked} screens, {} wrong",
        wrong.len()
    );
    for w in wrong.iter().take(40) {
        eprintln!("      {w}");
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "radio: the dial's scale wrong on {} screens",
            wrong.len()
        ))
    }
}

/// `cargo xtask emu-radio`: the sequence of kit 10's photos on the emulator,
/// dock and all: a card song playing, a station from the dial over it, Now
/// Playing with its song's cover, Pause, Play; then a song of Spotify's over
/// the station, Now Playing, Pause. Each step's screen is kept
/// (`target/emulator/apps-radio-*.ppm`), the run log and the sound too.
pub fn radio(root: &Path, lists_own: bool, late: bool) -> Result<(), String> {
    SLOW.store(late, Ordering::SeqCst);
    if !has_usb_model(root) {
        return Err("radio: this emulator has no USB controller model".into());
    }
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, "radio-card.img")?;
    let mut files = vec![
        ("Music/A1.mp3", song_long("Blue Hour", 1, COVERS[0], 40)),
        ("Music/B1.mp3", song_long("Harbor", 1, COVERS[1], 40)),
    ];
    if !lists_own && !no_card() {
        files.extend(lists()?);
    }
    card(root, &sd, &files)?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let wav = scratch(root, "radio.wav")?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = if hands.wsl {
        to_wsl_path(&wav)
    } else {
        wav.display().to_string()
    };
    let mut args: Vec<String> = usb_args(18).into();
    args.extend([
        "-icount".into(),
        "shift=0".into(),
        "-audiodev".into(),
        format!("wav,id=snd,path={wav_path}{WAV_VOICE}"),
        "-machine".into(),
        "audiodev=snd".into(),
    ]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let (stop, seen) = (AtomicBool::new(false), std::sync::Mutex::new(Vec::new()));
    let desk: &'static Desk = Box::leak(Box::default());
    // (the no-card run has no LegacySync either)
    let pc = if no_card() {
        None
    } else {
        Some(Pc {
            key: KEY,
            port: legacysync(desk)?,
        })
    };
    let log = std::cell::RefCell::new(String::new());
    let walk = || -> Result<(), String> {
        let shot = |name: &str| hands.dump(&format!("radio-{name}")).map(|_| ());
        at_rest(&hands, "radio-0-today")?;
        if late {
            let read = || -> Result<String, String> {
                hands.hold(1000)?;
                ram_log(root, hands.wsl)
            };
            for _ in 0..40 {
                if read()?.contains("net: no answer in 20000 ms") {
                    break;
                }
            }
            hands.hold(3000)?;
            SLOW.store(false, Ordering::SeqCst);
            for _ in 0..40 {
                *log.borrow_mut() = read()?;
                if late_passed(&log.borrow()).is_ok() {
                    break;
                }
            }
            return Ok(());
        }
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        // Music's page, its record tapped: the app
        super::happy::music_opened(&hands, &mut qmp)?;
        shot("1-app")?;
        hands.play(&mut qmp, &tap(place(Target::Player(1), false)?))?;
        hands.hold(6000)?;
        shot("2-card-song")?;
        hands.play(&mut qmp, &tap(place(Target::Tuner, false)?))?;
        hands.hold(if no_card() { 40_000 } else { 4000 })?;
        shot("3-dial")?;
        if lists_own {
            // R1162: the three lists asked of the directory and saved while
            // the card song plays
            use rp_player::radiodir::List;
            let all = [List::Popular, List::Genres, List::Places];
            for _ in 0..300 {
                let text = ram_log(root, hands.wsl)?;
                if all.iter().all(|&l| list_kept(&text, l).is_some()) {
                    hands.hold(3000)?;
                    return shot("4-lists");
                }
                hands.hold(1000)?;
            }
            return Err("radio: the three lists were never saved (300 s)".into());
        }
        let g = place(Target::Dial, true)?;
        let x = g.x + g.w / 2 + 2 * rp_app_music::tuner::TICK + 1;
        hands.play(&mut qmp, &tap_at((x, g.y + 70)))?;
        hands.hold(15_000)?;
        shot("4-tuned")?;
        hands.play(&mut qmp, &tap(place(Target::Tab(0), true)?))?;
        hands.hold(8000)?;
        shot("5-now")?;
        hands.hold(500)?;
        shot("5b-now-half-a-second-on")?;
        hands.play(&mut qmp, &tap(place(Target::Player(1), false)?))?;
        hands.hold(4000)?;
        shot("6-paused")?;
        hands.play(&mut qmp, &tap(place(Target::Player(1), false)?))?;
        hands.hold(6000)?;
        shot("7-on")?;
        hands.play(&mut qmp, &tap(place(Target::Tuner, false)?))?;
        hands.hold(4000)?;
        shot("8-dial-again")?;
        if no_card() {
            return Ok(());
        }
        scrubbed(&hands, &mut qmp, g)?;
        // Spotify over the station: Lists, its songs, the first one
        // (the Radio page has no foot tabs: by its bar to Now Playing)
        hands.play(&mut qmp, &tap(place(Target::Tab(0), true)?))?;
        hands.hold(4000)?;
        hands.play(&mut qmp, &tap(place(Target::Tab(5), false)?))?;
        hands.hold(4000)?;
        shot("9-lists")?;
        // R1150: past two minutes up, LegacySync's idle end: a connection
        // whose clock began at 0 closed as it opened (a run that got here
        // at 115 s passed, one at 121 s failed)
        hands.hold(30_000)?;
        hands.play(&mut qmp, &tap(place(Target::CloudList(0), false)?))?;
        hands.hold(8000)?;
        shot("10-spotify-songs")?;
        hands.play(&mut qmp, &tap(place(Target::Cloud(0), false)?))?;
        hands.hold(12_000)?;
        shot("11-spotify-plays")?;
        hands.play(&mut qmp, &tap(place(Target::Tab(0), false)?))?;
        hands.hold(6000)?;
        shot("12-spotify-now")?;
        hands.play(&mut qmp, &tap(place(Target::Player(1), false)?))?;
        hands.hold(4000)?;
        shot("13-spotify-paused")?;
        Ok(())
    };
    let run = || -> Result<(), String> {
        std::thread::scope(|t| {
            let r = t.spawn(|| relay(18, &stop, &seen, pc));
            let done = walk();
            SLOW.store(false, Ordering::SeqCst);
            let text = ram_log(root, hands.wsl);
            stop.store(true, Ordering::Relaxed);
            let relayed = r.join().map_err(|_| "radio: the relay fell".to_string())?;
            if let Ok(text) = text {
                *log.borrow_mut() = text;
            }
            done.and(relayed)
        })
    };
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: "OS: starting from the card",
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&run),
            then: None,
            // (a full PC takes eight minutes to start it, emu-today
            // 2026-12-25)
            timeout: Duration::from_secs(1800),
        },
    );
    let log = log.into_inner();
    let seen = seen.into_inner().map_err(|e| e.to_string())?;
    let kept = dir.join("radio-runlog.txt");
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    for s in &seen {
        eprintln!("    radio: the X51v's own connection: {s}");
    }
    ran?;
    if crashed(&log) {
        return Err(format!("radio: the image crashed:{log}"));
    }
    if late {
        late_passed(&log)?;
        eprintln!(
            "    radio --late OK: a forecast answered too late passed over, the next question's answer its own ({})",
            kept.display()
        );
        return Ok(());
    }
    if lists_own {
        lists_saved(&sd, &files, &log)?;
        eprintln!(
            "    radio --lists OK: three station lists read from the directory and saved whole on the card, its songs as they were; {} asks with no room ({})",
            NO_ROOM.load(Ordering::SeqCst),
            kept.display()
        );
        return Ok(());
    }
    if !seen.iter().any(|s| s == "station.test/three") {
        return Err(format!("radio: the station tapped never played: {seen:?}"));
    }
    if no_card() {
        kept_in_ram(&seen, &log)?;
        return Ok(());
    }
    for l in log.lines().filter(|l| l.contains("(R1049)")) {
        eprintln!("    radio: {l}");
    }
    // (the step above means nothing before then: said, never passed over)
    let stopped = log
        .split("the station stopped for LegacySync")
        .nth(1)
        .and_then(|l| l.lines().find(|l| l.contains("(R1049)")))
        .and_then(|l| l.rsplit_once(" at ")?.1.split(' ').next()?.parse().ok());
    if stopped.is_none_or(|ms: u64| ms < rp_player::hub::IDLE_MS) {
        return Err(format!(
            "radio: Spotify over a station: the station stopped at {stopped:?} ms, not past two minutes up (R1150)"
        ));
    }
    let told = desk.now().told.clone();
    eprintln!("    radio: what the X51v told Spotify: {told:?}");
    if told != ["play 0", "pause"] {
        return Err(format!(
            "radio: Spotify over a station: told {told:?}, not to play its first song and pause ({})",
            kept.display()
        ));
    }
    eprintln!(
        "    radio OK (screens target/emulator/apps-radio-*.ppm, {})",
        kept.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ask with no room isn't the far end's end while some is left, and
    /// the PC's relay still goes by the same rule. The real lists' answers
    /// (the most a part asks for, too) come whole to a reader slower than
    /// the dock, and the X51v never asks with its buffer full.
    #[test]
    fn an_ask_with_no_room_is_not_the_end() {
        let mut one = VecDeque::from(vec![7u8; 3]);
        assert_eq!(given(&mut one, 0, true), Some(Vec::new()), "3 are left");
        assert_eq!(given(&mut one, 9, true), Some(vec![7; 3]));
        assert_eq!(given(&mut one, 0, false), Some(Vec::new()), "still open");
        assert_eq!(given(&mut one, 0, true), None, "over");
        let usb = include_str!("../usb.rs");
        assert!(usb.contains("$k = [Math]::Min($c.Available, $room)"));
        assert!(usb.contains(
            "if ($k -eq 0 -and $c.Client.Poll(0, [Net.Sockets.SelectMode]::SelectRead) -and $c.Available -eq 0)"
        ));

        for most in [30, 60, 150, 600] {
            let whole = directory(&format!("/json/stations/search?limit={most}"));
            let mut out: VecDeque<u8> = whole.bytes().collect();
            let mut net = rp_player::dock::Net::<1024>::new([0; 6]);
            net.dock = true;
            let s = net.connect(([127, 0, 0, 1], 9), 1, 2).expect("a stream");
            let mut q = [0u8; 8192];
            net.pipe.ask(&mut q, true).expect("the open");
            net.pipe.answered(true, b"");
            let (mut got, mut full) = (Vec::new(), 0);
            for turn in 0..100_000 {
                if let Some(n) = net.pipe.ask(&mut q, true) {
                    let line = String::from_utf8_lossy(&q[..n]).into_owned();
                    let room = line
                        .trim_end()
                        .rsplit(' ')
                        .next()
                        .and_then(|t| t.parse().ok());
                    let room: usize = room.expect("its room");
                    full += usize::from(room == 0 && !out.is_empty());
                    match given(&mut out, room, true) {
                        Some(b) => net.pipe.answered(true, &b),
                        None => net.pipe.answered(false, b""),
                    }
                }
                let mut t = net.tcp(s).expect("the stream");
                if turn % 4 == 3 {
                    let mut b = [0u8; 1024];
                    let n = t.read(&mut b);
                    got.extend_from_slice(&b[..n]);
                }
                if t.gone() {
                    break;
                }
            }
            assert_eq!(got.len(), whole.len(), "limit {most}");
            assert_eq!(got, whole.as_bytes());
            assert_eq!(full, 0, "limit {most}: asked with no room");
        }
    }

    /// The lists the card is compared with: every one the directory gives.
    #[test]
    fn the_lists_served_are_whole() {
        use rp_player::radiodir::{GENRES, List};
        let lines = |l| {
            let t = served(l).expect("made");
            assert_eq!(t.last(), Some(&b'\n'));
            t.iter().filter(|&&b| b == b'\n').count()
        };
        assert_eq!(lines(List::Popular), STATIONS.len() + MORE);
        assert_eq!(lines(List::Genres), GENRES.len() * List::Genres.per_part());
        assert_eq!(lines(List::Places), List::Places.per_part());
    }

    /// Every key the walk taps is on its page.
    #[test]
    fn the_walks_keys_are_drawn() {
        for (t, radio) in [
            (Target::Player(1), false),
            (Target::Tuner, false),
            (Target::Dial, true),
            (Target::Tab(0), true),
            (Target::Tab(5), false),
            (Target::CloudList(0), false),
            (Target::Cloud(0), false),
        ] {
            let r = place(t, radio);
            std::eprintln!("{t:?}: {r:?}");
            assert!(r.is_ok(), "{t:?}: {r:?}");
        }
    }

    /// The tall ticks (two pixels each) starting at these columns.
    fn at(edges: &[usize]) -> Vec<usize> {
        edges.iter().flat_map(|x| [*x, x + 1]).collect()
    }

    /// The dial's tall ticks as drawn pass wherever it is turned; R1096's
    /// block of them (each neighbour's genre named), and one out of place,
    /// don't.
    #[test]
    fn a_name_s_tall_tick_is_right_and_a_block_of_them_is_not() {
        // the first station, Jazz three on, then every tenth; the first two
        // gone off the left; tenths alone; none
        for right in [
            &[228, 246, 288, 348, 408][..],
            &[30, 72, 132, 192],
            &[42, 102, 162],
            &[],
        ] {
            assert_eq!(tall_wrong(&at(right)), None, "{right:?}");
        }
        for (wrong, x) in [
            (&[24, 30, 36, 42, 48, 102, 162][..], 24),
            (&[42, 102, 120, 162, 222], 120),
            (&[228, 252, 288, 348], 252),
            (&[228, 246, 252, 288, 348], 252),
        ] {
            assert_eq!(tall_wrong(&at(wrong)), Some(x), "{wrong:?}");
        }
    }
}
