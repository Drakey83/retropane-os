//! Whose a hold is (R847, O5 P6b): a guarded call that faults ends with no
//! destructor run, so what it held (a [`Global`](crate::global::Global), a
//! [`Lend`](crate::global::Lend)) stayed marked held for good, and the next
//! to ask for it panicked or waited for ever: storage's worker reads a song
//! with the player's parts held, so one fault in the card's driver there
//! stopped the OS.
//!
//! What others do: Linux ends the task and leaves its locks held (an oops,
//! then a hang); Rust's `std` poisons a mutex by unwinding, whose tables
//! would cost the image its size; robust futexes keep a list of the locks
//! held, a write or two at every lock. Ours marks a hold with the guarded
//! call it was taken in, in the word that already said "held": taking and
//! giving back cost what they did, and only a hold found taken asks whether
//! its call is still under way.

/// The mark of a hold taken outside every guarded call: always someone's.
pub const OUTSIDE: u32 = 1;

/// The mark for the guarded call `token` (0: none under way).
#[cfg_attr(not(target_os = "none"), allow(dead_code))]
pub const fn mark(token: u32) -> u32 {
    token | OUTSIDE
}

/// Guarded calls under way at once, over all threads.
const CALLS: usize = 16;

/// The guarded calls under way. A token is its place here, a count that
/// makes each new one's differ, and bit 0 set (never 0, never
/// [`OUTSIDE`]).
#[cfg_attr(not(target_os = "none"), allow(dead_code))]
pub struct Live {
    calls: [u32; CALLS],
    count: u32,
}

#[cfg_attr(not(target_os = "none"), allow(dead_code))]
impl Live {
    pub const fn new() -> Self {
        Self {
            calls: [0; CALLS],
            count: 0,
        }
    }

    /// A call begins: its token. `None`: no place left.
    pub fn begin(&mut self) -> Option<u32> {
        let at = self.calls.iter().position(|&t| t == 0)?;
        // 27 bits, never 0: a hold left by a fault is asked about long
        // before 134 million more calls
        self.count = (self.count + 1) & 0x07FF_FFFF;
        if self.count == 0 {
            self.count = 1;
        }
        let token = self.count << 5 | (at as u32) << 1 | 1;
        self.calls[at] = token;
        Some(token)
    }

    /// It ended, returned or faulted.
    pub fn end(&mut self, token: u32) {
        if let Some(c) = self.calls.get_mut((token >> 1 & 0xF) as usize)
            && *c == token
        {
            *c = 0;
        }
    }

    /// Whether a hold so marked is someone's: taken outside every guarded
    /// call, or in one still under way.
    pub fn live(&self, mark: u32) -> bool {
        mark == OUTSIDE || self.calls[(mark >> 1 & 0xF) as usize] == mark
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hold_is_nobody_s_once_its_call_ends() {
        let mut l = Live::new();
        assert!(l.live(mark(0)), "taken outside every call: always held");
        let outer = l.begin().unwrap();
        let inner = l.begin().unwrap();
        assert!(l.live(mark(outer)) && l.live(mark(inner)));
        l.end(inner);
        assert!(l.live(mark(outer)), "the outer call is still under way");
        assert!(!l.live(mark(inner)));
        // the next call in the same place isn't taken for the one that ended
        let next = l.begin().unwrap();
        assert_ne!(next, inner);
        assert!(l.live(mark(next)) && !l.live(mark(inner)));
        // ending the old one again ends nothing
        l.end(inner);
        assert!(l.live(mark(next)));
        l.end(next);
        l.end(outer);
        assert!(!l.live(mark(outer)) && l.live(OUTSIDE));
    }

    #[test]
    fn a_full_table_says_so_and_the_count_wraps_past_zero() {
        let mut l = Live::new();
        let all: [u32; CALLS] = core::array::from_fn(|_| l.begin().unwrap());
        assert_eq!(l.begin(), None);
        assert!(all.iter().all(|&t| t != 0 && t != OUTSIDE && l.live(t)));
        l.end(all[7]);
        l.count = 0x07FF_FFFF;
        let t = l.begin().unwrap();
        assert!(t != OUTSIDE && l.live(t) && !l.live(all[7]));
    }
}
