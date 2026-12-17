//! The X51v's one connection (K12; `rp_hublink`): sound, library pages,
//! covers and what plays go down it, asks come up it, all under the key in
//! its first line.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rp_hublink::{Do, Kind, LINE, PIECE, head};

use super::aac::AacStream;
use super::serve::Source;

/// Its path: `/link?k=<key>`.
pub const PATH: &str = "/link";

/// What answers the X51v's asks.
pub trait Hub: Sync {
    /// `ask` done, and what to send back.
    fn answer(&self, ask: &Do<'_>) -> Option<(Kind, Vec<u8>)>;
    /// What plays (`rp_hublink::State`'s line) and a count that moves as it
    /// changes.
    fn state(&self) -> (String, u32);
    /// An X51v's connection opened, or ended.
    fn here(&self, _on: bool) {}
    /// What is to be told unasked (the organizer's changes).
    fn more(&self) -> Option<(Kind, Vec<u8>)> {
        None
    }
    /// The sound's kbit/s, if it is chosen here.
    fn kbps(&self) -> Option<u32> {
        None
    }
}

impl Hub for crate::spotify::service::Service {
    fn answer(&self, ask: &Do<'_>) -> Option<(Kind, Vec<u8>)> {
        Self::answer(self, ask)
    }
    fn state(&self) -> (String, u32) {
        Self::state(self)
    }
    fn here(&self, on: bool) {
        Self::here(self, on);
    }
    fn kbps(&self) -> Option<u32> {
        Self::kbps(self)
    }
    fn more(&self) -> Option<(Kind, Vec<u8>)> {
        self.live().more()
    }
}

/// How long an X51v that had the sound may be gone before the player is told
/// to pause: a lost network comes back within it, a flat battery doesn't,
/// and the player would go on to nobody.
const AWAY: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 60_000 });

/// Asks worked on at once that go to the network.
const ASKS: usize = 4;
/// Pieces of other things sent between two reads of the sound: 2 KB each
/// 20 ms is 100 KB/s, a page in a blink, and never 12 ms of a slow link.
const BETWEEN: usize = 2;
/// The state said again when nothing changed (the link shown alive, the
/// position kept true).
const AGAIN: Duration = Duration::from_secs(5);

/// A message going: its kind, its ask, its bytes, how many have gone.
type Going = (Kind, u8, Vec<u8>, usize);

/// Messages waiting to go, by piece.
#[derive(Default)]
struct Out {
    q: Mutex<VecDeque<Going>>,
    more: Condvar,
}

impl Out {
    fn put(&self, kind: Kind, ask: u8, b: Vec<u8>) {
        let mut q = self.q.lock().unwrap_or_else(PoisonError::into_inner);
        q.push_back((kind, ask, b, 0));
        self.more.notify_one();
    }

    /// The next piece, its header with it.
    fn piece(&self) -> Option<Vec<u8>> {
        let mut q = self.q.lock().unwrap_or_else(PoisonError::into_inner);
        let (kind, ask, b, at) = q.front_mut()?;
        let n = (b.len() - *at).min(PIECE);
        let last = *at + n == b.len();
        let mut p = head(*kind, *ask, last, n).to_vec();
        p.extend_from_slice(&b[*at..*at + n]);
        *at += n;
        if last {
            q.pop_front();
        }
        Some(p)
    }

    fn wait(&self, ms: u64) {
        let q = self.q.lock().unwrap_or_else(PoisonError::into_inner);
        if q.is_empty() {
            let _ = self.more.wait_timeout(q, Duration::from_millis(ms));
        }
    }
}

