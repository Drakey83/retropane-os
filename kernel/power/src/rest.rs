//! When the whole device goes to sleep, how deep, and what the clock must
//! wake it for (ADR-0031 D3's amendment "When it rests"). Decisions only:
//! the sleep is on the branch `claude/battery-sleep`, still to be shown on the X51v.
//!
//! Rule 0: in Windows Mobile each driver holds suspend off in its own way
//! and the clock's alarm belongs to whoever set it last; asleep on the
//! charger, a second piece of code in the kernel wakes to look at the pack.
//! Ours is one question with one answer: every reason, everything that
//! holds, and the one time to wake, so none can be forgotten beside
//! another, and an answer that sleeps always carries a way back.

/// Why it should rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Unused for the time the user set.
    Unused,
    /// The power button.
    Button,
    /// The battery empty, its ten seconds' warning over.
    Empty,
    /// The pack too hot, twice.
    Hot,
    /// The battery's latch opened: power may go at any moment.
    Latch,
    /// "Fully power off", asked and confirmed.
    PowerOff,
}

/// What is under way, of what may hold a rest off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Busy {
    /// A card write, or a card or its slot starting or stopping.
    pub card: bool,
    /// A radio starting, stopping or saving its state.
    pub radio: bool,
    /// Something heard, or a program that asked to run on with the screen
    /// off.
    pub playing: bool,
    /// An alarm ringing.
    pub ringing: bool,
    /// Files going to or coming from the PC or the network.
    pub transfer: bool,
}

/// The device as the question is asked.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    /// What is under way.
    pub busy: Busy,
    /// Since the reason came (ms).
    pub waited_ms: u32,
    /// On external power.
    pub powered: bool,
    /// The pack is charging.
    pub charging: bool,
    /// Seconds to the next thing it must be awake for, as
    /// `Shell::next_wake` says it (on an empty battery an alarm or timer,
    /// never a plain reminder); `None`: none set.
    pub next_alarm_s: Option<u32>,
}

/// What to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Not at all: the screen may go dark, the device runs on.
    Stay,
    /// Not yet: ask again when something changes, or in this many ms.
    Wait(u32),
    /// Asleep now, memory kept; the clock wakes it after this many seconds
    /// at the latest.
    Sleep(u32),
    /// Off now, memory lost and a cold start next: only the power button
    /// ends it.
    Off,
}

/// The longest sleep: an hour, then a look at the pack and on again, so a
/// wrong sum can't put the wake days away (the HAL's own limit).
pub const LONGEST_S: u32 = 3_600;
/// The shortest the clock's alarm can end (the HAL's own limit).
pub const SHORTEST_S: u32 = 2;
/// Asleep and charging, the pack's heat is looked at as often as awake.
pub const CHARGING_LOOK_S: u32 = 60;
/// A reminder this near is waited for awake.
pub const NEAR_S: u32 = 5;
/// A card or radio that never settles holds a rest this long (ms), and one
/// with the latch open only [`LATCH_MS`].
pub const SETTLE_MS: u32 = 3_000;
/// See [`SETTLE_MS`].
pub const LATCH_MS: u32 = 100;

