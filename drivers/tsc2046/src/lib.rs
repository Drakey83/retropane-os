//! TI TSC2046 touch screen controller (docs/hw/touch.md, "TSC2046 protocol").
//!
//! Board-independent: it talks through any [`SpiBus`], drives a chip-select
//! [`OutputPin`] and reads the pen interrupt from an [`InputPin`].

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_hal_api::{InputPin, OutputPin, SpiBus, SpiLeg};

/// Conversion channels (differential mode).
pub mod channel {
    /// Y position.
    pub const Y: u8 = 1;
    /// Pressure Z1.
    pub const Z1: u8 = 3;
    /// Pressure Z2.
    pub const Z2: u8 = 4;
    /// X position.
    pub const X: u8 = 5;
}

/// Single-ended inputs (TSC2046 datasheet, SER/DFR = 1): the battery,
/// the two temperature diodes and the spare input. Whether Dell wired
/// `VBAT` and `AUX` to anything on the X51v is unknown (ADR-0029).
pub mod single {
    /// Temperature, first diode reading.
    pub const TEMP0: u8 = 0;
    /// Battery voltage (through the chip's divide-by-4).
    pub const VBAT: u8 = 2;
    /// The auxiliary input.
    pub const AUX: u8 = 6;
    /// Temperature, second diode reading.
    pub const TEMP1: u8 = 7;
}

/// Power-down bits (PD1..PD0) of a control byte (TSC2046 datasheet).
pub mod pd {
    /// Powered down between conversions, pen interrupt enabled: the last
    /// conversion of a sample, so the next touch interrupts again.
    pub const IDLE: u8 = 0b00;
    /// Converter on, pen interrupt disabled: the panel's drivers stay
    /// powered between back-to-back conversions, so the plates settle.
    pub const ADC_ON: u8 = 0b01;
}

/// Control byte for a 12-bit differential conversion on `ch`, powering down
/// between conversions so the pen interrupt stays armed (PD = 00).
#[must_use]
pub const fn command(ch: u8) -> u8 {
    command_pd(ch, pd::IDLE)
}

/// Control byte for a 12-bit differential conversion on `ch` with
/// power-down bits `pd`.
#[must_use]
pub const fn command_pd(ch: u8, pd: u8) -> u8 {
    0x80 | ((ch & 7) << 4) | (pd & 3)
}

/// Control byte for a 12-bit single-ended conversion on `ch` (a
/// [`single`] input) with power-down bits `pd`.
#[must_use]
pub const fn command_single(ch: u8, pd: u8) -> u8 {
    command_pd(ch, pd) | 0x04
}

/// Power-down bits for single-ended readings: internal reference and
/// converter both on.
pub const PD_REF_ON: u8 = 0b11;

/// Conversions of each diode input averaged by [`Tsc2046::diode`] (after
/// as many to settle): a power of two, so the mean is a shift.
pub const DIODE_SAMPLES: u32 = 64;

/// The reference the conversions really have on the X51v with the chip's
/// internal one switched on ([`PD_REF_ON`]), mV. TI's 2.5 V reference is on
/// the same pin as the board's 3.0 V and the two settle between: the same
/// AUX signals read both ways are 1.1125 apart (seven surveys of
/// 2026-12-09, wifistart-104 to -110, 22 pairs). A driver that has a signal
/// to compare measures it afresh (`rp_drv_battmeter::ref_mv`); this is for
/// those that don't.
pub const REF_ON_MV: u32 = 2_697;

/// The TSC2046's diode read at its two currents (`TEMP0` at I, `TEMP1` at
/// 91 I), each the sum of [`DIODE_SAMPLES`] 12-bit conversions with the
/// internal reference on ([`REF_ON_MV`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Diode {
    /// `TEMP0`'s sum.
    pub temp0_sum: u32,
    /// `TEMP1`'s sum.
    pub temp1_sum: u32,
}

impl Diode {
    /// `TEMP0`'s mean, the single-current reading earlier runs logged
    /// (it falls as the chip warms, ~2.1 mV a degree, but its level is the
    /// part's own: a degree figure needs a calibration).
    #[must_use]
    pub const fn temp0(self) -> u32 {
        self.temp0_sum / DIODE_SAMPLES
    }

    /// The chip's temperature in tenths of a degree Celsius, by TI's
    /// two-current method (TSC2046 datasheet, "Temperature measurement"):
    /// T = 2.573 K/mV x (V(TEMP1) - V(TEMP0)) - 273, no calibration, the
    /// part's own level cancelled. Each count is `ref_mv`/4096 mV, so with
    /// the sums of 64: T x 10 = (sum1 - sum0) x 25.73 x ref / 2^18 - 2730,
    /// multiplies and shifts (no division helper in the image). `None`
    /// when `TEMP1` isn't above `TEMP0` (no chip, or a model without it).
    /// One count of the mean is ~1.7 degrees; the mean of 64 is finer. The
    /// reference matters: taken as TI's 2.5 V, the X51v read 25 to 31
    /// degrees under its battery's thermistor in all 714 readings of its
    /// card logs (2026-12-11 to -24), one gain of 1.097 off.
    #[must_use]
    pub fn celsius_x10_at(self, ref_mv: u32) -> Option<i32> {
        const _: () = assert!(DIODE_SAMPLES * 4096 == 1 << 18);
        let d = self
            .temp1_sum
            .checked_sub(self.temp0_sum)
            .filter(|&d| d > 0)?;
        // 25.73 in 1/1024ths, so 28 bits of shift in all
        let k10 = (u64::from(d) * 26_348 * u64::from(ref_mv) + (1 << 27)) >> 28;
        i32::try_from(k10).ok().map(|k| k - 2730)
    }

    /// [`Self::celsius_x10_at`] the X51v's own reference, [`REF_ON_MV`].
    #[must_use]
    pub fn celsius_x10(self) -> Option<i32> {
        self.celsius_x10_at(REF_ON_MV)
    }
}

/// As the run logs print it: `TEMP0`'s mean (the figure earlier runs
/// compare), then the two-current degrees: `880 (25.4 C)`.
impl core::fmt::Debug for Diode {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.celsius_x10() {
            Some(c) => {
                let sign = if c < 0 { "-" } else { "" };
                let a = c.unsigned_abs();
                write!(f, "{} ({sign}{}.{} C)", self.temp0(), a / 10, a % 10)
            }
            None => write!(f, "{} (no TEMP1)", self.temp0()),
        }
    }
}

