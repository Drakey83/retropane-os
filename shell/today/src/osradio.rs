//! Internet radio over the OS's Wi-Fi (R763, Windows Media Player's Open
//! URL; ADR-0041 S3c's sockets in the shell, as `rp-wifinet` proved them
//! on the X51v): [`rp_today::stream::Station`], host-tested, in one
//! `static` built at compile time (no stack frame ever holds its sockets'
//! buffers), reached from the Wi-Fi's pass (payloads in, packets out,
//! [`step`]) and from the music loop ([`read`]) without either holding
//! the other.

use rp_hal_pxa27x::rt;
pub use rp_today::stream::{Now, Why};
use rp_today::stream::{Station, TITLE_MAX};

use crate::ostls::Line;

/// One connection's 16 KiB received: a second of a 128 kbit/s station
/// (the Wi-Fi's pass may come late by a loop's longest pass and the
/// stream plays on).
/// The station, made in its slot on first use (R773: as a plain
/// `static` its four non-zero bytes, `None`s the compiler encodes as 2,
/// kept all 22 KB of it in the image; a slot is zeroed RAM).
static SLOT: rt::Slot<Station<16384, Line>> = rt::Slot::new();
static R: Rad = Rad(rt::Global::new(None));

/// The station's one owner: made on first use, then lent under the lock.
struct Rad(rt::Global<Option<&'static mut Station<16384, Line>>>);

impl Rad {
    fn with<T>(&self, f: impl FnOnce(&mut Station<16384, Line>) -> T) -> T {
        self.0.with(|r| {
            if r.is_none() {
                *r = SLOT.put_in(|s| s.write(Station::with(Line::new())));
            }
            match r.as_deref_mut() {
                Some(st) => f(st),
                // made once above; `put_in` refuses only a second making
                None => panic!("the station's slot"),
            }
        })
    }
}

/// The link's address and lease (Wi-Fi up), or none (Wi-Fi down).
pub fn link(mac: [u8; 6], lease: Option<rp_net::dhcp::Lease>) {
    if STATIONS.is_some() {
        CHECK.with(|c| c.linked = lease.is_some());
    }
    R.with(|r| r.link(mac, lease));
}

/// A payload from the link into the stack. Never inlined: the stack's
/// frames are live only while it runs (rp-wifinet's measured rule).
#[inline(never)]
pub fn input(et: u16, p: &[u8], now: u64) {
    R.with(|r| r.input(et, p, now));
}

/// The stack's next packet into `pkt`: its link address, type, length.
#[inline(never)]
pub fn poll(now: u64, pkt: &mut [u8]) -> Option<([u8; 6], u16, usize)> {
    R.with(|r| r.poll(now, pkt))
}

/// Whether a station is wanted or playing.
#[must_use]
pub fn active() -> bool {
    R.with(|r| r.active())
}

/// Station `url` asked for, in place of any before.
///
/// # Errors
/// The URL can't be streamed.
pub fn open(url: &[u8]) -> Result<(), Why> {
    R.with(|r| r.open(url))
}

/// The station stopped.
pub fn close() {
    R.with(Station::close);
}

/// Where the station is.
#[must_use]
pub fn now() -> Now {
    R.with(|r| r.now())
}

/// The station's name and its last song title into `name` and `title`:
/// their lengths.
pub fn names(name: &mut [u8; 48], title: &mut [u8; TITLE_MAX]) -> (usize, usize) {
    R.with(|r| {
        let (n, t) = r.names();
        name[..n.len()].copy_from_slice(n);
        title[..t.len()].copy_from_slice(t);
        (n.len(), t.len())
    })
}

/// The station held (paused) or let go on.
pub fn hold(on: bool) {
    R.with(|r| r.hold(on));
}

/// The station's next sound into `out`: how much.
#[inline(never)]
pub fn read(out: &mut [u8]) -> usize {
    R.with(|r| r.read(out))
}

/// The station moved on (the Wi-Fi's pass, each time round).
#[inline(never)]
pub fn step(now: u64, draw: Option<&mut dyn FnMut() -> [u8; 32]>) {
    crate::ostls::tick(now);
    R.with(|r| r.step(now, draw));
    if STATIONS.is_some() {
        check(now);
    }
}

/// The device's stream check, unattended (`RP_TODAY_STATION_TEST`, test
/// images only): these stations, by spaces, 30 s each once Wi-Fi has an
/// address, their sound read and dropped (silent), and each one's times,
/// bytes and end written to the log. The saved network is joined as any
/// day (Wi-Fi turned on by the check).
const STATIONS: Option<&str> = option_env!("RP_TODAY_STATION_TEST");

/// A check's station: its place in [`STATIONS`], when it was asked for,
/// when its first sound came, the bytes so far.
struct Check {
    at: usize,
    asked: u64,
    first: Option<u64>,
    bytes: u32,
    linked: bool,
    /// Wi-Fi asked for.
    powered: bool,
}

/// Whether the check wants Wi-Fi turned on now (once, 8 s after start).
pub fn check_wants_wifi(now_ms: u64) -> bool {
    STATIONS.is_some()
        && now_ms > 8_000
        && CHECK.with(|c| !core::mem::replace(&mut c.powered, true))
}

static CHECK: rt::Global<Check> = rt::Global::new(Check {
    at: 0,
    asked: 0,
    first: None,
    bytes: 0,
    linked: false,
    powered: false,
});

#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
fn check(now: u64) {
    use core::fmt::Write as _;
    const EACH_MS: u64 = 30_000;
    let mut buf = [0u8; 512];
    CHECK.with(|c| {
        let Some(url) = STATIONS.and_then(|s| s.split(' ').nth(c.at)) else {
            return;
        };
        if !c.linked {
            return;
        }
        if c.asked == 0 {
            c.asked = now.max(1);
            let got = open(url.as_bytes());
            let _ = writeln!(
                rp_hal_x51v::devices::RunLog,
                "station check {}: {url} asked at {now} ms: {got:?}",
                c.at
            );
            return;
        }
        // (a pass's worth: four times a 320 kbit/s stream's rate)
        for _ in 0..8 {
            let n = read(&mut buf);
            if n == 0 {
                break;
            }
            c.bytes = c.bytes.saturating_add(n as u32);
            c.first.get_or_insert(now);
        }
        let state = self::now();
        let failed = matches!(state, Now::Failed(_));
        if failed || now.wrapping_sub(c.asked) > EACH_MS {
            let _ = writeln!(
                rp_hal_x51v::devices::RunLog,
                "station check {}: {} B, first sound after {:?} ms, in {} ms, ended {state:?}",
                c.at,
                c.bytes,
                c.first.map(|t| t - c.asked),
                now - c.asked
            );
            close();
            *c = Check {
                at: c.at + 1,
                asked: 0,
                first: None,
                bytes: 0,
                linked: true,
                powered: true,
            };
        }
    });
}