/// Whether to rest for `why`, now.
#[must_use]
pub const fn rest(why: Why, now: Now) -> Answer {
    let b = now.busy;
    // What the user is using goes on for a rest that can be put off.
    let asked_for_by_pack = matches!(why, Why::Empty | Why::Hot | Why::Latch);
    if !asked_for_by_pack && !matches!(why, Why::PowerOff) {
        if b.playing || b.ringing || b.transfer {
            return Answer::Stay;
        }
        if matches!(why, Why::Unused) && now.powered {
            return Answer::Stay;
        }
    }
    // The pack back on power: nothing is running out. And an alarm rings to
    // its end on an empty one (the ruling, 2026-12-26).
    if matches!(why, Why::Empty) && (now.powered || b.ringing) {
        return Answer::Stay;
    }
    // What must not be cut in half, for as long as there is.
    let most = if matches!(why, Why::Latch) {
        LATCH_MS
    } else {
        SETTLE_MS
    };
    if (b.card || b.radio && !matches!(why, Why::Latch)) && now.waited_ms < most {
        return Answer::Wait(most - now.waited_ms);
    }
    if matches!(why, Why::PowerOff) {
        return Answer::Off;
    }
    let mut wake_s = LONGEST_S;
    if now.charging && wake_s > CHARGING_LOOK_S {
        wake_s = CHARGING_LOOK_S;
    }
    // A hot or loose pack wakes for nothing that rings; an empty one does.
    if !matches!(why, Why::Hot | Why::Latch)
        && let Some(s) = now.next_alarm_s
    {
        if s <= NEAR_S {
            return Answer::Wait((s + 1) * 1_000);
        }
        if s < wake_s {
            wake_s = s;
        }
    }
    Answer::Sleep(wake_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Why; 6] = [
        Why::Unused,
        Why::Button,
        Why::Empty,
        Why::Hot,
        Why::Latch,
        Why::PowerOff,
    ];

    fn on_battery() -> Now {
        Now::default()
    }

    /// Every reason, every mix of what is under way, a few times: the
    /// rules that must hold whatever else changes.
    #[test]
    fn every_sleep_has_a_way_back_and_no_wait_is_for_ever() {
        for why in ALL {
            for bits in 0..128u32 {
                let on = |b: u32| bits >> b & 1 != 0;
                for next in [None, Some(0), Some(5), Some(6), Some(90), Some(u32::MAX)] {
                    let now = Now {
                        busy: Busy {
                            card: on(0),
                            radio: on(1),
                            playing: on(2),
                            ringing: on(3),
                            transfer: on(4),
                        },
                        waited_ms: 0,
                        powered: on(5),
                        charging: on(6),
                        next_alarm_s: next,
                    };
                    match rest(why, now) {
                        Answer::Sleep(wake_s) => {
                            assert!((SHORTEST_S..=LONGEST_S).contains(&wake_s));
                            assert_ne!(why, Why::PowerOff);
                            assert!(!now.busy.card, "{why:?} cut a card write");
                        }
                        Answer::Off => {
                            assert_eq!(why, Why::PowerOff);
                            assert!(!now.busy.card, "{why:?} cut a card write");
                        }
                        Answer::Wait(ms) => assert!((1..=6_000).contains(&ms)),
                        Answer::Stay => {
                            assert!(!matches!(why, Why::Hot | Why::Latch | Why::PowerOff))
                        }
                    }
                    // a card that never settles holds nothing for ever
                    let late = Now {
                        waited_ms: SETTLE_MS,
                        next_alarm_s: None,
                        ..now
                    };
                    assert!(!matches!(rest(why, late), Answer::Wait(_)));
                }
            }
        }
    }

    #[test]
    fn what_plays_goes_on_under_the_button_but_not_under_an_empty_pack() {
        let now = Now {
            busy: Busy {
                playing: true,
                ..Busy::default()
            },
            ..on_battery()
        };
        assert_eq!(rest(Why::Button, now), Answer::Stay);
        assert_eq!(rest(Why::Unused, now), Answer::Stay);
        assert!(matches!(rest(Why::Empty, now), Answer::Sleep(_)));
    }

    #[test]
    fn on_the_dock_only_the_button_rests_it() {
        let now = Now {
            powered: true,
            charging: true,
            ..on_battery()
        };
        assert_eq!(rest(Why::Unused, now), Answer::Stay);
        assert_eq!(rest(Why::Empty, now), Answer::Stay);
        assert_eq!(rest(Why::Button, now), Answer::Sleep(CHARGING_LOOK_S));
    }

    #[test]
    fn it_wakes_for_the_reminder_and_waits_for_one_that_is_due() {
        let at = |s| Now {
            next_alarm_s: Some(s),
            ..on_battery()
        };
        let wake = |why, s| match rest(why, at(s)) {
            Answer::Sleep(wake_s) => Some(wake_s),
            _ => None,
        };
        assert_eq!(wake(Why::Button, 90), Some(90));
        assert_eq!(wake(Why::Button, 90_000), Some(LONGEST_S));
        assert_eq!(rest(Why::Button, at(3)), Answer::Wait(4_000));
        assert_eq!(wake(Why::Hot, 90), Some(LONGEST_S), "a hot pack rests");
        assert_eq!(wake(Why::Latch, 90), Some(LONGEST_S));
    }

    /// The ruling, 2026-12-26: at 0% alarms and timers still ring.
    #[test]
    fn an_empty_pack_wakes_for_an_alarm_and_lets_it_ring() {
        let mut now = Now {
            next_alarm_s: Some(90),
            ..on_battery()
        };
        assert_eq!(rest(Why::Empty, now), Answer::Sleep(90));
        now.busy.ringing = true;
        assert_eq!(rest(Why::Empty, now), Answer::Stay);
        assert!(matches!(rest(Why::Hot, now), Answer::Sleep(_)));
        now.busy.ringing = false;
        now.next_alarm_s = None;
        assert_eq!(rest(Why::Empty, now), Answer::Sleep(LONGEST_S));
    }

    #[test]
    fn an_open_latch_waits_only_for_the_card_and_only_a_moment() {
        let busy = Busy {
            card: true,
            radio: true,
            ..Busy::default()
        };
        let now = Now {
            busy,
            ..on_battery()
        };
        assert_eq!(rest(Why::Latch, now), Answer::Wait(LATCH_MS));
        let radio = Now {
            busy: Busy {
                card: false,
                ..busy
            },
            ..now
        };
        assert!(matches!(rest(Why::Latch, radio), Answer::Sleep(_)));
    }
}
