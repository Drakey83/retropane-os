use super::*;
use rp_hublink::{Do, Kind, Parts};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::mpsc::{Receiver, Sender, channel};

/// A 440 Hz stereo tone, 48 kHz, as a capture would hand it.
pub(crate) struct Tone(pub(crate) u64);

impl Source for Tone {
    fn read(&mut self, out: &mut Vec<i16>, wait_ms: u32) -> Result<usize, String> {
        let n = 48 * u64::from(wait_ms.min(20));
        for i in 0..n {
            let t = (self.0 + i) as f64 / 48_000.0;
            let v = (8_000.0 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()) as i16;
            out.extend([v, v]);
        }
        self.0 += n;
        Ok(n as usize)
    }
}

pub(crate) const KEY: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn the_x51v_s_address_is_a_name_and_the_key_and_nothing_else() {
    let k = "00112233445566778899aabbccddeeff";
    assert_eq!(
        for_x51v(" https://pc.tail1234.ts.net/ ", k).unwrap(),
        format!("https://pc.tail1234.ts.net/link?k={k}")
    );
    assert_eq!(
        for_x51v("http://192.168.1.20:8443", k).unwrap(),
        format!("http://192.168.1.20:8443/link?k={k}")
    );
    for bad in [
        "",
        "https://",
        "pc.ts.net",
        "ftp://pc",
        "https://pc/other",
        "https://me@pc",
        "https://pc\n2",
        "https://pc ts.net",
    ] {
        assert!(for_x51v(bad, k).is_err(), "{bad:?}");
    }
    assert!(for_x51v(&format!("https://{}", "a".repeat(101)), k).is_err());
}

#[test]
fn only_a_get_of_the_path_with_the_key_is_allowed() {
    let ok = format!("GET /spotify?k={KEY} HTTP/1.0\r\nHost: pc\r\n\r\n");
    assert_eq!(allowed(ok.as_bytes(), KEY), Ok(true));
    let head = format!("HEAD /spotify?x=1&k={KEY} HTTP/1.1\r\n\r\n");
    assert_eq!(allowed(head.as_bytes(), KEY), Ok(false));
    assert_eq!(
        allowed(b"GET /spotify?k=0123 HTTP/1.0\r\n\r\n", KEY),
        Err("403 Forbidden")
    );
    assert_eq!(
        allowed(b"GET /spotify HTTP/1.0\r\n\r\n", KEY),
        Err("403 Forbidden")
    );
    assert_eq!(
        allowed(
            format!("GET /other?k={KEY} HTTP/1.0\r\n\r\n").as_bytes(),
            KEY
        ),
        Err("404 Not Found")
    );
    assert_eq!(
        allowed(
            format!("POST /spotify?k={KEY} HTTP/1.0\r\n\r\n").as_bytes(),
            KEY
        ),
        Err("405 Method Not Allowed")
    );
    // no key set on the PC: nothing is served
    assert_eq!(
        allowed(b"GET /spotify?k= HTTP/1.0\r\n\r\n", ""),
        Err("403 Forbidden")
    );
}

#[test]
fn a_new_key_is_32_hex_digits_and_differs_each_time() {
    let (a, b) = (new_key().unwrap(), new_key().unwrap());
    assert_eq!(a.len(), 32);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
}

/// A hub that says what it was asked.
struct Echo(AtomicU32, AtomicU32);

impl Hub for Echo {
    // (a test writes nothing in the log of the LegacySync on this PC)
    fn said(&self, _: &str) {}
    fn answer(&self, ask: &Do<'_>) -> Option<(Kind, Vec<u8>)> {
        match ask {
            Do::Page(q) => Some((Kind::Page, q.repeat(400).into_bytes())),
            Do::Cover(_) => Some((Kind::No, b"no cover".to_vec())),
            _ => {
                self.0.fetch_add(1, Ordering::SeqCst);
                self.1.fetch_add(1, Ordering::SeqCst);
                None
            }
        }
    }
    fn state(&self) -> (String, u32) {
        (
            format!("state {}", self.1.load(Ordering::SeqCst)),
            self.1.load(Ordering::SeqCst),
        )
    }
}