/// Conversions spent letting a channel settle before it is measured (~10
/// us each at 2.6 MHz: ~1.3 ms). Measured on the X51v (2026-10-13): a
/// fresh position conversion starts far off (X near 0, Y near 4095) and
/// approaches the pen's value ever more slowly; "stop when two in a row
/// agree" stopped early on the slow tail, so taps drifted upward at
/// random (the user: buttons above the one touched). A fixed, generous
/// settling time, then an average, doesn't depend on the curve's shape.
pub const SETTLE_CONVERSIONS: u16 = 128;

/// Settling per channel. X and Y 32 conversions, the rest 16: recorded on
/// the device (2026-10-14, 586 pairs of held samples, docs/hw/touch.md),
/// X settled 16 or 32 conversions is as steady sample to sample as X
/// settled 256 (median change 5 raw, p90 13-14), and Y at 16 as at 32.
/// X had 256 since 2026-10-13 (64, "with faster sampling", was much worse:
/// two changes at once, with the filter of then). A sample is ~105
/// conversions (~2 ms) instead of ~329 (~6 ms).
#[must_use]
pub const fn settle_for(ch: u8) -> u16 {
    match ch {
        channel::X | channel::Y => SETTLE_CONVERSIONS / 4,
        _ => SETTLE_CONVERSIONS / 8,
    }
}

/// Conversions averaged once settled.
pub const AVERAGE: u16 = 8;

/// One conversion's time as the X51v makes it (2.6 MHz, 24 clocks, the
/// chip select either side): [`RawTouch`]'s 105 conversions take about
/// 2 ms (docs/hw/touch.md).
pub const CONVERSION_US: u64 = 20;

/// How long a [`Spread`] reading leaves a channel's drivers on before it
/// measures it: the time [`settle_for`] the channel's conversions take
/// (the same settling as [`Tsc2046::settle`], waited and not clocked),
/// and the time of the conversions made after the clock was read.
#[must_use]
pub const fn settle_us(ch: u8) -> u64 {
    (settle_for(ch) + AVERAGE + 3) as u64 * CONVERSION_US
}

/// A spread reading's own check: the first conversion counted after the wait
/// further than this from the average of the [`AVERAGE`] means the channel
/// had not settled (the drivers did not stay on through the wait). Settled
/// readings differ by 5 raw units at the median and 13 or 14 at the 90th
/// percentile (docs/hw/touch.md, 586 pairs); an unsettled channel starts
/// far off (X near 0, Y near 4095).
pub const UNSETTLED_RAW: u16 = 48;

/// The first spread readings of a run each followed by a whole one, for
/// the run's log to say how far the two are apart.
pub const SPREAD_CHECKS: u32 = 16;

/// A stylus reading spread over the caller's turns (R441, run 441a on the
/// X51v: the whole reading took 5.3% of a played Half-Life run, about 2 ms
/// of the processor a reading, almost all of it conversions clocked only
/// to pass the settling time). The settling is time, not work: with the
/// converter left on (PD = 01) the chip keeps the channel's drivers on
/// after a conversion, so one conversion turns a channel on, the caller
/// goes back to its own work, and a later turn averages the channel and
/// turns the next one on. 31 conversions a reading in place of 105, the
/// same settling times and the same average.
///
/// What Dell's and Windows Mobile's drivers do, and ours did: every
/// conversion clocked with the processor waiting. That the drivers stay on
/// while nothing is clocked is the datasheet's word, not yet the X51v's:
/// so every reading checks itself (see [`UNSETTLED_RAW`]; an unsettled one
/// is read again whole, and the spread way switches itself off when they
/// keep coming), and the first [`SPREAD_CHECKS`] are each compared with a
/// whole reading.
///
/// On the X51v it failed its check in all 47 kept logs (R1355): the first
/// conversion after the wait was far off. Either that one alone is off (the
/// converter's own first after a pause) or the drivers do go off with the
/// chip select. So the first is clocked and left out ([`WAYS`] 0), and if
/// that keeps failing too the select stays down through the wait (1); only
/// then is it given up. What each way read is kept ([`Self::seen`]) for the
/// log: a run with any pen in it answers what a run made for it would have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spread {
    /// The channel whose drivers are on; 0: no reading under way.
    stage: u8,
    since_us: u64,
    x: u16,
    y: u16,
    /// The whole reading every time (switched off, or never on).
    pub off: bool,
    /// The way in use, of [`WAYS`].
    pub way: u8,
    /// Its readings settled and not.
    tally: (u32, u32),
    /// Each way's first X, its conversions in their order: of the first
    /// reading, or of the first that had not settled (a run keeps one less).
    pub seen: [[u16; READ]; WAYS],
    /// Readings made the spread way.
    pub made: u32,
    /// Readings whose channel had not settled (read again whole).
    pub unsettled: u32,
    /// Spread readings compared with a whole one, and the furthest the
    /// two were apart on X and on Y.
    pub checked: u32,
    /// See `checked`.
    pub apart: (u16, u16),
    /// A reading's work with no pen down (a replay of recorded samples
    /// pays what a real one costs): the same conversions at the same
    /// times, the values and the checks not used.
    pub mimic: bool,
}

/// The ways of a [`Spread`] reading, tried in this order: the whole reading
/// clocked by the port itself ([`RUN`]), where the bus can; the first
/// conversion after the wait left out; and the chip select kept down through
/// the wait as well.
pub const WAYS: usize = 3;

/// A whole reading as one run of the serial port, 24 clocks a conversion as
/// ever, the drivers never off and the clock never still: X, Y and Z1 each
/// settled for as long as [`settle_for`] takes with the processor clocking it
/// (20 us a conversion there, 9.2 here), [`AVERAGE`] kept, then Z2, which
/// powers down and arms the pen line.
///
/// Rule 0 (R1355). Dell's driver and ours held the processor through each of
/// a reading's 105 conversions, 2 ms of every 5 in a drag. The waits between
/// ([`Spread`]'s other ways) never read right on the X51v, where nothing was
/// clocked through them. Here nothing is waited for: 214 conversions in 1.98
/// ms by the DMA controller, and the processor comes back for 26 numbers.
pub const RUN: [SpiLeg; 4] = [
    leg(channel::X, 76, AVERAGE),
    leg(channel::Y, 76, AVERAGE),
    leg(channel::Z1, 36, AVERAGE),
    SpiLeg {
        word: (command_pd(channel::Z2, pd::IDLE) as u32) << 16,
        skip: 0,
        keep: 2,
    },
];

const fn leg(ch: u8, skip: u16, keep: u16) -> SpiLeg {
    SpiLeg {
        word: (command_pd(ch, pd::ADC_ON) as u32) << 16,
        skip,
        keep,
    }
}

