//! PXA27x SSP serial port in SPI mode (docs/hw/touch.md, "PXA27x SSP").

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_hal_api::{Field, RegisterBus, SpiBus, SpiLeg, SpiRunner};

/// Register offsets.
pub mod reg {
    /// Control 0.
    pub const SSCR0: usize = 0x00;
    /// Control 1.
    pub const SSCR1: usize = 0x04;
    /// Status.
    pub const SSSR: usize = 0x08;
    /// Data FIFO.
    pub const SSDR: usize = 0x10;
}

const SSCR0_DSS: Field = Field::new(0, 4);
const SSCR0_FRF: Field = Field::new(4, 2);
const SSCR0_SSE: Field = Field::bit(7);
const SSCR0_SCR: Field = Field::new(8, 12);
/// The data size's fifth bit: 16 more.
const SSCR0_EDSS: Field = Field::bit(20);
/// The FIFOs' thresholds, one less than the entries they stand for.
const SSCR1_TFT: Field = Field::new(6, 4);
const SSCR1_RFT: Field = Field::new(10, 4);
const SSCR1_RSRE: Field = Field::bit(20);
const SSCR1_TSRE: Field = Field::bit(21);
const SSSR_TNF: Field = Field::bit(2);
const SSSR_RNE: Field = Field::bit(3);

/// SSP input clock.
pub const SSP_CLOCK_HZ: u32 = 13_000_000;

/// Slowest serial clock the SSP can make: 13 MHz / 4096.
pub const SSP_MIN_HZ: u32 = SSP_CLOCK_HZ.div_ceil(4096);

/// The serial clock rate divisor (SCR) for at most `hz`. Rates above
/// [`SSP_CLOCK_HZ`] give the fastest clock, which still honours "at most".
///
/// # Panics
/// In debug builds, if `hz` is below [`SSP_MIN_HZ`]: no divisor can make a
/// clock that slow, and silently running faster than asked could break the
/// device on the other end.
#[must_use]
pub fn scr_for(hz: u32) -> u32 {
    debug_assert!(hz >= SSP_MIN_HZ, "SPI clock below the SSP's minimum");
    let hz = hz.clamp(SSP_MIN_HZ, SSP_CLOCK_HZ);
    SSP_CLOCK_HZ.div_ceil(hz) - 1
}

/// SSP1's data register and its FIFOs' DMA requests (PXA27x manual, the
/// `DRCMR` table): what a [`SpiRunner`] for the touch screen's port moves.
pub const SSP1_DATA: u32 = 0x4100_0010;
/// Its receive FIFO asks by this one.
pub const SSP1_RX_REQUEST: u8 = 13;
/// Its transmit FIFO by this.
pub const SSP1_TX_REQUEST: u8 = 14;
/// The bytes the port takes or gives at a request: two words.
pub const RUN_BURST: u32 = 8;

/// An SSP port configured for 8-bit SPI mode 0, and for runs of 24-bit words
/// where it has a [`SpiRunner`].
///
/// Rule 0. Dell's touch driver, Linux's and ours clocked each byte with the
/// processor waiting for it. The port has 16 words of FIFO each way and
/// requests of its own: the controller feeds it, and the processor comes
/// back once, for the answers.
#[derive(Debug)]
pub struct Ssp<B, R = ()> {
    regs: B,
    runner: R,
}

impl<B: RegisterBus> Ssp<B> {
    /// Takes the port's registers. Its clock must already be enabled.
    pub fn new(regs: B) -> Self {
        Self { regs, runner: () }
    }

    /// The same port with `runner` for its runs.
    pub fn with_runner<R: SpiRunner>(self, runner: R) -> Ssp<B, R> {
        Ssp {
            regs: self.regs,
            runner,
        }
    }
}

impl<B: RegisterBus, R> Ssp<B, R> {
    /// The port off, then on again with words of `bits` at the clock it has,
    /// its FIFOs empty; `asks`: they ask the DMA controller.
    fn words(&mut self, bits: u32, asks: bool, armed: impl FnOnce(&mut R) -> bool) -> bool {
        let was = self.regs.read32(reg::SSCR0);
        let off = SSCR0_SSE.insert(was, 0);
        self.regs.write32(reg::SSCR0, off);
        let cr0 = SSCR0_DSS.insert(off, (bits - 1) & 0xF);
        let cr0 = SSCR0_EDSS.insert(cr0, (bits - 1) >> 4);
        let cr1 = if asks {
            // asked for at half empty, and as two answers are there
            let c = SSCR1_TFT.insert(0, 7);
            let c = SSCR1_RFT.insert(c, 1);
            SSCR1_RSRE.insert(SSCR1_TSRE.insert(c, 1), 1)
        } else {
            0
        };
        self.regs.write32(reg::SSCR1, cr1);
        self.regs.write32(reg::SSCR0, cr0);
        let ok = armed(&mut self.runner);
        if ok {
            self.regs.write32(reg::SSCR0, SSCR0_SSE.insert(cr0, 1));
        }
        ok
    }

    /// Configures 8-bit Motorola SPI, mode 0, at most `max_hz`, and enables it.
    pub fn configure_spi(&mut self, max_hz: u32) {
        let sscr0 = SSCR0_DSS.insert(0, 7);
        let sscr0 = SSCR0_FRF.insert(sscr0, 0);
        let sscr0 = SSCR0_SCR.insert(sscr0, scr_for(max_hz));
        self.regs.write32(reg::SSCR0, sscr0);
        self.regs.write32(reg::SSCR1, 0);
        self.regs.write32(reg::SSCR0, SSCR0_SSE.insert(sscr0, 1));
    }

