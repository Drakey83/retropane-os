//! The X51v's own connections carried over the dock's cable (R894, R1046,
//! R1051): two, each to LegacySync on this PC (`CALL`, `OPEN`) or to a host
//! on the internet (`DIAL`). Their seal and their TLS are end to end; this
//! only carries bytes.
//!
//! What the developer's relay did not do: a host is dialed at each of its
//! addresses in turn (it hung on a dead first one), the last bytes before a
//! close are handed over with nothing lost, and a connection never goes to
//! this PC itself or to the home's other machines: anything that says it is
//! an X51v could be on the cable, and a program here may trust whatever
//! comes from this PC.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use super::talk::Answer;

/// Each address of a host is given this long.
const DIAL: Duration = Duration::from_secs(6);

struct Pipe {
    s: TcpStream,
    /// The far end closed: said once what came before it is taken.
    over: bool,
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.s.shutdown(Shutdown::Both);
    }
}

/// Where the X51v's own connections go: this PC's internet and its
/// LegacySync, or a test's.
pub trait Far {
    /// A connection to `host` at `port`, made within `wait`.
    fn dial(&self, host: &str, port: u16, wait: Duration) -> Option<TcpStream>;
    /// LegacySync's answer to the X51v's sealed call.
    fn call(&self, body: &[u8]) -> Option<Vec<u8>>;
}

/// This PC's.
pub struct Internet;

impl Far for Internet {
    fn dial(&self, host: &str, port: u16, wait: Duration) -> Option<TcpStream> {
        dial(host, port, internet, wait)
    }

    fn call(&self, body: &[u8]) -> Option<Vec<u8>> {
        // (a socket a call: a late answer is never the next one's)
        let s = UdpSocket::bind(("127.0.0.1", 0)).ok()?;
        s.connect(("127.0.0.1", rp_hublink::near::PORT)).ok()?;
        s.set_read_timeout(Some(Duration::from_millis(1500))).ok()?;
        s.send(body).ok()?;
        let mut b = [0u8; 512];
        let n = s.recv(&mut b).ok()?;
        Some(b[..n].to_vec())
    }
}

/// Both connections.
pub struct Pipes<'a> {
    at: [Option<Pipe>; 2],
    far: &'a dyn Far,
}

/// Whether the X51v's own connection may go to `ip`: the internet's
/// addresses alone.
#[must_use]
pub fn internet(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let [x, y, ..] = a.octets();
            !(a.is_loopback()
                || a.is_private()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_broadcast()
                || a.is_multicast()
                || x == 0
                // (carriers' own, and Tailscale's)
                || x == 100 && (64..128).contains(&y))
        }
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4() {
                return internet(IpAddr::V4(v4));
            }
            // global unicast only: 2000::/3
            a.segments()[0] & 0xE000 == 0x2000
        }
    }
}

fn host(b: &[u8]) -> Option<&str> {
    let h = std::str::from_utf8(b).ok()?;
    let ok = (1..=128).contains(&h.len())
        && h.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-');
    ok.then_some(h)
}

impl<'a> Pipes<'a> {
    pub(super) fn new(far: &'a dyn Far) -> Self {
        Self {
            at: [None, None],
            far,
        }
    }

    /// `PIPE <verb> ...`'s answer.
    pub(super) fn answer(&mut self, w: &[&str], body: &[u8], wait: Duration) -> Answer {
        let i = usize::from(w[0] == "PIPE2");
        let n = |k: usize| w.get(k).and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);
        match w.get(1).copied() {
            Some("CALL") => self.far.call(body).ok_or(504),
            Some("OPEN") => {
                self.at[i] = None;
                // LegacySync's own port on this PC
                let to = SocketAddr::from(([127, 0, 0, 1], n(2)));
                let s =
                    TcpStream::connect_timeout(&to, Duration::from_secs(2)).map_err(|_| 502u16)?;
                self.keep(i, s)
            }
            Some("DIAL") => {
                self.at[i] = None;
                let (Some(h), p @ 1..) = (host(body), n(2)) else {
                    return Err(400);
                };
                let s = self.far.dial(h, p, wait).ok_or(502u16)?;
                self.keep(i, s)
            }
            Some("DATA") => self.data(i, body, usize::from(n(3))),
            Some("SHUT") => {
                self.at[i] = None;
                Ok(Vec::new())
            }
            _ => Err(400),
        }
    }

    fn keep(&mut self, i: usize, s: TcpStream) -> Answer {
        let _ = s.set_nodelay(true);
        s.set_nonblocking(true).map_err(|_| 502u16)?;
        self.at[i] = Some(Pipe { s, over: false });
        Ok(Vec::new())
    }

    /// The X51v's bytes sent on, and what came for it, `room` at most.
    fn data(&mut self, i: usize, body: &[u8], room: usize) -> Answer {
        let Some(p) = self.at[i].as_mut() else {
            return Err(410);
        };
        let mut out = vec![0u8; room];
        let mut got = 0;
        if !p.over {
            let sent = send(&mut p.s, body);
            while got < room {
                match p.s.read(&mut out[got..]) {
                    Ok(0) => {
                        p.over = true;
                        break;
                    }
                    Ok(n) => got += n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => {
                        p.over = true;
                        break;
                    }
                }
            }
            p.over |= !sent;
        }
        if got == 0 && p.over {
            self.at[i] = None;
            return Err(410);
        }
        out.truncate(got);
        Ok(out)
    }
}

/// `b` sent whole on a socket that doesn't wait: whether it was, in 5 s.
fn send(s: &mut TcpStream, mut b: &[u8]) -> bool {
    let from = Instant::now();
    while !b.is_empty() {
        match s.write(b) {
            Ok(0) => return false,
            Ok(n) => b = &b[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if from.elapsed() > Duration::from_secs(5) {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(_) => return false,
        }
    }
    true
}

/// `host` at `port` dialed, each of its addresses in turn, within `wait`
/// (its name looked up beside, as Windows gives no limit for it).
#[must_use]
pub fn dial(host: &str, port: u16, may: fn(IpAddr) -> bool, wait: Duration) -> Option<TcpStream> {
    let (tx, rx) = channel();
    let name = host.to_string();
    std::thread::spawn(move || {
        let from = Instant::now();
        let all = (name.as_str(), port).to_socket_addrs().ok()?;
        // (IPv4 first: a home with half an IPv6 is common, and the X51v's
        // stations have both)
        let mut all: Vec<_> = all.filter(|a| may(a.ip())).collect();
        all.sort_by_key(SocketAddr::is_ipv6);
        for a in all {
            let left = wait.checked_sub(from.elapsed())?;
            if left.is_zero() {
                return None;
            }
            if let Ok(s) = TcpStream::connect_timeout(&a, DIAL.min(left)) {
                return tx.send(s).ok();
            }
        }
        None
    });
    rx.recv_timeout(wait).ok()
}
