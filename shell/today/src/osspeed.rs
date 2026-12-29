//! The link's speed test (R1165; `RP_TODAY_LINK_SPEED`, a test image only):
//! LegacySync's sealed connection run flat out over the dock and over
//! Wi-Fi: down, up and both at once, 60 s each, with a film playing from
//! the card and without. Each round is a line in the run's log. The rounds
//! take themselves from what the X51v is doing: a film playing, the film's;
//! none, the quiet ones; a round the film starts or stops in is done again.
//!
//! Rule 0. A speed test (iperf, a phone's app) runs alone on an idle
//! machine and gives one figure; ours is measured where it will be used,
//! beside a film's decoding, sound and pictures, through the same client,
//! seal and passes a film sent to the PC would go by.

use rp_hal_pxa27x::rt;
use rp_hal_x51v::devices::RunLog;
use rp_player::speed::{Speed, Way};
use rp_today::stream::Now;

use crate::osradio;

/// Whether this image is the test's.
pub const ON: bool = option_env!("RP_TODAY_LINK_SPEED").is_some();

/// A round's length.
const ROUND_MS: u64 = 60_000;
/// Between two rounds: the last one's bytes let through.
const REST_MS: u64 = 4_000;
/// A connection awaited.
const OPEN_MS: u64 = 40_000;
/// Nothing left that can be run now (no film started, no Wi-Fi): waited for
/// this long, then over.
const NOTHING_MS: u64 = 300_000;
/// Tries at one round.
const TRIES: u8 = 3;
/// Pieces each way in one pass at most: the loop's own pace is part of what
/// is measured, and no pass may hold it.
const PASS: usize = 32;
/// The rounds: with a film or not, over Wi-Fi or the dock, each way.
const ROUNDS: usize = 12;

struct Test {
    /// Tries at each round (`TRIES`: no more).
    tried: [u8; ROUNDS],
    /// The round under way.
    round: Option<usize>,
    speed: Speed,
    /// When it was asked for; when its connection was there.
    asked: u64,
    began: Option<u64>,
    links: u32,
    passes: u32,
    slept: (u32, u32, u32),
    /// When the last round ended, or something last could be run.
    rested: u64,
    /// Wi-Fi has an address.
    air: bool,
    over: bool,
}

static T: rt::Global<Test> = rt::Global::new(Test {
    tried: [0; ROUNDS],
    round: None,
    speed: Speed::new(Way::Down),
    asked: 0,
    began: None,
    links: 0,
    passes: 0,
    slept: (0, 0, 0),
    rested: 0,
    air: false,
    over: false,
});

/// Round `k`: with a film, over the dock, its way.
const fn of(k: usize) -> (bool, bool, Way) {
    (k >= 6, k % 6 < 3, Way::ALL[k % 3])
}

/// Wi-Fi's address came or went.
pub fn linked(on: bool) {
    T.with(|t| t.air = on);
}

/// Whether a round goes over Wi-Fi now (its radio held awake, as for a
/// recording sent).
pub fn on_air() -> bool {
    ON && T.with(|t| t.round.is_some_and(|k| !of(k).1))
}

/// Whether every round had its turn.
pub fn over() -> bool {
    ON && T.with(|t| t.over)
}

fn slept() -> (u32, u32, u32) {
    let (slept, woke) = rt::slept();
    (rt::ticks(), slept, woke)
}

/// The share asleep since `from`, in a thousand, as the log says it. The
/// count is a build's own choice (`RP_TODAY_SLEEP_LOG`): it has never run
/// on the X51v, and a docked run hung in a timed sleep (C126), so the
/// test's own image leaves it off and says so.
struct Asleep((u32, u32, u32));

impl core::fmt::Display for Asleep {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let counted = crate::image::SLEEP_LOG;
        match crate::osbatt::asleep(self.0, slept(), rt::TICK_HZ).filter(|_| counted) {
            Some(s) => write!(f, "asleep {} in a thousand", s.0),
            None => f.write_str("sleep not counted"),
        }
    }
}

