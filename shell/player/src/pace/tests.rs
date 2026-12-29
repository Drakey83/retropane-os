//! The pace against a headset that holds 200 ms, over a link and a source
//! that stop: what is heard, not only what is counted.

extern crate std;

use super::*;

const LEAD: u32 = 8_820;

/// A headset: it plays what it holds, and holds 300 ms at most (its
/// delay report says 200).
struct Ears {
    held_ms10: u32,
    playing: bool,
    cuts: u32,
    silent: bool,
    lost_ms: u32,
}

impl Ears {
    const fn new() -> Self {
        Self {
            held_ms10: 0,
            playing: false,
            cuts: 0,
            silent: false,
            lost_ms: 0,
        }
    }
    fn takes(&mut self, samples: u32) {
        self.held_ms10 += samples * 10_000 / 44_100;
        if self.held_ms10 > 3_000 {
            self.lost_ms += (self.held_ms10 - 3_000) / 10;
            self.held_ms10 = 3_000;
        }
        self.playing = true;
    }
    fn plays(&mut self, ms: u32) {
        if self.held_ms10 >= ms * 10 {
            self.held_ms10 -= ms * 10;
            self.silent = false;
        } else {
            self.held_ms10 = 0;
            if self.playing && !self.silent {
                self.cuts += 1;
            }
            self.silent = true;
        }
    }
}

/// `secs` of a stream in 10 ms passes: `ready(ms)` whether the source has
/// samples, `link(ms)` how many blocks of 128 the radio takes in that pass.
/// `old`: everything real time passed is owed (the rule before).
fn play(
    secs: u32,
    old: bool,
    ready: impl Fn(u32) -> bool,
    link: impl Fn(u32) -> u32,
) -> (Ears, Cuts, Pace) {
    let (mut e, mut c, mut p) = (Ears::new(), Cuts::NONE, Pace::new(44_100, LEAD, 0));
    let mut old_sent = 0u32;
    for ms in (0..secs * 1000).step_by(10) {
        let mut due = p.due(ms, &mut c);
        if old {
            due = (ms * 441 / 10 + LEAD).saturating_sub(old_sent);
        }
        let (mut room, mut short) = (link(ms), None);
        while due >= 128 {
            if !ready(ms) {
                short = Some(Short::Sound);
                break;
            }
            if room == 0 {
                short = Some(Short::Air);
                break;
            }
            room -= 1;
            due -= 128;
            old_sent += 128;
            p.sent(128);
            e.takes(128);
        }
        p.ended(short);
        e.plays(10);
    }
    (e, c, p)
}

/// today-0248 at 568 s: a station with nothing to play for most of a
/// second, the radio idle. One cut, the source's; nothing for the radio's
/// level to act on, and no burst past what the headset holds.
#[test]
fn a_station_run_dry_is_one_cut_and_never_the_radio_s() {
    let ready = |ms| !(3_000..3_900).contains(&ms);
    let (was, _, _) = play(10, true, ready, |_| 100);
    assert!(was.lost_ms > 300, "the old burst overran: {}", was.lost_ms);
    let (now, c, _) = play(10, false, ready, |_| 100);
    assert_eq!((now.cuts, now.lost_ms), (1, 0));
    assert_eq!(c.n, [0, 1, 0]);
    assert!((680..=720).contains(&c.longest_ms[1]), "{c}");
}

/// Worse than any log: a station gone 40 s, back, gone again.
#[test]
fn a_long_silence_is_still_one_cut_each() {
    let ready = |ms| !(2_000..42_000).contains(&ms) && !(50_000..51_000).contains(&ms);
    let (e, c, _) = play(60, false, ready, |_| 100);
    assert_eq!((e.cuts, e.lost_ms), (2, 0));
    assert_eq!(c.n, [0, 2, 0]);
    assert!(c.longest_ms[1] > 39_000, "{c}");
}

