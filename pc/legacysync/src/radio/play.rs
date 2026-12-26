//! R1022: a station played on the PC for the X51v, its sound down
//! LegacySync's one link as Spotify's is (the owner, 2026-12-23 radio kit:
//! "Genres inside radio doesnt work", "popular just stopped working": a
//! station playing held the X51v's only connection, so the dial's pages
//! and sleeves had none).
//!
//! Rule 0. A phone radio app opens the station on the phone and its
//! directory on a second connection. The X51v has one, and a second would
//! cost its 64 MB a second station client and keep its Wi-Fi awake for
//! two. Ours reads the station here (Windows' own HTTP, its TLS), takes
//! the ICY titles out and decodes it with the X51v's own player
//! (`rp_player::music::Player`, the decoders it plays with), so the X51v
//! gets one stream of the link's AAC in bursts, Wi-Fi asleep between, and
//! its connection still answers every page while the station plays. Away
//! from LegacySync the X51v still plays a station itself.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use crate::spotify::http::{self, Piece};

/// The rate the X51v's player hands its sound on at (its speaker's), the
/// link's own (`stream::home::RATE`): a station and Spotify are one
/// stream at one rate to the X51v, which keeps a stream's first.
pub const RATE: u32 = rp_audio::resample::OUT;

/// Decoded pieces held for the link: about 3 s, the station's read held
/// back beyond that (a station is live: nothing is gained by reading
/// ahead of the X51v).
const HELD: usize = 32;

/// What plays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tuned {
    /// The directory's id (`radio:<id>` is its sleeve too).
    pub id: String,
    /// Its stream's address.
    pub url: String,
    /// Its name.
    pub name: String,
    /// The song its stream named last ("": none yet).
    pub title: String,
    /// Why it stopped ("": it plays, or connects).
    pub why: String,
    /// Whether its sound has come.
    pub sounding: bool,
}

