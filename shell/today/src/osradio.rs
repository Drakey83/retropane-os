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

/// One connection's 16 KiB received: a second of a 128 kbit/s station
/// (the Wi-Fi's pass may come late by a loop's longest pass and the
/// stream plays on).
static R: rt::Global<Station<16384>> = rt::Global::new(Station::new());

/// The link's address and lease (Wi-Fi up), or none (Wi-Fi down).
pub fn link(mac: [u8; 6], lease: Option<rp_net::dhcp::Lease>) {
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
    R.with(|r| r.step(now, draw));
}
