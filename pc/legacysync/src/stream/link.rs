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
    /// A line for LegacySync's log.
    fn said(&self, line: &str) {
        crate::spotify::service::log(line);
    }
    /// An X51v's connection opened, or ended.
    fn here(&self, _on: bool) {}
    /// What is to be told unasked (the organizer's changes).
    fn more(&self) -> Option<(Kind, Vec<u8>)> {
        None
    }
    /// The X51v opened a connection for its screen (R827), `rest` what came
    /// with its request.
    fn screen(&self, _conn: TcpStream, _rest: &[u8]) {}
    /// The sound's kbit/s, if it is chosen here.
    fn kbps(&self) -> Option<u32> {
        None
    }
    /// A count that moves when the sound is to come from elsewhere (R1022:
    /// a station asked for, or Spotify again): the sound opened afresh.
    fn turn(&self) -> u32 {
        0
    }
    /// Waits out [`AWAY`], the X51v that had the sound gone (R1007: a
    /// test's hub says when it is over, no clock of its own to lose to).
    fn away(&self) {
        std::thread::sleep(AWAY);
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
    fn screen(&self, conn: TcpStream, rest: &[u8]) {
        self.live().screen_came(conn, rest);
    }
    fn turn(&self) -> u32 {
        Self::sound_turn(self)
    }
}

/// How long an X51v that had the sound may be gone before the player is told
/// to pause: a lost network comes back within it, a flat battery doesn't,
/// and the player would go on to nobody.
const AWAY: Duration = Duration::from_secs(60);

/// Asks worked on at once that go to the network.
const ASKS: usize = 4;
/// Pieces of other things sent between two reads of the sound: 2 KB each
/// 20 ms is 100 KB/s, a page in a blink, and never 12 ms of a slow link.
const BETWEEN: usize = 2;
/// R875, R916 (2026-12-19: Spotify on Wi-Fi with Bluetooth sound;
/// today-0181: the headset's link freed 44-50 buffers a second with the
/// stream coming, against 58 with Wi-Fi joined and quiet, and bitpool 17
/// needs 49): each AAC frame went the moment it was made, about 50 small
/// Wi-Fi frames a second, each with its own power-save poll and
/// acknowledgement, the X51v's Wi-Fi on the shared air all the while.
/// After the first second (sent as it comes, so a song starts no later),
/// the sound goes in bursts of this much: four full frames four times a
/// second, Wi-Fi asleep between and the headset with the air. The X51v's
/// cushion starts at a second (`LIVE_START_MS`), so a burst's wait is
/// well inside it.
const BURST: Duration = Duration::from_millis(250);
/// Sound sent as it comes at a stream's start, before the bursts.
const BURST_AFTER: Duration = Duration::from_secs(1);
/// R1033 (2026-12-24, a station over the dock): the most sound sent ahead
/// of the clock. A station's server bursts many seconds at its start and
/// the link sent them all at once; over the dock's cable (about 47 KB/s)
/// they queued in the sockets ahead of every answer, pause, page and
/// sleeve behind them until the sound stopped. Held to the X51v's cushion
/// and a burst, an answer waits behind at most that.
const LEAD: Duration = Duration::from_millis(1500);

/// The sound's pieces held for the next burst.
#[derive(Default)]
struct Burst {
    /// The bytes held, headers with them.
    held: Vec<u8>,
    /// Their sound's length (ms).
    held_ms: u64,
    /// The sound sent so far (ms).
    sent_ms: u64,
    /// When its first sound went.
    from: Option<Instant>,
}

impl Burst {
    /// An encoded frame of `ms` of sound added: the bytes to send now, if
    /// it is time (the first second at once, then a burst at a time).
    fn put(&mut self, frame: &[u8], ms: u64) -> Option<Vec<u8>> {
        let n = frame.chunks(PIECE).count();
        for (i, p) in frame.chunks(PIECE).enumerate() {
            self.held
                .extend_from_slice(&head(Kind::Sound, 0, i + 1 == n, p.len()));
            self.held.extend_from_slice(p);
        }
        self.held_ms += ms;
        let early = self.sent_ms < BURST_AFTER.as_millis() as u64;
        (early || self.held_ms >= BURST.as_millis() as u64).then(|| self.take())
    }

    /// Everything held, sent now.
    fn take(&mut self) -> Vec<u8> {
        self.from.get_or_insert_with(Instant::now);
        self.sent_ms += self.held_ms;
        self.held_ms = 0;
        core::mem::take(&mut self.held)
    }
}

impl Burst {
    /// Whether the sound sent is past [`LEAD`] ahead of the clock at `now`.
    fn ahead(&self, now: Instant) -> bool {
        self.from.is_some_and(|f| {
            self.sent_ms > now.duration_since(f).as_millis() as u64 + LEAD.as_millis() as u64
        })
    }
}

