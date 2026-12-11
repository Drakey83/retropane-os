//! IPv4 above the link (ROADMAP Phase 6, the TCP/IP line): ARP, IPv4,
//! ICMP echo, UDP and a DHCP client, each a pure function or a machine
//! with no I/O (the caller sends what it says), no allocation, every
//! parser bounds-checked (docs/security.md: a network frame is untrusted
//! input).
//!
//! The link is anything that carries an ethertype and a payload between
//! six-byte addresses: Wi-Fi's data frames (`rp_wlan::ccmp::snap`), the
//! dock's relay later.
//!
//! Rule 0 (Windows Mobile; ours; why it wins):
//! - DHCP: CE's client runs the four-message exchange on every join and
//!   probes the address with ARP for a second or more before using it.
//!   Ours asks Rapid Commit (RFC 4039: two messages where the server
//!   offers it), asks for the last lease straight away on a rejoin
//!   (RFC 2131 §3.2's INIT-REBOOT: one round trip), and announces the
//!   address by gratuitous ARP rather than waiting on a probe (RFC 5227
//!   §2.3, the conflict defended as it comes): online in one or two
//!   round trips instead of four plus a second.
//! - ARP: a small cache with each entry's age, refreshed by any frame the
//!   neighbour sends us, so a busy link never asks again.
//! - Checksums: one routine over words, the pseudo-header folded in
//!   (RFC 1071), no copy.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod arp;
pub mod check;
pub mod dhcp;
pub mod dns;
pub mod ip;
pub mod ip6;
pub mod mdns;
pub mod nd;
pub mod ping;
pub mod stack;
pub mod tcp;

/// An IPv4 address.
pub type Ip = [u8; 4];
/// A link address (six bytes).
pub type Mac = [u8; 6];

/// The ethertypes this layer speaks.
pub mod ethertype {
    /// IPv4.
    pub const IPV4: u16 = 0x0800;
    /// ARP.
    pub const ARP: u16 = 0x0806;
    /// IPv6.
    pub const IPV6: u16 = 0x86DD;
}

/// RFC 1071's sum of `data` (16-bit words, big-endian, an odd byte padded)
/// added to `start`, not yet folded or complemented.
#[must_use]
pub fn sum(start: u32, data: &[u8]) -> u32 {
    let mut s = start;
    let (words, rest) = data.as_chunks::<2>();
    for &p in words {
        s += u32::from(u16::from_be_bytes(p));
    }
    if let [b] = rest {
        s += u32::from(*b) << 8;
    }
    s
}

/// The sum folded to 16 bits and complemented: the checksum to write (or
/// 0 when checking a block that holds its own).
#[must_use]
pub fn fold(mut s: u32) -> u16 {
    while s > 0xFFFF {
        s = (s & 0xFFFF) + (s >> 16);
    }
    !(s as u16)
}

#[cfg(test)]
mod tests;
