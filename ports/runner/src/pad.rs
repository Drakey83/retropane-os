//! R925: the game controller the OS handed over (`rp_bt::padover`), read
//! for the game (`rp_pad_read`). Its reports come on the radio's line: with
//! a headset's stream the headset's pump hands them here ([`tap`]); without
//! one the line is the controller's alone and is read when the game asks
//! ([`read`]). The state is kept whole (a report's every stick, trigger
//! and button), so a report lost can't leave a button held.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use rp_bt::padover::{Pad, State};
use rp_hal_pxa27x::global::Lend;
use rp_port::headset::Line;

use crate::btline::BtLine;

/// The controller's record.
static PAD: Lend<Pad> = Lend::new();
/// The line when no headset has it.
static LINE: Lend<BtLine> = Lend::new();
/// Its state as last reported (`None`: nothing yet, the controller at rest).
static NOW: Lend<Option<State>> = Lend::new();
/// Reports read, for the run's log.
pub static REPORTS: AtomicU32 = AtomicU32::new(0);
/// R934: packets read off the controller's own line, and those on its
/// link that weren't a report it reads (kit c716246f's second game read 0
/// reports this way, the first 10517 off the headset's line), with the
/// first such packet's head: the next run says which.
pub static LINE_PACKETS: AtomicU32 = AtomicU32::new(0);
static ON_LINK: AtomicU32 = AtomicU32::new(0);
static FIRST: Lend<[u8; 12]> = Lend::new();

/// The controller's record from the handover's bytes after a headset's
/// (`b`: the controller's 24); false if it isn't one.
pub fn take(b: &[u8]) -> bool {
    let Some(p) = Pad::from_bytes(b) else {
        return false;
    };
    PAD.put(p).is_ok() && NOW.put(None).is_ok()
}

/// With no headset: the radio's line adopted for the controller alone.
pub fn own_line() -> bool {
    BtLine::adopt().is_some_and(|l| LINE.put(l).is_ok())
}

/// A packet off the line: true if it was the controller's report (its
/// state kept).
pub fn tap(h4: &[u8]) -> bool {
    let Some(s) = PAD.with(|p| p.read(h4)).flatten() else {
        return false;
    };
    NOW.with(|n| *n = Some(s));
    REPORTS.fetch_add(1, Relaxed);
    true
}

/// R945: the controller's own line read between frames too (each time the
/// game reads its clock, at most every millisecond: `Sys::set_pad_drain`).
/// Read only when the game asked for the pad, once a frame, the radio's
/// line stood still between frames under flow control: today-0200's game
/// read 1169 reports in 105 s, 11 a second, while the OS read 93 a second
/// of the same controller, and Gordon moved on reports seconds old.
pub fn drain() {
    if PAD.with(|_| ()).is_some() {
        take_line();
    }
}

/// `rp_pad_read`'s answer: the line read first when it is the
/// controller's alone; `None` without a controller.
pub fn read() -> Option<rp_hal_cabi::Pad> {
    PAD.with(|_| ())?;
    take_line();
    let s = NOW.with(|n| *n).flatten().unwrap_or(State {
        axes: [128, 128, 128, 128, 0, 0],
        hat: 8,
        buttons: 0,
    });
    Some(rp_hal_cabi::Pad {
        axes: s.axes,
        hat: s.hat,
        reserved: 0,
        buttons: s.buttons,
    })
}

/// The packets waiting on the controller's own line, its reports kept.
fn take_line() {
    let mut buf = [0u8; 512];
    for _ in 0..32 {
        let n = LINE
            .with(|line| {
                let _ = line.free();
                line.packet(&mut buf)
            })
            .flatten();
        let Some(n) = n else { break };
        let p = &buf[..n.min(buf.len())];
        LINE_PACKETS.fetch_add(1, Relaxed);
        if !tap(p) && on_link(p) && ON_LINK.fetch_add(1, Relaxed) == 0 {
            let mut head = [0u8; 12];
            let k = p.len().min(12);
            head[..k].copy_from_slice(&p[..k]);
            let _ = FIRST.put(head);
        }
    }
}

/// Whether `p` is an ACL packet on the controller's link.
fn on_link(p: &[u8]) -> bool {
    let handle = PAD.with(|d| d.handle);
    matches!(p, [2, h0, h1, ..] if Some(u16::from_le_bytes([*h0, *h1]) & 0x0FFF) == handle)
}

/// The own line's count for the run's log (R934).
pub fn line_note(out: &mut dyn core::fmt::Write) {
    let Some(()) = LINE.with(|_| ()) else { return };
    let _ = write!(
        out,
        "pad: the own line: {} packets read, {} on the controller's link not taken",
        LINE_PACKETS.load(Relaxed),
        ON_LINK.load(Relaxed)
    );
    if let Some(h) = FIRST.with(|h| *h) {
        let _ = write!(out, " (the first began {h:02x?})");
    }
    let _ = writeln!(out);
}

/// The game's end: the controller's own line left as the OS takes it
/// back (sends finished, the radio awake, a packet half read finished).
pub fn leave() {
    LINE.with(|line| line.leave());
}