/// The state said again when nothing changed (the link shown alive, the
/// position kept true).
const AGAIN: Duration = Duration::from_secs(5);

/// A pause past this in Soloist's sound, or in a send, is a line in the
/// stream's log.
const NOTED: Duration = Duration::from_millis(250);

/// R873/R875: the sound's road on this side, as the X51v's log has its
/// own: Soloist's capture pausing (Spotify itself late) or the sends
/// held (the X51v's window closed, the air or the network stalled). Its
/// times are from the sound's start, as the X51v's "ran dry ... ms in".
struct Health {
    start: Instant,
    rate: u32,
    frames: u64,
    last: Option<Instant>,
    gaps: (u32, Duration),
    held: (u32, Duration),
    lines: Vec<String>,
}

impl Health {
    fn new(rate: u32) -> Self {
        Self {
            start: Instant::now(),
            rate,
            frames: 0,
            last: None,
            gaps: (0, Duration::ZERO),
            held: (0, Duration::ZERO),
            lines: Vec::new(),
        }
    }

    fn at(&self) -> u128 {
        self.start.elapsed().as_millis()
    }

    fn note(&mut self, line: String) {
        if self.lines.len() < 200 {
            self.lines.push(line);
        }
    }

    /// `n` frames captured now.
    fn got(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        let now = Instant::now();
        if let Some(gap) = self.last.map(|t| now - t)
            && gap > NOTED
        {
            self.gaps = (self.gaps.0 + 1, self.gaps.1.max(gap));
            let at = self.at();
            self.note(format!(
                "{at} ms in: Soloist's sound paused {} ms",
                gap.as_millis()
            ));
        }
        self.last = Some(now);
        self.frames += n as u64;
    }

    /// A send took `took`.
    fn sent(&mut self, took: Duration) {
        if took > NOTED {
            self.held = (self.held.0 + 1, self.held.1.max(took));
            let at = self.at();
            self.note(format!("{at} ms in: a send waited {} ms", took.as_millis()));
        }
    }

    /// The log's lines for this sound, appended to LegacySync's stream
    /// log (kept under a megabyte).
    fn end(&self) {
        let secs = self.start.elapsed().as_secs_f64();
        let had = self.frames as f64 / f64::from(self.rate.max(1));
        let mut t = format!(
            "sound to the X51v, {secs:.1} s: Soloist gave {had:.1} s of it, paused {} times (longest {} ms); sends held {} times (longest {} ms)\n",
            self.gaps.0,
            self.gaps.1.as_millis(),
            self.held.0,
            self.held.1.as_millis()
        );
        for l in &self.lines {
            t.push_str("  ");
            t.push_str(l);
            t.push('\n');
        }
        let Some(dir) = super::files() else {
            return;
        };
        let p = dir.join("LegacySync").join("stream-log.txt");
        if std::fs::metadata(&p).is_ok_and(|m| m.len() > 1 << 20) {
            let _ = std::fs::remove_file(&p);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&p)
        {
            let _ = f.write_all(t.as_bytes());
        }
    }
}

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

/// The PC's name as a header may carry it: plain letters, at most what the
/// X51v keeps.
fn pc_name(name: &str) -> String {
    let plain = |c: &char| c.is_ascii_graphic();
    name.chars().filter(plain).take(24).collect()
}