static NONE: Echo = Echo(AtomicU32::new(0), AtomicU32::new(0));
static TURN: AtomicU32 = AtomicU32::new(0);

pub(crate) type Message = (Kind, u8, Vec<u8>);

/// The far end, as the X51v reads it.
pub(crate) struct Far(pub(crate) TcpStream, Parts, Vec<u8>, Vec<Message>);

impl Far {
    pub(crate) fn open(port: u16, first: &str) -> Self {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        // (an ask sent with the request, before its answer)
        c.write_all(format!("GET /link?k={KEY} HTTP/1.1\r\nHost: pc\r\n\r\n{first}").as_bytes())
            .unwrap();
        let (mut head, mut b) = (Vec::new(), [0u8; 1]);
        while !head.ends_with(b"\r\n\r\n") {
            assert_eq!(c.read(&mut b).unwrap(), 1);
            head.push(b[0]);
        }
        assert!(head.starts_with(b"HTTP/1.1 200 OK"));
        Self(c, Parts::new(), Vec::new(), Vec::new())
    }

    /// The next whole message of `kind`.
    fn next(&mut self, kind: Kind) -> Option<Message> {
        loop {
            match self.any()? {
                m if m.0 == kind => return Some(m),
                _ => {}
            }
        }
    }

    /// The next whole message (none: the read timed out, or it ended).
    pub(crate) fn any(&mut self) -> Option<Message> {
        loop {
            while !self.2.is_empty() {
                let (n, p) = self.1.next(&self.2).unwrap();
                let mut whole = None;
                if let Some(p) = p {
                    let i = self.3.iter().position(|m| (m.0, m.1) == (p.kind, p.ask));
                    let i = i.unwrap_or_else(|| {
                        self.3.push((p.kind, p.ask, vec![]));
                        self.3.len() - 1
                    });
                    self.3[i].2.extend(p.data);
                    whole = p.end.then(|| self.3.remove(i));
                }
                self.2.drain(..n);
                if whole.is_some() {
                    return whole;
                }
            }
            let mut b = [0u8; 700];
            match self.0.read(&mut b) {
                Ok(0) | Err(_) => return None,
                Ok(n) => self.2.extend_from_slice(&b[..n]),
            }
        }
    }
}

/// Everything over the one connection: a page while the sound plays, a
/// refusal by its number, a command that moves the state, an ask not known.
#[test]
fn the_one_connection_carries_it_all() {
    let (l, port) = listener();
    static HUB: Echo = Echo(AtomicU32::new(0), AtomicU32::new(0));
    std::thread::spawn(move || serve(&l, KEY, (48_000, 2, 160), &HUB, || Ok(Tone(0))));
    let mut f = Far::open(port, "1 sound 1\n");
    let s = f.next(Kind::State).unwrap();
    assert_eq!(s.2, b"state 0");
    // the sound is whole ADTS frames
    let a = f.next(Kind::Sound).unwrap();
    assert_eq!(rp_aac::adts(&a.2).unwrap().2, a.2.len());
    f.0.write_all(b"7 page l=songs&from=50\n8 cover https://x/y\n9 dance\n10 pause\n")
        .unwrap();
    let mut said = [f.next(Kind::No).unwrap(), f.next(Kind::No).unwrap()];
    said.sort_by_key(|m| m.1);
    assert_eq!((said[0].1, &said[0].2[..]), (8, &b"no cover"[..]));
    assert_eq!(said[1].1, 9);
    f.0.write_all(b"11 page l=albums\n").unwrap();
    let p = f.next(Kind::Page).unwrap();
    assert_eq!(p.2.len(), if p.1 == 7 { 15 * 400 } else { 8 * 400 });
    // off again: pages in silence
    f.0.write_all(b"12 sound 0\n13 next\n").unwrap();
    while f.next(Kind::State).unwrap().2 != b"state 2" {}
    assert_eq!(HUB.0.load(Ordering::SeqCst), 2);
}

