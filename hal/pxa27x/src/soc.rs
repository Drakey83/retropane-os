//! PXA27x interrupt controller and OS timer register logic, generic over
//! [`RegisterBus`] so it's unit-tested with the mock (PXA27x Developer's
//! Manual: interrupt controller and OS timer chapters; IRQ numbers match QEMU's
//! `pxa.h`, which follows the manual).

use rp_hal_api::RegisterBus;

/// Interrupt sources used so far.
pub mod irq {
    /// USB host, the controller's own line (`IRQ_USBH1` in Linux's list: a
    /// claim until the X51v's first host run).
    pub const USB_HOST: u32 = 3;
    /// Keypad controller.
    pub const KEYPAD: u32 = 4;
    /// GPIO 0 edge detect.
    pub const GPIO0: u32 = 8;
    /// GPIO 1 edge detect.
    pub const GPIO1: u32 = 9;
    /// GPIO 2..120 edge detect.
    pub const GPIO_X: u32 = 10;
    /// USB client (the device controller, UDC).
    pub const USB_CLIENT: u32 = 11;
    /// The core's performance monitor (an event counter's overflow; Linux's
    /// `IRQ_PMU`, a claim until the X51v's event sampler fires).
    pub const PMU: u32 = 12;
    /// MMC/SD controller.
    pub const MMC: u32 = 23;
    /// SSP1.
    pub const SSP1: u32 = 24;
    /// OS timer channels 4-11 (channel 4: the soft run limit).
    pub const OST_4_11: u32 = 7;
    /// OS timer match 1 (the tick).
    pub const OST1: u32 = 27;
    /// OS timer match 2 (the spare channel, [`super::SpareTimer`]).
    pub const OST2: u32 = 28;
    /// The real-time clock's alarm ([`crate::rtc`]).
    pub const RTC_ALARM: u32 = 31;
}

/// The identifier a GPIO pin's edge interrupt is signalled under
/// ([`Dispatch::handle`]'s callback, `IrqLine::id`): after the 64 possible
/// controller sources.
#[must_use]
pub const fn gpio_line(pin: u8) -> u32 {
    64 + pin as u32
}

/// Interrupt controller registers.
pub mod intc_reg {
    /// IRQ pending (sources 0-31).
    pub const ICIP: usize = 0x00;
    /// Mask (1 = enabled), sources 0-31.
    pub const ICMR: usize = 0x04;
    /// Level (0 = IRQ, 1 = FIQ), sources 0-31.
    pub const ICLR: usize = 0x08;
    /// FIQ pending, sources 0-31.
    pub const ICFP: usize = 0x0C;
    /// Control: bit 0 DIM (only unmasked sources wake from idle).
    pub const ICCR: usize = 0x14;
    /// IRQ pending, sources 32-39.
    pub const ICIP2: usize = 0x9C;
    /// Mask, sources 32-39.
    pub const ICMR2: usize = 0xA0;
    /// Level, sources 32-39.
    pub const ICLR2: usize = 0xA4;
    /// FIQ pending, sources 32-39.
    pub const ICFP2: usize = 0xA8;
}

/// OS timer registers.
pub mod ost_reg {
    /// Match 1.
    pub const OSMR1: usize = 0x04;
    /// Match 2.
    pub const OSMR2: usize = 0x08;
    /// Match 3 (the watchdog's).
    pub const OSMR3: usize = 0x0C;
    /// Watchdog enable: bit 0 resets the chip on a match-3 (set-only).
    pub const OWER: usize = 0x18;
    /// Counter 0.
    pub const OSCR0: usize = 0x10;
    /// Status (write 1 to clear).
    pub const OSSR: usize = 0x14;
    /// Interrupt enable.
    pub const OIER: usize = 0x1C;
    /// Counter 4 (channel 4's own counter, at the resolution `OMCR4` sets).
    pub const OSCR4: usize = 0x40;
    /// Match 4.
    pub const OSMR4: usize = 0x80;
    /// Match control 4: bits 2-0 the resolution (2: 1 ms ticks).
    pub const OMCR4: usize = 0xC0;
}

/// The interrupt controller.
pub struct Intc<B>(pub B);

impl<B: RegisterBus> Intc<B> {
    /// Everything masked and routed to IRQ (not FIQ); only unmasked sources
    /// wake the core from idle.
    pub fn reset(&mut self) {
        self.0.write32(intc_reg::ICMR, 0);
        self.0.write32(intc_reg::ICMR2, 0);
        self.0.write32(intc_reg::ICLR, 0);
        self.0.write32(intc_reg::ICLR2, 0);
        self.0.write32(intc_reg::ICCR, 1);
    }

    fn mask_reg(n: u32) -> (usize, u32) {
        if n < 32 {
            (intc_reg::ICMR, 1 << n)
        } else {
            (intc_reg::ICMR2, 1 << (n - 32))
        }
    }

    /// Unmasks source `n` (0-39).
    pub fn enable(&mut self, n: u32) {
        let (r, bit) = Self::mask_reg(n);
        let v = self.0.read32(r) | bit;
        self.0.write32(r, v);
    }

    /// Routes source `n` (0-39) to FIQ (`true`) or IRQ (`false`).
    pub fn route_fiq(&mut self, n: u32, fiq: bool) {
        let (r, bit) = if n < 32 {
            (intc_reg::ICLR, 1 << n)
        } else {
            (intc_reg::ICLR2, 1 << (n - 32))
        };
        let v = self.0.read32(r);
        self.0.write32(r, if fiq { v | bit } else { v & !bit });
    }

    /// Masks source `n` (0-39).
    pub fn disable(&mut self, n: u32) {
        let (r, bit) = Self::mask_reg(n);
        let v = self.0.read32(r) & !bit;
        self.0.write32(r, v);
    }

