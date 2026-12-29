//! The dock's conversation as the X51v holds it, on a cable made of two
//! queues, with the providers' recorded answers: no internet, no port.

use std::collections::HashMap;
use std::io::{self, Read as _, Write as _};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::ask::{Desk, Folders, Pc, address, calendar, degrees};
use super::talk::{Answer, Asked, End, Port, Talk, talk};
use super::web::{Got, Web, date, split, unix};
use super::{HOME, SERVES, WANTS, busy, checkout, command, lock, pipe, wanted};

/// A cable's PC end; the X51v's is [`Axim`].
struct Wire(Receiver<Vec<u8>>, Vec<u8>, Sender<Vec<u8>>);

impl Port for Wire {
    fn read(&mut self, buf: &mut [u8], ms: u32) -> io::Result<usize> {
        if self.1.is_empty() {
            match self.0.recv_timeout(Duration::from_millis(ms.into())) {
                Ok(b) => self.1 = b,
                Err(RecvTimeoutError::Timeout) => return Ok(0),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(io::Error::other("the cable is out"));
                }
            }
        }
        let n = buf.len().min(self.1.len());
        buf[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
    fn write_all(&mut self, b: &[u8]) -> io::Result<()> {
        self.2
            .send(b.to_vec())
            .map_err(|_| io::Error::other("the cable is out"))
    }
}

/// The X51v's end.
struct Axim(Sender<Vec<u8>>, Receiver<Vec<u8>>, Vec<u8>);

impl Axim {
    fn say(&self, b: &[u8]) {
        self.0.send(b.to_vec()).unwrap();
    }
    fn more(&mut self) {
        let b = self.1.recv_timeout(Duration::from_secs(10)).unwrap();
        self.2.extend(b);
    }
    /// The next line.
    fn line(&mut self) -> String {
        loop {
            if let Some(n) = self.2.iter().position(|&b| b == b'\n') {
                let l: Vec<u8> = self.2.drain(..=n).collect();
                return String::from_utf8(l).unwrap().trim_end().into();
            }
            self.more();
        }
    }
    /// The next answer: its status and body.
    fn heard(&mut self) -> (u16, Vec<u8>) {
        let l = self.line();
        let w: Vec<&str> = l.split(' ').collect();
        assert_eq!(w[0], "RPNET", "{l}");
        let n: usize = w[2].parse().unwrap();
        while self.2.len() < n {
            self.more();
        }
        (w[1].parse().unwrap(), self.2.drain(..n).collect())
    }
    fn ask(&mut self, q: &str, body: &[u8]) -> (u16, Vec<u8>) {
        let mut b = format!("RPNET {q}\n").into_bytes();
        b.extend_from_slice(body);
        self.say(&b);
        self.heard()
    }
    fn ok(&mut self, q: &str, body: &[u8]) -> Vec<u8> {
        let (s, b) = self.ask(q, body);
        assert_eq!(s, 200, "{q}");
        b
    }
}

fn cable() -> (Wire, Axim) {
    let ((a, b), (c, d)) = (channel(), channel());
    (Wire(b, Vec::new(), c), Axim(a, d, Vec::new()))
}

/// This PC alone; a call is given back.
struct Here;
impl pipe::Far for Here {
    fn dial(&self, host: &str, port: u16, wait: Duration) -> Option<TcpStream> {
        pipe::dial(host, port, |ip: IpAddr| ip.is_loopback(), wait)
    }
    fn call(&self, body: &[u8]) -> Option<Vec<u8>> {
        (!body.is_empty()).then(|| body.to_vec())
    }
}

struct Room {
    aside: AtomicBool,
    command: Mutex<Option<Vec<u8>>>,
    heard: AtomicU32,
}

/// The conversation on a thread, with `f` as the X51v; then why it ended.
fn with(asked: Arc<dyn Asked>, wait: Duration, f: impl FnOnce(Axim, &Room)) -> (End, u32) {
    let (mut wire, axim) = cable();
    let room = Room {
        aside: AtomicBool::new(false),
        command: Mutex::new(None),
        heard: AtomicU32::new(0),
    };
    let end = std::thread::scope(|s| {
        let r = &room;
        let t = s.spawn(move || {
            talk(
                &mut wire,
                &Talk {
                    asked,
                    aside: &|| r.aside.load(Ordering::SeqCst),
                    command: &|| r.command.lock().unwrap().take(),
                    heard: &|| {
                        r.heard.fetch_add(1, Ordering::SeqCst);
                    },
                    far: &Here,
                    wait,
                },
            )
        });
        f(axim, r);
        t.join().unwrap()
    });
    (end, room.heard.into_inner())
}

/// Recorded answers by the start of their address, each ask noted.
#[derive(Default)]
struct Recorded {
    by: HashMap<&'static str, Got>,
    asked: Mutex<Vec<(String, Option<i64>)>>,
}

impl Recorded {
    fn with(mut self, at: &'static str, body: &[u8]) -> Self {
        let g = Got {
            status: 200,
            body: body.to_vec(),
            ..Got::default()
        };
        self.by.insert(at, g);
        self
    }
    fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

impl Web for Recorded {
    fn get(&self, url: &str, since: Option<i64>) -> Result<Got, String> {
        self.asked.lock().unwrap().push((url.into(), since));
        let best = self.by.iter().filter(|(k, _)| url.starts_with(**k));
        let g = best.max_by_key(|(k, _)| k.len()).ok_or("no answer")?.1;
        if since.is_some() && g.changed() == since {
            return Ok(Got {
                status: 304,
                body: Vec::new(),
                ..g.clone()
            });
        }
        Ok(g.clone())
    }
}

struct Pretend {
    here: AtomicBool,
    clip: Mutex<Option<String>>,
    at: Folders,
}

const NOW: i64 = 1_766_707_200;

impl Pc for Pretend {
    fn clipboard(&self) -> Option<String> {
        self.clip.lock().unwrap().clone()
    }
    fn place(&self) -> Option<(f64, f64)> {
        Some((47.6062, -122.3321))
    }
    fn attended(&self) -> bool {
        self.here.load(Ordering::SeqCst)
    }
    fn square(&self, _: &[u8], side: usize) -> Option<(usize, Vec<u32>)> {
        Some((side, vec![0xFF10_2030; side * side]))
    }
    fn folders(&self) -> Folders {
        self.at.clone()
    }
    fn time(&self) -> (i64, i32) {
        (NOW, -480)
    }
}

/// A folder of this test's own, gone with it.
struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn dir(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("rp-dock-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn pretend(d: &Dir) -> Arc<Pretend> {
    let f = |n: &str| {
        let p = d.0.join(n);
        std::fs::create_dir_all(&p).unwrap();
        p
    };
    Arc::new(Pretend {
        here: AtomicBool::new(true),
        clip: Mutex::new(None),
        at: Folders {
            pictures: f("pictures"),
            documents: f("documents"),
            downloads: f("downloads"),
            desktop: f("desktop"),
        },
    })
}

fn sample(name: &str) -> Vec<u8> {
    let d = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../shell/weather/tests/data/"
    );
    std::fs::read(format!("{d}{name}")).unwrap()
}

fn desk(d: &Dir, web: Recorded) -> (Arc<Desk>, Arc<Recorded>, Arc<Pretend>) {
    let (web, pc) = (Arc::new(web), pretend(d));
    let own = d.0.join("own");
    std::fs::create_dir_all(&own).unwrap();
    let k = Desk::new(own, None, web.clone(), pc.clone());
    (Arc::new(k), web, pc)
}

const SOON: Duration = Duration::from_secs(8);

/// Answers late, as many times as asked.
struct Slow(AtomicU32, Duration);
impl Asked for Slow {
    fn answer(&self, line: &str, body: &[u8]) -> Answer {
        let n = self.0.fetch_add(1, Ordering::SeqCst);
        if line == "SLOW" {
            std::thread::sleep(self.1);
        }
        Ok(format!("{n} {line} {}", body.len()).into_bytes())
    }
    fn time(&self) -> (i64, i32) {
        (1_234, -300)
    }
}

fn slow(ms: u64) -> Arc<Slow> {
    Arc::new(Slow(AtomicU32::new(0), Duration::from_millis(ms)))
}

#[test]
fn a_ping_says_the_time_and_a_pulled_cable_ends_it() {
    let (end, heard) = with(slow(0), SOON, |mut a, _| {
        // half a line, then the rest: a cable cuts where it likes
        a.say(b"RPNET PI");
        a.say(b"NG\nhalf a word: RPNET PING\n");
        assert_eq!(a.line(), "RPNET 200 0 1234 -300");
        assert_eq!(a.line(), "RPNET 200 0 1234 -300");
        // the image's own words on the port, and noise, are passed over
        a.say(b"boot: something\n\xff\xfe\n");
        assert_eq!(a.ask("WHAT 1", b""), (200, b"0 WHAT 1 0".to_vec()));
    });
    assert_eq!(end, End::Gone("the cable is out".into()));
    assert_eq!(heard, 3);
}

#[test]
fn a_late_answer_is_refused_then_ready_when_asked_again() {
    with(slow(600), Duration::from_millis(100), |mut a, _| {
        assert_eq!(a.ask("SLOW", b"").0, 504);
        // the next question gets its own answer, not that one
        assert_eq!(a.ask("QUICK", b""), (200, b"1 QUICK 0".to_vec()));
        std::thread::sleep(Duration::from_millis(700));
        // and the slow one was fetched once
        assert_eq!(a.ask("SLOW", b""), (200, b"0 SLOW 0".to_vec()));
        assert_eq!(a.ask("SLOW", b"").0, 504);
    });
}

#[test]
fn a_body_is_taken_whole_and_one_too_long_leaves_the_port_in_step() {
    with(slow(0), SOON, |mut a, _| {
        let b = vec![b'\n'; 70_000];
        let (s, r) = a.ask("SAVE 70000", &b);
        assert_eq!((s, r), (200, b"0 SAVE 70000 70000".to_vec()));
        let much = vec![b'x'; super::talk::BODY + 1];
        assert_eq!(a.ask(&format!("SAVE {}", much.len()), &much).0, 413);
        assert_eq!(a.ask("AFTER", b"").0, 200);
    });
}

#[test]
fn a_developers_commands_go_between_answers_and_the_port_is_given_up() {
    let (end, _) = with(slow(0), SOON, |mut a, r| {
        *r.command.lock().unwrap() = Some(b"RPCMD HOME\n".to_vec());
        assert_eq!(a.line(), "RPCMD HOME");
        r.aside.store(true, Ordering::SeqCst);
        // (its end kept until the conversation let go)
        assert!(a.1.recv_timeout(Duration::from_secs(5)).is_err());
    });
    assert_eq!(end, End::Aside);
    for l in ["RPL LOG\n", "RPLOAD1 now\n"] {
        let (end, _) = with(slow(0), SOON, |a, _| {
            a.say(l.as_bytes());
            assert!(a.1.recv_timeout(Duration::from_secs(5)).is_err());
        });
        assert_eq!(end, End::Loader);
    }
}

#[test]
fn a_port_nobody_asks_on_is_let_go() {
    let from = Instant::now();
    let (end, _) = with(slow(0), SOON, |a, _| {
        assert!(a.1.recv_timeout(Duration::from_secs(20)).is_err());
    });
    assert_eq!(end, End::Quiet);
    assert!(from.elapsed() < Duration::from_secs(12));
}

#[test]
fn the_x51vs_own_connections_are_carried() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let far = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 5];
            s.read_exact(&mut b).unwrap();
            s.write_all(&b.repeat(1000)).unwrap();
        }
    });
    with(slow(0), SOON, |mut a, _| {
        a.ok(&format!("PIPE OPEN {port}"), b"");
        a.ok(&format!("PIPE2 DIAL {port} 9"), b"127.0.0.1");
        for (p, w) in [("PIPE", b"hello"), ("PIPE2", b"world")] {
            let mut got = a.ok(&format!("{p} DATA 5 2000"), w);
            let from = Instant::now();
            // what came before the far end closed is all handed over
            let ended = loop {
                assert!(from.elapsed() < SOON);
                match a.ask(&format!("{p} DATA 0 2000"), b"") {
                    (200, b) => {
                        assert!(b.len() <= 2000);
                        got.extend(b);
                    }
                    (s, _) => break s,
                }
            };
            assert_eq!((ended, got), (410, w.repeat(1000)));
        }
        assert_eq!(a.ask("PIPE DATA 0 10", b"").0, 410);
        assert_eq!(a.ask("PIPE2 DIAL 0 9", b"127.0.0.1").0, 400);
        assert_eq!(a.ask("PIPE2 DIAL 80 5", b"a b\nc").0, 400);
        a.ok("PIPE SHUT 0", b"");
        assert_eq!(a.ok("PIPE CALL 4", b"seal"), b"seal");
        assert_eq!(a.ask("PIPE CALL 0", b"").0, 504);
    });
    far.join().unwrap();
}

