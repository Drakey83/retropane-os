//! The system's jobs in the shell's loop (R787a, out of `fn main`): the
//! organiser's store, the system's changes (wallpaper, Classic, packs),
//! and the way back to the loader.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The organiser's store (docs/design/pim-store.md), while nothing moves:
/// its load a piece a pass (32 KiB), then each change's sectors one a
/// pass, written in place.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn organiser_pass(
    still: bool,
    org: &Option<rp_today::organiser::Files>,
    card: &mut Option<(crate::image::Card, u32)>,
    shell: &mut Shell,
    org_load: &mut (usize, u32),
    org_buf: &mut [u8],
    org_saved: &mut (u32, u32),
    org_stall_logged: &mut bool,
) {
    // The organiser's store (docs/design/pim-store.md), while
    // nothing moves: its load a piece a pass (32 KiB), then each
    // change's sectors one a pass, written in place. A save isn't
    // logged (a line mid-run is a card write in the loop, C59): the
    // totals are in the run's last lines.
    if still
        && let (Some(files), Some((c, _))) = (org.as_ref(), card.as_mut())
        && let Some(s) = shell.pim()
    {
        if !s.loaded() {
            rp_hal_x51v::cardsink::settle_sd();
            let t0 = rt::ticks();
            org_load.0 += rp_today::organiser::load(&mut *c, files, s, org_buf);
            org_load.1 += rt::ticks().wrapping_sub(t0) / 13 * 4;
            if s.loaded() {
                let n = s.len();
                shell.pim_loaded();
                let _ = writeln!(
                    RunLog,
                    "organiser: loaded, {n} records ({} sectors read in {} us)",
                    org_load.0, org_load.1
                );
            }
        } else if s.dirty() && !s.stalled() {
            rp_hal_x51v::cardsink::settle_sd();
            let t0 = rt::ticks();
            let (n, failed) = rp_today::organiser::save(&mut *c, files, s, 1);
            org_saved.0 += n as u32;
            org_saved.1 = org_saved.1.max(rt::ticks().wrapping_sub(t0) / 13 * 4);
            if failed && s.stalled() && !*org_stall_logged {
                *org_stall_logged = true;
                let _ = writeln!(
                    RunLog,
                    "organiser: the card refused three writes; the changes stay in RAM and are tried again each minute"
                );
            }
        }
    }
}
