//! The infrared link (R740, docs/hw/serial.md "Infrared"): two devices
//! facing each other, a stream of bytes between them, OBEX on top.
//!
//! Written from the Infrared Data Association's published layers (IrLAP,
//! IrLMP, Tiny TP), as facts. Bytes and milliseconds in, bytes out: no
//! register is touched here, so both ends run against each other on the PC.
//!
//! **Rule 0.** The usual stack (Windows Mobile's, Linux's old one) is four
//! layers of queues, timers and copies for any number of connections. A beam
//! is one connection, so ours keeps one frame each way and no queue:
//! - what goes next is *asked for* when the line is ours ([`Upper::next`]),
//!   so nothing waits in a buffer and nothing is copied twice;
//! - escapes and the check sum are made as the bytes leave ([`Station::wire`]);
//! - the first search asks one question every listener answers at once, and
//!   shares the answers out over six slots only when that found nobody;
//! - one frame a turn, of 2,048 bytes: a second one in flight would win
//!   about 7% while the parts rest 10 ms a turn (worked out from the test's
//!   line), less once that rest is measured and cut; it would cost 2 KiB
//!   more and a resend window.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod frame;
pub mod link;
pub mod mux;
pub mod port;
pub mod push;
pub mod qos;

pub use link::{Down, Station, Upper};
pub use mux::{App, Closed, Mux};
pub use push::{Beam, Push, Source, Told};

/// Whether `ms` have passed from `since` to `now` (which may have wrapped).
pub(crate) const fn passed(now: u32, since: u32, ms: u32) -> bool {
    now.wrapping_sub(since) >= ms
}

#[cfg(test)]
mod tests;