/// `conn` (its request read and allowed, `rest` what came after it) served
/// until either end goes. `turn` counts the sound's takers: the newest has
/// it, so an X51v back from a lost network never waits for its own dead
/// connection.
///
/// # Errors
/// The connection couldn't be set up.
pub fn run<S: Source>(
    mut conn: TcpStream,
    rest: &[u8],
    hub: &dyn Hub,
    turn: &AtomicU32,
    (rate, channels, kbps): (u32, u16, u32),
    open: impl Fn() -> Result<S, String>,
) -> Result<(), String> {
    let e = |e: std::io::Error| e.to_string();
    conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n")
        .map_err(e)?;
    let _ = conn.set_nodelay(true);
    conn.set_read_timeout(Some(Duration::from_millis(500)))
        .map_err(e)?;
    // (a link that takes nothing for this long is dead: the X51v asks again)
    conn.set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(e)?;
    let up = conn.try_clone().map_err(e)?;
    let (on, sound, out) = (
        AtomicBool::new(true),
        AtomicBool::new(false),
        Out::default(),
    );
    let busy = AtomicUsize::new(0);
    hub.here(true);
    // the turn it had the sound with, if it had it to the end
    let mut had = None;
    std::thread::scope(|all| {
        all.spawn(|| {
            asks(all, up, rest, hub, (&on, &sound, &busy), &out);
            on.store(false, Ordering::SeqCst);
        });
        let mut playing: Option<(S, AacStream, u32)> = None;
        let (mut said, mut when) = (None, Instant::now());
        let (mut pcm, mut frames) = (Vec::new(), Vec::new());
        let mut at = 0;
        let mut down = || -> Result<(), String> {
            while on.load(Ordering::SeqCst) {
                let want = hub.kbps().unwrap_or(kbps);
                if !sound.load(Ordering::SeqCst) {
                    playing = None;
                } else if playing.is_none() || at != want {
                    // (another quality chosen: the sound goes on in it)
                    playing = None;
                    at = want;
                    match open().and_then(|s| Ok((s, AacStream::new(rate, channels, at)?))) {
                        Ok((s, a)) => {
                            let mine = turn.fetch_add(1, Ordering::SeqCst) + 1;
                            playing = Some((s, a, mine));
                        }
                        Err(why) => {
                            sound.store(false, Ordering::SeqCst);
                            out.put(Kind::No, 0, why.into_bytes());
                        }
                    }
                }
                let between = if let Some((src, enc, mine)) = &mut playing {
                    if turn.load(Ordering::SeqCst) != *mine {
                        return Ok(());
                    }
                    pcm.clear();
                    src.read(&mut pcm, 20)?;
                    frames.clear();
                    enc.push(&pcm, &mut frames)?;
                    for f in &frames {
                        let n = f.chunks(PIECE).count();
                        for (i, p) in f.chunks(PIECE).enumerate() {
                            let mut b = head(Kind::Sound, 0, i + 1 == n, p.len()).to_vec();
                            b.extend_from_slice(p);
                            conn.write_all(&b).map_err(e)?;
                        }
                    }
                    BETWEEN
                } else {
                    out.wait(30);
                    usize::MAX
                };
                let (line, n) = hub.state();
                if said != Some(n) || when.elapsed() > AGAIN {
                    (said, when) = (Some(n), Instant::now());
                    out.put(Kind::State, 0, line.into_bytes());
                }
                while let Some((kind, b)) = hub.more() {
                    out.put(kind, 0, b);
                }
                for _ in 0..between {
                    let Some(p) = out.piece() else { break };
                    conn.write_all(&p).map_err(e)?;
                }
            }
            Ok(())
        };
        let _ = down();
        had = playing.map(|(_, _, mine)| mine);
        on.store(false, Ordering::SeqCst);
        // (the reader's wait ends at once)
        let _ = conn.shutdown(std::net::Shutdown::Both);
    });
    hub.here(false);
    if let Some(mine) = had {
        std::thread::sleep(AWAY);
        if turn.load(Ordering::SeqCst) == mine {
            let _ = hub.answer(&Do::Pause);
        }
    }
    Ok(())
}

/// The asks read from `up` and done, until it ends.
fn asks<'s, 'e>(
    all: &'s std::thread::Scope<'s, 'e>,
    mut up: TcpStream,
    rest: &[u8],
    hub: &'e dyn Hub,
    (on, sound, busy): (&'e AtomicBool, &'e AtomicBool, &'e AtomicUsize),
    out: &'e Out,
) {
    let (mut got, mut b) = (rest.to_vec(), [0u8; 512]);
    while on.load(Ordering::SeqCst) {
        while let Some(i) = got.iter().position(|&c| c == b'\n') {
            let line: Vec<u8> = got.drain(..=i).take(i).collect();
            let Ok(line) = String::from_utf8(line) else {
                return;
            };
            let Some((n, ask)) = Do::read(&line) else {
                // (a newer X51v's ask: refused by its number, the rest go on)
                let n = line.split(' ').next().and_then(|n| n.parse().ok());
                out.put(
                    Kind::No,
                    n.unwrap_or(0),
                    b"not known to this LegacySync".to_vec(),
                );
                continue;
            };
            let reply = move |r: Option<(Kind, Vec<u8>)>| {
                if let Some((kind, b)) = r {
                    out.put(kind, n, b);
                }
            };
            match ask {
                Do::Sound(v) => sound.store(v, Ordering::SeqCst),
                Do::Page(_) | Do::Cover(_) | Do::Play { .. } => {
                    if busy.fetch_add(1, Ordering::SeqCst) >= ASKS {
                        busy.fetch_sub(1, Ordering::SeqCst);
                        reply(Some((Kind::No, b"too much asked at once".to_vec())));
                        continue;
                    }
                    all.spawn(move || {
                        if let Some((_, ask)) = Do::read(&line) {
                            reply(hub.answer(&ask));
                        }
                        busy.fetch_sub(1, Ordering::SeqCst);
                    });
                }
                _ => reply(hub.answer(&ask)),
            }
        }
        if got.len() > LINE {
            return;
        }
        match up.read(&mut b) {
            Ok(0) => return,
            Ok(n) => got.extend_from_slice(&b[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return,
        }
    }
}
