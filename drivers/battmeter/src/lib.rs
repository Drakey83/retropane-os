//! The X51v's battery meter, read as Windows Mobile's `battdrvr` reads it
//! (docs/hw/cpld.md `0x1E`, touch.md "The AUX input"): the CPLD's AUX mux
//! (register `0x1E`, low three bits: 0 the battery's voltage, 1 its
//! current, 2 the thermistor, 3 the type resistor, 6 unknown) picks what
//! reaches the TSC2046's AUX input, which is read single-ended (`0xE4`,
//! Dell's command) after 100 ms to settle.
//!
//! Every reading is taken with the touch chip's internal reference off, so
//! the board's 3.0 V is the scale, as Dell's is (a full battery on the dock
//! reads 4,153-4,193 mV by it, a lithium charger's 4.2 V: 672 readings).
//! Until 2026-12-25 the current alone was read with the internal reference
//! on and still scaled by 3.0 V: 1.1125 times too high (the same current
//! read both ways: raw 1165 and 1047, wifistart-106).
//!
//! Dell's scales: the current's tenths of a mV `/ 10.5` in mA (`0x023dfe48`
//! to `0x023dfea0`, the word `BatteryCurrent` is read from), the voltage
//! `raw x 4500 / 4096` mV. **Until 2026-12-25 ours was `mV x 0.4019`, which
//! is Dell's scale for the backup cell's voltage** (`0x023dec30`): with the
//! reference, every mA figure logged before that is to be multiplied by
//! 2.13 (battery.md "The current's scale"), R659's table and R655's among
//! them. The current line reads 0 while the dock
//! powers the X51v (the battery gives nothing): [`Meter::wait_cable`] uses
//! that to know the dock's power cable is out.
//!
//! Rule 0: Dell samples once a second and reports a 0-100% gauge; ours
//! reads the current on demand, eight conversions averaged, so a state's
//! draw (R659: every state at least as good as Windows Mobile's) is
//! measured within a second, and the mux is always put back as found
//! (`battdrvr` owns those bits: a test image switches them only with
//! watched, the board-bit rule).
//!
//! Shared by `rp-wifistart` (R655-R657) and `rp-power` (R659).

#![no_std]
#![forbid(unsafe_code)]

use rp_drv_cpld::{Cpld, Shadow};
use rp_drv_pxa_gpio::Gpio;
use rp_drv_pxa_ssp::Ssp;
use rp_hal_api::{RegisterBus, RegisterBus16, SpiBus as _};

/// The CPLD register holding the AUX mux.
pub const MUX_REG: usize = 0x1E;
/// The mux's bits.
pub const MUX_BITS: u16 = 7;
/// The mux settings `battdrvr` uses.
pub mod mux {
    /// The battery's voltage (x 1.5).
    pub const VOLTAGE: u16 = 0;
    /// The battery's current (0 on the dock's power).
    pub const CURRENT: u16 = 1;
    /// The thermistor.
    pub const THERMISTOR: u16 = 2;
    /// The battery type's resistor.
    pub const TYPE: u16 = 3;
    /// Unknown (reads like the thermistor).
    pub const UNKNOWN: u16 = 6;
}
/// The touch chip's select (GPIO24, a plain output).
pub const TS_CS: u8 = 24;
/// The mux's settling time before a reading (Dell's 100 ms).
pub const SETTLE_US: u32 = 100_000;
/// Dell's AUX command (single-ended, the reference off).
pub const AUX_DELL: u8 = 0xE4;
/// The AUX command with the internal reference on, for measuring that
/// reference only ([`ref_mv`]): a reading's scale is the board's 3.0 V.
pub const AUX_REF: u8 = 0xE7;
/// The board's reference, mV: the scale with the internal one off.
pub const EXT_REF_MV: u32 = 3_000;

/// The reference the touch chip's conversions have with its internal one
/// switched on, mV, from one signal converted both ways (`off` and `on`,
/// each the sum of as many conversions). Dell's driver never switches it on
/// and TI's sheet says 2.5 V; on the X51v it settles near 2.70 V
/// ([`rp_drv_tsc2046::REF_ON_MV`]). Measured with each temperature reading,
/// so every device has its own and a drift with heat or charge is followed.
/// A signal too small, or one that can't be a reference between the two
/// (a reading that failed, the converter at its end), gives the X51v's.
#[must_use]
pub const fn ref_mv(off: u32, on: u32) -> u32 {
    if on == 0 {
        return rp_drv_tsc2046::REF_ON_MV;
    }
    let mv = (off * EXT_REF_MV + on / 2) / on;
    if mv < 2_400 || mv > 3_000 {
        return rp_drv_tsc2046::REF_ON_MV;
    }
    mv
}