/// The station the X51v asked for, shared by the hub's answers and the
/// sound.
#[derive(Default)]
pub struct Radio {
    now: Mutex<Option<(Tuned, Instant)>>,
    /// Moves each time another station, or none, is asked for: the link
    /// opens its sound again.
    turn: AtomicU32,
    /// Moves as what plays changes.
    changes: AtomicU32,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Radio {
    /// `t` played from now on (`None`: no station).
    pub fn tune(&self, t: Option<Tuned>) {
        *lock(&self.now) = t.map(|t| (t, Instant::now()));
        self.turn.fetch_add(1, Ordering::SeqCst);
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    /// Whether a station is asked for.
    #[must_use]
    pub fn on(&self) -> bool {
        lock(&self.now).is_some()
    }

    /// The count that moves with each station asked for.
    #[must_use]
    pub fn turn(&self) -> u32 {
        self.turn.load(Ordering::SeqCst)
    }

    /// The count that moves as what plays changes.
    #[must_use]
    pub fn changes(&self) -> u32 {
        self.changes.load(Ordering::SeqCst)
    }

    /// The station asked for.
    #[must_use]
    pub fn tuned(&self) -> Option<Tuned> {
        lock(&self.now).as_ref().map(|(t, _)| t.clone())
    }

    /// What plays changed, if it is still `id`.
    fn update(&self, id: &str, f: impl FnOnce(&mut Tuned)) {
        let mut now = lock(&self.now);
        if let Some((t, _)) = now.as_mut().filter(|(t, _)| t.id == id) {
            let was = t.clone();
            f(t);
            if *t != was {
                self.changes.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    /// The X51v's line for the station (`rp_hublink::State`): its song
    /// as the name, the station as its artist, its sleeve as the cover;
    /// `None` with no station.
    #[must_use]
    pub fn line(&self) -> Option<String> {
        let now = lock(&self.now);
        let (t, since) = now.as_ref()?;
        let uri = format!("radio:{}", t.id);
        let song = if !t.why.is_empty() {
            format!("Stopped: {}", t.why)
        } else if t.title.is_empty() {
            t.name.clone()
        } else {
            t.title.clone()
        };
        let clean =
            |s: &str| -> String { s.chars().filter(|c| !c.is_control()).take(60).collect() };
        let state = rp_hublink::State {
            there: true,
            playing: t.why.is_empty(),
            at: u32::try_from(since.elapsed().as_millis()).unwrap_or(u32::MAX),
            long: 0,
            shuffle: false,
            repeat: 0,
            uri: &uri,
            name: &clean(&song),
            by: &clean(&t.name),
            album: "",
            cover: &uri,
        };
        let mut b = [0u8; 1024];
        let n = state.line(&mut b)?;
        String::from_utf8(b[..n].to_vec()).ok()
    }

    /// The station's sound, read and decoded from now on (`None`: none
    /// asked for).
    #[must_use]
    pub fn sound(self: &Arc<Self>) -> Option<Stream> {
        let t = self.tuned()?;
        let (tx, rx) = sync_channel(HELD);
        let stop = Arc::new(AtomicBool::new(false));
        let (radio, halt) = (Arc::clone(self), Arc::clone(&stop));
        let id = t.id.clone();
        std::thread::spawn(move || {
            let why = read(
                &t,
                &tx,
                &halt,
                &|title: &str| {
                    radio.update(&t.id, |n| title.clone_into(&mut n.title));
                },
                &|| radio.update(&t.id, |n| n.sounding = true),
            );
            if let Err(why) = why
                && !halt.load(Ordering::SeqCst)
            {
                crate::spotify::service::log(&format!("radio: {}: {why}", t.name));
                radio.update(&t.id, |n| n.why = why);
            }
        });
        Some(Stream {
            pcm: rx,
            stop,
            id,
            ended: false,
        })
    }
}

/// A station's sound as the link reads it.
pub struct Stream {
    pcm: Receiver<Vec<i16>>,
    stop: Arc<AtomicBool>,
    /// The station's id.
    pub id: String,
    ended: bool,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

// (the link is built on Windows alone, as LegacySync is; the station's
// own reading below it builds and is checked everywhere)
#[cfg(windows)]
impl crate::stream::serve::Source for Stream {
    fn read(&mut self, out: &mut Vec<i16>, wait_ms: u32) -> Result<usize, String> {
        self.next(out, wait_ms)
    }
}

impl Stream {
    /// The next decoded piece put on `out`, waited for up to `wait_ms`:
    /// its frames, 0 when none came.
    ///
    /// # Errors
    /// None today: a station that stopped is silence.
    pub fn next(&mut self, out: &mut Vec<i16>, wait_ms: u32) -> Result<usize, String> {
        // (a station that stopped is silence, its reason in the state:
        // the link, with the X51v's pages on it, goes on)
        if self.ended {
            std::thread::sleep(std::time::Duration::from_millis(u64::from(wait_ms)));
            return Ok(0);
        }
        match self
            .pcm
            .recv_timeout(std::time::Duration::from_millis(u64::from(wait_ms)))
        {
            Ok(p) => {
                out.extend_from_slice(&p);
                Ok(p.len() / 2)
            }
            Err(RecvTimeoutError::Timeout) => Ok(0),
            Err(RecvTimeoutError::Disconnected) => {
                self.ended = true;
                Ok(0)
            }
        }
    }
}

/// `t`'s stream read, its titles taken out (`titled`), decoded and handed
/// on to `tx` until `stop` or the stream's end.
fn read(
    t: &Tuned,
    tx: &SyncSender<Vec<i16>>,
    stop: &AtomicBool,
    titled: &dyn Fn(&str),
    sounding: &dyn Fn(),
) -> Result<(), String> {
    let (host, port, secure, path) = super::parts(&t.url).ok_or("not a station's address")?;
    if super::private(host) {
        return Err("a station on a private network".into());
    }
    let mut room = Box::<rp_player::music::Player>::new_uninit();
    let p = rp_player::music::Player::make(&mut room);
    p.open(u64::MAX);
    let mut icy = rp_player::stream::Icy::new(0);
    let (mut held, mut why, mut heard) = (Vec::<u8>::new(), None, false);
    let mut pcm = vec![0i16; 4096];
    let r = http::stream_on(
        (host, port, secure),
        path,
        "Icy-MetaData: 1\r\n",
        &mut |piece| {
            if stop.load(Ordering::SeqCst) {
                return false;
            }
            match piece {
                Piece::Head(status, metaint) => {
                    if status != 200 {
                        why = Some(format!("the station answered {status}"));
                        return false;
                    }
                    icy = rp_player::stream::Icy::new(metaint);
                    true
                }
                Piece::Body(b) => {
                    let mut b = b.to_vec();
                    let n = icy.strip(&mut b);
                    held.extend_from_slice(&b[..n]);
                    if icy.title_changed() {
                        titled(&String::from_utf8_lossy(icy.title()));
                    }
                    loop {
                        let mut moved = false;
                        if let Some((_, room)) = p.wants() {
                            let k = room.len().min(held.len());
                            if k > 0 {
                                room[..k].copy_from_slice(&held[..k]);
                                p.got(k);
                                held.drain(..k);
                                moved = true;
                            }
                        }
                        let frames = p.take(&mut pcm);
                        if frames > 0 {
                            if !heard {
                                heard = true;
                                sounding();
                            }
                            // (the link's pace holds the station's read)
                            if tx.send(pcm[..2 * frames].to_vec()).is_err() {
                                return false;
                            }
                            moved = true;
                        }
                        if !moved {
                            break;
                        }
                    }
                    // (a stream the decoders can't make sense of: said, not
                    // read for ever)
                    if !heard && held.len() > 512 * 1024 {
                        why = Some("its sound isn't one the X51v plays".into());
                        return false;
                    }
                    true
                }
            }
        },
    );
    match why {
        Some(w) => Err(w),
        None if stop.load(Ordering::SeqCst) => Ok(()),
        None => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn station() -> Tuned {
        Tuned {
            id: "9617a958-0601-11e8-ae97-52543be04c81".into(),
            url: "http://ice.example.org:8000/groove".into(),
            name: "Groove Radio".into(),
            ..Tuned::default()
        }
    }

    /// The X51v's line: the song as the name once the stream names one,
    /// the station as its artist, its sleeve as the cover; a stop says why.
    #[test]
    fn the_line_names_the_station_its_song_and_its_sleeve() {
        let r = Radio::default();
        assert!(r.line().is_none());
        r.tune(Some(station()));
        let line = r.line().unwrap();
        let s = rp_hublink::State::read(&line).unwrap();
        assert_eq!(s.uri, "radio:9617a958-0601-11e8-ae97-52543be04c81");
        assert_eq!(
            (s.name, s.by, s.cover),
            ("Groove Radio", "Groove Radio", s.uri)
        );
        assert!(s.playing && s.long == 0);
        let moved = r.changes();
        r.update("9617a958-0601-11e8-ae97-52543be04c81", |t| {
            "Some Artist - A Song".clone_into(&mut t.title);
        });
        assert_ne!(r.changes(), moved, "a new title moves the count");
        let line = r.line().unwrap();
        let s = rp_hublink::State::read(&line).unwrap();
        assert_eq!(s.name, "Some Artist - A Song");
        // (another station's word changes nothing)
        let moved = r.changes();
        r.update("another", |t| t.title.clear());
        assert_eq!(r.changes(), moved);
        r.update("9617a958-0601-11e8-ae97-52543be04c81", |t| {
            "the station answered 404".clone_into(&mut t.why);
        });
        let line = r.line().unwrap();
        let s = rp_hublink::State::read(&line).unwrap();
        assert!(!s.playing);
        assert_eq!(s.name, "Stopped: the station answered 404");
        let turn = r.turn();
        r.tune(None);
        assert!(r.line().is_none() && r.turn() != turn);
    }

    /// A station's address on the home network is never read (the
    /// directory's addresses are anyone's).
    #[test]
    fn a_station_on_a_private_network_is_refused() {
        let t = Tuned {
            url: "http://192.168.1.1/admin".into(),
            ..station()
        };
        let (tx, _rx) = sync_channel(1);
        let stop = AtomicBool::new(false);
        let why = read(&t, &tx, &stop, &|_| {}, &|| {}).unwrap_err();
        assert!(why.contains("private"), "{why}");
    }
}