    /// Pending, unmasked IRQ sources as a 40-bit mask.
    pub fn pending(&mut self) -> u64 {
        u64::from(self.0.read32(intc_reg::ICIP))
            | (u64::from(self.0.read32(intc_reg::ICIP2) & 0xFF) << 32)
    }
}

/// GPIO edge-detect registers, one per bank of 32 pins (PXA27x manual: the
/// fourth bank sits at +0x100).
pub mod gpio_reg {
    /// Rising-edge detect enable.
    pub const GRER: [usize; 4] = [0x30, 0x34, 0x38, 0x130];
    /// Falling-edge detect enable.
    pub const GFER: [usize; 4] = [0x3C, 0x40, 0x44, 0x13C];
    /// Edge detect status (write 1 to clear).
    pub const GEDR: [usize; 4] = [0x48, 0x4C, 0x50, 0x148];
}

/// Highest GPIO number.
pub const MAX_GPIO: u8 = 120;

/// Which edges of a GPIO raise its interrupt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    /// Low to high.
    Rising,
    /// High to low.
    Falling,
    /// Either.
    Both,
}

/// The GPIO edge-detect registers. ADR-0007 rule 7: these belong to the
/// interrupt layer; GPIO drivers own direction and level only.
pub struct GpioEdges<B>(pub B);

impl<B: RegisterBus> GpioEdges<B> {
    fn bank(pin: u8) -> (usize, u32) {
        debug_assert!(pin <= MAX_GPIO, "GPIO {pin} doesn't exist");
        (usize::from(pin / 32), 1 << (pin % 32))
    }

    /// Enables edge detection on `pin`, after clearing any edge it already
    /// recorded (left by an earlier owner, it would read as a fresh event
    /// the moment the interrupt is claimed: the spare timer's class).
    pub fn arm(&mut self, pin: u8, edge: Edge) {
        let (b, bit) = Self::bank(pin);
        self.0.write32(gpio_reg::GEDR[b], bit);
        let set = |bus: &mut B, reg: usize, on: bool| {
            let v = bus.read32(reg);
            bus.write32(reg, if on { v | bit } else { v & !bit });
        };
        set(&mut self.0, gpio_reg::GRER[b], edge != Edge::Falling);
        set(&mut self.0, gpio_reg::GFER[b], edge != Edge::Rising);
    }

    /// Disables edge detection on `pin` (its interrupt is masked).
    pub fn disarm(&mut self, pin: u8) {
        let (b, bit) = Self::bank(pin);
        for reg in [gpio_reg::GRER[b], gpio_reg::GFER[b]] {
            let v = self.0.read32(reg) & !bit;
            self.0.write32(reg, v);
        }
    }

    /// Reads and clears the edge-detect status of every bank.
    pub fn take_events(&mut self) -> [u32; 4] {
        let mut ev = [0; 4];
        for (e, &reg) in ev.iter_mut().zip(&gpio_reg::GEDR) {
            *e = self.0.read32(reg);
            if *e != 0 {
                self.0.write32(reg, *e);
            }
        }
        ev
    }
}

/// Interrupt ownership and signalling (ADR-0007): which sources are claimed,
/// which have fired, and which fired with no owner. The first-level handler
/// only masks and signals; owners service their device in their own thread.
#[derive(Default)]
pub struct Dispatch {
    claimed: u64,
    claimed_gpio: [u32; 4],
    signalled: u64,
    signalled_gpio: [u32; 4],
    /// Unowned interrupt-controller sources that fired (now masked).
    pub unclaimed: u64,
    /// Unowned GPIO edges that fired (edge detection now off).
    pub unclaimed_gpio: [u32; 4],
}

/// The GPIO summary interrupts: serviced through the edge registers.
pub const GPIO_SOURCES: u64 = (1 << irq::GPIO0) | (1 << irq::GPIO1) | (1 << irq::GPIO_X);