#[test]
fn its_connections_go_to_the_internet_alone() {
    for no in [
        "127.0.0.1",
        "10.1.2.3",
        "192.168.1.1",
        "172.16.0.1",
        "169.254.1.1",
        "100.100.1.1",
        "0.0.0.0",
        "224.0.0.1",
        "255.255.255.255",
        "::1",
        "::",
        "fe80::1",
        "fd00::1",
        "ff02::1",
        "::ffff:192.168.1.1",
        "::ffff:127.0.0.1",
    ] {
        assert!(!pipe::internet(no.parse().unwrap()), "{no}");
    }
    for yes in ["1.1.1.1", "100.10.1.1", "172.32.0.1", "2606:4700::1111"] {
        assert!(pipe::internet(yes.parse().unwrap()), "{yes}");
    }
}

#[test]
fn settings_go_both_ways_and_nothing_else_is_taken_for_them() {
    let d = dir("settings");
    let (k, ..) = desk(&d, Recorded::default());
    with(k, SOON, |mut a, _| {
        assert_eq!(a.ask("LOAD", b"").0, 404);
        assert_eq!(a.ask("SAVE 3", b"abc").0, 400);
        let b = vec![7u8; rp_weather::store::LEN];
        a.ok(&format!("SAVE {}", b.len()), &b);
        assert_eq!(a.ok("LOAD", b""), b);
        assert_eq!(a.ask("NOSUCH", b"").0, 501);
    });
}