/// The X51v back from a lost network: its new connection takes the sound,
/// the old one ends.
#[test]
fn the_newest_connection_has_the_sound() {
    let (l, port) = listener();
    std::thread::spawn(move || serve(&l, KEY, (48_000, 2, 128), &NONE, || Ok(Tone(0))));
    let mut old = Far::open(port, "1 sound 1\n");
    assert!(old.next(Kind::Sound).is_some());
    let mut new = Far::open(port, "1 sound 1\n");
    assert!(new.next(Kind::Sound).is_some());
    while old.next(Kind::Sound).is_some() {}
    assert!(new.next(Kind::Sound).is_some());
}

/// A hub a test holds by the hand: a page, and the wait for an X51v that
/// went, each say they began and end when they are let go.
struct Held {
    began: Mutex<Sender<()>>,
    go: Mutex<Receiver<()>>,
    paused: AtomicU32,
}

impl Held {
    fn new() -> (Self, Receiver<()>, Sender<()>) {
        let ((began, begun), (let_go, go)) = (channel(), channel());
        let hub = Self {
            began: Mutex::new(began),
            go: Mutex::new(go),
            paused: AtomicU32::new(0),
        };
        (hub, begun, let_go)
    }

    fn hold(&self) {
        self.began.lock().unwrap().send(()).unwrap();
        // (a failed test drops its end or never lets go: ends, not hangs)
        let go = self.go.lock().unwrap();
        let _ = go.recv_timeout(Duration::from_secs(20));
    }
}

impl Hub for Held {
    fn answer(&self, ask: &Do<'_>) -> Option<(Kind, Vec<u8>)> {
        match ask {
            Do::Page(_) => {
                self.hold();
                Some((Kind::Page, vec![7; 5000]))
            }
            Do::Pause => {
                self.paused.fetch_add(1, Ordering::SeqCst);
                None
            }
            _ => None,
        }
    }
    fn state(&self) -> (String, u32) {
        (String::new(), 0)
    }
    fn away(&self) {
        self.hold();
    }
}

/// The sound goes on while a page is made (R1007: counted while the page
/// is held, past all that can have been sent before it was asked for; the
/// sound before a page that came at once was none when the server, a lead
/// ahead of the clock, was between two bursts, as a busy PC had it).
#[test]
fn the_sound_goes_on_while_a_page_is_made() {
    let (l, port) = listener();
    let (hub, begun, go) = Held::new();
    let hub: &'static Held = Box::leak(Box::new(hub));
    std::thread::spawn(move || serve(&l, KEY, (48_000, 2, 128), hub, || Ok(Tone(0))));
    let from = std::time::Instant::now();
    let mut f = Far::open(port, "1 sound 1\n2 page l=songs\n");
    begun.recv().unwrap();
    // (1.5 s of lead and a burst at most are ahead of the clock)
    let before = from.elapsed() + Duration::from_millis(2_000);
    let mut heard = Duration::ZERO;
    while heard <= before {
        let m = f.any().expect("the sound stopped for the page");
        assert_ne!(m.0, Kind::Page, "the page is held");
        if m.0 == Kind::Sound {
            heard += Duration::from_micros(1024 * 1_000_000 / 48_000);
        }
    }
    go.send(()).unwrap();
    assert_eq!(f.next(Kind::Page).unwrap().2.len(), 5000);
    assert!(f.next(Kind::Sound).is_some());
}

/// Gone for good while it had the sound: the player is paused; back in
/// time, or gone with the sound off, it isn't. (R1007: each connection
/// served to its end, and the wait ended by the test: 300 ms by the clock
/// was sooner than a busy PC had the X51v back.)
#[test]
fn the_player_pauses_when_the_x51v_stays_gone() {
    let (l, port) = listener();
    let (hub, begun, go) = Held::new();
    let turn = AtomicU32::new(0);
    std::thread::scope(|all| {
        let served = || {
            let conn = l.accept().unwrap().0;
            let (hub, turn) = (&hub, &turn);
            all.spawn(move || serve_one(conn, KEY, hub, turn, (48_000, 2, 128), || Ok(Tone(0))))
        };
        let connect = |first: &'static str| all.spawn(move || Far::open(port, first));
        let paused = || hub.paused.load(Ordering::SeqCst);

        let far = connect("");
        let end = served();
        drop(far.join().unwrap());
        end.join().unwrap().unwrap();
        assert!(begun.try_recv().is_err(), "waited for with the sound off");

        let far = connect("1 sound 1\n");
        let first = served();
        let mut a = far.join().unwrap();
        assert!(a.next(Kind::Sound).is_some());
        drop(a);
        begun.recv().unwrap();
        let far = connect("1 sound 1\n");
        let second = served();
        let mut b = far.join().unwrap();
        assert!(b.next(Kind::Sound).is_some());
        go.send(()).unwrap();
        first.join().unwrap().unwrap();
        assert_eq!(paused(), 0, "it came back");

        drop(b);
        begun.recv().unwrap();
        assert_eq!(paused(), 0, "paused before the wait was over");
        go.send(()).unwrap();
        second.join().unwrap().unwrap();
        assert_eq!(paused(), 1);
    });
}

