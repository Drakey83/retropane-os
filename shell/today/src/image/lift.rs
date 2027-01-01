//! The light follows the picture on a page left alone (R1489): the sums are
//! [`rp_today::lift`]'s, when is here. Off in every kit until it has been
//! measured on the X51v and looked at: built by `RP_LIGHT_FOLLOWS`, and for
//! the measuring run ([`draws`]), whose own state asks for it.
//!
//! Rule 0: Windows Mobile's light stands where it was set. Ours counts a page
//! once, when nothing has been drawn for [`SETTLED_MS`]; a small change (a
//! clock's minute) keeps the light until the page is counted again, and a
//! touch or a movement has the whole light back in the same pass.
//!
//! What fails: a page brighter than the last one counted is short of light for
//! [`SETTLED_MS`] at most; a crash leaves the light low and the picture lifted,
//! which still reads.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_today::lift::{Count, FULL};

const FORCED: bool = option_env!("RP_LIGHT_FOLLOWS").is_some();
pub(super) const ON: bool = FORCED || draws::ON;

/// No frame for so long: the page is counted.
const SETTLED_MS: u32 = 700;
/// A step down every so often, of [`STEP`] in [`FULL`]: half the light in
/// about two seconds.
const STEP_MS: u32 = 30;
const STEP: u32 = 2;
/// Below so many counts of the light there is little to save, and one count
/// is a step seen.
const LEAST_COUNTS: u32 = 40;
/// One word of the screen in so many is read (a prime, so no column or row of
/// a page is all that is seen): 4,152 words, 8,304 dots.
const EVERY: usize = 37;

struct Now {
    /// The light now and the one the page needs, of [`FULL`].
    light: u32,
    goal: u32,
    /// Since when nothing was drawn, and whether that page has been counted.
    since: Option<u32>,
    counted: bool,
    /// The last step.
    at: u32,
}

static NOW: rt::Global<Now> = rt::Global::new(Now {
    light: FULL,
    goal: FULL,
    since: None,
    counted: false,
    at: 0,
});

/// Once a pass: the light the page is given, of [`FULL`]. `away`: nothing
/// touched, moving or playing; `still`: nothing drawn either; `want`: the
/// light asked for, in counts; `front`: the picture shown.
pub(super) fn pass(
    away: bool,
    still: bool,
    want: u32,
    mem: &impl rp_vram_map::LocalMem,
    front: usize,
    now: u32,
) -> u32 {
    if !ON {
        return FULL;
    }
    let asked = FORCED || draws::follows();
    NOW.with(|n| {
        if !asked || !away || want < LEAST_COUNTS {
            (n.light, n.goal, n.since, n.counted) = (FULL, FULL, None, false);
            return FULL;
        }
        if !still {
            (n.since, n.counted) = (None, false);
            return n.light;
        }
        let since = *n.since.get_or_insert(now);
        if !n.counted && now.wrapping_sub(since) >= SETTLED_MS {
            n.goal = count(mem, front);
            n.counted = true;
            let _ = rp_logln!(RunLog, "light: the page needs {} of {FULL}", n.goal);
        }
        if n.goal > n.light {
            n.light = n.goal;
        } else if n.goal < n.light && now.wrapping_sub(n.at) >= STEP_MS {
            n.light = n.light.saturating_sub(STEP).max(n.goal);
            n.at = now;
        }
        n.light
    })
}

/// The light the picture at `front` needs.
fn count(mem: &impl rp_vram_map::LocalMem, front: usize) -> u32 {
    const PICTURE: usize = 480 * 640 * 2;
    let mut c = Count::new();
    for at in (front..front + PICTURE).step_by(4 * EVERY) {
        if let Some(w) = mem.load(at) {
            c.add(w as u16);
            c.add((w >> 16) as u16);
        }
    }
    c.light()
}

/// Whether it is on its way down: its steps need no line each.
pub(super) fn moving() -> bool {
    ON && NOW.with(|n| n.light != n.goal)
}

/// The part of the light the picture has given up, of [`FULL`].
pub(super) fn given() -> u32 {
    if ON { NOW.with(|n| FULL - n.light) } else { 0 }
}

/// Whether the page shown was counted and has the light it needs.
pub(super) fn followed() -> bool {
    ON && NOW.with(|n| n.counted && n.light == n.goal)
}

/// How long until it has something to do, ms.
pub(super) fn soon(now: u32) -> u32 {
    if !ON {
        return u32::MAX;
    }
    NOW.with(|n| match n.since {
        Some(_) if n.light != n.goal => STEP_MS,
        Some(since) if !n.counted => SETTLED_MS.saturating_sub(now.wrapping_sub(since)).max(1),
        _ => u32::MAX,
    })
}
