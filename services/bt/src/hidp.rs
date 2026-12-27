//! HIDP, Bluetooth HID's two L2CAP channels (HID Profile 1.0, 7.3-7.4):
//! input reports read from the interrupt channel, the control channel's
//! few messages written and read. The reports themselves go to `rp-hid`,
//! the one parser for USB and Bluetooth (ADR-0033 R1).
//!
//! Rule 0. A host that reads every message type on both channels opens
//! more parser than the keyboard needs. Ours takes input reports (DATA,
//! Input) on the interrupt channel only, at most `rp-hid`'s report length;
//! on the control channel only HANDSHAKE, and the unplug that ends a bond;
//! everything else is passed over unread. A keyboard whose descriptor
//! `rp-hid` refuses is switched to the boot protocol here (SET_PROTOCOL),
//! so it still types, where a stack that only reads descriptors gives up.

/// HIDP's message types (the header's top four bits).
pub mod msg {
    /// HANDSHAKE (its result in the low bits).
    pub const HANDSHAKE: u8 = 0x0;
    /// HID_CONTROL (the operation in the low bits).
    pub const CONTROL: u8 = 0x1;
    /// SET_PROTOCOL (the protocol in bit 0).
    pub const SET_PROTOCOL: u8 = 0x7;
    /// GET_REPORT.
    pub const GET_REPORT: u8 = 0x4;
    /// DATA (the report type in the low bits).
    pub const DATA: u8 = 0xA;
}

/// The DATA header of an input report (`0xA1`).
pub const INPUT: u8 = (msg::DATA << 4) | 1;
/// HID_CONTROL's virtual cable unplug: the device ends the bond.
pub const UNPLUG: u8 = 5;
/// The longest input report taken (the report ID included).
pub const MAX_REPORT: usize = 96;

/// A message read from a HID device.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Msg<'a> {
    /// An input report (its ID first when the device uses IDs).
    Report(&'a [u8]),
    /// A HANDSHAKE's result (0 successful).
    Handshake(u8),
    /// The device unplugged itself: forget its bond.
    Unplug,
    /// Anything else, passed over unread.
    Other,
}

/// Reads a message from the interrupt channel.
#[must_use]
pub fn interrupt(p: &[u8]) -> Msg<'_> {
    match p {
        [INPUT, r @ ..] if !r.is_empty() && r.len() <= MAX_REPORT => Msg::Report(r),
        _ => Msg::Other,
    }
}

/// Reads a message from the control channel.
#[must_use]
pub fn control(p: &[u8]) -> Msg<'_> {
    match p {
        [h] if h >> 4 == msg::HANDSHAKE => Msg::Handshake(h & 0xF),
        [h] if *h == (msg::CONTROL << 4) | UNPLUG => Msg::Unplug,
        _ => Msg::Other,
    }
}

/// GET_REPORT for feature report `id`, two bytes for the control channel
/// (report type 3: feature). A PS4 controller asked for its feature report
/// 0x02 switches to its full input report 0x11 (sticks, buttons, motion,
/// battery and the touchpad's fingers).
#[must_use]
pub const fn get_feature(id: u8) -> [u8; 2] {
    [(msg::GET_REPORT << 4) | 3, id]
}

/// SET_PROTOCOL: boot (`true`) or report protocol, one byte for the
/// control channel.
#[must_use]
pub const fn set_protocol(boot: bool) -> u8 {
    (msg::SET_PROTOCOL << 4) | if boot { 0 } else { 1 }
}
