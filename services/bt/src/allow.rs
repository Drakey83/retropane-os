//! The profile allowlist per transport (ADR-0033 R11), as data in one
//! place: a channel asking for a protocol a radio may not run is refused
//! at L2CAP's connection request, before any parser of that protocol sees
//! a byte (R6).
//!
//! Rule 0. Windows Mobile's stack opens a channel on any PSM an installed
//! profile registered (Dell shipped OBEX, serial ports and networking), so
//! a stranger in range reaches every one of those parsers. Ours runs only
//! what the owner allowed on each radio and refuses the rest by table.

/// Which radio a link is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Transport {
    /// The X51v's BRF6150: Bluetooth 1.2, PIN pairing only.
    BuiltIn,
    /// A USB dongle (secure pairing), when one is built (P-S6).
    Dongle,
}

/// L2CAP's protocol numbers (PSMs, the Bluetooth assigned numbers).
pub mod psm {
    /// Service discovery.
    pub const SDP: u16 = 0x0001;
    /// RFCOMM (HFP and HSP run over it; their server channels are checked
    /// by RFCOMM against the same allowlist).
    pub const RFCOMM: u16 = 0x0003;
    /// Networking (PAN), refused on the built-in radio.
    pub const BNEP: u16 = 0x000F;
    /// HID's control channel.
    pub const HID_CONTROL: u16 = 0x0011;
    /// HID's interrupt channel (the reports).
    pub const HID_INTERRUPT: u16 = 0x0013;
    /// AVRCP's control (AVCTP).
    pub const AVCTP: u16 = 0x0017;
    /// A2DP's signalling and media (AVDTP).
    pub const AVDTP: u16 = 0x0019;
}

/// The built-in radio's protocols: HID, A2DP, AVRCP, HFP and HSP, and SDP
/// as the lookup they need (the owner's fix 6).
const BUILT_IN: &[u16] = &[
    psm::SDP,
    psm::RFCOMM,
    psm::HID_CONTROL,
    psm::HID_INTERRUPT,
    psm::AVCTP,
    psm::AVDTP,
];

/// A dongle's: the same until each further profile is built and reviewed.
const DONGLE: &[u16] = BUILT_IN;

/// Whether file transfer (OBEX Object Push and File Transfer over RFCOMM,
/// R677) runs on `t`: a phone or PC paired, its session served. Not on the
/// built-in radio: ADR-0033 P3 (the owner's vote) keeps PIN pairing to
/// keyboards, mice and headsets, files and networking waiting for a
/// secure dongle (a pairing recorded nearby reveals every file the bond
/// carries). The stack's file session is transport-neutral, ready for
/// either.
#[must_use]
pub const fn files_allowed(t: Transport) -> bool {
    matches!(t, Transport::Dongle)
}

/// Whether a channel for `psm` may open on `t`.
#[must_use]
pub fn psm_allowed(t: Transport, psm: u16) -> bool {
    match t {
        Transport::BuiltIn => BUILT_IN,
        Transport::Dongle => DONGLE,
    }
    .contains(&psm)
}