#[test]
fn the_link_needs_the_key() {
    let (l, port) = listener();
    std::thread::spawn(move || serve(&l, KEY, (48_000, 2, 128), &NONE, || Ok(Tone(0))));
    for path in [
        "/link?k=wrong",
        "/link",
        "/library?k=0123456789abcdef0123456789abcdef",
    ] {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(format!("GET {path} HTTP/1.1\r\n\r\n1 sound 1\n").as_bytes())
            .unwrap();
        let mut t = Vec::new();
        let _ = c.read_to_end(&mut t);
        assert!(t.starts_with(b"HTTP/1.0 40"), "{path}");
    }
}

pub(crate) fn listener() -> (TcpListener, u16) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    (l, port)
}

#[test]
fn a_keyed_listener_gets_adts_frames_of_the_sound() {
    let (l, port) = listener();
    let server = std::thread::spawn(move || {
        let (conn, _) = l.accept().unwrap();
        serve_one(conn, KEY, &NONE, &TURN, (48_000, 2, 128), || Ok(Tone(0)))
    });
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    c.write_all(format!("GET /spotify?k={KEY} HTTP/1.0\r\n\r\n").as_bytes())
        .unwrap();
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    while got.len() < 16_384 {
        let n = c.read(&mut buf).unwrap();
        assert!(n > 0, "the stream ended");
        got.extend_from_slice(&buf[..n]);
    }
    drop(c);
    let at = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let head = std::str::from_utf8(&got[..at]).unwrap();
    assert!(head.starts_with("HTTP/1.0 200 OK"), "{head}");
    assert!(head.contains("audio/aac"));
    // the body starts on a frame the X51v's player knows by its header,
    // at the rate and channels sent
    let (cfg, _, len) = rp_aac::adts(&got[at..]).expect("an ADTS frame first");
    assert_eq!((cfg.rate, cfg.channels), (48_000, 2));
    assert!(
        rp_aac::adts(&got[at + len..]).is_some(),
        "frames follow one another"
    );
    let _ = server.join();
}

#[test]
fn a_wrong_key_is_refused_before_any_sound_is_captured() {
    let (l, port) = listener();
    static OPENED: AtomicBool = AtomicBool::new(false);
    let server = std::thread::spawn(move || {
        let (conn, _) = l.accept().unwrap();
        serve_one(conn, KEY, &NONE, &TURN, (48_000, 2, 128), || {
            OPENED.store(true, Ordering::SeqCst);
            Ok(Tone(0))
        })
    });
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    c.write_all(b"GET /spotify?k=wrong HTTP/1.0\r\n\r\n")
        .unwrap();
    let mut got = String::new();
    c.read_to_string(&mut got).unwrap();
    assert!(got.starts_with("HTTP/1.0 403 Forbidden"), "{got}");
    assert!(server.join().unwrap().is_err());
    assert!(
        !OPENED.load(Ordering::SeqCst),
        "the capture started for a refused listener"
    );
}

