//! A test image's own (`RP_CLOCK_SOAK=<minutes>`, R1495, ADR-0031): the
//! standby clock up and gone, and the screen out and on, over and over on the
//! X51v with nobody there, then the loader. In the dock, so the voltage stays
//! up by its own rule; the panel's 8 colors, its supplies and the 2700G's
//! sleep are what it wears.
//!
//! Rule 0: the usual soak keeps one beat, so each change finds the last one
//! long over. Ours cuts in at every stage: 300 ms after the page came back, as
//! the face's first frame is on its way, and after a minute of its own.

#[allow(clippy::wildcard_imports)]
use super::*;

const MINUTES: u64 = match option_env!("RP_CLOCK_SOAK") {
    Some(v) => parse_u64(v),
    None => 0,
};
pub(super) const ON: bool = MINUTES > 0;
/// The start, the savings' own 8 s and the pages made ahead are over by then.
const FROM_MS: u64 = 30_000;

#[derive(Clone, Copy, PartialEq)]
enum Is {
    Page,
    Clock,
    Out,
}

/// What is shown, and for how long (ms).
const WAY: [(Is, u32); 14] = [
    (Is::Clock, 6_000),
    (Is::Page, 300),
    (Is::Clock, 200),
    (Is::Page, 2_500),
    (Is::Out, 4_000),
    (Is::Page, 1_000),
    (Is::Clock, 65_000),
    (Is::Out, 90),
    (Is::Page, 700),
    (Is::Clock, 900),
    (Is::Out, 2_000),
    (Is::Clock, 3_000),
    (Is::Page, 40),
    (Is::Out, 160),
];

/// Its place in [`WAY`], when that ends, and the rounds done.
static AT: rt::Global<(usize, u64, u32)> = rt::Global::new((0, FROM_MS, 0));

/// Once a pass: the next of [`WAY`] when it is due.
pub(super) fn step(shell: &mut Shell, now_ms: u64) {
    if !ON || now_ms < AT.with(|a| a.1) {
        return;
    }
    let (is, round) = AT.with(|a| {
        let (is, ms) = WAY[a.0];
        a.0 = (a.0 + 1) % WAY.len();
        a.1 = now_ms + u64::from(ms);
        a.2 += u32::from(a.0 == 0);
        (is, (a.0 == 0).then_some(a.2))
    });
    match is {
        Is::Clock => {
            shell.power_on();
            shell.stand_by();
        }
        Is::Page => shell.power_on(),
        Is::Out => shell.power_off(),
    }
    if let Some(n) = round {
        let _ = rp_logln!(RunLog, "soak: round {n} done at {now_ms} ms");
    }
}

/// Whether its time is up, or the battery at 48 C. Its time ends with the
/// screen out, the hardest place to leave from: what comes next must find it
/// lit.
pub(super) fn over(now_ms: u64) -> bool {
    let out = || AT.with(|a| WAY[(a.0 + WAY.len() - 1) % WAY.len()].0 == Is::Out);
    ON && (now_ms >= MINUTES * 60_000 && out() || grouptest::too_hot())
}
