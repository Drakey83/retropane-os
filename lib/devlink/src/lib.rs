//! LegacySync's secured link to the X51v (docs/legacysync/device-link.md,
//! ADR-0028): the frames ([`frame`]), the handshakes and session keys
//! ([`noise`]), the code both screens show at the first meeting
//! ([`pairing`]) and the X51v's kept list of PCs ([`partners`]), the same
//! code at both ends. No I/O, no allocation, no
//! random numbers of its own: the caller brings the bytes and the fresh
//! keys (ADR-0029's generator on the device, Windows' on the PC).
//!
//! Rule 0. ActiveSync checked a PC by a four-digit PIN sent over the cable
//! and spoke in the clear; a TLS link would carry certificates and a
//! megabyte of code to prove what two keys can. Ours is Noise: three small
//! messages the first time, two after that, each side proven to the other
//! before a byte of data moves, a fresh key every session, and a frame
//! opened in the buffer it arrived in.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod frame;
pub mod noise;
pub mod pairing;
pub mod partners;

/// What is not ours, not whole, or not genuine: the session is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bad;

/// The handshake's prologue: the protocol and its version. Both ends mix it
/// in, so another protocol's handshake, or another version's, fails.
pub const PROLOGUE: &[u8] = b"RPS1 LegacySync 1";

#[cfg(test)]
mod tests;