impl Dispatch {
    /// No claims.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            claimed: 0,
            claimed_gpio: [0; 4],
            signalled: 0,
            signalled_gpio: [0; 4],
            unclaimed: 0,
            unclaimed_gpio: [0; 4],
        }
    }

    /// Claims interrupt-controller source `n`. False if it's taken or is a
    /// GPIO summary source (claim the pin instead).
    pub fn claim(&mut self, n: u32) -> bool {
        if n >= 40 {
            return false;
        }
        let bit = 1u64 << n;
        if self.claimed & bit != 0 || GPIO_SOURCES & bit != 0 {
            return false;
        }
        self.claimed |= bit;
        true
    }

    /// Claims GPIO `pin`'s edge interrupt. False if it's taken.
    pub fn claim_gpio(&mut self, pin: u8) -> bool {
        if pin > MAX_GPIO {
            return false;
        }
        let (b, bit) = (usize::from(pin / 32), 1u32 << (pin % 32));
        if self.claimed_gpio[b] & bit != 0 {
            return false;
        }
        self.claimed_gpio[b] |= bit;
        true
    }

    /// GPIO `pin` watched, not claimed: its next edge is kept
    /// ([`gpio_moved`](Self:gpio_moved)) and nobody woken for it, so a
    /// line nobody serves for hours (a card's, under a game: R1168) can't
    /// keep every sleep from starting, as an unserved claim would. An edge
    /// kept before is forgotten. False if the pin is claimed.
    pub fn watch_gpio(&mut self, pin: u8) -> bool {
        if pin > MAX_GPIO {
            return false;
        }
        let (b, bit) = (usize::from(pin / 32), 1u32 << (pin % 32));
        // (an edge nobody claimed is recorded already: that is the record)
        self.unclaimed_gpio[b] &= !bit;
        self.claimed_gpio[b] & bit == 0
    }

    /// Whether watched GPIO `pin`'s edge came since it was watched.
    #[must_use]
    pub fn gpio_moved(&self, pin: u8) -> bool {
        self.unclaimed_gpio[usize::from(pin / 32) & 3] & (1 << (pin % 32)) != 0
    }

    /// The first-level handler for the `pending` sources (the caller has
    /// already serviced its own, e.g. the tick, and left them out). Each
    /// claimed source or pin that fires is masked, recorded, and passed to
    /// `signalled` (controller source `n`, or [`gpio_line`] for a pin), so
    /// the kernel can wake the thread that waits for it.
    pub fn handle<I: RegisterBus, G: RegisterBus>(
        &mut self,
        intc: &mut Intc<I>,
        gpio: &mut GpioEdges<G>,
        pending: u64,
        signalled: &mut dyn FnMut(u32),
    ) {
        if pending & GPIO_SOURCES != 0 {
            let ev = gpio.take_events();
            for (b, &e) in ev.iter().enumerate() {
                let mut rest = e;
                while rest != 0 {
                    let i = rest.trailing_zeros();
                    rest &= rest - 1;
                    gpio.disarm((b as u32 * 32 + i) as u8);
                    if self.claimed_gpio[b] & (1 << i) != 0 {
                        self.signalled_gpio[b] |= 1 << i;
                        signalled(gpio_line((b as u32 * 32 + i) as u8));
                    } else {
                        self.unclaimed_gpio[b] |= 1 << i;
                    }
                }
            }
        }
        let mut rest = pending & !GPIO_SOURCES;
        while rest != 0 {
            let n = rest.trailing_zeros();
            rest &= rest - 1;
            intc.disable(n);
            if self.claimed & (1 << n) != 0 {
                self.signalled |= 1 << n;
                signalled(n);
            } else {
                self.unclaimed |= 1 << n;
            }
        }
    }

    /// Whether any claimed source or pin is signalled.
    #[must_use]
    pub fn any_signalled(&self) -> bool {
        self.signalled != 0 || self.signalled_gpio.iter().any(|&w| w != 0)
    }

    /// The lowest signalled source, or 64 and the pin for a GPIO's; none taken.
    #[must_use]
    pub fn first_signal(&self) -> Option<u32> {
        if self.signalled != 0 {
            return Some(self.signalled.trailing_zeros());
        }
        self.signalled_gpio
            .iter()
            .zip(0u32..)
            .find(|(w, _)| **w != 0)
            .map(|(w, i)| 64 + 32 * i + w.trailing_zeros())
    }

    /// Takes (and clears) source `n`'s signal.
    pub fn take_signal(&mut self, n: u32) -> bool {
        let bit = 1u64 << n;
        let was = self.signalled & bit != 0;
        self.signalled &= !bit;
        was
    }

    /// Takes (and clears) GPIO `pin`'s signal.
    pub fn take_gpio_signal(&mut self, pin: u8) -> bool {
        let (b, bit) = (usize::from(pin / 32), 1u32 << (pin % 32));
        let was = self.signalled_gpio[b] & bit != 0;
        self.signalled_gpio[b] &= !bit;
        was
    }
}

/// OS timer channels 5-11 (counter `OSCRx` at `0x40 + 4x`, match control
/// `OMCRx` at `0xC0 + 4x`, x = 4..11), raw, for finding how to run one on
/// the 32.768 kHz oscillator: a clock from a different crystal than the
/// core's and OSCR0's 13 MHz, for measuring jitter between the two
/// (ADR-0029, `rp-noise`). Channel 4 is the run limit's and is refused.
/// On the X51v, `OMCR5 = 0x81` with `OSCR5` written before or after it
/// never counted (2026-10-15, `rp-noise` runs 1 and 2); on 2026-12-11 it
/// counted to the match value a previous run left and stopped there, so
/// bit 6 (P) is read as "go on counting past a match": without it the
/// channel stops at its match, at once when that is the reset value 0
/// (R651). Confirmed 2026-12-11 with a match at 10 (channels 5, 6, 8, 11
/// stopped there), and a channel starts only at a count written after its
/// mode: write `OMCRx` first, then `OSCRx`. The emulator models both
/// (rp-v0.53.0, R684).
pub struct OstChannels<B>(pub B);

impl<B: RegisterBus> OstChannels<B> {
    fn ok(ch: u8) -> bool {
        (5..=11).contains(&ch)
    }

    /// Writes `OMCRx` (ignored for channels outside 5-11).
    pub fn set_mode(&mut self, ch: u8, value: u32) {
        if Self::ok(ch) {
            self.0.write32(0xC0 + 4 * usize::from(ch - 4), value);
        }
    }

    /// Reads `OMCRx` back (0 outside 5-11).
    pub fn mode(&mut self, ch: u8) -> u32 {
        if Self::ok(ch) {
            self.0.read32(0xC0 + 4 * usize::from(ch - 4))
        } else {
            0
        }
    }

    /// Writes `OSCRx` (ignored outside 5-11).
    pub fn set_count(&mut self, ch: u8, value: u32) {
        if Self::ok(ch) {
            self.0
                .write32(ost_reg::OSCR4 + 4 * usize::from(ch - 4), value);
        }
    }

    /// Reads `OSCRx` (0 outside 5-11).
    pub fn count(&mut self, ch: u8) -> u32 {
        if Self::ok(ch) {
            self.0.read32(ost_reg::OSCR4 + 4 * usize::from(ch - 4))
        } else {
            0
        }
    }

    /// `OSSR` and `OIER`: which channels have matched, and which may
    /// interrupt (a diagnosis when a match's interrupt never came).
    pub fn status(&mut self) -> (u32, u32) {
        (self.0.read32(ost_reg::OSSR), self.0.read32(ost_reg::OIER))
    }

    /// Arms channel `ch`'s match at count `at`: its status bit cleared,
    /// its interrupt enabled (the shared `irq::OST_4_11`). `OIER` is shared:
    /// call with IRQs masked.
    pub fn arm_match(&mut self, ch: u8, at: u32) {
        if Self::ok(ch) {
            self.0.write32(ost_reg::OSMR4 + 4 * usize::from(ch - 4), at);
            self.0.write32(ost_reg::OSSR, 1 << ch);
            let oier = self.0.read32(ost_reg::OIER) | 1 << ch;
            self.0.write32(ost_reg::OIER, oier);
        }
    }

