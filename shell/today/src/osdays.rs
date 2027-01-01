//! Weather's day page's hours on the X51v (R476): the loader
//! ([`rp_today::dayload`]) given the card and the one connection the covers
//! and the street map use, a step a pass of the shell's loop.

use crate::lent::Lent;
use rp_hal_pxa27x::rt;
use rp_hal_x51v::devices::RunLog;
use rp_shell::Shell;
use rp_today::dayload::{Did, Loader, With};

/// What it is lent ([`crate::lent`]).
pub const LENT: usize = crate::lent::needs::<Loader>();
static L: Lent<Loader> = Lent::new();
static LINKS: rt::Global<Option<u32>> = rt::Global::new(None);

/// Whether they are coming (the Wi-Fi radio kept awake for them).
#[must_use]
pub fn fetching() -> bool {
    LINKS.with(|l| l.is_some())
}

/// The card's copy, at start.
pub fn kept(shell: &mut Shell, card: &mut Option<(crate::image::Card, u32)>) {
    let Some((c, start)) = card.as_mut() else {
        return;
    };
    rp_hal_x51v::cardsink::settle_sd();
    let used = L.with(Loader::new, |l| l.kept(shell, c, *start));
    if used == Some(true) {
        let _ = rp_logln!(RunLog, "days: the card's hours used (R476)");
    }
}

/// A step.
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn step(
    shell: &mut Shell,
    card: &mut Option<(crate::image::Card, u32)>,
    scratch: &mut [u8],
    busy: bool,
    now: u64,
) {
    let did = L.with(Loader::new, |l| {
        l.pass(
            shell,
            &mut With {
                card: card.as_mut().map(|(c, start)| (c, *start)),
                net: &mut crate::osstreets::Os(&LINKS),
                scratch,
                busy,
                now,
            },
        )
    });
    let _ = match did {
        None | Some(Did::Nothing) => return,
        Some(Did::Asked) => rp_logln!(RunLog, "days: the hours asked for at {now} ms (R476)"),
        Some(Did::Came(n, ms)) => {
            rp_logln!(RunLog, "days: the hours in, {n} bytes in {ms} ms (R476)")
        }
        Some(Did::Missed(n)) => rp_logln!(
            RunLog,
            "days: the hours didn't come at {now} ms ({n} bytes read; R476)"
        ),
        Some(Did::Kept(ok)) => rp_logln!(
            RunLog,
            "days: the hours {} on the card at {now} ms (R476)",
            if ok { "kept" } else { "not kept" }
        ),
    };
}
