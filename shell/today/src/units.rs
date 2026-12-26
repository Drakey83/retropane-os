//! The loop's units of work (R694, R847; ADR-0016 decision 5): each driver
//! class's turn in the shell's loop is guarded, so a fault in one ends that
//! turn, not the OS. This is what happens next: the turn is run again, after
//! a rest that grows while it keeps faulting.
//!
//! What others do: Windows Mobile 5 ran every driver in one `device.exe`,
//! where one fault took them all; systemd and Android's `init` restart a
//! service on a fixed delay and give up for good after five or so; MINIX 3
//! doubles the wait. A turn here costs microseconds to run again, and a
//! passing fault (a card pulled mid-read, one bad answer from a radio) is
//! gone by the next, so the first is run again at once and only a unit that
//! faults over and over waits, at most a minute: never given up on, and
//! never the loop's whole time.

/// A turn of the loop that faults by itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Unit {
    /// Bluetooth's turn: its devices, its headset (connectivity).
    Bluetooth = 0,
    /// The battery's reading, by the touch screen's chip (power).
    Battery = 1,
    /// Wi-Fi's turn, and the two radios told of each other (connectivity).
    Wifi = 2,
    /// The song's blocks read, decoded and sent (audio).
    Music = 3,
    /// A reminder's chime (audio).
    Chime = 4,
    /// The dock's link to the PC (connectivity).
    Relay = 5,
    /// The card's questions, an app's or the organiser's (storage).
    Card = 6,
    /// The USB host's devices, in an image that has it (connectivity).
    Usb = 7,
}

/// How many units.
pub const UNITS: usize = 8;

impl Unit {
    /// Its name, for the log.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bluetooth => "Bluetooth's turn",
            Self::Battery => "the battery's reading",
            Self::Wifi => "Wi-Fi's turn",
            Self::Music => "the music's turn",
            Self::Chime => "the chime's turn",
            Self::Relay => "the PC link's turn",
            Self::Card => "the card's turn",
            Self::Usb => "USB's turn",
        }
    }
}

/// A unit that has run this long since its last fault starts afresh.
pub const WELL_MS: u32 = 10_000;
/// The longest rest.
pub const REST_MAX_MS: u32 = 60_000;

/// The rest after the `n`th fault with no [`WELL_MS`] between them: none
/// after the first, then 0.1 s, 0.4 s, 1.6 s ... to [`REST_MAX_MS`].
#[must_use]
pub const fn rest_ms(n: u16) -> u32 {
    if n < 2 {
        return 0;
    }
    let k = if n > 8 { 6 } else { n as u32 - 2 };
    let ms = 100 << (2 * k);
    if ms > REST_MAX_MS { REST_MAX_MS } else { ms }
}

#[derive(Clone, Copy)]
struct One {
    /// Faults since the start.
    all: u32,
    /// Faults in a row.
    row: u16,
    /// The last one, on the loop's clock.
    at: u32,
    /// The rest it earned.
    rest: u32,
}

/// Each unit's faults and rests. The clock is the loop's milliseconds, which
/// wrap.
pub struct Units([One; UNITS]);

impl Default for Units {
    fn default() -> Self {
        Self::new()
    }
}

impl Units {
    /// None has faulted.
    #[must_use]
    pub const fn new() -> Self {
        Self(
            [One {
                all: 0,
                row: 0,
                at: 0,
                rest: 0,
            }; UNITS],
        )
    }

    /// Whether `u`'s turn is run now, or it still rests after a fault.
    #[must_use]
    pub fn due(&mut self, u: Unit, now: u32) -> bool {
        let o = &mut self.0[u as usize];
        if o.rest == 0 {
            return true;
        }
        if now.wrapping_sub(o.at) < o.rest {
            return false;
        }
        // rested: asked by time only once, so a wrapped clock can't make
        // an old fault look new
        o.rest = 0;
        true
    }

    /// `u`'s turn ended by a fault at `now`: its faults so far, and its rest
    /// (ms).
    pub fn faulted(&mut self, u: Unit, now: u32) -> (u32, u32) {
        let o = &mut self.0[u as usize];
        // (its rest isn't time run well)
        let well = o.row == 0 || now.wrapping_sub(o.at) >= WELL_MS + rest_ms(o.row);
        o.row = if well { 1 } else { o.row.saturating_add(1) };
        o.all = o.all.saturating_add(1);
        o.at = now;
        o.rest = rest_ms(o.row);
        (o.all, o.rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_s_turn_is_run_again_at_once_and_one_that_keeps_faulting_rests_longer() {
        let mut u = Units::new();
        let mut now = 5_000;
        let mut rests = Vec::new();
        for _ in 0..10 {
            assert!(u.due(Unit::Wifi, now));
            let (_, rest) = u.faulted(Unit::Wifi, now);
            rests.push(rest);
            if rest > 0 {
                assert!(!u.due(Unit::Wifi, now + rest - 1));
                assert!(u.due(Unit::Battery, now), "the others run on");
            }
            now += rest + 1;
        }
        assert_eq!(
            rests,
            [
                0, 100, 400, 1_600, 6_400, 25_600, 60_000, 60_000, 60_000, 60_000
            ]
        );
        // faulting all day, it takes a turn a minute at most: never given up
        assert!(u.due(Unit::Wifi, now));
    }

    #[test]
    fn a_unit_that_ran_well_starts_afresh() {
        let mut u = Units::new();
        for k in 0..3 {
            u.faulted(Unit::Music, k * 500);
        }
        assert_eq!(u.faulted(Unit::Music, 1_000 + 400 + WELL_MS), (4, 0));
        // but time spent resting isn't time run well
        let mut u = Units::new();
        let mut now = 0;
        for _ in 0..6 {
            now += u.faulted(Unit::Music, now).1 + 1;
        }
        assert_eq!(u.faulted(Unit::Music, now).1, REST_MAX_MS);
    }

    #[test]
    fn the_clock_s_wrap_neither_holds_a_unit_nor_frees_it_early() {
        let mut u = Units::new();
        u.faulted(Unit::Card, u32::MAX - 10);
        let (_, rest) = u.faulted(Unit::Card, u32::MAX - 5);
        assert_eq!(rest, 100);
        assert!(!u.due(Unit::Card, 20));
        assert!(u.due(Unit::Card, 95));
        // long after, back at the fault's own time on the wrapped clock
        assert!(u.due(Unit::Card, u32::MAX - 5));
    }
}
