//! The X51v's screen on LegacySync's X51v page (R827;
//! `rp_hublink::screen`): the stream it opens taken in, played
//! (`capture::live`), and given to the page as it changes.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use rp_hublink::screen::{ALIVE, Place};

use crate::capture::{self, live::Show};
use crate::sync::live::Shared;

/// The page is given no more pictures than this: 25 a second, as smooth as
/// an eye asks of a window's corner.
const EACH: Duration = Duration::from_millis(40);
/// [`ALIVE`] this often.
const STILL_HERE: Duration = Duration::from_secs(5);
/// The X51v answers in its loop: longer and it is gone.
const ANSWER: Duration = Duration::from_secs(20);
/// Streams of the same X51v that couldn't be played before it isn't tried
/// again for a good while.
const TRIES: u32 = 3;
const LATER: Duration = Duration::from_secs(600);

/// The page's side of it.
#[derive(Debug, Default)]
pub struct Screen {
    next: Mutex<Option<String>>,
}

/// The stream held, and what of it is here.
struct Held {
    place: Place,
    show: Show,
}

impl Screen {
    /// The next picture's address, if the screen changed.
    pub fn take(&self) -> Option<String> {
        self.next
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Every stream that comes, one after another, for good; `changed` given
    /// each picture (RGB) once it is there to [`Self::take`].
    pub fn run(&self, live: &Shared, changed: &dyn Fn(&[u8])) {
        let pics = capture::new_pics();
        let mut held: Option<Held> = None;
        let (mut bad, mut since) = (0, Instant::now());
        loop {
            let Some((conn, rest)) = live.screen() else {
                std::thread::sleep(EACH);
                continue;
            };
            if bad >= TRIES && since.elapsed() < LATER {
                continue;
            }
            // (a renderer that fails takes the stream with it, not LegacySync)
            let r = catch_unwind(AssertUnwindSafe(|| {
                self.serve(conn, rest, &mut held, pics, changed)
            }));
            let why = match r {
                Ok(Ok(())) => {
                    bad = 0;
                    continue;
                }
                Ok(Err(why)) => why,
                Err(_) => "the X51v's screen couldn't be drawn".into(),
            };
            eprintln!("legacysync: {why}");
            held = None;
            (bad, since) = (bad + 1, Instant::now());
        }
    }

    /// One connection, to its end.
    fn serve(
        &self,
        mut conn: TcpStream,
        mut rest: Vec<u8>,
        held: &mut Option<Held>,
        pics: &'static rp_draw::pics::Pics<'static>,
        changed: &dyn Fn(&[u8]),
    ) -> Result<(), String> {
        let here = held.as_ref().map_or(Place::default(), |h| h.place);
        let _ = conn.set_nodelay(true);
        let set = conn
            .set_read_timeout(Some(EACH))
            .and_then(|()| conn.set_write_timeout(Some(ANSWER)))
            .and_then(|()| conn.write_all(&here.bytes()));
        if set.is_err() {
            return Ok(());
        }
        let (from, mut told) = (Instant::now(), Instant::now());
        let mut given = from.checked_sub(EACH).unwrap_or(from);
        let mut on = false;
        let mut b = vec![0; 64 * 1024];
        loop {
            match conn.read(&mut b) {
                Ok(0) => return Ok(()),
                Ok(n) => rest.extend_from_slice(&b[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if !on && from.elapsed() > ANSWER {
                        return Ok(());
                    }
                }
                // (the X51v gone: it opens another)
                Err(_) => return Ok(()),
            }
            if !on && let Some((head, more)) = rest.split_first_chunk() {
                let to = Place::read(head);
                if to != here || held.is_none() {
                    if to.at != 0 {
                        return Err("the X51v's screen goes on from elsewhere".into());
                    }
                    let show = Show::new(pics);
                    *held = Some(Held { place: to, show });
                }
                rest = more.to_vec();
                on = true;
            }
            if on && let Some(h) = held.as_mut() {
                if rest.is_empty() {
                    h.show.idle();
                } else {
                    h.show.feed(&rest)?;
                    h.place.at += rest.len() as u64;
                    rest.clear();
                }
                if given.elapsed() >= EACH
                    && let Some(rgb) = h.show.take()
                {
                    given = Instant::now();
                    *self.next.lock().unwrap_or_else(PoisonError::into_inner) = Some(address(&rgb));
                    changed(&rgb);
                }
            }
            if told.elapsed() >= STILL_HERE {
                told = Instant::now();
                if conn.write_all(&[ALIVE]).is_err() {
                    return Ok(());
                }
            }
        }
    }
}

/// The screen `rgb` as an address the page draws from.
fn address(rgb: &[u8]) -> String {
    let j = capture::jpeg::encode(rgb, rp_today::W, rp_today::H, 88);
    let mut s = String::from("data:image/jpeg;base64,");
    crate::spotify::auth::base64(&j, &mut s);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_capture::{Recorder, Sink, Space, event};
    use rp_draw::{Cmd, Frame, Rect};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct File(Vec<u8>);
    impl Sink for File {
        fn put(&mut self, b: &[u8]) {
            self.0.extend_from_slice(b);
        }
    }

    /// The X51v's end: what LegacySync says it holds, then `to` and `bytes`,
    /// then gone.
    fn x51v(at: u16, to: Place, bytes: Vec<u8>) -> std::thread::JoinHandle<Place> {
        std::thread::spawn(move || {
            let mut c = TcpStream::connect(("127.0.0.1", at)).unwrap();
            let mut b = [0; Place::BYTES];
            c.read_exact(&mut b).unwrap();
            c.write_all(&to.bytes()).unwrap();
            for part in bytes.chunks(1000) {
                c.write_all(part).unwrap();
            }
            // (a page's picture is at most 25 a second)
            std::thread::sleep(EACH * 3);
            Place::read(&b)
        })
    }

    /// A stream cut in the middle of a record and gone on with from the byte
    /// that is said to be here; then one begun again, taken from its start.
    #[test]
    fn a_cut_stream_goes_on_and_a_new_one_begins() {
        let mut file = File(Vec::new());
        let mut space = Space::new();
        let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
        let planes = vec![90u8; rp_today::WALLPAPER_BYTES];
        let parts = planes.chunks(rp_capture::PIC_PART).count();
        for (k, p) in planes.chunks(rp_capture::PIC_PART).enumerate() {
            let last = if k + 1 == parts { event::WALL_LAST } else { 0 };
            let mut head = vec![event::WALL_SQUEEZED | last];
            head.extend(((k * rp_capture::PIC_PART) as u32).to_le_bytes());
            head.extend((p.len() as u16).to_le_bytes());
            rec.event_squeezed(0, event::WALL_PART, &head, p, &mut file);
        }
        rec.at_once();
        let mut f = Frame::new();
        f.damage(Rect::new(0, 0, 480, 640));
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 480, 640),
            color: 0xFF20_4060,
        });
        let words = |_, _: &mut dyn FnMut(&[u32])| true;
        rec.frame(1, &f, 0..0, &words, &mut file);
        let all = file.0;
        let cut = all.len() - 5;

        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let screen = Screen::default();
        let seen = AtomicUsize::new(0);
        let changed = |rgb: &[u8]| {
            assert_eq!(rgb.len(), 480 * 640 * 3);
            seen.fetch_add(1, Ordering::SeqCst);
        };
        let (pics, mut held) = (capture::new_pics(), None);
        let mut one = |to: Place, bytes: Vec<u8>| {
            let x = x51v(port, to, bytes);
            let (conn, _) = l.accept().unwrap();
            screen
                .serve(conn, Vec::new(), &mut held, pics, &changed)
                .unwrap();
            (x.join().unwrap(), held.as_ref().map(|h| h.place))
        };
        let new = Place { id: 7, at: 0 };
        let (had, here) = one(new, all[..cut].to_vec());
        assert_eq!(had, Place::default(), "nothing yet");
        let there = Place {
            id: 7,
            at: cut as u64,
        };
        assert_eq!(here, Some(there));
        assert_eq!(seen.load(Ordering::SeqCst), 0, "its frame isn't whole");
        let (had, here) = one(there, all[cut..].to_vec());
        assert_eq!(had, there);
        assert_eq!(here.unwrap().at, all.len() as u64);
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        let url = screen.take().unwrap();
        assert!(url.starts_with("data:image/jpeg;base64,/9j/"), "a JPEG");
        assert!(screen.take().is_none());
        // the X51v started again: another stream, from its first byte
        let (_, here) = one(Place { id: 9, at: 0 }, all.clone());
        assert_eq!((here.unwrap().id, seen.load(Ordering::SeqCst)), (9, 2));
        // one that says it goes on where nothing is held is refused
        let x = x51v(port, Place { id: 11, at: 500 }, Vec::new());
        let (conn, _) = l.accept().unwrap();
        assert!(
            screen
                .serve(conn, Vec::new(), &mut held, pics, &changed)
                .is_err()
        );
        x.join().unwrap();
    }

    /// The X51v is asked only once it said it can be (an older one never),
    /// once for each change of the page, and again on each new connection.
    #[test]
    fn the_x51v_is_asked_while_the_page_looks() {
        use rp_hublink::Kind;
        let live = Shared::default();
        let asked = || std::iter::from_fn(|| live.more()).collect::<Vec<_>>();
        live.look(true);
        assert!(asked().is_empty(), "it never said it can");
        live.able(1);
        assert!(asked().is_empty(), "able of its files, not of this");
        live.able(3);
        assert_eq!(asked(), [(Kind::Screen, vec![1])]);
        live.look(true);
        assert!(asked().is_empty());
        live.look(false);
        assert_eq!(asked(), [(Kind::Screen, vec![0])]);
        live.look(true);
        live.afresh();
        assert!(asked().is_empty(), "the connection is gone");
        live.able(rp_hublink::ABLE_SCREEN);
        assert_eq!(asked(), [(Kind::Screen, vec![1])], "still looked at");
    }

    /// RFC 4648's own examples.
    #[test]
    fn a_page_s_address_is_the_picture_s_own_bytes() {
        for (b, s) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foobar", "Zm9vYmFy"),
            (b"\xFB\xFF", "+/8="),
        ] {
            let mut o = String::new();
            crate::spotify::auth::base64(b, &mut o);
            assert_eq!(o, s);
        }
    }
}
