//! Whether the dock's relay is there (R406).
//!
//! Run today-0015 (2026-11-24) counted the link up from the port's DTR
//! alone: Windows had the port open with no relay reading, so every
//! question waited its full 20 s (19 of them, none answered), and the
//! open program was never told no connection (R398's NO_LINK waits for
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
/// With nobody there on the battery (three pings in a row unanswered since
/// the port opened), only this often: the port still reads as open with the
/// cable gone, and each ping cost some 20 wakes to nobody, 172 to 241 a
/// minute under a still screen (kit 22.1 on the X51v, today-0303, R659).
/// Docked, or with the port opened anew, as quick as ever.
pub const PING_ALONE_MS: u64 = 15_000;
/// So many unanswered in a row: nobody there.
const ALONE: u8 = 3;
/// Heard within this, the link is up.
pub const FRESH_MS: u64 = 4_000;
/// The ping's line.
pub const PING: &[u8] = b"RPNET PING\n";

/// Whether a PC is on the cable now, by the USB frame number.
///
/// The X51v's port has no cable pin we can trust (docs/hw/udc.md), and the
/// controller keeps its configuration and the port's DTR after the cable is
/// gone: kit 22.1 went on pinging nobody for the whole of its run off the
/// dock (today-0303), and Dell's low voltage, held up by "a PC on the port",
/// would never have come. Rule 0: the usual answer is the controller's
/// suspend interrupt, a flag to keep in step; the PC's own millisecond count
/// needs none: it moves while a PC is there and stands when not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cable {
    frame: u32,
    /// It has moved at all: until then nothing is known, and the
    /// controller's word stands (an emulated port may count nothing).
    counts: bool,
    moved_at: u64,
    /// Looks since it last moved.
    looks: u8,
}

/// The frame number still this long, and for [`GONE_LOOKS`] looks (one long
/// pass is no proof): the cable is out.
pub const GONE_MS: u64 = 500;
const GONE_LOOKS: u8 = 3;

impl Cable {
    /// Not looked at yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            frame: u32::MAX,
            counts: false,
            moved_at: 0,
            looks: 0,
        }
    }

    /// The frame number is `frame` at `now`.
    pub fn look(&mut self, frame: u32, now: u64) {
        if frame == self.frame {
            self.looks = self.looks.saturating_add(1);
        } else {
            self.counts |= self.frame != u32::MAX;
            (self.frame, self.moved_at, self.looks) = (frame, now, 0);
        }
    }

    /// Whether the cable is out at `now`.
    #[must_use]
    pub fn out(&self, now: u64) -> bool {
        self.counts && self.looks >= GONE_LOOKS && now.wrapping_sub(self.moved_at) >= GONE_MS
    }
}

/// When the relay was last heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    at: Option<u64>,
    /// Pings unanswered in a row, and when the last was given up.
    missed: u8,
    lost_at: u64,
}

impl Heard {
    /// Not heard yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            at: None,
            missed: 0,
            lost_at: 0,
        }
    }

    /// An answer (any) came at `now`.
    pub fn answered(&mut self, now: u64) {
        (self.at, self.missed) = (Some(now), 0);
    }

    /// The ping went unanswered by `now`: not there.
    pub fn lost(&mut self, now: u64) {
        (self.at, self.lost_at) = (None, now);
        self.missed = self.missed.saturating_add(1);
    }

    /// The port is closed or not set up: whoever opens it next is asked at
    /// once.
    pub fn closed(&mut self) {
        self.missed = 0;
    }

    /// Whether to ping now (nothing else in flight); `battery`: off the
    /// dock's power.
    #[must_use]
    pub fn ping_due(&self, now: u64, battery: bool) -> bool {
        if battery && self.missed >= ALONE {
            return now.wrapping_sub(self.lost_at) >= PING_ALONE_MS;
        }
        self.at.is_none_or(|h| now.wrapping_sub(h) >= PING_EVERY_MS)
    }

    /// Whether the link is up: heard recently, or a question (not the
    /// ping) is still being answered.
    #[must_use]
    pub fn up(&self, now: u64, question_out: bool) -> bool {
        question_out || self.at.is_some_and(|h| now.wrapping_sub(h) < FRESH_MS)
    }
}

/// The bytes of a question given up on, passed over when they come after
/// all.
///
/// The relay takes one question at a time and answers in order, and an
/// answer says nothing of whose it is: one later than the 20 s a question
/// waits was taken for the next question's (a page for a cover, a
/// station's bytes for a forecast). Usual is a number on every question
/// and its answer; ours costs nothing on the wire and works with every
/// relay since R564: after a question is given up on only pings go, and
/// the ping's answer (the PC's time, a form no other answer has) can only
/// come after the late one, so everything before it is dropped, whole,
/// cut short or never sent. Pings unanswered before the question are
/// answered before it too: as many answers are let by first, so the one
/// that settles it is of a ping sent since (a ping lost for good costs one
/// more round, never the link).
#[derive(Clone, Copy, Debug, Default)]
pub struct Late {
    on: bool,
    /// Pings that may still be unanswered.
    pings: u8,
    /// Their answers still let by before one settles it.
    older: u8,
    /// The last bytes since a line's end.
    tail: [u8; Late::TAIL],
    n: usize,
}

