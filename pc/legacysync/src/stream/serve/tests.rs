use super::*;
use std::sync::atomic::AtomicBool;

/// A 440 Hz stereo tone, 48 kHz, as a capture would hand it.
struct Tone(u64);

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

const KEY: &str = "0123456789abcdef0123456789abcdef";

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

fn none(_: &str) -> Result<String, String> {
    Err("no library".into())
}

/// A page is answered while the sound goes on, both by the key alone.
#[test]
fn a_library_page_comes_beside_the_sound() {
    let (l, port) = listener();
    std::thread::spawn(move || {
        let pages = |q: &str| {
            if q.contains("l=songs") {
                Ok("T\t1\t0\n".to_string())
            } else {
                Err("no\tsuch\nlist".to_string())
            }
        };
        serve(&l, KEY, (48_000, 2, 128), &pages, || Ok(Tone(0)))
    });
    let ask = |target: String| {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(format!("GET {target} HTTP/1.0\r\n\r\n").as_bytes())
            .unwrap();
        c
    };
    let mut sound = ask(format!("/spotify?k={KEY}"));
    let mut buf = [0u8; 2048];
    assert!(sound.read(&mut buf).unwrap() > 0);
    let page = |target: String| {
        let mut t = String::new();
        ask(target).read_to_string(&mut t).unwrap();
        t
    };
    let t = page(format!("/library?l=songs&k={KEY}"));
    assert!(
        t.starts_with("HTTP/1.0 200") && t.ends_with("\r\n\r\nT\t1\t0\n"),
        "{t}"
    );
    let t = page(format!("/library?l=x&k={KEY}"));
    assert!(
        t.starts_with("HTTP/1.0 502") && t.ends_with("E\tno such list\n"),
        "{t}"
    );
    let t = page("/library?l=songs&k=wrong".into());
    assert!(t.starts_with("HTTP/1.0 40") && !t.contains("T\t1"), "{t}");
    // the sound went on
    let mut got = 0;
    while got < 8_192 {
        let n = sound.read(&mut buf).unwrap();
        assert!(n > 0);
        got += n;
    }
}

fn listener() -> (TcpListener, u16) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    (l, port)
}

#[test]
fn a_keyed_listener_gets_adts_frames_of_the_sound() {
    let (l, port) = listener();
    let server = std::thread::spawn(move || {
        let (conn, _) = l.accept().unwrap();
        serve_one(conn, KEY, &none, (48_000, 2, 128), || Ok(Tone(0)))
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
        serve_one(conn, KEY, &none, (48_000, 2, 128), || {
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
