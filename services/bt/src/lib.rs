//! Bluetooth's host above HCI (Phase 9, ADR-0033): what the radio says
//! read whole and checked, and finding devices. No allocation and no I/O:
//! the caller frames H4 (`rp_drv_brf6150::Framer`) and sends what this
//! writes. Written from the Bluetooth 1.2 specification (Volume 2 Part E,
//! HCI); nothing copied.
//!
//! Rule 0, per part (vendor way; ours; why it wins):
//! - **Finding devices** ([`inquiry`]). Windows Mobile's stack runs one
//!   10.24 s inquiry and asks each device's name after it ends, so the
//!   list fills at the end. Ours asks for results with their signal
//!   strength (Bluetooth 1.2's inquiry mode 1), lists each device the
//!   moment it answers, nearest first, for 5.12 s (a discoverable device
//!   answers within the first 2.56 s in practice; another look is the
//!   app's Refresh), then asks names one at a time with each device's own
//!   page-scan mode and clock offset (a short page), and a name already
//!   known by its address is shown at once without asking.
//! - **Channels** ([`acl`], [`l2cap`], [`allow`]): reassembled in place
//!   into a fixed buffer, a frame longer than it refused at its first
//!   piece; a channel to a protocol the radio may not run refused at
//!   L2CAP's connection request by one table (ADR-0033 R11), where
//!   Windows Mobile opens any PSM an installed profile registered.
//! - **Links** ([`conn`]): only a bonded device, or the one being paired
//!   while pairing is open, connects; every link authenticated and
//!   encrypted before a channel opens; a unit key never kept; a PIN given
//!   only to the device being paired (ADR-0033 P3, R6). Windows Mobile
//!   takes any connection and keeps any key.
//! - **Service lookup** ([`sdp`]): one ServiceSearchAttribute request
//!   where Windows Mobile makes a search then a request per record; every
//!   data element's size checked against what's left, no recursion, a
//!   continuation of at most 16 bytes (SDP is where BlueBorne broke other
//!   stacks).
//! - **RFCOMM** ([`rfcomm`]): only for the headset profiles. Windows
//!   Mobile makes RFCOMM virtual COM ports any program may open (serial,
//!   dial-up, OBEX); ours has none: a channel opens only to a server
//!   channel registered for HFP or HSP, or one this side asked for,
//!   credit flow control always, a peer past its credits cut off, every
//!   FCS and every multiplexer command's length checked.
//! - **The headset's control** ([`hfp`]): HFP 1.7's HF indicators and
//!   the common battery extension read, so the headset's battery shows;
//!   no phone features claimed; a command line over 64 bytes thrown away
//!   whole.
//! - **A2DP's signalling** ([`avdtp`]): SBC agreed as a bitpool range
//!   with high quality (53) at the top, so the encoder steps down frame
//!   by frame while Wi-Fi shares the air, where a fixed bitpool either
//!   breaks up or stays low; 44.1 kHz only, no rate conversion.
//! - **A2DP's media** ([`a2dp`]): packets filled to the headset's channel
//!   size, the bitpool steered by the radio's own queue (down at once
//!   past two packets, back a step a second once clear) where a fixed
//!   bitpool stutters while Wi-Fi takes the air.
//! - **The headset's buttons and volume** ([`avrcp`]): its buttons as
//!   media keys, and AVRCP 1.4's absolute volume where it has it, so one
//!   volume (the headset's) where Windows Mobile's pass-through-only
//!   plug-in scaled the sound twice.
//! - **Events** ([`event`]): every length checked against the packet, an
//!   event this host doesn't use passed over, never a read past a buffer
//!   (the radio's bytes are input like any other: security first).

#![cfg_attr(not(test), no_std)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

pub mod a2dp;
pub mod acl;
pub mod airtime;
pub mod allow;
pub mod avdtp;
pub mod avrcp;
pub mod bonds;
pub mod coex;
pub mod conn;
pub mod event;
pub mod handover;
pub mod hfp;
pub mod hidp;
pub mod inquiry;
pub mod l2cap;
pub mod obex;
pub mod padover;
pub mod rfcomm;
pub mod room;
pub mod sco;
pub mod sdp;
pub mod share;
pub mod signal;
pub mod sink;

/// A device's address (BD_ADDR), in the order HCI carries it (least
/// significant byte first).
pub type Addr = [u8; 6];

/// HCI commands this host sends (opcodes, the specification's).
pub mod op {
    /// HCI_Inquiry.
    pub const INQUIRY: u16 = 0x0401;
    /// HCI_Inquiry_Cancel.
    pub const INQUIRY_CANCEL: u16 = 0x0402;
    /// HCI_Remote_Name_Request.
    pub const REMOTE_NAME: u16 = 0x0419;
    /// HCI_Remote_Name_Request_Cancel.
    pub const REMOTE_NAME_CANCEL: u16 = 0x041A;
    /// HCI_Write_Inquiry_Mode.
    pub const WRITE_INQUIRY_MODE: u16 = 0x0C45;
}

/// An HCI command packet for H4 (type byte, opcode, length, parameters)
/// in `out`: its length, or `None` without room or past 255 bytes.
#[must_use]
pub fn command(opcode: u16, params: &[u8], out: &mut [u8]) -> Option<usize> {
    let n = params.len();
    if n > 255 || out.len() < 4 + n {
        return None;
    }
    out[0] = 0x01;
    out[1..3].copy_from_slice(&opcode.to_le_bytes());
    out[3] = n as u8;
    out[4..4 + n].copy_from_slice(params);
    Some(4 + n)
}

#[cfg(test)]
mod tests;