impl Late {
    /// The longest answer to a ping (its time and offset in full).
    const TAIL: usize = 32;

    /// Nothing owed.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            on: false,
            pings: 0,
            older: 0,
            tail: [0; Self::TAIL],
            n: 0,
        }
    }

    /// A question was given up on: its answer may still come.
    pub const fn begin(&mut self) {
        if !self.on {
            (self.on, self.n, self.older) = (true, 0, self.pings);
        }
    }

    /// A ping goes; `up`: the relay was heard since the last one, so it
    /// had answered every one before.
    pub const fn pinged(&mut self, up: bool) {
        self.pings = if up { 1 } else { self.pings.saturating_add(1) };
    }

    /// A ping's answer came while nothing was given up on.
    pub const fn ponged(&mut self) {
        self.pings = self.pings.saturating_sub(1);
    }

    /// A question was answered: the relay had answered every ping before.
    pub const fn answered(&mut self) {
        self.pings = 0;
    }

    /// Whether an answer may still come: nothing but pings is asked, and
    /// what is heard goes to [`Self::feed`].
    #[must_use]
    pub const fn on(&self) -> bool {
        self.on
    }

    /// One byte heard: the PC's time once the ping's answer is in, and
    /// nothing is owed any more.
    pub fn feed(&mut self, b: u8) -> Option<(i64, i32)> {
        if b != b'\n' {
            if self.n == Self::TAIL {
                self.tail.copy_within(1.., 0);
                self.n -= 1;
            }
            self.tail[self.n] = b;
            self.n += 1;
            return None;
        }
        // (a late body has no line's end of its own: its last bytes may
        // stand before the ping's answer)
        let line = &self.tail[..core::mem::take(&mut self.n)];
        let time = (0..line.len()).find_map(|k| crate::clock::from_ping(&line[k..]))?;
        self.ponged();
        if self.older > 0 {
            self.older -= 1;
            return None;
        }
        self.on = false;
        Some(time)
    }
}

