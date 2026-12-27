//! HCI events read (H4's event packets: `04`, code, length, parameters).

use crate::Addr;

/// Event codes read.
pub mod code {
    /// Inquiry Complete.
    pub const INQUIRY_COMPLETE: u8 = 0x01;
    /// Inquiry Result (no signal strength).
    pub const INQUIRY_RESULT: u8 = 0x02;
    /// Remote Name Request Complete.
    pub const REMOTE_NAME: u8 = 0x07;
    /// Command Complete.
    pub const COMMAND_COMPLETE: u8 = 0x0E;
    /// Command Status.
    pub const COMMAND_STATUS: u8 = 0x0F;
    /// Inquiry Result with RSSI (Bluetooth 1.2).
    pub const INQUIRY_RESULT_RSSI: u8 = 0x22;
}

/// One device's answer to an inquiry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Found {
    /// Its address.
    pub addr: Addr,
    /// Page scan repetition mode (R0-R2), for asking its name.
    pub scan_mode: u8,
    /// Class of Device (major service classes, major and minor class).
    pub class: u32,
    /// Clock offset (bits 14-0) for a short page.
    pub clock: u16,
    /// Signal strength in dBm, where the result carried it.
    pub rssi: Option<i8>,
}

/// An event this host uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event<'a> {
    /// Inquiry Complete: its status.
    InquiryComplete(u8),
    /// An inquiry's results (read each with [`Event::found`]).
    Results {
        /// With RSSI (Bluetooth 1.2's event) or without.
        rssi: bool,
        /// How many.
        n: u8,
        /// The results' bytes.
        data: &'a [u8],
    },
    /// Remote Name Request Complete: status, address, the name's bytes up
    /// to its first zero (as the device sent them, not yet checked).
    Name(u8, Addr, &'a [u8]),
    /// Command Complete: commands the radio will take, opcode, return
    /// parameters.
    Complete(u8, u16, &'a [u8]),
    /// Command Status: status, commands it will take, opcode.
    Status(u8, u8, u16),
    /// Another event, whole (its code).
    Other(u8),
}

/// Bytes of one result, either event: address 6, page scan repetition
/// mode 1, reserved 2 (or reserved 1 and RSSI 1 at the end), class 3,
/// clock offset 2.
const RESULT: usize = 14;

/// Reads an H4 event packet (the `04` type byte first). `None` unless it
/// is one whole event: its length the packet's, each part inside it.
#[must_use]
pub fn parse(p: &[u8]) -> Option<Event<'_>> {
    let (&[4, ev, len], d) = p.split_first_chunk::<3>()? else {
        return None;
    };
    if d.len() != usize::from(len) {
        return None;
    }
    Some(match ev {
        code::INQUIRY_COMPLETE => Event::InquiryComplete(*d.first()?),
        code::INQUIRY_RESULT | code::INQUIRY_RESULT_RSSI => {
            let (&n, data) = d.split_first()?;
            if data.len() != usize::from(n) * RESULT {
                return None;
            }
            Event::Results {
                rssi: ev == code::INQUIRY_RESULT_RSSI,
                n,
                data,
            }
        }
        code::REMOTE_NAME => {
            // status, address, the name's 248 bytes (what came, up to its
            // first zero)
            let (&status, r) = d.split_first()?;
            let (addr, name) = r.split_first_chunk::<6>()?;
            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            Event::Name(status, *addr, &name[..end])
        }
        code::COMMAND_COMPLETE => {
            let (&[credit, lo, hi], r) = d.split_first_chunk::<3>()?;
            Event::Complete(credit, u16::from_le_bytes([lo, hi]), r)
        }
        code::COMMAND_STATUS => {
            let [status, credit, lo, hi] = *d else {
                return None;
            };
            Event::Status(status, credit, u16::from_le_bytes([lo, hi]))
        }
        other => Event::Other(other),
    })
}

impl Event<'_> {
    /// Result `i` of a [`Event::Results`] (none past `n`, or another event).
    #[must_use]
    pub fn found(&self, i: u8) -> Option<Found> {
        let Event::Results { rssi, n, data } = *self else {
            return None;
        };
        if i >= n {
            return None;
        }
        // the specification lays each field for all results in turn
        // (every address, then every mode, ...): field f of result i is at
        // f's start plus i times its size
        let (n, i) = (usize::from(n), usize::from(i));
        let addr: Addr = data.get(6 * i..6 * i + 6)?.try_into().ok()?;
        let mut at = 6 * n;
        let scan_mode = *data.get(at + i)?;
        at += n;
        at += if rssi { n } else { 2 * n };
        let c = data.get(at + 3 * i..at + 3 * i + 3)?;
        let class = u32::from_le_bytes([c[0], c[1], c[2], 0]);
        at += 3 * n;
        let k = data.get(at + 2 * i..at + 2 * i + 2)?;
        let clock = u16::from_le_bytes([k[0], k[1]]);
        at += 2 * n;
        let rssi = if rssi {
            Some(i8::from_le_bytes([*data.get(at + i)?]))
        } else {
            None
        };
        Some(Found {
            addr,
            scan_mode,
            class,
            clock,
            rssi,
        })
    }
}