/// The radio stuck 600 ms (today-0244's 633): the air's cut, seen by the
/// level's steering while it lasts, over once the headset has its store.
#[test]
fn a_stuck_radio_is_the_air_s_and_ends_when_the_store_is_back() {
    let link = |ms| {
        if (3_000..3_600).contains(&ms) { 0 } else { 5 }
    };
    let (mut p, mut c) = (Pace::new(44_100, LEAD, 0), Cuts::NONE);
    let (mut most, mut last) = (0, 0);
    for ms in (0..8_000u32).step_by(10) {
        let (mut due, mut room) = (p.due(ms, &mut c), link(ms));
        while due >= 128 && room > 0 {
            p.sent(128);
            (due, room) = (due - 128, room - 1);
        }
        p.ended((due >= 128).then_some(Short::Air));
        most = most.max(p.gap_of(Short::Air));
        if p.gap_ms() > 0 {
            last = ms;
        }
    }
    assert_eq!(c.n, [1, 0, 0]);
    assert!((390..=420).contains(&most), "{most}");
    assert!((3_600..4_200).contains(&last), "{last}");
}

/// A radio a tenth too slow for the level, for a minute: a steady loss is
/// told as the air's all the way, so the level steps down.
#[test]
fn a_link_too_slow_stays_the_air_s_until_it_catches_up() {
    // 3 blocks a pass is 87% of what 44.1 kHz needs
    let (_, c, p) = play(60, false, |_| true, |_| 3);
    assert_eq!(c.n, [1, 0, 0]);
    assert!(p.gap_of(Short::Air) > 5_000, "{}", p.gap_of(Short::Air));
}

/// A station still filling, or a START unanswered, cuts nothing.
#[test]
fn the_wait_before_the_first_sound_is_not_a_cut() {
    let (e, c, _) = play(20, false, |ms| ms >= 7_100, |_| 100);
    assert_eq!((e.cuts, e.lost_ms), (0, 0));
    assert_eq!((c.n, c.start_ms), ([0; 3], 7_100));
}

/// Gaps the headset's own store covers are not heard and not counted.
#[test]
fn a_gap_inside_the_store_is_no_cut() {
    let ready = |ms| !(3_000..3_180).contains(&ms);
    let (e, c, _) = play(10, false, ready, |_| 100);
    assert_eq!((e.cuts, c.n), (0, [0; 3]));
}

/// The loop and the thread both away (an app's page, a file saved:
/// today-0264's 587 ms), and past a second too.
#[test]
fn nobody_sending_is_counted_apart() {
    for (away, want) in [(587u32, 387u16), (2_000, 1_800)] {
        let (mut p, mut c) = (Pace::new(44_100, LEAD, 0), Cuts::NONE);
        for ms in (0..1_000).chain(1_000 + away..4_000 + away) {
            let n = p.due(ms, &mut c);
            p.sent(n);
            p.ended(None);
        }
        assert_eq!(c.n, [0, 0, 1], "{away}");
        assert!(c.longest_ms[2].abs_diff(want) <= 3, "{away}: {c}");
    }
}

#[test]
fn the_pace_is_exact_and_never_bursts() {
    let mut c = Cuts::NONE;
    let mut p = Pace::new(44_100, 4_410, 1_000);
    assert_eq!(p.due(1_000, &mut c), 4_410, "the lead at once");
    p.sent(4_410);
    // an hour of 7 ms passes: every sample of 44,100 a second, no drift
    let (mut sent, mut now) = (4_410u64, 1_000u32);
    for _ in 0..(3_600_000 / 7) {
        now += 7;
        let n = p.due(now, &mut c);
        assert!(n <= 441, "{n} due after 7 ms");
        p.sent(n);
        sent += u64::from(n);
    }
    assert_eq!(sent, u64::from(now - 1_000) * 44_100 / 1000 + 4_410);
    assert_eq!(c, Cuts::NONE);
}

