//! Whether the dock's relay is there (R406).
//!
//! Run today-0015 (2026-11-24) counted the link up from the port's DTR
//! alone: Windows had the port open with no relay reading, so every
//! question waited its full 20 s (19 of them, none answered), and the
//! open program was never told "no connection" (R398's NO_LINK waits for
//! the link down). The ways known: a serial link's DTR (what we had: it
//! says a program opened the port, not that one reads it); ActiveSync's
//! keep-alive over its own network link; TCP's keep-alive (minutes apart,
//! for idle sockets). Ours: the device asks `RPNET PING` whenever nothing
//! else is in flight and the relay hasn't been heard for
//! [`PING_EVERY_MS`]; any answer is the relay heard, and the link is up
//! only while it was heard within [`FRESH_MS`] (or a question sent while
//! it was is still being answered: a slow web fetch keeps it up). A
//! missing relay is found within ~2 s and said once; a present one costs
//! an 11-byte line and a 12-byte answer every 1.5 s, only while idle.

/// With nothing in flight, the relay is pinged this long after it was
/// last heard.
pub const PING_EVERY_MS: u64 = 1_500;
/// A ping unanswered this long: the relay isn't there.
pub const PING_TIMEOUT_MS: u64 = 2_000;
/// Heard within this, the link is up.
pub const FRESH_MS: u64 = 4_000;
/// The ping's line.
pub const PING: &[u8] = b"RPNET PING\n";

/// When the relay was last heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    at: Option<u64>,
}

impl Heard {
    /// Not heard yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { at: None }
    }

    /// An answer (any) came at `now`.
    pub fn answered(&mut self, now: u64) {
        self.at = Some(now);
    }

    /// The ping went unanswered: not there.
    pub fn lost(&mut self) {
        self.at = None;
    }

    /// Whether to ping now (nothing else in flight).
    #[must_use]
    pub fn ping_due(&self, now: u64) -> bool {
        self.at.is_none_or(|h| now.wrapping_sub(h) >= PING_EVERY_MS)
    }

    /// Whether the link is up: heard recently, or a question (not the
    /// ping) is still being answered.
    #[must_use]
    pub fn up(&self, now: u64, question_out: bool) -> bool {
        question_out || self.at.is_some_and(|h| now.wrapping_sub(h) < FRESH_MS)
    }
}

/// The PC's "back to the loader" (`cargo xtask home`, the owner 2026-12-05:
/// "make you being able to do this a high priority"): the relay sends it
/// between answers. Development only: it does what the Start menu's
/// "back to the loader" does, in the images that have that entry.
pub const HOME: &[u8] = b"RPCMD HOME\n";

/// Finds [`HOME`] in the bytes heard between answers.
#[derive(Clone, Copy, Debug, Default)]
pub struct Command {
    at: usize,
}

impl Command {
    /// One byte heard; true when it completes the line.
    pub fn feed(&mut self, b: u8) -> bool {
        if b == HOME[self.at] {
            self.at += 1;
            if self.at == HOME.len() {
                self.at = 0;
                return true;
            }
        } else {
            self.at = usize::from(b == HOME[0]);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_line_is_found_whole_and_only_whole() {
        let mut c = Command::default();
        let hits = |c: &mut Command, s: &[u8]| s.iter().filter(|&&b| c.feed(b)).count();
        assert_eq!(hits(&mut c, b"RPCMD HOME\n"), 1);
        assert_eq!(hits(&mut c, b"RRPCMD HOME\nxx"), 1, "a stray R before it");
        assert_eq!(hits(&mut c, b"RPCMD HOM\nRPCMD HOMEX\n"), 0);
        assert_eq!(hits(&mut c, b"RPNET 200 0\n"), 0);
        // Split across reads.
        assert_eq!(hits(&mut c, b"RPCMD "), 0);
        assert_eq!(hits(&mut c, b"HOME\n"), 1);
    }

    #[test]
    fn never_heard_is_down_and_pings_at_once() {
        let h = Heard::new();
        assert!(!h.up(0, false));
        assert!(h.ping_due(0));
    }

    #[test]
    fn a_heard_relay_is_up_until_fresh_runs_out() {
        let mut h = Heard::new();
        h.answered(10_000);
        assert!(h.up(10_000, false));
        assert!(h.up(10_000 + FRESH_MS - 1, false));
        assert!(!h.up(10_000 + FRESH_MS, false), "the edge: down");
        assert!(!h.ping_due(10_000 + PING_EVERY_MS - 1));
        assert!(h.ping_due(10_000 + PING_EVERY_MS));
    }

    #[test]
    fn a_ping_every_interval_keeps_it_up_and_one_lost_takes_it_down() {
        let mut h = Heard::new();
        let mut t = 0;
        for _ in 0..10 {
            assert!(h.ping_due(t));
            h.answered(t + 20);
            t += PING_EVERY_MS + 20;
            assert!(h.up(t, false));
        }
        // Unanswered: down at once, pinged again.
        h.lost();
        assert!(!h.up(t + PING_TIMEOUT_MS, false));
        assert!(h.ping_due(t + PING_TIMEOUT_MS));
    }

    #[test]
    fn a_slow_answer_keeps_the_link_up_past_fresh() {
        let mut h = Heard::new();
        h.answered(0);
        assert!(h.up(60_000, true), "a question out: up");
        assert!(!h.up(60_000, false));
    }

    #[test]
    fn the_clock_wrapping_keeps_the_sums_right() {
        let mut h = Heard::new();
        h.answered(u64::MAX - 100);
        assert!(h.up(200, false));
        assert!(!h.ping_due(200));
        assert!(h.ping_due(PING_EVERY_MS));
    }

    #[test]
    fn the_ping_is_a_relay_line() {
        assert!(PING.starts_with(b"RPNET ") && PING.ends_with(b"\n"));
        assert!(!PING[..PING.len() - 1].contains(&b'\n'));
    }
}