/// The home network's way: the call answered with proof, the same server
/// behind the sealed connection, and a stranger or a connection played again
/// gets nothing.
#[test]
fn the_x51v_on_the_home_network_is_answered_and_served_sealed() {
    use crate::stream::near as own;
    use rp_hublink::near;
    let (sock, me) = (
        std::net::UdpSocket::bind("127.0.0.1:0").unwrap(),
        std::net::UdpSocket::bind("127.0.0.1:0").unwrap(),
    );
    let at = sock.local_addr().unwrap();
    std::thread::spawn(move || own::answer_calls(&sock, KEY, 4321));
    me.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    me.send_to(b"who is there?", at).unwrap();
    me.send_to(&near::call(&[5; 16]), at).unwrap();
    let mut b = [0u8; 64];
    let n = me.recv(&mut b).unwrap();
    assert_eq!(
        near::answered(KEY.as_bytes(), &[5; 16], &b[..n]),
        Some(4321)
    );

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = serve(&listener, KEY, (48_000, 2, 128), &NONE, || {
            Err::<Tone, _>("no sound here".into())
        });
    });
    let open = |key: &str| {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c.write_all(&near::hello(&[6; 16])).unwrap();
        let mut pc = [0u8; 16];
        c.read_exact(&mut pc).unwrap();
        (near::ways(key.as_bytes(), &[6; 16], &pc), c)
    };
    let sealed = |up: &mut near::Way, what: &[u8]| {
        let mut f = [&[0, 0][..], what, &[0; 16]].concat();
        assert_eq!(up.seal(&mut f, what.len()), f.len());
        f
    };
    let ask = format!("GET /link?k={KEY} HTTP/1.0\r\n\r\n1 page l=songs\n");
    let ((mut up, mut down), mut c) = open(KEY);
    let first = sealed(&mut up, ask.as_bytes());
    c.write_all(&first).unwrap();
    let mut said = Vec::new();
    while !said.windows(7).any(|w| w == b"l=songs") {
        let mut f = [0u8; near::FRAME + near::OVER];
        c.read_exact(&mut f[..2]).unwrap();
        let n = near::length([f[0], f[1]]).unwrap();
        c.read_exact(&mut f[2..2 + n]).unwrap();
        assert!(down.open(&mut f[..2 + n]));
        said.extend_from_slice(&f[2..n - 14]);
    }
    assert!(said.starts_with(b"HTTP/1.1 200 OK\r\n"));
    // another key, and the same bytes again
    for bytes in [None, Some(first)] {
        let ((mut up, _), mut c) = open("another");
        let f = bytes.unwrap_or_else(|| sealed(&mut up, ask.as_bytes()));
        c.write_all(&f).unwrap();
        assert!(!matches!(c.read(&mut [0; 10]), Ok(1..)));
    }
}

/// Away from home: the X51v's own sealed end ([`rp_player::near`]) inside a
/// tunnel that hands its bytes to this PC as Funnel's raw TCP does, against
/// this server itself. (TLS is `lib/tls`'s, tested there: this one carries
/// the bytes as they are.)
#[test]
fn the_x51vs_own_end_inside_a_tunnel_is_served() {
    use rp_player::near::{Inside, Near};
    use rp_player::stream::{Broken, Tunnel};
    #[derive(Default)]
    struct Raw {
        out: Vec<u8>,
        came: Vec<u8>,
        room: Vec<u8>,
    }
    impl Tunnel for Raw {
        fn able(&self) -> bool {
            true
        }
        fn start(&mut self, _: &str, _: [u8; 32]) -> bool {
            self.room = vec![0; 777];
            true
        }
        fn stop(&mut self) {}
        fn to_send(&mut self) -> &[u8] {
            &self.out
        }
        fn sent(&mut self, n: usize) {
            self.out.drain(..n);
        }
        fn room(&mut self) -> &mut [u8] {
            &mut self.room
        }
        fn received(&mut self, n: usize) -> Result<(), Broken> {
            self.came.extend_from_slice(&self.room[..n]);
            Ok(())
        }
        fn write(&mut self, d: &[u8]) -> Result<bool, Broken> {
            self.out.extend_from_slice(d);
            Ok(true)
        }
        fn read(&mut self, out: &mut [u8]) -> Result<usize, Broken> {
            let n = self.came.len().min(out.len());
            out[..n].copy_from_slice(&self.came[..n]);
            self.came.drain(..n);
            Ok(n)
        }
    }
    let (l, port) = listener();
    std::thread::spawn(move || serve(&l, KEY, (48_000, 2, 128), &NONE, || Ok(Tone(0))));
    for key in [KEY, "00000000000000000000000000000000"] {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let (mut near, mut raw) = (Near::new(), Raw::default());
        near.under(key.as_bytes().try_into().unwrap());
        let mut both = Inside {
            near: &mut near,
            over: &mut raw,
            nonce: [3; 16],
        };
        assert!(both.start("pc.example.ts.net", [4; 32]));
        let ask = format!("GET /link?k={KEY} HTTP/1.0\r\n\r\n1 sound 1\n");
        let (mut asked, mut got) = (false, Vec::new());
        while got.len() < 20_000 {
            asked = asked || both.write(ask.as_bytes()).unwrap();
            let n = c.write(both.to_send()).unwrap();
            both.sent(n);
            let mut b = [0u8; 700];
            loop {
                match both.read(&mut b).unwrap() {
                    0 => break,
                    n => got.extend_from_slice(&b[..n]),
                }
            }
            if both.to_send().is_empty() {
                match c.read(both.room()) {
                    Ok(n @ 1..) => both.received(n).unwrap(),
                    _ => break,
                }
            }
        }
        if key == KEY {
            assert!(got.starts_with(b"HTTP/1.1 200 OK\r\n") && got.len() >= 20_000);
        } else {
            assert!(got.is_empty(), "another key gets nothing");
        }
    }
}