    /// [`arm_match`](Self:arm_match), then whether the match will fire:
    /// the count read just after is still short of `at`, or the match
    /// already fired (the count stepped onto it in between). False when
    /// the count had already reached or passed `at`: the PXA27x compares
    /// as the counter steps, so that match is met only after the counter
    /// wraps, 2^32 ticks on (36 hours at 32 kHz). A caller that can be
    /// late (an interrupt between its read and its write, a busy bus, an
    /// emulator whose time is the PC's) arms again further out instead of
    /// waiting for a tick that won't come (2026-12-10: the emulator,
    /// modelling this rule since rp-v0.50.0, left ADR-0029's generator
    /// waiting out every such miss until it refused). Call with IRQs
    /// masked, as `arm_match`.
    pub fn arm_match_ahead(&mut self, ch: u8, at: u32) -> bool {
        self.arm_match(ch, at);
        let short = (at.wrapping_sub(self.count(ch)) as i32) > 0;
        short || self.0.read32(ost_reg::OSSR) & 1 << ch != 0
    }

    /// Clears channel `ch`'s match status.
    pub fn ack(&mut self, ch: u8) {
        if Self::ok(ch) {
            self.0.write32(ost_reg::OSSR, 1 << ch);
        }
    }

    /// Disables channel `ch`'s match interrupt and clears its status.
    pub fn disarm_match(&mut self, ch: u8) {
        if Self::ok(ch) {
            let oier = self.0.read32(ost_reg::OIER) & !(1 << ch);
            self.0.write32(ost_reg::OIER, oier);
            self.0.write32(ost_reg::OSSR, 1 << ch);
        }
    }

    /// Stops channels 5-11 and their match interrupts (as the loader
    /// leaves them).
    pub fn stop_all(&mut self) {
        for ch in 5..=11 {
            self.disarm_match(ch);
            self.set_mode(ch, 0);
        }
    }
}

/// What the program before left on the FIQ: Windows Mobile, or whatever
/// ran under it, hands over with timers running and lines routed as it
/// had them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FiqLeft {
    /// `ICFP`: the FIQs waiting, sources 0-31.
    pub waiting: u32,
    /// `ICFP2`: the same, sources 32-39.
    pub waiting2: u32,
    /// `OSSR`: the timer's channels that have matched.
    pub matched: u32,
    /// `OIER`: the timer's channels that may interrupt.
    pub allowed: u32,
}

impl FiqLeft {
    /// As it stands now.
    pub fn read<B: RegisterBus>(ost: &mut B, intc: &mut B) -> Self {
        Self {
            waiting: intc.read32(intc_reg::ICFP),
            waiting2: intc.read32(intc_reg::ICFP2),
            matched: ost.read32(ost_reg::OSSR),
            allowed: ost.read32(ost_reg::OIER),
        }
    }

    /// Whether an FIQ waits that isn't the run limit running out.
    #[must_use]
    pub const fn stray(&self) -> bool {
        self.waiting | self.waiting2 != 0 && self.matched & self.allowed & 1 << 4 == 0
    }

    /// Leaves the FIQ to the run limit alone (timer channel 4, whose
    /// settings and match are kept): channels 5-11, which share its line,
    /// stopped, and every other source back to IRQ. What was there before.
    /// Call with the FIQ masked and before any of those is used.
    pub fn clear<B: RegisterBus>(ost: &mut B, intc: &mut B) -> Self {
        let was = Self::read(ost, intc);
        const SHARED: u32 = 0xFE0;
        if (was.matched | was.allowed) & SHARED != 0 {
            ost.write32(ost_reg::OIER, was.allowed & !SHARED);
            ost.write32(ost_reg::OSSR, SHARED);
        }
        let level = intc.read32(intc_reg::ICLR);
        intc.write32(intc_reg::ICLR, level & 1 << irq::OST_4_11);
        intc.write32(intc_reg::ICLR2, 0);
        was
    }
}

/// OS timer match channel 2: a one-shot timer interrupt for kernel use
/// (the scheduler's alarm is channel 1). Its interrupt is claimed and
/// waited for like any device's (`rt::take_irq(irq::OST2)`).
pub struct SpareTimer<B>(pub B);

impl<B: RegisterBus> SpareTimer<B> {
    /// Fires the channel's interrupt when the counter reaches `at`.
    pub fn arm(&mut self, at: u32) {
        self.0.write32(ost_reg::OSSR, 1 << 2);
        self.0.write32(ost_reg::OSMR2, at);
        let oier = self.0.read32(ost_reg::OIER) | (1 << 2);
        self.0.write32(ost_reg::OIER, oier);
    }

    /// Acknowledges a match (the part of servicing it).
    pub fn ack(&mut self) {
        self.0.write32(ost_reg::OSSR, 1 << 2);
    }

    /// Stops the channel: its interrupt off and any match it left pending
    /// cleared, so a new owner starts quiet (an earlier image can leave it
    /// armed, and its match then fires the moment the line is claimed:
    /// measured on the X51v, an interrupt thread woke 2 ms before its
    /// timer was due).
    pub fn quiesce(&mut self) {
        let oier = self.0.read32(ost_reg::OIER) & !(1 << 2);
        self.0.write32(ost_reg::OIER, oier);
        self.0.write32(ost_reg::OSSR, 1 << 2);
    }

    /// The counter now.
    pub fn now(&mut self) -> u32 {
        self.0.read32(ost_reg::OSCR0)
    }
}

/// The watchdog: OS timer match 3 with `OWER.WME`. Once armed it can't be
/// disarmed (until a reset): it must be fed before every deadline or the
/// chip resets, which is the point: a hung system comes back by itself.
pub struct Watchdog<B>(pub B);

