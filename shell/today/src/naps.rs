//! Who asked the OS's loop to wake (R659), counted for the run log. The
//! counts change nothing: each sleep is as long as it was.

/// The longest sleep of a still screen (ms): what has no interrupt of its
/// own (the minute, an alarm, the dock, a card, the pen's line should its
/// interrupt be missed) is looked at this often.
pub const MOST_MS: u32 = 50;

/// What a sleep's length was asked for by.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Who {
    /// Nothing: the look every [`MOST_MS`].
    Look,
    /// The pen or a finger down, or samples to read.
    Finger,
    /// A button held or changed.
    Button,
    /// A frame, a fade, the 2700G's work or a movement.
    Frame,
    /// Pictures and rows made ahead while still.
    Ahead,
    /// The sky's next step.
    Sky,
    /// A song or a chime.
    Sound,
    /// A question to the PC.
    Net,
    /// The radar's picture.
    Radar,
    /// A film.
    Film,
    /// The Bluetooth radio starting.
    Bluetooth,
    /// A USB device.
    Usb,
    /// A notice, the replay, the check-in.
    Other,
}

/// How many there are.
pub const N: usize = 13;
/// Their names in the log, in [`Who`]'s order.
pub const NAMES: [&str; N] = [
    "the look",
    "the finger",
    "a button",
    "a frame",
    "work ahead",
    "the sky",
    "sound",
    "the PC's answer",
    "the radar",
    "a film",
    "Bluetooth",
    "USB",
    "other",
];

/// The three that asked most since `was`, most first (the counts wrap).
#[must_use]
pub fn most(now: &[u32; N], was: &[u32; N]) -> [(usize, u32); 3] {
    let mut top = [(0, 0); 3];
    for (k, (a, b)) in now.iter().zip(was).enumerate() {
        let n = a.wrapping_sub(*b);
        if let Some(at) = top.iter().position(|t| n > t.1) {
            top[at..].rotate_right(1);
            top[at] = (k, n);
        }
    }
    top
}

/// `(ms, who)`, or `(by, whose)` if that is sooner.
#[must_use]
pub const fn sooner(at: (u32, Who), by: u32, whose: Who) -> (u32, Who) {
    if by < at.0 { (by, whose) } else { at }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sooner_wins_and_keeps_its_name() {
        let look = (MOST_MS, Who::Look);
        assert_eq!(sooner(look, 60_000, Who::Film), look);
        assert_eq!(sooner(look, MOST_MS, Who::Film), look);
        assert_eq!(sooner(look, 1, Who::Film), (1, Who::Film));
    }

    #[test]
    fn the_three_that_ask_most_are_named_most_first() {
        let was = [u32::MAX; N];
        let mut now = was;
        now[Who::Net as usize] = now[Who::Net as usize].wrapping_add(900);
        now[Who::Look as usize] = now[Who::Look as usize].wrapping_add(20);
        now[Who::Sky as usize] = now[Who::Sky as usize].wrapping_add(300);
        let top = most(&now, &was);
        assert_eq!(
            top.map(|t| (NAMES[t.0], t.1)),
            [("the PC's answer", 900), ("the sky", 300), ("the look", 20)]
        );
        assert_eq!(Who::Other as usize, N - 1);
    }
}
