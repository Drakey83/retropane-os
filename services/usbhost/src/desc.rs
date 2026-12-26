//! What a device says it is: its descriptors, read as a stranger's.
//!
//! Every length is checked against the bytes that came; a descriptor that
//! runs past them ends the reading there, and what was whole before it
//! stands. Only what this host can use is kept: HID and hub interfaces with
//! an interrupt IN endpoint.

/// The most interfaces used of one device.
pub const FACES: usize = 4;
/// HID's interface class.
pub const HID: u8 = 3;
/// A hub's.
pub const HUB: u8 = 9;

/// An interface this host can use.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Interface {
    /// Its number, for requests.
    pub number: u8,
    /// [`HID`] or [`HUB`].
    pub class: u8,
    /// HID: whether it knows the boot protocol.
    pub boot: bool,
    /// HID's boot protocol: 1 a keyboard, 2 a mouse.
    pub protocol: u8,
    /// Its interrupt IN endpoint's number.
    pub endpoint: u8,
    /// That endpoint's packet.
    pub packet: u8,
    /// That endpoint's interval, ms.
    pub interval: u8,
    /// Its report descriptor's length (0: none given).
    pub report: u16,
    /// The country its keys are printed for (0: not said).
    pub country: u8,
}

/// A configuration, as far as it is used.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Config {
    /// Its number, for SET_CONFIGURATION.
    pub value: u8,
    /// Its usable interfaces.
    pub faces: [Option<Interface>; FACES],
}

/// A device's start: its default endpoint's packet, if it makes sense.
#[must_use]
pub fn packet(device: &[u8]) -> Option<u8> {
    match *device {
        [n, 1, _, _, _, _, _, p, ..] if n >= 18 && matches!(p, 8 | 16 | 32 | 64) => Some(p),
        _ => None,
    }
}

/// A whole device descriptor's vendor and product.
#[must_use]
pub fn ids(device: &[u8]) -> Option<(u16, u16)> {
    let b = device.get(..18)?;
    packet(b)?;
    Some((
        u16::from_le_bytes([b[8], b[9]]),
        u16::from_le_bytes([b[10], b[11]]),
    ))
}

/// A configuration's whole length, from its first 9 bytes.
#[must_use]
pub fn total(head: &[u8]) -> Option<u16> {
    match *head {
        [n, 2, a, b, ..] if n >= 9 && head.len() >= 9 => {
            Some(u16::from_le_bytes([a, b])).filter(|t| *t >= 9)
        }
        _ => None,
    }
}

impl Config {
    /// Reads a configuration; `None` when it doesn't start as one.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Option<Self> {
        total(bytes)?;
        let mut c = Self {
            value: *bytes.get(5)?,
            ..Self::default()
        };
        let mut n = 0;
        // the interface being read, until its endpoint comes
        let mut now: Option<Interface> = None;
        let mut b = bytes;
        while let Some((&len, _)) = b.split_first() {
            let len = usize::from(len);
            // a length too short to step over would never end
            let Some(d) = b.get(..len).filter(|_| len >= 2) else {
                break;
            };
            b = &b[len..];
            match (d[1], d.len()) {
                (4, 9..) => {
                    // (another setting of an interface: the first is used)
                    now = (d[3] == 0 && matches!(d[5], HID | HUB)).then_some(Interface {
                        number: d[2],
                        class: d[5],
                        boot: d[6] == 1,
                        protocol: d[7],
                        ..Interface::default()
                    });
                }
                (0x21, 9..) => {
                    if let Some(i) = now.as_mut().filter(|i| i.class == HID) {
                        i.country = d[4];
                        i.report = d[6..]
                            .as_chunks::<3>()
                            .0
                            .iter()
                            .find(|r| r[0] == 0x22)
                            .map_or(0, |r| u16::from_le_bytes([r[1], r[2]]));
                    }
                }
                (5, 7..) => {
                    let size = u16::from_le_bytes([d[4], d[5]]) & 0x7FF;
                    let input = d[2] & 0x80 != 0 && d[2] & 0xF != 0 && d[3] & 3 == 3;
                    if input
                        && (1..=64).contains(&size)
                        && let Some(i) = now.take()
                        && let Some(slot) = c.faces.get_mut(n)
                    {
                        *slot = Some(Interface {
                            endpoint: d[2] & 0xF,
                            packet: size as u8,
                            interval: d[6].max(1),
                            ..i
                        });
                        n += 1;
                    }
                }
                _ => {}
            }
        }
        Some(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_drv_pxa_uhc::model::{Face, config};

    #[test]
    fn a_keyboard_with_media_keys_has_two_faces() {
        let b = config(&[Face(3, 1, 1, 1, 8, 10, 63), Face(3, 0, 0, 2, 5, 0, 40)]);
        let c = Config::read(&b).unwrap();
        assert_eq!(c.value, 1);
        let f = c.faces[0].unwrap();
        assert!(f.boot && f.protocol == 1 && f.report == 63 && f.endpoint == 1);
        let g = c.faces[1].unwrap();
        assert_eq!((g.number, g.boot, g.packet, g.interval), (1, false, 5, 1));
        assert_eq!(c.faces[2], None);
    }

    #[test]
    fn cut_or_lying_descriptors_give_only_what_was_whole() {
        let good = config(&[Face(3, 1, 1, 1, 8, 10, 63), Face(9, 0, 0, 2, 1, 255, 0)]);
        for n in 0..good.len() {
            let c = Config::read(&good[..n]);
            assert_eq!(c.is_some(), n >= 9, "{n}");
            let faces = c.map_or(0, |c| c.faces.iter().flatten().count());
            assert_eq!(faces, usize::from(n >= 34), "{n}");
        }
        // every byte turned to every value: never a panic, never an
        // endpoint or packet this host can't ask
        for i in 0..good.len() {
            for v in 0..=255u8 {
                let mut b = good.clone();
                b[i] = v;
                for f in Config::read(&b)
                    .iter()
                    .flat_map(|c| c.faces.iter().flatten())
                {
                    assert!((1..=64).contains(&f.packet) && (1..=15).contains(&f.endpoint));
                    assert!(f.interval > 0);
                }
            }
        }
        // more interfaces than are used
        let many = config(&[Face(3, 0, 0, 1, 8, 10, 9); 9]);
        assert!(
            Config::read(&many)
                .unwrap()
                .faces
                .iter()
                .all(Option::is_some)
        );
    }

    #[test]
    fn a_storage_stick_and_a_second_setting_are_passed_over() {
        let mut b = config(&[Face(8, 6, 80, 1, 64, 0, 0), Face(3, 0, 0, 2, 8, 10, 9)]);
        assert_eq!(Config::read(&b).unwrap().faces.iter().flatten().count(), 1);
        let at = b.len() - 7 - 9 - 9 + 3;
        b[at] = 1;
        assert_eq!(Config::read(&b).unwrap().faces.iter().flatten().count(), 0);
    }

    #[test]
    fn a_device_descriptor_must_make_sense() {
        let d = rp_drv_pxa_uhc::model::device(0, 8, 0x1234, 0xABCD);
        assert_eq!(packet(&d[..8]), Some(8));
        assert_eq!(ids(&d), Some((0x1234, 0xABCD)));
        assert_eq!(ids(&d[..17]), None);
        assert_eq!(packet(&d[..7]), None);
        for (i, v) in [(0, 17), (1, 2), (7, 0), (7, 9), (7, 255)] {
            let mut b = d.clone();
            b[i] = v;
            assert_eq!(packet(&b), None, "byte {i} = {v}");
        }
    }
}