/// The speed test (R1165): numbered pieces both ways on one connection, each
/// end's in order, and a name nobody has refused.
#[test]
fn pieces_go_both_ways_at_once_on_a_plain_stream() {
    use rp_hublink::raw::{Came, PIECE, piece};
    let (l, port) = listener();
    std::thread::spawn(move || serve(&l, KEY, (48_000, 2, 128), &NONE, || Ok(Tone(0))));
    let open = |to: &str| {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c.write_all(format!("GET /link?k={KEY}&to={to} HTTP/1.0\r\n\r\n").as_bytes())
            .unwrap();
        let (mut head, mut b) = (Vec::new(), [0u8; 1]);
        while !head.ends_with(b"\r\n\r\n") {
            assert_eq!(c.read(&mut b).unwrap(), 1);
            head.push(b[0]);
        }
        (c, head)
    };
    assert!(open("nothing").1.starts_with(b"HTTP/1.0 404"));
    for to in ["speed-down", "speed-both"] {
        let (mut c, head) = open(to);
        assert!(head.starts_with(b"HTTP/1.1 200 OK"));
        let (mut came, mut b) = (Came::new(), [0u8; 3000]);
        for n in 0.. {
            if to == "speed-both" {
                c.write_all(&piece(n)).unwrap();
            }
            let k = c.read(&mut b).unwrap();
            came.take(&b[..k], u64::from(n));
            if came.bytes > 200 * PIECE as u64 {
                break;
            }
        }
        assert!(!came.wrong, "{to}");
    }
    // (up alone: nothing comes down, and the PC reads all of it)
    let (mut c, _) = open("speed-up");
    for n in 0..2_000 {
        c.write_all(&piece(n)).unwrap();
    }
    c.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    assert!(c.read(&mut [0; 8]).is_err());
}

/// With Funnel on, anyone on the internet may connect: ones that send a
/// byte now and then hold every place only until their time is up, and the
/// X51v is served after.
#[test]
fn strangers_that_drip_bytes_dont_shut_the_x51v_out() {
    let (l, port) = listener();
    std::thread::spawn(move || serve(&l, KEY, (48_000, 2, 128), &NONE, || Ok(Tone(0))));
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let mut all: Vec<_> = (0..WAITING[0])
        .map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap())
        .collect();
    let over = stop.clone();
    let drip = std::thread::spawn(move || {
        while !over.load(Ordering::SeqCst) {
            for c in &mut all {
                let _ = c.write_all(b"G");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let served = || {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let _ = c.write_all(format!("GET /spotify?k={KEY} HTTP/1.0\r\n\r\n").as_bytes());
        matches!(c.read(&mut [0; 16]), Ok(1..))
    };
    std::thread::sleep(PROVE * 2);
    let ok = served();
    stop.store(true, Ordering::SeqCst);
    drip.join().unwrap();
    assert!(ok, "every place still held");
}