/// A current reading in mA: 1.05 mV on the AUX line for each, the figure
/// Dell's driver gives Windows (`BatteryCurrent`, below).
#[must_use]
pub const fn ma(raw: u16) -> u32 {
    ((raw as u32 * 30_000) >> 12) * 2 / 21
}

/// A voltage reading in mV (Dell's scale).
#[must_use]
pub const fn mv(raw: u16) -> u32 {
    raw as u32 * 4500 / 4096
}

/// The meter: the GPIO (the touch chip's select), the CPLD (the mux) and
/// SSP1 (the touch chip).
pub struct Meter<G, P, C, S> {
    gpio: Gpio<G>,
    cpld: Cpld<C, S>,
    ssp: Ssp<P>,
    /// The last [`Meter::ma`]'s mux bits as found, raw VBAT and TEMP0.
    pub last: (u16, u16, u16),
}

impl<G: RegisterBus, P: RegisterBus, C: RegisterBus16, S: Shadow> Meter<G, P, C, S> {
    /// The meter over these units; the touch chip's select made an output
    /// (high, deselected) and SSP1 set to 2.6 MHz SPI.
    pub fn new(mut gpio: Gpio<G>, cpld: Cpld<C, S>, ssp: P) -> Self {
        gpio.make_output(TS_CS, true);
        gpio.set_function(TS_CS, 0);
        let mut ssp = Ssp::new(ssp);
        ssp.configure_spi(2_600_000);
        Self {
            gpio,
            cpld,
            ssp,
            last: (0, 0, 0),
        }
    }

    /// The CPLD, lent (for the board's other bits).
    pub fn cpld(&mut self) -> &mut Cpld<C, S> {
        &mut self.cpld
    }

    /// The GPIO and the CPLD, lent together (a part's power sequence needs
    /// both).
    pub fn board(&mut self) -> (&mut Gpio<G>, &mut Cpld<C, S>) {
        (&mut self.gpio, &mut self.cpld)
    }

    /// The GPIO, lent (for the charger's pins: battery.md).
    pub fn gpio(&mut self) -> &mut Gpio<G> {
        &mut self.gpio
    }

    /// One conversion: the command, then the two result bytes.
    pub fn convert(&mut self, cmd: u8) -> u16 {
        self.gpio.write(TS_CS, false);
        let _ = self.ssp.transfer(cmd);
        let hi = self.ssp.transfer(0);
        let lo = self.ssp.transfer(0);
        self.gpio.write(TS_CS, true);
        rp_drv_tsc2046::decode(hi, lo)
    }

    /// The touch chip powered down, its pen interrupt armed again.
    pub fn rest(&mut self) {
        let _ = self.convert(rp_drv_tsc2046::command(rp_drv_tsc2046::channel::X));
    }

    /// The mux to `setting`; the bits it held.
    pub fn switch(&mut self, setting: u16) -> u16 {
        let was = self.cpld.shadow(MUX_REG) & MUX_BITS;
        self.cpld.clear(MUX_REG, MUX_BITS);
        self.cpld.set(MUX_REG, setting & MUX_BITS);
        was
    }

    /// One AUX reading at mux `setting` as Dell reads it, the mux put
    /// back; `wait` takes the settling time in microseconds.
    pub fn aux(&mut self, setting: u16, wait: &mut dyn FnMut(u32)) -> u16 {
        let was = self.switch(setting);
        wait(SETTLE_US);
        let _ = self.convert(AUX_DELL);
        let v = self.convert(AUX_DELL);
        self.rest();
        self.switch(was);
        v
    }

    /// The battery's voltage in mV.
    pub fn battery_mv(&mut self, wait: &mut dyn FnMut(u32)) -> u32 {
        mv(self.aux(mux::VOLTAGE, wait))
    }

    /// Waits up to `tries` readings for the dock's power to be in
    /// (`want_in`: the current line reads 0) or out (above 0); whether it
    /// came. Two readings in a row agree first, so a moment's contact
    /// doesn't count.
    pub fn wait_cable(&mut self, want_in: bool, tries: u32, wait: &mut dyn FnMut(u32)) -> bool {
        let mut agree = 0;
        for _ in 0..tries {
            let raw = self.aux(mux::CURRENT, wait);
            if (raw == 0) == want_in {
                agree += 1;
                if agree >= 2 {
                    return true;
                }
            } else {
                agree = 0;
            }
        }
        false
    }

