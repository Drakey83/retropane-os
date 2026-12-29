//! The air given to Wi-Fi while it joins (R815).
//!
//! A page (a headset called) fills Bluetooth's air for up to 5.12 s a try,
//! ten tries: on the X51v (2026-12-16) five WPA3 joins in a row got no
//! answer and a scan heard 1 to 4 access points where it hears 19, until
//! the call to a headset that was off ended, 52 s later. Dell's driver and
//! Linux only tell the two chips about each other, which doesn't stop a
//! page. The OS knows both sides, so it orders them: the call steps aside
//! while Wi-Fi looks for its network and joins (about 2 s), then goes on,
//! its tries uncounted; at most [`MOST_MS`] at a time, then the call has the
//! air for one whole page ([`TURN_MS`]) before it steps aside again. So
//! neither a network that never answers nor a headset that is off keeps the
//! other waiting. (Until 2026-12-28 it was [`MOST_MS`] in all: once spent, by
//! two joins, the ten pages of a call to a headset that was off drowned
//! every join for up to a minute.) What the call gave is paid back by the air
//! it has had since: counted until a whole page was made, two joins 5.3 s
//! apart left the third 0.3 s, and it was cut off in the middle (the same day).

/// The most a call steps aside for in one turn.
pub const MOST_MS: u32 = 6000;

/// The call's own turn: a page of 5.12 s and the listening gap after it.
pub const TURN_MS: u32 = 5_120 + SCAN_GAP_MS;

/// The listening gap left after a page a headset missed (R1032, today-0249:
/// ten 5.12 s pages back to back held the radio paging for 51 s, so the
/// controller's own reconnect never met a page scan). Two of the interlaced
/// scan's 640 ms intervals: a device paging us for its usual 5 s meets a
/// scan in nearly every cycle, and ten pages take 64 s, not 51.
pub const SCAN_GAP_MS: u32 = 1_300;

/// One call's airtime: what it has given away, and whether it waits now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Airtime {
    /// Given to Wi-Fi this turn.
    given: u32,
    /// When the call last had the air back.
    back: Option<u32>,
    /// Giving since (ms).
    since: Option<u32>,
    /// When a page was last missed: called again after [`SCAN_GAP_MS`].
    missed: Option<u32>,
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
            back: None,
            since: None,
            missed: None,
        }
    }

    /// A page went unanswered: the next one waits [`SCAN_GAP_MS`].
    pub const fn missed(&mut self, now: u32) {
        self.missed = Some(now);
    }

    /// Whether the call goes out again now: once, when the listening gap
    /// after a missed page has passed. Never while Wi-Fi has the air: the
    /// call [`Airtime::step`] makes when Wi-Fi is done is that page.
    pub fn due(&mut self, now: u32) -> bool {
        let due = !self.waiting()
            && self
                .missed
                .is_some_and(|t| now.wrapping_sub(t) >= SCAN_GAP_MS);
        if due {
            self.missed = None;
        }
        due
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
        // The air the call has had since pays back what it gave; once all of
        // it was given, only a whole page does.
        if self.since.is_none()
            && let Some(b) = self.back
        {
            let had = now.wrapping_sub(b);
            if had >= TURN_MS {
                (self.given, self.back) = (0, None);
            } else if joining && self.given < MOST_MS {
                (self.given, self.back) = (self.given.saturating_sub(had), None);
            }
        }
        match self.since {
            None if joining && self.given < MOST_MS => {
                self.since = Some(now);
                self.missed = None;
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
                self.back = Some(now);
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
    fn a_network_that_never_answers_has_its_six_seconds_then_a_page_is_made() {
        let mut a = Airtime::new();
        // (a clock about to wrap)
        let t = u32::MAX - 1000;
        assert_eq!(a.step(true, t), Do::Stop);
        assert_eq!(a.step(false, t.wrapping_add(4000)), Do::Call);
        // (a second of air pays back a second: 3 s given, 3 s left)
        assert_eq!(a.step(true, t.wrapping_add(5000)), Do::Stop);
        assert_eq!(a.step(true, t.wrapping_add(7_999)), Do::Nothing);
        assert_eq!(a.step(true, t.wrapping_add(8_000)), Do::Call);
        assert_eq!(a.step(true, t.wrapping_add(8_001)), Do::Nothing);
        // one whole page and its gap later it is Wi-Fi's turn again
        let u = t.wrapping_add(8_000 + TURN_MS);
        assert_eq!(a.step(true, u.wrapping_sub(1)), Do::Nothing);
        assert_eq!(a.step(true, u), Do::Stop);
        assert_eq!(a.step(true, u.wrapping_add(MOST_MS - 1)), Do::Nothing);
        assert_eq!(a.step(true, u.wrapping_add(MOST_MS)), Do::Call);
    }

    /// The X51v's three joins of 2026-12-28, the third cut off 465 ms in.
    #[test]
    fn three_joins_in_a_row_each_have_the_time_they_need() {
        let mut a = Airtime::new();
        for (from, to) in [(161_368, 164_232), (169_570, 172_444), (177_772, 180_640)] {
            assert_eq!(a.step(true, from), Do::Stop);
            for now in (from + 5..to).step_by(5) {
                assert_eq!(a.step(true, now), Do::Nothing, "cut off at {now}");
            }
            assert_eq!(a.step(false, to), Do::Call);
        }
    }

    /// Joining without end, looked at every 5 ms: the call still has whole
    /// pages, and Wi-Fi never more than its six seconds at a time.
    #[test]
    fn wifi_that_never_stops_joining_leaves_the_call_whole_pages() {
        let mut a = Airtime::new();
        let (mut turned, mut turns) = (0, 0);
        for now in (0..200_000).step_by(5) {
            match a.step(true, now) {
                Do::Nothing => {}
                Do::Stop => {
                    assert!(turns == 0 || now - turned >= TURN_MS);
                    (turned, turns) = (now, turns + 1);
                }
                Do::Call => {
                    assert!(now - turned <= MOST_MS);
                    turned = now;
                }
            }
        }
        assert!(turns > 10);
    }

    #[test]
    fn a_missed_page_waits_its_gap_and_is_made_once() {
        // (across the clock's wrap too)
        for t in [5_000, u32::MAX - 400] {
            let mut a = Airtime::new();
            assert!(!a.due(t));
            a.missed(t);
            assert!(!a.due(t));
            assert!(!a.due(t.wrapping_add(SCAN_GAP_MS - 1)));
            assert!(a.due(t.wrapping_add(SCAN_GAP_MS)));
            assert!(!a.due(t.wrapping_add(SCAN_GAP_MS + 1)));
        }
    }

    #[test]
    fn wifi_joining_in_the_gap_makes_one_call_not_two() {
        let mut a = Airtime::new();
        a.missed(1_000);
        assert_eq!(a.step(true, 1_500), Do::Stop);
        assert!(!a.due(1_000 + SCAN_GAP_MS));
        assert_eq!(a.step(false, 4_000), Do::Call);
        assert!(!a.due(4_000));
        assert!(!a.due(20_000));
    }
}