/// How long [`RUN`] takes: 24 clocks of 2.6 MHz a conversion, and the
/// controller's part.
pub const RUN_US: u64 = {
    let (mut n, mut i) = (0, 0);
    while i < RUN.len() {
        n += (RUN[i].skip + RUN[i].keep) as u64;
        i += 1;
    }
    n * 240 / 26 + 30
};

/// [`Spread`]'s stage through a run (no channel's number).
const RUNNING: u8 = 8;
/// The conversions after a wait: the one left out, and the average's.
pub const READ: usize = 1 + AVERAGE as usize;

/// What a turn of a [`Spread`] reading gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A channel is settling: come back.
    Wait,
    /// The reading, as [`Tsc2046::sample`] gives it.
    Read(Option<RawTouch>),
}

impl Spread {
    /// No reading yet.
    pub const NEW: Self = Self {
        stage: 0,
        since_us: 0,
        x: 0,
        y: 0,
        off: false,
        way: 0,
        tally: (0, 0),
        seen: [[0; READ]; WAYS],
        made: 0,
        unsettled: 0,
        checked: 0,
        apart: (0, 0),
        mimic: false,
    };

    /// An X's conversions kept for the log: the way's first, or its first
    /// that had not settled.
    fn keep_seen(&mut self, got: &[u16], unsettled: bool) {
        if let Some(seen) = self.seen.get_mut(usize::from(self.way))
            && (*seen == [0; READ] || unsettled && self.tally.1 == 0)
        {
            for (s, &g) in seen.iter_mut().zip(got) {
                *s = g;
            }
        }
    }

    /// Whether a reading is under way (the chip's pen line is off until
    /// it ends).
    #[must_use]
    pub const fn under_way(&self) -> bool {
        self.stage != 0
    }

    /// How long the channel now on settles: when the next turn is due.
    #[must_use]
    pub const fn settles_us(&self) -> u64 {
        if self.stage == RUNNING {
            RUN_US
        } else {
            settle_us(self.stage)
        }
    }

    /// A reading that had not settled, or never ended, counted: a way whose
    /// readings keep doing so is left for the next.
    fn failed(&mut self) {
        self.stage = 0;
        self.unsettled += 1;
        self.tally.1 += 1;
        if self.tally.1 >= 8 && self.tally.1.saturating_mul(4) > self.tally.0 {
            self.next_way();
        }
    }

    fn next_way(&mut self) {
        self.tally = (0, 0);
        if usize::from(self.way) + 1 < WAYS {
            self.way += 1;
        } else {
            self.off = true;
        }
    }
}

/// Where on its settling curve [`Settle::curve`] records a channel: after
/// this many conversions.
pub const CURVE_AT: [u16; 6] = [1, 4, 16, 32, 64, 128];

/// Shorter settling times [`Settle::early`] measures a channel at: the
/// value a sample would keep had it settled only this many conversions
/// (the next [`AVERAGE`] conversions averaged), for deciding on recorded
/// taps how short a sample can be (docs/hw/touch.md). Free: they are
/// conversions the full settling makes anyway.
pub const EARLY_AT: [u16; 4] = [16, 32, 64, 128];

/// One channel's settling, for diagnostics and calibration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settle {
    /// The conversions at [`CURVE_AT`], to see the curve on the device.
    pub curve: [u16; 6],
    /// The value kept: the average of [`AVERAGE`] conversions after
    /// [`settle_for`] the channel.
    pub value: u16,
    /// The value had the channel settled only [`EARLY_AT`] conversions;
    /// 0 where that average doesn't fit inside its settling.
    pub early: [u16; 4],
}

/// Both position channels' settling in the last sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trace {
    /// The X channel.
    pub x: Settle,
    /// The Y channel.
    pub y: Settle,
}

/// Decodes the two result bytes of a 12-bit conversion.
#[must_use]
pub const fn decode(hi: u8, lo: u8) -> u16 {
    ((((hi as u16) << 8) | lo as u16) >> 3) & 0xFFF
}

/// One raw sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawTouch {
    /// X channel, 12-bit.
    pub x: u16,
    /// Y channel, 12-bit.
    pub y: u16,
    /// Pressure Z1, 12-bit.
    pub z1: u16,
    /// Pressure Z2, 12-bit.
    pub z2: u16,
}

/// The controller.
pub struct Tsc2046<S, C, P> {
    spi: S,
    cs: C,
    pen: P,
    /// The bus runs a whole reading.
    running: bool,
}

/// The mean of `got`, and whether its first is far from it: not settled.
fn mean(got: &[u16]) -> (u16, bool) {
    let n = got.len() as u32;
    let sum: u32 = got.iter().map(|&g| u32::from(g)).sum();
    let v = ((sum + n / 2) / n) as u16;
    (v, v.abs_diff(got[0]) > UNSETTLED_RAW)
}

impl<S: SpiBus, C: OutputPin, P: InputPin> Tsc2046<S, C, P> {
    /// Wires up the controller. Deselects it.
    pub fn new(spi: S, mut cs: C, pen: P) -> Self {
        cs.set_high();
        Self {
            spi,
            cs,
            pen,
            running: false,
        }
    }

    /// Whether the screen is being touched (pen interrupt is active low).
    pub fn pen_down(&mut self) -> bool {
        !self.pen.is_high()
    }

    /// Converts `ch` with the converter on for [`settle_for`] it, then
    /// averages [`AVERAGE`] more.
    pub fn settle(&mut self, ch: u8) -> Settle {
        let mut curve = [0; 6];
        let mut at = 0;
        let mut early = [0u32; 4];
        let settle = settle_for(ch);
        for n in 1..=settle {
            let v = self.read_pd(ch, pd::ADC_ON);
            if CURVE_AT.get(at) == Some(&n) {
                curve[at] = v;
                at += 1;
            }
            for (sum, &k) in early.iter_mut().zip(&EARLY_AT) {
                if n > k && n <= k + AVERAGE && k + AVERAGE <= settle {
                    *sum += u32::from(v);
                }
            }
        }
        let sum: u32 = (0..AVERAGE)
            .map(|_| u32::from(self.read_pd(ch, pd::ADC_ON)))
            .sum();
        let n = u32::from(AVERAGE);
        let avg = |sum: u32| ((sum + n / 2) / n) as u16;
        Settle {
            curve,
            value: avg(sum),
            early: early.map(avg),
        }
    }