#[test]
fn forecasts_are_the_providers_translated_and_same_costs_nothing() {
    let d = dir("forecasts");
    let mut met = Got {
        status: 200,
        modified: date(NOW - 600),
        expires: date(NOW + 1800),
        ..Got::default()
    };
    met.body = sample("met-norway-seattle.json");
    let mut web = Recorded::default()
        .with(
            "https://api.open-meteo.com/v1/forecast?latitude=47.606&longitude=-122.332&timezone",
            b"{\"utc_offset_seconds\":-28800}",
        )
        .with(
            "https://api.open-meteo.com/v1/forecast?latitude=47.606&longitude=-122.332&current",
            &sample("open-meteo-seattle.json"),
        )
        .with(
            "https://api.weather.gov/points/47.606,-122.332",
            &sample("nws-points-seattle.json"),
        )
        .with(
            "https://api.weather.gov/alerts/active?point=47.606,-122.332",
            &sample("nws-alerts-two.json"),
        )
        .with(
            "https://api.weather.gov/gridpoints/SEW",
            &sample("nws-grid-seattle.json"),
        )
        .with("https://api.met.no/", b"");
    web.by.insert("https://api.met.no/", met);
    let points = String::from_utf8(sample("nws-points-seattle.json")).unwrap();
    let at = |k: &str| -> &'static str {
        let t = points.split_once(&format!("\"{k}\"")).unwrap().1;
        Box::leak(t.split('"').nth(1).unwrap().to_string().into_boxed_str())
    };
    web = web
        .with(at("forecastHourly"), &sample("nws-hourly-seattle.json"))
        .with(at("forecast"), &sample("nws-forecast-seattle.json"))
        .with(at("forecastGridData"), &sample("nws-grid-seattle.json"));
    let (k, web, _) = desk(&d, web);
    with(k, SOON, |mut a, _| {
        let f = a.ok("OPENMETEO 47.606 -122.332", b"");
        assert_eq!(f, sample("open-meteo-seattle.json"));
        for v in ["METNO", "NWS"] {
            let f = a.ok(&format!("{v} 47.606 -122.332"), b"");
            assert!(f.len() > 1000 && f.len() < 60_000, "{v} {}", f.len());
        }
        // the X51v's copy is still the newest: a line instead of a forecast
        let same = a.ok(&format!("METNO 47.606 -122.332 {}", NOW - 600), b"");
        assert_eq!(same, format!("SAME {}", NOW + 1800).into_bytes());
        assert!(a.ok("ALERTS 47.606 -122.332", b"").len() > 100);
        // (one, METNO twice two, NWS four, the alerts; "the same" is said
        // before the second METNO's time zone is back)
        let n = 10;
        let from = Instant::now();
        while web.count() < n && from.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(web.count(), n);
        for bad in [
            "OPENMETEO 47.606",
            "OPENMETEO 91 0",
            "NWS 47.6061 1",
            "METNO x y",
            "ALERTS 1&x=2 3",
            "OPENMETEO --1 2",
        ] {
            assert_eq!(a.ask(bad, b"").0, 400, "{bad}");
        }
        assert_eq!(web.count(), n, "nothing asked for a position that is none");
    });
}

