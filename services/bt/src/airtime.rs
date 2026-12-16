//! The air given to Wi-Fi while it joins (R815).
//!
//! A page (a headset called) fills Bluetooth's air for up to 5.12 s a try,
//! ten tries: on the X51v (2026-12-16) five WPA3 joins in a row got no
//! answer and a scan heard 1 to 4 access points where it hears 19, until
//! the call to a headset that was off ended, 52 s later. Dell's driver and
//! Linux only tell the two chips about each other, which doesn't stop a
//! page. The OS knows both sides, so it orders them: the call steps aside
//! while Wi-Fi looks for its network and joins (about 2 s), then goes on,
//! its tries uncounted; at most [`MOST_MS`] a call, so a network that never
//! answers can't keep a headset waiting.

/// The most one call steps aside for, in all.
pub const MOST_MS: u32 = 6000;

/// One call's airtime: what it has given away, and whether it waits now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Airtime {
    /// Given to Wi-Fi so far.
    given: u32,
    /// Giving since (ms).
    since: Option<u32>,
}

/// What the call does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// As it was.
    Nothing,
    /// The page under way stopped: Wi-Fi's turn.
    Stop,
    /// Paged again.
    Call,
}

impl Airtime {
    /// Nothing given yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            given: 0,
            since: None,
        }
    }

    /// The call waits for Wi-Fi: no page is in the air.
    #[must_use]
    pub const fn waiting(&self) -> bool {
        self.since.is_some()
    }

    /// The call couldn't go on yet: it waits a little more. `false` when
    /// its [`MOST_MS`] are used up.
    pub fn again(&mut self, now: u32) -> bool {
        let more = self.given < MOST_MS;
        self.since = more.then_some(now);
        more
    }

    /// Looked at every pass: whether Wi-Fi is `joining` (or looking for a
    /// network it knows) at `now` ms.
    pub fn step(&mut self, joining: bool, now: u32) -> Do {
        match self.since {
            None if joining && self.given < MOST_MS => {
                self.since = Some(now);
                Do::Stop
            }
            None => Do::Nothing,
            Some(t) => {
                let gone = now.wrapping_sub(t);
                if joining && self.given.saturating_add(gone) < MOST_MS {
                    return Do::Nothing;
                }
                self.given = self.given.saturating_add(gone);
                self.since = None;
                Do::Call
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_steps_aside_for_the_join_and_goes_on() {
        let mut a = Airtime::new();
        assert_eq!(a.step(false, 10), Do::Nothing);
        assert_eq!(a.step(true, 20), Do::Stop);
        assert!(a.waiting());
        assert_eq!(a.step(true, 1500), Do::Nothing);
        assert_eq!(a.step(false, 2020), Do::Call);
        assert!(!a.waiting());
        assert_eq!(a.step(false, 2030), Do::Nothing);
    }

    #[test]
    fn a_call_the_radio_is_not_ready_for_is_asked_again_for_a_while() {
        let mut a = Airtime::new();
        assert_eq!(a.step(true, 0), Do::Stop);
        let mut now = 0;
        loop {
            now += 5;
            assert_eq!(a.step(false, now), Do::Call);
            if !a.again(now) {
                break;
            }
            assert!(a.waiting());
        }
        assert_eq!(now, MOST_MS);
        assert!(!a.waiting());
    }

    #[test]
    fn a_network_that_never_answers_has_its_six_seconds_and_no_more() {
        let mut a = Airtime::new();
        // (a clock about to wrap)
        let t = u32::MAX - 1000;
        assert_eq!(a.step(true, t), Do::Stop);
        assert_eq!(a.step(false, t.wrapping_add(4000)), Do::Call);
        assert_eq!(a.step(true, t.wrapping_add(9000)), Do::Stop);
        assert_eq!(a.step(true, t.wrapping_add(10_999)), Do::Nothing);
        assert_eq!(a.step(true, t.wrapping_add(11_000)), Do::Call);
        assert_eq!(a.step(true, t.wrapping_add(11_001)), Do::Nothing);
    }
}