    /// One turn of a [`Spread`] reading at `now_us`.
    pub fn spread(&mut self, s: &mut Spread, now_us: u64) -> Step {
        if s.off {
            return Step::Read(self.sample());
        }
        let ch = s.stage;
        if ch == 0 {
            if !s.mimic && !self.pen_down() {
                return Step::Read(None);
            }
            if !S::RUNS && s.way == 0 {
                s.next_way();
            } else if s.way == 0 {
                self.cs.set_low();
                self.running = self.spi.run(&RUN);
                if self.running {
                    s.stage = RUNNING;
                    s.since_us = now_us;
                    return Step::Wait;
                }
                self.cs.set_high();
                s.next_way();
            }
            return self.drive(s, channel::X, now_us);
        }
        if S::RUNS && ch == RUNNING {
            return self.run_ended(s, now_us);
        }
        if now_us.saturating_sub(s.since_us) < settle_us(ch) {
            return Step::Wait;
        }
        let mut got = [0u16; READ];
        for g in &mut got {
            *g = self.read_pd(ch, pd::ADC_ON);
        }
        // (off by its own first counted, or a mean it never came near)
        let (v, far) = mean(&got[1..]);
        let unsettled = !s.mimic && far;
        // (for the OS's log alone, whose port runs by itself)
        if S::RUNS && ch == channel::X {
            s.keep_seen(&got, unsettled);
        }
        if unsettled {
            return self.whole_instead(s);
        }
        match ch {
            channel::X => {
                s.x = v;
                self.drive(s, channel::Y, now_us)
            }
            channel::Y => {
                s.y = v;
                self.drive(s, channel::Z1, now_us)
            }
            _ => {
                let t = RawTouch {
                    x: s.x,
                    y: s.y,
                    z1: v,
                    z2: self.read_pd(channel::Z2, pd::IDLE),
                };
                self.made(s, t)
            }
        }
    }

    /// A reading `t` of `s`'s, one of the first compared with a whole one.
    fn made(&mut self, s: &mut Spread, t: RawTouch) -> Step {
        s.stage = 0;
        s.made += 1;
        s.tally.0 += 1;
        if !s.mimic && t.z1 != 0 && s.checked < SPREAD_CHECKS {
            let (whole, _) = self.convert_traced();
            if whole.z1 != 0 {
                s.checked += 1;
                s.apart.0 = s.apart.0.max(whole.x.abs_diff(t.x));
                s.apart.1 = s.apart.1.max(whole.y.abs_diff(t.y));
            }
        }
        Step::Read((t.z1 != 0).then_some(t))
    }

    /// `s`'s reading failed: read again now, whole, its conversions clocked
    /// here.
    fn whole_instead(&mut self, s: &mut Spread) -> Step {
        s.failed();
        let (t, _) = self.convert_traced();
        Step::Read((t.z1 != 0).then_some(t))
    }

    /// A turn of a [`RUN`]: over, its numbers taken; never over in four times
    /// its time, or cut by another user, read otherwise.
    fn run_ended(&mut self, s: &mut Spread, now_us: u64) -> Step {
        if !self.running {
            // (another user had the chip meanwhile: from the start)
            s.stage = 0;
            return self.spread(s, now_us);
        }
        let ok = match self.spi.ran() {
            None if now_us.saturating_sub(s.since_us) < 4 * RUN_US => return Step::Wait,
            over => over == Some(true),
        };
        let mut got = [0u16; 3 * AVERAGE as usize + 1];
        let kept = self.spi.kept();
        let whole = ok && kept.len() > got.len();
        for (g, &k) in got.iter_mut().zip(kept) {
            *g = decode((k >> 8) as u8, k as u8);
        }
        self.cut();
        if !whole {
            return self.whole_instead(s);
        }
        let n = usize::from(AVERAGE);
        let (x, far_x) = mean(&got[..n]);
        let (y, far_y) = mean(&got[n..2 * n]);
        let (z1, far_z) = mean(&got[2 * n..3 * n]);
        let unsettled = !s.mimic && (far_x || far_y || far_z);
        s.keep_seen(&got[..n], unsettled);
        if unsettled {
            return self.whole_instead(s);
        }
        let z2 = got[3 * n];
        self.made(s, RawTouch { x, y, z1, z2 })
    }

    /// A run ended, over or not: the bus takes bytes, the chip let go.
    fn cut(&mut self) {
        if S::RUNS && self.running {
            self.running = false;
            self.spi.end_run();
            self.cs.set_high();
        }
    }

    /// Ends a [`Spread`] reading under way: the chip powered down, its pen
    /// line armed again.
    pub fn spread_end(&mut self, s: &mut Spread) {
        if s.stage != 0 {
            s.stage = 0;
            let _ = self.read_pd(channel::Z2, pd::IDLE);
        }
    }

    /// Turns `ch`'s drivers on (one conversion, the converter left on).
    fn drive(&mut self, s: &mut Spread, ch: u8, now_us: u64) -> Step {
        let _ = self.read_pd(ch, pd::ADC_ON);
        if s.way == 2 {
            // (every conversion, and the reading's end, puts it up again)
            self.cs.set_low();
        }
        s.stage = ch;
        s.since_us = now_us;
        Step::Wait
    }

    /// One conversion with this control byte as it stands (the battery
    /// meter's AUX readings, R707); finish with [`Self::read`] to power
    /// down and re-arm the pen interrupt.
    pub fn raw(&mut self, control: u8) -> u16 {
        self.convert(control)
    }

    /// One 12-bit conversion on `ch`, powered down after it.
    pub fn read(&mut self, ch: u8) -> u16 {
        self.read_pd(ch, pd::IDLE)
    }

    /// One 12-bit conversion on `ch` with power-down bits `pd`.
    pub fn read_pd(&mut self, ch: u8, pd: u8) -> u16 {
        self.convert(command_pd(ch, pd))
    }

    /// One 12-bit single-ended conversion of a [`single`] input, reference
    /// and converter left on (finish with [`Self::read`] to power down and
    /// re-arm the pen interrupt).
    pub fn read_single(&mut self, ch: u8) -> u16 {
        self.convert(command_single(ch, PD_REF_ON))
    }

    /// The chip's own diode at both currents, [`DIODE_SAMPLES`] conversions
    /// each after as many to settle, then powered down with the pen
    /// interrupt re-armed (a differential conversion, as the touch driver
    /// leaves it). Windows Mobile reads neither input (touch.md).
    pub fn diode(&mut self) -> Diode {
        let sum = |t: &mut Self, ch| {
            for _ in 0..DIODE_SAMPLES {
                t.read_single(ch);
            }
            (0..DIODE_SAMPLES)
                .map(|_| u32::from(t.read_single(ch)))
                .sum::<u32>()
        };
        let temp0_sum = sum(self, single::TEMP0);
        let temp1_sum = sum(self, single::TEMP1);
        self.read(channel::Y);
        Diode {
            temp0_sum,
            temp1_sum,
        }
    }

