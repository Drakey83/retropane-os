//! A game controller handed from the OS to Game Mode's game (R925:
//! 2026-12-20).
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
                // R938: its full report (the OS asks for it, for the
                // touchpad): the basic report's nine bytes after two more
                Some((&FULL, d)) if self.id == 1 => d.get(2..11)?,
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

/// A PS4 controller's full input report's ID (Sony's layout).
pub const FULL: u8 = 0x11;

/// R937/R945: a PS4 controller's report interval (ms) once its full
/// reports flow. Linux's hid-playstation sets 4 ms (250 a second) for a
/// game pad alone; here the controller shares the radio with a headset's
/// sound (today-0188: sound better with the controller off, at 64
/// reports a second), and the screen moves at 60 fps: 16 ms is one report
/// a frame, the pointer's every step drawn, the air no busier than the
/// basic report's that the headset already shared with.
pub const RATE_MS: u8 = 16;

/// How often (ms) a PS4 controller is asked to report while a headset's
/// sound shares the radio, by how many of the radio's pieces one report
/// takes (`parts`), in a game or in the OS.
///
/// today-0244 (the X51v, 2026-12-24): each full report came in 4 pieces of
/// 27 bytes (one-slot packets), and the controller, sending as fast as it
/// was polled, always had the next one waiting: about 130 exchanges a
/// second beside the headset's 49, the headset up to 1,007 ms behind at its
/// lowest level; before the controller joined, the same song's link kept up.
/// Linux asks 4 ms whatever else is on the air. Ours spends a budget of
/// exchanges, not reports: about 130 cost the headset 6 of the 52 pieces a
/// second it had, and its lowest level needs 49. Under music 31 a second
/// when a report is one piece (as many reports as got through in today-0244,
/// none left waiting), 64 when it is four; in a game, where a stick is felt
/// at once, 62 and 125.
#[must_use]
pub const fn beside_sound_ms(parts: u8, game: bool) -> u8 {
    match (game, parts) {
        (false, 0 | 1) => 32,
        (false, _) => 62,
        (true, 0..=2) => RATE_MS,
        (true, _) => 2 * RATE_MS,
    }
}

/// The packet types asked for on a controller's link beside a headset: up
/// to three slots (DM1, DH1, DM3, DH3), so a full report of 83 bytes is one
/// packet, not four of 27.
pub const REPORT_PACKETS: u16 = 0x0C18;

/// The output report that sets it, as sent on HIDP's interrupt channel:
/// DATA|OUTPUT (0xA2), report 0x11, the hardware byte (HID 0x80, CRC
/// 0x40, the interval below), nothing else marked valid (the light and
/// motors left as they are), and the CRC-32 of all before it, the 0xA2
/// included (Linux's `dualshock4_output_report_bt`, 78 bytes after the
/// header).
#[must_use]
pub fn rate_report(ms: u8) -> [u8; 79] {
    let mut r = [0u8; 79];
    (r[0], r[1], r[2]) = (0xA2, FULL, 0xC0 | ms.min(62));
    let mut c = !0u32;
    for &b in &r[..75] {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(c & 1));
        }
    }
    r[75..].copy_from_slice(&(!c).to_le_bytes());
    r
}

/// R938: whether `r` (a HID report, its ID first) is a PS4 controller's
/// full report 0x11: its basic report's nine bytes from byte 3 (read as
/// report 1 by its descriptor), the touchpad's two fingers from byte 37.
#[must_use]
pub fn is_full(r: &[u8]) -> bool {
    r.len() >= 45 && r[0] == FULL
}

/// A full report's touchpad finger `i` (0, 1): four bytes from byte 37 a
/// finger, bit 7 of the first set when lifted, then 12-bit x and y.
fn finger(r: &[u8], i: usize) -> Option<(i32, i32)> {
    let b = r.get(37 + 4 * i..41 + 4 * i)?;
    (b[0] & 0x80 == 0).then(|| {
        (
            i32::from(b[1]) | i32::from(b[2] & 0x0F) << 8,
            i32::from(b[2] >> 4) | i32::from(b[3]) << 4,
        )
    })
}

