//! A game controller handed from the OS to Game Mode's game (R925: the
//! owner, 2026-12-20, "half life cant be controlled by my BT controller").
//!
//! Rule 0. Windows Mobile and Android keep the whole Bluetooth stack
//! running beside a game for its controller; Game Mode freezes the OS, so
//! until now a controller's reports reached no one under a game. Ours
//! hands the game the controller's link and a map of where each stick,
//! trigger, the D-pad and the buttons sit in its report, worked out by the
//! OS from the controller's own descriptor ([`Pad::from_fields`]): 24
//! bytes beside the headset's 40, no stack and no descriptor parser in the
//! game. The runner picks the controller's packets off the radio's line
//! ([`Pad::read`]) and the game gets whole states, so a report lost can't
//! leave a button held.

/// The record's bytes.
pub const LEN: usize = 24;
/// Its first byte.
const TAG: u8 = b'P';
/// A slot not in the report.
const NONE: u16 = 0xFFFF;

/// The slots, in the record's order: the left stick (X, Y), the right
/// stick (Z, Rz), the triggers (Rx, Ry), the hat and the first button.
pub mod slot {
    /// The left stick's across.
    pub const LX: usize = 0;
    /// The left stick's up and down.
    pub const LY: usize = 1;
    /// The right stick's across.
    pub const RX: usize = 2;
    /// The right stick's up and down.
    pub const RY: usize = 3;
    /// The left trigger's pull.
    pub const L2: usize = 4;
    /// The right trigger's pull.
    pub const R2: usize = 5;
    /// The D-pad (a hat: 0 up, clockwise in eighths, 8 and on released).
    pub const HAT: usize = 6;
    /// Button 1 (the rest follow it bit by bit).
    pub const BUTTON: usize = 7;
}

/// The generic-desktop usages of the axis slots, in slot order.
const AXES: [u16; 6] = [0x30, 0x31, 0x32, 0x35, 0x33, 0x34];

/// The controller as handed over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pad {
    /// The ACL link's handle.
    pub handle: u16,
    /// HID's interrupt channel, our end (where its reports come).
    pub cid: u16,
    /// The input report's ID (0: reports carry none).
    pub id: u8,
    /// The buttons in the report, from button 1.
    pub buttons: u8,
    /// Each slot's first bit after the ID (11 bits) and its size less one
    /// (5 bits); [`NONE`] where the report hasn't it.
    pub slots: [u16; 8],
}

/// A report's state, every axis 0-255 (128 the middle of a stick).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct State {
    /// LX, LY, RX, RY, L2, R2 ([`slot`]'s order).
    pub axes: [u8; 6],
    /// The hat: 0 up, clockwise in eighths; 8 released.
    pub hat: u8,
    /// Buttons held, button 1 bit 0.
    pub buttons: u32,
}

impl Pad {
    /// From a controller's input fields (`rp_hid::Field` read as
    /// `(id, page, usage, usage_max, at, size, count, array)`): the first
    /// input report with a stick. `None` if none has X and Y.
    #[must_use]
    pub fn from_fields(
        handle: u16,
        cid: u16,
        fields: &mut dyn Iterator<Item = (u8, u16, u16, u16, u16, u8, u8, bool)>,
    ) -> Option<Self> {
        let mut p = Self {
            handle,
            cid,
            id: 0,
            buttons: 0,
            slots: [NONE; 8],
        };
        let mut id = None;
        for (fid, page, usage, usage_max, at, size, count, array) in fields {
            if array || size == 0 || size > 32 || id.is_some_and(|i| i != fid) {
                continue;
            }
            let put = |s: &mut u16, bit: u32| {
                if *s == NONE && bit < 2048 {
                    *s = bit as u16 | u16::from(size - 1) << 11;
                }
            };
            for i in 0..u16::from(count) {
                let Some(u) = usage.checked_add(i).filter(|&u| u <= usage_max) else {
                    break;
                };
                let bit = u32::from(at) + u32::from(i) * u32::from(size);
                match (page, u) {
                    (1, 0x39) => put(&mut p.slots[slot::HAT], bit),
                    (1, _) => {
                        if let Some(k) = AXES.iter().position(|&a| a == u) {
                            put(&mut p.slots[k], bit);
                            if k <= slot::LY {
                                id = Some(fid);
                            }
                        }
                    }
                    (9, 1) if size == 1 => {
                        put(&mut p.slots[slot::BUTTON], bit);
                        p.buttons = (usage_max.min(32) as u8).min(count);
                    }
                    _ => {}
                }
            }
        }
        p.id = id?;
        (p.slots[slot::LX] != NONE && p.slots[slot::LY] != NONE).then_some(p)
    }