    fn convert(&mut self, control: u8) -> u16 {
        self.cut();
        self.cs.set_low();
        self.spi.transfer(control);
        let hi = self.spi.transfer(0);
        let lo = self.spi.transfer(0);
        self.cs.set_high();
        decode(hi, lo)
    }

    /// A raw sample if the screen is touched. Samples with no measured
    /// pressure (Z1 = 0) are discarded: the pen interrupt can briefly
    /// disagree with the panel while the stylus lands or lifts.
    pub fn sample(&mut self) -> Option<RawTouch> {
        self.sample_traced().map(|(t, _)| t)
    }

    /// As [`Self::sample`], with how the position channels settled (see
    /// [`Self::settle`]); the last conversion powers down, re-arming the
    /// pen interrupt.
    pub fn sample_traced(&mut self) -> Option<(RawTouch, Trace)> {
        if !self.pen_down() {
            return None;
        }
        let (t, trace) = self.convert_traced();
        (t.z1 != 0).then_some((t, trace))
    }

    /// Every conversion of [`Self::sample_traced`], whether or not the
    /// screen is touched and whatever the pressure: the same SPI work, so a
    /// replay of recorded samples (`rp-today`'s touch replay, the ratchet)
    /// pays a real sample's time while it uses the recording's values.
    pub fn convert_traced(&mut self) -> (RawTouch, Trace) {
        let trace = Trace {
            x: self.settle(channel::X),
            y: self.settle(channel::Y),
        };
        let z1 = self.settle(channel::Z1).value;
        let t = RawTouch {
            x: trace.x.value,
            y: trace.y.value,
            z1,
            z2: self.read_pd(channel::Z2, pd::IDLE),
        };
        (t, trace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn single_ended_commands_set_ser_and_the_reference() {
        // S, A2-A0 = 010 (VBAT), 12-bit, SER, PD = 11: 1010_0111.
        assert_eq!(command_single(single::VBAT, PD_REF_ON), 0xA7);
        assert_eq!(command_single(single::TEMP1, PD_REF_ON), 0xF7);
        assert_eq!(command_single(single::TEMP0, PD_REF_ON), 0x87);
        // Differential commands are unchanged (SER clear).
        assert_eq!(command(channel::X) & 0x04, 0);
    }

    #[test]
    fn the_diode_gives_absolute_degrees_from_its_two_currents() {
        // 25.0 C is 298.15 K: 115.88 mV between the currents, 189.8 counts
        // of a 2.5 V reference.
        let at = |t0: u32, t1: u32| Diode {
            temp0_sum: t0 * DIODE_SAMPLES,
            temp1_sum: t1 * DIODE_SAMPLES,
        };
        let ti = |d: Diode| d.celsius_x10_at(2_500);
        let c = ti(at(880, 880 + 190)).unwrap();
        assert!((250..=255).contains(&c), "{c}");
        // One count of difference is ~1.57 degrees; the part's own level
        // (TEMP0) cancels.
        assert_eq!(at(700, 890).celsius_x10(), at(880, 1070).celsius_x10());
        // Twenty counts more between the currents: 31.4 degrees warmer.
        assert_eq!(c, 254);
        assert_eq!(ti(at(860, 1070)).unwrap() - c, 314);
        // The X51v's reference (2,697 mV): 176 counts are the same 25 C.
        let x = at(880, 880 + 176).celsius_x10().unwrap();
        assert!((245..=256).contains(&x), "{x}");
        // A reference 1% off is 3 degrees off, no more.
        let off = at(880, 1070).celsius_x10_at(2_525).unwrap() - c;
        assert!((28..=32).contains(&off), "{off}");
        // A sixty-fourth of a count still moves the reading.
        let fine = Diode {
            temp0_sum: 880 * 64,
            temp1_sum: 1070 * 64 + 1,
        };
        assert!(fine.celsius_x10().unwrap() >= at(880, 1070).celsius_x10().unwrap());
        // No TEMP1 (or a model that reads 0): no figure.
        assert_eq!(at(880, 0).celsius_x10(), None);
        assert_eq!(at(880, 880).celsius_x10(), None);
        assert_eq!(at(880, 1070).temp0(), 880);
        assert_eq!(format!("{:?}", at(880, 880 + 176)), "880 (25.2 C)");
        assert_eq!(format!("{:?}", at(880, 0)), "880 (no TEMP1)");
        assert_eq!(format!("{:?}", at(880, 880 + 157)), "880 (-7.0 C)");
    }

    #[test]
    fn diode_reads_both_currents_then_rearms_the_pen() {
        let mut v = [0; 8];
        v[usize::from(single::TEMP0)] = 880;
        v[usize::from(single::TEMP1)] = 1070;
        let c = chip(v);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(true));
        let d = ts.diode();
        assert_eq!((d.temp0(), d.temp1_sum / DIODE_SAMPLES), (880, 1070));
        let log = c.borrow().log.clone();
        let sent: Vec<&String> = log.iter().step_by(3).collect();
        let n = DIODE_SAMPLES as usize;
        assert_eq!(sent.len(), 4 * n + 1);
        assert!(sent[..2 * n].iter().all(|s| *s == "tx 87"));
        assert!(sent[2 * n..4 * n].iter().all(|s| *s == "tx f7"));
        assert_eq!(sent[4 * n], &format!("tx {:02x}", command(channel::Y)));
    }

    #[test]
    fn command_bytes() {
        assert_eq!(command(channel::X), 0xD0);
        assert_eq!(command(channel::Y), 0x90);
        assert_eq!(command(channel::Z1), 0xB0);
        assert_eq!(command(channel::Z2), 0xC0);
    }

    #[test]
    fn decode_follows_datasheet_bit_positions() {
        // Value 0xABC: byte1 = 0 busy + D11..D5, byte2 = D4..D0 + 000.
        let v: u16 = 0xABC;
        let wire = v << 3;
        assert_eq!(decode((wire >> 8) as u8, wire as u8), 0xABC);
        assert_eq!(decode(0xFF, 0xFF), 0xFFF);
    }

    /// A fake TSC2046 following the datasheet's byte timing, plus a log.
    #[derive(Default)]
    struct Chip {
        values: [u16; 8],
        /// Served in order instead of `values` while any remain.
        ramp: Vec<u16>,
        selected: bool,
        phase: u8,
        result: u16,
        log: Vec<String>,
    }

    struct Spi(Rc<RefCell<Chip>>);
    impl SpiBus for Spi {
        // (asked, and it can't: the ways after the first)
        const RUNS: bool = true;
        fn transfer(&mut self, b: u8) -> u8 {
            let mut c = self.0.borrow_mut();
            assert!(c.selected, "transfer while deselected");
            c.log.push(format!("tx {b:02x}"));
            match c.phase {
                0 => {
                    let v = if c.ramp.is_empty() {
                        c.values[usize::from((b >> 4) & 7)]
                    } else {
                        c.ramp.remove(0)
                    };
                    c.result = v << 3;
                    c.phase = 1;
                    0
                }
                1 => {
                    c.phase = 2;
                    (c.result >> 8) as u8
                }
                _ => {
                    c.phase = 0;
                    c.result as u8
                }
            }
        }
    }
    struct Cs(Rc<RefCell<Chip>>);
    impl OutputPin for Cs {
        fn set_high(&mut self) {
            self.0.borrow_mut().selected = false;
        }
        fn set_low(&mut self) {
            self.0.borrow_mut().selected = true;
        }
    }
    struct Pen(bool);
    impl InputPin for Pen {
        fn is_high(&mut self) -> bool {
            self.0
        }
    }

    fn chip(values: [u16; 8]) -> Rc<RefCell<Chip>> {
        Rc::new(RefCell::new(Chip {
            values,
            ..Chip::default()
        }))
    }

    #[test]
    fn convert_traced_does_a_touched_samples_work_with_the_pen_up() {
        let vals = [0, 1111, 0, 600, 2000, 3333, 0, 0];
        let touched = chip(vals);
        let mut a = Tsc2046::new(Spi(touched.clone()), Cs(touched.clone()), Pen(false));
        let sampled = a.sample_traced().unwrap();
        let up = chip(vals);
        let mut b = Tsc2046::new(Spi(up.clone()), Cs(up.clone()), Pen(true));
        assert!(b.sample_traced().is_none());
        assert!(up.borrow().log.is_empty(), "no conversions with the pen up");
        let converted = b.convert_traced();
        assert_eq!(converted, sampled);
        assert_eq!(up.borrow().log, touched.borrow().log);
    }

    #[test]
    fn convert_traced_keeps_a_zero_pressure_reading() {
        let c = chip([0, 1111, 0, 0, 2000, 3333, 0, 0]);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        assert!(ts.sample_traced().is_none());
        assert_eq!(ts.convert_traced().0.z1, 0);
    }

    #[test]
    fn reads_a_full_sample_when_touched() {
        let c = chip([0, 1111, 0, 600, 2000, 3333, 0, 0]);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        let s = ts.sample().unwrap();
        assert_eq!(
            s,
            RawTouch {
                x: 3333,
                y: 1111,
                z1: 600,
                z2: 2000
            }
        );
        assert!(!c.borrow().selected);
        // X, Y and Z1 settled and averaged, then Z2: three bytes each.
        let per = |ch| usize::from(settle_for(ch) + AVERAGE);
        let (x, y, z1) = (per(channel::X), per(channel::Y), per(channel::Z1));
        let log = &c.borrow().log;
        assert_eq!(log.len(), (x + y + z1 + 1) * 3);
        // The converter stays on until the last conversion, which powers
        // down so the pen interrupt re-arms.
        let commands: Vec<&String> = log.iter().step_by(3).collect();
        assert_eq!(commands[0], "tx d1");
        assert_eq!(commands[x], "tx 91");
        assert_eq!(commands[x + y], "tx b1");
        assert_eq!(commands[x + y + z1], "tx c0");
    }

    /// A replay's reading with the pen up costs a real one's conversions.
    #[test]
    fn a_mimicked_reading_does_a_real_ones_work() {
        let vals = [0, 1111, 0, 600, 2000, 3333, 0, 0];
        let mut cost = [0, 0];
        for (i, up) in [false, true].into_iter().enumerate() {
            let c = chip(vals);
            let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(up));
            let mut s = Spread {
                mimic: up,
                // (the first readings' comparisons are not its work)
                checked: SPREAD_CHECKS,
                ..Spread::default()
            };
            let mut now = 0;
            while ts.spread(&mut s, now) == Step::Wait {
                assert!(s.under_way());
                now += s.settles_us();
            }
            assert!(!s.under_way() && s.made == 1);
            cost[i] = c.borrow().log.len();
        }
        assert_eq!(cost[0], cost[1]);
        assert_eq!(cost[0], 31 * 3);
    }