impl<B: RegisterBus> Watchdog<B> {
    /// Arms (if not yet) and sets the deadline `timeout` ticks from now.
    pub fn feed(&mut self, timeout: u32) {
        let now = self.0.read32(ost_reg::OSCR0);
        self.0.write32(ost_reg::OSMR3, now.wrapping_add(timeout));
        self.0.write32(ost_reg::OWER, 1);
    }

    /// Whether it's armed (feeding is then mandatory).
    pub fn armed(&mut self) -> bool {
        self.0.read32(ost_reg::OWER) & 1 != 0
    }
}

/// How far off the watchdog is put for a risky run with the user there
/// (`rt::owner_present`): 20 min. The counter wraps after 22.
pub const PRESENT_MS: u32 = 20 * 60 * 1000;

/// `ms` as ticks of the counter, whole; `None` when it wraps first, and so
/// would come early.
#[must_use]
pub const fn watchdog_ticks(ms: u32) -> Option<u32> {
    let t = ms as u64 * (crate::elapsed::TICK_HZ as u64 / 1000);
    if t < u32::MAX as u64 {
        Some(t as u32)
    } else {
        None
    }
}

/// [`PRESENT_MS`] in ticks: a build where it wraps fails here.
pub const PRESENT_TICKS: u32 = watchdog_ticks(PRESENT_MS).unwrap();

/// Whether counter value `at` is still ahead of `now` (strictly; within
/// half the counter's range, so it works across the wrap).
const fn ahead(at: u32, now: u32) -> bool {
    at.wrapping_sub(now).wrapping_sub(1) < u32::MAX / 2
}

/// The OS timer, used for the periodic tick on match register 1.
pub struct OsTimer<B>(pub B);

impl<B: RegisterBus> OsTimer<B> {
    /// Arms match 1 `period` ticks from now and enables its interrupt.
    pub fn start(&mut self, period: u32) {
        self.0.write32(ost_reg::OSSR, 1 << 1);
        let now = self.0.read32(ost_reg::OSCR0);
        self.arm1(now.wrapping_add(period), period);
        let oier = self.0.read32(ost_reg::OIER) | (1 << 1);
        self.0.write32(ost_reg::OIER, oier);
    }

    /// Arms match 1 as a one-shot alarm at counter value `at` (tickless
    /// scheduling). Returns false if `at` has already passed (no interrupt
    /// would come until the counter wraps), so the caller doesn't sleep.
    pub fn alarm(&mut self, at: u32) -> bool {
        self.0.write32(ost_reg::OSSR, 1 << 1);
        self.0.write32(ost_reg::OSMR1, at);
        let oier = self.0.read32(ost_reg::OIER) | (1 << 1);
        self.0.write32(ost_reg::OIER, oier);
        // Checked after arming: if the deadline is reached now, the match may
        // have been missed.
        let now = self.0.read32(ost_reg::OSCR0);
        ahead(at, now)
    }

    /// Arms match 1 at `at`, or as soon after it as the counter lets: an
    /// interrupt always comes. [`alarm`](Self:alarm) leaves a missed
    /// deadline to its caller, and every caller's second try could be
    /// missed the same way, with the alarm it had written over gone.
    pub fn alarm_surely(&mut self, at: u32) {
        self.0.write32(ost_reg::OSSR, 1 << 1);
        // enabled first: a match met while disabled sets no status
        let oier = self.0.read32(ost_reg::OIER) | (1 << 1);
        self.0.write32(ost_reg::OIER, oier);
        // 20 us after a missed deadline, then 40, 80...
        self.arm1(at, 64);
    }

    /// Whether match 1 has matched, its interrupt not yet taken.
    pub fn alarm_met(&mut self) -> bool {
        self.0.read32(ost_reg::OSSR) & 1 << 1 != 0
    }

    /// Disables the match-1 interrupt.
    pub fn stop(&mut self) {
        let oier = self.0.read32(ost_reg::OIER) & !(1 << 1);
        self.0.write32(ost_reg::OIER, oier);
        self.0.write32(ost_reg::OSSR, 1 << 1);
    }

    /// Acknowledges a match-1 interrupt and re-arms it `period` ticks after the
    /// previous match, so the tick doesn't drift with interrupt latency. If the
    /// next deadline has already passed, it's moved to `period` from now.
    pub fn rearm(&mut self, period: u32) {
        self.0.write32(ost_reg::OSSR, 1 << 1);
        let next = self.0.read32(ost_reg::OSMR1).wrapping_add(period);
        let now = self.0.read32(ost_reg::OSCR0);
        let next = if ahead(next, now) {
            next
        } else {
            now.wrapping_add(period)
        };
        self.arm1(next, period);
    }

