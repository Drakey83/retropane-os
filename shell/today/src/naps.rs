//! Who asked the OS's loop to wake (R659), counted for the run log, and how
//! long a ping to the PC may keep it from sleeping.
//!
//! Kit 21 on the X51v (today-0291, 2026-12-26), off the dock with a station
//! playing: 4,200 of 4,300 wakes a minute were asked by the PC's answer. The
//! port still read as open with the cable's PC gone, so a ping was always
//! out, and any question out had the loop look each millisecond.

/// The longest sleep of a still screen (ms): what has no interrupt of its
/// own (the minute, an alarm, the dock, a card, the pen's line should its
/// interrupt be missed) is looked at this often.
pub const MOST_MS: u32 = 50;

/// The same once nothing has happened for [`LONG_AFTER_MS`] and no radio,
/// song or PC is there to answer: four looks a second in place of twenty.
/// Each look was a whole pass of the loop, 3 to 4 ms of the processor at full
/// power, 8 to 10% of a still screen's time (kit 22.1 on the X51v,
/// today-0303). The pen, the buttons and both card slots have interrupts of
/// their own and end any sleep at once.
pub const LONG_MS: u32 = 250;
/// No touch, no button and no frame this long (ms).
pub const LONG_AFTER_MS: u32 = 2_000;

/// How long a still screen may be left alone: `idle` ms since the last touch
/// or button, `quiet` ms since a frame was wanted, `busy`: something that is
/// looked at for answers is on.
#[must_use]
pub const fn look_ms(idle: u32, quiet: u32, busy: bool) -> u32 {
    if busy || idle < LONG_AFTER_MS || quiet < LONG_AFTER_MS {
        MOST_MS
    } else {
        LONG_MS
    }
}

/// Whether the sleep now begun is a still screen's, the one the voltage may
/// be low in: the look every [`LONG_MS`] (`most`), asked for by nothing else
/// (`who`), and with no moment of the desktop's ahead (`due`: a stopwatch
/// draws each second, and never at the low voltage).
#[must_use]
pub const fn rests(most: u32, who: Who, due: bool) -> bool {
    most == LONG_MS && matches!(who, Who::Look) && !due
}

/// What a sleep's length was asked for by.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Who {
    /// Nothing: the look every [`look_ms`].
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
    /// A notice, the replay, the check-in, a stopwatch's second.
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

/// A ping is watched closely this long (ms): a relay that is there answers
/// well inside it, so its link is as quick as ever.
pub const PING_QUICK_MS: u64 = 20;

/// Whether the port must be looked at each millisecond: a question or its
/// answer under way. A `ping` with nothing `heard` after [`PING_QUICK_MS`],
/// sent or stuck in a port with nobody on it, has no one to be quick for: a
/// late answer waits in the port, and the loop's own look ([`MOST_MS`]) is
/// far inside the two seconds it is given.
#[must_use]
pub const fn net_quick(waiting: bool, ping: bool, heard: bool, ms: u64) -> bool {
    waiting && (!ping || heard || ms < PING_QUICK_MS)
}

/// Nothing drawn this long (ms): the screen follows nothing of the song.
pub const QUIET_MS: u32 = 100;

/// The speaker's ring refilled this lately (ms since it was full, by what
/// is left in it): after a whole look asleep more than 24 of its 32 parts
/// are still there, so the loop tops it up as before and the sound thread
/// is never needed.
pub const RIDE_MS: u32 = 116;

/// Whether the loop may leave a song to the speaker's ring for a whole look
/// ([`MOST_MS`]): `unfed` ms since the ring was full, `quiet` ms since a
/// frame was wanted. Never with Music in front: its lyrics and meters are
/// as quick as they were.
///
/// Found 2026-12-26 (`cargo xtask emu-still`): the song asked for a wake
/// every 4 ms, so with one playing the 2700G's memory never slept, over any
/// app or the standby clock.
#[must_use]
pub const fn song_rides(unfed: u32, quiet: u32, music_in_front: bool) -> bool {
    !music_in_front && quiet >= QUIET_MS && unfed <= RIDE_MS
}