/// A pass of the test at `now` (ms).
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn step(now: u64) {
    let film = crate::image::film_playing();
    let Some(k) = T.with(|t| t.round) else {
        return next(film, now);
    };
    let (with, dock, way) = of(k);
    let (state, links, by_dock) = osradio::speed_at();
    let began = T.with(|t| {
        if t.began.is_none() && state == Now::Playing {
            (t.began, t.links, t.slept) = (Some(now), links, slept());
        }
        t.began
    });
    let lost = match began {
        None if now.saturating_sub(T.with(|t| t.asked)) > OPEN_MS => Some("no connection"),
        None => None,
        Some(_) if state != Now::Playing || links != T.with(|t| t.links) => Some("lost"),
        Some(_) if by_dock != dock => Some("the other road taken"),
        Some(_) if film != with => Some("the film started or stopped"),
        Some(_) => None,
    };
    if let Some(why) = lost {
        let _ = rp_logln!(
            RunLog,
            "speed: {}, {}{}: {why} at {now} ms ({state:?})",
            if dock { "dock" } else { "wi-fi" },
            way.name(),
            if with { ", film" } else { "" }
        );
        // (the film's own doing costs the round no try)
        return end(k, film == with, false, now);
    }
    let Some(from) = began else { return };
    // (a piece a lock: no interrupt waits for a pass)
    for _ in 0..PASS {
        if !T.with(|t| osradio::speed_piece(&mut t.speed, now)) {
            break;
        }
    }
    T.with(|t| t.passes += 1);
    if now.saturating_sub(from) >= ROUND_MS {
        let ms = now - from;
        T.with(|t| {
            let (up, down) = (&t.speed.up, &t.speed.down);
            let _ = rp_logln!(
                RunLog,
                "speed: {}, {}{}: {ms} ms, down {} B/s (longest gap {} ms{}), up {} B/s (longest gap {} ms), {} passes, {}",
                if dock { "dock" } else { "wi-fi" },
                way.name(),
                if with { ", film" } else { "" },
                down.rate(ms),
                down.gap,
                if down.wrong { ", PIECES LOST" } else { "" },
                up.rate(ms),
                up.gap,
                t.passes,
                Asleep(t.slept)
            );
        });
        end(k, true, true, now);
    }
}

/// Round `k` over: `done`, or only tried once more if `counted`.
fn end(k: usize, counted: bool, done: bool, now: u64) {
    osradio::side_done();
    T.with(|t| {
        (t.round, t.rested) = (None, now);
        if done {
            t.tried[k] = TRIES;
        } else if counted {
            t.tried[k] += 1;
        }
    });
}

/// The next round that can be run now begun.
fn next(film: bool, now: u64) {
    let docked = osradio::is_docked();
    let k = T.with(|t| {
        if now.saturating_sub(t.rested) < REST_MS || t.over {
            return None;
        }
        let can = |k: usize| {
            let (with, dock, _) = of(k);
            t.tried[k] < TRIES && with == film && if dock { docked } else { t.air }
        };
        let k = (0..ROUNDS).find(|&k| can(k));
        let left = t.tried.iter().any(|&n| n < TRIES);
        if k.is_none() && (!left || now.saturating_sub(t.rested) > NOTHING_MS) {
            t.over = true;
            let _ = rp_logln!(
                RunLog,
                "speed: over at {now} ms, {} of {ROUNDS} rounds had their turn",
                t.tried.iter().filter(|&&n| n == TRIES).count()
            );
        }
        k
    });
    let Some(k) = k else { return };
    let (_, dock, way) = of(k);
    if osradio::speed_open(way, !dock) {
        T.with(|t| {
            (t.round, t.speed, t.asked) = (Some(k), Speed::new(way), now);
            (t.began, t.passes) = (None, 0);
        });
    }
}