    /// Writes match 1 = `at` and makes sure it was in time. The match is an
    /// equality compare, so a deadline the counter passed between being read
    /// and the match being written fires only when the counter comes round
    /// again: 22 minutes (2^32 ticks at 3.25 MHz) with no tick, and a loop
    /// sleeping on it frozen (item 56: the loader stopped after one USB
    /// packet of a reply). Checked by reading the counter after the write,
    /// as [`alarm`](Self:alarm) does; a missed deadline is moved `delay`
    /// ahead of the counter, doubling each time, so this always ends.
    fn arm1(&mut self, mut at: u32, delay: u32) {
        let mut delay = delay.max(1);
        loop {
            self.0.write32(ost_reg::OSMR1, at);
            let now = self.0.read32(ost_reg::OSCR0);
            // Still ahead, or already matched (the interrupt is pending).
            if ahead(at, now) || self.0.read32(ost_reg::OSSR) & 1 << 1 != 0 {
                return;
            }
            if delay > u32::MAX / 4 {
                return; // can't happen: the counter would have to outrun the CPU
            }
            delay *= 2;
            at = now.wrapping_add(delay);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_mock::MockBus;
    extern crate std;
    use std::vec::Vec;

    /// Channel 5 left matched on the run limit's line (the X51v,
    /// 2026-12-26: every program stopped at its first unmasked FIQ), and
    /// another line left on the FIQ: both gone, the run limit untouched.
    #[test]
    fn what_was_left_on_the_fiq_is_cleared_but_the_run_limit() {
        let (mut ost, mut intc) = (MockBus::new(), MockBus::new());
        ost.preset(ost_reg::OSSR, 1 << 5);
        ost.preset(ost_reg::OIER, 1 << 1 | 1 << 4 | 1 << 5);
        intc.preset(intc_reg::ICFP, 1 << irq::OST_4_11);
        intc.preset(intc_reg::ICLR, 1 << irq::OST_4_11 | 1 << 22);
        intc.preset(intc_reg::ICLR2, 3);
        let was = FiqLeft::clear(&mut ost, &mut intc);
        assert!(was.stray());
        assert_eq!(was.matched, 1 << 5);
        assert_eq!(ost.value(ost_reg::OIER), 1 << 1 | 1 << 4);
        let acked = ost.writes().into_iter().rfind(|w| w.0 == ost_reg::OSSR);
        assert_eq!(
            acked.map(|w| w.1 & 1 << 4),
            Some(0),
            "the limit's match kept"
        );
        assert_eq!(intc.value(intc_reg::ICLR), 1 << irq::OST_4_11);
        assert_eq!(intc.value(intc_reg::ICLR2), 0);
        // The run limit's own: not a stray one.
        let limit = FiqLeft {
            waiting: 1 << 7,
            matched: 1 << 4,
            allowed: 1 << 4,
            ..FiqLeft::default()
        };
        assert!(!limit.stray());
        assert!(!FiqLeft::default().stray());
    }

    #[test]
    fn twenty_minutes_with_the_owner_there_never_wrap() {
        assert_eq!(PRESENT_TICKS, 3_900_000_000);
        assert_eq!(u64::from(PRESENT_TICKS), u64::from(PRESENT_MS) * 3_250);
        // 22 min 1 s is past the counter: refused, not come early
        assert_eq!(watchdog_ticks((22 * 60 + 1) * 1000 + 600), None);
        // set near the wrap, it still comes that far on
        let mut w = Watchdog(MockBus::new());
        w.0.preset(ost_reg::OSCR0, u32::MAX - 5);
        w.feed(PRESENT_TICKS);
        assert_eq!(
            w.0.value(ost_reg::OSMR3).wrapping_sub(u32::MAX - 5),
            PRESENT_TICKS
        );
    }

    #[test]
    fn feeding_the_watchdog_moves_its_deadline_and_arms_it() {
        let mut w = Watchdog(MockBus::new());
        w.0.preset(ost_reg::OSCR0, 1_000);
        assert!(!w.armed());
        w.feed(500);
        assert_eq!(w.0.value(ost_reg::OSMR3), 1_500);
        assert!(w.armed());
        w.0.preset(ost_reg::OSCR0, u32::MAX - 10);
        w.feed(100);
        assert_eq!(w.0.value(ost_reg::OSMR3), 89, "wraps with the counter");
    }

    #[test]
    fn the_spare_timer_arms_and_acknowledges_channel_2_only() {
        let mut t = SpareTimer(MockBus::new());
        t.0.preset(ost_reg::OIER, 1 << 1); // the alarm's enable stays
        t.arm(7000);
        assert_eq!(t.0.value(ost_reg::OSMR2), 7000);
        assert_eq!(t.0.value(ost_reg::OIER), (1 << 1) | (1 << 2));
        t.ack();
        assert_eq!(t.0.writes().last(), Some(&(ost_reg::OSSR, 1 << 2)));
    }

    #[test]
    fn arming_a_pin_clears_only_its_own_stale_edge() {
        let mut g = GpioEdges(MockBus::new());
        g.arm(37, Edge::Rising);
        // GEDR is write-1-to-clear: exactly this pin's bit, in its bank,
        // before detection is enabled.
        let writes = g.0.writes();
        assert_eq!(writes.first(), Some(&(gpio_reg::GEDR[1], 1 << 5)));
        assert!(
            writes
                .iter()
                .filter(|(r, _)| gpio_reg::GEDR.contains(r))
                .count()
                == 1
        );
    }

    #[test]
    fn a_quiesced_spare_timer_is_off_with_nothing_pending() {
        let mut t = SpareTimer(MockBus::new());
        // Left armed by an earlier owner, next to the alarm's enable.
        t.0.preset(ost_reg::OIER, (1 << 1) | (1 << 2));
        t.quiesce();
        assert_eq!(t.0.value(ost_reg::OIER), 1 << 1, "only channel 2 off");
        assert_eq!(t.0.writes().last(), Some(&(ost_reg::OSSR, 1 << 2)));
    }

    #[test]
    fn an_alarm_asked_for_surely_is_always_ahead_of_the_counter() {
        let mut t = OsTimer(MockBus::new());
        t.0.preset(ost_reg::OSCR0, 1000);
        t.alarm_surely(5000);
        assert_eq!(t.0.value(ost_reg::OSMR1), 5000);
        assert_ne!(t.0.value(ost_reg::OIER) & 1 << 1, 0);
        // passed already, or reached this tick: soon, never after the wrap
        for at in [900, 1000] {
            let mut t = OsTimer(MockBus::new());
            t.0.preset(ost_reg::OSCR0, 1000);
            // (the chip clears the status written; the mock keeps it)
            t.0.script_reads(ost_reg::OSSR, &[0, 0, 0]);
            t.alarm_surely(at);
            let m = t.0.value(ost_reg::OSMR1);
            assert!((1001..1200).contains(&m), "{at}: {m}");
        }
    }

    #[test]
    fn alarms_in_the_past_are_reported() {
        let mut t = OsTimer(MockBus::new());
        t.0.preset(ost_reg::OSCR0, 1000);
        assert!(t.alarm(5000), "future deadline: armed");
        assert_eq!(t.0.value(ost_reg::OSMR1), 5000);
        assert_eq!(t.0.value(ost_reg::OIER) & 2, 2);
        assert!(!t.alarm(1000), "now: too late to wait for");
        assert!(!t.alarm(900), "past");
        t.0.preset(ost_reg::OSCR0, u32::MAX - 10);
        assert!(t.alarm(20), "after the wrap is the future");
    }

    #[test]
    fn gpio_edges_arm_and_disarm_only_their_pin() {
        let mut g = GpioEdges(MockBus::new());
        g.0.preset(gpio_reg::GRER[2], 1)
            .preset(gpio_reg::GFER[2], 1);
        g.arm(94, Edge::Falling); // bank 2, bit 30
        assert_eq!(g.0.value(gpio_reg::GRER[2]), 1);
        assert_eq!(g.0.value(gpio_reg::GFER[2]), 1 | (1 << 30));
        g.arm(94, Edge::Both);
        assert_eq!(g.0.value(gpio_reg::GRER[2]), 1 | (1 << 30));
        g.disarm(94);
        assert_eq!(g.0.value(gpio_reg::GRER[2]), 1);
        assert_eq!(g.0.value(gpio_reg::GFER[2]), 1);
        g.arm(100, Edge::Rising); // bank 3 lives at +0x100
        assert_eq!(g.0.value(0x130), 1 << 4);
    }

    #[test]
    fn take_events_clears_what_it_read() {
        let mut g = GpioEdges(MockBus::new());
        g.0.preset(gpio_reg::GEDR[2], 1 << 30);
        assert_eq!(g.take_events(), [0, 0, 1 << 30, 0]);
        assert_eq!(
            g.0.writes(),
            [(gpio_reg::GEDR[2], 1 << 30)],
            "write-1-to-clear, banks with events only"
        );
    }

    #[test]
    fn claimed_sources_are_masked_and_signalled() {
        let mut d = Dispatch::new();
        assert!(d.claim(irq::KEYPAD));
        assert!(!d.claim(irq::KEYPAD), "claimed once");
        assert!(!d.claim(irq::GPIO_X), "GPIO summaries are claimed per pin");
        assert!(!d.claim(40));
        let mut intc = Intc(MockBus::new());
        intc.0
            .preset(intc_reg::ICMR, (1 << irq::KEYPAD) | (1 << irq::MMC));
        let mut gpio = GpioEdges(MockBus::new());
        let mut woken = Vec::new();
        d.handle(
            &mut intc,
            &mut gpio,
            (1 << irq::KEYPAD) | (1 << irq::MMC),
            &mut |n| woken.push(n),
        );
        assert_eq!(woken, [irq::KEYPAD], "only the claimed source is passed on");
        assert_eq!(intc.0.value(intc_reg::ICMR), 0, "both masked");
        assert!(d.take_signal(irq::KEYPAD));
        assert!(!d.take_signal(irq::KEYPAD), "signal consumed");
        assert_eq!(d.unclaimed, 1 << irq::MMC, "unowned, recorded");
        assert!(
            gpio.0.log().is_empty(),
            "no GPIO access without a GPIO interrupt"
        );
    }

    #[test]
    fn gpio_pins_are_demultiplexed() {
        let mut d = Dispatch::new();
        assert!(d.claim_gpio(94));
        assert!(!d.claim_gpio(94));
        assert!(!d.claim_gpio(121));
        let mut intc = Intc(MockBus::new());
        let mut gpio = GpioEdges(MockBus::new());
        gpio.0
            .preset(gpio_reg::GEDR[2], (1 << 30) | (1 << 1))
            .preset(gpio_reg::GFER[2], (1 << 30) | (1 << 1));
        let mut woken = Vec::new();
        d.handle(&mut intc, &mut gpio, 1 << irq::GPIO_X, &mut |n| {
            woken.push(n)
        });
        assert_eq!(woken, [gpio_line(94)], "the claimed pin, by its line id");
        assert!(d.any_signalled());
        assert!(d.take_gpio_signal(94));
        assert!(!d.take_gpio_signal(94));
        assert!(!d.any_signalled());
        assert_eq!(d.unclaimed_gpio[2], 1 << 1, "GPIO 65 had no owner");
        assert_eq!(gpio.0.value(gpio_reg::GFER[2]), 0, "both pins disarmed");
        assert!(
            intc.0.log().is_empty(),
            "the summary interrupt stays enabled"
        );
    }

    /// R1168: a watched pin's edge is kept until it is watched again, and
    /// wakes nobody.
    #[test]
    fn a_watched_pin_keeps_its_edge_and_wakes_nobody() {
        let mut d = Dispatch::new();
        assert!(d.claim_gpio(94));
        assert!(!d.watch_gpio(94), "claimed: its owner's");
        assert!(d.watch_gpio(12));
        assert!(!d.gpio_moved(12));
        let mut intc = Intc(MockBus::new());
        let mut gpio = GpioEdges(MockBus::new());
        gpio.0
            .preset(gpio_reg::GEDR[0], 1 << 12)
            .preset(gpio_reg::GRER[0], 1 << 12);
        let mut woken = Vec::new();
        d.handle(&mut intc, &mut gpio, 1 << irq::GPIO_X, &mut |n| {
            woken.push(n)
        });
        assert!(woken.is_empty() && !d.any_signalled());
        assert_eq!(gpio.0.value(gpio_reg::GRER[0]), 0, "one edge is enough");
        assert!(d.gpio_moved(12) && d.gpio_moved(12), "kept");
        assert!(!d.gpio_moved(13));
        assert!(d.watch_gpio(12));
        assert!(!d.gpio_moved(12), "watched afresh");
    }

    #[test]
    fn reset_masks_everything_and_sets_dim() {
        let mut i = Intc(MockBus::new());
        i.reset();
        let b = i.0;
        assert_eq!(b.value(intc_reg::ICMR), 0);
        assert_eq!(b.value(intc_reg::ICCR), 1);
    }

    #[test]
    fn enable_and_disable_touch_only_their_bit() {
        let mut bus = MockBus::new();
        bus.preset(intc_reg::ICMR, 1 << 4);
        let mut i = Intc(bus);
        i.enable(irq::OST1);
        i.enable(35);
        assert_eq!(i.0.value(intc_reg::ICMR), (1 << 4) | (1 << 27));
        assert_eq!(i.0.value(intc_reg::ICMR2), 1 << 3);
        i.disable(irq::KEYPAD);
        assert_eq!(i.0.value(intc_reg::ICMR), 1 << 27);
    }

    #[test]
    fn pending_combines_both_banks() {
        let mut bus = MockBus::new();
        bus.preset(intc_reg::ICIP, 1 << 27)
            .preset(intc_reg::ICIP2, 0x101);
        assert_eq!(Intc(bus).pending(), (1 << 27) | (1 << 32));
    }

    #[test]
    fn start_arms_match1_relative_to_now() {
        let mut bus = MockBus::new();
        bus.preset(ost_reg::OSCR0, 1000);
        let mut t = OsTimer(bus);
        t.start(16_250);
        assert_eq!(t.0.value(ost_reg::OSMR1), 17_250);
        assert_eq!(t.0.value(ost_reg::OIER), 2);
    }

    #[test]
    fn rearm_keeps_cadence_and_recovers_from_overruns() {
        let mut bus = MockBus::new();
        bus.preset(ost_reg::OSMR1, 10_000)
            .preset(ost_reg::OSCR0, 10_050);
        let mut t = OsTimer(bus);
        t.rearm(1000);
        assert_eq!(t.0.value(ost_reg::OSMR1), 11_000); // no drift
        t.0.preset(ost_reg::OSCR0, 13_500); // missed two ticks
        t.rearm(1000);
        assert_eq!(t.0.value(ost_reg::OSMR1), 14_500); // resynchronised
        assert!(t.0.writes().contains(&(ost_reg::OSSR, 2)));
    }

    /// The OS timer as the hardware behaves, with a counter that moves
    /// `step` ticks at every register access (the time between reading the
    /// counter and writing a match: an FIQ, a slow bus, an emulator's host
    /// thread paused). Match 1 is an equality compare: it fires (sets
    /// `OSSR` bit 1) only if the counter reaches it after it's written.
    struct MovingOst {
        oscr: u32,
        step: u32,
        osmr1: u32,
        ossr: u32,
    }

    impl MovingOst {
        fn tick(&mut self) {
            let before = self.oscr;
            self.oscr = self.oscr.wrapping_add(self.step);
            // Passed the match during this step (including landing on it).
            if self.osmr1.wrapping_sub(before).wrapping_sub(1) < self.step {
                self.ossr |= 1 << 1;
            }
        }

        /// Whether a tick is still coming before the counter wraps: the
        /// match is ahead, or it has fired and the interrupt is pending.
        fn tick_coming(&self) -> bool {
            self.ossr & 1 << 1 != 0 || ahead(self.osmr1, self.oscr)
        }
    }

    impl RegisterBus for MovingOst {
        fn read32(&mut self, offset: usize) -> u32 {
            let v = match offset {
                ost_reg::OSCR0 => self.oscr,
                ost_reg::OSMR1 => self.osmr1,
                ost_reg::OSSR => self.ossr,
                _ => 0,
            };
            self.tick();
            v
        }

        fn write32(&mut self, offset: usize, value: u32) {
            match offset {
                ost_reg::OSMR1 => self.osmr1 = value,
                ost_reg::OSSR => self.ossr &= !value,
                _ => {}
            }
            self.tick();
        }
    }

    #[test]
    fn a_late_tick_is_never_lost_to_the_counter_passing_its_match() {
        // Item 56: the handler ran almost a whole period late, so the next
        // deadline was a few ticks ahead when read and behind when written.
        // Every lateness and access time around that edge, and the wrap.
        for base in [10_000u32, u32::MAX - 1_500] {
            for step in 1..=8 {
                for late in 900..=1_000 {
                    let mut t = OsTimer(MovingOst {
                        oscr: base.wrapping_add(late),
                        step,
                        osmr1: base,
                        ossr: 1 << 1,
                    });
                    t.rearm(1_000);
                    assert!(
                        t.0.tick_coming(),
                        "rearm: base {base} late {late} step {step}: no tick for 22 minutes"
                    );
                }
                for period in 1..=16 {
                    let mut t = OsTimer(MovingOst {
                        oscr: base,
                        step,
                        osmr1: 0,
                        ossr: 0,
                    });
                    t.start(period);
                    assert!(
                        t.0.tick_coming(),
                        "start: base {base} period {period} step {step}"
                    );
                }
            }
        }
    }

    #[test]
    fn rearm_handles_counter_wrap() {
        let mut bus = MockBus::new();
        bus.preset(ost_reg::OSMR1, u32::MAX - 100)
            .preset(ost_reg::OSCR0, u32::MAX - 50);
        let mut t = OsTimer(bus);
        t.rearm(1000);
        assert_eq!(
            t.0.value(ost_reg::OSMR1),
            (u32::MAX - 100).wrapping_add(1000)
        );
    }

    #[test]
    fn sources_route_to_fiq_and_back() {
        let mut i = Intc(MockBus::new());
        i.0.preset(intc_reg::ICLR, 1 << 3);
        i.route_fiq(irq::OST_4_11, true);
        assert_eq!(i.0.value(intc_reg::ICLR), 1 << 3 | 1 << irq::OST_4_11);
        i.route_fiq(irq::OST_4_11, false);
        assert_eq!(i.0.value(intc_reg::ICLR), 1 << 3, "others untouched");
        i.route_fiq(33, true);
        assert_eq!(i.0.value(intc_reg::ICLR2), 1 << 1);
    }
}
