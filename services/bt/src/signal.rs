//! The connected link's signal strength, as a percent for the Bluetooth
//! hero (the owner, 2026-12-11: "i want it to have the BT symbo and then
//! some way of showing the percentage ... i said the bluetooth symbol and
//! the signal strenght percentage").
//!
//! What others do: Windows Mobile 5's Bluetooth Manager and Windows,
//! Android and iOS show nothing of a connected device's signal (Android's
//! settings show its battery where the device reports one); a few PC
//! stacks (Widcomm's Bluetooth Neighborhood) drew a link-quality bar from
//! one Read RSSI each time the window opened. HCI gives two numbers, both
//! in Bluetooth 1.2, the TI BRF6150's version: Read RSSI (0x1405), the
//! received strength relative to the Golden Receive Power Range (0 inside
//! it, about -56 to -30 dBm; negative: that many dB under its floor), and
//! Get Link Quality (0x1403), 0 to 255, the chip's own measure.
//!
//! Ours: both asked in turn once a second while a link is up and the radio
//! is otherwise quiet (no search, no pairing: one command in flight, as
//! the BRF6150 grants one credit), so the hero is live without touching the
//! sound's timing. The RSSI is smoothed (an average over about four reads,
//! in quarter dB: a hand or a turn of the head swings a read by 6 dB) and
//! mapped to a percent from the golden floor (100) down to 30 dB under it,
//! about the receiver's sensitivity (0). Where the chip refuses Read RSSI
//! the link quality stands in. A change is told only when the percent
//! moves by 3 or more (or reaches 0 or 100), so the hero redraws a few
//! times a minute, not each read. The raw numbers are logged for the
//! mapping's check on the X51v (quality audit).

use crate::command;

/// HCI_Read_RSSI.
pub const READ_RSSI: u16 = 0x1405;
/// HCI_Get_Link_Quality.
pub const LINK_QUALITY: u16 = 0x1403;
/// A read each this often (ms), the two in turn.
pub const EVERY_MS: u32 = 1000;
/// A reply waited for this long (ms) before the next read is allowed.
const WAIT_MS: u32 = 500;
/// The dB under the golden range's floor that reads as 0%.
const FLOOR_DB: i32 = 30;

/// The reads' state for one link.
#[derive(Clone, Copy, Debug, Default)]
pub struct Signal {
    /// The link read (its ACL handle).
    handle: Option<u16>,
    /// The last read sent: its opcode and when.
    asked: Option<(u16, u32)>,
    /// When the last read was sent.
    last: u32,
    /// The next read is the link quality's.
    quality_next: bool,
    /// The smoothed RSSI, quarter dB (relative to the golden range).
    rssi_q: Option<i32>,
    /// The last link quality.
    quality: Option<u8>,
    /// Read RSSI refused by the chip: the link quality stands in.
    no_rssi: bool,
    /// The percent last told.
    told: Option<u8>,
}

/// What a reply gave.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Read {
    /// The raw RSSI (dB from the golden range), if this was its reply.
    pub rssi: Option<i8>,
    /// The raw link quality, if this was its reply.
    pub quality: Option<u8>,
    /// The percent, when it changed enough to tell.
    pub percent: Option<u8>,
}

impl Signal {
    /// Nothing read.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            handle: None,
            asked: None,
            last: 0,
            quality_next: false,
            rssi_q: None,
            quality: None,
            no_rssi: false,
            told: None,
        }
    }

    /// The link to read (`None`: none up): a new link starts afresh.
    pub fn link(&mut self, handle: Option<u16>) {
        if self.handle != handle {
            *self = Self {
                handle,
                ..Self::new()
            };
        }
    }

    /// The percent now, if a read came.
    #[must_use]
    pub fn percent(&self) -> Option<u8> {
        match (self.no_rssi, self.rssi_q, self.quality) {
            (false, Some(q), _) => Some(rssi_percent(q)),
            (_, _, Some(lq)) => Some((u16::from(lq) * 100 / 255) as u8),
            _ => None,
        }
    }

    /// The next read to send, if one is due and the radio is `quiet`
    /// (nothing else waiting on a reply): its length in `out`.
    pub fn next(&mut self, now: u32, quiet: bool, out: &mut [u8]) -> Option<usize> {
        let h = self.handle?;
        if !quiet {
            return None;
        }
        if let Some((_, at)) = self.asked {
            if now.wrapping_sub(at) < WAIT_MS {
                return None;
            }
            self.asked = None;
        }
        if now.wrapping_sub(self.last) < EVERY_MS / 2 && self.last != 0 {
            return None;
        }
        let op = if self.quality_next || self.no_rssi {
            LINK_QUALITY
        } else {
            READ_RSSI
        };
        self.quality_next = !self.quality_next;
        self.asked = Some((op, now));
        self.last = now.max(1);
        command(op, &h.to_le_bytes(), out)
    }

    /// A Command Complete: `op` and its parameters after the opcode. Not
    /// ours (or not this link's): `None`.
    pub fn on_complete(&mut self, op: u16, r: &[u8]) -> Option<Read> {
        if op != READ_RSSI && op != LINK_QUALITY {
            return None;
        }
        let h = self.handle?;
        self.asked = None;
        let &[status, lo, hi, v, ..] = r else {
            if op == READ_RSSI {
                self.no_rssi = true;
            }
            return None;
        };
        if status != 0 || u16::from_le_bytes([lo, hi]) & 0x0FFF != h & 0x0FFF {
            if op == READ_RSSI && status != 0 {
                self.no_rssi = true;
            }
            return None;
        }
        let mut read = Read {
            rssi: None,
            quality: None,
            percent: None,
        };
        if op == READ_RSSI {
            let db = i32::from(v as i8);
            read.rssi = Some(v as i8);
            // an average over about four reads, in quarter dB
            self.rssi_q = Some(match self.rssi_q {
                Some(q) => q + (db * 4 - q) / 4,
                None => db * 4,
            });
        } else {
            read.quality = Some(v);
            self.quality = Some(v);
        }
        if let Some(p) = self.percent() {
            let moved = self
                .told
                .is_none_or(|t| p.abs_diff(t) >= 3 || (p != t && (p == 0 || p == 100)));
            if moved {
                self.told = Some(p);
                read.percent = Some(p);
            }
        }
        Some(read)
    }
}

