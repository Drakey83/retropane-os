//! The X51v's battery meter, read as Windows Mobile's `battdrvr` reads it
//! (docs/hw/cpld.md `0x1E`, touch.md "The AUX input"): the CPLD's AUX mux
//! (register `0x1E`, low three bits: 0 the battery's voltage, 1 its
//! current, 2 the thermistor, 3 the type resistor, 6 unknown) picks what
//! reaches the TSC2046's AUX input, which is read single-ended (`0xE4`,
//! Dell's command) after 100 ms to settle.
//!
//! Dell's scales (`0x023dec30`, measured against the X51v 2026-12-09,
//! wifistart-106..110): the current `(raw x 3000 >> 12) x 0.4019` mA, the
//! voltage `raw x 4500 / 4096` mV. The current line reads 0 while the dock
//! powers the X51v (the battery gives nothing): [`Meter::wait_cable`] uses
//! that to know the dock's power cable is out.
//!
//! Rule 0: Dell samples once a second and reports a 0-100% gauge; ours
//! reads the current on demand, eight conversions averaged, so a state's
//! draw (R659: every state at least as good as Windows Mobile's) is
//! measured within a second, and the mux is always put back as found
//! (`battdrvr` owns those bits: a test image switches them only with the
//! owner watching, the board-bit rule).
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
/// The AUX command with the internal 2.5 V reference on.
pub const AUX_REF: u8 = 0xE7;

/// A current reading in mA (Dell's scale).
#[must_use]
pub const fn ma(raw: u16) -> u32 {
    ((raw as u32 * 3000) >> 12) * 4019 / 10000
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
    fn rest(&mut self) {
        let _ = self.convert(rp_drv_tsc2046::command(rp_drv_tsc2046::channel::X));
    }

    /// The mux to `setting`; the bits it held.
    fn switch(&mut self, setting: u16) -> u16 {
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
        let cmd = rp_drv_tsc2046::command_single(
            rp_drv_tsc2046::single::AUX,
            rp_drv_tsc2046::PD_REF_ON,
        );
        let _ = self.convert(cmd);
        let mut sum = 0u32;
        for _ in 0..8 {
            sum += u32::from(self.convert(cmd));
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

#[cfg(test)]
mod tests {
    use super::{ma, mv};

    #[test]
    fn dells_scales_hold_at_the_ends_and_in_between() {
        assert_eq!(ma(0), 0);
        assert_eq!(mv(0), 0);
        // full scale: 2999 tenths of a mV over the sense resistor
        assert_eq!(ma(4095), 1205);
        assert_eq!(mv(4095), 4498);
        // wifistart-110's idle: about 276-281 mA
        assert_eq!(ma(940), 276);
        // a charged cell: about 4.0 V
        assert!((3990..=4010).contains(&mv(3645)));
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
