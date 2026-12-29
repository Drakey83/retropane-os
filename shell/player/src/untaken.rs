//! A song the headset won't take, noticed (R856; 2026-12-18: 629 refused
//! STARTs played nothing and said nothing).
//!
//! **Rule 0.** Android and iOS leave a connected headset that takes no
//! sound silent, the player's bar running as if it played; Windows Mobile's
//! stack did the same. The textbook answer, falling back to the speaker by
//! itself, plays a song aloud in a room by surprise. Ours watches what the
//! radio is truly given: a song due with no block taken for [`SAY_MS`] is
//! said, once, with the choice; a block taken ends it. It watches the
//! result (blocks), not one cause (a refused START), so a START never
//! answered and a stream that opens and takes nothing are told as well.

/// Silence this long is said (ms). A headset woken from its rest starts in
/// 0.3 to 1.5 s (R763, R1021), so a slow start says nothing.
pub const SAY_MS: u32 = 3_000;

/// The watch on one song's way to the headset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Untaken {
    /// The song was due and untaken since this ms.
    since: Option<u32>,
    /// Said for this silence.
    said: bool,
    /// The song's blocks sent, as last seen.
    blocks: u32,
}

/// What changed in a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// Nothing to say.
    Nothing,
    /// The headset has taken no sound for [`SAY_MS`]: say so.
    Silent,
    /// It takes the song after all, or there is no song to take: the note
    /// comes down.
    Over,
}

impl Untaken {
    /// Nothing watched.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            since: None,
            said: false,
            blocks: 0,
        }
    }

    /// One pass at `now` ms: whether a song is due on a headset with no
    /// room for it, and the blocks sent to it so far, whoever sent them
    /// (the loop or the sound thread between two passes).
    pub fn pass(&mut self, now: u32, due: bool, blocks: u32) -> Told {
        let took = core::mem::replace(&mut self.blocks, blocks) != blocks;
        if !due || took {
            self.since = None;
            return if core::mem::take(&mut self.said) {
                Told::Over
            } else {
                Told::Nothing
            };
        }
        let since = *self.since.get_or_insert(now);
        if self.said || now.wrapping_sub(since) < SAY_MS {
            return Told::Nothing;
        }
        self.said = true;
        Told::Silent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Passes every 20 ms from `from` to `to`; what was told and when.
    fn run(u: &mut Untaken, from: u32, to: u32, due: bool, took: bool) -> Vec<(u32, Told)> {
        (from..to)
            .step_by(20)
            .map(|t| {
                let sent = u.blocks + u32::from(took);
                (t, u.pass(t, due, sent))
            })
            .filter(|(_, t)| *t != Told::Nothing)
            .collect()
    }

    #[test]
    fn three_seconds_of_silence_are_said_once() {
        let mut u = Untaken::new();
        // today-0164: START after START refused, a minute of it
        assert_eq!(
            run(&mut u, 1_000, 61_000, true, false),
            [(4_000, Told::Silent)]
        );
        // the headset takes it at last: the note goes, once
        assert_eq!(
            run(&mut u, 61_000, 62_000, true, true),
            [(61_000, Told::Over)]
        );
        // silent again later: said again
        assert_eq!(
            run(&mut u, 62_000, 66_000, true, false),
            [(65_000, Told::Silent)]
        );
    }

    #[test]
    fn a_slow_start_and_a_pause_say_nothing() {
        let mut u = Untaken::new();
        // 2.9 s to start, then playing
        assert_eq!(run(&mut u, 0, 2_900, true, false), []);
        assert_eq!(run(&mut u, 2_900, 9_000, true, true), []);
        // paused or stopped: nothing is due, however long
        assert_eq!(run(&mut u, 9_000, 60_000, false, false), []);
        // the wait starts afresh with the next song, never from before
        assert_eq!(run(&mut u, 60_000, 62_980, true, false), []);
    }

    #[test]
    fn stopped_while_it_is_said_takes_the_note_down() {
        let mut u = Untaken::new();
        assert_eq!(run(&mut u, 0, 5_000, true, false).len(), 1);
        assert_eq!(u.pass(5_000, false, 0), Told::Over);
        assert_eq!(u.pass(5_020, false, 0), Told::Nothing);
    }

    #[test]
    fn the_clock_may_wrap() {
        let mut u = Untaken::new();
        let start = u32::MAX - 1_000;
        assert_eq!(u.pass(start, true, 0), Told::Nothing);
        assert_eq!(u.pass(start.wrapping_add(2_999), true, 0), Told::Nothing);
        assert_eq!(u.pass(start.wrapping_add(3_000), true, 0), Told::Silent);
    }
}
