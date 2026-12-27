//! Transmit rate control for 802.11b (and TI's 22 Mbit/s PBCC where the
//! network offers it): which rate each data frame goes at.
//!
//! Rule 0 (acx100.md "Rate control"). Windows Mobile's driver counts bad
//! frames and, at most once a second and after 30 frames, steps one rate
//! down past 50% bad or one up under 42%, probing a step up for 50 ms: a
//! link that falls from 11 to 2 Mbit/s takes seconds to follow and one
//! that recovers climbs a step a second. Linux's Minstrel (the modern
//! answer) keeps each rate's success as a moving average and sends at the
//! rate with the best expected throughput, spending a few frames sampling
//! the others; a rate whose few samples were unlucky sits buried until
//! its average recovers. Ours is Minstrel fitted to this radio, with the
//! averages replaced by decayed counts and a confidence bound: every
//! rate's airtime for a full frame is worked out exactly (long preamble,
//! the ACK at the basic rate, the mean backoff); the best rate is chosen
//! on a pessimistic estimate (thin evidence can't crown a rate) and one
//! frame in ten samples a rate whose optimistic estimate could beat it
//! (thin evidence can't bury one either, and evidence fades, so a rate
//! left alone is tried again); decisions every 100 ms; no floating point.
//! Over eight seeds of the simulated channels in `tests`: a steady link
//! 3.3% more frames than Windows Mobile's, a link that worsens 76% more
//! in the second after, one that improves 23% more. (A forced look one
//! rate up every 40 frames was tried and lost: Claude's call, measured.)

/// A rate in 100 kbit/s, as the ACX100's descriptors carry it.
pub type Rate = u16;

/// 802.11b's rates and PBCC's 22 Mbit/s, slowest first.
pub const RATES: [Rate; 5] = [10, 20, 55, 110, 220];
/// Decisions this often, ms.
pub const PERIOD: u64 = 100;
/// One data frame in this many samples another rate.
pub const SAMPLE_EVERY: u32 = 10;
/// Evidence kept each period, out of 4 (Minstrel's 75%): it halves in
/// about 250 ms.
pub const KEEP: u32 = 3;
/// The counts' fixed point: one frame.
const ONE: u32 = 256;
/// The bounds' prior, in frames: a pessimistic estimate counts this many
/// extra failures, an optimistic one this many extra successes.
const PRIOR: u32 = 2;

/// Microseconds a 1500-byte frame takes on the air at `rate`, its ACK and
/// the gaps included: long preamble and header (192 us), the payload, a
/// SIFS (10), the ACK at 1 Mbit/s (192 + 112), a DIFS (50) and the mean
/// backoff (CWmin 31 slots of 20 us, halved: 310).
#[must_use]
pub const fn airtime_us(rate: Rate) -> u32 {
    192 + 1500 * 8 * 10 / rate as u32 + 10 + 192 + 112 + 50 + 310
}

#[derive(Clone, Copy, Default, Debug)]
struct Stat {
    /// Decayed successes and attempts, in [`ONE`]s.
    oks: u32,
    tries: u32,
    /// This period's attempts and successes.
    now_tries: u32,
    now_oks: u32,
}

impl Stat {
    /// Success out of 1000 counting [`PRIOR`] extra failures.
    fn low(&self) -> u64 {
        u64::from(self.oks) * 1000 / u64::from(self.tries + PRIOR * ONE)
    }
    /// Success out of 1000 counting [`PRIOR`] extra successes.
    fn high(&self) -> u64 {
        u64::from(self.oks + PRIOR * ONE) * 1000 / u64::from(self.tries + PRIOR * ONE)
    }
}

/// One station's rate control.
#[derive(Clone, Debug)]
pub struct Control {
    rates: [Rate; 5],
    n: usize,
    stats: [Stat; 5],
    best: usize,
    frames: u32,
    sample_at: usize,
    next: u64,
}

impl Control {
    /// For a network offering `rates` (any of [`RATES`]; others passed
    /// over), starting at `now` ms at 5.5 Mbit/s or the fastest below it
    /// (a new link's first frames mostly arrive there; sampling climbs).
    #[must_use]
    pub fn new(offered: &[Rate], now: u64) -> Self {
        let mut rates = [0; 5];
        let mut n = 0;
        for r in RATES {
            if offered.contains(&r) {
                rates[n] = r;
                n += 1;
            }
        }
        if n == 0 {
            rates[0] = 10;
            n = 1;
        }
        let best = (0..n).rev().find(|&i| rates[i] <= 55).unwrap_or(0);
        Self {
            rates,
            n,
            stats: [Stat::default(); 5],
            best,
            frames: 0,
            sample_at: 0,
            next: now + PERIOD,
        }
    }

    /// The rates in use.
    #[must_use]
    pub fn rates(&self) -> &[Rate] {
        &self.rates[..self.n]
    }

    /// The rate data frames go at now (no sampling).
    #[must_use]
    pub fn best(&self) -> Rate {
        self.rates[self.best]
    }

    /// Frames a second delivered (times 1000) at rate `i`, success `p`.
    fn tput(&self, i: usize, p: u64) -> u64 {
        p * 1_000_000 / u64::from(airtime_us(self.rates[i]))
    }

    /// The rate for the next data frame.
    pub fn pick(&mut self) -> Rate {
        self.frames = self.frames.wrapping_add(1);
        if self.frames.is_multiple_of(SAMPLE_EVERY) {
            let best = self.tput(self.best, self.stats[self.best].low());
            for k in 1..=self.n {
                let i = (self.sample_at + k) % self.n;
                if i != self.best && self.tput(i, self.stats[i].high()) > best {
                    self.sample_at = i;
                    return self.rates[i];
                }
            }
        }
        self.rates[self.best]
    }

    /// A data frame's result: the rate it went at, and whether it was
    /// acknowledged; at `now` ms (decisions are made here, every
    /// [`PERIOD`]).
    pub fn report(&mut self, rate: Rate, ok: bool, now: u64) {
        if let Some(i) = self.rates().iter().position(|&r| r == rate) {
            let s = &mut self.stats[i];
            s.now_tries += 1;
            s.now_oks += u32::from(ok);
        }
        if now >= self.next {
            self.decide();
            self.next = now + PERIOD;
        }
    }

    fn decide(&mut self) {
        for s in &mut self.stats[..self.n] {
            s.oks = s.oks / 4 * KEEP + s.now_oks.min(1 << 16) * ONE;
            s.tries = s.tries / 4 * KEEP + s.now_tries.min(1 << 16) * ONE;
            s.now_tries = 0;
            s.now_oks = 0;
        }
        let best = (0..self.n).max_by_key(|&i| self.tput(i, self.stats[i].low()));
        if let Some(b) = best
            && self.stats[b].low() > 0
        {
            self.best = b;
        }
    }
}