#[test]
fn places_are_found_by_name_by_address_and_where_this_pc_is() {
    let d = dir("places");
    let web = Recorded::default()
        .with("https://geocoding-api.open-meteo.com/v1/search?name=New%20York&", b"ny")
        .with("https://photon.komoot.io/api/?q=410%20Pi&", b"pi")
        .with(
            "https://nominatim.openstreetmap.org/reverse?format=jsonv2&zoom=10&lat=47.606&lon=-122.332",
            br#"{"address":{"city":"Sea \"T\"","state":"Washington","country_code":"us"}}"#,
        );
    let (k, ..) = desk(&d, web);
    with(k, SOON, |mut a, _| {
        assert_eq!(a.ok("FIND New York", b""), b"ny");
        assert_eq!(a.ok("ADDR 410 Pi", b""), b"pi");
        assert_eq!(a.ask("FIND x", b"").0, 400);
        assert_eq!(a.ask("FIND a&b=c", b"").0, 400);
        let h = String::from_utf8(a.ok("HERE", b"")).unwrap();
        assert!(
            h.contains(r#""name":"Sea \"T\"""#) && h.contains(r#""country_code":"US""#),
            "{h}"
        );
    });
    assert_eq!(address("K%C3%B6ln 1").as_deref(), Some("K\u{f6}ln 1"));
    for bad in ["x", "a%zz", "a%0A", "a;b", "%C3", "a%"] {
        assert_eq!(address(bad), None, "{bad}");
    }
    assert_eq!(degrees("-122.332", 180.0), Some(-122.332));
    for bad in ["", "-", "1.", ".5", "1e3", "+1", "1.2345", "0181", "181"] {
        assert_eq!(degrees(bad, 180.0), None, "{bad}");
    }
}

#[test]
fn what_is_his_goes_over_the_cable_only_while_he_is_at_the_pc() {
    let d = dir("his");
    let web = Recorded::default().with(
        "https://calendar.example/a.ics",
        b"BEGIN:VCALENDAR\r\nX-WR-CALNAME:Work|x\r\nEND:VCALENDAR",
    );
    let (k, _, pc) = desk(&d, web);
    std::fs::write(pc.at.pictures.join("a|b cat.jpg"), b"x")
        .or_else(|_| std::fs::write(pc.at.pictures.join("ab cat.jpg"), b"x"))
        .unwrap();
    std::fs::write(pc.at.downloads.join("me.vcf"), b"BEGIN:VCARD").unwrap();
    with(k, SOON, |mut a, _| {
        *pc.clip.lock().unwrap() = Some("  key-1\u{7}23 ".into());
        assert_eq!(a.ok("CLIP", b""), b"key-123");
        assert_eq!(a.ok("PHOTOS 0", b""), b"0|ab cat\n");
        let p = a.ok("PHOTO 0", b"");
        assert_eq!((p.len(), &p[..2]), (96 * 96 * 2, &[0x06u8, 0x11][..]));
        assert_eq!(a.ok("FILES vcf", b""), b"0|me.vcf\n");
        assert_eq!(a.ok("FILE 0 vcf", b""), b"BEGIN:VCARD");
        assert_eq!(a.ask("FILES exe", b"").0, 400);
        assert_eq!(a.ask("FILE 1 vcf", b"").0, 404);
        // a calendar's address copied is one more of them, once
        *pc.clip.lock().unwrap() = Some("webcal://calendar.example/a.ics".into());
        for _ in 0..2 {
            assert_eq!(a.ok("ICALS", b""), b"0|Workx\n");
        }
        assert!(a.ok("ICAL 0", b"").starts_with(b"BEGIN:VCALENDAR"));
        a.ok("PUT 5 me too.vcf", b"hello");
        for bad in [
            "PUT 1 ../x.vcf",
            "PUT 1 x.exe",
            "PUT 1 .vcf",
            "PUT 1 a/b.ics",
        ] {
            assert_eq!(a.ask(bad, b"x").0, 400, "{bad}");
        }
        let kept = pc.at.documents.join("RetroPane").join("me too.vcf");
        assert_eq!(std::fs::read(kept).unwrap(), b"hello");
        pc.here.store(false, Ordering::SeqCst);
        for q in [
            "CLIP",
            "PHOTOS 0",
            "PHOTO 0",
            "FILES vcf",
            "FILE 0 vcf",
            "ICALS",
            "ICAL 0",
        ] {
            assert_eq!(a.ask(q, b""), (403, Vec::new()), "{q}");
        }
    });
}

#[test]
fn a_calendar_is_cut_to_what_still_matters() {
    let t = String::from_utf8(sample("google-work.ics")).unwrap();
    let whole = calendar(&t, 0);
    assert_eq!(
        whole.matches("BEGIN:VEVENT").count(),
        t.matches("BEGIN:VEVENT").count()
    );
    let e = |s: &str| format!("BEGIN:VEVENT\r\n{s}\r\nEND:VEVENT\r\n");
    let t = e("DTSTART:20190101T000000Z")
        + &e("DTSTART;TZID=X:20180101T000000\r\nRRULE:FREQ=YEARLY")
        + &e("DTSTART;VALUE=DATE:20260101");
    let c = calendar(&t, 2024);
    assert_eq!(c.matches("BEGIN:VEVENT").count(), 2);
    assert!(!c.contains("20190101"));
}

#[test]
fn the_radars_frames_are_made_together_and_once() {
    let d = dir("radar");
    let maps = br#"{"host":"https://tilecache.rainviewer.com","radar":{"past":[{"time":100,"path":"/v2/radar/a"},{"time":700,"path":"/v2/radar/b"}]}}"#;
    let tile = sample("rainviewer-7-29-52.png");
    let web = Recorded::default()
        .with("https://api.rainviewer.com/public/weather-maps.json", maps)
        .with("https://tilecache.rainviewer.com/v2/radar/", &tile);
    let (k, web, _) = desk(&d, web);
    with(k, SOON, |mut a, _| {
        assert_eq!(a.ask("RAIN 0 7 28 51 10 20", b"").0, 404, "no frames known");
        assert_eq!(a.ok("FRAMES", b""), b"100 700");
        let one = a.ok("RAIN 0 7 28 51 10 20", b"");
        assert!(one.starts_with(&rp_weather::rprn::MAGIC[..]));
        assert_eq!(a.ok("RAIN 1 7 28 51 10 20", b""), one);
        assert_eq!(a.ok("RAIN 0 7 28 51 10 20", b""), one);
        assert_eq!(web.count(), 1 + 2 * 9, "each tile once");
        for bad in ["RAIN 0 0 1 1 1 1", "RAIN 0 7 1 1 256 1", "RAIN 0 7 1 1 1"] {
            assert_eq!(a.ask(bad, b"").0, 400, "{bad}");
        }
    });
}

#[test]
fn a_station_is_asked_with_its_key_and_answers_cut() {
    let d = dir("station");
    let rest = "https://swd.weatherflow.com/swd/rest";
    let hours = vec!["{\"h\":[1,2]}"; 240].join(",");
    let long = format!("{{\"forecast\":{{\"daily\":[1,2],\"hourly\":[{hours}]}},\"z\":\"[,]\"}}");
    let at = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let web = Recorded::default()
        .with(at(format!("{rest}/stations?token=key-0123")), br#"{"stations":[{"station_id":77,"devices":[{"device_type":"HB","device_id":1},{"device_type":"ST","device_id":9}]}]}"#)
        .with(at(format!("{rest}/better_forecast?station_id=77&token=key-0123&")), long.as_bytes())
        .with(at(format!("{rest}/observations/device/9?time_start={}&time_end={NOW}&token=key-0123", NOW - 86_400)), br#"{"obs":[[1,2.5,null,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18]]}"#);
    let (k, ..) = desk(&d, web);
    with(k, SOON, |mut a, _| {
        assert_eq!(a.ask("TEMPEST", b"").0, 404, "no key anywhere");
        let f = String::from_utf8(a.ok("TEMPEST key-0123", b"")).unwrap();
        assert_eq!(f.matches("\"h\"").count(), rp_weather::HOURS);
        assert!(f.ends_with("]},\"z\":\"[,]\"}"), "{f}");
        std::fs::write(d.0.join("own/tempest-key.txt"), "key-0123\r\n").unwrap();
        assert_eq!(
            a.ok("HISTORY", b""),
            b"{\"obs\":[[1,2.5,null,4,5,6,7,8,9,10,11,12,13,14,15,16]]}"
        );
    });
}

#[test]
fn an_albums_cover_is_the_first_match_that_has_one() {
    let d = dir("cover");
    let (a1, a2) = ("0".repeat(36), "a".repeat(36));
    let found = format!(
        "{{\"release-groups\":[{{\"id\":\"{a1}\",\"score\":100}},{{\"id\":\"{a2}\",\"score\":90}}]}}"
    );
    let at: &'static str = Box::leak(
        format!("https://coverartarchive.org/release-group/{a2}/front-250").into_boxed_str(),
    );
    let web = Recorded::default()
        .with(
            "https://musicbrainz.org/ws/2/release-group?query=artist%3A%22The%20X%22%20AND%20",
            found.as_bytes(),
        )
        .with(at, b"a jpeg");
    let (k, web, _) = desk(&d, web);
    with(k, SOON, |mut a, _| {
        let j = a.ok("COVER 10", b"The X\nY\"Z\"");
        assert_eq!(&j[..2], &[0xFF, 0xD8]);
        assert_eq!(a.ask("COVER 6", b"The X\n").0, 400);
        assert_eq!(web.count(), 3);
    });
}

#[test]
fn this_pcs_address_is_told_only_as_it_was_made() {
    let d = dir("hub");
    let (k, ..) = desk(&d, Recorded::default());
    let f = d.0.join("own/x51v-link.txt");
    with(k, SOON, |mut a, _| {
        assert_eq!(a.ask("HUB", b"").0, 404);
        let u = format!("https://pc.example:8443/link?k={}", "0a".repeat(16));
        std::fs::write(&f, format!("{u}\r\n")).unwrap();
        assert_eq!(a.ok("HUB", b""), u.as_bytes());
        for bad in [
            "ftp://pc/link?k=",
            "https://p c/link?k=",
            "https:///link?k=",
        ] {
            std::fs::write(&f, format!("{bad}{}", "0a".repeat(16))).unwrap();
            assert_eq!(a.ask("HUB", b"").0, 404, "{bad}");
        }
    });
}

#[test]
fn an_address_is_split_and_an_http_date_is_a_time() {
    assert_eq!(split("https://a.b/c?d"), Some(("a.b", 443, true, "/c?d")));
    assert_eq!(split("http://a.b:81"), Some(("a.b", 81, false, "/")));
    for bad in ["ftp://a/", "https:///x", "http://a:b/"] {
        assert_eq!(split(bad), None, "{bad}");
    }
    assert_eq!(unix("Tue, 15 Nov 1994 08:12:31 GMT"), Some(784_887_151));
    for t in [0, 951_782_400, 784_887_151, NOW, 4_102_444_799] {
        assert_eq!(unix(&date(t)), Some(t), "{}", date(t));
    }
    let g = Got {
        cache: "public, max-age=90, s-maxage=1".into(),
        expires: date(5),
        ..Got::default()
    };
    assert_eq!(g.until(1000), Some(1090));
}

#[test]
fn one_program_serves_and_a_developer_is_heard() {
    let d = dir("locks");
    let p = &d.0;
    let l = lock(p, SERVES).unwrap();
    assert!(lock(p, SERVES).is_none());
    drop(l);
    assert!(lock(p, SERVES).is_some());
    // a developer's relay that asks for the port, and one that ended
    assert!(!wanted(p));
    let w = lock(p, WANTS).unwrap();
    assert!(wanted(p));
    drop(w);
    assert!(!wanted(p));
    // a command with the device, and one that died with its note left
    assert!(!busy(p));
    let c = lock(p, "axim.lock").unwrap();
    assert!(!busy(p));
    std::fs::write(p.join("axim.holder"), "cmd=x").unwrap();
    assert!(busy(p));
    drop(c);
    assert!(!busy(p));
    // "home" is taken once, and only as xtask writes it
    assert_eq!(command(p), None);
    std::fs::write(p.join(HOME), "RPCMD HOME\n").unwrap();
    assert_eq!(command(p).as_deref(), Some(&b"RPCMD HOME\n"[..]));
    assert_eq!(command(p), None);
    std::fs::write(p.join(HOME), "RPCMD RESET\n").unwrap();
    assert_eq!(command(p), None);
    // a checkout that was removed isn't one
    std::fs::write(p.join("checkout.txt"), p.join("gone").display().to_string()).unwrap();
    assert_eq!(checkout(p), None);
}