    /// A spread reading to its end, a turn every `step_us`; the turns it
    /// took.
    fn spread_all<S: SpiBus>(
        ts: &mut Tsc2046<S, Cs, Pen>,
        s: &mut Spread,
        now: &mut u64,
        step_us: u64,
    ) -> (Option<RawTouch>, u32) {
        for turns in 1..100 {
            if let Step::Read(t) = ts.spread(s, *now) {
                return (t, turns);
            }
            *now += step_us;
        }
        panic!("the reading never ends");
    }

    #[test]
    fn a_spread_reading_gives_the_whole_readings_values_in_31_conversions() {
        let vals = [0, 1111, 0, 600, 2000, 3333, 0, 0];
        let c = chip(vals);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        let whole = ts.sample().unwrap();
        c.borrow_mut().log.clear();
        let mut s = Spread {
            checked: SPREAD_CHECKS, // the comparison's readings apart
            ..Spread::default()
        };
        let mut now = 1_000_000;
        // a turn sooner than the settling: nothing clocked
        assert_eq!(ts.spread(&mut s, now), Step::Wait);
        assert!(s.under_way());
        let after_x = c.borrow().log.len();
        assert_eq!(after_x, 3);
        assert_eq!(
            ts.spread(&mut s, now + settle_us(channel::X) - 1),
            Step::Wait
        );
        assert_eq!(c.borrow().log.len(), after_x);
        now += 200;
        let (t, turns) = spread_all(&mut ts, &mut s, &mut now, 200);
        assert_eq!(t, Some(whole));
        assert!(turns > 3);
        assert!(!s.under_way());
        assert_eq!((s.made, s.unsettled), (1, 0));
        let log = &c.borrow().log;
        // X on, 9 of X, Y on, 9 of Y, Z1 on, 9 of Z1, Z2 powering down
        assert_eq!(log.len(), 31 * 3);
        let commands: Vec<&String> = log.iter().step_by(3).collect();
        assert_eq!(commands[0], "tx d1");
        assert_eq!(commands[9], "tx d1");
        assert_eq!(commands[10], "tx 91");
        assert_eq!(commands[20], "tx b1");
        assert_eq!(commands[30], "tx c0");
        assert!(!c.borrow().selected);
    }

