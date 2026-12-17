//! What LegacySync keeps the same on the X51v and this PC (R786, ADR-0028):
//! each kind of thing between its place there and its folder here, both
//! ways.
//!
//! ActiveSync compared dates against its own record, asked the owner about
//! every item changed on both sides ("unresolved items"), and a wrong clock
//! or a new card could delete the wrong side. Ours remembers each side as it
//! last left it, so clocks are never compared with each other; what changed
//! on both sides is kept twice, named, unless the owner chose a side; a
//! card that comes back empty deletes nothing; and whatever a sync takes
//! away is kept on the PC first.

pub mod backup;
mod files;
pub mod live;
#[cfg(test)]
mod live_tests;
mod organizer;
#[cfg(test)]
mod organizer_tests;
#[cfg(test)]
mod tests;

pub use files::{Folder, Item, Report, Side, sync};
pub use organizer::{East, Only, Organizer, View, organizer};

/// A kind of thing kept the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    /// Appointments.
    Calendar,
    /// People.
    Contacts,
    /// Things to do.
    Tasks,
    /// Notes.
    Notes,
    /// Pictures.
    Pictures,
    /// Songs.
    Music,
    /// Screen recordings, made videos.
    Recordings,
    /// Documents.
    Files,
}

impl Sort {
    /// All, in the window's order.
    pub const ALL: [Self; 8] = [
        Self::Calendar,
        Self::Contacts,
        Self::Tasks,
        Self::Notes,
        Self::Pictures,
        Self::Music,
        Self::Recordings,
        Self::Files,
    ];

    /// Its name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Calendar => "Calendar",
            Self::Contacts => "Contacts",
            Self::Tasks => "Tasks",
            Self::Notes => "Notes",
            Self::Pictures => "Pictures",
            Self::Music => "Music",
            Self::Recordings => "Recordings",
            Self::Files => "Files",
        }
    }

    /// The ending of its files, if it is the organizer's.
    #[must_use]
    pub const fn ending(self) -> Option<&'static str> {
        match self {
            Self::Calendar | Self::Tasks => Some(".ics"),
            Self::Contacts => Some(".vcf"),
            Self::Notes => Some(".md"),
            _ => None,
        }
    }

    /// Its folder on the card, if it is files there.
    #[must_use]
    pub const fn on_card(self) -> Option<&'static str> {
        match self {
            Self::Pictures => Some("Pictures"),
            Self::Music => Some("Music"),
            Self::Files => Some("Documents"),
            _ => None,
        }
    }
}

/// What both sides having changed means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Both {
    /// Each kept, the X51v's under a name of its own.
    #[default]
    Keep,
    /// The X51v's wins.
    X51v,
    /// The PC's wins.
    Pc,
}

/// How a kind stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum How {
    /// Never done yet.
    #[default]
    Never,
    /// To come in this round.
    Waiting,
    /// Being done: this many of that many.
    Doing(usize, usize),
    /// The same on both, as of this time (s since 1970); what came and went.
    Same {
        /// When.
        at: u64,
        /// New or changed here from the X51v.
        came: usize,
        /// New or changed on the X51v from here.
        went: usize,
    },
    /// It couldn't be: why.
    No(String),
    /// The owner doesn't want it.
    Off,
}
