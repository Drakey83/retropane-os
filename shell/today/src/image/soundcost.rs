//! What a song costs the whole processor (`RP_SOUND_COST=1`, R1339): Today
//! left still and silent, the same with one plain 44.1 kHz stereo song
//! playing, silent again, and back to the loader.
//!
//! Rule 0: Dell's figure is what a counter of the lowest priority lost while
//! his driver played, which keeps the processor busy and hot. Ours is the
//! time the core did not sleep ([`rt::slept`]): interrupts, thread switches,
//! the card's reads and the player all in it, nothing added to be measured.
//! Each of the three is counted ten seconds at a time until two in a row
//! agree, so the figure can't be the system's own work: the X51v's first run
//! (2026-12-31) took a minute-old system's jobs and a page made again after
//! the song for silence, 41 and 38 % awake against the song's 18.

#[allow(clippy::wildcard_imports)]
use super::*;

pub(super) const ON: bool = option_env!("RP_SOUND_COST").is_some();
/// The song, wherever under the card's music it lies.
const NAME: &[u8] = b"rp-cost.wav";
/// Each stretch counted, and what goes before a phase's first one (ms).
const LONG: u32 = 10_000;
const SETTLE: u32 = 6_000;
/// The first silence begins (ms): most of the start's own work is over.
const BEGIN: u32 = 60_000;
/// Two stretches agree this close, in ten thousand, and at most this many
/// are counted for it.
const CLOSE: u32 = 30;
const TRIES: u8 = 12;

#[derive(Clone, Copy)]
struct At {
    /// 0 silence, 1 the song, 2 silence again, 3 over.
    phase: u8,
    /// A stretch is under way.
    on: bool,
    /// Stretches counted in this phase, and the last one's share awake.
    tries: u8,
    last: u32,
    since: u32,
    ticks: u32,
    slept: (u32, u32),
    /// Awake, in ten thousand, of each phase.
    awake: [u32; 3],
    bad: bool,
}

static AT: rt::Global<At> = rt::Global::new(At {
    phase: 0,
    on: false,
    tries: 0,
    last: 0,
    since: 0,
    ticks: 0,
    slept: (0, 0),
    awake: [0; 3],
    bad: false,
});

/// A pass of the loop; whether the run is over.
#[inline(never)]
#[optimize(size)]
pub(super) fn pass(card: &mut Option<(Card, u32)>, tried: &mut bool, now: u32) -> bool {
    let mut at = AT.with(|a| *a);
    if at.since == 0 {
        at.since = BEGIN;
    }
    if at.phase >= 3 {
        return now.wrapping_sub(at.since) as i32 >= 3_000;
    }
    if (now.wrapping_sub(at.since) as i32) < 0 {
        AT.with(|a| *a = at);
        return false;
    }
    if at.on {
        let k = usize::from(at.phase);
        let s = rt::slept();
        let all = rt::ticks().wrapping_sub(at.ticks);
        let asleep = s.0.wrapping_sub(at.slept.0).min(all);
        let awake = (u64::from(all - asleep) * 10_000 / u64::from(all.max(1))) as u32;
        let sounding = sound::with(|p| p.music.as_ref().is_some_and(|m| m.sounding()));
        let _ = rp_logln!(
            RunLog,
            "sound cost: {}: awake {}.{:02} % of {} ms, {} sleeps, a song sounding {sounding}",
            ["silence", "the song", "silence again"][k],
            awake / 100,
            awake % 100,
            all / TICKS_MS,
            s.1.wrapping_sub(at.slept.1)
        );
        // who had the CPU meanwhile (a still page's own code is 3 % of the
        // 12 it is awake, 2026-12-31)
        for (id, priority, t) in rp_kernel_os::shell_ran() {
            if t > 0 {
                let _ = rp_logln!(
                    RunLog,
                    "sound cost: thread {id} (priority {priority}) had {} us",
                    t / 13 * 4
                );
            }
        }
        let [irqs, switches] = rp_kernel_os::shell_counts();
        let _ = rp_logln!(
            RunLog,
            "sound cost: {irqs} interrupts and {switches} switches so far, {} ms asleep in it",
            asleep / TICKS_MS
        );
        if sounding != (at.phase == 1) {
            let _ = rp_logln!(RunLog, "sound cost: BAD, no figure: not as it was to be");
            at.bad = true;
        }
        at.tries += 1;
        let agreed = at.tries > 1 && awake.abs_diff(at.last) <= CLOSE;
        if !agreed && at.tries >= TRIES {
            let _ = rp_logln!(
                RunLog,
                "sound cost: BAD, no figure: no two stretches agreed"
            );
            at.bad = true;
        }
        if agreed || at.bad {
            at.awake[k] = awake.midpoint(at.last);
            (at.phase, at.tries, at.since) = (at.phase + 1, 0, now + SETTLE);
            at.on = false;
            match k {
                0 => play(card, tried),
                1 => sound::with(|p| {
                    if let Some(m) = p.music.as_mut() {
                        m.stop("stopped by the sound's cost");
                    }
                }),
                _ if !at.bad => {
                    let quiet = at.awake[0].midpoint(at.awake[2]);
                    let c = at.awake[1].saturating_sub(quiet);
                    let _ = rp_logln!(RunLog, "BENCH sound_cpu_whole {}.{:02} %", c / 100, c % 100);
                }
                _ => {}
            }
            AT.with(|a| *a = at);
            return false;
        }
        at.last = awake;
    }
    let _ = rp_kernel_os::shell_ran();
    (at.ticks, at.slept) = (rt::ticks(), rt::slept());
    (at.on, at.since) = (true, now + LONG);
    AT.with(|a| *a = at);
    false
}

/// The song found by its name and started at the unattended runs' level.
#[inline(never)]
#[optimize(size)]
fn play(card: &mut Option<(Card, u32)>, tried: &mut bool) {
    if !core::mem::replace(tried, true) {
        *card = take_card();
    }
    let started = sound::with(|p| {
        let (Some(m), Some((c, start))) = (p.music.as_mut(), card.as_mut()) else {
            return Err("no player or no card");
        };
        for n in 0..=u8::MAX {
            let song = rp_player::cardfiles::open(&mut *c, *start, b"mus", usize::from(n))?;
            rt::check_in();
            if song.name() == NAME {
                m.volume = player::TEST_VOLUME.unwrap_or(5).min(5);
                // over and over: a stretch more is one more round of it
                m.queue.set(&[[n, 0]], 0, 1);
                m.queue.set_repeat(rp_player::queue::Repeat::One);
                return m.start(c, *start, n);
            }
        }
        Err("not among the first 256 songs")
    });
    let _ = rp_logln!(RunLog, "sound cost: the song started: {started:?}");
}
