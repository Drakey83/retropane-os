//! The stylus's alignment kept (R1151). Until 2026-12-25 every start went
//! back to the numbers of the panel, so an alignment lasted until the
//! next restart and any other Axim's taps landed by its panel's
//! difference from the user's.
//!
//! Rule 0: Windows Mobile keeps its alignment in the registry and trusts it
//! as read; a bad one leaves a screen nobody can tap. Ours keeps one small
//! file with a check, on the storage the OS is installed on, refuses one
//! that would put the screen out of reach
//! ([`Calibration::from_kept`]), and gives it to the games too, which had
//! the fixed numbers as well.

use super::*;

use rp_bt::bonds::Keep as _;
use rp_touch_cal::{KEPT, KEPT_PATH, Point, median};

/// A new alignment not kept yet.
static NEW: rt::Global<Option<Calibration>> = rt::Global::new(None);
/// The kept one read back (once, after start).
static READ: rt::Global<bool> = rt::Global::new(false);
/// When it is read: past the first screen's own reads.
const READ_AT_MS: u64 = 2_000;

/// The align screen gave `new`: to be kept, and what the one before it
/// (`was`) missed the five crosses by (docs/drivers/touch.toml, `accuracy`).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn done(was: Calibration, new: Calibration, points: Option<[Point; 5]>) {
    NEW.with(|n| *n = Some(new));
    // (nothing read back over it)
    READ.with(|r| *r = true);
    if let Some(p) = points {
        let miss = p.map(|p| was.miss(&p));
        let mut by = miss.map(|m| m as u16);
        let _ = rp_logln!(
            RunLog,
            "the align crosses (R1151): the median miss {} px by the alignment before, each {miss:?}",
            median(&mut by)
        );
    }
}

/// The kept alignment read once after start, a new one written, both when
/// nothing on the screen moves and no touch is on (R884).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn pass(
    cal: &mut Calibration,
    shell: &Shell,
    touching: bool,
    card: &mut Option<(Card, u32)>,
    now_ms: u64,
) {
    let due = now_ms > READ_AT_MS && !READ.with(|r| *r);
    if !(due || NEW.with(|n| n.is_some())) || touching || !draw::at_rest(shell) {
        return;
    }
    if let Some(c) = NEW.with(Option::take) {
        let ok = radios::OsFiles::on(card).write(KEPT_PATH, &c.to_kept());
        let _ = writeln!(RunLog, "touch: the alignment kept {ok}");
        return;
    }
    READ.with(|r| *r = true);
    let mut b = [0u8; KEPT];
    let Some(n) = radios::OsFiles::on(card).read(KEPT_PATH, &mut b) else {
        return;
    };
    let c = Calibration::from_kept(&b[..n]);
    let _ = writeln!(
        RunLog,
        "touch: the kept alignment {} at {now_ms} ms",
        if c.is_some() { "in use" } else { "refused" }
    );
    if let Some(c) = c {
        *cal = c;
    }
}