#[test]
fn a_pc_s_name_is_one_plain_header() {
    assert_eq!(pc_name("DESKTOP-PC"), "DESKTOP-PC");
    assert_eq!(pc_name("A\r\nX: \u{e9}b"), "AX:b");
    assert_eq!(pc_name(&"n".repeat(60)).len(), 24);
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
    // (its name for LegacySync's app on the X51v, R940; an OS that doesn't
    // know the line passes over it)
    let name = pc_name(&std::env::var("COMPUTERNAME").unwrap_or_default());
    conn.write_all(
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-store\r\nX-PC: {name}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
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
        let mut kept: Option<super::tee::Tee> = None;
        let mut health: Option<Health> = None;
        let (mut said, mut when) = (None, Instant::now());
        let (mut pcm, mut frames) = (Vec::new(), Vec::new());
        let mut burst = Burst::default();
        let (mut at, mut from) = (0, hub.turn());
        let mut down = || -> Result<(), String> {
            while on.load(Ordering::SeqCst) {
                let want = hub.kbps().unwrap_or(kbps);
                let turn_now = hub.turn();
                if !sound.load(Ordering::SeqCst) {
                    // (the sound held for a burst goes before it stops)
                    if playing.is_some() && !burst.held.is_empty() {
                        conn.write_all(&burst.take()).map_err(e)?;
                    }
                    burst = Burst::default();
                    playing = None;
                    if let Some(h) = health.take() {
                        h.end();
                    }
                } else if playing.is_none() || at != want || from != turn_now {
                    // (another quality chosen: the sound goes on in it;
                    // R1022: another source, the station's or Spotify's)
                    if playing.is_some() && !burst.held.is_empty() {
                        conn.write_all(&burst.take()).map_err(e)?;
                    }
                    burst = Burst::default();
                    playing = None;
                    if let Some(h) = health.replace(Health::new(rate)) {
                        h.end();
                    }
                    (at, from) = (want, turn_now);
                    match open().and_then(|s| Ok((s, AacStream::new(rate, channels, at)?))) {
                        Ok((s, a)) => {
                            // R898: what the X51v hears, kept for its videos
                            kept = super::tee::Tee::new();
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
                    let got = src.read(&mut pcm, 20)?;
                    frames.clear();
                    enc.push(&pcm, &mut frames)?;
                    if let Some(k) = kept.as_mut() {
                        k.put(&frames);
                    }
                    let went = Instant::now();
                    // (an AAC frame is 1,024 samples)
                    let frame_ms = 1024 * 1000 / u64::from(rate.max(1));
                    for f in &frames {
                        if let Some(b) = burst.put(f, frame_ms) {
                            conn.write_all(&b).map_err(e)?;
                        }
                    }
                    // (R1033: ahead of the clock, the answers go while the
                    // sound waits; the station's read held meanwhile)
                    while burst.ahead(Instant::now()) && on.load(Ordering::SeqCst) {
                        while let Some(p) = out.piece() {
                            conn.write_all(&p).map_err(e)?;
                        }
                        out.wait(20);
                    }
                    if let Some(h) = health.as_mut() {
                        h.got(got);
                        h.sent(went.elapsed());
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
        if let Some(h) = health.take() {
            h.end();
        }
        had = playing.map(|(_, _, mine)| mine);
        on.store(false, Ordering::SeqCst);
        // (the reader's wait ends at once)
        let _ = conn.shutdown(std::net::Shutdown::Both);
    });
    hub.here(false);
    if let Some(mine) = had {
        hub.away();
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

#[cfg(test)]
mod burst_tests {
    use super::{BURST, BURST_AFTER, Burst};

    /// R875: the first second goes as it comes; then the sound goes a
    /// burst at a time, every byte of it, in order.
    #[test]
    fn a_station_bursting_its_start_is_held_to_the_lead() {
        use std::time::{Duration, Instant};
        // R1033: a station's server sends 10 s at once; the link sends
        // no more than LEAD ahead of the clock
        let mut b = Burst::default();
        let now = Instant::now();
        assert!(!b.ahead(now), "nothing sent");
        for _ in 0..50 {
            let _ = b.put(&[0; 300], 21);
        }
        let _ = b.take();
        assert!(!b.ahead(now), "about a second sent");
        for _ in 0..100 {
            let _ = b.put(&[0; 300], 21);
        }
        let _ = b.take();
        assert!(b.ahead(now), "three seconds sent at once");
        assert!(
            !b.ahead(now + Duration::from_secs(2)),
            "the clock caught up"
        );
    }

    #[test]
    fn the_sound_goes_in_bursts_after_its_first_second() {
        let mut b = Burst::default();
        let ms = 1024 * 1000 / 48_000; // 21 ms a frame
        let mut sends = Vec::new();
        let mut all = Vec::new();
        for k in 0..200u32 {
            let frame = vec![k as u8; 300];
            all.push(frame.clone());
            if let Some(x) = b.put(&frame, ms) {
                sends.push((k, x));
            }
        }
        let early = (BURST_AFTER.as_millis() as u64).div_ceil(ms) as usize;
        assert_eq!(
            sends.len(),
            early + (200 - early) / 12,
            "bursts of 12 frames after the start"
        );
        assert!(
            sends[..early]
                .iter()
                .enumerate()
                .all(|(i, (k, _))| *k as usize == i)
        );
        let per = (BURST.as_millis() as u64).div_ceil(ms) as usize;
        assert_eq!(per, 12);
        let gaps: Vec<u32> = sends[early..].windows(2).map(|w| w[1].0 - w[0].0).collect();
        assert!(gaps.iter().all(|g| *g == 12), "{gaps:?}");
        // every byte, in order, each frame's header before it
        let mut sent: Vec<u8> = sends.into_iter().flat_map(|(_, x)| x).collect();
        sent.extend(b.take());
        let mut want = Vec::new();
        for f in &all {
            want.extend_from_slice(&rp_hublink::head(rp_hublink::Kind::Sound, 0, true, f.len()));
            want.extend_from_slice(f);
        }
        assert_eq!(sent, want);
    }
}
