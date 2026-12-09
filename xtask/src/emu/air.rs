//! The air: the fork's ACX100 model with its `air` chardev (rp-v0.42.0)
//! sends every frame the guest transmits here and receives every frame
//! written back, so `emu-wifistart` can play a whole access point in Rust
//! with the same checked code the station runs (`rp_wlan`'s handshake
//! from the other side, `rp_crypto`, CCMP).
//!
//! RetroPane-WPA2 (WPA2-Personal, CCMP, PSK, channel 6) beacons while the
//! guest listens on channel 6, answers a probe, an open authentication
//! and an association, runs the 4-way handshake ([`Authenticator`]), then
//! answers the station's sealed ping with a sealed pong and sends a frame
//! sealed with the group key. Records both ways: a 16-bit little-endian
//! length, then the bytes; to us the first byte names what follows (0 a
//! frame sent, 1 the channel listened on, 2 a JOIN).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use rp_wlan::authenticator::{Authenticator, Step};
use rp_wlan::ccmp::{self, snap};

use super::usb_port;

/// The air's port (in this run's block, beside the USB links).
pub(crate) const AIR_PORT: u16 = 16;
/// RetroPane-WPA2's address, name, passphrase and channel (the image's
/// own test values: `rp-wifistart`'s `TEST_WPA2`, `TEST_PASS`).
const BSSID: [u8; 6] = [0x02, 0x52, 0x50, 0, 0, 2];
const SSID: &[u8] = b"RetroPane-WPA2";
const PASS: &[u8] = b"retropane-test";
const CHANNEL: u8 = 6;
/// Its RSN element: group and pairwise CCMP, PSK.
const RSN: [u8; 22] = [
    0x30, 20, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 2, 0, 0,
];
const GTK: [u8; 16] = [0x47; 16];
const GTK_ID: u8 = 1;
/// The step 9 frames (`rp-wifistart`'s `PING`, `PONG`, `GROUP`).
const TEST_TYPE: u16 = 0x88B5;
const PING: &[u8] = b"RetroPane ping";
const PONG: &[u8] = b"RetroPane pong";
const GROUP: &[u8] = b"RetroPane group";
/// The network behind RetroPane-WPA2: its gateway (the access point's
/// address on the link), the address it leases, the lease.
const GW: [u8; 4] = [192, 168, 80, 1];
const LEASED: [u8; 4] = [192, 168, 80, 23];
const LEASE_SECS: u32 = 3600;

/// A DHCP server from RFC 2131 and RFC 4039: DISCOVER with Rapid Commit
/// gets an ACK with it, without it an OFFER; a REQUEST for the leased
/// address an ACK, anything else a NAK.
fn dhcp_answer(req: &[u8]) -> Option<Vec<u8>> {
    if req.len() < 240 || req[0] != 1 || req[236..240] != [99, 130, 83, 99] {
        return None;
    }
    let (mut t, mut wants, mut rapid) = (0, None, false);
    let mut at = 240;
    while at + 1 < req.len() && req[at] != 255 {
        if req[at] == 0 {
            at += 1;
            continue;
        }
        let (c, n) = (req[at], usize::from(req[at + 1]));
        let d = req.get(at + 2..at + 2 + n)?;
        match c {
            53 if n == 1 => t = d[0],
            50 if n == 4 => wants = Some([d[0], d[1], d[2], d[3]]),
            80 => rapid = true,
            _ => {}
        }
        at += 2 + n;
    }
    let kind = match t {
        1 if rapid => 5,
        1 => 2,
        3 if wants.is_none_or(|w| w == LEASED) => 5,
        3 => 6,
        _ => return None,
    };
    let mut a = vec![0u8; 240];
    a[0] = 2;
    a[1] = 1;
    a[2] = 6;
    a[4..8].copy_from_slice(&req[4..8]);
    a[28..44].copy_from_slice(&req[28..44]);
    if kind != 6 {
        a[16..20].copy_from_slice(&LEASED);
    }
    a[236..240].copy_from_slice(&[99, 130, 83, 99]);
    a.extend_from_slice(&[53, 1, kind, 54, 4]);
    a.extend_from_slice(&GW);
    if kind != 6 {
        a.extend_from_slice(&[1, 4, 255, 255, 255, 0, 3, 4]);
        a.extend_from_slice(&GW);
        a.extend_from_slice(&[6, 4]);
        a.extend_from_slice(&GW);
        a.extend_from_slice(&[51, 4]);
        a.extend_from_slice(&LEASE_SECS.to_be_bytes());
        if kind == 5 && t == 1 {
            a.extend_from_slice(&[80, 0]);
        }
    }
    a.push(255);
    Some(a)
}