    /// The record's bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; LEN] {
        let mut b = [0u8; LEN];
        b[0] = TAG;
        b[1] = self.id;
        b[2..4].copy_from_slice(&self.handle.to_le_bytes());
        b[4..6].copy_from_slice(&self.cid.to_le_bytes());
        b[6] = self.buttons;
        for (k, s) in self.slots.iter().enumerate() {
            b[8 + 2 * k..10 + 2 * k].copy_from_slice(&s.to_le_bytes());
        }
        b
    }

    /// A record's bytes read back (`None`: not a controller's record).
    #[must_use]
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() != LEN || b[0] != TAG || b[6] > 32 {
            return None;
        }
        let w = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        let mut slots = [NONE; 8];
        for (k, s) in slots.iter_mut().enumerate() {
            *s = w(8 + 2 * k);
        }
        Some(Self {
            handle: w(2) & 0x0FFF,
            cid: w(4),
            id: b[1],
            buttons: b[6],
            slots,
        })
    }

    /// An H4 packet from the radio: the controller's state if it is one
    /// of its input reports (an ACL packet on its link and channel, HIDP's
    /// DATA INPUT, the report's ID), else `None`.
    #[must_use]
    pub fn read(&self, h4: &[u8]) -> Option<State> {
        // H4 ACL: type 2, handle and flags, length; L2CAP: length, CID
        let [2, h0, h1, _, _, _, _, c0, c1, hidp, rest @ ..] = h4 else {
            return None;
        };
        if u16::from_le_bytes([*h0, *h1]) & 0x0FFF != self.handle
            || u16::from_le_bytes([*c0, *c1]) != self.cid
            || *hidp != 0xA1
        {
            return None;
        }
        let data = if self.id == 0 {
            rest
        } else {
            match rest.split_first() {
                Some((&id, d)) if id == self.id => d,
                _ => return None,
            }
        };
        let get = |s: u16| -> Option<u32> {
            if s == NONE {
                return None;
            }
            let (at, size) = (u32::from(s & 0x7FF), u32::from(s >> 11) + 1);
            let mut v = 0u32;
            for i in 0..size {
                let bit = at + i;
                let byte = *data.get((bit / 8) as usize)?;
                v |= u32::from(byte >> (bit % 8) & 1) << i;
            }
            // to 0-255 from the field's own width
            Some(if size >= 8 {
                v >> (size - 8)
            } else {
                v << (8 - size)
            })
        };
        let mut st = State {
            axes: [128, 128, 128, 128, 0, 0],
            hat: 8,
            buttons: 0,
        };
        for k in 0..6 {
            if let Some(v) = get(self.slots[k]) {
                st.axes[k] = v as u8;
            }
        }
        let hs = self.slots[slot::HAT];
        if hs != NONE {
            let (at, size) = (u32::from(hs & 0x7FF), u32::from(hs >> 11) + 1);
            let mut v = 0u32;
            for i in 0..size {
                let bit = at + i;
                let byte = *data.get((bit / 8) as usize)?;
                v |= u32::from(byte >> (bit % 8) & 1) << i;
            }
            st.hat = if v < 8 { v as u8 } else { 8 };
        }
        let bs = self.slots[slot::BUTTON];
        if bs != NONE {
            let at = u32::from(bs & 0x7FF);
            for i in 0..u32::from(self.buttons) {
                let bit = at + i;
                let byte = *data.get((bit / 8) as usize)?;
                st.buttons |= u32::from(byte >> (bit % 8) & 1) << i;
            }
        }
        Some(st)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The PS4 controller's report 1 as its descriptor lays it out: X, Y,
    /// Z, Rz a byte each, the hat's 4 bits, 14 buttons, 6 bits of counter,
    /// Rx, Ry.
    fn ds4() -> Pad {
        let f = [
            (1u8, 1u16, 0x30u16, 0x30u16, 0u16, 8u8, 1u8, false),
            (1, 1, 0x31, 0x31, 8, 8, 1, false),
            (1, 1, 0x32, 0x32, 16, 8, 1, false),
            (1, 1, 0x35, 0x35, 24, 8, 1, false),
            (1, 1, 0x39, 0x39, 32, 4, 1, false),
            (1, 9, 1, 14, 36, 1, 14, false),
            (1, 0xFF00, 0x20, 0x20, 50, 6, 1, false),
            (1, 1, 0x33, 0x33, 56, 8, 1, false),
            (1, 1, 0x34, 0x34, 64, 8, 1, false),
        ];
        Pad::from_fields(0x0B, 0x41, &mut f.into_iter()).unwrap()
    }

    #[test]
    fn a_ps4_controller_s_report_reads_whole_after_the_round_trip() {
        let p = ds4();
        assert_eq!(Pad::from_bytes(&p.to_bytes()), Some(p));
        // LX 0 (left), LY 255 (down), RX 128, RY 64, hat 2 (right),
        // Cross (button 2) and R1 (button 6), L2 10, R2 250
        let report = [0, 255, 128, 64, 0x02 | 1 << 5, 1 << 1, 0, 10, 250];
        let mut h4 = vec![2, 0x0B, 0x20, 0, 0, 0, 0, 0x41, 0, 0xA1, 1];
        h4.extend_from_slice(&report);
        let s = p.read(&h4).unwrap();
        assert_eq!(s.axes, [0, 255, 128, 64, 10, 250]);
        assert_eq!(s.hat, 2);
        assert_eq!(s.buttons, 1 << 1 | 1 << 5);
    }

    #[test]
    fn another_link_channel_or_report_is_not_the_controller_s() {
        let p = ds4();
        let mut h4 = vec![
            2, 0x0C, 0x20, 0, 0, 0, 0, 0x41, 0, 0xA1, 1, 0, 0, 0, 0, 8, 0, 0, 0, 0,
        ];
        assert_eq!(p.read(&h4), None, "another link");
        h4[1] = 0x0B;
        h4[7] = 0x40;
        assert_eq!(p.read(&h4), None, "another channel");
        h4[7] = 0x41;
        h4[10] = 0x11;
        assert_eq!(p.read(&h4), None, "another report");
        h4[10] = 1;
        assert_eq!(p.read(&h4).map(|s| s.hat), Some(8), "released");
        assert_eq!(p.read(&h4[..12]), None, "cut short");
        assert_eq!(Pad::from_bytes(&[0; LEN]), None);
    }
}
