//! When a program's timers are due (`mmtimer`): no thread and no clock, so
//! it is tried on the PC.

/// Timers a program may have at once.
pub const MANY: usize = 16;
/// The longest to sleep with none due: a second.
pub const LONGEST: u64 = 3_250_000;

/// One of a program's timers, in the clock's ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timer {
    /// 0: none is here.
    pub id: u32,
    /// The program's function.
    pub run: usize,
    /// What it is given.
    pub user: u32,
    /// When it is next called.
    pub due: u64,
    /// Ticks between two; 0: once.
    pub every: u64,
    /// An event to set (1) or pulse (2), not a function to call.
    pub event: u32,
}

/// No timer.
pub const NONE: Timer = Timer {
    id: 0,
    run: 0,
    user: 0,
    due: 0,
    every: 0,
    event: 0,
};

/// The next one due by `now`, its next beat set; or how long until there is
/// one.
pub fn next(all: &mut [Timer; MANY], now: u64) -> Result<Timer, u64> {
    let live = all.iter_mut().filter(|t| t.id != 0);
    let Some(t) = live.min_by_key(|t| t.due) else {
        return Err(LONGEST);
    };
    if t.due > now {
        return Err(t.due - now);
    }
    let it = *t;
    if it.every == 0 {
        *t = NONE;
    } else {
        // (one left far behind goes on from now)
        t.due += it.every;
        if t.due + 4 * it.every < now {
            t.due = now + it.every;
        }
    }
    Ok(it)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beat_neither_drifts_nor_piles_up() {
        let mut all = [NONE; MANY];
        assert_eq!(next(&mut all, 5).err(), Some(LONGEST));
        let beat = |id, due, every| Timer {
            id,
            run: 1,
            due,
            every,
            ..NONE
        };
        (all[3], all[9]) = (beat(7, 100, 10), beat(8, 104, 0));
        assert_eq!(next(&mut all, 90).err(), Some(10));
        // served late, it is still due every 10 from the first
        assert_eq!(next(&mut all, 103).map(|t| t.id), Ok(7));
        assert_eq!(all[3].due, 110);
        // one that comes once is gone after it
        assert_eq!(next(&mut all, 105).map(|t| t.id), Ok(8));
        assert_eq!(all[9].id, 0);
        assert_eq!(next(&mut all, 105).err(), Some(5));
        // and a long stall is not made up for beat by beat
        assert_eq!(next(&mut all, 900).map(|t| t.id), Ok(7));
        assert_eq!(all[3].due, 910);
    }
}