    #[test]
    fn a_spread_reading_with_the_pen_up_clocks_nothing() {
        let c = chip([0; 8]);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(true));
        let mut s = Spread::default();
        assert_eq!(ts.spread(&mut s, 5), Step::Read(None));
        assert!(c.borrow().log.is_empty());
    }

    #[test]
    fn the_first_spread_readings_are_each_compared_with_a_whole_one() {
        let c = chip([0, 1111, 0, 600, 2000, 3333, 0, 0]);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        let mut s = Spread::default();
        let mut now = 0;
        for k in 1..=SPREAD_CHECKS + 3 {
            c.borrow_mut().log.clear();
            assert!(spread_all(&mut ts, &mut s, &mut now, 1_000).0.is_some());
            let whole = usize::from(k <= SPREAD_CHECKS) * 105;
            assert_eq!(c.borrow().log.len(), (31 + whole) * 3, "reading {k}");
        }
        assert_eq!((s.checked, s.apart), (SPREAD_CHECKS, (0, 0)));
    }

    #[test]
    fn an_unsettled_channel_is_read_again_whole_and_each_way_gives_up() {
        // The drivers went off through the wait: the conversions after it
        // start far off, as a fresh channel's do on the X51v.
        let vals = [0, 1111, 0, 600, 2000, 3333, 0, 0];
        let c = chip(vals);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        let mut s = Spread::default();
        let mut now = 0;
        let ramp = [40, 3000, 3200, 3300, 3320, 3330, 3333, 3333, 3333];
        for k in 1..=16u32 {
            assert_eq!(s.way, u8::from(k > 1) + u8::from(k > 8));
            assert_eq!(ts.spread(&mut s, now), Step::Wait);
            // (the second way's wait has the select down)
            assert_eq!(c.borrow().selected, k > 8);
            now += 2_000;
            c.borrow_mut().ramp = ramp.to_vec();
            let got = ts.spread(&mut s, now);
            // the whole reading's own settled values, never the far-off ones
            let Step::Read(Some(t)) = got else {
                panic!("{got:?}")
            };
            assert_eq!((t.x, t.y, t.z1), (3333, 1111, 600));
            assert_eq!(s.unsettled, k);
            assert!(!s.under_way() && !c.borrow().selected);
            now += 4_000;
        }
        assert!(s.off);
        assert_eq!(s.seen, [[0; READ], ramp, ramp]);
        // from now the whole reading at once, every time
        c.borrow_mut().log.clear();
        assert!(matches!(ts.spread(&mut s, now), Step::Read(Some(_))));
        assert_eq!(c.borrow().log.len(), 105 * 3);
    }

    /// A bus that runs: the chip clocked at the run's end, or never over.
    struct Runs {
        spi: Spi,
        kept: Vec<u32>,
        busy: bool,
        /// Every channel's first kept answer far off.
        off: bool,
        runs: Rc<RefCell<(u32, u32)>>,
    }
    impl SpiBus for Runs {
        const RUNS: bool = true;
        fn transfer(&mut self, b: u8) -> u8 {
            assert!(!self.busy, "a byte into a run");
            self.spi.transfer(b)
        }
        fn run(&mut self, legs: &[SpiLeg]) -> bool {
            assert!(!self.busy);
            self.kept.clear();
            for l in legs {
                for n in 0..l.skip + l.keep {
                    let hi = self.spi.transfer((l.word >> 16) as u8);
                    let w = u32::from(hi) << 16
                        | u32::from(self.spi.transfer((l.word >> 8) as u8)) << 8
                        | u32::from(self.spi.transfer(l.word as u8));
                    if n >= l.skip {
                        let far = self.off && n == l.skip;
                        self.kept.push(if far { 0 } else { w });
                    }
                }
            }
            self.busy = true;
            self.runs.borrow_mut().0 += 1;
            true
        }
        fn ran(&mut self) -> Option<bool> {
            (self.runs.borrow().1 == 0).then_some(true)
        }
        fn kept(&self) -> &[u32] {
            &self.kept
        }
        fn end_run(&mut self) {
            self.busy = false;
        }
    }
    type Runner = Tsc2046<Runs, Cs, Pen>;
    fn runner(c: &Rc<RefCell<Chip>>, off: bool) -> (Runner, Rc<RefCell<(u32, u32)>>) {
        let runs = Rc::new(RefCell::new((0, 0)));
        let bus = Runs {
            spi: Spi(c.clone()),
            kept: Vec::new(),
            busy: false,
            off,
            runs: runs.clone(),
        };
        (Tsc2046::new(bus, Cs(c.clone()), Pen(false)), runs)
    }

    #[test]
    fn a_run_reads_all_in_one_go_and_settles_as_long_as_the_whole_reading() {
        let c = chip([0, 1111, 0, 600, 2000, 3333, 0, 0]);
        let (mut ts, runs) = runner(&c, false);
        let mut s = Spread {
            checked: SPREAD_CHECKS,
            ..Spread::default()
        };
        assert_eq!(ts.spread(&mut s, 0), Step::Wait);
        assert!(
            s.under_way() && c.borrow().selected,
            "one selection throughout"
        );
        assert_eq!(s.settles_us(), RUN_US);
        assert_eq!(
            ts.spread(&mut s, RUN_US),
            Step::Read(Some(RawTouch {
                x: 3333,
                y: 1111,
                z1: 600,
                z2: 2000
            }))
        );
        assert_eq!((s.made, s.way, runs.borrow().0), (1, 0, 1));
        assert!(!s.under_way() && !c.borrow().selected);
        // the pen line armed: the last word sent powers down
        let log = c.borrow().log.clone();
        assert_eq!(log.len(), 3 * 214);
        assert_eq!(log[log.len() - 3], "tx c0");
        // each channel settled for the time it has with the processor clocking
        for (l, ch) in RUN.iter().zip([channel::X, channel::Y, channel::Z1]) {
            let ns = u64::from(l.skip) * 24_000 / 26 * 10;
            assert!(
                ns >= u64::from(settle_for(ch)) * CONVERSION_US * 1_000,
                "{ch}"
            );
        }
        const { assert!(RUN_US < 2_100, "within a drag's 3 ms") };
    }

    #[test]
    fn another_user_cuts_a_run_and_the_reading_starts_over() {
        let c = chip([0, 1111, 0, 600, 2000, 3333, 500, 0]);
        let (mut ts, runs) = runner(&c, false);
        let mut s = Spread {
            checked: SPREAD_CHECKS,
            ..Spread::default()
        };
        assert_eq!(ts.spread(&mut s, 0), Step::Wait);
        assert_eq!(ts.raw(command_single(single::AUX, PD_REF_ON)), 500);
        assert_eq!(ts.spread(&mut s, RUN_US), Step::Wait, "begun again");
        assert!(matches!(ts.spread(&mut s, 2 * RUN_US), Step::Read(Some(t)) if t.x == 3333));
        assert_eq!((runs.borrow().0, s.made, s.unsettled), (2, 1, 0));
        // and one ended early leaves the bus taking bytes
        assert_eq!(ts.spread(&mut s, 0), Step::Wait);
        ts.spread_end(&mut s);
        assert!(!s.under_way() && !c.borrow().selected);
        assert_eq!(ts.read(channel::X), 3333);
    }

    #[test]
    fn a_run_that_reads_wrong_or_never_ends_gives_way_to_what_there_was() {
        for never in [false, true] {
            let c = chip([0, 1111, 0, 600, 2000, 3333, 0, 0]);
            let (mut ts, runs) = runner(&c, !never);
            runs.borrow_mut().1 = u32::from(never);
            let mut s = Spread::default();
            let mut now = 0;
            for k in 1..=8 {
                assert_eq!((ts.spread(&mut s, now), s.way), (Step::Wait, 0));
                now += RUN_US;
                if never {
                    assert_eq!(ts.spread(&mut s, now), Step::Wait);
                    now += 3 * RUN_US;
                }
                // the whole reading's own values each time
                let got = ts.spread(&mut s, now);
                assert!(
                    matches!(got, Step::Read(Some(t)) if (t.x, t.y, t.z1) == (3333, 1111, 600))
                );
                assert_eq!((s.unsettled, s.under_way()), (k, false));
            }
            assert_eq!((s.way, s.off, runs.borrow().0), (1, false, 8));
            assert!(spread_all(&mut ts, &mut s, &mut now, 2_000).0.is_some());
            assert_eq!(
                (runs.borrow().0, s.made),
                (8, 1),
                "the next way, no more runs"
            );
        }
    }

    /// What the X51v's logs may well be (R1355): the converter's first
    /// conversion after the pause off, the channel itself settled.
    #[test]
    fn a_first_conversion_that_is_off_alone_spoils_nothing() {
        let c = chip([0, 1111, 0, 600, 2000, 3333, 0, 0]);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        let mut s = Spread {
            checked: SPREAD_CHECKS,
            ..Spread::default()
        };
        let mut now = 0;
        for _ in 0..20 {
            assert_eq!(ts.spread(&mut s, now), Step::Wait);
            now += 2_000;
            c.borrow_mut().ramp = vec![40];
            let (t, _) = spread_all(&mut ts, &mut s, &mut now, 2_000);
            assert_eq!(t.map(|t| (t.x, t.y, t.z1)), Some((3333, 1111, 600)));
        }
        assert_eq!((s.made, s.unsettled, s.way, s.off), (20, 0, 1, false));
        assert_eq!(s.seen[1][..3], [40, 3333, 3333]);
        assert_eq!((s.seen[0], s.seen[2]), ([0; READ], [0; READ]));
    }

    #[test]
    fn a_spread_reading_ended_early_powers_the_chip_down() {
        let c = chip([0, 1111, 0, 600, 2000, 3333, 0, 0]);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        let mut s = Spread::default();
        assert_eq!(ts.spread(&mut s, 0), Step::Wait);
        ts.spread_end(&mut s);
        assert!(!s.under_way());
        assert_eq!(c.borrow().log[3], "tx c0");
        // nothing under way: nothing clocked
        let n = c.borrow().log.len();
        ts.spread_end(&mut s);
        assert_eq!(c.borrow().log.len(), n);
    }

    #[test]
    fn a_stylus_lifted_through_a_spread_reading_reads_as_no_touch() {
        let c = chip([0, 1111, 0, 600, 2000, 3333, 0, 0]);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        let mut s = Spread::default();
        assert_eq!(ts.spread(&mut s, 0), Step::Wait);
        c.borrow_mut().values = [0, 4095, 0, 0, 4095, 0, 0, 0];
        let mut now = 2_000;
        // X was 3333 at its turning on and reads 0 now: no pressure
        assert_eq!(spread_all(&mut ts, &mut s, &mut now, 2_000).0, None);
        assert!(!s.under_way());
    }

    #[test]
    fn a_channel_settles_for_a_fixed_time_then_averages() {
        // A slow approach whose steps get small long before it arrives (the
        // X51v's tail): stopping at "two in a row agree" would keep ~1500.
        let c = chip([0; 8]);
        let mut ramp: Vec<u16> = Vec::new();
        let mut v = 100.0f64;
        for _ in 0..settle_for(channel::X) {
            v += (2000.0 - v) * 0.05;
            ramp.push(v as u16);
        }
        ramp.extend([1998, 2002, 2000, 2001, 1999, 2000, 2003, 1997]);
        c.borrow_mut().ramp = ramp.clone();
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        let s = ts.settle(channel::X);
        assert_eq!(s.value, 2000);
        assert_eq!(s.curve[0], 195);
        // The curve's points past the settling aren't reached.
        assert!(s.curve[1] < s.curve[2] && s.curve[2] < s.curve[3]);
        assert_eq!(s.curve[4..], [0, 0]);
        // Settled for less, the value would have been further off.
        let early_x = |k: usize| {
            let at = usize::from(EARLY_AT[k]);
            let sum: u32 = ramp[at..at + 8].iter().map(|&v| u32::from(v)).sum();
            ((sum + 4) / 8) as u16
        };
        // X settles 32: only the 16-conversion value fits.
        assert_eq!(s.early, [early_x(0), 0, 0, 0]);
        assert!(s.early[0] < s.value);
    }

    #[test]
    fn early_values_only_inside_the_settling() {
        let c = chip([0, 1111, 0, 600, 2000, 3333, 0, 0]);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        // X and Y settle 32: only the 16-conversion value fits.
        assert_eq!(ts.settle(channel::X).early, [3333, 0, 0, 0]);
        assert_eq!(ts.settle(channel::Y).early, [1111, 0, 0, 0]);
    }

    #[test]
    fn command_bytes_with_power_down_bits() {
        assert_eq!(command_pd(channel::X, pd::ADC_ON), 0xD1);
        assert_eq!(command_pd(channel::Z2, pd::IDLE), 0xC0);
        assert_eq!(command_pd(channel::Y, 7), 0x93); // masked to two bits
    }

    #[test]
    fn zero_pressure_samples_are_discarded() {
        let c = chip([0, 1111, 0, 0, 2000, 3333, 0, 0]); // Z1 = 0
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(false));
        assert!(ts.sample().is_none());
    }

    #[test]
    fn no_sample_without_pen() {
        let c = chip([0; 8]);
        let mut ts = Tsc2046::new(Spi(c.clone()), Cs(c.clone()), Pen(true));
        assert!(ts.sample().is_none());
        assert!(c.borrow().log.is_empty());
    }
}