/// The PC's "back to the loader" (`cargo xtask home`, 2026-12-05): the
/// relay sends it between answers. Development only: it does what the Start
/// menu's "back to the loader" does, in the images that have that entry.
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

    const PONG: &[u8] = b"RPNET 200 0 1798256611 -360\n";

    /// All of `wire` heard after a question was given up on: how much was
    /// passed over with the ping's answer, if that came.
    fn passed(wire: &[u8]) -> Option<usize> {
        let mut l = Late::new();
        l.begin();
        let k = wire.iter().position(|&b| {
            assert!(l.on());
            l.feed(b).is_some_and(|t| t == (1_798_256_611, -360))
        })?;
        assert!(!l.on(), "settled");
        Some(k + 1)
    }

    /// A late answer, whole, refused, cut short anywhere or never sent,
    /// ends with the ping's; the next question's answer isn't touched.
    #[test]
    fn a_late_answer_ends_at_the_ping_s() {
        let body: std::vec::Vec<u8> = (0..700u32).map(|i| (i * 31 % 256) as u8).collect();
        let whole = [&b"RPNET 200 700\n"[..], &body].concat();
        let next = b"RPNET 200 3\nabc";
        for k in 0..=whole.len() {
            let wire = [&whole[k..], PONG, next].concat();
            assert_eq!(
                passed(&wire),
                Some(whole.len() - k + PONG.len()),
                "from {k}"
            );
            let wire = [&whole[..k], PONG, next].concat();
            assert_eq!(passed(&wire), Some(k + PONG.len()), "cut at {k}");
        }
        assert_eq!(
            passed(&[b"RPNET 410 0\n", PONG].concat()),
            Some(12 + PONG.len())
        );
        assert_eq!(passed(b"RPCMD HOME\nRPNET 200 0\nRPNET 404 0\n"), None);
    }

    /// Two pings unanswered before a question that is given up on too: their
    /// answers come first, then its late page, and only the answer of a
    /// ping sent since settles it.
    #[test]
    fn older_pings_answers_don_t_settle_a_late_page() {
        let page = [&b"RPNET 200 300\n"[..], &[b'x'; 300]].concat();
        let mut l = Late::new();
        l.pinged(false);
        l.pinged(false);
        l.begin();
        l.pinged(false);
        let wire = [PONG, PONG, &page, PONG, b"RPNET 200 3\nabc"].concat();
        let k = wire.iter().position(|&b| l.feed(b).is_some());
        assert_eq!(k, Some(3 * PONG.len() + page.len() - 1));

        // one of them lost for good: one more ping, and it settles
        let mut l = Late::new();
        l.pinged(false);
        l.pinged(false);
        l.begin();
        let heard = |l: &mut Late, w: &[u8]| w.iter().any(|&b| l.feed(b).is_some());
        assert!(!heard(&mut l, &[PONG, &page, PONG].concat()));
        assert!(heard(&mut l, PONG));

        // answered since, or a question was: nothing older is owed
        for clear in [Late::answered as fn(&mut Late), |l| l.pinged(true)] {
            let mut l = Late::new();
            l.pinged(false);
            l.pinged(false);
            clear(&mut l);
            l.ponged();
            l.begin();
            assert!(heard(&mut l, &[&page, PONG].concat()));
        }
    }

    /// Nothing else the relay says ends it: other answers, a body that
    /// looks like one, a ping's cut short.
    #[test]
    fn only_the_ping_s_answer_settles_it() {
        for w in [
            &b"RPNET 200 0\n"[..],
            b"RPNET 200 27\n",
            b"RPNET 200 0 1798256611\n",
            b"RPNET 200 0 1798256611 -360",
            b"RPNET 200 0 5 0\n",
            b"RPNET 502 0\n",
        ] {
            assert_eq!(passed(w), None, "{w:?}");
        }
        assert!(!Late::new().on(), "nothing owed at the start");
    }

    #[test]
    fn the_cable_is_out_once_the_pc_stops_counting() {
        let mut c = Cable::new();
        // never seen to count: nothing is known
        for t in 0..100 {
            c.look(0, t * 50);
        }
        assert!(!c.out(5_000));
        // counting, looked at as seldom as the loop ever does
        for t in (5_000..60_000).step_by(250) {
            c.look((t & 0x7FF) as u32, t);
            assert!(!c.out(t));
        }
        // one long pass is no cable pulled
        c.look(99, 70_000);
        assert!(!c.out(70_000));
        for t in [70_050, 70_100, 70_300] {
            c.look(99, t);
            assert!(!c.out(t), "too soon");
        }
        c.look(99, 70_550);
        assert!(c.out(70_550));
        c.look(100, 80_000);
        assert!(!c.out(80_000), "back in: at once");
    }

    #[test]
    fn never_heard_is_down_and_pings_at_once() {
        let h = Heard::new();
        assert!(!h.up(0, false));
        assert!(h.ping_due(0, false));
    }

    #[test]
    fn a_heard_relay_is_up_until_fresh_runs_out() {
        let mut h = Heard::new();
        h.answered(10_000);
        assert!(h.up(10_000, false));
        assert!(h.up(10_000 + FRESH_MS - 1, false));
        assert!(!h.up(10_000 + FRESH_MS, false), "the edge: down");
        assert!(!h.ping_due(10_000 + PING_EVERY_MS - 1, false));
        assert!(h.ping_due(10_000 + PING_EVERY_MS, false));
    }

    #[test]
    fn a_ping_every_interval_keeps_it_up_and_one_lost_takes_it_down() {
        let mut h = Heard::new();
        let mut t = 0;
        for _ in 0..10 {
            assert!(h.ping_due(t, false));
            h.answered(t + 20);
            t += PING_EVERY_MS + 20;
            assert!(h.up(t, false));
        }
        // Unanswered: down at once, pinged again.
        h.lost(t);
        assert!(!h.up(t + PING_TIMEOUT_MS, false));
        assert!(h.ping_due(t + PING_TIMEOUT_MS, false));
    }

    /// On the battery with nobody there: a ping each 15 s, and whoever
    /// answers one, docks, or opens the port is heard at the old pace.
    #[test]
    fn alone_on_the_battery_it_asks_seldom() {
        let mut h = Heard::new();
        let (mut t, mut pings) = (0u64, 0);
        while t < 60_000 {
            if h.ping_due(t, true) {
                pings += 1;
                t += PING_TIMEOUT_MS;
                h.lost(t);
            }
            t += 50;
        }
        assert!(pings <= 6, "{pings} in a minute, 30 before");
        assert!(h.ping_due(t, false), "docked: at once");
        h.answered(t);
        assert!(h.ping_due(t + PING_EVERY_MS, true), "heard: as ever");
        for _ in 0..3 {
            h.lost(t);
        }
        assert!(!h.ping_due(t + 1_000, true));
        h.closed();
        assert!(h.ping_due(t + 1_000, true), "opened anew: at once");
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
        assert!(!h.ping_due(200, false));
        assert!(h.ping_due(PING_EVERY_MS, false));
    }

    #[test]
    fn the_ping_is_a_relay_line() {
        assert!(PING.starts_with(b"RPNET ") && PING.ends_with(b"\n"));
        assert!(!PING[..PING.len() - 1].contains(&b'\n'));
    }
}