#[test]
fn the_clock_s_wrap_a_late_pass_and_a_clock_set_back_are_no_cuts() {
    let mut c = Cuts::NONE;
    let mut p = Pace::new(44_100, 4_410, u32::MAX - 20);
    let n = p.due(u32::MAX - 20, &mut c);
    p.sent(n);
    assert_eq!(p.due(29, &mut c), 2_205, "50 ms across the wrap");
    // a pass that took its time before a hold: its old time, nothing yet
    let mut r = Pace::new(44_100, 4_410, 5_000);
    assert_eq!(r.due(4_000, &mut c), 0);
    let n = r.due(5_000, &mut c);
    r.sent(n);
    // a clock set back a minute: from now
    assert_eq!(r.due(5_000u32.wrapping_sub(60_000), &mut c), 4_410);
    assert_eq!(c, Cuts::NONE);
}

/// R878: a headset's silent measure mid-song holds the count: on time at
/// its end, nothing cut (kit 38243dec: 600-870 ms behind).
#[test]
fn a_hold_mid_song_leaves_the_stream_on_time() {
    let mut c = Cuts::NONE;
    let mut p = Pace::new(44_100, LEAD, 1_000);
    for ms in 1_000..3_000 {
        let n = p.due(ms, &mut c);
        p.sent(n);
    }
    p.hold(3_500);
    assert!(p.due(3_500, &mut c) <= LEAD);
    assert_eq!((p.gap_ms(), c), (0, Cuts::NONE));
}

/// Kit 21 (today-0291 from 1,550 s): a station with nothing in hand, its
/// sound coming a little slower than it plays. Every gap is under 150 ms,
/// so no single one asks for a refill. `refill`: what `run_dry` asks for,
/// 1.5 s in hand before the sound goes on. The cuts heard, and the short
/// gaps counted.
fn at_the_edge(refill: bool) -> (u32, Shorts) {
    let (mut e, mut c, mut p) = (Ears::new(), Cuts::NONE, Pace::new(44_100, LEAD, 0));
    let (mut hand, mut held) = (0u32, false);
    for ms in (0..60_000u32).step_by(10) {
        // 98% of real time, 100 ms at once
        hand += if ms % 100 == 0 { 4_322 } else { 0 };
        held &= hand < 66_150;
        let (mut due, mut short) = (p.due(ms, &mut c), None);
        while due >= 128 {
            if held || hand < 128 {
                short = Some(Short::Sound);
                held |= p.run_dry(ms) && refill;
                break;
            }
            (hand, due) = (hand - 128, due - 128);
            p.sent(128);
            e.takes(128);
        }
        p.ended(short);
        e.plays(10);
    }
    (e.cuts, p.take_shorts())
}

#[test]
fn a_station_at_its_edge_is_filled_again_not_cut_again_and_again() {
    let (was, _) = at_the_edge(false);
    let (now, s) = at_the_edge(true);
    assert!(was > 20, "the edge cuts again and again: {was}");
    assert!(now <= 4, "{now} cuts, {was} before");
    assert!(s.n[Short::Sound as usize] >= 3 && s.n[0] == 0, "{s}");
}

/// The gaps no other line shows: each counted once with its length, by
/// cause, and the count begun again once taken.
#[test]
fn short_gaps_are_counted_by_cause_and_taken_once() {
    let (mut p, mut c) = (Pace::new(44_100, LEAD, 0), Cuts::NONE);
    for ms in (0..12_000u32).step_by(10) {
        let mut due = p.due(ms, &mut c);
        // about 30 ms past the store every 3 s, the air's
        let stuck = ms >= 3_000 && ms % 3_000 < 220;
        while due >= 128 && !stuck {
            p.sent(128);
            due -= 128;
        }
        p.ended((due >= 128).then_some(Short::Air));
    }
    let s = p.take_shorts();
    assert_eq!((s.n, c.n), ([3, 0, 0], [0; 3]), "{s}");
    assert!((60..=130).contains(&s.ms[0]), "{s}");
    assert_eq!(p.take_shorts(), Shorts::NONE);
}