    /// Every mux setting `battdrvr` uses, each read as Dell reads it and
    /// with the 2.5 V reference on; the mux put back.
    pub fn survey(&mut self, wait: &mut dyn FnMut(u32)) -> [(u8, u16, u16); 5] {
        let was = self.cpld.shadow(MUX_REG) & MUX_BITS;
        let mut r = [(0u8, 0u16, 0u16); 5];
        for (slot, m) in r.iter_mut().zip([
            mux::VOLTAGE,
            mux::CURRENT,
            mux::THERMISTOR,
            mux::TYPE,
            mux::UNKNOWN,
        ]) {
            self.switch(m);
            wait(SETTLE_US);
            let _ = self.convert(AUX_DELL);
            let dell = self.convert(AUX_DELL);
            let _ = self.convert(AUX_REF);
            let ours = self.convert(AUX_REF);
            *slot = (m as u8, dell, ours);
        }
        self.rest();
        self.switch(was);
        r
    }

    /// The battery's current in mA and the mean raw reading, the mux put
    /// back; VBAT and TEMP0 (the touch chip's own inputs) kept in
    /// [`Self::last`] as a check the link works.
    pub fn ma(&mut self, wait: &mut dyn FnMut(u32)) -> (u32, u16) {
        let was = self.begin();
        wait(SETTLE_US);
        let r = self.sample();
        self.end(was);
        let vbat = self.convert(rp_drv_tsc2046::command_single(
            rp_drv_tsc2046::single::VBAT,
            rp_drv_tsc2046::PD_REF_ON,
        ));
        let temp0 = self.convert(rp_drv_tsc2046::command_single(
            rp_drv_tsc2046::single::TEMP0,
            rp_drv_tsc2046::PD_REF_ON,
        ));
        self.rest();
        self.last = (was, vbat, temp0);
        r
    }

    /// The mux to the current (setting 1); the bits it held, for
    /// [`Self::end`]. [`SETTLE_US`] to settle before a [`Self::sample`].
    pub fn begin(&mut self) -> u16 {
        self.switch(mux::CURRENT)
    }

    /// The current now (the mux already on it): eight conversions' mean,
    /// in mA and raw, the touch chip powered down after.
    pub fn sample(&mut self) -> (u32, u16) {
        let _ = self.convert(AUX_DELL);
        let mut sum = 0u32;
        for _ in 0..8 {
            sum += u32::from(self.convert(AUX_DELL));
        }
        self.rest();
        let raw = (sum / 8) as u16;
        (ma(raw), raw)
    }

    /// The mux put back as [`Self::begin`] found it.
    pub fn end(&mut self, was: u16) {
        self.switch(was);
    }
}

pub mod fuel;
pub mod last;

#[cfg(test)]
mod tests {
    use super::{ma, mv, ref_mv};

    #[test]
    fn dells_scales_hold_at_the_ends_and_in_between() {
        assert_eq!(ma(0), 0);
        assert_eq!(mv(0), 0);
        assert_eq!(ma(4095), 2856);
        assert_eq!(mv(4095), 4498);
        // wifistart-106: raw 1047 with the reference off (1165, the same
        // current with it on, was read as 342)
        assert_eq!(ma(1047), 730);
        // Dell's own integer steps, `n + (n x 10 - n) / 2 >> 6` with
        // n = x 10 x 0x38138139 >> 32 and x the tenths of a mV
        for raw in 0..=4095u16 {
            let x10 = u64::from((u32::from(raw) * 30_000) >> 12) * 10;
            let n = (x10 * 0x3813_8139) >> 32;
            assert_eq!(u64::from(ma(raw)), (n + (x10 - n) / 2) >> 6, "raw {raw}");
        }
        // a charged cell: about 4.0 V
        assert!((3990..=4010).contains(&mv(3645)));
    }

    /// The surveys of 2026-12-09: one signal both ways gives the
    /// reference, the same from every signal; what can't be one gives the
    /// X51v's own.
    #[test]
    fn one_signal_read_both_ways_gives_the_reference() {
        for (off, on) in [
            (717, 798),
            (505, 562),
            (1047, 1165),
            (755, 840),
            (1135, 1263),
        ] {
            let r = ref_mv(off * 8, on * 8);
            assert!((2_690..=2_704).contains(&r), "{off} {on}: {r}");
        }
        let own = rp_drv_tsc2046::REF_ON_MV;
        // no signal, none with it on, more with it off, the converter's end
        assert_eq!(ref_mv(0, 0), own);
        assert_eq!(ref_mv(700, 0), own);
        assert_eq!(ref_mv(802, 721), own);
        assert_eq!(ref_mv(0, 4095), own);
        assert_eq!(ref_mv(8 * 4095, 8 * 4095), 3_000);
    }

    #[test]
    fn more_raw_never_reads_less() {
        let mut last = (0, 0);
        for raw in 0..=4095u16 {
            let now = (ma(raw), mv(raw));
            assert!(now.0 >= last.0 && now.1 >= last.1, "raw {raw}");
            last = now;
        }
    }
}