/// The percent for a smoothed RSSI `q` (quarter dB from the golden
/// range): 100 at or above its floor, 0 at [`FLOOR_DB`] under it.
#[must_use]
pub fn rssi_percent(q: i32) -> u8 {
    let under = (-q).clamp(0, FLOOR_DB * 4);
    (100 - under * 100 / (FLOOR_DB * 4)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn complete(s: &mut Signal, op: u16, v: u8) -> Option<Read> {
        s.on_complete(op, &[0, 0x0B, 0x00, v])
    }

    #[test]
    fn reads_only_with_a_link_and_a_quiet_radio_and_in_turn() {
        let mut s = Signal::new();
        let mut b = [0u8; 8];
        assert_eq!(s.next(1000, true, &mut b), None, "no link");
        s.link(Some(0x0B));
        assert_eq!(s.next(1000, false, &mut b), None, "the radio busy");
        assert_eq!(s.next(1000, true, &mut b), Some(6));
        assert_eq!(
            b[..6],
            [0x01, 0x05, 0x14, 2, 0x0B, 0x00],
            "Read RSSI, the handle"
        );
        assert_eq!(s.next(1100, true, &mut b), None, "its reply waited for");
        assert!(complete(&mut s, READ_RSSI, 0xFA).is_some());
        assert_eq!(
            s.next(1200, true, &mut b),
            None,
            "half a second between reads"
        );
        assert_eq!(s.next(1500, true, &mut b), Some(6));
        assert_eq!(
            u16::from_le_bytes([b[1], b[2]]),
            LINK_QUALITY,
            "the other in turn"
        );
        // a reply lost: the next read after the wait
        assert_eq!(s.next(1900, true, &mut b), None);
        assert_eq!(s.next(2001, true, &mut b), Some(6));
        assert_eq!(u16::from_le_bytes([b[1], b[2]]), READ_RSSI);
    }

    #[test]
    fn the_percent_runs_from_the_golden_floor_down_thirty_db() {
        assert_eq!(rssi_percent(0), 100);
        assert_eq!(rssi_percent(5 * 4), 100, "above the range: full");
        assert_eq!(rssi_percent(-15 * 4), 50);
        assert_eq!(rssi_percent(-30 * 4), 0);
        assert_eq!(rssi_percent(-80 * 4), 0);
        // monotonic all the way
        for q in -130..10 {
            assert!(rssi_percent(q) <= rssi_percent(q + 1), "{q}");
        }
    }

    #[test]
    fn told_once_then_only_on_a_real_move_and_smoothed() {
        let mut s = Signal::new();
        s.link(Some(0x0B));
        let r = complete(&mut s, READ_RSSI, (-6i8) as u8).unwrap();
        assert_eq!(r.rssi, Some(-6));
        assert_eq!(r.percent, Some(80), "the first read told");
        let r = complete(&mut s, READ_RSSI, (-7i8) as u8).unwrap();
        assert_eq!(r.percent, None, "a dB's jitter not told");
        // one bad read moves the average a quarter of the way only
        let r = complete(&mut s, READ_RSSI, (-26i8) as u8).unwrap();
        assert!(s.percent().unwrap() > 60, "{:?}", s.percent());
        assert!(r.percent.is_some(), "a real move told");
        // the link quality alone doesn't change the percent while RSSI reads
        let r = complete(&mut s, LINK_QUALITY, 10).unwrap();
        assert_eq!(r.quality, Some(10));
        assert_eq!(r.percent, None);
    }

    #[test]
    fn rssi_refused_the_link_quality_stands_in() {
        let mut s = Signal::new();
        s.link(Some(0x0B));
        let mut b = [0u8; 8];
        let _ = s.next(1000, true, &mut b);
        // status 0x01: unknown command
        assert!(s.on_complete(READ_RSSI, &[0x01, 0x0B, 0x00, 0]).is_none());
        let _ = s.next(2000, true, &mut b);
        assert_eq!(u16::from_le_bytes([b[1], b[2]]), LINK_QUALITY);
        let _ = s.next(3000, true, &mut b);
        assert_eq!(
            u16::from_le_bytes([b[1], b[2]]),
            LINK_QUALITY,
            "only it from now"
        );
        let r = complete(&mut s, LINK_QUALITY, 255).unwrap();
        assert_eq!(r.percent, Some(100));
    }

    #[test]
    fn another_links_reply_or_another_command_is_not_ours() {
        let mut s = Signal::new();
        s.link(Some(0x0B));
        assert!(s.on_complete(0x0C03, &[0]).is_none());
        assert!(s.on_complete(READ_RSSI, &[0, 0x0C, 0x00, 0]).is_none());
        assert_eq!(s.percent(), None);
        // a new link starts afresh
        let _ = complete(&mut s, READ_RSSI, 0);
        assert_eq!(s.percent(), Some(100));
        s.link(Some(0x0C));
        assert_eq!(s.percent(), None);
        s.link(None);
        let mut b = [0u8; 8];
        assert_eq!(s.next(9000, true, &mut b), None);
    }
}
