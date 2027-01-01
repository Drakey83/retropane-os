//! Whether a start may use the battery's savings, by what the card says of
//! the starts before it (R659, ADR-0031).
//!
//! Rule 0: a PC's "safe mode" waits for a person to hold a key. Here a start
//! leaves its mark on the card before the first saving comes on and takes it
//! away after [`PROVEN_MS`]; the next start that finds the mark knows, with
//! nobody asked, that the last one did not get that far.

/// The mark, five bytes ([`Kept::bytes`]).
pub const PATH: &str = "RetroPane/savings.bin";
/// Any file of this name turns all of them off.
pub const OFF_PATH: &str = "RetroPane/no-savings.txt";
/// How long a start runs with them before it counts as good.
pub const PROVEN_MS: u64 = if option_env!("RP_SAVINGS_TEST").is_some() {
    10_000
} else {
    120_000
};
/// Spoiled starts in a row after which this kit no longer tries.
const TRIES: u8 = 2;

/// What the card keeps: whether a start is under way with them, how many were
/// spoiled in a row, and by which kit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    trying: bool,
    spoiled: u8,
    kit: u32,
}

/// Why this run is as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// On, once `Kept` is on the card.
    On(Kept),
    /// Off: the last start did not get through its first minutes with them.
    /// `Kept` goes to the card at once.
    Spoiled(Kept),
    /// Off for as long as this kit is loaded: it happened [`TRIES`] times.
    GivenUp,
    /// Off by the card's [`OFF_PATH`].
    Asked,
}

impl Kept {
    /// As written.
    #[must_use]
    pub const fn bytes(self) -> [u8; 5] {
        let k = self.kit.to_le_bytes();
        [
            self.spoiled << 1 | self.trying as u8,
            k[0],
            k[1],
            k[2],
            k[3],
        ]
    }

    /// Once the start has proven itself.
    #[must_use]
    pub const fn good(self) -> Self {
        Self {
            trying: false,
            spoiled: 0,
            kit: self.kit,
        }
    }
}

/// The start's answer: `read` bytes of `kept` were there, `off` the card's
/// file, `kit` this one's number. Another kit's mark says nothing of this one.
#[must_use]
pub fn start(read: Option<usize>, kept: [u8; 5], off: bool, kit: u32) -> Start {
    if off {
        return Start::Asked;
    }
    let was = u32::from_le_bytes([kept[1], kept[2], kept[3], kept[4]]);
    let (trying, spoiled) = if read == Some(5) && was == kit {
        (kept[0] & 1 != 0, kept[0] >> 1)
    } else {
        (false, 0)
    };
    if trying {
        return Start::Spoiled(Kept {
            trying: false,
            spoiled: spoiled.saturating_add(1).min(TRIES),
            kit,
        });
    }
    if spoiled >= TRIES {
        return Start::GivenUp;
    }
    Start::On(Kept {
        trying: true,
        spoiled,
        kit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIT: u32 = 0x1234_5678;

    fn on(k: [u8; 5]) -> Kept {
        match start(Some(5), k, false, KIT) {
            Start::On(k) => k,
            s => panic!("{s:?}"),
        }
    }

    #[test]
    fn a_good_start_leaves_no_trace() {
        let Start::On(k) = start(None, [0; 5], false, KIT) else {
            panic!("the first start of a kit");
        };
        assert_eq!(on(k.good().bytes()), k, "and so on, start after start");
    }

    #[test]
    fn a_spoiled_start_is_off_once_and_the_second_for_good() {
        let first = on([0; 5]);
        let Start::Spoiled(k) = start(Some(5), first.bytes(), false, KIT) else {
            panic!("the mark was still there");
        };
        // (a restart of the run without them changes nothing)
        let again = on(k.bytes());
        assert_eq!(on(again.good().bytes()), first, "a good one forgets it");
        let Start::Spoiled(k) = start(Some(5), again.bytes(), false, KIT) else {
            panic!("the second");
        };
        assert_eq!(start(Some(5), k.bytes(), false, KIT), Start::GivenUp);
        assert_eq!(start(Some(5), k.bytes(), false, KIT), Start::GivenUp);
        // another kit tries again
        assert!(matches!(
            start(Some(5), k.bytes(), false, KIT + 1),
            Start::On(_)
        ));
    }

    #[test]
    fn the_card_s_file_wins_and_a_torn_mark_is_none() {
        let k = on([0; 5]);
        assert_eq!(start(Some(5), k.bytes(), true, KIT), Start::Asked);
        assert!(matches!(
            start(Some(3), k.bytes(), false, KIT),
            Start::On(_)
        ));
    }
}
