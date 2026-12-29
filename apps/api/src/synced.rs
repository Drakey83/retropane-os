//! How the records stand with LegacySync's PC, as the OS answers its app
//! (R940; `CARDSYNC`): one small record, written and read here.
//!
//! Iterate, don't imitate (rule 0): ActiveSync's page said "Connected" or
//! "Not connected" and left why to the user; phones say "Last synced" and
//! no more. Ours says which part is missing (no network, the PC, a radio
//! station holding the one connection), and what waits, by kind.

/// Where the connection to the PC stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Stage {
    /// The records aren't read yet.
    #[default]
    Reading,
    /// No PC was ever met.
    NoPc,
    /// There, over the dock.
    Dock,
    /// There, on this Wi-Fi.
    Home,
    /// There, over the internet.
    Far,
    /// Being looked for.
    Looking,
    /// Looked for and not found.
    Lost,
    /// A radio station has the one connection.
    Radio,
    /// No Wi-Fi, and not in the dock.
    NoNet,
    /// Syncs only when asked, and isn't asked.
    Asked,
}

impl Stage {
    const ALL: [Self; 10] = [
        Self::Reading,
        Self::NoPc,
        Self::Dock,
        Self::Home,
        Self::Far,
        Self::Looking,
        Self::Lost,
        Self::Radio,
        Self::NoNet,
        Self::Asked,
    ];

    /// The PC is there.
    #[must_use]
    pub const fn here(self) -> bool {
        matches!(self, Self::Dock | Self::Home | Self::Far)
    }
}

/// What the OS knows of the connection, from which [`stage`] is told.
#[derive(Clone, Copy, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // facts, each its own
pub struct Facts {
    /// The PC's address is kept.
    pub met: bool,
    /// The PC answers, and by which way.
    pub way: Option<Way>,
    /// Something that isn't LegacySync has the connection.
    pub taken: bool,
    /// Wi-Fi has an address, or the dock's cable is up.
    pub net: bool,
    /// The PC was looked for last and didn't answer.
    pub missed: bool,
    /// It syncs only when asked, and nobody asked.
    pub waits: bool,
}

/// The way to the PC.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// The dock's cable.
    Dock,
    /// The home network.
    Home,
    /// The internet.
    Far,
}

/// The stage those facts make: the first thing in the way is the one said.
#[must_use]
pub const fn stage(f: &Facts) -> Stage {
    match f.way {
        Some(Way::Dock) => Stage::Dock,
        Some(Way::Home) => Stage::Home,
        Some(Way::Far) => Stage::Far,
        None if !f.met => Stage::NoPc,
        None if f.taken => Stage::Radio,
        None if !f.net => Stage::NoNet,
        None if f.waits => Stage::Asked,
        None if f.missed => Stage::Lost,
        None => Stage::Looking,
    }
}

/// The PC's name, at most.
pub const NAME: usize = 24;
/// The record's length.
pub const LEN: usize = 35 + NAME;

/// The answer to `CARDSYNC`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Synced {
    /// Where it stands.
    pub stage: Stage,
    /// The PC is known to have everything.
    pub sure: bool,
    /// What waits for the PC, by kind (appointments, contacts, tasks,
    /// notes); `None`: not known (not met since the start).
    pub waiting: Option<[u16; 4]>,
    /// What the last sync brought, and took.
    pub came: [u16; 4],
    /// See [`Self::came`].
    pub went: [u16; 4],
    /// When both were last the same: the day and its minute.
    pub at: Option<(i32, u16)>,
    /// The PC's name (none from an older LegacySync).
    pub name: crate::Text<NAME>,
}

impl Synced {
    /// It as bytes.
    #[must_use]
    pub fn record(&self) -> [u8; LEN] {
        let mut b = [0; LEN];
        b[0] = self.stage as u8;
        b[1] = u8::from(self.sure)
            | u8::from(self.waiting.is_some()) << 1
            | u8::from(self.at.is_some()) << 2;
        let (day, minute) = self.at.unwrap_or((0, 0));
        b[2..6].copy_from_slice(&day.to_le_bytes());
        b[6..8].copy_from_slice(&minute.to_le_bytes());
        let sets = [self.waiting.unwrap_or([0; 4]), self.came, self.went];
        for (o, n) in b[8..32]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(sets.as_flattened())
        {
            o.copy_from_slice(&n.to_le_bytes());
        }
        let name = self.name.get();
        b[32] = name.len() as u8;
        b[33..33 + name.len()].copy_from_slice(name);
        b
    }

    /// The record's bytes read; `None`: not one.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let b: &[u8; LEN] = b.get(..LEN)?.try_into().ok()?;
        let stage = *Stage::ALL.get(usize::from(b[0]))?;
        let mut sets = [[0u16; 4]; 3];
        for (n, o) in sets
            .as_flattened_mut()
            .iter_mut()
            .zip(b[8..32].as_chunks::<2>().0)
        {
            *n = u16::from_le_bytes(*o);
        }
        let day = i32::from_le_bytes([b[2], b[3], b[4], b[5]]);
        let minute = u16::from_le_bytes([b[6], b[7]]);
        Some(Self {
            stage,
            sure: b[1] & 1 != 0,
            waiting: (b[1] & 2 != 0).then_some(sets[0]),
            came: sets[1],
            went: sets[2],
            at: (b[1] & 4 != 0).then_some((day, minute)),
            name: crate::Text::of(b[33..].get(..usize::from(b[32]))?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_reads_back_as_written_and_junk_is_none() {
        for (k, &stage) in Stage::ALL.iter().enumerate() {
            assert_eq!(stage as usize, k);
            let s = Synced {
                stage,
                sure: k % 2 == 0,
                waiting: (k % 3 == 0).then_some([1, 2, 300, 65535]),
                came: [k as u16, 0, 7, 0],
                went: [0, 9, 0, 1],
                at: (k % 4 == 1).then_some((20_800, 641)),
                name: crate::Text::of(b"DESKTOP-PC"),
            };
            assert_eq!(Synced::of(&s.record()), Some(s));
        }
        assert_eq!(Synced::of(b"-"), None);
        assert_eq!(Synced::of(&[0xFF; LEN]), None);
        let mut long = Synced::default().record();
        long[32] = 200;
        assert_eq!(Synced::of(&long), None);
    }

    #[test]
    fn the_first_thing_in_the_way_is_the_one_said() {
        let f = Facts {
            met: true,
            net: true,
            ..Facts::default()
        };
        assert_eq!(stage(&f), Stage::Looking);
        assert_eq!(stage(&Facts { missed: true, ..f }), Stage::Lost);
        // a station playing is never "your PC can't be found"
        let radio = Facts {
            missed: true,
            taken: true,
            ..f
        };
        assert_eq!(stage(&radio), Stage::Radio);
        assert_eq!(stage(&Facts { net: false, ..f }), Stage::NoNet);
        assert_eq!(stage(&Facts { met: false, ..f }), Stage::NoPc);
        let there = Facts {
            way: Some(Way::Dock),
            waits: true,
            ..f
        };
        assert_eq!(stage(&there), Stage::Dock);
    }
}