    /// Gives the registers back.
    pub fn into_inner(self) -> B {
        self.regs
    }
}

impl<B: RegisterBus, R: SpiRunner> SpiBus for Ssp<B, R> {
    const RUNS: bool = R::RUNS;

    fn run(&mut self, legs: &[SpiLeg]) -> bool {
        let ok = self.words(24, true, |r| r.start(legs));
        if !ok {
            self.end_run();
        }
        ok
    }

    fn ran(&mut self) -> Option<bool> {
        self.runner.done()
    }

    fn kept(&self) -> &[u32] {
        self.runner.kept()
    }

    fn end_run(&mut self) {
        self.runner.stop();
        self.words(8, false, |_| true);
    }

    fn transfer(&mut self, byte: u8) -> u8 {
        while self.regs.read_field(reg::SSSR, SSSR_TNF) == 0 {}
        self.regs.write32(reg::SSDR, u32::from(byte));
        while self.regs.read_field(reg::SSSR, SSSR_RNE) == 0 {}
        self.regs.read32(reg::SSDR) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "below the SSP's minimum")]
    fn refuses_impossibly_slow_clocks() {
        let _ = scr_for(SSP_MIN_HZ - 1);
    }
    use rp_hal_mock::MockBus;

    #[test]
    fn clock_divisor() {
        assert_eq!(scr_for(13_000_000), 0);
        assert_eq!(scr_for(2_000_000), 6); // 1.86 MHz
        assert_eq!(scr_for(2_600_000), 4); // exactly 2.6 MHz
        assert_eq!(scr_for(SSP_MIN_HZ), 0xFFF);
        assert_eq!(scr_for(50_000_000), 0);
    }

    #[test]
    fn configure_sets_format_then_enables() {
        let mut ssp = Ssp::new(MockBus::new());
        ssp.configure_spi(2_600_000);
        let w = ssp.into_inner().writes();
        assert_eq!(w.len(), 3);
        assert_eq!(w[0], (reg::SSCR0, (4 << 8) | 7));
        assert_eq!(w[1], (reg::SSCR1, 0));
        assert_eq!(w[2], (reg::SSCR0, (4 << 8) | 0x80 | 7));
    }

    /// Says yes, and remembers.
    #[derive(Default)]
    struct Runner(bool, u32);
    impl SpiRunner for Runner {
        fn start(&mut self, legs: &[SpiLeg]) -> bool {
            self.1 += legs.len() as u32;
            self.0
        }
        fn done(&mut self) -> Option<bool> {
            Some(true)
        }
        fn kept(&self) -> &[u32] {
            &[7]
        }
        fn stop(&mut self) {
            self.1 += 100;
        }
    }

    const LEG: SpiLeg = SpiLeg {
        word: 0xD1_0000,
        skip: 2,
        keep: 2,
    };

    #[test]
    fn a_run_is_24_bit_words_at_the_same_clock_and_bytes_come_back_after() {
        const BYTES: u32 = (4 << 8) | 0x80 | 7;
        let mut bus = MockBus::new();
        bus.script_reads(reg::SSCR0, &[BYTES, 1 << 20 | BYTES]);
        let mut ssp = Ssp::new(bus).with_runner(Runner(true, 0));
        assert!(ssp.run(&[LEG]));
        assert_eq!((ssp.ran(), ssp.kept()), (Some(true), &[7][..]));
        ssp.end_run();
        assert_eq!(ssp.runner.1, 101);
        let off = BYTES & !0x80;
        assert_eq!(
            ssp.into_inner().writes(),
            [
                (reg::SSCR0, off),
                (reg::SSCR1, 3 << 20 | 1 << 10 | 7 << 6),
                (reg::SSCR0, 1 << 20 | off),
                (reg::SSCR0, 1 << 20 | BYTES),
                (reg::SSCR0, 1 << 20 | off),
                (reg::SSCR1, 0),
                (reg::SSCR0, off),
                (reg::SSCR0, BYTES),
            ]
        );
    }

    #[test]
    fn a_run_refused_leaves_the_port_taking_bytes() {
        const BYTES: u32 = (4 << 8) | 0x80 | 7;
        let mut bus = MockBus::new();
        bus.script_reads(reg::SSCR0, &[BYTES, 1 << 20 | (BYTES & !0x80)]);
        let mut ssp = Ssp::new(bus);
        assert!(!ssp.run(&[LEG]));
        let w = ssp.into_inner().writes();
        assert_eq!(
            w[w.len() - 2..],
            [(reg::SSCR0, BYTES & !0x80), (reg::SSCR0, BYTES)]
        );
        assert_eq!(w[w.len() - 3], (reg::SSCR1, 0));
    }

    #[test]
    fn transfer_waits_for_fifos() {
        let mut bus = MockBus::new();
        // TNF: busy once, then ready; RNE: empty twice, then data.
        bus.script_reads(reg::SSSR, &[0, 0x4, 0, 0, 0x8]);
        bus.script_reads(reg::SSDR, &[0x5A]);
        let mut ssp = Ssp::new(bus);
        assert_eq!(ssp.transfer(0xA5), 0x5A);
        assert_eq!(ssp.into_inner().writes(), [(reg::SSDR, 0xA5)]);
    }
}