/// QEMU arguments for the model's air chardev.
pub(crate) fn air_args() -> [String; 4] {
    [
        "-chardev".into(),
        format!(
            "socket,id=air,host=127.0.0.1,port={},server=on,wait=off",
            usb_port(AIR_PORT)
        ),
        "-global".into(),
        "x51v-acx100.air=air".into(),
    ]
}

/// What the access point saw: each step it took, in order.
#[derive(Default, Debug)]
pub(crate) struct Seen {
    pub lines: Vec<String>,
    pub done: bool,
}

/// Plays RetroPane-WPA2 until the station's ping is answered and the
/// group frame sent (and a moment more for them to land), or `limit`.
pub(crate) fn wpa2_ap(limit: Duration) -> Seen {
    let mut seen = Seen::default();
    let deadline = Instant::now() + limit;
    let mut s = loop {
        match TcpStream::connect(("127.0.0.1", usb_port(AIR_PORT))) {
            Ok(s) => break s,
            Err(e) if Instant::now() > deadline => {
                seen.lines.push(format!("never connected: {e}"));
                return seen;
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    let _ = s.set_read_timeout(Some(Duration::from_millis(10)));
    let mut ap = Ap::new();
    let mut inbuf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut finished_at = None;
    while Instant::now() < deadline {
        if finished_at.is_some_and(|t: Instant| t.elapsed() > Duration::from_millis(500)) {
            seen.done = true;
            break;
        }
        match s.read(&mut chunk) {
            Ok(0) => {
                seen.lines.push("the emulator closed the air".into());
                break;
            }
            Ok(n) => inbuf.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => {
                seen.lines.push(format!("the air: {e}"));
                break;
            }
        }
        while inbuf.len() >= 2 {
            let n = usize::from(u16::from_le_bytes([inbuf[0], inbuf[1]]));
            if inbuf.len() < 2 + n {
                break;
            }
            let rec: Vec<u8> = inbuf.drain(..2 + n).skip(2).collect();
            if let Some((&kind, body)) = rec.split_first() {
                ap.record(kind, body, &mut seen);
            }
        }
        ap.tick(&mut seen);
        for f in ap.out.drain(..) {
            let mut r = (f.len() as u16).to_le_bytes().to_vec();
            r.extend_from_slice(&f);
            if s.write_all(&r).is_err() {
                break;
            }
        }
        if ap.finished && finished_at.is_none() {
            finished_at = Some(Instant::now());
        }
    }
    seen
}

/// The access point's state.
struct Ap {
    listening: u8,
    next_beacon: Instant,
    seq: u16,
    sta: Option<[u8; 6]>,
    sta_rsn: Vec<u8>,
    auth: Option<Authenticator<'static>>,
    msg1_at: Option<Instant>,
    pairwise: Option<ccmp::Key>,
    group: ccmp::Key,
    finished: bool,
    out: Vec<Vec<u8>>,
}

impl Ap {
    fn new() -> Self {
        Self {
            listening: 0,
            next_beacon: Instant::now(),
            seq: 0,
            sta: None,
            sta_rsn: Vec::new(),
            auth: None,
            msg1_at: None,
            pairwise: None,
            group: ccmp::Key::new(&GTK, GTK_ID),
            finished: false,
            out: Vec::new(),
        }
    }

    fn header(&mut self, fc: u8, fc1: u8, a1: &[u8; 6]) -> Vec<u8> {
        self.seq = (self.seq + 1) & 0xFFF;
        let mut f = vec![fc, fc1, 0, 0];
        f.extend_from_slice(a1);
        f.extend_from_slice(&BSSID);
        f.extend_from_slice(&BSSID);
        f.extend_from_slice(&(self.seq << 4).to_le_bytes());
        f
    }

    /// A beacon (`0x80`) or probe response (`0x50`).
    fn announce(&mut self, fc: u8, to: &[u8; 6]) {
        let mut f = self.header(fc, 0, to);
        f.extend_from_slice(&[0; 8]); // timestamp
        f.extend_from_slice(&100u16.to_le_bytes());
        f.extend_from_slice(&0x0011u16.to_le_bytes()); // ESS, privacy
        f.extend_from_slice(&[0, SSID.len() as u8]);
        f.extend_from_slice(SSID);
        f.extend_from_slice(&[1, 4, 0x82, 0x84, 0x8B, 0x96, 3, 1, CHANNEL]);
        if fc == 0x80 {
            f.extend_from_slice(&[5, 4, 0, 1, 0, 0]);
        }
        f.extend_from_slice(&RSN);
        self.out.push(f);
    }

    /// A data frame from us to the station (from-DS), `seal`ed with a key
    /// or in the clear.
    fn data(&mut self, to: &[u8; 6], ethertype: u16, payload: &[u8], seal: Option<bool>) {
        let mut f = self.header(0x08, 0x02, to);
        f.extend_from_slice(&snap::header(ethertype));
        f.extend_from_slice(payload);
        let len = f.len();
        f.resize(len + ccmp::OVERHEAD, 0);
        let n = match seal {
            None => len,
            Some(pairwise) => {
                let key = if pairwise {
                    self.pairwise.as_mut()
                } else {
                    Some(&mut self.group)
                };
                match key.map(|k| k.seal(&mut f, len)) {
                    Some(Ok(n)) => n,
                    _ => return,
                }
            }
        };
        f.truncate(n);
        self.out.push(f);
    }

    fn record(&mut self, kind: u8, body: &[u8], seen: &mut Seen) {
        match kind {
            1 => {
                self.listening = body.first().copied().unwrap_or(0);
                if self.listening == CHANNEL {
                    // at once, then every 100 ms while listened to
                    self.next_beacon = Instant::now();
                }
            }
            2 if body.len() >= 7 => {
                // JOIN tunes the radio as ENABLE_RX does
                self.listening = body[6];
                seen.lines
                    .push(format!("JOIN {:02x?} on channel {}", &body[..6], body[6]));
            }
            0 => self.frame(body, seen),
            _ => {}
        }
    }

    fn frame(&mut self, f: &[u8], seen: &mut Seen) {
        if f.len() < 24 || self.listening != CHANNEL {
            return;
        }
        let mut sta = [0u8; 6];
        sta.copy_from_slice(&f[10..16]);
        let to_us = f[4..10] == BSSID;
        match f[0] {
            0x40 => self.announce(0x50, &sta),
            0xB0 if to_us && f.len() >= 30 && f[24..28] == [0, 0, 1, 0] => {
                let mut r = self.header(0xB0, 0, &sta);
                r.extend_from_slice(&[0, 0, 2, 0, 0, 0]);
                self.out.push(r);
                seen.lines.push("authenticated".into());
            }
            0x00 if to_us => {
                // the station's RSN element, as its message 2 must repeat
                let mut at = 28;
                self.sta_rsn.clear();
                while at + 2 <= f.len() {
                    let (id, n) = (f[at], usize::from(f[at + 1]));
                    if id == 48 && at + 2 + n <= f.len() {
                        self.sta_rsn = f[at..at + 2 + n].to_vec();
                    }
                    at += 2 + n;
                }
                let mut r = self.header(0x10, 0, &sta);
                r.extend_from_slice(&[0x11, 0, 0, 0, 1, 0xC0, 1, 4, 0x82, 0x84, 0x8B, 0x96]);
                self.out.push(r);
                seen.lines.push(format!(
                    "associated, its RSN element {} bytes",
                    self.sta_rsn.len()
                ));
                if self.sta_rsn.is_empty() {
                    return;
                }
                // A WPA2-Personal station asks exactly our suites, so its
                // element is ours byte for byte; one that isn't is reported
                // here and caught again by message 2's check.
                if self.sta_rsn != RSN {
                    seen.lines
                        .push(format!("its RSN element differs: {:02x?}", self.sta_rsn));
                }
                let pmk = rp_crypto::wpa::psk(PASS, SSID).unwrap_or([0; 32]);
                self.auth = Some(Authenticator::new(
                    pmk,
                    BSSID,
                    sta,
                    [0xA9; 32],
                    &RSN,
                    &RSN,
                    (GTK_ID, GTK),
                ));
                self.sta = Some(sta);
                self.message1(seen);
            }
            0x08 if to_us && f[1] & 0x01 != 0 && Some(sta) == self.sta => self.on_sta_data(f, seen),
            _ => {}
        }
    }

    fn message1(&mut self, seen: &mut Seen) {
        let (Some(a), Some(sta)) = (self.auth.as_mut(), self.sta) else {
            return;
        };
        let mut m = [0u8; 256];
        if let Ok(n) = a.message1(&mut m) {
            self.data(&sta, snap::EAPOL, &m[..n], None);
            self.msg1_at = Some(Instant::now());
            seen.lines.push("message 1 sent".into());
        }
    }

    fn on_sta_data(&mut self, f: &[u8], seen: &mut Seen) {
        let Some(sta) = self.sta else {
            return;
        };
        let mut f = f.to_vec();
        let Some(hl) = ccmp::header_len(&f) else {
            return;
        };
        if f[1] & 0x40 == 0 {
            let Some((snap::EAPOL, body)) = snap::parse(&f[hl..]) else {
                return;
            };
            let body = body.to_vec();
            let Some(a) = self.auth.as_mut() else {
                return;
            };
            let mut m = [0u8; 256];
            match a.step() {
                Step::Sent1 => match a.message2(&body, &mut m) {
                    Ok(n) => {
                        self.msg1_at = None;
                        seen.lines.push("message 2 checked, message 3 sent".into());
                        self.data(&sta, snap::EAPOL, &m[..n], None);
                    }
                    Err(e) => seen.lines.push(format!("message 2 dropped: {e:?}")),
                },
                Step::Sent3 => match a.message4(&body) {
                    Ok(()) => {
                        let tk = a.tk().unwrap_or([0; 16]);
                        self.pairwise = Some(ccmp::Key::new(&tk, 0));
                        seen.lines.push("message 4 checked: keys in".into());
                    }
                    Err(e) => seen.lines.push(format!("message 4 dropped: {e:?}")),
                },
                s => seen.lines.push(format!("a key frame at {s:?}")),
            }
            return;
        }
        let Some(k) = self.pairwise.as_mut() else {
            seen.lines.push("a sealed frame before the keys".into());
            return;
        };
        match k.open(&mut f) {
            Ok(r) => match snap::parse(&f[r]) {
                Some((TEST_TYPE, PING)) => {
                    seen.lines.push("the sealed ping opened".into());
                    self.data(&sta, TEST_TYPE, PONG, Some(true));
                    self.data(&[0xFF; 6], TEST_TYPE, GROUP, Some(false));
                    seen.lines.push("pong and group frame sent sealed".into());
                }
                Some((snap::ARP, a)) => {
                    let Some(q) = rp_net::arp::Arp::parse(a) else {
                        seen.lines.push("an ARP packet unread".into());
                        return;
                    };
                    if q.op == 1 && q.tpa == q.spa {
                        seen.lines.push(format!("{:?} announced", q.spa));
                    } else if let Some(r) = q.answer(BSSID, GW) {
                        let mut b = [0u8; rp_net::arp::LEN];
                        r.write(&mut b);
                        self.data(&sta, snap::ARP, &b, Some(true));
                        seen.lines.push("ARP for the gateway answered".into());
                    }
                }
                Some((snap::IPV4, pkt)) => self.ipv4(&sta, pkt, seen),
                other => seen.lines.push(format!("a sealed frame: {other:02x?}")),
            },
            Err(e) => seen.lines.push(format!("a sealed frame refused: {e:?}")),
        }
    }

    /// The network behind the access point: a DHCP server (Rapid Commit)
    /// and the gateway answering pings.
    fn ipv4(&mut self, sta: &[u8; 6], pkt: &[u8], seen: &mut Seen) {
        use rp_net::ip;
        let Ok(p) = ip::parse(pkt) else {
            seen.lines.push("an IPv4 packet unread".into());
            return;
        };
        let mut out = [0u8; 600];
        if let Ok((68, 67, req)) = ip::parse_udp(&p) {
            let Some(ans) = dhcp_answer(req) else {
                seen.lines.push("a DHCP message unanswered".into());
                return;
            };
            if let Some(n) = ip::udp(&mut out, (GW, 67), ([255; 4], 68), 1, &ans) {
                self.data(sta, snap::IPV4, &out[..n], Some(true));
                seen.lines
                    .push(format!("DHCP answered ({} bytes)", ans.len()));
            }
        } else if let Ok((false, ident, seq, data)) = ip::parse_echo(&p)
            && p.dst == GW
        {
            if let Some(n) = ip::echo(&mut out, (GW, p.src), true, (ident, seq), 2, data) {
                self.data(sta, snap::IPV4, &out[..n], Some(true));
                seen.lines
                    .push(format!("ping {seq} from {:?} answered", p.src));
                self.finished = true;
            }
        } else {
            seen.lines
                .push(format!("an IPv4 packet, protocol {}", p.proto));
        }
    }

    fn tick(&mut self, seen: &mut Seen) {
        if self.listening == CHANNEL && Instant::now() >= self.next_beacon {
            self.announce(0x80, &[0xFF; 6]);
            self.next_beacon = Instant::now() + Duration::from_millis(100);
        }
        // message 1 again if the station didn't answer in a second
        if self
            .msg1_at
            .is_some_and(|t| t.elapsed() > Duration::from_secs(1))
        {
            self.message1(seen);
        }
    }
}
