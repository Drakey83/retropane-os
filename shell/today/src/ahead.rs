//! Memory for what is made ahead (R1198's radar map; the memory rule,
//! R1185, ADR-0011).
//!
//! Rule 0: Android reads ahead into whatever is free and leaves the low
//! memory killer to close apps once that was too much. Here a thing nobody
//! asked for yet never costs one that somebody did: it takes only pages
//! that are free, leaves the largest app's room and the kernel's reserve
//! free after it, and is the first to go when they no longer are.

/// Whether something made ahead may take `takes` pages of the `free` ones:
/// only if the pages always left free (`left`) and the most one app can ask
/// for (`app`) are free after it, so the next app opened or brought back
/// finds its room without another being put away for it.
#[must_use]
pub const fn may_take(free: usize, takes: usize, left: usize, app: usize) -> bool {
    free >= takes + left + app
}

/// Whether it may stay with `free` pages left, nobody having asked for it
/// yet: once an app has taken its room it goes, so the one after that
/// finds its own too.
#[must_use]
pub const fn may_stay(free: usize, left: usize, app: usize) -> bool {
    free >= left + app
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The radar's pages, what is always left free, the largest app's.
    const MAP: usize = 5_652_480 / 4096;
    const LEFT: usize = 256;
    const APP: usize = 256 + 2;

    #[test]
    fn an_app_opened_over_a_map_made_ahead_never_puts_another_away() {
        // from every free count: the map made ahead if it may, then apps of
        // the largest size opened, the map looked at between two as the loop
        // does. Another app is put away only where it would have been with
        // no map at all.
        for start in 0..8_192 {
            let (mut free, mut bare) = (start, start);
            let mut map = may_take(free, MAP, LEFT, APP);
            assert!(!map || free - MAP >= LEFT + APP);
            free -= if map { MAP } else { 0 };
            for _ in 0..32 {
                let put_away = free < APP + LEFT;
                assert_eq!(put_away, bare < APP + LEFT, "{start} pages free");
                if put_away {
                    break;
                }
                (free, bare) = (free - APP, bare - APP);
                if map && !may_stay(free, LEFT, APP) {
                    (free, map) = (free + MAP, false);
                    // and it isn't taken again at once
                    assert!(!may_take(free, MAP, LEFT, APP));
                }
            }
        }
    }
}