/// R938: the touchpad as the OS's mouse. One finger moves the pointer
/// (its counts eased to the screen: slow strokes fine, fast ones far), two
/// scroll (the wheel), the pad's click is the left button: as a mouse's
/// report, into the shell's one pointer path. A finger put
/// down or a finger more or less never jumps the pointer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Touch {
    last: Option<(i32, i32)>,
    two: bool,
    rem: (i32, i32),
    roll: i32,
    click: bool,
}

/// Counts of the touchpad's travel (1920 across) a wheel step takes.
const ROLL: i32 = 48;

impl Touch {
    /// Nothing touched yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last: None,
            two: false,
            rem: (0, 0),
            roll: 0,
            click: false,
        }
    }

    /// A full report ([`is_full`]) and the pad's click: the pointer's
    /// motion, wheel and buttons when anything changed.
    #[inline(never)]
    pub fn step(&mut self, r: &[u8], click: bool) -> Option<(i32, i32, i32, u32)> {
        let f = [finger(r, 0), finger(r, 1)];
        let two = f[1].is_some();
        let at = f[0].or(f[1]);
        let (mut dx, mut dy, mut wheel) = (0, 0, 0);
        if let (Some((x, y)), Some((lx, ly))) = (at, self.last)
            && two == self.two
        {
            let (mx, my) = (x - lx, y - ly);
            if two {
                self.roll += my;
                wheel = self.roll / ROLL;
                self.roll %= ROLL;
            } else {
                // a mouse's counts: the pad's are finer (1920 across), so
                // two make one, the odd one kept; the shell's pointer eases
                // them (slow fine, fast far) as it does a mouse's
                let (ax, ay) = (mx + self.rem.0, my + self.rem.1);
                (dx, dy) = (ax / 2, ay / 2);
                self.rem = (ax % 2, ay % 2);
            }
        } else {
            (self.rem, self.roll) = ((0, 0), 0);
        }
        (self.last, self.two) = (at, two);
        let changed = click != self.click;
        self.click = click;
        (changed || dx != 0 || dy != 0 || wheel != 0).then_some((dx, dy, wheel, u32::from(click)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The PS4 controller's report 1 as its descriptor lays it out: X, Y,
    /// Z, Rz a byte each, the hat's 4 bits, 14 buttons, 6 bits of counter,
    /// Rx, Ry.
    /// R938: the full report (asked for by the OS for the touchpad) reads
    /// as the basic one in a game, and its fingers move the pointer.
    #[test]
    fn the_controllers_pace_is_set_by_a_report_its_crc_checks() {
        let r = super::rate_report(super::RATE_MS);
        assert_eq!((r[0], r[1], r[2]), (0xA2, 0x11, 0xC0 | 16));
        assert!(r[3..75].iter().all(|&b| b == 0), "nothing else changed");
        // the CRC-32 (IEEE) of the 75 bytes before it, as zlib makes it
        assert_eq!(u32::from_le_bytes(r[75..].try_into().unwrap()), 0x4628_DFCC);
        assert_eq!(super::rate_report(200)[2], 0xC0 | 62, "62 ms at most");
    }

    /// today-0244's four pieces a report, one piece, and worse than any
    /// log: the exchanges a second stay in the budget.
    #[test]
    fn the_controller_beside_a_headset_keeps_to_a_budget_of_the_air() {
        for (parts, music, game) in [(0, 32, 16), (1, 32, 16), (4, 62, 32), (255, 62, 32)] {
            assert_eq!(beside_sound_ms(parts, false), music);
            assert_eq!(beside_sound_ms(parts, true), game);
        }
        for parts in 1..=4u32 {
            let a = 1000 / u32::from(beside_sound_ms(parts as u8, false)) * parts;
            let b = 1000 / u32::from(beside_sound_ms(parts as u8, true)) * parts;
            assert!(a <= 64 && b <= 125, "{parts}: {a}, {b}");
        }
    }

    #[test]
    fn the_full_report_plays_and_its_touchpad_points() {
        let p = ds4();
        let mut r = vec![0u8; 78];
        r[0] = FULL;
        r[3..12].copy_from_slice(&[0, 255, 128, 64, 0x02 | 1 << 5, 1 << 1, 0, 10, 250]);
        r[37] = 0x80;
        r[41] = 0x80;
        let mut h4 = vec![2, 0x0B, 0x20, 0, 0, 0, 0, 0x41, 0, 0xA1];
        h4.extend_from_slice(&r);
        let s = p.read(&h4).unwrap();
        assert_eq!(
            (s.axes, s.hat, s.buttons),
            ([0, 255, 128, 64, 10, 250], 2, 1 << 1 | 1 << 5)
        );
        assert!(is_full(&r));
        assert_eq!([finger(&r, 0), finger(&r, 1)], [None, None]);
        let put = |r: &mut [u8], i: usize, x: i32, y: i32| {
            let at = 37 + 4 * i;
            r[at] = 0;
            r[at + 1] = x as u8;
            r[at + 2] = (x >> 8) as u8 & 0x0F | (y as u8 & 0x0F) << 4;
            r[at + 3] = (y >> 4) as u8;
        };
        put(&mut r, 0, 1000, 500);
        assert_eq!([finger(&r, 0), finger(&r, 1)], [Some((1000, 500)), None]);
        let mut t = Touch::default();
        // put down: no jump
        assert_eq!(
            {
                put(&mut r, 0, 1000, 500);
                r[41] = 0x80;
                t.step(&r, false)
            },
            None
        );
        // half the counts, the odd one kept for the next
        assert_eq!(
            {
                put(&mut r, 0, 1009, 500);
                r[41] = 0x80;
                t.step(&r, false)
            },
            Some((4, 0, 0, 0))
        );
        assert_eq!(
            {
                put(&mut r, 0, 1110, 439);
                r[41] = 0x80;
                t.step(&r, false)
            },
            Some((51, -30, 0, 0))
        );
        // lifted and put down elsewhere: no jump
        assert_eq!(
            {
                r[37] = 0x80;
                r[41] = 0x80;
                t.step(&r, false)
            },
            None
        );
        assert_eq!(
            {
                put(&mut r, 0, 10, 10);
                r[41] = 0x80;
                t.step(&r, false)
            },
            None
        );
        // the click alone is the left button, down and up
        assert_eq!(
            {
                put(&mut r, 0, 10, 10);
                r[41] = 0x80;
                t.step(&r, true)
            },
            Some((0, 0, 0, 1))
        );
        assert_eq!(
            {
                put(&mut r, 0, 10, 10);
                r[41] = 0x80;
                t.step(&r, false)
            },
            Some((0, 0, 0, 0))
        );
        // two fingers: the wheel, the pointer still; a finger more no jump
        assert_eq!(
            {
                put(&mut r, 0, 10, 10);
                put(&mut r, 1, 300, 10);
                t.step(&r, false)
            },
            None
        );
        assert_eq!(
            {
                put(&mut r, 0, 10, 106);
                put(&mut r, 1, 300, 106);
                t.step(&r, false)
            },
            Some((0, 0, 2, 0))
        );
        assert_eq!(
            {
                put(&mut r, 0, 10, 120);
                r[41] = 0x80;
                t.step(&r, false)
            },
            None
        );
        // too short a report, or another one, is not full
        assert!(!is_full(&r[..44]));
        r[0] = 1;
        assert!(!is_full(&r));
    }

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
        h4[10] = 0x12;
        assert_eq!(p.read(&h4), None, "another report");
        h4[10] = 1;
        assert_eq!(p.read(&h4).map(|s| s.hat), Some(8), "released");
        assert_eq!(p.read(&h4[..12]), None, "cut short");
        assert_eq!(Pad::from_bytes(&[0; LEN]), None);
    }
}