/// `(ms, who)`, or `(by, whose)` if that is sooner.
#[must_use]
pub const fn sooner(at: (u32, Who), by: u32, whose: Who) -> (u32, Who) {
    if by < at.0 { (by, whose) } else { at }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link;

    #[test]
    fn only_a_ping_long_unanswered_lets_the_loop_sleep() {
        assert!(!net_quick(false, false, false, 900), "nothing asked");
        assert!(net_quick(true, false, false, 900), "a question");
        assert!(net_quick(true, true, true, 900), "an answer coming in");
        assert!(net_quick(true, true, false, PING_QUICK_MS - 1));
        assert!(!net_quick(true, true, false, PING_QUICK_MS));
    }

    /// The low voltage and a stopwatch's drawing never meet (R1146): however
    /// long nothing is touched or drawn, no sleep is a still screen's while a
    /// second is to come; stopped, the next one is.
    #[test]
    fn a_screen_with_a_running_stopwatch_never_rests() {
        for since in 0..20_000 {
            let most = look_ms(100_000, since, false);
            for due in [1, 200, LONG_MS, 600, 1_000] {
                let (_, who) = sooner((most, Who::Look), due, Who::Other);
                assert!(!rests(most, who, true), "{since} {due}");
            }
        }
        assert!(rests(
            look_ms(100_000, LONG_AFTER_MS, false),
            Who::Look,
            false
        ));
    }

    /// A minute of an open port, by the loop's own rule, with a relay there
    /// from `there` that answers in `after` ms: the wakes, and the ms from
    /// the first answered ping to its answer seen.
    fn minute(there: u64, after: u64) -> (u32, Option<u64>) {
        let (mut heard, mut asked) = (link::Heard::new(), None::<u64>);
        let (mut now, mut wakes, mut up) = (0u64, 0, None);
        while now < 60_000 {
            wakes += 1;
            if let Some(at) = asked {
                if at >= there && now >= at + after {
                    heard.answered(now);
                    up = up.or(Some(now - at));
                    asked = None;
                } else if now - at > link::PING_TIMEOUT_MS {
                    heard.lost(now);
                    asked = None;
                }
            }
            if asked.is_none() && heard.ping_due(now, false) {
                asked = Some(now);
            }
            let quick = asked.is_some_and(|at| net_quick(true, true, false, now - at));
            now += if quick { 1 } else { u64::from(MOST_MS) };
        }
        (wakes, up)
    }

    /// Kit 21 looked each millisecond for as long as a ping was out: about
    /// 60,000 wakes here.
    #[test]
    fn a_port_with_nobody_on_it_leaves_the_loop_asleep() {
        let (wakes, up) = minute(u64::MAX, 0);
        assert!(wakes < 60 * 35, "{wakes} in a minute");
        assert_eq!(up, None);
        // a relay that is there is heard as soon as before, a slow one a look
        // later
        assert_eq!(minute(0, 3).1, Some(3));
        assert_eq!(minute(30_000, 3).1, Some(3));
        let slow = minute(0, 200).1.expect("heard");
        assert!(slow <= 200 + u64::from(MOST_MS), "{slow} ms");
    }

    /// A song from its first note, the loop looking as often as the rule
    /// says: the ring never falls to where the sound thread steps in, stays
    /// as full as the lyrics count on once it has caught up, and the loop
    /// wakes some 20 times a second, not 250.
    #[test]
    fn a_song_leaves_the_loop_asleep_and_its_ring_stays_full() {
        use rp_player::speaker::{LOW, PARTS, PRE, TOP_UP, share};
        const PART_US: u64 = 23_220;
        let (mut made, mut us, mut wakes, mut caught) = (PRE as u64, 0u64, 0u32, false);
        while us < 60_000_000 {
            let left = (made - us / PART_US) as usize;
            assert!(left > LOW, "{left} left at {us} us");
            assert!(
                !caught || left > PARTS - 2 * TOP_UP,
                "{left} left, caught up"
            );
            made += share(left, false) as u64;
            let left = (made - us / PART_US) as usize;
            assert!(left <= PARTS);
            let unfed = ((PARTS - left) as u64 * PART_US / 1000) as u32;
            let rides = song_rides(unfed, u32::MAX, false);
            caught |= rides;
            us += u64::from(if rides { MOST_MS } else { 4 }) * 1000;
            wakes += 1;
        }
        assert!(wakes < 60 * 25, "{wakes} in a minute, 15,000 before");
        assert!(!song_rides(0, u32::MAX, true), "Music in front");
        assert!(!song_rides(0, QUIET_MS - 1, false), "a frame just drawn");
        assert!(!song_rides(RIDE_MS + 1, u32::MAX, false), "the ring behind");
    }

    /// An interrupt's signal ends the longest sleep at once, and what has
    /// none is looked at within [`MOST_MS`], whoever asked. (That the pen
    /// and the buttons do signal: `cargo xtask emu-buttons`, `emu-wakes`.)
    #[test]
    fn a_signal_or_the_look_ends_every_sleep() {
        use rp_hal_pxa27x::elapsed::sleep_over;
        let until = 1_000 + MOST_MS * 3_250;
        assert!(sleep_over(true, false, false, until, 1_001));
        assert!(!sleep_over(false, false, false, until, until - 1));
        assert!(sleep_over(false, false, false, until, until));
        let look = (MOST_MS, Who::Look);
        assert_eq!(sooner(look, 60_000, Who::Film), look);
        assert_eq!(sooner(look, 1, Who::Film), (1, Who::Film));
    }

    #[test]
    fn a_screen_left_alone_is_looked_at_seldom() {
        let long = LONG_AFTER_MS;
        assert_eq!(look_ms(long, long, false), LONG_MS);
        assert_eq!(look_ms(long - 1, u32::MAX, false), MOST_MS, "a touch");
        assert_eq!(look_ms(u32::MAX, long - 1, false), MOST_MS, "a frame");
        assert_eq!(look_ms(u32::MAX, u32::MAX, true), MOST_MS, "a radio on");
        // (the minute, the dock's plug and an alarm are never later than
        // this quarter of a second)
        const { assert!(LONG_MS <= 250) }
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
